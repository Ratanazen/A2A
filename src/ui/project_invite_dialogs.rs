//! Modals for adding/switching saved projects and sending/exporting A2A Work Invites.

use crate::models::{AgentRole, ProjectRecord, WorkInvite, new_id, now_ts};
use crate::runtime::AppRuntime;
use crate::ui::widgets::make_icon_btn;
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::path::Path;
use std::rc::Rc;

// ============================================================================
// 1. ADD PROJECT MODAL
// ============================================================================

pub fn open_add_project_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(680)
        .default_height(460)
        .title("Add Project Workspace")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    toolbar.set_content(Some(&body));
    win.set_content(Some(&toolbar));

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");

    let grid = gtk4::Grid::builder().column_spacing(10).row_spacing(8).build();
    let path_entry = gtk4::Entry::builder()
        .placeholder_text("/path/to/your/project")
        .hexpand(true)
        .build();
    let browse_btn = make_icon_btn(
        "folder-open-symbolic",
        Some("Browse Folder"),
        "Choose an existing workspace directory",
        false,
    );
    let name_entry = gtk4::Entry::builder()
        .placeholder_text("Project Name (auto-filled from folder)")
        .hexpand(true)
        .build();
    let desc_entry = gtk4::Entry::builder()
        .placeholder_text("Optional short project description")
        .hexpand(true)
        .build();
    let preview_lbl = gtk4::Label::builder()
        .label("Choose an existing directory to inspect its Git repository & branch status.")
        .xalign(0.0)
        .wrap(true)
        .build();
    preview_lbl.add_css_class("neo-mono");

    let update_preview = {
        let gm = runtime.git.clone();
        let pe = path_entry.clone();
        let ne = name_entry.clone();
        let pl = preview_lbl.clone();
        Rc::new(move || {
            let p = pe.text().trim().to_string();
            if p.is_empty() {
                pl.set_text("Choose an existing directory to inspect its Git repository & branch status.");
                return;
            }
            let ws = gm.inspect_workspace(&p);
            if ne.text().trim().is_empty() && !ws.project_name.is_empty() {
                ne.set_text(&ws.project_name);
            }
            if !ws.exists {
                pl.set_text(&format!("Directory does not exist: {}", ws.project_path));
            } else if ws.is_git_repo {
                pl.set_text(&format!(
                    "Git Repository ✓  |  Branch: {}  |  HEAD: {}  |  Dirty: {}  |  Untracked: {}",
                    ws.branch,
                    if ws.head_commit.is_empty() { "unborn" } else { &ws.head_commit },
                    ws.dirty_files.len(),
                    ws.untracked_files.len()
                ));
            } else {
                pl.set_text("Directory exists (not a Git repo yet — read/inspect supported; worktrees require Git).");
            }
        })
    };

    let win_b = win.clone();
    let pe_b = path_entry.clone();
    let ne_b = name_entry.clone();
    let up_b = update_preview.clone();
    browse_btn.connect_clicked(move |_| {
        let dlg = gtk4::FileDialog::builder().title("Select Project Folder").build();
        let pe_c = pe_b.clone();
        let ne_c = ne_b.clone();
        let up_c = up_b.clone();
        dlg.select_folder(Some(&win_b), gtk4::gio::Cancellable::NONE, move |res| {
            if let Ok(f) = res
                && let Some(path) = f.path()
            {
                pe_c.set_text(&path.to_string_lossy());
                if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                    ne_c.set_text(fname);
                }
                up_c();
            }
        });
    });

    let up_ch = update_preview;
    path_entry.connect_changed(move |_| up_ch());

    let set_active_chk = gtk4::CheckButton::with_label("Set as Active Workspace Immediately");
    set_active_chk.set_active(true);

    grid.attach(&gtk4::Label::builder().label("Project Path:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&path_entry, 1, 0, 1, 1);
    grid.attach(&browse_btn, 2, 0, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Project Name:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&name_entry, 1, 1, 2, 1);
    grid.attach(&gtk4::Label::builder().label("Description:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&desc_entry, 1, 2, 2, 1);
    card.append(&grid);
    card.append(&preview_lbl);
    card.append(&set_active_chk);
    body.append(&card);

    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::End)
        .build();
    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Cancel"), "Cancel", false);
    let save_btn = make_icon_btn(
        "list-add-symbolic",
        Some("Add Project"),
        "Add project workspace and switch if checked",
        false,
    );
    save_btn.add_css_class("suggested-action");
    footer.append(&cancel_btn);
    footer.append(&save_btn);
    body.append(&footer);

    let win_c = win.clone();
    cancel_btn.connect_clicked(move |_| win_c.close());

    let win_ok = win.clone();
    save_btn.connect_clicked(move |_| {
        let raw_path = path_entry.text().trim().to_string();
        if raw_path.is_empty() || !Path::new(&raw_path).is_dir() {
            on_toast(&format!("Project directory does not exist: {raw_path}"));
            return;
        }
        let canon = Path::new(&raw_path)
            .canonicalize()
            .unwrap_or_else(|_| Path::new(&raw_path).to_path_buf())
            .to_string_lossy()
            .into_owned();
        let name = if name_entry.text().trim().is_empty() {
            Path::new(&canon)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Project")
                .to_string()
        } else {
            name_entry.text().trim().to_string()
        };
        let now = now_ts();
        let res = runtime.db.upsert_project(&ProjectRecord {
            project_id: new_id("PRJ"),
            name,
            path: canon.clone(),
            description: desc_entry.text().trim().to_string(),
            added_at: now,
            last_opened_at: now,
        });
        match res {
            Ok(saved) => {
                if set_active_chk.is_active() {
                    let _ = runtime.db.set_active_project(&saved.project_id);
                }
                runtime.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                runtime.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                on_toast(&format!("Added project '{}' ({}).", saved.name, saved.path));
                win_ok.close();
            }
            Err(e) => on_toast(&format!("Failed adding project: {e}")),
        }
    });

    win.present();
}

// ============================================================================
// 2. WORK INVITE MODAL (Invite Agents / Collaborators to a Project)
// ============================================================================

pub fn open_work_invite_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    preselect_project_id: Option<&str>,
    preselect_agent_id: Option<&str>,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(780)
        .default_height(700)
        .title("Work Invite — Invite Agents to Project")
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

    let banner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    banner.add_css_class("neo-banner-info");
    banner.append(
        &gtk4::Label::builder()
            .label("Invite one or more AI agents (Antigravity, Codex, OpenCode, or Custom) into a Project Workspace with an explicit role, worktree isolation, and safety gate.")
            .wrap(true)
            .xalign(0.0)
            .build(),
    );
    body.append(&banner);

    let projects = runtime.db.list_projects();
    if projects.is_empty() {
        body.append(&gtk4::Label::new(Some("Add a project first before sending work invites.")));
        win.present();
        return;
    }

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");

    let active_path = runtime.db.get_setting_or("project_path", "");
    let proj_labels: Vec<String> = projects
        .iter()
        .map(|p| format!("{} — {}", p.name, p.path))
        .collect();
    let proj_refs: Vec<&str> = proj_labels.iter().map(String::as_str).collect();
    let proj_dd = gtk4::DropDown::from_strings(&proj_refs);
    if let Some(pid) = preselect_project_id
        && let Some(pos) = projects.iter().position(|p| p.project_id == pid)
    {
        proj_dd.set_selected(pos as u32);
    } else if let Some(pos) = projects.iter().position(|p| p.path == active_path) {
        proj_dd.set_selected(pos as u32);
    }

    let roles = [
        AgentRole::Developer,
        AgentRole::Architect,
        AgentRole::Tester,
        AgentRole::Reviewer,
    ];
    let role_labels = ["Developer", "Architect", "Tester / QA", "Reviewer"];
    let role_dd = gtk4::DropDown::from_strings(&role_labels);

    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();
    grid.attach(&gtk4::Label::builder().label("Project Workspace:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&proj_dd, 1, 0, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Invited Role:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&role_dd, 1, 1, 1, 1);
    card.append(&grid);

    // Agent multi-select checkboxes
    let ag_lbl = gtk4::Label::builder().label("Select Agent(s) to Invite:").xalign(0.0).build();
    ag_lbl.add_css_class("neo-section-title");
    card.append(&ag_lbl);

    let agents_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    let mut agent_checks = Vec::new();
    for a in runtime.db.list_agent_profiles() {
        let label = format!(
            "#{} {}  [{} • {}]",
            a.position,
            a.display_name,
            a.provider.label(),
            a.role.short_name()
        );
        let chk = gtk4::CheckButton::with_label(&label);
        let checked = preselect_agent_id
            .map(|id| id == a.agent_id)
            .unwrap_or(a.enabled && a.agent_id == "developer");
        chk.set_active(checked);
        agents_box.append(&chk);
        agent_checks.push((a.agent_id, chk));
    }
    card.append(&agents_box);

    let iso_chk = gtk4::CheckButton::with_label("Isolate Git Worktree for invited agent(s)");
    iso_chk.set_active(true);
    let appr_chk = gtk4::CheckButton::with_label("Require Human Approval Gate on tasks");
    appr_chk.set_active(!runtime.db.is_auto_permission());
    let auto_join_chk = gtk4::CheckButton::with_label("Auto-Accept & Join Immediately (start worktree & enroll)");
    auto_join_chk.set_active(true);
    let onboard_task_chk = gtk4::CheckButton::with_label("Create Onboarding Task from Invite Brief");
    onboard_task_chk.set_active(true);

    card.append(&iso_chk);
    card.append(&appr_chk);
    card.append(&auto_join_chk);
    card.append(&onboard_task_chk);

    let scope_lbl = gtk4::Label::builder().label("Work Scope / Invitation Brief:").xalign(0.0).build();
    scope_lbl.add_css_class("neo-section-title");
    card.append(&scope_lbl);
    let scope_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    scope_tv.add_css_class("neo-code-editor");
    scope_tv.buffer().set_text(
        "Inspect the project repository and collaborate with existing team agents within your invited role.",
    );
    let scope_sc = gtk4::ScrolledWindow::builder().min_content_height(90).max_content_height(130).build();
    scope_sc.set_child(Some(&scope_tv));
    card.append(&scope_sc);
    body.append(&card);

    // Shareable Invite Brief card (zero secrets)
    let share_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    share_card.add_css_class("neo-card-subtle");
    let sh_hdr = gtk4::Label::builder().label("Shareable Work Invite Summary (Zero Secrets)").xalign(0.0).build();
    sh_hdr.add_css_class("neo-section-title");
    share_card.append(&sh_hdr);
    let share_tv = gtk4::TextView::builder()
        .editable(false)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .build();
    share_tv.add_css_class("neo-terminal");
    let share_sc = gtk4::ScrolledWindow::builder().min_content_height(75).max_content_height(110).build();
    share_sc.set_child(Some(&share_tv));
    share_card.append(&share_sc);
    body.append(&share_card);

    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::End)
        .build();
    let copy_btn = make_icon_btn(
        "edit-copy-symbolic",
        Some("Copy Invite Brief"),
        "Copy A2A work invite brief to clipboard",
        false,
    );
    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Close"), "Close modal", false);
    let send_btn = make_icon_btn(
        "mail-send-symbolic",
        Some("Send Work Invite"),
        "Send A2A work invite to selected agents",
        false,
    );
    send_btn.add_css_class("suggested-action");
    footer.append(&copy_btn);
    footer.append(&cancel_btn);
    footer.append(&send_btn);
    body.append(&footer);

    let refresh_preview: Rc<dyn Fn()> = {
        let projects = projects.clone();
        let proj_dd = proj_dd.clone();
        let role_dd = role_dd.clone();
        let agent_checks = agent_checks.clone();
        let iso_chk = iso_chk.clone();
        let appr_chk = appr_chk.clone();
        let scope_tv = scope_tv.clone();
        let share_tv = share_tv.clone();
        Rc::new(move || {
            let Some(p) = projects.get(proj_dd.selected() as usize) else {
                return;
            };
            let role = roles
                .get(role_dd.selected() as usize)
                .copied()
                .unwrap_or(AgentRole::Developer);
            let sel: Vec<String> = agent_checks
                .iter()
                .filter(|(_, c)| c.is_active())
                .map(|(id, _)| id.clone())
                .collect();
            let sb = scope_tv.buffer();
            let scope = sb.text(&sb.start_iter(), &sb.end_iter(), false);
            let txt = format!(
                "NEO A2A WORK INVITE\nProject: {} ({})\nInvited Agents: {}\nRole: {}\nWorktree Isolation: {}  |  Approval Gate: {}\nBrief: {}",
                p.name,
                p.path,
                if sel.is_empty() { "none".into() } else { sel.join(", ") },
                role.short_name(),
                iso_chk.is_active(),
                appr_chk.is_active(),
                scope.trim()
            );
            share_tv.buffer().set_text(&txt);
        })
    };
    refresh_preview();
    let rp1 = refresh_preview.clone();
    proj_dd.connect_selected_notify(move |_| rp1());
    let rp2 = refresh_preview.clone();
    role_dd.connect_selected_notify(move |_| rp2());
    for (_, chk) in &agent_checks {
        let rp = refresh_preview.clone();
        chk.connect_toggled(move |_| rp());
    }
    let rp3 = refresh_preview.clone();
    iso_chk.connect_toggled(move |_| rp3());
    let rp4 = refresh_preview;
    scope_tv.buffer().connect_changed(move |_| rp4());

    let share_tv_cp = share_tv.clone();
    let toast_cp = on_toast.clone();
    copy_btn.connect_clicked(move |_| {
        let b = share_tv_cp.buffer();
        let text = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
        if let Some(display) = gtk4::gdk::Display::default() {
            display.clipboard().set_text(&text);
            toast_cp("Copied Work Invite summary to clipboard.");
        }
    });

    let win_c = win.clone();
    cancel_btn.connect_clicked(move |_| win_c.close());

    let win_ok = win.clone();
    send_btn.connect_clicked(move |btn| {
        let selected: Vec<String> = agent_checks
            .iter()
            .filter(|(_, c)| c.is_active())
            .map(|(id, _)| id.clone())
            .collect();
        if selected.is_empty() {
            on_toast("Select at least one agent to invite.");
            return;
        }
        let Some(proj) = projects.get(proj_dd.selected() as usize).cloned() else {
            on_toast("Select a valid project folder first.");
            return;
        };
        let role = roles
            .get(role_dd.selected() as usize)
            .copied()
            .unwrap_or(AgentRole::Developer);
        let sb = scope_tv.buffer();
        let scope = sb.text(&sb.start_iter(), &sb.end_iter(), false).to_string();
        let iso = iso_chk.is_active();
        let appr = appr_chk.is_active();
        let auto_join = auto_join_chk.is_active();
        let onboard = onboard_task_chk.is_active();

        btn.set_sensitive(false);
        let (tx, rx) = async_channel::bounded::<(usize, String)>(1);
        let orch = runtime.orchestrator.clone();
        runtime.tokio_rt.spawn(async move {
            let mut sent = Vec::new();
            let mut err_msg = String::new();
            for aid in selected {
                match orch
                    .send_work_invite(
                        &proj.project_id,
                        &aid,
                        role,
                        &scope,
                        iso,
                        appr,
                        auto_join,
                        onboard,
                    )
                    .await
                {
                    Ok(inv) => sent.push(inv),
                    Err(e) => err_msg = e.to_string(),
                }
            }
            let msg = if sent.is_empty() {
                format!("Invite failed: {err_msg}")
            } else {
                format!(
                    "Sent {} work invite(s) to '{}' ({}).",
                    sent.len(),
                    proj.name,
                    if auto_join { "joined immediately" } else { "pending accept" }
                )
            };
            let _ = tx.send((sent.len(), msg)).await;
        });

        let bc = btn.clone();
        let wc = win_ok.clone();
        let tc = on_toast.clone();
        gtk4::glib::spawn_future_local(async move {
            if let Ok((cnt, msg)) = rx.recv().await {
                bc.set_sensitive(true);
                tc(&msg);
                if cnt > 0 {
                    wc.close();
                }
            }
        });
    });

    win.present();
}

pub fn format_invite_line(inv: &WorkInvite) -> String {
    format!(
        "{} | {} ({}) -> {}",
        inv.invite_id,
        inv.agent_id,
        inv.role.short_name(),
        inv.status.label()
    )
}
