//! GPUI-Kit-inspired Command Palette (`Ctrl+K`) component for Neo A2A Desktop.
//!
//! Provides instant keyboard-first fuzzy search and execution across quick actions,
//! workspace pages, AI agents, projects, and recent tasks in a frameless modal card.

use crate::models::TaskStatus;
use crate::runtime::AppRuntime;
use crate::ui::crud_info_dialogs::InfoTarget;
use crate::ui::widgets::{OpenAddTaskCb, OpenLoginCb, OpenWorkInviteCb, clear_box};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommandCategory {
    All,
    Actions,
    Navigation,
    Agents,
    Tasks,
    Projects,
}

impl CommandCategory {
    pub fn pill_label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Actions => "Actions",
            Self::Navigation => "Pages",
            Self::Agents => "Agents",
            Self::Tasks => "Tasks",
            Self::Projects => "Projects",
        }
    }

    pub fn section_heading(self) -> &'static str {
        match self {
            Self::All => "RESULTS",
            Self::Actions => "QUICK ACTIONS",
            Self::Navigation => "WORKSPACE PAGES",
            Self::Agents => "AI AGENTS",
            Self::Tasks => "RECENT TASKS",
            Self::Projects => "PROJECTS",
        }
    }
}

#[derive(Clone)]
pub struct CommandPaletteCallbacks {
    pub on_navigate: Rc<dyn Fn(&str)>,
    pub on_open_composer: Rc<dyn Fn()>,
    pub on_open_add_task: OpenAddTaskCb,
    pub on_open_add_agent: Rc<dyn Fn()>,
    pub on_open_add_project: Rc<dyn Fn()>,
    pub on_open_work_invite: OpenWorkInviteCb,
    pub on_open_login: OpenLoginCb,
    pub on_open_info: Rc<dyn Fn(InfoTarget)>,
    pub on_open_agent_logs: Rc<dyn Fn(&str)>,
    pub on_toast: Rc<dyn Fn(&str)>,
}

type CommandAction = Rc<dyn Fn()>;

struct CommandItem {
    category: CommandCategory,
    icon: &'static str,
    title: String,
    subtitle: String,
    keywords: String,
    badge: String,
    action: CommandAction,
}

/// Build the topbar `Command  Ctrl+K` trigger button styled after GPUI-Kit's command trigger.
pub fn build_command_palette_trigger() -> gtk4::Button {
    let btn = gtk4::Button::new();
    btn.add_css_class("neo-icon-btn");
    btn.add_css_class("neo-cmd-trigger");
    btn.set_tooltip_text(Some(
        "Open Command Palette (Ctrl+K) — quick actions, pages, agents, tasks & projects",
    ));

    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(7)
        .valign(gtk4::Align::Center)
        .build();
    let ico = gtk4::Image::from_icon_name("system-run-symbolic");
    ico.set_pixel_size(14);
    let lbl = gtk4::Label::new(Some("Command"));
    let kbd = gtk4::Label::new(Some("Ctrl+K"));
    kbd.add_css_class("neo-kbd");
    row.append(&ico);
    row.append(&lbl);
    row.append(&kbd);
    btn.set_child(Some(&row));
    btn
}

/// Score a command item against a multi-token query. Every whitespace-separated token must match.
pub fn score_command_match(
    query: &str,
    title: &str,
    subtitle: &str,
    keywords: &str,
) -> Option<i32> {
    let trimmed = query.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return Some(100);
    }
    let title_l = title.to_ascii_lowercase();
    let sub_l = subtitle.to_ascii_lowercase();
    let kw_l = keywords.to_ascii_lowercase();

    let mut total = 0i32;
    for tok in trimmed.split_whitespace() {
        if title_l == tok {
            total += 200;
        } else if title_l.starts_with(tok) {
            total += 130;
        } else if title_l
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w.starts_with(tok))
        {
            total += 90;
        } else if title_l.contains(tok) {
            total += 60;
        } else if kw_l.contains(tok) {
            total += 35;
        } else if sub_l.contains(tok) {
            total += 20;
        } else {
            return None;
        }
    }
    Some(total)
}

fn collect_commands(runtime: &AppRuntime, cbs: &CommandPaletteCallbacks) -> Vec<CommandItem> {
    let mut items = Vec::with_capacity(48);

    // 1. Quick Actions
    {
        let cb = cbs.on_open_composer.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "document-send-symbolic",
            title: "Compose Multi-Agent Prompt".into(),
            subtitle: "Broadcast or dispatch structured instructions to selected AI agents".into(),
            keywords: "prompt compose broadcast workflow send all".into(),
            badge: "Action".into(),
            action: Rc::new(move || cb()),
        });
    }
    {
        let cb = cbs.on_open_add_task.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "list-add-symbolic",
            title: "Create & Queue New Task".into(),
            subtitle: "Add a prioritized task to an agent or role queue".into(),
            keywords: "new task add queue work assign".into(),
            badge: "Action".into(),
            action: Rc::new(move || cb(None)),
        });
    }
    {
        let cb = cbs.on_open_add_agent.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "list-add-symbolic",
            title: "Add Custom AI Agent".into(),
            subtitle: "Create a new Gemini, Codex, OpenCode, Claude, or custom CLI worker".into(),
            keywords: "new agent worker custom codex opencode gemini".into(),
            badge: "Action".into(),
            action: Rc::new(move || cb()),
        });
    }
    {
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "media-playback-start-symbolic",
            title: "Start / Resume All Enabled Agents".into(),
            subtitle: "Wake idle and paused worker sessions to claim queued tasks".into(),
            keywords: "start all run resume workers".into(),
            badge: "Squad".into(),
            action: Rc::new(move || {
                let r = rt.clone();
                let t = toast.clone();
                rt.tokio_rt.spawn(async move {
                    for ag in r.db.list_agent_profiles() {
                        if ag.enabled {
                            let _ = r.sessions.start_agent(&ag.agent_id).await;
                            let _ = r.sessions.resume_agent(&ag.agent_id).await;
                        }
                    }
                });
                t("Started all enabled AI agents.");
            }),
        });
    }
    {
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "media-playback-pause-symbolic",
            title: "Pause All Running Agents".into(),
            subtitle: "Safely pause active agent subprocesses and hold queue".into(),
            keywords: "pause all hold freeze".into(),
            badge: "Squad".into(),
            action: Rc::new(move || {
                let r = rt.clone();
                let t = toast.clone();
                rt.tokio_rt.spawn(async move {
                    let _ = r.sessions.pause_all().await;
                });
                t("Paused active AI agents.");
            }),
        });
    }
    {
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "process-stop-symbolic",
            title: "Stop All Agents".into(),
            subtitle: "Terminate active subprocesses and requeue unfinished tasks".into(),
            keywords: "stop kill halt terminate".into(),
            badge: "Squad".into(),
            action: Rc::new(move || {
                let r = rt.clone();
                let t = toast.clone();
                rt.tokio_rt.spawn(async move {
                    r.sessions.stop_all().await;
                });
                t("Stopped all running AI agents.");
            }),
        });
    }
    {
        let cur_ap = runtime.db.is_auto_permission();
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "security-high-symbolic",
            title: format!(
                "Toggle Auto Permission (Currently {})",
                if cur_ap { "ON" } else { "OFF" }
            ),
            subtitle: "Switch between automatic gate approval and manual human approval gates".into(),
            keywords: "auto permission gate approve security".into(),
            badge: if cur_ap { "ON".into() } else { "OFF".into() },
            action: Rc::new(move || {
                let next = !rt.db.is_auto_permission();
                match rt.db.set_auto_permission(next) {
                    Ok(()) => {
                        let approved = if next {
                            let n = rt.db.auto_approve_pending_gates();
                            rt.sessions.notify_queue_changed();
                            n
                        } else {
                            0
                        };
                        let _ = rt.db.checkpoint_and_sync_db();
                        rt.bus.publish(crate::events::AppEvent::SettingsChanged);
                        rt.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
                        rt.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
                        if next {
                            toast(&format!(
                                "Auto Permission ON: auto-approved {approved} pending gate(s)."
                            ));
                        } else {
                            toast("Auto Permission OFF: manual approval gates restored.");
                        }
                    }
                    Err(e) => toast(&format!("Failed toggling Auto Permission: {e}")),
                }
            }),
        });
    }
    {
        let cb = cbs.on_open_add_project.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "folder-new-symbolic",
            title: "Add Project Workspace".into(),
            subtitle: "Bookmark an existing Git repository or project directory".into(),
            keywords: "add project folder git repo workspace".into(),
            badge: "Project".into(),
            action: Rc::new(move || cb()),
        });
    }
    {
        let cb = cbs.on_open_work_invite.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "mail-send-symbolic",
            title: "Send A2A Work Invite".into(),
            subtitle: "Enroll agents into a project with worktree isolation and onboarding".into(),
            keywords: "invite enroll project collaborate onboarding".into(),
            badge: "A2A".into(),
            action: Rc::new(move || cb(None, None)),
        });
    }
    {
        let cb = cbs.on_open_login.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "dialog-password-symbolic",
            title: "Manage & Login AI Accounts".into(),
            subtitle: "Verify or connect Gemini OAuth, ADC, Codex, OpenCode, or custom CLI".into(),
            keywords: "login auth account oauth codex opencode gemini".into(),
            badge: "Auth".into(),
            action: Rc::new(move || cb(None, None)),
        });
    }
    {
        let cur_rm = matches!(
            runtime.db.get_setting_or("reduced_motion", "false").as_str(),
            "1" | "true"
        );
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Actions,
            icon: "emblem-system-symbolic",
            title: format!(
                "Toggle Reduced Motion (Currently {})",
                if cur_rm { "ON" } else { "OFF" }
            ),
            subtitle: "Disable or enable UI transitions and canvas pulse animations".into(),
            keywords: "reduced motion animation accessibility".into(),
            badge: "UI".into(),
            action: Rc::new(move || {
                let is_on = matches!(
                    rt.db.get_setting_or("reduced_motion", "false").as_str(),
                    "1" | "true"
                );
                let next = !is_on;
                if rt
                    .db
                    .set_setting("reduced_motion", if next { "true" } else { "false" })
                    .is_ok()
                {
                    rt.bus.publish(crate::events::AppEvent::SettingsChanged);
                    toast(if next {
                        "Enabled Reduced Motion."
                    } else {
                        "Restored smooth UI animations."
                    });
                }
            }),
        });
    }

    // 2. Workspace Navigation
    let pages = [
        ("office", "Dashboard — Isometric AI Office", "Main 3D isometric office studio, composer & squad inspector", "view-grid-symbolic", "office studio home canvas"),
        ("agents", "Agents — Squad Configuration", "Agent cards, CLI modes, models, worktree & account bindings", "system-users-symbolic", "agents workers models"),
        ("tasks", "Tasks & Approval Gates", "Persistent SQLite task queue, pipeline stages & human gates", "view-list-symbolic", "tasks queue gates pipeline"),
        ("project", "Projects & Git Worktrees", "Saved repositories, active workspace, worktrees & invites", "folder-symbolic", "projects git worktree branch"),
        ("shared", "Shared Data Vault", "Project-scoped redacted shared files across linked agents", "folder-documents-symbolic", "shared data files vault"),
        ("logs", "Live Logs & Stream Output", "Searchable redacted agent logs with severity & time filters", "utilities-terminal-symbolic", "logs terminal stdout stderr"),
        ("dashboard", "Workspace Overview", "High-level multi-agent progress rings, tokens & status cards", "go-home-symbolic", "overview summary rings"),
        ("accounts", "Accounts & Isolation Matrix", "Multi-account slot verification, quotas & DB backup", "dialog-password-symbolic", "accounts quota auth slots"),
        ("messages", "Meeting Room — Admin & A2A Exchange", "AI-to-AI handoff packets, relays & account mapping", "mail-send-symbolic", "meeting admin a2a messages relay"),
        ("server", "Server Room — CLI & DB Diagnostics", "Host CLI adapters, SQLite WAL status & health checks", "network-server-symbolic", "server database cli diagnostics"),
        ("monitor", "System Monitor — Host Telemetry", "Real-time CPU, RAM, Disk rolling telemetry & PID usage", "utilities-system-monitor-symbolic", "monitor cpu ram disk pids"),
        ("settings", "Settings & Safety Policy", "Timeouts, retries, quota reserve guard & motion preferences", "emblem-system-symbolic", "settings policy timeout retries"),
        ("about", "About Neo A2A Desktop", "Version, architecture & multi-agent safety overview", "help-about-symbolic", "about version help"),
    ];
    for (id, title, sub, icon, kw) in pages {
        let nav = cbs.on_navigate.clone();
        let target = id.to_string();
        items.push(CommandItem {
            category: CommandCategory::Navigation,
            icon,
            title: title.into(),
            subtitle: sub.into(),
            keywords: format!("go page navigate {id} {kw}"),
            badge: "Page".into(),
            action: Rc::new(move || nav(&target)),
        });
    }

    // 3. AI Agents (Inspect + Logs)
    for agent in runtime.db.list_agent_profiles() {
        let st = runtime.sessions.get_state(&agent.agent_id);
        let aid_info = agent.agent_id.clone();
        let info_cb = cbs.on_open_info.clone();
        items.push(CommandItem {
            category: CommandCategory::Agents,
            icon: "avatar-default-symbolic",
            title: format!("#{} {} ({})", agent.position, agent.display_name, agent.role.short_name()),
            subtitle: format!(
                "{} • {} • {} • Account: {}",
                st.status.label(),
                agent.provider.as_str(),
                agent.model,
                agent.auth_profile_id
            ),
            keywords: format!(
                "agent inspect {} {} {} {}",
                agent.agent_id,
                agent.display_name,
                agent.provider.as_str(),
                agent.model
            ),
            badge: st.status.label().into(),
            action: Rc::new(move || info_cb(InfoTarget::Agent(aid_info.clone()))),
        });

        let aid_logs = agent.agent_id.clone();
        let logs_cb = cbs.on_open_agent_logs.clone();
        items.push(CommandItem {
            category: CommandCategory::Agents,
            icon: "utilities-terminal-symbolic",
            title: format!("View Logs: {}", agent.display_name),
            subtitle: format!("Filter Live Logs stream to #{} {}", agent.position, agent.agent_id),
            keywords: format!("logs stream output {} {}", agent.agent_id, agent.display_name),
            badge: "Logs".into(),
            action: Rc::new(move || logs_cb(&aid_logs)),
        });
    }

    // 4. Saved Projects (Switch active workspace)
    let active_path = runtime.db.get_setting_or("project_path", ".");
    for proj in runtime.db.list_projects() {
        let is_active = proj.path == active_path;
        let pid = proj.project_id.clone();
        let pname = proj.name.clone();
        let rt = runtime.clone();
        let toast = cbs.on_toast.clone();
        items.push(CommandItem {
            category: CommandCategory::Projects,
            icon: "folder-symbolic",
            title: format!(
                "{}{}",
                proj.name,
                if is_active { " (Active)" } else { "" }
            ),
            subtitle: format!("Switch workspace to {}", proj.path),
            keywords: format!("project switch workspace {} {}", proj.name, proj.path),
            badge: if is_active { "Active".into() } else { "Switch".into() },
            action: Rc::new(move || match rt.db.set_active_project(&pid) {
                Ok(_) => {
                    rt.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                    rt.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                    toast(&format!("Switched active workspace to '{pname}'."));
                }
                Err(e) => toast(&format!("Failed switching project: {e}")),
            }),
        });
    }

    // 5. Recent Tasks (Inspect up to 20)
    for task in runtime.db.list_tasks(None, None, None).into_iter().take(20) {
        let tid = task.task_id.clone();
        let info_cb = cbs.on_open_info.clone();
        let owner = if task.owner_agent_id.is_empty() {
            task.target_role.short_name().to_string()
        } else {
            task.owner_agent_id.clone()
        };
        let status_str = match task.status {
            TaskStatus::Running => "Running",
            TaskStatus::Pending | TaskStatus::Ready | TaskStatus::Assigned => "Queued",
            TaskStatus::Paused => "Paused",
            TaskStatus::Completed => "Done",
            TaskStatus::Failed => "Failed",
            TaskStatus::AwaitingApproval => "Gate",
            TaskStatus::Blocked => "Blocked",
            TaskStatus::Cancelled => "Cancelled",
            TaskStatus::TimedOut => "Timeout",
        };
        items.push(CommandItem {
            category: CommandCategory::Tasks,
            icon: "dialog-information-symbolic",
            title: format!("{} — {}", task.task_id, task.title),
            subtitle: format!("Owner: {owner} • Status: {}", task.status.as_str()),
            keywords: format!("task inspect {} {} {}", task.task_id, task.title, owner),
            badge: status_str.into(),
            action: Rc::new(move || info_cb(InfoTarget::Task(tid.clone()))),
        });
    }

    items
}

/// Open the modal Command Palette (`Ctrl+K`). Uses `open_guard` so repeated `Ctrl+K` toggles cleanly.
pub fn open_command_palette(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    cbs: CommandPaletteCallbacks,
    open_guard: Rc<Cell<bool>>,
) {
    if open_guard.replace(true) {
        return;
    }

    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(660)
        .default_height(470)
        .title("Command Palette")
        .build();
    win.add_css_class("neo-window");
    win.add_css_class("neo-cmd-window");

    {
        let guard_cl = open_guard.clone();
        win.connect_close_request(move |_| {
            guard_cl.set(false);
            gtk4::glib::Propagation::Proceed
        });
    }

    let shell = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    shell.add_css_class("neo-cmd-shell");

    // Top search bar
    let top_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(10)
        .margin_start(14)
        .margin_end(14)
        .valign(gtk4::Align::Center)
        .build();
    let find_ico = gtk4::Image::from_icon_name("edit-find-symbolic");
    find_ico.set_pixel_size(16);
    find_ico.add_css_class("neo-muted");

    let entry = gtk4::Entry::builder()
        .placeholder_text("Type a command, page, agent, task, or project...")
        .hexpand(true)
        .build();
    entry.add_css_class("neo-cmd-entry");

    let esc_btn = gtk4::Button::with_label("ESC");
    esc_btn.add_css_class("flat");
    esc_btn.add_css_class("neo-kbd");
    esc_btn.set_tooltip_text(Some("Close Command Palette (Esc)"));
    {
        let w = win.clone();
        esc_btn.connect_clicked(move |_| w.close());
    }

    top_row.append(&find_ico);
    top_row.append(&entry);
    top_row.append(&esc_btn);
    shell.append(&top_row);
    shell.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

    // Category filter bar
    let cat_bar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(14)
        .margin_end(14)
        .build();
    let active_cat = Rc::new(Cell::new(CommandCategory::All));
    let categories = [
        CommandCategory::All,
        CommandCategory::Actions,
        CommandCategory::Navigation,
        CommandCategory::Agents,
        CommandCategory::Tasks,
        CommandCategory::Projects,
    ];
    let mut cat_btns: Vec<(CommandCategory, gtk4::Button)> = Vec::with_capacity(categories.len());
    for cat in categories {
        let b = gtk4::Button::with_label(cat.pill_label());
        b.add_css_class("flat");
        b.add_css_class("neo-zone-pill");
        if cat == CommandCategory::All {
            b.add_css_class("neo-zone-pill-active");
        }
        cat_bar.append(&b);
        cat_btns.push((cat, b));
    }
    shell.append(&cat_bar);
    shell.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

    // Results list
    let list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::Single)
        .activate_on_single_click(true)
        .build();
    list.add_css_class("neo-cmd-list");

    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .build();
    scroll.set_child(Some(&list));
    shell.append(&scroll);

    shell.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

    // Footer hint bar
    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(14)
        .margin_end(14)
        .build();
    footer.add_css_class("neo-cmd-footer");

    let hints = gtk4::Label::builder()
        .label("↑↓ Navigate   •   ↵ Execute   •   Ctrl+K / Esc Close")
        .xalign(0.0)
        .hexpand(true)
        .build();
    hints.add_css_class("neo-muted");
    let count_lbl = gtk4::Label::builder().label("0 commands").xalign(1.0).build();
    count_lbl.add_css_class("neo-mono");
    footer.append(&hints);
    footer.append(&count_lbl);
    shell.append(&footer);

    win.set_content(Some(&shell));

    let all_items = Rc::new(collect_commands(&runtime, &cbs));
    let visible_actions: Rc<RefCell<Vec<CommandAction>>> = Rc::new(RefCell::new(Vec::new()));

    let rebuild: Rc<dyn Fn()> = {
        let entry_r = entry.clone();
        let cat_r = active_cat.clone();
        let items_r = all_items.clone();
        let list_r = list.clone();
        let acts_r = visible_actions.clone();
        let cnt_r = count_lbl.clone();
        Rc::new(move || {
            while let Some(child) = list_r.first_child() {
                list_r.remove(&child);
            }
            acts_r.borrow_mut().clear();

            let q = entry_r.text();
            let q_trim = q.trim();
            let filter_cat = cat_r.get();

            let mut matched: Vec<(i32, usize, &CommandItem)> = items_r
                .iter()
                .enumerate()
                .filter(|(_, it)| filter_cat == CommandCategory::All || it.category == filter_cat)
                .filter_map(|(idx, it)| {
                    score_command_match(q_trim, &it.title, &it.subtitle, &it.keywords)
                        .map(|sc| (sc, idx, it))
                })
                .collect();

            if !q_trim.is_empty() {
                matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            }

            let total_matches = matched.len();
            cnt_r.set_text(&format!("{total_matches} commands"));

            if matched.is_empty() {
                let empty_box = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .spacing(4)
                    .margin_top(36)
                    .margin_bottom(36)
                    .halign(gtk4::Align::Center)
                    .build();
                let t = gtk4::Label::new(Some("No matching commands found"));
                t.add_css_class("neo-section-title");
                let s = gtk4::Label::new(Some("Try a different keyword or switch the category tab above."));
                s.add_css_class("neo-muted");
                empty_box.append(&t);
                empty_box.append(&s);
                let row = gtk4::ListBoxRow::new();
                row.set_selectable(false);
                row.set_activatable(false);
                row.set_child(Some(&empty_box));
                list_r.append(&row);
                return;
            }

            let grouped = q_trim.is_empty() && filter_cat == CommandCategory::All;
            let mut last_cat: Option<CommandCategory> = None;
            let mut first_selectable: Option<gtk4::ListBoxRow> = None;

            for (_, _, item) in matched.into_iter().take(40) {
                if grouped && last_cat != Some(item.category) {
                    last_cat = Some(item.category);
                    let hdr = gtk4::Label::builder()
                        .label(item.category.section_heading())
                        .xalign(0.0)
                        .margin_top(8)
                        .margin_bottom(3)
                        .margin_start(12)
                        .build();
                    hdr.add_css_class("neo-cmd-group");
                    let hdr_row = gtk4::ListBoxRow::new();
                    hdr_row.set_selectable(false);
                    hdr_row.set_activatable(false);
                    hdr_row.set_child(Some(&hdr));
                    list_r.append(&hdr_row);
                }

                let act_idx = acts_r.borrow().len();
                acts_r.borrow_mut().push(item.action.clone());

                let hbox = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Horizontal)
                    .spacing(10)
                    .margin_top(6)
                    .margin_bottom(6)
                    .margin_start(10)
                    .margin_end(10)
                    .valign(gtk4::Align::Center)
                    .build();

                let ico_box = gtk4::Box::builder().valign(gtk4::Align::Center).build();
                ico_box.add_css_class("neo-cmd-icon");
                let ico = gtk4::Image::from_icon_name(item.icon);
                ico.set_pixel_size(15);
                ico_box.append(&ico);
                hbox.append(&ico_box);

                let col = gtk4::Box::builder()
                    .orientation(gtk4::Orientation::Vertical)
                    .spacing(1)
                    .hexpand(true)
                    .valign(gtk4::Align::Center)
                    .build();
                let ttl = gtk4::Label::builder()
                    .label(&item.title)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                ttl.add_css_class("neo-cmd-title");
                let sub = gtk4::Label::builder()
                    .label(&item.subtitle)
                    .xalign(0.0)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                sub.add_css_class("neo-cmd-sub");
                col.append(&ttl);
                col.append(&sub);
                hbox.append(&col);

                let badge = gtk4::Label::new(Some(&item.badge));
                badge.add_css_class("neo-kbd");
                badge.set_valign(gtk4::Align::Center);
                hbox.append(&badge);

                let row = gtk4::ListBoxRow::new();
                row.add_css_class("neo-cmd-row");
                row.set_widget_name(&format!("cmd-{act_idx}"));
                row.set_child(Some(&hbox));
                list_r.append(&row);

                if first_selectable.is_none() {
                    first_selectable = Some(row);
                }
            }

            if let Some(first) = first_selectable {
                list_r.select_row(Some(&first));
            }
        })
    };

    rebuild();

    {
        let rb = rebuild.clone();
        entry.connect_changed(move |_| rb());
    }

    // Category pill clicks
    let cat_btns_rc = Rc::new(cat_btns);
    for (cat, btn) in cat_btns_rc.iter() {
        let c = *cat;
        let active_c = active_cat.clone();
        let all_btns = cat_btns_rc.clone();
        let rb = rebuild.clone();
        let ent = entry.clone();
        btn.connect_clicked(move |_| {
            active_c.set(c);
            for (other_c, other_b) in all_btns.iter() {
                if *other_c == c {
                    other_b.add_css_class("neo-zone-pill-active");
                } else {
                    other_b.remove_css_class("neo-zone-pill-active");
                }
            }
            rb();
            let _ = ent.grab_focus();
        });
    }

    // Execute row helper
    let run_row: Rc<dyn Fn(&gtk4::ListBoxRow)> = {
        let acts = visible_actions.clone();
        let w = win.clone();
        Rc::new(move |row: &gtk4::ListBoxRow| {
            let name = row.widget_name();
            if let Some(idx_str) = name.strip_prefix("cmd-")
                && let Ok(idx) = idx_str.parse::<usize>()
                && let Some(act) = acts.borrow().get(idx).cloned()
            {
                w.close();
                act();
            }
        })
    };

    {
        let rr = run_row.clone();
        list.connect_row_activated(move |_, row| rr(row));
    }

    // Keyboard navigation (Up, Down, Enter, Escape, Ctrl+K)
    let key_ctl = gtk4::EventControllerKey::new();
    key_ctl.set_propagation_phase(gtk4::PropagationPhase::Capture);
    {
        let list_k = list.clone();
        let scroll_k = scroll.clone();
        let win_k = win.clone();
        let rr_k = run_row;
        key_ctl.connect_key_pressed(move |_, key, _, mods| {
            let ctrl = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK)
                || mods.contains(gtk4::gdk::ModifierType::META_MASK);
            if key == gtk4::gdk::Key::Escape
                || (ctrl && matches!(key, gtk4::gdk::Key::k | gtk4::gdk::Key::K))
            {
                win_k.close();
                return gtk4::glib::Propagation::Stop;
            }
            if matches!(key, gtk4::gdk::Key::Return | gtk4::gdk::Key::KP_Enter) {
                if let Some(sel) = list_k.selected_row() {
                    rr_k(&sel);
                }
                return gtk4::glib::Propagation::Stop;
            }
            if matches!(key, gtk4::gdk::Key::Down | gtk4::gdk::Key::Up) {
                let step = if key == gtk4::gdk::Key::Down { 1i32 } else { -1i32 };
                move_selection(&list_k, &scroll_k, step);
                return gtk4::glib::Propagation::Stop;
            }
            let _ = clear_box;
            gtk4::glib::Propagation::Proceed
        });
    }
    win.add_controller(key_ctl);

    win.present();
    let ent_focus = entry;
    gtk4::glib::idle_add_local_once(move || {
        let _ = ent_focus.grab_focus();
    });
}

fn move_selection(list: &gtk4::ListBox, scroll: &gtk4::ScrolledWindow, step: i32) {
    let mut selectable = Vec::new();
    let mut idx = 0;
    while let Some(r) = list.row_at_index(idx) {
        if r.is_selectable() {
            selectable.push(r);
        }
        idx += 1;
    }
    if selectable.is_empty() {
        return;
    }
    let cur_pos = list
        .selected_row()
        .and_then(|sel| selectable.iter().position(|r| r == &sel))
        .unwrap_or(0);
    let next_pos = if step > 0 {
        (cur_pos + 1).min(selectable.len() - 1)
    } else {
        cur_pos.saturating_sub(1)
    };
    let target = &selectable[next_pos];
    list.select_row(Some(target));

    if let Some(bounds) = target.compute_bounds(list) {
        let vadj = scroll.vadjustment();
        let top = f64::from(bounds.y());
        let bottom = top + f64::from(bounds.height());
        let view_top = vadj.value();
        let view_bottom = view_top + vadj.page_size();
        if top < view_top {
            vadj.set_value(top.max(0.0));
        } else if bottom > view_bottom {
            vadj.set_value((bottom - vadj.page_size()).max(0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::score_command_match;

    #[test]
    fn command_palette_fuzzy_scoring_orders_prefixes_and_filters_tokens() {
        let exact = score_command_match("logs", "Logs", "Stream output", "terminal").unwrap();
        let word_pref =
            score_command_match("logs", "View Logs: Architect", "Filter logs", "agent").unwrap();
        let kw_only =
            score_command_match("logs", "Server Room", "CLI checks", "diagnostics logs").unwrap();

        assert!(exact > word_pref);
        assert!(word_pref > kw_only);

        // Multi-token AND match succeeds when all tokens match across title/subtitle/keywords
        assert!(
            score_command_match(
                "codex logs",
                "View Logs: Agent 5 – Codex Worker",
                "Filter Live Logs stream",
                "logs stream"
            )
            .is_some()
        );

        // Unmatched token returns None
        assert!(score_command_match("nonexistentxyz", "Agents", "Squad", "workers").is_none());
    }
}
