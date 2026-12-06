//! Inline Task Composer for the unified dashboard.
//!
//! Multiline prompt, project/agent/model/working-directory selection, Run Task,
//! Add to Queue and Clear actions. Ctrl+Enter submits. Validation is shown only
//! after an explicit action. The complete prompt is retained on screen until the
//! user clears it.

use crate::models::TaskPriority;
use crate::runtime::AppRuntime;
use crate::ui::widgets::{make_icon_btn, make_toggle_icon_btn, set_icon_btn};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub struct TaskComposer {
    pub root: gtk4::Box,
    runtime: AppRuntime,
    prompt_tv: gtk4::TextView,
    placeholder: gtk4::Label,
    project_dd: gtk4::DropDown,
    project_labels: Rc<RefCell<Vec<String>>>,
    project_paths: Rc<RefCell<Vec<String>>>,
    agent_dd: gtk4::DropDown,
    agent_labels: Rc<RefCell<Vec<String>>>,
    agent_ids: Rc<RefCell<Vec<Option<String>>>>,
    model_dd: gtk4::DropDown,
    model_labels: Rc<RefCell<Vec<String>>>,
    model_ids: Rc<RefCell<Vec<String>>>,
    workdir_entry: gtk4::Entry,
    run_btn: gtk4::Button,
    queue_btn: gtk4::Button,
    status_box: gtk4::Box,
    status_lbl: gtk4::Label,
    refresh_guard: Rc<Cell<bool>>,
    last_sig: Rc<RefCell<String>>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl TaskComposer {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
        root.add_css_class("neo-composer");

        // Header
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let title = gtk4::Label::builder()
            .label("Task Composer")
            .xalign(0.0)
            .hexpand(true)
            .build();
        title.add_css_class("neo-section-title");
        let collapse_btn = make_toggle_icon_btn(
            "pan-up-symbolic",
            Some("Hide"),
            "Collapse or expand the task composer",
            true,
        );
        let options_btn = make_toggle_icon_btn(
            "preferences-system-symbolic",
            Some("Options"),
            "Project, agent, model and directory options",
            true,
        );
        header.append(&title);
        header.append(&options_btn);
        header.append(&collapse_btn);
        root.append(&header);

        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        let revealer = gtk4::Revealer::builder()
            .reveal_child(true)
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .transition_duration(if animations_enabled() { 150 } else { 0 })
            .build();
        revealer.set_child(Some(&body));
        root.append(&revealer);
        let revealer_c = revealer.clone();
        let collapse_c = collapse_btn.clone();
        collapse_btn.connect_toggled(move |btn| {
            let expanded = !btn.is_active();
            revealer_c.set_reveal_child(expanded);
            set_icon_btn(
                collapse_c.upcast_ref(),
                if expanded { "pan-up-symbolic" } else { "pan-down-symbolic" },
                Some(if expanded { "Hide" } else { "Expand" }),
                "Collapse or expand the task composer",
            );
        });

        // Prompt editor with overlay placeholder + inline action buttons
        let prompt_tv = gtk4::TextView::builder()
            .wrap_mode(gtk4::WrapMode::WordChar)
            .top_margin(4)
            .bottom_margin(4)
            .left_margin(8)
            .right_margin(8)
            .accepts_tab(false)
            .build();
        prompt_tv.add_css_class("neo-code-editor");
        let prompt_scroll = gtk4::ScrolledWindow::builder()
            .min_content_height(34)
            .max_content_height(82)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        prompt_scroll.set_child(Some(&prompt_tv));
        let placeholder = gtk4::Label::builder()
            .label("Describe a task for your AI agents...")
            .xalign(0.0)
            .yalign(0.0)
            .margin_top(8)
            .margin_start(12)
            .build();
        placeholder.add_css_class("neo-composer-placeholder");
        placeholder.set_can_focus(false);
        placeholder.set_can_target(false);
        let prompt_overlay = gtk4::Overlay::new();
        prompt_overlay.set_hexpand(true);
        prompt_overlay.set_child(Some(&prompt_scroll));
        prompt_overlay.add_overlay(&placeholder);

        let compose_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        compose_row.set_valign(gtk4::Align::Center);
        compose_row.append(&prompt_overlay);
        body.append(&compose_row);

        let update_placeholder = {
            let placeholder = placeholder.clone();
            let tv = prompt_tv.clone();
            move || {
                let empty = tv
                    .buffer()
                    .text(&tv.buffer().start_iter(), &tv.buffer().end_iter(), false)
                    .is_empty();
                placeholder.set_visible(empty);
            }
        };
        update_placeholder();
        {
            let upd = update_placeholder.clone();
            prompt_tv.buffer().connect_changed(move |_| upd());
        }

        // Project / agent / model selection
        let row1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let project_lbl = gtk4::Label::new(Some("Project"));
        project_lbl.add_css_class("neo-muted");
        let project_dd = gtk4::DropDown::from_strings(&["Active workspace"]);
        project_dd.set_hexpand(true);
        project_dd.set_tooltip_text(Some("Project workspace for this task"));
        let agent_lbl = gtk4::Label::new(Some("Agent"));
        agent_lbl.add_css_class("neo-muted");
        let agent_dd = gtk4::DropDown::from_strings(&["All enabled agents"]);
        agent_dd.set_hexpand(true);
        agent_dd.set_tooltip_text(Some("Target agent, or all enabled agents"));
        let model_lbl = gtk4::Label::new(Some("Model"));
        model_lbl.add_css_class("neo-muted");
        let model_dd = gtk4::DropDown::from_strings(&["Agent default"]);
        model_dd.set_hexpand(true);
        model_dd.set_tooltip_text(Some(
            "Optional model override. Applied to the selected agent profile.",
        ));
        row1.append(&project_lbl);
        row1.append(&project_dd);
        row1.append(&agent_lbl);
        row1.append(&agent_dd);
        row1.append(&model_lbl);
        row1.append(&model_dd);

        let row2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let workdir_lbl = gtk4::Label::new(Some("Working directory"));
        workdir_lbl.add_css_class("neo-muted");
        let workdir_entry = gtk4::Entry::builder()
            .hexpand(true)
            .placeholder_text("Optional custom working directory (defaults to project)")
            .build();
        workdir_entry.set_tooltip_text(Some(
            "Absolute path used as the project workspace for this task",
        ));
        row2.append(&workdir_lbl);
        row2.append(&workdir_entry);

        let options_body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        options_body.append(&row1);
        options_body.append(&row2);
        let options_revealer = gtk4::Revealer::builder()
            .reveal_child(false)
            .transition_type(gtk4::RevealerTransitionType::SlideDown)
            .transition_duration(if animations_enabled() { 150 } else { 0 })
            .build();
        options_revealer.set_child(Some(&options_body));
        body.append(&options_revealer);
        {
            let rev = options_revealer.clone();
            let btn = options_btn.clone();
            options_btn.connect_toggled(move |_| {
                rev.set_reveal_child(btn.is_active());
            });
        }

        // Actions and validation banner
        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        actions.set_valign(gtk4::Align::Center);
        let status_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        status_box.add_css_class("neo-banner-info");
        status_box.set_hexpand(true);
        status_box.set_visible(false);
        let status_lbl = gtk4::Label::builder()
            .label("")
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        status_box.append(&status_lbl);
        let run_btn = make_icon_btn(
            "media-playback-start-symbolic",
            Some("Run Task"),
            "Run task now (Ctrl+Enter)",
            false,
        );
        run_btn.add_css_class("suggested-action");
        let queue_btn = make_icon_btn(
            "list-add-symbolic",
            Some("Add to Queue"),
            "Queue task without starting idle agents",
            false,
        );
        let clear_btn = make_icon_btn(
            "edit-clear-symbolic",
            Some("Clear"),
            "Clear prompt text",
            false,
        );
        actions.append(&run_btn);
        actions.append(&queue_btn);
        actions.append(&clear_btn);
        compose_row.append(&actions);
        body.append(&status_box);

        let project_labels: Rc<RefCell<Vec<String>>> =
            Rc::new(RefCell::new(vec!["Active workspace".into()]));
        let project_paths: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec![String::new()]));
        let agent_labels: Rc<RefCell<Vec<String>>> =
            Rc::new(RefCell::new(vec!["All enabled agents".into()]));
        let agent_ids: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(vec![None]));
        let model_labels: Rc<RefCell<Vec<String>>> =
            Rc::new(RefCell::new(vec!["Agent default".into()]));
        let model_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec![String::new()]));
        let refresh_guard = Rc::new(Cell::new(false));
        let last_sig = Rc::new(RefCell::new(String::new()));

        let composer = Self {
            root,
            runtime: runtime.clone(),
            prompt_tv: prompt_tv.clone(),
            placeholder,
            project_dd: project_dd.clone(),
            project_labels,
            project_paths,
            agent_dd: agent_dd.clone(),
            agent_labels,
            agent_ids,
            model_dd: model_dd.clone(),
            model_labels,
            model_ids,
            workdir_entry: workdir_entry.clone(),
            run_btn: run_btn.clone(),
            queue_btn: queue_btn.clone(),
            status_box,
            status_lbl,
            refresh_guard: refresh_guard.clone(),
            last_sig,
            on_toast,
        };
        composer.refresh_choices(true);

        // Selection wiring
        {
            let c = composer.clone();
            project_dd.connect_selected_notify(move |dd| {
                if c.refresh_guard.get() {
                    return;
                }
                if let Some(path) = c.project_paths.borrow().get(dd.selected() as usize)
                    && !path.is_empty()
                {
                    c.workdir_entry.set_text(path);
                }
            });
        }
        {
            let c = composer.clone();
            agent_dd.connect_selected_notify(move |_| {
                if c.refresh_guard.get() {
                    return;
                }
                c.refresh_models();
            });
        }

        // Ctrl+Enter
        let key = gtk4::EventControllerKey::new();
        let c_submit = composer.clone();
        key.connect_key_pressed(move |_, keyval, _, state| {
            let submit_shortcut = (keyval == gdk::Key::Return || keyval == gdk::Key::KP_Enter)
                && state.contains(gdk::ModifierType::CONTROL_MASK);
            if submit_shortcut {
                c_submit.submit(true);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        prompt_tv.add_controller(key);

        // Focus placeholder hiding
        let focus = gtk4::EventControllerFocus::new();
        let placeholder_c = composer.placeholder.clone();
        focus.connect_enter(move |_| placeholder_c.set_visible(false));
        let placeholder_c2 = composer.placeholder.clone();
        let tv_c2 = composer.prompt_tv.clone();
        focus.connect_leave(move |_| {
            let empty = tv_c2
                .buffer()
                .text(
                    &tv_c2.buffer().start_iter(),
                    &tv_c2.buffer().end_iter(),
                    false,
                )
                .is_empty();
            placeholder_c2.set_visible(empty);
        });
        prompt_tv.add_controller(focus);

        // Buttons
        let c_run = composer.clone();
        run_btn.connect_clicked(move |_| c_run.submit(true));
        let c_queue = composer.clone();
        queue_btn.connect_clicked(move |_| c_queue.submit(false));
        let c_clear = composer.clone();
        clear_btn.connect_clicked(move |_| c_clear.clear());

        composer
    }

    pub fn focus_input(&self) {
        self.prompt_tv.grab_focus();
    }

    pub fn clear(&self) {
        self.prompt_tv.buffer().set_text("");
        self.status_box.set_visible(false);
        self.status_lbl.set_text("");
        self.placeholder.set_visible(true);
        let active = self.runtime.db.get_setting_or("project_path", ".");
        self.workdir_entry.set_text(&active);
        if let Some(pos) = self
            .project_paths
            .borrow()
            .iter()
            .position(|p| p == &active)
        {
            self.project_dd.set_selected(pos as u32);
        }
        self.refresh_models();
    }

    fn show_status(&self, message: &str, kind: &str) {
        for cls in [
            "neo-banner-info",
            "neo-banner-error",
            "neo-banner-warn",
            "neo-banner-success",
        ] {
            self.status_box.remove_css_class(cls);
        }
        self.status_box.add_css_class(kind);
        self.status_lbl.set_text(message);
        self.status_box.set_visible(true);
    }

    pub fn refresh_choices(&self, force: bool) {
        let projects = self.runtime.db.list_projects();
        let agents = self.runtime.db.list_agent_profiles();
        let active = self.runtime.db.get_setting_or("project_path", ".");
        let sig = format!(
            "{}|{}|{}|{}",
            active,
            projects
                .iter()
                .map(|p| format!("{}:{}", p.project_id, p.path))
                .collect::<Vec<_>>()
                .join(","),
            agents
                .iter()
                .map(|a| format!("{}:{}:{}", a.agent_id, a.display_name, a.enabled))
                .collect::<Vec<_>>()
                .join(","),
            agents.len()
        );
        if !force && *self.last_sig.borrow() == sig {
            return;
        }
        *self.last_sig.borrow_mut() = sig;
        self.refresh_guard.set(true);

        let prev_project = self
            .project_paths
            .borrow()
            .get(self.project_dd.selected() as usize)
            .cloned()
            .unwrap_or_default();
        let mut labels = Vec::new();
        let mut paths = Vec::new();
        for p in &projects {
            labels.push(format!("{}  •  {}", p.name, short_path(&p.path)));
            paths.push(p.path.clone());
        }
        if labels.is_empty() {
            labels.push(if active.is_empty() {
                "Active workspace".into()
            } else {
                format!("Active workspace  •  {}", short_path(&active))
            });
            paths.push(active.clone());
        }
        {
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            self.project_dd
                .set_model(Some(&gtk4::StringList::new(&refs)));
            *self.project_labels.borrow_mut() = labels.clone();
            *self.project_paths.borrow_mut() = paths.clone();
            let pos = paths
                .iter()
                .position(|p| p == &prev_project)
                .or_else(|| paths.iter().position(|p| p == &active))
                .unwrap_or(0);
            self.project_dd.set_selected(pos as u32);
            if self.workdir_entry.text().trim().is_empty() {
                self.workdir_entry.set_text(&paths[pos]);
            }
        }

        let prev_agent = self
            .agent_ids
            .borrow()
            .get(self.agent_dd.selected() as usize)
            .cloned()
            .unwrap_or(None);
        let mut a_labels = vec!["All enabled agents".to_string()];
        let mut a_ids: Vec<Option<String>> = vec![None];
        for a in agents.iter().filter(|a| a.enabled) {
            a_labels.push(format!(
                "#{} {}  ({})",
                a.position,
                a.display_name,
                a.role.short_name()
            ));
            a_ids.push(Some(a.agent_id.clone()));
        }
        {
            let refs: Vec<&str> = a_labels.iter().map(String::as_str).collect();
            self.agent_dd.set_model(Some(&gtk4::StringList::new(&refs)));
            *self.agent_labels.borrow_mut() = a_labels;
            *self.agent_ids.borrow_mut() = a_ids.clone();
            let pos = a_ids.iter().position(|id| id == &prev_agent).unwrap_or(0);
            self.agent_dd.set_selected(pos as u32);
        }
        self.refresh_guard.set(false);
        self.refresh_models();
    }

    fn refresh_models(&self) {
        self.refresh_guard.set(true);
        let selected_agent = self
            .agent_ids
            .borrow()
            .get(self.agent_dd.selected() as usize)
            .cloned()
            .flatten();
        let mut labels = vec!["Agent default".to_string()];
        let mut ids = vec![String::new()];
        if let Some(ref aid) = selected_agent
            && let Some(profile) = self.runtime.db.get_agent_profile(aid)
        {
            for m in self.runtime.models_for_agent_selection(
                profile.provider,
                &profile.auth_profile_id,
                &profile.model,
            ) {
                if m.model_id.trim().is_empty() {
                    continue;
                }
                labels.push(m.display_name.clone());
                ids.push(m.model_id);
            }
        }
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.model_dd.set_model(Some(&gtk4::StringList::new(&refs)));
        *self.model_labels.borrow_mut() = labels;
        *self.model_ids.borrow_mut() = ids;
        self.model_dd.set_selected(0);
        self.model_dd.set_sensitive(selected_agent.is_some());
        self.refresh_guard.set(false);
    }

    fn selected_agent_ids(&self) -> Vec<String> {
        let selected = self
            .agent_ids
            .borrow()
            .get(self.agent_dd.selected() as usize)
            .cloned()
            .flatten();
        if let Some(aid) = selected {
            vec![aid]
        } else {
            self.runtime
                .db
                .list_agent_profiles()
                .into_iter()
                .filter(|a| a.enabled)
                .map(|a| a.agent_id)
                .collect()
        }
    }

    fn apply_model_override(&self, agent_ids: &[String]) -> Result<(), String> {
        if agent_ids.len() != 1 {
            return Ok(());
        }
        let model_id = self
            .model_ids
            .borrow()
            .get(self.model_dd.selected() as usize)
            .cloned()
            .unwrap_or_default();
        if model_id.trim().is_empty() {
            return Ok(());
        }
        let aid = &agent_ids[0];
        let Some(mut profile) = self.runtime.db.get_agent_profile(aid) else {
            return Err(format!("Unknown agent '{aid}'."));
        };
        if profile.model == model_id {
            return Ok(());
        }
        profile.model = model_id.clone();
        self.runtime
            .db
            .upsert_agent_profile(&profile)
            .map_err(|e| format!("Could not apply model override: {e}"))?;
        (self.on_toast)(&format!(
            "Model for {} set to {}.",
            profile.display_name, model_id
        ));
        self.runtime
            .bus
            .publish(crate::events::AppEvent::AgentStateChanged(aid.clone()));
        Ok(())
    }

    fn submit(&self, auto_start: bool) {
        let buf = self.prompt_tv.buffer();
        let prompt = buf
            .text(&buf.start_iter(), &buf.end_iter(), false)
            .to_string();
        if prompt.trim().is_empty() {
            self.show_status("Enter a task prompt before submitting.", "neo-banner-error");
            self.prompt_tv.grab_focus();
            return;
        }
        let agent_ids = self.selected_agent_ids();
        if agent_ids.is_empty() {
            self.show_status(
                "No enabled agents are available. Enable or add an agent first.",
                "neo-banner-error",
            );
            return;
        }
        let workdir = self.workdir_entry.text().trim().to_string();
        let project_path = if workdir.is_empty() {
            self.runtime.db.get_setting_or("project_path", ".")
        } else {
            workdir
        };
        if let Err(err) =
            self.runtime
                .orchestrator
                .validate_prompt_submission(&prompt, &agent_ids, &project_path)
        {
            self.show_status(&format!("Validation: {err}"), "neo-banner-error");
            return;
        }
        if let Err(err) = self.apply_model_override(&agent_ids) {
            self.show_status(&err, "neo-banner-error");
            return;
        }

        let title: String = prompt
            .trim()
            .lines()
            .next()
            .unwrap_or("A2A Task")
            .chars()
            .take(72)
            .collect();
        let shared = self.runtime.db.get_setting_or("shared_instructions", "");
        let approval_required = !self.runtime.db.is_auto_permission();
        let runtime = self.runtime.clone();
        let prompt_c = prompt.clone();
        let project_c = project_path.clone();
        let agent_ids_c = agent_ids.clone();
        self.run_btn.set_sensitive(false);
        self.queue_btn.set_sensitive(false);
        self.show_status(
            if auto_start {
                "Validating and dispatching task..."
            } else {
                "Adding task to the queue..."
            },
            "neo-banner-info",
        );

        let (tx, rx) = async_channel::bounded::<(bool, String, usize)>(1);
        runtime.tokio_rt.spawn(async move {
            let (ok, msg, receipts, _) = runtime
                .orchestrator
                .submit_prompt_to_agents(
                    &title,
                    &shared,
                    &prompt_c,
                    &agent_ids_c,
                    &project_c,
                    approval_required,
                    false,
                    TaskPriority::Normal,
                    &std::collections::HashMap::new(),
                    auto_start,
                )
                .await;
            let accepted = receipts.iter().filter(|r| r.accepted).count();
            let _ = tx.send((ok, msg, accepted)).await;
        });

        let c = self.clone();
        let auto_start_c = auto_start;
        glib::spawn_future_local(async move {
            if let Ok((ok, msg, accepted)) = rx.recv().await {
                c.run_btn.set_sensitive(true);
                c.queue_btn.set_sensitive(true);
                if ok {
                    let prefix = if auto_start_c { "Dispatched" } else { "Queued" };
                    c.show_status(
                        &format!("{prefix} to {accepted} agent(s). {msg}"),
                        "neo-banner-success",
                    );
                    (c.on_toast)(&msg);
                    c.runtime.sessions.notify_queue_changed();
                } else {
                    c.show_status(&msg, "neo-banner-error");
                }
            }
        });
    }
}

fn animations_enabled() -> bool {
    gtk4::Settings::default()
        .map(|s| s.is_gtk_enable_animations())
        .unwrap_or(true)
}

fn short_path(path: &str) -> String {
    if path.chars().count() <= 42 {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .rev()
        .take(39)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("…{tail}")
}
