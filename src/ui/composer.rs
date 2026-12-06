//! Prompt For All Agents Composer modal window.

use crate::models::{SubmissionReceipt, TaskPriority};
use crate::runtime::AppRuntime;
use crate::ui::widgets::{clear_box, make_icon_btn, make_pill};
use gtk4::prelude::*;
use libadwaita::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

pub fn open_prompt_composer(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(880)
        .default_height(760)
        .title("Prompt for All Agents — Composer")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let scroll = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hexpand(true)
        .build();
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

    // Validation Banner
    let banner_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    banner_box.add_css_class("neo-banner-info");
    let banner_lbl = gtk4::Label::builder()
        .label("Compose shared & task-specific instructions. Dispatch either a full 8-stage A2A pipeline or targeted agent tasks.")
        .wrap(true)
        .xalign(0.0)
        .hexpand(true)
        .build();
    banner_box.append(&banner_lbl);
    body.append(&banner_box);

    // Title + Mode Options Card
    let meta_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    meta_card.add_css_class("neo-card");

    let title_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    title_row.append(&gtk4::Label::builder().label("Task / Run Title:").xalign(0.0).width_chars(16).build());
    let title_entry = gtk4::Entry::builder()
        .placeholder_text("e.g., Implement OAuth token validator with unit tests & security review")
        .hexpand(true)
        .build();
    title_row.append(&title_entry);
    meta_card.append(&title_row);

    let opts_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
    opts_row.append(&gtk4::Label::new(Some("Approval Mode:")));
    let approval_dd = gtk4::DropDown::from_strings(&["Approval-Required Mode (Safe)", "Auto Mode"]);
    let def_appr = runtime.db.get_setting_or("approval_mode", "approval_required");
    approval_dd.set_selected(if def_appr == "approval_required" { 0 } else { 1 });
    opts_row.append(&approval_dd);

    opts_row.append(&gtk4::Label::new(Some("Priority:")));
    let prio_dd = gtk4::DropDown::from_strings(&["High", "Critical", "Normal", "Low"]);
    prio_dd.set_selected(0);
    opts_row.append(&prio_dd);
    meta_card.append(&opts_row);

    let pipe_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    pipe_row.append(&gtk4::Label::new(Some("Coordination:")));
    let pipeline_dd = gtk4::DropDown::from_strings(&[
        "Full 8-Stage A2A Workflow (Plan → Assign → Implement → Test → Review → Fix → Retest → Report)",
        "Direct Parallel Dispatch to Selected Agents",
    ]);
    pipeline_dd.set_hexpand(true);
    pipeline_dd.set_selected(0);
    pipe_row.append(&pipeline_dd);
    meta_card.append(&pipe_row);
    body.append(&meta_card);

    // Shared Instructions
    let shared_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    shared_card.add_css_class("neo-card");
    let sh_lbl = gtk4::Label::builder().label("Shared Project Instructions").xalign(0.0).build();
    sh_lbl.add_css_class("neo-section-title");
    shared_card.append(&sh_lbl);

    let shared_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    shared_tv.add_css_class("neo-code-editor");
    shared_tv.buffer().set_text(
        "Follow existing repository conventions, preserve comments and uncommitted user changes, and never commit, push, or expose credentials.",
    );
    let sh_scroll = gtk4::ScrolledWindow::builder().min_content_height(75).max_content_height(110).build();
    sh_scroll.set_child(Some(&shared_tv));
    shared_card.append(&sh_scroll);
    body.append(&shared_card);

    // Task Instructions
    let task_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    task_card.add_css_class("neo-card");
    let tk_lbl = gtk4::Label::builder().label("Task-Specific Instructions (Required)").xalign(0.0).build();
    tk_lbl.add_css_class("neo-section-title");
    task_card.append(&tk_lbl);

    let task_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    task_tv.add_css_class("neo-code-editor");
    let tk_scroll = gtk4::ScrolledWindow::builder().min_content_height(110).max_content_height(170).build();
    tk_scroll.set_child(Some(&task_tv));
    task_card.append(&tk_scroll);
    body.append(&task_card);

    // Agent Selections & Role Notes
    let agents_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    agents_card.add_css_class("neo-card");
    let ag_lbl = gtk4::Label::builder().label("Agent Selection & Role Assignments").xalign(0.0).build();
    ag_lbl.add_css_class("neo-section-title");
    agents_card.append(&ag_lbl);

    let mut checks: Vec<(String, gtk4::CheckButton, gtk4::Entry)> = Vec::new();
    for p in runtime.db.list_agent_profiles() {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let chk = gtk4::CheckButton::with_label(&p.display_name);
        chk.set_active(p.enabled);
        chk.set_sensitive(p.enabled);
        chk.set_size_request(230, -1);
        let note_entry = gtk4::Entry::builder()
            .placeholder_text(format!("Optional focus assignment for {}...", p.role.short_name()))
            .hexpand(true)
            .build();
        row.append(&chk);
        row.append(&note_entry);
        agents_card.append(&row);
        checks.push((p.agent_id, chk, note_entry));
    }
    body.append(&agents_card);

    // Action Buttons
    let btn_bar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk4::Align::End)
        .build();
    let send_sel_btn = make_icon_btn(
        "mail-send-symbolic",
        Some("Send to Selected Agents"),
        "Dispatch prompt to checked agents",
        false,
    );
    let send_all_btn = make_icon_btn(
        "document-send-symbolic",
        Some("Send to All Agents"),
        "Broadcast prompt to all enabled agents",
        false,
    );
    send_all_btn.add_css_class("suggested-action");
    btn_bar.append(&send_sel_btn);
    btn_bar.append(&send_all_btn);
    body.append(&btn_bar);

    // Receipts Panel
    let rec_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    rec_card.add_css_class("neo-card-subtle");
    let rec_hdr = gtk4::Label::builder().label("Submission Receipts").xalign(0.0).build();
    rec_hdr.add_css_class("neo-section-title");
    rec_card.append(&rec_hdr);
    let rec_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    let empty_rec = gtk4::Label::builder().label("No tasks submitted in this session yet.").xalign(0.0).build();
    empty_rec.add_css_class("neo-muted");
    rec_box.append(&empty_rec);
    rec_card.append(&rec_box);
    body.append(&rec_card);

    let dispatch: Rc<dyn Fn(Vec<String>)> = {
        let runtime = runtime.clone();
        let banner_box = banner_box.clone();
        let banner_lbl = banner_lbl.clone();
        let title_entry = title_entry.clone();
        let shared_tv = shared_tv.clone();
        let task_tv = task_tv.clone();
        let approval_dd = approval_dd.clone();
        let prio_dd = prio_dd.clone();
        let pipeline_dd = pipeline_dd.clone();
        let checks = checks.clone();
        let send_sel_btn = send_sel_btn.clone();
        let send_all_btn = send_all_btn.clone();
        let rec_box = rec_box.clone();
        let on_toast = on_toast.clone();

        Rc::new(move |agent_ids: Vec<String>| {
            let s_buf = shared_tv.buffer();
            let shared_txt = s_buf.text(&s_buf.start_iter(), &s_buf.end_iter(), false).to_string();
            let t_buf = task_tv.buffer();
            let task_txt = t_buf.text(&t_buf.start_iter(), &t_buf.end_iter(), false).to_string();
            let title = title_entry.text().to_string();
            let proj_path = runtime.db.get_setting_or("project_path", "");

            if let Err(err) = runtime.orchestrator.validate_prompt_submission(
                &task_txt,
                &agent_ids,
                &proj_path,
            ) {
                for c in ["neo-banner-info", "neo-banner-warn", "neo-banner-error"] {
                    banner_box.remove_css_class(c);
                }
                banner_box.add_css_class("neo-banner-error");
                banner_lbl.set_text(&format!("Validation Error: {err}"));
                return;
            }

            let approval_req = approval_dd.selected() == 0;
            let orchestrated = pipeline_dd.selected() == 0;
            let prio_labels = ["high", "critical", "normal", "low"];
            let prio_idx = prio_dd.selected() as usize;
            let prio = TaskPriority::from_label(prio_labels.get(prio_idx).copied().unwrap_or("high"));
            let mut role_notes = HashMap::new();
            for (aid, _, entry) in &checks {
                role_notes.insert(aid.clone(), entry.text().to_string());
            }

            send_sel_btn.set_sensitive(false);
            send_all_btn.set_sensitive(false);
            for c in ["neo-banner-info", "neo-banner-warn", "neo-banner-error"] {
                banner_box.remove_css_class(c);
            }
            banner_box.add_css_class("neo-banner-info");
            banner_lbl.set_text("Dispatching validated prompt to orchestrator...");

            let (tx, rx) = async_channel::bounded::<(bool, String, Vec<SubmissionReceipt>)>(1);
            let orch = runtime.orchestrator.clone();
            runtime.tokio_rt.spawn(async move {
                let (ok, msg, receipts, _) = orch
                    .submit_prompt_to_agents(
                        &title,
                        &shared_txt,
                        &task_txt,
                        &agent_ids,
                        &proj_path,
                        approval_req,
                        orchestrated,
                        prio,
                        &role_notes,
                        true,
                    )
                    .await;
                let _ = tx.send((ok, msg, receipts)).await;
            });

            let banner_box_c = banner_box.clone();
            let banner_lbl_c = banner_lbl.clone();
            let rec_box_c = rec_box.clone();
            let send_sel_c = send_sel_btn.clone();
            let send_all_c = send_all_btn.clone();
            let toast_c = on_toast.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok((ok, msg, receipts)) = rx.recv().await {
                    send_sel_c.set_sensitive(true);
                    send_all_c.set_sensitive(true);
                    for c in ["neo-banner-info", "neo-banner-warn", "neo-banner-error"] {
                        banner_box_c.remove_css_class(c);
                    }
                    banner_box_c.add_css_class(if ok { "neo-banner-info" } else { "neo-banner-error" });
                    banner_lbl_c.set_text(&msg);
                    toast_c(&msg);

                    clear_box(&rec_box_c);
                    for r in receipts {
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                        let badge = make_pill(
                            if r.accepted { "ACCEPTED" } else { "REJECTED" },
                            if r.accepted { "pill-verified" } else { "pill-error" },
                        );
                        let ag = gtk4::Label::builder().label(&r.agent_name).xalign(0.0).width_chars(22).build();
                        let tid = gtk4::Label::builder()
                            .label(r.task_id.as_deref().unwrap_or("pipeline-standby"))
                            .xalign(0.0)
                            .width_chars(18)
                            .build();
                        tid.add_css_class("neo-mono");
                        let det = gtk4::Label::builder()
                            .label(format!("{} — {}", r.status, r.detail))
                            .xalign(0.0)
                            .hexpand(true)
                            .wrap(true)
                            .build();
                        det.add_css_class("neo-muted");
                        row.append(&badge);
                        row.append(&ag);
                        row.append(&tid);
                        row.append(&det);
                        rec_box_c.append(&row);
                    }
                }
            });
        })
    };

    let d1 = dispatch.clone();
    let c1 = checks.clone();
    send_sel_btn.connect_clicked(move |_| {
        let sel: Vec<String> = c1
            .iter()
            .filter(|(_, chk, _)| chk.is_active())
            .map(|(id, _, _)| id.clone())
            .collect();
        d1(sel);
    });

    let d2 = dispatch;
    let c2 = checks;
    send_all_btn.connect_clicked(move |_| {
        let mut all = Vec::new();
        for (id, chk, _) in &c2 {
            if chk.is_sensitive() {
                chk.set_active(true);
                all.push(id.clone());
            }
        }
        d2(all);
    });

    win.present();
}
