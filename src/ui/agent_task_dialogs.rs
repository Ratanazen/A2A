//! Modals for creating/positioning custom AI agents (Codex, OpenCode, Agy, Claude, Gemini, Custom)
//! and adding prioritized/positioned tasks directly to an Agent or Role Position.

use crate::cli_adapter::detect_installed_providers;
use crate::models::{
    AgentProfile, AgentRole, AiProvider, CliMode, EffortLevel, SessionBackendType, TaskRecord,
    TaskStatus, new_id, now_ts,
};
use crate::runtime::AppRuntime;
use crate::ui::widgets::make_icon_btn;
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::rc::Rc;

// ============================================================================
// 1. ADD NEW AGENT MODAL (Multi-Provider + Position)
// ============================================================================

pub fn open_add_agent_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(760)
        .default_height(720)
        .title("Add New AI Agent (Codex / OpenCode / Agy / Custom)")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&body));
    toolbar.set_content(Some(&scroll));
    win.set_content(Some(&toolbar));

    // Detected local AI CLI status banner
    let agy_cfg = runtime.db.get_setting_or("cli_binary", "agy");
    let detected = detect_installed_providers(&agy_cfg);
    let summary_lines: Vec<String> = detected
        .iter()
        .map(|p| {
            if p.installed {
                format!("✓ {} ({})", p.provider.label(), p.resolved_path)
            } else {
                format!("✗ {} (not on PATH)", p.provider.label())
            }
        })
        .collect();
    let env_banner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    env_banner.add_css_class("neo-banner-info");
    env_banner.append(
        &gtk4::Label::builder()
            .label(format!("Detected Local AI Runners:\n{}", summary_lines.join("   |   ")))
            .wrap(true)
            .xalign(0.0)
            .build(),
    );
    body.append(&env_banner);

    let existing_agents = runtime.db.list_agent_profiles();
    let next_num = existing_agents.len() + 1;

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");

    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

    let name_entry = gtk4::Entry::builder()
        .text(format!("Agent {next_num} – Codex Worker"))
        .hexpand(true)
        .build();

    let providers = [
        AiProvider::Codex,
        AiProvider::OpenCode,
        AiProvider::Agy,
        AiProvider::Claude,
        AiProvider::Gemini,
        AiProvider::Custom,
    ];
    let prov_labels: Vec<&str> = providers.iter().map(AiProvider::label).collect();
    let prov_dd = gtk4::DropDown::from_strings(&prov_labels);
    // Default to Codex if installed, otherwise Agy
    let default_prov_idx = if detected
        .iter()
        .any(|d| d.provider == AiProvider::Codex && d.installed)
    {
        0
    } else {
        2
    };
    prov_dd.set_selected(default_prov_idx);

    let roles = [
        AgentRole::Developer,
        AgentRole::Architect,
        AgentRole::Tester,
        AgentRole::Reviewer,
    ];
    let role_labels = ["Developer", "Architect", "Tester / QA", "Reviewer"];
    let role_dd = gtk4::DropDown::from_strings(&role_labels);
    role_dd.set_selected(0);

    let pos_spin = gtk4::SpinButton::with_range(1.0, (next_num + 10) as f64, 1.0);
    pos_spin.set_value(next_num as f64);

    let bin_entry = gtk4::Entry::builder()
        .text(
            providers
                .get(default_prov_idx as usize)
                .copied()
                .unwrap_or(AiProvider::Agy)
                .default_binary(),
        )
        .placeholder_text("Binary name or path (e.g., codex, opencode, agy, aider)")
        .hexpand(true)
        .build();

    let model_picker = crate::ui::widgets::AccountModelPicker::new(runtime.clone());
    let model_entry = gtk4::Entry::builder()
        .text("")
        .placeholder_text("Custom model ID (blank for CLI default)")
        .hexpand(true)
        .visible(false)
        .build();
    let model_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    model_box.append(&model_picker.dropdown);
    model_box.append(&model_entry);

    let mode_opts = ["accept-edits", "plan", "auto"];
    let mode_dd = gtk4::DropDown::from_strings(&mode_opts);
    mode_dd.set_selected(0);

    let eff_opts = ["medium", "low", "high", "xhigh", "max"];
    let eff_dd = gtk4::DropDown::from_strings(&eff_opts);

    let auths = runtime.db.list_auth_profiles();
    let auth_names: Vec<String> = auths
        .iter()
        .map(|a| format!("{} ({})", a.name, a.verification_status.login_done_label()))
        .collect();
    let auth_refs: Vec<&str> = auth_names.iter().map(String::as_str).collect();
    let auth_dd = gtk4::DropDown::from_strings(&auth_refs);
    let init_prov = providers
        .get(default_prov_idx as usize)
        .copied()
        .unwrap_or(AiProvider::Agy);
    if let Some(a_idx) = auths
        .iter()
        .position(|a| a.auth_mode.matches_provider(init_prov) && a.verification_status.is_online())
        .or_else(|| auths.iter().position(|a| a.auth_mode.matches_provider(init_prov)))
    {
        auth_dd.set_selected(a_idx as u32);
    }
    let init_auth_id = auths
        .get(auth_dd.selected() as usize)
        .map(|a| a.profile_id.as_str())
        .unwrap_or("");
    model_picker.sync(init_prov, init_auth_id, init_prov.default_model());
    model_picker.dropdown.set_visible(init_prov != AiProvider::Custom);
    model_entry.set_visible(init_prov == AiProvider::Custom);
    model_picker.bind_to_selectors(
        &prov_dd,
        &auth_dd,
        providers.to_vec(),
        auths.clone(),
        Some(bin_entry.clone()),
    );

    let extra_entry = gtk4::Entry::builder()
        .placeholder_text("Optional extra CLI flags (for Custom CLI use {prompt} placeholder)")
        .hexpand(true)
        .build();

    let sandbox_chk = gtk4::CheckButton::with_label("CLI Sandbox");
    sandbox_chk.set_active(true);
    let wt_chk = gtk4::CheckButton::with_label("Isolate Git Worktree");
    wt_chk.set_active(true);
    let start_now_chk = gtk4::CheckButton::with_label("Start Agent Immediately");
    start_now_chk.set_active(true);

    grid.attach(&gtk4::Label::builder().label("Agent Name:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&name_entry, 1, 0, 3, 1);
    grid.attach(&gtk4::Label::builder().label("AI Provider:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&prov_dd, 1, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Role:").xalign(0.0).build(), 2, 1, 1, 1);
    grid.attach(&role_dd, 3, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Position (#):").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&pos_spin, 1, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("CLI Binary:").xalign(0.0).build(), 2, 2, 1, 1);
    grid.attach(&bin_entry, 3, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Model:").xalign(0.0).build(), 0, 3, 1, 1);
    grid.attach(&model_box, 1, 3, 3, 1);
    grid.attach(&gtk4::Label::builder().label("CLI Mode:").xalign(0.0).build(), 0, 4, 1, 1);
    grid.attach(&mode_dd, 1, 4, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Effort:").xalign(0.0).build(), 2, 4, 1, 1);
    grid.attach(&eff_dd, 3, 4, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Agy Account:").xalign(0.0).build(), 0, 5, 1, 1);
    grid.attach(&auth_dd, 1, 5, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Extra CLI Args:").xalign(0.0).build(), 0, 6, 1, 1);
    grid.attach(&extra_entry, 1, 6, 3, 1);
    card.append(&grid);

    let flags = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    flags.append(&sandbox_chk);
    flags.append(&wt_chk);
    flags.append(&start_now_chk);
    card.append(&flags);

    let sys_lbl = gtk4::Label::builder().label("System Instructions:").xalign(0.0).build();
    sys_lbl.add_css_class("neo-section-title");
    card.append(&sys_lbl);

    let sys_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    sys_tv.add_css_class("neo-code-editor");
    sys_tv.buffer().set_text(
        "Collaborate cleanly inside your isolated workspace. Never commit, push, reset git history, or print credentials.",
    );
    let sys_sc = gtk4::ScrolledWindow::builder().min_content_height(80).max_content_height(120).build();
    sys_sc.set_child(Some(&sys_tv));
    card.append(&sys_sc);
    body.append(&card);

    // Auto-update name prefix and custom entry visibility when provider changes
    let mp_vis = model_picker.dropdown.clone();
    let me_p = model_entry.clone();
    let ne_p = name_entry.clone();
    prov_dd.connect_selected_notify(move |dd| {
        let Some(&p) = providers.get(dd.selected() as usize) else {
            return;
        };
        mp_vis.set_visible(p != AiProvider::Custom);
        me_p.set_visible(p == AiProvider::Custom);
        let label_tag = match p {
            AiProvider::Agy => "Antigravity Agent",
            AiProvider::Codex => "Codex Worker",
            AiProvider::OpenCode => "OpenCode Worker",
            AiProvider::Claude => "Claude Worker",
            AiProvider::Gemini => "Gemini Worker",
            AiProvider::Custom => "Custom AI Worker",
        };
        ne_p.set_text(&format!("Agent {next_num} – {label_tag}"));
    });

    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::End)
        .build();
    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Cancel"), "Cancel", false);
    let create_btn = make_icon_btn(
        "list-add-symbolic",
        Some("Create Agent"),
        "Create custom AI agent profile",
        false,
    );
    create_btn.add_css_class("suggested-action");
    footer.append(&cancel_btn);
    footer.append(&create_btn);
    body.append(&footer);

    let win_c = win.clone();
    cancel_btn.connect_clicked(move |_| win_c.close());

    let win_ok = win.clone();
    create_btn.connect_clicked(move |_| {
        let display_name = name_entry.text().trim().to_string();
        if display_name.is_empty() {
            on_toast("Agent Name cannot be empty.");
            return;
        }
        let Some(&provider) = providers.get(prov_dd.selected() as usize) else {
            on_toast("Invalid AI Provider selection.");
            return;
        };
        let bin = bin_entry.text().trim().to_string();
        if provider == AiProvider::Custom && bin.is_empty() {
            on_toast("Custom AI CLI requires a binary name or path.");
            return;
        }
        let role = roles
            .get(role_dd.selected() as usize)
            .copied()
            .unwrap_or(AgentRole::Developer);
        let desired_pos = pos_spin.value() as u32;
        let auth_id = auths
            .get(auth_dd.selected() as usize)
            .map(|a| a.profile_id.clone())
            .unwrap_or_else(|| "account-a".into());

        let buf = sys_tv.buffer();
        let sys_inst = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        let agent_id = new_id(&format!("agent-{}", provider.as_str()));

        let raw_model = if provider == AiProvider::Custom {
            model_entry.text().trim().to_string()
        } else {
            model_picker.selected_model()
        };
        let effort = crate::models::sync_effort_for_model(
            &raw_model,
            EffortLevel::from_str(eff_opts.get(eff_dd.selected() as usize).copied().unwrap_or("medium")),
        );
        let profile = AgentProfile {
            agent_id: agent_id.clone(),
            role,
            display_name: display_name.clone(),
            provider,
            cli_binary: bin,
            extra_args: extra_entry.text().trim().to_string(),
            position: desired_pos,
            is_custom: true,
            model: raw_model,
            cli_mode: CliMode::from_str(mode_opts.get(mode_dd.selected() as usize).copied().unwrap_or("accept-edits")),
            effort,
            sandbox: sandbox_chk.is_active(),
            auth_profile_id: auth_id,
            session_backend: SessionBackendType::Subprocess,
            system_instructions: sys_inst,
            isolate_worktree: wt_chk.is_active(),
            enabled: true,
        };

        match runtime.db.insert_agent_at_position(profile, desired_pos) {
            Ok(saved) => {
                runtime
                    .bus
                    .publish(crate::events::AppEvent::AgentStateChanged(saved.agent_id.clone()));
                if start_now_chk.is_active() {
                    let rt_i = runtime.clone();
                    let aid_i = saved.agent_id.clone();
                    runtime.tokio_rt.spawn(async move {
                        let _ = rt_i.sessions.start_agent(&aid_i).await;
                    });
                }
                on_toast(&format!(
                    "Added {} ({}) at Position #{}.",
                    saved.display_name,
                    saved.provider.label(),
                    saved.position
                ));
                win_ok.close();
            }
            Err(e) => on_toast(&format!("Failed creating agent: {e}")),
        }
    });

    win.present();
}

// ============================================================================
// 2. ADD TASK TO AGENT / POSITION MODAL
// ============================================================================

pub fn open_add_task_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    preselect_agent_id: Option<&str>,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(760)
        .default_height(700)
        .title("Add Task to Agent / Position")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&body));
    toolbar.set_content(Some(&scroll));
    win.set_content(Some(&toolbar));

    let agents = runtime.db.list_agent_profiles();
    let tasks = runtime.db.list_tasks(None, None, None);

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");

    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

    let target_modes = [
        "Assign to Specific Agent",
        "Assign to Role Position (Any Idle Agent in Role)",
    ];
    let target_mode_dd = gtk4::DropDown::from_strings(&target_modes);

    let agent_labels: Vec<String> = agents
        .iter()
        .map(|a| format!("#{} {} [{}]", a.position, a.display_name, a.provider.as_str()))
        .collect();
    let agent_refs: Vec<&str> = agent_labels.iter().map(String::as_str).collect();
    let agent_dd = gtk4::DropDown::from_strings(&agent_refs);
    if let Some(pre) = preselect_agent_id
        && let Some(pos) = agents.iter().position(|a| a.agent_id == pre)
    {
        agent_dd.set_selected(pos as u32);
    }

    let roles = [
        AgentRole::Architect,
        AgentRole::Developer,
        AgentRole::Tester,
        AgentRole::Reviewer,
    ];
    let role_labels = [
        "Position: Architect",
        "Position: Developer",
        "Position: Tester / QA",
        "Position: Reviewer",
    ];
    let role_dd = gtk4::DropDown::from_strings(&role_labels);
    role_dd.set_selected(1);
    role_dd.set_sensitive(false);

    let a_dd_t = agent_dd.clone();
    let r_dd_t = role_dd.clone();
    target_mode_dd.connect_selected_notify(move |dd| {
        let specific = dd.selected() == 0;
        a_dd_t.set_sensitive(specific);
        r_dd_t.set_sensitive(!specific);
    });

    let title_entry = gtk4::Entry::builder()
        .placeholder_text("Short task title (e.g., Implement JWT parser or Write regression test)")
        .hexpand(true)
        .build();

    let prio_labels = [
        "Top of Queue (Critical • 100)",
        "High Priority (75)",
        "Normal Priority (50)",
        "Low Priority (25)",
    ];
    let prio_dd = gtk4::DropDown::from_strings(&prio_labels);
    prio_dd.set_selected(1);

    let prio_spin = gtk4::SpinButton::with_range(1.0, 500.0, 5.0);
    prio_spin.set_value(75.0);
    let ps_c = prio_spin.clone();
    prio_dd.connect_selected_notify(move |dd| {
        let val = match dd.selected() {
            0 => 100.0,
            1 => 75.0,
            2 => 50.0,
            _ => 25.0,
        };
        ps_c.set_value(val);
    });

    // Dependency / Queue Chain Position selector
    let mut dep_ids: Vec<Option<String>> = vec![None];
    let mut dep_labels: Vec<String> = vec!["(No Dependency — Ready Immediately)".into()];
    for t in tasks.iter().filter(|t| t.status != TaskStatus::Cancelled).take(40) {
        dep_ids.push(Some(t.task_id.clone()));
        dep_labels.push(format!("After {} — {} ({})", t.task_id, t.title, t.status.as_str()));
    }
    let dep_refs: Vec<&str> = dep_labels.iter().map(String::as_str).collect();
    let dep_dd = gtk4::DropDown::from_strings(&dep_refs);

    let timeout_spin = gtk4::SpinButton::with_range(10.0, 3600.0, 10.0);
    timeout_spin.set_value(
        runtime
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180.0),
    );
    let retries_spin = gtk4::SpinButton::with_range(0.0, 10.0, 1.0);
    retries_spin.set_value(
        runtime
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2.0),
    );

    grid.attach(&gtk4::Label::builder().label("Target Mode:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&target_mode_dd, 1, 0, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Target Agent:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&agent_dd, 1, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Role Position:").xalign(0.0).build(), 2, 1, 1, 1);
    grid.attach(&role_dd, 3, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Task Title:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&title_entry, 1, 2, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Queue Position:").xalign(0.0).build(), 0, 3, 1, 1);
    grid.attach(&prio_dd, 1, 3, 2, 1);
    grid.attach(&prio_spin, 3, 3, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Run After Task:").xalign(0.0).build(), 0, 4, 1, 1);
    grid.attach(&dep_dd, 1, 4, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Timeout (s):").xalign(0.0).build(), 0, 5, 1, 1);
    grid.attach(&timeout_spin, 1, 5, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Max Retries:").xalign(0.0).build(), 2, 5, 1, 1);
    grid.attach(&retries_spin, 3, 5, 1, 1);
    card.append(&grid);

    let appr_chk = gtk4::CheckButton::with_label("Require Human Approval Gate before execution");
    appr_chk.set_active(!runtime.db.is_auto_permission());
    let auto_start_chk = gtk4::CheckButton::with_label("Auto-start target agent(s) if stopped");
    auto_start_chk.set_active(true);

    let chk_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    chk_row.append(&appr_chk);
    chk_row.append(&auto_start_chk);
    card.append(&chk_row);

    let desc_lbl = gtk4::Label::builder().label("Task Instructions (Required):").xalign(0.0).build();
    desc_lbl.add_css_class("neo-section-title");
    card.append(&desc_lbl);
    let desc_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    desc_tv.add_css_class("neo-code-editor");
    let desc_sc = gtk4::ScrolledWindow::builder().min_content_height(110).max_content_height(160).build();
    desc_sc.set_child(Some(&desc_tv));
    card.append(&desc_sc);

    let ac_lbl = gtk4::Label::builder().label("Acceptance Criteria (Optional):").xalign(0.0).build();
    ac_lbl.add_css_class("neo-section-title");
    card.append(&ac_lbl);
    let ac_entry = gtk4::Entry::builder()
        .placeholder_text("e.g., Unit tests pass and diff reviewed with zero secret leaks")
        .hexpand(true)
        .build();
    card.append(&ac_entry);
    body.append(&card);

    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::End)
        .build();
    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Cancel"), "Cancel", false);
    let add_btn = make_icon_btn(
        "list-add-symbolic",
        Some("Add Task to Queue"),
        "Queue task for selected agent(s)",
        false,
    );
    add_btn.add_css_class("suggested-action");
    footer.append(&cancel_btn);
    footer.append(&add_btn);
    body.append(&footer);

    let win_c = win.clone();
    cancel_btn.connect_clicked(move |_| win_c.close());

    let win_ok = win.clone();
    add_btn.connect_clicked(move |_| {
        let d_buf = desc_tv.buffer();
        let desc = d_buf.text(&d_buf.start_iter(), &d_buf.end_iter(), false).to_string();
        if desc.trim().is_empty() {
            on_toast("Task Instructions cannot be empty.");
            return;
        }
        let title = if title_entry.text().trim().is_empty() {
            desc.trim()
                .lines()
                .next()
                .unwrap_or("Agent Task")
                .chars()
                .take(70)
                .collect()
        } else {
            title_entry.text().trim().to_string()
        };

        let specific_agent = target_mode_dd.selected() == 0;
        let (owner_agent_id, target_role) = if specific_agent {
            let Some(ag) = agents.get(agent_dd.selected() as usize) else {
                on_toast("No target agent selected.");
                return;
            };
            (ag.agent_id.clone(), ag.role)
        } else {
            (
                String::new(),
                roles
                    .get(role_dd.selected() as usize)
                    .copied()
                    .unwrap_or(AgentRole::Developer),
            )
        };

        let deps = match dep_ids.get(dep_dd.selected() as usize).and_then(|o| o.clone()) {
            Some(d) => vec![d],
            None => Vec::new(),
        };

        let proj_path = runtime.db.get_setting_or("project_path", ".");
        let task = TaskRecord {
            task_id: new_id("TSK"),
            title,
            description: desc,
            shared_instructions: String::new(),
            acceptance_criteria: ac_entry.text().trim().to_string(),
            priority: prio_spin.value() as i64,
            owner_agent_id: owner_agent_id.clone(),
            target_role,
            workflow_id: None,
            workflow_stage: String::new(),
            status: TaskStatus::Pending,
            require_approval: appr_chk.is_active(),
            timeout_seconds: timeout_spin.value() as u64,
            max_retries: retries_spin.value() as u32,
            retry_count: 0,
            dependencies: deps,
            project_path: proj_path,
            worktree_path: String::new(),
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
            started_at: None,
            completed_at: None,
        };

        match runtime.db.create_task(task) {
            Ok(created) => {
                if auto_start_chk.is_active() {
                    let rt_i = runtime.clone();
                    let oid = owner_agent_id.clone();
                    let role = target_role;
                    runtime.tokio_rt.spawn(async move {
                        if !oid.is_empty() {
                            let _ = rt_i.sessions.start_agent(&oid).await;
                        } else {
                            for p in rt_i.db.list_agent_profiles() {
                                if p.enabled && p.role == role {
                                    let _ = rt_i.sessions.start_agent(&p.agent_id).await;
                                }
                            }
                        }
                    });
                }
                if created.require_approval {
                    runtime.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
                }
                runtime.sessions.notify_queue_changed();
                runtime
                    .bus
                    .publish(crate::events::AppEvent::TaskUpdated(created.task_id.clone()));
                on_toast(&format!(
                    "Added task {} ({}) -> target: {}.",
                    created.task_id,
                    created.status.as_str(),
                    if created.owner_agent_id.is_empty() {
                        format!("Position: {}", created.target_role.short_name())
                    } else {
                        created.owner_agent_id
                    }
                ));
                win_ok.close();
            }
            Err(e) => on_toast(&format!("Failed creating task: {e}")),
        }
    });

    win.present();
}
