//! Interactive Game Modals: Achievements & Project Milestones, and Task Result Review.

use crate::game_state::compute_level_info;
use crate::models::{TaskRecord, TaskStatus};
use crate::runtime::AppRuntime;
use crate::ui::widgets::{make_icon_btn, make_pill};
use chrono::{DateTime, Local};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::rc::Rc;

pub fn open_achievements_milestones_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let _ = runtime.progression.reconcile_from_backend();

    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(840)
        .default_height(720)
        .title("Rewards, Coins, Upgrades, Milestones & Achievements")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(14)
        .margin_top(16)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&body));
    toolbar.set_content(Some(&scroll));
    win.set_content(Some(&toolbar));

    // 1. Studio Level, XP & Coins Banner
    let lv = runtime.progression.level_info();
    let avail_coins = runtime.progression.available_coins();
    let total_coins = runtime.progression.total_coins_earned();
    let hero = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    hero.add_css_class("neo-hero");

    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let rank_lbl = gtk4::Label::builder()
        .label(format!("Level {}  •  {}", lv.level, lv.rank_title))
        .xalign(0.0)
        .hexpand(true)
        .build();
    rank_lbl.add_css_class("neo-page-header");
    let coins_pill = make_pill(
        &format!("🪙 {avail_coins} Coins ({total_coins} total)"),
        "pill-paused",
    );
    let xp_pill = make_pill(
        &format!("{} / {} XP", lv.total_xp, lv.next_level_xp),
        "pill-verified",
    );
    top.append(&rank_lbl);
    top.append(&coins_pill);
    top.append(&xp_pill);
    hero.append(&top);

    let xp_bar = gtk4::ProgressBar::new();
    xp_bar.set_fraction(lv.progress_fraction);
    hero.append(&xp_bar);

    let sub = gtk4::Label::builder()
        .label("XP, Coins, and Achievements are earned strictly from real completed AI tasks, A2A handoffs, approved gates, QA passes, and shipped workflows. Spend Coins to unlock office decorations!")
        .xalign(0.0)
        .wrap(true)
        .build();
    sub.add_css_class("neo-muted");
    hero.append(&sub);
    body.append(&hero);

    // 1b. Studio Office Upgrades Shop
    let upg_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    upg_card.add_css_class("neo-card");
    let upg_hdr = gtk4::Label::builder()
        .label("Office Upgrades (Visual Isometric Studio Unlocks)")
        .xalign(0.0)
        .build();
    upg_hdr.add_css_class("neo-section-title");
    upg_card.append(&upg_hdr);

    for upg in runtime.progression.list_upgrades() {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.add_css_class("neo-card-subtle");
        let icon = gtk4::Label::new(Some(&upg.badge_tag));
        icon.add_css_class("neo-page-header");
        icon.set_width_chars(3);
        let col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        let t = gtk4::Label::builder().label(&upg.title).xalign(0.0).build();
        t.add_css_class("neo-section-title");
        let d = gtk4::Label::builder().label(&upg.description).xalign(0.0).wrap(true).build();
        d.add_css_class("neo-muted");
        col.append(&t);
        col.append(&d);
        row.append(&icon);
        row.append(&col);

        if upg.unlocked_at.is_some() {
            let owned = make_pill("Unlocked ✓", "pill-verified");
            owned.set_valign(gtk4::Align::Center);
            row.append(&owned);
        } else {
            let buy_btn = make_icon_btn(
                "emblem-default-symbolic",
                Some(&format!("Unlock ({} 🪙)", upg.cost_coins)),
                "Spend earned Coins to unlock this office upgrade",
                true,
            );
            buy_btn.set_sensitive(avail_coins >= upg.cost_coins);
            if avail_coins >= upg.cost_coins {
                buy_btn.add_css_class("suggested-action");
            }
            let rt_b = runtime.clone();
            let uid = upg.id.clone();
            let utitle = upg.title.clone();
            let t_b = on_toast.clone();
            let w_b = win.clone();
            let pw_b = parent.as_ref().clone();
            buy_btn.connect_clicked(move |_| {
                match rt_b.progression.purchase_upgrade(&uid) {
                    Ok(true) => {
                        rt_b.bus.publish(crate::events::AppEvent::SettingsChanged);
                        t_b(&format!("Unlocked '{}' in your Pixel Office!", utitle));
                        w_b.close();
                        open_achievements_milestones_dialog(&pw_b, rt_b.clone(), t_b.clone());
                    }
                    Ok(false) => t_b("Upgrade already unlocked."),
                    Err(e) => t_b(&format!("Cannot unlock: {e}")),
                }
            });
            row.append(&buy_btn);
        }
        upg_card.append(&row);
    }
    body.append(&upg_card);

    // 2. Squad Agent Ranks
    let squad_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    squad_card.add_css_class("neo-card");
    let sq_hdr = gtk4::Label::builder().label("AI Squad Experience & Ranks").xalign(0.0).build();
    sq_hdr.add_css_class("neo-section-title");
    squad_card.append(&sq_hdr);

    let agent_xp = runtime.db.agent_xp_map();
    for ag in runtime.db.list_agent_profiles() {
        let xp = agent_xp.get(&ag.agent_id).copied().unwrap_or(0);
        let alv = compute_level_info(xp);
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.add_css_class("neo-card-subtle");
        let name_lbl = gtk4::Label::builder()
            .label(format!("#{} {} ({})", ag.position, ag.display_name, ag.role.short_name()))
            .xalign(0.0)
            .hexpand(true)
            .build();
        let lvl_pill = make_pill(&format!("Lv.{} • {} XP", alv.level, xp), "pill-idle");
        row.append(&name_lbl);
        row.append(&lvl_pill);
        squad_card.append(&row);
    }
    body.append(&squad_card);

    // 3. Active Project Milestones
    let proj_path = runtime.db.get_setting_or("project_path", ".");
    let milestones = runtime.progression.compute_project_milestones(&proj_path);
    let ms_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    ms_card.add_css_class("neo-card");
    let ms_hdr = gtk4::Label::builder()
        .label(format!("Project Milestones ({})", proj_path))
        .xalign(0.0)
        .ellipsize(gtk4::pango::EllipsizeMode::Middle)
        .build();
    ms_hdr.add_css_class("neo-section-title");
    ms_card.append(&ms_hdr);

    for m in milestones {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.add_css_class("neo-card-subtle");
        let col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        let t = gtk4::Label::builder().label(&m.title).xalign(0.0).build();
        t.add_css_class("neo-section-title");
        let d = gtk4::Label::builder().label(&m.detail).xalign(0.0).wrap(true).build();
        d.add_css_class("neo-muted");
        col.append(&t);
        col.append(&d);
        let pill = make_pill(
            &m.progress_label,
            if m.completed { "pill-verified" } else { "pill-stopped" },
        );
        pill.set_valign(gtk4::Align::Center);
        row.append(&col);
        row.append(&pill);
        ms_card.append(&row);
    }
    body.append(&ms_card);

    // 4. Achievements Catalog
    let achs = runtime.progression.list_achievements();
    let unlocked_cnt = achs.iter().filter(|a| a.unlocked_at.is_some()).count();
    let ach_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    ach_card.add_css_class("neo-card");
    let ac_hdr = gtk4::Label::builder()
        .label(format!("Achievements ({unlocked_cnt}/{})", achs.len()))
        .xalign(0.0)
        .build();
    ac_hdr.add_css_class("neo-section-title");
    ach_card.append(&ac_hdr);

    for a in achs {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        row.add_css_class("neo-card-subtle");
        let badge = gtk4::Label::new(Some(&a.badge_tag));
        badge.add_css_class("neo-page-header");
        badge.set_width_chars(3);
        let col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        let t = gtk4::Label::builder()
            .label(format!("{}  (+{} XP)", a.title, a.xp_bonus))
            .xalign(0.0)
            .build();
        t.add_css_class("neo-section-title");
        let d = gtk4::Label::builder().label(&a.description).xalign(0.0).wrap(true).build();
        d.add_css_class("neo-muted");
        col.append(&t);
        col.append(&d);

        let st_lbl = if let Some(ts) = a.unlocked_at {
            let dt = DateTime::from_timestamp(ts as i64, 0)
                .map(|d| d.with_timezone(&Local).format("%b %d %H:%M").to_string())
                .unwrap_or_else(|| "Unlocked".into());
            make_pill(&format!("✓ {dt}"), "pill-verified")
        } else {
            make_pill("Locked", "pill-stopped")
        };
        st_lbl.set_valign(gtk4::Align::Center);
        row.append(&badge);
        row.append(&col);
        row.append(&st_lbl);
        ach_card.append(&row);
    }
    body.append(&ach_card);

    // 5. Recent XP Ledger
    let ledger = runtime.db.list_xp_ledger(15);
    if !ledger.is_empty() {
        let l_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        l_card.add_css_class("neo-card");
        let l_hdr = gtk4::Label::builder().label("Recent XP History").xalign(0.0).build();
        l_hdr.add_css_class("neo-section-title");
        l_card.append(&l_hdr);
        for item in ledger {
            let ts = DateTime::from_timestamp(item.created_at as i64, 0)
                .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
                .unwrap_or_else(|| "--:--:--".into());
            let lbl = gtk4::Label::builder()
                .label(format!("[{ts}] +{} XP ({}) — {}", item.xp_amount, item.agent_id, item.reason))
                .xalign(0.0)
                .wrap(true)
                .build();
            lbl.add_css_class("neo-mono");
            l_card.append(&lbl);
        }
        body.append(&l_card);
    }

    win.present();
}

pub fn open_task_result_review_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    task: TaskRecord,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(760)
        .default_height(640)
        .title(format!("Review Result — {}", task.task_id))
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let root_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let scroll = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&body));
    root_vbox.append(&scroll);

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.add_css_class("neo-card");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let t_lbl = gtk4::Label::builder()
        .label(&task.title)
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .build();
    t_lbl.add_css_class("neo-section-title");
    let st_pill = make_pill(
        task.status.as_str(),
        if task.status == TaskStatus::Completed {
            "pill-verified"
        } else {
            "pill-paused"
        },
    );
    top.append(&t_lbl);
    top.append(&st_pill);
    card.append(&top);

    let meta = gtk4::Label::builder()
        .label(format!(
            "Owner: {} ({})  •  Stage: {}  •  Worktree: {}",
            if task.owner_agent_id.is_empty() { "unassigned" } else { &task.owner_agent_id },
            task.target_role.short_name(),
            if task.workflow_stage.is_empty() { "standalone" } else { &task.workflow_stage },
            if task.worktree_path.is_empty() { &task.project_path } else { &task.worktree_path }
        ))
        .xalign(0.0)
        .wrap(true)
        .build();
    meta.add_css_class("neo-mono");
    card.append(&meta);

    let res_tv = gtk4::TextView::builder()
        .editable(false)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    res_tv.add_css_class("neo-terminal");
    res_tv.buffer().set_text(if task.result_summary.is_empty() {
        if task.error_message.is_empty() {
            "(No output recorded yet)"
        } else {
            &task.error_message
        }
    } else {
        &task.result_summary
    });
    let res_sc = gtk4::ScrolledWindow::builder().min_content_height(240).vexpand(true).build();
    res_sc.set_child(Some(&res_tv));
    card.append(&res_sc);
    body.append(&card);

    // Any matching pending approval gate
    let matching_gate = runtime
        .db
        .list_approval_gates(true)
        .into_iter()
        .find(|g| {
            g.task_id.as_deref() == Some(task.task_id.as_str())
                || (task.workflow_id.is_some() && g.workflow_id == task.workflow_id)
        });

    // Optional feedback note for requesting fixes / rejecting
    let note_entry = gtk4::Entry::builder()
        .placeholder_text("Optional review note or requested fix instructions...")
        .hexpand(true)
        .build();
    body.append(&note_entry);

    root_vbox.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .margin_top(10)
        .margin_bottom(12)
        .margin_start(18)
        .margin_end(18)
        .halign(gtk4::Align::End)
        .build();

    if let Some(gate) = matching_gate {
        let app_btn = make_icon_btn("object-select-symbolic", Some("Approve Gate"), "Approve pending gate", false);
        app_btn.add_css_class("suggested-action");
        let rej_btn = make_icon_btn("process-stop-symbolic", Some("Reject Gate"), "Reject pending gate", false);
        rej_btn.add_css_class("destructive-action");

        let rt1 = runtime.clone();
        let gid1 = gate.gate_id.clone();
        let ne1 = note_entry.clone();
        let t1 = on_toast.clone();
        let w1 = win.clone();
        app_btn.connect_clicked(move |_| {
            let note = ne1.text().trim().to_string();
            let note_str = if note.is_empty() { "Approved in review modal" } else { &note };
            let (_, msg) = rt1.orchestrator.decide_approval_gate(&gid1, true, note_str);
            t1(&msg);
            w1.close();
        });

        let rt2 = runtime.clone();
        let gid2 = gate.gate_id.clone();
        let ne2 = note_entry.clone();
        let t2 = on_toast.clone();
        let w2 = win.clone();
        rej_btn.connect_clicked(move |_| {
            let note = ne2.text().trim().to_string();
            let note_str = if note.is_empty() { "Rejected in review modal" } else { &note };
            let (_, msg) = rt2.orchestrator.decide_approval_gate(&gid2, false, note_str);
            t2(&msg);
            w2.close();
        });

        footer.append(&rej_btn);
        footer.append(&app_btn);
    } else if task.status == TaskStatus::Completed {
        let accept_btn = make_icon_btn("object-select-symbolic", Some("Accept & Record Review"), "Record approval note in audit & A2A log", false);
        accept_btn.add_css_class("suggested-action");
        let rework_btn = make_icon_btn("view-refresh-symbolic", Some("Request Fix / Re-Run"), "Dispatch follow-up revision task to agent", false);

        let rt_acc = runtime.clone();
        let tid_acc = task.task_id.clone();
        let owner_acc = task.owner_agent_id.clone();
        let ne_acc = note_entry.clone();
        let t_acc = on_toast.clone();
        let w_acc = win.clone();
        accept_btn.connect_clicked(move |_| {
            let note = ne_acc.text().trim().to_string();
            rt_acc.db.record_audit(
                "task_review",
                "user",
                &format!("Accepted completed task {tid_acc} ({owner_acc}): {note}"),
            );
            let _ = rt_acc.db.award_xp_once(
                &format!("review_accept:{tid_acc}"),
                &owner_acc,
                15,
                &format!("Manager accepted result for {tid_acc}"),
            );
            let _ = rt_acc.db.checkpoint_and_sync_db();
            rt_acc.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
            rt_acc.bus.publish(crate::events::AppEvent::TaskUpdated(tid_acc.clone()));
            t_acc(&format!("Accepted result for {tid_acc} (+15 XP)."));
            w_acc.close();
        });

        let rt_rw = runtime.clone();
        let t_orig = task.clone();
        let ne_rw = note_entry.clone();
        let toast_rw = on_toast.clone();
        let w_rw = win.clone();
        rework_btn.connect_clicked(move |_| {
            let note = ne_rw.text().trim().to_string();
            let fix_inst = if note.is_empty() {
                format!("Review feedback requested revisions on task {} ({}). Address any gaps and verify.", t_orig.task_id, t_orig.title)
            } else {
                format!("Revision requested for {}:\n{note}", t_orig.task_id)
            };
            let target = if t_orig.owner_agent_id.is_empty() {
                "developer".to_string()
            } else {
                t_orig.owner_agent_id.clone()
            };
            let proj = if t_orig.project_path.is_empty() {
                rt_rw.db.get_setting_or("project_path", ".")
            } else {
                t_orig.project_path.clone()
            };
            let (tx, rx) = async_channel::bounded::<String>(1);
            let rt_i = rt_rw.clone();
            let fix_title = format!("Fix: {}", t_orig.title);
            let shared_inst = t_orig.shared_instructions.clone();
            rt_rw.tokio_rt.spawn(async move {
                let (_, msg, _, _) = rt_i
                    .orchestrator
                    .submit_prompt_to_agents(
                        &fix_title,
                        &shared_inst,
                        &fix_inst,
                        &[target],
                        &proj,
                        false,
                        false,
                        crate::models::TaskPriority::High,
                        &std::collections::HashMap::new(),
                        true,
                    )
                    .await;
                let _ = tx.send(msg).await;
            });
            let tc = toast_rw.clone();
            let wc = w_rw.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(m) = rx.recv().await {
                    tc(&m);
                    wc.close();
                }
            });
        });

        footer.append(&rework_btn);
        footer.append(&accept_btn);
    }

    let close_btn = make_icon_btn(
        "window-close-symbolic",
        Some("Close"),
        "Close dialog",
        false,
    );
    let w_cl = win.clone();
    close_btn.connect_clicked(move |_| w_cl.close());
    footer.append(&close_btn);

    root_vbox.append(&footer);
    toolbar.set_content(Some(&root_vbox));
    win.set_content(Some(&toolbar));
    win.present();
}
