//! Unified top bar controls: active-project selector and global search.
//!
//! Search is bounded and routes to the relevant page; it never mutates data.

use crate::runtime::AppRuntime;
use crate::ui::crud_info_dialogs::InfoTarget;
use crate::ui::widgets::clear_box;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub struct ProjectSelector {
    pub root: gtk4::DropDown,
    runtime: AppRuntime,
    ids: Rc<RefCell<Vec<String>>>,
    guard: Rc<Cell<bool>>,
    signature: Rc<RefCell<String>>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl ProjectSelector {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::DropDown::from_strings(&["Loading projects..."]);
        root.add_css_class("neo-project-selector");
        root.set_tooltip_text(Some("Switch the active project workspace"));
        root.set_width_request(210);
        let selector = Self {
            root: root.clone(),
            runtime: runtime.clone(),
            ids: Rc::new(RefCell::new(Vec::new())),
            guard: Rc::new(Cell::new(false)),
            signature: Rc::new(RefCell::new(String::new())),
            on_toast,
        };
        {
            let s = selector.clone();
            root.connect_selected_notify(move |dd| {
                if s.guard.get() {
                    return;
                }
                let Some(pid) = s.ids.borrow().get(dd.selected() as usize).cloned() else {
                    return;
                };
                if pid.is_empty() {
                    return;
                }
                let active = s.runtime.db.get_setting_or("project_path", ".");
                let active_pid = s
                    .runtime
                    .db
                    .list_projects()
                    .into_iter()
                    .find(|p| p.path == active)
                    .map(|p| p.project_id);
                if active_pid.as_deref() == Some(pid.as_str()) {
                    return;
                }
                match s.runtime.db.set_active_project(&pid) {
                    Ok(rec) => {
                        s.runtime
                            .bus
                            .publish(crate::events::AppEvent::WorkspaceChanged);
                        s.runtime
                            .bus
                            .publish(crate::events::AppEvent::WorkInvitesChanged);
                        (s.on_toast)(&format!("Switched workspace to '{}'.", rec.name));
                    }
                    Err(e) => (s.on_toast)(&format!("Could not switch workspace: {e}")),
                }
            });
        }
        selector.refresh();
        selector
    }

    pub fn refresh(&self) {
        let projects = self.runtime.db.list_projects();
        let active = self.runtime.db.get_setting_or("project_path", ".");
        let sig = format!(
            "{}|{}",
            active,
            projects
                .iter()
                .map(|p| format!("{}:{}:{}", p.project_id, p.name, p.path))
                .collect::<Vec<_>>()
                .join(",")
        );
        if *self.signature.borrow() == sig {
            return;
        }
        *self.signature.borrow_mut() = sig;
        self.guard.set(true);

        let mut labels = Vec::new();
        let mut ids = Vec::new();
        for project in &projects {
            labels.push(format!(
                "{}  •  {}",
                project.name,
                short_path(&project.path)
            ));
            ids.push(project.project_id.clone());
        }
        if labels.is_empty() {
            labels.push(if active.is_empty() {
                "No project selected".into()
            } else {
                format!("Workspace  •  {}", short_path(&active))
            });
            ids.push(String::new());
        }
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.root.set_model(Some(&gtk4::StringList::new(&refs)));
        *self.ids.borrow_mut() = ids.clone();

        let selected = projects.iter().position(|p| p.path == active).unwrap_or(0);
        self.root.set_selected(selected as u32);
        self.root.set_sensitive(!projects.is_empty());
        self.guard.set(false);
    }
}

fn short_path(path: &str) -> String {
    let path = path.trim();
    if path.chars().count() <= 38 {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .rev()
        .take(35)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("…{tail}")
}

/// Global search entry. Results are limited to 12 and are routed through the
/// existing navigation callbacks; log search is delegated to the Logs page.
pub fn build_global_search(
    runtime: AppRuntime,
    on_navigate: Rc<dyn Fn(&str)>,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_search_logs: Rc<dyn Fn(&str)>,
) -> gtk4::SearchEntry {
    let entry = gtk4::SearchEntry::builder()
        .placeholder_text("Search agents, tasks, projects, logs…")
        .width_chars(22)
        .build();
    entry.add_css_class("neo-search");
    entry.set_tooltip_text(Some(
        "Search the whole workspace. Results open the matching page or detail.",
    ));

    let popover = gtk4::Popover::builder()
        .autohide(true)
        .has_arrow(false)
        .build();
    popover.set_parent(&entry);
    {
        let pop = popover.clone();
        entry.connect_destroy(move |_| pop.unparent());
    }
    let results = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    results.set_size_request(430, -1);
    results.set_margin_top(6);
    results.set_margin_bottom(6);
    results.set_margin_start(6);
    results.set_margin_end(6);
    popover.set_child(Some(&results));

    let rt = runtime.clone();
    let nav = on_navigate.clone();
    let info = on_open_info.clone();
    let logs_cb = on_search_logs.clone();
    entry.connect_search_changed(move |entry| {
        let query = entry.text().trim().to_lowercase();
        clear_box(&results);
        if query.chars().count() < 2 {
            popover.popdown();
            return;
        }

        let count = Rc::new(Cell::new(0usize));
        let popover_add = popover.clone();
        let results_add = results.clone();
        let entry_add = entry.clone();
        let add = {
            let count = count.clone();
            move |title: &str, subtitle: &str, action: Rc<dyn Fn()>| {
                if count.get() >= 12 {
                    return;
                }
                count.set(count.get() + 1);
                let row = gtk4::Button::new();
                row.add_css_class("flat");
                row.add_css_class("neo-search-result");
                row.set_halign(gtk4::Align::Fill);
                let col = gtk4::Box::new(gtk4::Orientation::Vertical, 1);
                let t = gtk4::Label::builder()
                    .label(title)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                t.add_css_class("neo-section-title");
                let s = gtk4::Label::builder()
                    .label(subtitle)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                s.add_css_class("neo-muted");
                col.append(&t);
                col.append(&s);
                row.set_child(Some(&col));
                let pop = popover_add.clone();
                let entry_c = entry_add.clone();
                row.connect_clicked(move |_| {
                    pop.popdown();
                    entry_c.set_text("");
                    action();
                });
                results_add.append(&row);
            }
        };

        for agent in rt.db.list_agent_profiles() {
            if count.get() >= 12 {
                break;
            }
            let hay = format!(
                "{} {} {} {}",
                agent.display_name,
                agent.role.short_name(),
                agent.provider.as_str(),
                agent.agent_id
            )
            .to_lowercase();
            if hay.contains(&query) {
                let state = rt.sessions.get_state(&agent.agent_id);
                let nav_c = nav.clone();
                let title = format!(
                    "#{} {}  —  {}",
                    agent.position,
                    agent.display_name,
                    agent.role.short_name()
                );
                let subtitle = format!(
                    "Agent • {} • {}",
                    state.status.label(),
                    agent.provider.as_str()
                );
                add(&title, &subtitle, Rc::new(move || nav_c("agents")));
            }
        }

        for task in rt.db.list_tasks(None, None, None) {
            if count.get() >= 12 {
                break;
            }
            let hay = format!("{} {}", task.task_id, task.title).to_lowercase();
            if !hay.contains(&query) {
                continue;
            }
            let nav_c = nav.clone();
            let info_c = info.clone();
            let tid = task.task_id.clone();
            let title = format!("{}  •  {}", task.task_id, task.title);
            let subtitle = format!(
                "Task • {} • {}",
                task.status.as_str(),
                task.target_role.as_str()
            );
            add(
                &title,
                &subtitle,
                Rc::new(move || {
                    nav_c("tasks");
                    info_c(InfoTarget::Task(tid.clone()));
                }),
            );
        }

        for project in rt.db.list_projects() {
            if count.get() >= 12 {
                break;
            }
            let hay = format!("{} {}", project.name, project.path).to_lowercase();
            if hay.contains(&query) {
                let nav_c = nav.clone();
                let title = project.name.clone();
                let subtitle = format!("Project • {}", project.path);
                add(&title, &subtitle, Rc::new(move || nav_c("project")));
            }
        }

        let log_matches = rt.bus.get_logs(None, None, Some(&query)).len();
        if log_matches > 0 && count.get() < 12 {
            let logs_c = logs_cb.clone();
            let q = query.clone();
            add(
                &format!("Logs  —  {log_matches} matching line(s)"),
                "Open Live Logs with this filter applied",
                Rc::new(move || logs_c(&q)),
            );
        }

        if count.get() == 0 {
            let empty = gtk4::Label::builder()
                .label(format!("No results for “{query}”."))
                .xalign(0.0)
                .build();
            empty.add_css_class("neo-muted");
            empty.set_margin_top(8);
            empty.set_margin_bottom(8);
            empty.set_margin_start(8);
            empty.set_margin_end(8);
            results.append(&empty);
        }

        popover.popup();
    });

    entry
}

#[cfg(test)]
mod tests {
    use super::short_path;

    #[test]
    fn short_path_keeps_tail() {
        let p = "/home/user/very/long/path/to/an/important/project/workspace";
        let s = short_path(p);
        assert!(s.starts_with('…'));
        assert!(s.ends_with("workspace"));
    }
}
