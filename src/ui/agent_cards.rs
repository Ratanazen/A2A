//! Compact agent cards for the unified dashboard. Each card keeps only the
//! essential information visible and exposes Open / Run / Stop / More actions.

use crate::models::{AgentStatus, format_token_count};
use crate::runtime::AppRuntime;
use crate::ui::widgets::{make_icon_btn, make_pill, make_status_dot, status_pill_class};
use gtk4::prelude::*;
use std::rc::Rc;

#[derive(Clone)]
pub struct AgentCardActions {
    pub on_open: Rc<dyn Fn(&str)>,
    pub on_logs: Rc<dyn Fn(&str)>,
    pub on_edit: Rc<dyn Fn(&str)>,
    pub on_assign: Rc<dyn Fn(&str)>,
    pub on_add: Rc<dyn Fn()>,
    pub on_toast: Rc<dyn Fn(&str)>,
}

pub fn rebuild_cards(
    container: &gtk4::FlowBox,
    runtime: &AppRuntime,
    selected_agent: Option<&str>,
    actions: &AgentCardActions,
) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
    let profiles = runtime.db.list_agent_profiles();
    if profiles.is_empty() {
        let empty = gtk4::Label::builder()
            .label("No agents configured. Add an agent to start building.")
            .xalign(0.0)
            .build();
        empty.add_css_class("neo-muted");
        container.insert(&empty, -1);
        return;
    }
    for profile in profiles {
        let state = runtime.sessions.get_state(&profile.agent_id);
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
        card.add_css_class("neo-agent-card");
        card.set_width_request(215);
        if selected_agent == Some(profile.agent_id.as_str()) {
            card.add_css_class("neo-agent-card-selected");
        }

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        header.append(&make_status_dot(state.status));
        let num = gtk4::Label::new(Some(&format!("#{}", profile.position)));
        num.add_css_class("neo-agent-number");
        let name = gtk4::Label::builder()
            .label(&profile.display_name)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        name.add_css_class("neo-agent-name");
        name.set_tooltip_text(Some(&format!(
            "{} • {} • model {}",
            profile.display_name,
            profile.role.short_name(),
            if profile.model.is_empty() {
                "agent default"
            } else {
                &profile.model
            }
        )));
        let role = gtk4::Label::new(Some(profile.role.short_name()));
        role.add_css_class("neo-agent-role");
        header.append(&num);
        header.append(&name);
        header.append(&role);
        card.append(&header);

        let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        let status = make_pill(state.status.label(), status_pill_class(state.status));
        status_row.append(&status);
        if state.status == AgentStatus::Running {
            let spinner = gtk4::Spinner::new();
            spinner.set_size_request(14, 14);
            spinner.start();
            status_row.append(&spinner);
            if state.step_count > 0 {
                let step = gtk4::Label::new(Some(&format!("Step {}", state.step_count)));
                step.add_css_class("neo-muted");
                status_row.append(&step);
            }
        }
        let tokens = gtk4::Label::new(Some(&format_token_count(state.total_tokens)));
        tokens.add_css_class("neo-muted");
        tokens.set_hexpand(true);
        tokens.set_xalign(1.0);
        status_row.append(&tokens);
        card.append(&status_row);

        let task_text = if state.current_task_title.trim().is_empty() {
            "Idle".to_string()
        } else {
            state.current_task_title.clone()
        };
        let task = gtk4::Label::builder()
            .label(task_text)
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(30)
            .build();
        task.add_css_class(if state.current_task_title.trim().is_empty() {
            "neo-agent-task-idle"
        } else {
            "neo-agent-task"
        });
        card.append(&task);

        let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let open_btn = make_icon_btn(
            "document-open-symbolic",
            Some("Open"),
            "Open agent details",
            true,
        );
        let open_cb = actions.on_open.clone();
        let aid_open = profile.agent_id.clone();
        open_btn.connect_clicked(move |_| open_cb(&aid_open));
        buttons.append(&open_btn);

        let run_btn = make_icon_btn(
            "media-playback-start-symbolic",
            Some("Run"),
            "Start or resume this agent worker",
            true,
        );
        run_btn.set_sensitive(!matches!(state.status, AgentStatus::Running));
        let rt_run = runtime.clone();
        let toast_run = actions.on_toast.clone();
        let aid_run = profile.agent_id.clone();
        run_btn.connect_clicked(move |_| {
            let rt = rt_run.clone();
            let aid = aid_run.clone();
            let toast = toast_run.clone();
            let (tx, rx) = async_channel::bounded::<String>(1);
            rt.tokio_rt.spawn(async move {
                let current = rt.sessions.get_state(&aid).status;
                let msg = if matches!(current, AgentStatus::Paused | AgentStatus::PausedRateLimit) {
                    match rt.sessions.resume_agent(&aid).await {
                        Ok(()) => format!("Resumed {aid}."),
                        Err(e) => e,
                    }
                } else {
                    match rt.sessions.start_agent(&aid).await {
                        Ok(()) => format!("Agent worker {aid} started; waiting for a ready task."),
                        Err(e) => e,
                    }
                };
                let _ = tx.send(msg).await;
            });
            gtk4::glib::spawn_future_local(async move {
                if let Ok(msg) = rx.recv().await {
                    toast(&msg);
                }
            });
        });
        buttons.append(&run_btn);

        let stop_btn = make_icon_btn(
            "media-playback-stop-symbolic",
            Some("Stop"),
            "Stop agent process",
            true,
        );
        stop_btn.set_sensitive(!matches!(state.status, AgentStatus::Stopped));
        let rt_stop = runtime.clone();
        let toast_stop = actions.on_toast.clone();
        let aid_stop = profile.agent_id.clone();
        stop_btn.connect_clicked(move |_| {
            let rt = rt_stop.clone();
            let aid = aid_stop.clone();
            let toast = toast_stop.clone();
            let (tx, rx) = async_channel::bounded::<String>(1);
            rt.tokio_rt.spawn(async move {
                rt.sessions.stop_agent(&aid).await;
                let _ = tx.send(format!("Stopped {aid}.")).await;
            });
            gtk4::glib::spawn_future_local(async move {
                if let Ok(msg) = rx.recv().await {
                    toast(&msg);
                }
            });
        });
        buttons.append(&stop_btn);

        let more = gtk4::MenuButton::new();
        let more_ico = gtk4::Image::from_icon_name("view-more-symbolic");
        more_ico.set_pixel_size(15);
        more.set_child(Some(&more_ico));
        more.add_css_class("neo-btn-mini");
        more.add_css_class("neo-icon-btn");
        more.set_tooltip_text(Some("More actions"));
        let popover = gtk4::Popover::new();
        let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        menu.set_margin_top(6);
        menu.set_margin_bottom(6);
        menu.set_margin_start(6);
        menu.set_margin_end(6);
        let logs_btn = make_icon_btn(
            "utilities-terminal-symbolic",
            Some("View Logs"),
            "Open live logs for this agent",
            false,
        );
        logs_btn.add_css_class("flat");
        let cb = actions.on_logs.clone();
        let aid = profile.agent_id.clone();
        let pop = popover.clone();
        logs_btn.connect_clicked(move |_| {
            pop.popdown();
            cb(&aid);
        });
        let edit_btn = make_icon_btn(
            "document-edit-symbolic",
            Some("Edit Agent"),
            "Edit agent name, role, CLI, and model",
            false,
        );
        edit_btn.add_css_class("flat");
        let cb = actions.on_edit.clone();
        let aid = profile.agent_id.clone();
        let pop = popover.clone();
        edit_btn.connect_clicked(move |_| {
            pop.popdown();
            cb(&aid);
        });
        let assign_btn = make_icon_btn(
            "list-add-symbolic",
            Some("Assign Task"),
            "Assign a new task to this agent",
            false,
        );
        assign_btn.add_css_class("flat");
        let cb = actions.on_assign.clone();
        let aid = profile.agent_id.clone();
        let pop = popover.clone();
        assign_btn.connect_clicked(move |_| {
            pop.popdown();
            cb(&aid);
        });
        let toggle_btn = make_icon_btn(
            if profile.enabled {
                "process-stop-symbolic"
            } else {
                "object-select-symbolic"
            },
            Some(if profile.enabled {
                "Disable Agent"
            } else {
                "Enable Agent"
            }),
            "Toggle agent enabled status",
            false,
        );
        toggle_btn.add_css_class("flat");
        {
            let rt_t = runtime.clone();
            let prof_t = profile.clone();
            let toast_t = actions.on_toast.clone();
            let pop = popover.clone();
            toggle_btn.connect_clicked(move |btn| {
                pop.popdown();
                toggle_agent_enabled(btn, &rt_t, &prof_t, &toast_t);
            });
        }
        menu.append(&logs_btn);
        menu.append(&edit_btn);
        menu.append(&assign_btn);
        menu.append(&toggle_btn);
        popover.set_child(Some(&menu));
        more.set_popover(Some(&popover));
        buttons.append(&more);
        card.append(&buttons);

        container.insert(&card, -1);
    }

    let add_card = make_icon_btn(
        "list-add-symbolic",
        Some("Add Agent"),
        "Create an additional agent profile",
        false,
    );
    add_card.add_css_class("neo-agent-add");
    let on_add = actions.on_add.clone();
    add_card.connect_clicked(move |_| on_add());
    container.insert(&add_card, -1);
}

pub fn toggle_agent_enabled(
    widget: &impl IsA<gtk4::Widget>,
    runtime: &AppRuntime,
    profile: &crate::models::AgentProfile,
    on_toast: &Rc<dyn Fn(&str)>,
) {
    let next_enabled = !profile.enabled;
    let rt_i = runtime.clone();
    let prof_i = profile.clone();
    let toast_i = on_toast.clone();
    let apply: Rc<dyn Fn()> = Rc::new(move || {
        let mut updated = prof_i.clone();
        updated.enabled = next_enabled;
        match rt_i.db.upsert_agent_profile(&updated) {
            Ok(()) => {
                rt_i.bus
                    .publish(crate::events::AppEvent::AgentStateChanged(
                        updated.agent_id.clone(),
                    ));
                toast_i(&format!(
                    "{} {}.",
                    if next_enabled { "Enabled" } else { "Disabled" },
                    updated.display_name
                ));
            }
            Err(e) => toast_i(&format!("Failed updating agent: {e}")),
        }
    });
    if !next_enabled
        && let Some(win) = widget.root().and_then(|r| r.downcast::<gtk4::Window>().ok())
    {
        crate::ui::widgets::confirm_action(
            &win,
            "Disable agent?",
            &format!(
                "Disable '{}' so it stops claiming new queued tasks?",
                profile.display_name
            ),
            "Disable",
            apply,
        );
    } else {
        apply();
    }
}
