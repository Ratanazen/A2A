//! Primary UI pages: Dashboard, Agents, and Accounts (Multi-Account Authentication Manager).

use crate::models::{
    AgentRole, AgentStatus, AiProvider, AuthMode, AuthProfile, AuthVerificationStatus, CliMode,
    EffortLevel, TaskStatus, account_slot_short_badge, format_token_count, now_ts,
};
use crate::runtime::AppRuntime;
use crate::system_metrics::SystemMetricsSnapshot;
use crate::ui::agent_cards::{AgentCardActions, rebuild_cards};
use crate::ui::crud_info_dialogs::InfoTarget;
use crate::ui::widgets::{
    AccountModelPicker, OpenAddTaskCb, OpenLoginCb, OpenWorkInviteCb, ProgressRing,
    auth_pill_class, build_a2a_exchange_card, build_diagnostics_txt_report, build_infinity_logo,
    build_provider_emblem, clear_box, confirm_action, make_icon_btn, make_pill, make_status_dot,
    make_toggle_icon_btn, rebuild_account_login_strip, save_text_file_dialog, set_icon_btn,
    status_pill_class,
};

type RenderedAgentKey = (String, u32, String, String);
use chrono::{DateTime, Local};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

// ============================================================================
// 1. DASHBOARD PAGE
// ============================================================================

struct AgentCardWidgets {
    account_lbl: gtk4::Label,
    acct_login_btn: gtk4::Button,
    model_lbl: gtk4::Label,
    status_pill: gtk4::Label,
    ring: ProgressRing,
    task_lbl: gtk4::Label,
    time_lbl: gtk4::Label,
    metrics_lbl: gtk4::Label,
    start_stop_btn: gtk4::Button,
    pause_resume_btn: gtk4::Button,
    btn_state: Cell<Option<(bool, bool, bool)>>,
}

#[derive(Clone)]
pub struct DashboardPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    hero_badge: gtk4::Label,
    hero_os_lbl: gtk4::Label,
    tile_agents_val: gtk4::Label,
    tile_tasks_val: gtk4::Label,
    tile_tokens_val: gtk4::Label,
    tile_limit_val: gtk4::Label,
    tile_runtime_val: gtk4::Label,
    mgr_tokens_lbl: gtk4::Label,
    mgr_guard_lbl: gtk4::Label,
    mgr_quota_box: gtk4::Box,
    last_quota_sig: Rc<RefCell<String>>,
    alert_box: gtk4::Box,
    alert_lbl: gtk4::Label,
    accounts_strip: gtk4::Box,
    last_acct_sig: Rc<RefCell<String>>,
    cards_flow: gtk4::FlowBox,
    cards: Rc<RefCell<HashMap<String, AgentCardWidgets>>>,
    rendered_order: Rc<RefCell<Vec<RenderedAgentKey>>>,
    on_open_agent_logs: Rc<dyn Fn(&str)>,
    on_open_login: OpenLoginCb,
    on_open_add_task: OpenAddTaskCb,
    on_open_edit_agent: Rc<dyn Fn(&str)>,
    on_open_edit_task: Rc<dyn Fn(&str)>,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
    log_tv: gtk4::TextView,
    log_view_cleared_at: Rc<RefCell<f64>>,
    auto_scroll: gtk4::ToggleButton,
    sender_dd: gtk4::DropDown,
    rec_dd: gtk4::DropDown,
    snd_ids: Rc<RefCell<Vec<String>>>,
    rec_ids: Rc<RefCell<Vec<String>>>,
    msg_box: gtk4::Box,
    mon_cpu_lbl: gtk4::Label,
    mon_mem_lbl: gtk4::Label,
    mon_disk_lbl: gtk4::Label,
    mon_rss_lbl: gtk4::Label,
    proj_name_lbl: gtk4::Label,
    proj_branch_lbl: gtk4::Label,
    proj_path_lbl: gtk4::Label,
    proj_status_lbl: gtk4::Label,
    proj_commit_lbl: gtk4::Label,
    proj_invites_lbl: gtk4::Label,
    queue_box: gtk4::Box,
    cpu_bar: gtk4::ProgressBar,
    cpu_val_lbl: gtk4::Label,
    mem_bar: gtk4::ProgressBar,
    mem_val_lbl: gtk4::Label,
    disk_bar: gtk4::ProgressBar,
    disk_val_lbl: gtk4::Label,
}

impl DashboardPage {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runtime: AppRuntime,
        parent_win: &libadwaita::ApplicationWindow,
        on_open_agent_logs: Rc<dyn Fn(&str)>,
        on_open_composer: Rc<dyn Fn()>,
        on_open_login: OpenLoginCb,
        on_open_add_agent: Rc<dyn Fn()>,
        on_open_add_task: OpenAddTaskCb,
        on_open_add_project: Rc<dyn Fn()>,
        on_open_work_invite: OpenWorkInviteCb,
        on_open_edit_agent: Rc<dyn Fn(&str)>,
        on_open_edit_task: Rc<dyn Fn(&str)>,
        on_open_edit_project: Rc<dyn Fn(&str)>,
        on_open_info: Rc<dyn Fn(InfoTarget)>,
        on_open_tasks: Rc<dyn Fn()>,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        // Prevent horizontal viewport overflow so Project Information & right sidebar never clip
        root.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(14)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        root.set_child(Some(&body));

        // ---- Hero Banner ----
        let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
        hero.add_css_class("neo-hero");
        let logo = build_infinity_logo(68, 44);
        hero.append(&logo);

        let title_col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        let h_title = gtk4::Label::builder().label("Neo A2A Workspace").xalign(0.0).build();
        h_title.add_css_class("neo-page-header");
        let h_sub = gtk4::Label::builder()
            .label("Multi-Agent Collaboration Overview")
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        h_sub.add_css_class("neo-muted");
        title_col.append(&h_title);
        title_col.append(&h_sub);
        hero.append(&title_col);

        let ready_col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .valign(gtk4::Align::Center)
            .build();
        let hero_badge = make_pill("Checking CLI...", "pill-idle");
        let hero_os_lbl = gtk4::Label::builder()
            .label(crate::platform::host_ui_banner())
            .xalign(0.5)
            .build();
        hero_os_lbl.add_css_class("neo-muted");
        ready_col.append(&hero_badge);
        ready_col.append(&hero_os_lbl);
        hero.append(&ready_col);

        let make_tile = |lbl_text: &str| -> (gtk4::Box, gtk4::Label) {
            let box_w = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(2)
                .width_request(74)
                .build();
            box_w.add_css_class("neo-stat-tile");
            let val = gtk4::Label::builder().label("0").halign(gtk4::Align::Center).build();
            val.add_css_class("neo-stat-value");
            let lbl = gtk4::Label::builder().label(lbl_text).halign(gtk4::Align::Center).build();
            lbl.add_css_class("neo-stat-label");
            box_w.append(&val);
            box_w.append(&lbl);
            (box_w, val)
        };
        let (t1, tile_agents_val) = make_tile("Agents");
        let (t2, tile_tasks_val) = make_tile("Tasks");
        let (t_tok, tile_tokens_val) = make_tile("Tokens");
        let (t_lim, tile_limit_val) = make_tile("Limit (A)");
        let (t3, tile_runtime_val) = make_tile("Runtime");
        hero.append(&t1);
        hero.append(&t2);
        hero.append(&t_tok);
        hero.append(&t_lim);
        hero.append(&t3);

        let mgr_info_hero = make_icon_btn(
            "dialog-information-symbolic",
            Some("Mgr Info"),
            "Show Token Totals, Quota Limits & Full Briefing for Agent A (Manager)",
            false,
        );
        mgr_info_hero.set_valign(gtk4::Align::Center);
        let omi_h = on_open_info.clone();
        mgr_info_hero.connect_clicked(move |_| omi_h(InfoTarget::ManagerAgentA));
        hero.append(&mgr_info_hero);

        let add_ag_hero = make_icon_btn(
            "list-add-symbolic",
            Some("Agent"),
            "Add New Agent (Codex / OpenCode / Claude / Agy)",
            false,
        );
        add_ag_hero.set_valign(gtk4::Align::Center);
        let oaa_h = on_open_add_agent.clone();
        add_ag_hero.connect_clicked(move |_| oaa_h());
        hero.append(&add_ag_hero);

        let prompt_btn = make_icon_btn(
            "document-send-symbolic",
            Some("Prompt All"),
            "Compose Prompt & Dispatch to Selected Agents",
            false,
        );
        prompt_btn.add_css_class("suggested-action");
        prompt_btn.set_valign(gtk4::Align::Center);
        let oc = on_open_composer.clone();
        prompt_btn.connect_clicked(move |_| oc());
        hero.append(&prompt_btn);
        body.append(&hero);

        // ---- Dynamic Alert / Quota / Gate Banner ----
        let alert_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        alert_box.add_css_class("neo-banner-warn");
        let alert_lbl = gtk4::Label::builder().label("").wrap(true).xalign(0.0).hexpand(true).build();
        alert_box.append(&alert_lbl);
        alert_box.set_visible(false);
        body.append(&alert_box);

        // ---- Account Logins Strip (A · B · C · D · Codex · OpenCode — click any slot to login/inspect) ----
        let acct_strip_card = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        acct_strip_card.add_css_class("neo-card-subtle");
        let accounts_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        accounts_strip.set_hexpand(true);
        let acct_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .build();
        acct_sc.set_child(Some(&accounts_strip));
        acct_strip_card.append(&acct_sc);
        body.append(&acct_strip_card);

        // ---- Dynamic Responsive Agent Status Cards FlowBox (4 across on wide screens; wraps cleanly without horizontal clipping) ----
        let cards_flow = gtk4::FlowBox::builder()
            .homogeneous(true)
            .column_spacing(10)
            .row_spacing(10)
            .min_children_per_line(2)
            .max_children_per_line(4)
            .selection_mode(gtk4::SelectionMode::None)
            .hexpand(true)
            .build();
        cards_flow.add_css_class("neo-cards-flow");
        body.append(&cards_flow);

        // ---- Bottom Split: Console (Left) + Side Overview Column (Right) ----
        let split = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
        split.set_vexpand(true);

        // Live-log console view. Clearing this view only sets a render cutoff;
        // the EventBus logs themselves are never deleted from the dashboard.
        let log_tv = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        log_tv.add_css_class("neo-terminal");
        let log_view_cleared_at = Rc::new(RefCell::new(0.0f64));

        // Left Console Card
        let console_card = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .vexpand(true)
            .build();
        console_card.add_css_class("neo-card");

        let console_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let stack_sw = gtk4::StackSwitcher::new();
        let console_stack = gtk4::Stack::builder().hexpand(true).vexpand(true).build();
        stack_sw.set_stack(Some(&console_stack));
        console_hdr.append(&stack_sw);

        let spacer = gtk4::Box::builder().hexpand(true).build();
        console_hdr.append(&spacer);
        console_hdr.append(&gtk4::Label::new(Some("Auto Scroll")));
        let auto_scroll = crate::ui::widgets::make_pill_switch(true, Some("Auto-scroll live logs"));
        console_hdr.append(&auto_scroll);

        let clear_btn = make_icon_btn(
            "edit-clear-symbolic",
            Some("Clear View"),
            "Hide current log lines from this view. Persistent logs are never deleted.",
            true,
        );
        {
            let rt_clr = runtime.clone();
            let tv_clr = log_tv.clone();
            let auto_clr = auto_scroll.clone();
            let cleared_clr = log_view_cleared_at.clone();
            clear_btn.connect_clicked(move |_| {
                *cleared_clr.borrow_mut() = now_ts();
                render_log_view(&rt_clr, &tv_clr, &auto_clr, *cleared_clr.borrow());
            });
        }
        console_hdr.append(&clear_btn);

        let export_btn = make_icon_btn(
            "document-save-as-symbolic",
            Some("Export .txt"),
            "Export Redacted Live Logs as .txt",
            true,
        );
        console_hdr.append(&export_btn);
        console_card.append(&console_hdr);

        // Tab 1: Live Logs
        let log_scroll = gtk4::ScrolledWindow::builder().min_content_height(260).vexpand(true).build();
        log_scroll.set_child(Some(&log_tv));
        console_stack.add_titled(&log_scroll, Some("logs"), "Live Logs (Real-time)");

        // Tab 2: AI-to-AI (A2A) Exchange & Live Team Communication (supports Agents 1..N dynamically)
        let msg_tab = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let comm_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        comm_bar.add_css_class("neo-card-subtle");
        let snd_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let rec_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let sender_dd = gtk4::DropDown::from_strings(&["From: AI #1"]);
        let rec_dd = gtk4::DropDown::from_strings(&["To: All Workers"]);
        let snap_chk = gtk4::CheckButton::with_label("Attach Info Packet");
        snap_chk.set_active(true);
        snap_chk.set_tooltip_text(Some("Attach structured Admin/AI telemetry, accounts A..N, tokens & project info"));
        let exec_chk = gtk4::CheckButton::with_label("Execute");
        exec_chk.set_active(false);
        exec_chk.set_tooltip_text(Some("Also launch task on target AI(s) after sharing A2A packet"));
        let comm_entry = gtk4::Entry::builder()
            .placeholder_text("AI A -> AI B/5+ message/data (or click Share Data for live system packet)...")
            .hexpand(true)
            .build();
        let comm_send_btn = make_icon_btn(
            "document-send-symbolic",
            Some("Share Data"),
            "Send AI-to-AI Information Packet (e.g. AI A -> AI B or Agent 5+)",
            false,
        );
        comm_send_btn.add_css_class("suggested-action");
        comm_bar.append(&sender_dd);
        comm_bar.append(&rec_dd);
        comm_bar.append(&snap_chk);
        comm_bar.append(&exec_chk);
        comm_bar.append(&comm_entry);
        comm_bar.append(&comm_send_btn);
        msg_tab.append(&comm_bar);

        let send_comm_fn: Rc<dyn Fn()> = {
            let rt_cm = runtime.clone();
            let sdd = sender_dd.clone();
            let sids = snd_ids.clone();
            let rdd = rec_dd.clone();
            let rids = rec_ids.clone();
            let schk = snap_chk.clone();
            let echk = exec_chk.clone();
            let centry = comm_entry.clone();
            let cbtn = comm_send_btn.clone();
            let t_cm = on_toast.clone();
            Rc::new(move || {
                let text = centry.text().trim().to_string();
                let snap = schk.is_active();
                if text.is_empty() && !snap {
                    t_cm("Enter a communication message or enable Attach Info Packet.");
                    return;
                }
                let sender = sids
                    .borrow()
                    .get(sdd.selected() as usize)
                    .cloned()
                    .unwrap_or_else(|| "architect".into());
                let recip = rids
                    .borrow()
                    .get(rdd.selected() as usize)
                    .cloned()
                    .unwrap_or_else(|| "developer".into());
                let exec = echk.is_active();
                centry.set_text("");
                cbtn.set_sensitive(false);
                let (tx, rx) = async_channel::bounded::<String>(1);
                let rt_i = rt_cm.clone();
                rt_cm.tokio_rt.spawn(async move {
                    let (_, m) = rt_i
                        .orchestrator
                        .share_a2a_data(&sender, &recip, &text, snap, exec)
                        .await;
                    let _ = tx.send(m).await;
                });
                let bc = cbtn.clone();
                let tc = t_cm.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        bc.set_sensitive(true);
                        tc(&m);
                    }
                });
            })
        };
        {
            let sc1 = send_comm_fn.clone();
            comm_send_btn.connect_clicked(move |_| sc1());
            let sc2 = send_comm_fn;
            comm_entry.connect_activate(move |_| sc2());
        }

        let msg_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        let msg_scroll = gtk4::ScrolledWindow::builder().min_content_height(220).vexpand(true).build();
        msg_scroll.set_child(Some(&msg_box));
        msg_tab.append(&msg_scroll);
        console_stack.add_titled(&msg_tab, Some("messages"), "AI → AI Data (A2A)");

        // Tab 3: System Monitor
        let mon_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .margin_top(10)
            .margin_start(10)
            .build();
        let mon_cpu_lbl = gtk4::Label::builder().label("CPU: --").xalign(0.0).build();
        let mon_mem_lbl = gtk4::Label::builder().label("Memory: --").xalign(0.0).build();
        let mon_disk_lbl = gtk4::Label::builder().label("Disk: --").xalign(0.0).build();
        let mon_rss_lbl = gtk4::Label::builder().label("Managed Agent RSS: --").xalign(0.0).build();
        for l in [&mon_cpu_lbl, &mon_mem_lbl, &mon_disk_lbl, &mon_rss_lbl] {
            l.add_css_class("neo-mono");
            mon_box.append(l);
        }
        console_stack.add_titled(&mon_box, Some("monitor"), "System Monitor");
        console_card.append(&console_stack);

        // Export handler using GTK4 FileDialog
        let rt_exp = runtime.clone();
        let pw_exp = parent_win.clone();
        let toast_exp = on_toast.clone();
        export_btn.connect_clicked(move |_| {
            let lines: Vec<String> = rt_exp
                .bus
                .get_logs(None, None, None)
                .into_iter()
                .map(|e| format_log_line(&e))
                .collect();
            let count = lines.len();
            save_text_file_dialog(
                &pw_exp,
                "Export Redacted Logs (.txt)",
                "neo-a2a-logs.txt",
                lines.join("\n"),
                Rc::new({
                    let tc = toast_exp.clone();
                    move |msg| tc(&format!("{msg} ({count} lines)"))
                }),
            );
        });

        split.append(&console_card);

        // Right Column (Project Info + Task Queue + System Stats)
        let right_col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(12)
            .width_request(330)
            .hexpand(false)
            .build();

        // Project Info Card
        let proj_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        proj_card.add_css_class("neo-card");
        let pj_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let pj_hdr = gtk4::Label::builder()
            .label("Project Information")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        pj_hdr.add_css_class("neo-section-title");
        let pj_info_btn = make_icon_btn("dialog-information-symbolic", None, "Full Project Info", true);
        pj_info_btn.add_css_class("flat");
        let rt_pji = runtime.clone();
        let oi_pj = on_open_info.clone();
        pj_info_btn.connect_clicked(move |_| {
            let active = rt_pji.db.get_setting_or("project_path", ".");
            oi_pj(InfoTarget::Project(active));
        });
        let pj_edit_btn = make_icon_btn("document-edit-symbolic", None, "Edit Active Project", true);
        pj_edit_btn.add_css_class("flat");
        let rt_pje = runtime.clone();
        let oe_pj = on_open_edit_project.clone();
        pj_edit_btn.connect_clicked(move |_| {
            let active = rt_pje.db.get_setting_or("project_path", ".");
            oe_pj(&active);
        });
        let pj_add_btn = make_icon_btn("folder-new-symbolic", None, "Add Project", true);
        pj_add_btn.add_css_class("flat");
        pj_add_btn.connect_clicked(move |_| on_open_add_project());
        let pj_inv_btn = make_icon_btn("mail-send-symbolic", None, "Invite Agent to Project", true);
        pj_inv_btn.add_css_class("flat");
        pj_inv_btn.connect_clicked(move |_| on_open_work_invite(None, None));
        pj_hdr_row.append(&pj_hdr);
        pj_hdr_row.append(&pj_info_btn);
        pj_hdr_row.append(&pj_edit_btn);
        pj_hdr_row.append(&pj_add_btn);
        pj_hdr_row.append(&pj_inv_btn);
        proj_card.append(&pj_hdr_row);

        let proj_name_lbl = gtk4::Label::builder().label("Project: --").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).max_width_chars(34).build();
        let proj_branch_lbl = gtk4::Label::builder().label("Branch: --").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).max_width_chars(34).build();
        let proj_path_lbl = gtk4::Label::builder().label("Path: --").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::Middle).max_width_chars(34).build();
        let proj_status_lbl = gtk4::Label::builder().label("Status: --").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).max_width_chars(34).build();
        let proj_commit_lbl = gtk4::Label::builder().label("Last Commit: --").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).max_width_chars(34).build();
        let proj_invites_lbl = gtk4::Label::builder().label("Team Invites: 0").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).max_width_chars(34).build();
        for l in [&proj_name_lbl, &proj_branch_lbl, &proj_path_lbl, &proj_status_lbl, &proj_commit_lbl, &proj_invites_lbl] {
            l.add_css_class("neo-mono");
            proj_card.append(l);
        }
        right_col.append(&proj_card);

        // Manager Agent A: Total Tokens & Account Quota Limits Card
        let mgr_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        mgr_card.add_css_class("neo-card");
        let mgr_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let mgr_hdr = gtk4::Label::builder()
            .label("Tokens & Limits (Agent A)")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        mgr_hdr.add_css_class("neo-section-title");
        let mgr_btn = make_icon_btn(
            "dialog-information-symbolic",
            Some("Info"),
            "Show Full Manager Briefing, Tokens & Quota Limits for Agent A",
            true,
        );
        mgr_btn.add_css_class("flat");
        let omi_rc = on_open_info.clone();
        mgr_btn.connect_clicked(move |_| omi_rc(InfoTarget::ManagerAgentA));
        let mgr_exp_btn = make_icon_btn(
            "document-save-as-symbolic",
            None,
            "Export Full Diagnostics, Quota & Manager Report (.txt)",
            true,
        );
        mgr_exp_btn.add_css_class("flat");
        let rt_me = runtime.clone();
        let pw_me = parent_win.clone();
        let t_me = on_toast.clone();
        mgr_exp_btn.connect_clicked(move |_| {
            let txt = build_diagnostics_txt_report(&rt_me);
            save_text_file_dialog(
                &pw_me,
                "Export Agent A Manager & Quota Report (.txt)",
                "neo-a2a-manager-report.txt",
                txt,
                t_me.clone(),
            );
        });
        let mgr_rf_btn = make_icon_btn(
            "view-refresh-symbolic",
            None,
            "Refresh live Agent A quota limits (`agy usage --json`)",
            true,
        );
        mgr_rf_btn.add_css_class("flat");
        let rt_mr = runtime.clone();
        let t_mr = on_toast.clone();
        mgr_rf_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let (tx, rx) = async_channel::bounded::<String>(1);
            let rt_i = rt_mr.clone();
            rt_mr.tokio_rt.spawn(async move {
                let updated = rt_i.verify_all_and_models().await;
                let guard_rep = rt_i.sessions.evaluate_quota_reserve_and_recovery().await;
                let online = updated.iter().filter(|a| a.verification_status.is_online()).count();
                let lim = updated
                    .iter()
                    .find(|a| a.profile_id == "account-a")
                    .map(|a| a.compact_limit_summary())
                    .unwrap_or_else(|| "-".into());
                let extra = if !guard_rep.recovered.is_empty() {
                    format!(" • AUTO-OPENED: {}", guard_rep.recovered.join(", "))
                } else if !guard_rep.newly_guarded.is_empty() {
                    format!(" • GUARD OFF (<=5%): {}", guard_rep.newly_guarded.join(", "))
                } else {
                    String::new()
                };
                let _ = tx.send(format!("Refreshed limits ({online}/{} online): Agent A -> {lim}{extra}", updated.len())).await;
            });
            let bc = btn.clone();
            let tc = t_mr.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(m) = rx.recv().await {
                    bc.set_sensitive(true);
                    tc(&m);
                }
            });
        });
        mgr_hdr_row.append(&mgr_hdr);
        mgr_hdr_row.append(&mgr_btn);
        mgr_hdr_row.append(&mgr_exp_btn);
        mgr_hdr_row.append(&mgr_rf_btn);
        mgr_card.append(&mgr_hdr_row);

        let mgr_tokens_lbl = gtk4::Label::builder()
            .label("Team Tokens: 0 (In: 0 | Out: 0)")
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(36)
            .build();
        mgr_tokens_lbl.add_css_class("neo-mono");
        mgr_card.append(&mgr_tokens_lbl);

        let mgr_guard_lbl = gtk4::Label::builder()
            .label("Reserve Guard: <=5% OFF / >=10% Auto-Open ✓")
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(36)
            .build();
        mgr_guard_lbl.add_css_class("neo-muted");
        mgr_card.append(&mgr_guard_lbl);

        let mgr_quota_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        mgr_card.append(&mgr_quota_box);
        right_col.append(&mgr_card);

        // Task Queue Summary Card
        let tq_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        tq_card.add_css_class("neo-card");
        let tq_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let tq_hdr = gtk4::Label::builder().label("Task Queue").xalign(0.0).hexpand(true).build();
        tq_hdr.add_css_class("neo-section-title");
        let tq_add_btn = make_icon_btn("list-add-symbolic", Some("Task"), "Add New Task", true);
        tq_add_btn.add_css_class("flat");
        let oat_q = on_open_add_task.clone();
        tq_add_btn.connect_clicked(move |_| oat_q(None));
        tq_hdr_row.append(&tq_hdr);
        tq_hdr_row.append(&tq_add_btn);
        tq_card.append(&tq_hdr_row);
        let queue_box = gtk4::Box::new(gtk4::Orientation::Vertical, 5);
        tq_card.append(&queue_box);
        let view_tasks_btn = make_icon_btn(
            "view-list-symbolic",
            Some("All Tasks"),
            "Open Task Queue & A2A Pipeline Page",
            true,
        );
        view_tasks_btn.add_css_class("flat");
        view_tasks_btn.connect_clicked(move |_| on_open_tasks());
        tq_card.append(&view_tasks_btn);
        right_col.append(&tq_card);

        // System Statistics Card
        let sys_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        sys_card.add_css_class("neo-card");
        let sys_hdr = gtk4::Label::builder().label("System Statistics").xalign(0.0).build();
        sys_hdr.add_css_class("neo-section-title");
        sys_card.append(&sys_hdr);

        let make_stat_row = |title: &str| -> (gtk4::ProgressBar, gtk4::Label) {
            let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let t = gtk4::Label::builder().label(title).xalign(0.0).hexpand(true).build();
            t.add_css_class("neo-muted");
            let v = gtk4::Label::builder().label("0%").xalign(1.0).build();
            v.add_css_class("neo-mono");
            hdr.append(&t);
            hdr.append(&v);
            sys_card.append(&hdr);
            let bar = gtk4::ProgressBar::new();
            sys_card.append(&bar);
            (bar, v)
        };
        let (cpu_bar, cpu_val_lbl) = make_stat_row("CPU Usage");
        let (mem_bar, mem_val_lbl) = make_stat_row("Memory Usage");
        let (disk_bar, disk_val_lbl) = make_stat_row("Disk Usage");
        right_col.append(&sys_card);

        split.append(&right_col);
        body.append(&split);

        let page = Self {
            root,
            runtime,
            hero_badge,
            hero_os_lbl,
            tile_agents_val,
            tile_tasks_val,
            tile_tokens_val,
            tile_limit_val,
            tile_runtime_val,
            mgr_tokens_lbl,
            mgr_guard_lbl,
            mgr_quota_box,
            last_quota_sig: Rc::new(RefCell::new(String::new())),
            alert_box,
            alert_lbl,
            accounts_strip,
            last_acct_sig: Rc::new(RefCell::new(String::new())),
            cards_flow,
            cards: Rc::new(RefCell::new(HashMap::new())),
            rendered_order: Rc::new(RefCell::new(Vec::new())),
            on_open_agent_logs,
            on_open_login,
            on_open_add_task,
            on_open_edit_agent,
            on_open_edit_task,
            on_open_info,
            on_toast,
            log_tv,
            log_view_cleared_at,
            auto_scroll,
            sender_dd,
            rec_dd,
            snd_ids,
            rec_ids,
            msg_box,
            mon_cpu_lbl,
            mon_mem_lbl,
            mon_disk_lbl,
            mon_rss_lbl,
            proj_name_lbl,
            proj_branch_lbl,
            proj_path_lbl,
            proj_status_lbl,
            proj_commit_lbl,
            proj_invites_lbl,
            queue_box,
            cpu_bar,
            cpu_val_lbl,
            mem_bar,
            mem_val_lbl,
            disk_bar,
            disk_val_lbl,
        };
        page.sync_comm_targets();
        page.rebuild_cards();
        page.refresh_all();
        page
    }

    pub fn sync_comm_targets(&self) {
        let prev_snd = self
            .snd_ids
            .borrow()
            .get(self.sender_dd.selected() as usize)
            .cloned();
        let prev_rec = self
            .rec_ids
            .borrow()
            .get(self.rec_dd.selected() as usize)
            .cloned();

        let all_ag_comm = self.runtime.db.list_agent_profiles();
        let mut s_ids: Vec<String> = Vec::new();
        let mut s_lbls: Vec<String> = Vec::new();
        let mut r_ids: Vec<String> = vec!["all_workers".into(), "all".into()];
        let mut r_lbls: Vec<String> = vec![
            "To: All Workers (B..N)".into(),
            "To: All AI (A..N)".into(),
        ];
        for ag in &all_ag_comm {
            let slot = self
                .runtime
                .db
                .get_auth_profile(&ag.auth_profile_id)
                .map(|p| account_slot_short_badge(&p))
                .unwrap_or_else(|| "?".into());
            s_ids.push(ag.agent_id.clone());
            s_lbls.push(format!("From: AI #{pos} [{slot}]", pos = ag.position));
            r_ids.push(ag.agent_id.clone());
            r_lbls.push(format!(
                "To: AI #{pos} [{slot}] {}",
                ag.role.short_name(),
                pos = ag.position
            ));
        }
        s_ids.push("admin".into());
        s_lbls.push("From: Admin / User".into());

        let s_refs: Vec<&str> = s_lbls.iter().map(String::as_str).collect();
        self.sender_dd.set_model(Some(&gtk4::StringList::new(&s_refs)));
        if let Some(id) = prev_snd
            && let Some(pos) = s_ids.iter().position(|x| x == &id)
        {
            self.sender_dd.set_selected(pos as u32);
        }

        let r_refs: Vec<&str> = r_lbls.iter().map(String::as_str).collect();
        self.rec_dd.set_model(Some(&gtk4::StringList::new(&r_refs)));
        if let Some(pos) = prev_rec
            .and_then(|id| r_ids.iter().position(|x| x == &id))
            .or_else(|| r_ids.iter().position(|id| id == "developer"))
        {
            self.rec_dd.set_selected(pos as u32);
        }

        *self.snd_ids.borrow_mut() = s_ids;
        *self.rec_ids.borrow_mut() = r_ids;
    }

    pub fn rebuild_cards(&self) {
        self.sync_comm_targets();
        while let Some(child) = self.cards_flow.first_child() {
            self.cards_flow.remove(&child);
        }
        let ring_colors = [
            (0.24, 0.62, 1.00),
            (0.18, 0.84, 0.56),
            (0.68, 0.44, 1.00),
            (1.00, 0.64, 0.22),
            (0.08, 0.84, 0.94),
            (0.92, 0.36, 0.82),
        ];
        let mut new_cards = HashMap::new();
        let mut order = Vec::new();

        for (idx, profile) in self.runtime.db.list_agent_profiles().into_iter().enumerate() {
            order.push((
                profile.agent_id.clone(),
                profile.position,
                profile.display_name.clone(),
                profile.provider.as_str().to_string(),
            ));
            let color_idx = (idx % 6) + 1;
            let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            card.add_css_class(&format!("agent-card-{color_idx}"));

            let top_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let num_badge = gtk4::Label::new(Some(&format!("#{}", profile.position)));
            num_badge.add_css_class("agent-num-badge");
            num_badge.add_css_class(&format!("badge-{color_idx}"));
            let role_icon_name = match profile.role {
                AgentRole::Architect => "preferences-system-symbolic",
                AgentRole::Developer => "utilities-terminal-symbolic",
                AgentRole::Tester => "emblem-ok-symbolic",
                AgentRole::Reviewer => "security-high-symbolic",
            };
            let role_icon_img = gtk4::Image::from_icon_name(role_icon_name);
            role_icon_img.set_pixel_size(15);
            role_icon_img.set_valign(gtk4::Align::Center);
            let prov_emblem = build_provider_emblem(profile.provider, 28);
            let prov_pill = make_pill(profile.provider.as_str(), "pill-idle");
            let top_spacer = gtk4::Box::builder().hexpand(true).build();
            top_row.append(&num_badge);
            top_row.append(&role_icon_img);
            if profile.is_custom || profile.position >= 5 {
                top_row.append(&make_pill("5+", "pill-shared"));
            }
            top_row.append(&top_spacer);
            top_row.append(&prov_emblem);
            top_row.append(&prov_pill);
            card.append(&top_row);

            let account_lbl = gtk4::Label::builder()
                .label("Account: checking...")
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            account_lbl.add_css_class("neo-mono");
            let acct_login_btn = make_icon_btn(
                "object-select-symbolic",
                Some("OK"),
                "Inspect or Switch Bound Account",
                true,
            );
            acct_login_btn.add_css_class("flat");
            let aid_lg_btn = profile.agent_id.clone();
            let ol_card = self.on_open_login.clone();
            acct_login_btn.connect_clicked(move |_| ol_card(Some(&aid_lg_btn), None));

            let role_lbl = gtk4::Label::builder()
                .label(format!("{} ({})", profile.display_name, profile.role.short_name()))
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            role_lbl.add_css_class("neo-section-title");
            let model_lbl = gtk4::Label::builder()
                .label(&profile.model)
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            model_lbl.add_css_class("neo-muted");
            card.append(&role_lbl);
            card.append(&model_lbl);

            let pill_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            pill_row.set_halign(gtk4::Align::Center);
            let status_pill = make_pill("Stopped", "pill-stopped");
            pill_row.append(&status_pill);
            card.append(&pill_row);

            let ring = ProgressRing::new(82, ring_colors[idx % 6]);
            card.append(&ring.widget);

            let task_lbl = gtk4::Label::builder()
                .label("Task: Idle")
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            task_lbl.add_css_class("neo-muted");
            let time_lbl = gtk4::Label::builder().label("Time: 00:00:00").xalign(0.0).build();
            time_lbl.add_css_class("neo-mono");
            let metrics_lbl = gtk4::Label::builder()
                .label("Tokens: 0  •  Lim: -")
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            metrics_lbl.add_css_class("neo-mono");
            card.append(&task_lbl);
            card.append(&time_lbl);
            card.append(&metrics_lbl);

            let btn_grid = gtk4::Grid::builder()
                .column_spacing(5)
                .row_spacing(5)
                .column_homogeneous(true)
                .build();
            let start_stop_btn = make_icon_btn(
                "media-playback-start-symbolic",
                Some("Start"),
                "Start or Stop Agent Session",
                true,
            );
            let pause_resume_btn = make_icon_btn(
                "media-playback-pause-symbolic",
                Some("Pause"),
                "Pause or Resume Agent Session",
                true,
            );
            let add_task_btn = make_icon_btn("list-add-symbolic", Some("Task"), "Assign New Task", true);
            let logs_btn = make_icon_btn("utilities-terminal-symbolic", Some("Logs"), "View Live Agent Logs", true);
            let edit_btn = make_icon_btn("document-edit-symbolic", Some("Edit"), "Edit Agent Profile", true);
            let info_btn = make_icon_btn("dialog-information-symbolic", Some("Info"), "Full Agent Details", true);

            let aid_ss = profile.agent_id.clone();
            let rt_ss = self.runtime.clone();
            let toast_ss = self.on_toast.clone();
            start_stop_btn.connect_clicked(move |_| {
                let st = rt_ss.sessions.get_state(&aid_ss);
                let rt_inner = rt_ss.clone();
                let aid_inner = aid_ss.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt_ss.tokio_rt.spawn(async move {
                    let msg = if st.status == AgentStatus::Stopped {
                        match rt_inner.sessions.start_agent(&aid_inner).await {
                            Ok(()) => format!("Started agent '{aid_inner}'."),
                            Err(e) => e,
                        }
                    } else {
                        rt_inner.sessions.stop_agent(&aid_inner).await;
                        format!("Stopped agent '{aid_inner}'.")
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = toast_ss.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        tc(&m);
                    }
                });
            });

            let aid_pr = profile.agent_id.clone();
            let rt_pr = runtime_clone_for_card(&self.runtime);
            let toast_pr = self.on_toast.clone();
            pause_resume_btn.connect_clicked(move |_| {
                let st = rt_pr.sessions.get_state(&aid_pr);
                let rt_inner = rt_pr.clone();
                let aid_inner = aid_pr.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt_pr.tokio_rt.spawn(async move {
                    let msg = if matches!(st.status, AgentStatus::Paused | AgentStatus::PausedRateLimit) {
                        match rt_inner.sessions.resume_agent(&aid_inner).await {
                            Ok(()) => format!("Resumed agent '{aid_inner}'."),
                            Err(e) => e,
                        }
                    } else {
                        rt_inner.sessions.pause_agent(&aid_inner, false, "").await;
                        format!("Paused agent '{aid_inner}'.")
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = toast_pr.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        tc(&m);
                    }
                });
            });

            let aid_tk = profile.agent_id.clone();
            let oat = self.on_open_add_task.clone();
            add_task_btn.connect_clicked(move |_| oat(Some(&aid_tk)));

            let aid_lg = profile.agent_id.clone();
            let ol = self.on_open_agent_logs.clone();
            logs_btn.connect_clicked(move |_| ol(&aid_lg));

            let aid_ed = profile.agent_id.clone();
            let oea = self.on_open_edit_agent.clone();
            edit_btn.connect_clicked(move |_| oea(&aid_ed));

            let aid_inf = profile.agent_id.clone();
            let oinf = self.on_open_info.clone();
            info_btn.connect_clicked(move |_| oinf(InfoTarget::Agent(aid_inf.clone())));

            btn_grid.attach(&start_stop_btn, 0, 0, 1, 1);
            btn_grid.attach(&pause_resume_btn, 1, 0, 1, 1);
            btn_grid.attach(&add_task_btn, 0, 1, 1, 1);
            btn_grid.attach(&logs_btn, 1, 1, 1, 1);
            btn_grid.attach(&edit_btn, 0, 2, 1, 1);
            btn_grid.attach(&info_btn, 1, 2, 1, 1);
            card.append(&btn_grid);

            // Clean bottom account footer matching desktop reference strip
            let acct_footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            acct_footer.add_css_class("neo-card-subtle");
            acct_footer.append(&gtk4::Image::from_icon_name("avatar-default-symbolic"));
            acct_footer.append(&account_lbl);
            acct_footer.append(&acct_login_btn);
            card.append(&acct_footer);

            self.cards_flow.insert(&card, -1);
            new_cards.insert(
                profile.agent_id,
                AgentCardWidgets {
                    account_lbl,
                    acct_login_btn,
                    model_lbl,
                    status_pill,
                    ring,
                    task_lbl,
                    time_lbl,
                    metrics_lbl,
                    start_stop_btn,
                    pause_resume_btn,
                    btn_state: Cell::new(None),
                },
            );
        }
        *self.cards.borrow_mut() = new_cards;
        *self.rendered_order.borrow_mut() = order;
    }

    pub fn refresh_all(&self) {
        self.refresh_hero_and_cards();
        self.refresh_logs();
        self.refresh_messages();
        self.refresh_workspace_and_queue();
    }

    pub fn refresh_hero_and_cards(&self) {
        let now = now_ts();
        let cli = self.runtime.cli_info.lock().unwrap().clone();
        let auths: HashMap<String, AuthProfile> = self
            .runtime
            .db
            .list_auth_profiles()
            .into_iter()
            .map(|a| (a.profile_id.clone(), a))
            .collect();

        let profiles = self.runtime.db.list_agent_profiles();
        let current_order: Vec<(String, u32, String, String)> = profiles
            .iter()
            .map(|p| {
                (
                    p.agent_id.clone(),
                    p.position,
                    p.display_name.clone(),
                    p.provider.as_str().to_string(),
                )
            })
            .collect();
        if *self.rendered_order.borrow() != current_order {
            self.rebuild_cards();
        }
        let cards_map = self.cards.borrow();
        let acct_sig = {
            let mut parts: Vec<String> = self
                .runtime
                .db
                .list_auth_profiles()
                .into_iter()
                .map(|a| {
                    format!(
                        "{}:{}:{}:{}",
                        a.profile_id,
                        a.account_hint,
                        a.verification_status.as_str(),
                        a.auth_mode.as_str()
                    )
                })
                .collect();
            for p in &profiles {
                parts.push(format!("{}={}", p.agent_id, p.auth_profile_id));
            }
            parts.join("|")
        };
        if *self.last_acct_sig.borrow() != acct_sig {
            *self.last_acct_sig.borrow_mut() = acct_sig;
            rebuild_account_login_strip(&self.accounts_strip, &self.runtime, self.on_open_login.clone());
        }
        let mut active_count = 0usize;
        let mut longest_secs = 0.0f64;
        let mut alerts = Vec::new();

        if !cli.installed {
            alerts.push(format!("CLI binary '{}' not found on PATH.", cli.binary_path));
        }

        for p in &profiles {
            let st = self.runtime.sessions.get_state(&p.agent_id);
            if st.status != AgentStatus::Stopped {
                active_count += 1;
            }
            let el = st.elapsed_seconds(now);
            if el > longest_secs {
                longest_secs = el;
            }
            if st.status == AgentStatus::PausedRateLimit {
                alerts.push(format!("{} paused: rate limit / quota reached.", p.display_name));
            } else if st.status == AgentStatus::AuthError {
                alerts.push(format!("{} auth error: {}", p.display_name, st.last_error));
            }

            if let Some(w) = cards_map.get(&p.agent_id) {
                let ver_tag = match p.provider {
                    AiProvider::Agy => {
                        let v = self.runtime.auth.backend_version_label(AuthMode::OsKeyring);
                        if v.is_empty() { "agy".into() } else { v }
                    }
                    AiProvider::Codex => self.runtime.auth.backend_version_label(AuthMode::CodexHome),
                    AiProvider::OpenCode => self.runtime.auth.backend_version_label(AuthMode::OpenCodeHome),
                    _ => p.provider.as_str().to_string(),
                };
                let short_ver: String = {
                    let trimmed = ver_tag.split('[').next().unwrap_or(&ver_tag).trim();
                    if trimmed.chars().count() > 14 {
                        trimmed.chars().take(14).collect()
                    } else if trimmed.is_empty() {
                        p.provider.as_str().to_string()
                    } else {
                        trimmed.to_string()
                    }
                };
                // Strictly display this agent's OWN assigned account (never fall back to Account A for Agents 2–4)
                let effective_acct = if p.provider == AiProvider::Agy {
                    auths.get(&p.auth_profile_id)
                } else {
                    auths
                        .get(&p.auth_profile_id)
                        .filter(|a| a.auth_mode.matches_provider(p.provider))
                        .or_else(|| {
                            auths
                                .values()
                                .find(|a| a.auth_mode.matches_provider(p.provider) && a.verification_status.is_online())
                        })
                };
                let is_logged_in = effective_acct.is_some_and(|a| a.verification_status.is_online())
                    || !matches!(p.provider, AiProvider::Agy | AiProvider::Codex | AiProvider::OpenCode);
                let acct_txt = match effective_acct {
                    Some(a) => {
                        let slot = account_slot_short_badge(a);
                        let state = if a.verification_status.is_online() {
                            "✓"
                        } else {
                            "Need Login"
                        };
                        if !a.account_hint.is_empty() {
                            format!("[{slot}] {} • {state} • {short_ver}", a.account_hint)
                        } else {
                            format!("[{slot}] {} • {state} • {short_ver}", a.name)
                        }
                    }
                    None if p.provider != AiProvider::Agy => {
                        format!("{} • Host CLI • {short_ver}", p.provider.label())
                    }
                    None => format!("[?] {} • Need Login • {short_ver}", p.auth_profile_id),
                };
                w.account_lbl.set_text(&acct_txt);
                w.account_lbl.set_tooltip_text(Some(&format!("{acct_txt}\nCLI runtime: {ver_tag}")));
                let prev_state = w.btn_state.get();
                if prev_state.map(|s| s.0) != Some(is_logged_in) {
                    w.acct_login_btn.remove_css_class("pill-verified");
                    w.acct_login_btn.remove_css_class("suggested-action");
                    if is_logged_in {
                        set_icon_btn(
                            &w.acct_login_btn,
                            "object-select-symbolic",
                            Some("OK"),
                            "Account Verified — Click to Inspect / Switch",
                        );
                        w.acct_login_btn.add_css_class("pill-verified");
                    } else {
                        set_icon_btn(
                            &w.acct_login_btn,
                            "dialog-password-symbolic",
                            Some("Login"),
                            "Login / Bind Account for this Agent",
                        );
                        w.acct_login_btn.add_css_class("suggested-action");
                    }
                }
                w.model_lbl.set_text(&if p.model.is_empty() {
                    format!("{} default", p.provider.as_str())
                } else {
                    p.model.clone()
                });

                for c in ["pill-running", "pill-idle", "pill-stopped", "pill-paused", "pill-ratelimit", "pill-error"] {
                    w.status_pill.remove_css_class(c);
                }
                w.status_pill.add_css_class(status_pill_class(st.status));
                w.status_pill.set_text(st.status.label());

                // Honest real-progress ring: never shows fabricated percentages!
                match st.status {
                    AgentStatus::Running => {
                        let frac = if st.step_count > 0 {
                            (st.step_count as f64 / 10.0).clamp(0.12, 0.95)
                        } else {
                            0.10
                        };
                        let label = if st.step_count > 0 {
                            format!("S{}", st.step_count)
                        } else {
                            "RUN".into()
                        };
                        w.ring.set_value(frac, &label);
                    }
                    AgentStatus::Paused | AgentStatus::PausedRateLimit => {
                        w.ring.set_value(0.5, "PAUSE");
                    }
                    AgentStatus::AuthError | AgentStatus::Error => {
                        w.ring.set_value(1.0, "ERR");
                    }
                    AgentStatus::Idle => {
                        let frac = if st.completed_tasks_count > 0 { 1.0 } else { 0.0 };
                        let lbl = if st.completed_tasks_count > 0 {
                            format!("{}✓", st.completed_tasks_count)
                        } else {
                            "IDLE".into()
                        };
                        w.ring.set_value(frac, &lbl);
                    }
                    AgentStatus::Stopped => w.ring.set_value(0.0, "OFF"),
                }

                w.task_lbl.set_text(&if st.current_task_title.is_empty() {
                    format!("Task: Idle ({} done)", st.completed_tasks_count)
                } else {
                    format!("Task: {}", st.current_task_title)
                });
                w.time_lbl.set_text(&format!("Time: {}", st.format_elapsed(now)));
                let lim_tag = effective_acct
                    .filter(|a| !a.quota_buckets.is_empty())
                    .map(|a| a.compact_limit_summary())
                    .unwrap_or_else(|| {
                        effective_acct
                            .map(|a| a.verification_status.label().to_string())
                            .unwrap_or_else(|| "-".into())
                    });
                w.metrics_lbl.set_text(&format!(
                    "Tok: {}  •  Lim: {}",
                    format_token_count(st.total_tokens),
                    lim_tag
                ));

                let is_stopped = st.status == AgentStatus::Stopped;
                let is_paused = matches!(st.status, AgentStatus::Paused | AgentStatus::PausedRateLimit);
                if prev_state.map(|s| s.1) != Some(is_stopped) {
                    if is_stopped {
                        set_icon_btn(
                            &w.start_stop_btn,
                            "media-playback-start-symbolic",
                            Some("Start"),
                            "Start Agent Session",
                        );
                    } else {
                        set_icon_btn(
                            &w.start_stop_btn,
                            "media-playback-stop-symbolic",
                            Some("Stop"),
                            "Stop Agent Session",
                        );
                    }
                }
                if prev_state.map(|s| s.2) != Some(is_paused) {
                    if is_paused {
                        set_icon_btn(
                            &w.pause_resume_btn,
                            "media-playback-start-symbolic",
                            Some("Resume"),
                            "Resume Agent Session",
                        );
                    } else {
                        set_icon_btn(
                            &w.pause_resume_btn,
                            "media-playback-pause-symbolic",
                            Some("Pause"),
                            "Pause Agent Session",
                        );
                    }
                }
                w.btn_state.set(Some((is_logged_in, is_stopped, is_paused)));
                w.pause_resume_btn.set_sensitive(!is_stopped);
            }
        }

        let pending_gates = self.runtime.db.list_approval_gates(true).len();
        if pending_gates > 0 {
            alerts.push(format!("{pending_gates} human approval gate(s) awaiting decision in Tasks."));
        }

        let stats = self.runtime.db.get_task_stats();
        let (in_t, out_t, think_t, total_t) = self.runtime.sessions.team_token_totals();
        self.tile_agents_val
            .set_text(&format!("{active_count}/{}", profiles.len()));
        self.tile_tasks_val.set_text(&stats.total.to_string());
        self.tile_tokens_val.set_text(&format_token_count(total_t));
        self.tile_tokens_val.set_tooltip_text(Some(&format!(
            "Total Team Tokens: {total_t} (In: {in_t}, Out: {out_t}, Think: {think_t})"
        )));
        self.mgr_tokens_lbl.set_text(&format!(
            "Team Tokens: {total_t} (In: {in_t} | Out: {out_t} | Think: {think_t})"
        ));
        let res_pct = self.runtime.db.token_reserve_percent();
        let rec_pct = self.runtime.db.token_recovery_percent();
        let guarded = self.runtime.db.get_guarded_profiles();
        if guarded.is_empty() {
            self.mgr_guard_lbl.set_text(&format!(
                "Reserve Guard: <={res_pct:.0}% OFF / >={rec_pct:.0}% Open ✓"
            ));
        } else {
            self.mgr_guard_lbl.set_text(&format!(
                "QUOTA GUARD OFF ({}): waiting >={rec_pct:.0}%",
                guarded.join(", ")
            ));
            alerts.push(format!(
                "5% Reserve Guard paused AI ({}) until quota recovers >= {rec_pct:.0}%",
                guarded.join(", ")
            ));
        }

        let acct_a_opt = auths.get("account-a");
        let min_pct = acct_a_opt
            .and_then(|a| a.min_remaining_percent())
            .map(|m| format!("{m:.0}%"))
            .unwrap_or_else(|| "-".into());
        self.tile_limit_val.set_text(&min_pct);
        if let Some(acct_a) = acct_a_opt {
            let full_lim = acct_a
                .quota_buckets
                .iter()
                .map(|b| {
                    format!(
                        "{} [{}]: {:.1}% left (resets {})",
                        b.name,
                        b.window,
                        b.remaining_percent(),
                        if b.reset_time.is_empty() { "n/a" } else { &b.reset_time }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            if !full_lim.is_empty() {
                self.tile_limit_val.set_tooltip_text(Some(&full_lim));
            }
            let sig = format!(
                "{}:{}",
                acct_a.verification_status.as_str(),
                acct_a
                    .quota_buckets
                    .iter()
                    .map(|b| format!("{}={:.1}", b.bucket_id, b.remaining_percent()))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            if *self.last_quota_sig.borrow() != sig {
                *self.last_quota_sig.borrow_mut() = sig;
                clear_box(&self.mgr_quota_box);
                if acct_a.quota_buckets.is_empty() {
                    let lbl = gtk4::Label::builder()
                        .label(format!(
                            "Account A: {} (click ↻ to probe `agy usage --json`)",
                            acct_a.verification_status.label()
                        ))
                        .xalign(0.0)
                        .wrap(true)
                        .build();
                    lbl.add_css_class("neo-muted");
                    self.mgr_quota_box.append(&lbl);
                } else {
                    for b in &acct_a.quota_buckets {
                        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                        let short_n = if b.bucket_id.contains("gemini") {
                            format!("Gemini {}", b.window)
                        } else if b.bucket_id.contains("3p") {
                            format!("Claude/GPT {}", b.window)
                        } else {
                            format!("{} {}", b.name, b.window)
                        };
                        let nl = gtk4::Label::builder()
                            .label(short_n)
                            .xalign(0.0)
                            .hexpand(true)
                            .ellipsize(gtk4::pango::EllipsizeMode::End)
                            .build();
                        nl.add_css_class("neo-muted");
                        let pl = gtk4::Label::builder()
                            .label(format!("{:.0}%", b.remaining_percent()))
                            .build();
                        pl.add_css_class("neo-mono");
                        row.append(&nl);
                        row.append(&pl);
                        self.mgr_quota_box.append(&row);
                        let bar = gtk4::ProgressBar::new();
                        bar.set_fraction(b.remaining_fraction.clamp(0.0, 1.0));
                        self.mgr_quota_box.append(&bar);
                    }
                }
            }
        }
        let rt_s = longest_secs as u64;
        self.tile_runtime_val
            .set_text(&format!("{:02}:{:02}", rt_s / 60, rt_s % 60));

        for c in ["pill-running", "pill-idle", "pill-error", "pill-paused"] {
            self.hero_badge.remove_css_class(c);
        }
        if !cli.installed {
            self.hero_badge.add_css_class("pill-error");
            self.hero_badge.set_text("CLI Missing");
        } else if !alerts.is_empty() {
            self.hero_badge.add_css_class("pill-paused");
            self.hero_badge.set_text("Attention Required");
        } else {
            self.hero_badge.add_css_class("pill-running");
            self.hero_badge.set_text(&format!("System Ready • agy {}", cli.version));
        }

        if alerts.is_empty() {
            self.alert_box.set_visible(false);
        } else {
            self.alert_lbl.set_text(&alerts.join("  |  "));
            self.alert_box.set_visible(true);
        }
    }

    pub fn refresh_logs(&self) {
        render_log_view(
            &self.runtime,
            &self.log_tv,
            &self.auto_scroll,
            *self.log_view_cleared_at.borrow(),
        );
    }

    pub fn refresh_messages(&self) {
        clear_box(&self.msg_box);
        let msgs = self.runtime.db.list_a2a_messages(None, None, 40);
        if msgs.is_empty() {
            let empty = gtk4::Label::builder()
                .label("No AI-to-AI information packets yet. Use the bar above (e.g. AI #1 [A] -> AI #2 [B]) or Admin & A2A page to share data.")
                .xalign(0.0)
                .wrap(true)
                .build();
            empty.add_css_class("neo-muted");
            self.msg_box.append(&empty);
            return;
        }
        let agents = self.runtime.db.list_agent_profiles();
        let auths = self.runtime.db.list_auth_profiles();
        let rt_r = self.runtime.clone();
        let toast_r = self.on_toast.clone();
        let relay_cb: Rc<dyn Fn(&crate::models::A2AMessage)> = Rc::new(move |m| {
            let rt_i = rt_r.clone();
            let mc = m.clone();
            let (tx, rx) = async_channel::bounded::<String>(1);
            let next_sender = if mc.recipient_agent_id == "all" || mc.recipient_agent_id == "all_workers" {
                mc.sender_agent_id.clone()
            } else {
                mc.recipient_agent_id.clone()
            };
            let next_target = match next_sender.as_str() {
                "architect" => "developer",
                "developer" => "tester",
                "tester" => "reviewer",
                _ => "all_workers",
            }
            .to_string();
            rt_r.tokio_rt.spawn(async move {
                let (_, res) = rt_i
                    .orchestrator
                    .share_a2a_data(
                        &next_sender,
                        &next_target,
                        &format!("[Relayed from {}] {}", mc.sender_agent_id, mc.details),
                        true,
                        false,
                    )
                    .await;
                let _ = tx.send(res).await;
            });
            let tc = toast_r.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(r) = rx.recv().await {
                    tc(&r);
                }
            });
        });

        for (i, m) in msgs.into_iter().rev().take(20).enumerate() {
            self.msg_box.append(&build_a2a_exchange_card(
                &m,
                &agents,
                &auths,
                i < 2,
                Some(relay_cb.clone()),
            ));
        }
    }

    pub fn refresh_workspace_and_queue(&self) {
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        let ws = self.runtime.git.inspect_workspace(&proj);
        self.proj_name_lbl.set_text(&format!("Project: {}", ws.project_name));
        self.proj_branch_lbl.set_text(&format!("Branch : {}", if ws.branch.is_empty() { "--" } else { &ws.branch }));
        self.proj_path_lbl.set_text(&format!("Path   : {}", ws.project_path));
        let st_txt = if !ws.exists {
            "Missing directory".to_string()
        } else if !ws.is_git_repo {
            "Not a Git repo".to_string()
        } else if ws.dirty_files.is_empty() && ws.untracked_files.is_empty() {
            "Clean".to_string()
        } else {
            format!("{} dirty, {} untracked", ws.dirty_files.len(), ws.untracked_files.len())
        };
        self.proj_status_lbl.set_text(&format!("Status : {st_txt}"));
        self.proj_commit_lbl.set_text(&format!("Commit : {}", ws.last_commit_info));
        let all_projs = self.runtime.db.list_projects();
        let active_proj_id = self
            .runtime
            .db
            .get_project_by_path(&proj)
            .map(|p| p.project_id);
        let invs = self.runtime.db.list_work_invites(active_proj_id.as_deref());
        let joined_cnt = invs
            .iter()
            .filter(|i| i.status == crate::models::WorkInviteStatus::Accepted)
            .count();
        let pend_cnt = invs
            .iter()
            .filter(|i| i.status == crate::models::WorkInviteStatus::Pending)
            .count();
        let auto_perm_txt = if self.runtime.db.is_auto_permission() {
            "ON"
        } else {
            "OFF"
        };
        self.proj_invites_lbl.set_text(&format!(
            "Projects: {} | Invites: {} joined, {} pend | Perm: {}",
            all_projs.len(),
            joined_cnt,
            pend_cnt,
            auto_perm_txt
        ));

        clear_box(&self.queue_box);
        let tasks = self.runtime.db.list_tasks(None, None, None);
        if tasks.is_empty() {
            let lbl = gtk4::Label::builder().label("Queue is empty.").xalign(0.0).build();
            lbl.add_css_class("neo-muted");
            self.queue_box.append(&lbl);
            return;
        }
        for (i, t) in tasks.iter().take(5).enumerate() {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let title = gtk4::Label::builder()
                .label(format!("{}. {}", i + 1, t.title))
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            let badge_cls = match t.status {
                TaskStatus::Completed => "pill-verified",
                TaskStatus::Running => "pill-running",
                TaskStatus::Failed | TaskStatus::TimedOut => "pill-error",
                TaskStatus::AwaitingApproval => "pill-paused",
                _ => "pill-idle",
            };
            let badge = make_pill(t.status.as_str(), badge_cls);
            let ti_btn = make_icon_btn(
                "dialog-information-symbolic",
                None,
                "Task Details & Info",
                true,
            );
            ti_btn.add_css_class("flat");
            let oinf_t = self.on_open_info.clone();
            let tid_inf = t.task_id.clone();
            ti_btn.connect_clicked(move |_| oinf_t(InfoTarget::Task(tid_inf.clone())));

            let te_btn = make_icon_btn("document-edit-symbolic", None, "Edit / Delete Task", true);
            te_btn.add_css_class("flat");
            let oe_t = self.on_open_edit_task.clone();
            let tid_ed = t.task_id.clone();
            te_btn.connect_clicked(move |_| oe_t(&tid_ed));

            row.append(&title);
            row.append(&badge);
            row.append(&ti_btn);
            row.append(&te_btn);
            self.queue_box.append(&row);
        }
    }

    pub fn update_metrics(&self, snap: &SystemMetricsSnapshot) {
        if !snap.available {
            return;
        }
        self.hero_os_lbl.set_text(&snap.host_os);
        self.cpu_bar.set_fraction((snap.cpu_percent as f64 / 100.0).clamp(0.0, 1.0));
        self.cpu_val_lbl.set_text(&format!("{:.0}%", snap.cpu_percent));
        self.mem_bar.set_fraction((snap.memory_percent as f64 / 100.0).clamp(0.0, 1.0));
        self.mem_val_lbl.set_text(&format!(
            "{:.0}% ({:.1}/{:.1} GiB)",
            snap.memory_percent,
            snap.memory_used_mb / 1024.0,
            snap.memory_total_mb / 1024.0
        ));
        self.disk_bar.set_fraction((snap.disk_percent as f64 / 100.0).clamp(0.0, 1.0));
        self.disk_val_lbl.set_text(&format!(
            "{:.0}% ({:.0}/{:.0} GB)",
            snap.disk_percent, snap.disk_used_gb, snap.disk_total_gb
        ));

        self.mon_cpu_lbl.set_text(&format!("Host CPU Usage     : {:.1}%", snap.cpu_percent));
        self.mon_mem_lbl.set_text(&format!(
            "Host Memory Usage  : {:.1}% ({:.0} / {:.0} MiB)",
            snap.memory_percent, snap.memory_used_mb, snap.memory_total_mb
        ));
        self.mon_disk_lbl.set_text(&format!(
            "Workspace Disk     : {:.1}% ({:.1} / {:.1} GB)",
            snap.disk_percent, snap.disk_used_gb, snap.disk_total_gb
        ));
        self.mon_rss_lbl.set_text(&format!(
            "Managed Agent Procs: {} active ({:.1} MiB RSS)",
            snap.active_agent_pids, snap.agents_rss_mb
        ));
    }
}

pub fn format_log_line(e: &crate::models::LogEntry) -> String {
    let secs = e.timestamp as i64;
    let nanos = ((e.timestamp.fract()) * 1e9) as u32;
    let ts_str = DateTime::from_timestamp(secs, nanos)
        .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "00:00:00".into());
    format!("[{ts_str}] [{}] [{}] {}", e.level, e.agent_id, e.message)
}

/// Render a bounded dashboard log view. `cleared_at` is a view-only cutoff;
/// the EventBus log buffer is never modified here.
fn render_log_view(
    runtime: &AppRuntime,
    tv: &gtk4::TextView,
    auto_scroll: &gtk4::ToggleButton,
    cleared_at: f64,
) {
    let entries = runtime.bus.get_logs(None, None, None);
    let filtered: Vec<_> = entries
        .into_iter()
        .filter(|e| e.timestamp > cleared_at)
        .collect();
    let skip = filtered.len().saturating_sub(250);
    let text: String = filtered[skip..]
        .iter()
        .map(format_log_line)
        .collect::<Vec<_>>()
        .join("\n");
    let buf = tv.buffer();
    buf.set_text(&text);
    if auto_scroll.is_active() {
        let mut end = buf.end_iter();
        tv.scroll_to_iter(&mut end, 0.0, false, 0.0, 1.0);
    }
}

fn runtime_clone_for_card(rt: &AppRuntime) -> AppRuntime {
    rt.clone()
}

fn make_nonpro_flash_preset_btn(runtime: &AppRuntime, on_toast: &Rc<dyn Fn(&str)>) -> gtk4::Button {
    let btn = make_icon_btn(
        "emblem-system-symbolic",
        Some("Flash (Non-Pro)"),
        "Switch all Agy Gmail agents to Non-Pro Flash/Hydrogen Medium (with matching effort) and Gemini CLI agents to gemini-3.8-flash",
        false,
    );
    let rt = runtime.clone();
    let toast = on_toast.clone();
    btn.connect_clicked(move |_| match rt.db.apply_nonpro_flash_model_preset() {
        Ok(n) => {
            rt.bus
                .publish(crate::events::AppEvent::AgentStateChanged("all".into()));
            toast(&format!(
                "Non-Pro Flash preset active (updated {n} agent(s): Agy -> gemini-4-hydrogen-medium, Gemini CLI -> gemini-3.8-flash)."
            ));
        }
        Err(e) => toast(&format!("Failed applying Flash preset: {e}")),
    });
    btn
}

// ============================================================================
// 2. AGENTS PAGE
// ============================================================================

#[derive(Clone)]
pub struct AgentsPage {
    pub root: gtk4::ScrolledWindow,
    container: gtk4::Box,
    compact_box: gtk4::FlowBox,
    expanded_agents: Rc<RefCell<HashSet<String>>>,
    runtime: AppRuntime,
    on_open_login: OpenLoginCb,
    on_open_agent_logs: Rc<dyn Fn(&str)>,
    on_open_add_agent: Rc<dyn Fn()>,
    on_open_edit_agent: Rc<dyn Fn(&str)>,
    on_open_add_task: OpenAddTaskCb,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl AgentsPage {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runtime: AppRuntime,
        on_open_agent_logs: Rc<dyn Fn(&str)>,
        on_open_login: OpenLoginCb,
        on_open_add_agent: Rc<dyn Fn()>,
        on_open_edit_agent: Rc<dyn Fn(&str)>,
        on_open_add_task: OpenAddTaskCb,
        on_open_info: Rc<dyn Fn(InfoTarget)>,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let outer = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(12)
            .margin_top(14)
            .margin_bottom(16)
            .margin_start(16)
            .margin_end(16)
            .build();
        root.set_child(Some(&outer));

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let hdr = gtk4::Label::builder().label("Agents").xalign(0.0).hexpand(true).build();
        hdr.add_css_class("neo-page-header");
        hdr_row.append(&hdr);

        let add_agent_btn = make_icon_btn(
            "list-add-symbolic",
            Some("Add Agent"),
            "Add New Agent #5+ (Codex / OpenCode / Claude / Gemini / Agy / Custom)",
            false,
        );
        add_agent_btn.add_css_class("suggested-action");
        let oaa = on_open_add_agent.clone();
        add_agent_btn.connect_clicked(move |_| oaa());
        hdr_row.append(&add_agent_btn);

        let start_all = make_icon_btn(
            "media-playback-start-symbolic",
            Some("Start All"),
            "Start All Enabled Agents",
            false,
        );
        let rt_sa = runtime.clone();
        let t_sa = on_toast.clone();
        start_all.connect_clicked(move |_| {
            let rt_i = rt_sa.clone();
            let (tx, rx) = async_channel::bounded::<()>(1);
            rt_sa.tokio_rt.spawn(async move {
                for p in rt_i.db.list_agent_profiles() {
                    if p.enabled {
                        let _ = rt_i.sessions.start_agent(&p.agent_id).await;
                    }
                }
                let _ = tx.send(()).await;
            });
            let tc = t_sa.clone();
            gtk4::glib::spawn_future_local(async move {
                let _ = rx.recv().await;
                tc("Started all enabled agent sessions.");
            });
        });

        let stop_all = make_icon_btn(
            "media-playback-stop-symbolic",
            Some("Stop All"),
            "Stop All Running Agent Sessions",
            false,
        );
        stop_all.add_css_class("destructive-action");
        let rt_st = runtime.clone();
        let t_st = on_toast.clone();
        stop_all.connect_clicked(move |_| {
            let rt_i = rt_st.clone();
            let (tx, rx) = async_channel::bounded::<()>(1);
            rt_st.tokio_rt.spawn(async move {
                rt_i.sessions.stop_all().await;
                let _ = tx.send(()).await;
            });
            let tc = t_st.clone();
            gtk4::glib::spawn_future_local(async move {
                let _ = rx.recv().await;
                tc("Stopped all running agent sessions.");
            });
        });

        let flash_preset_btn = make_nonpro_flash_preset_btn(&runtime, &on_toast);
        hdr_row.append(&flash_preset_btn);
        hdr_row.append(&start_all);
        hdr_row.append(&stop_all);
        outer.append(&hdr_row);

        let quick_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        quick_card.add_css_class("neo-card-subtle");
        let quick_hdr = gtk4::Label::builder()
            .label("Quick Controls")
            .xalign(0.0)
            .build();
        quick_hdr.add_css_class("neo-section-title");
        let compact_box = gtk4::FlowBox::builder()
            .homogeneous(true)
            .column_spacing(8)
            .row_spacing(8)
            .min_children_per_line(2)
            .max_children_per_line(4)
            .selection_mode(gtk4::SelectionMode::None)
            .hexpand(true)
            .build();
        compact_box.add_css_class("neo-cards-flow");
        quick_card.append(&quick_hdr);
        quick_card.append(&compact_box);
        outer.append(&quick_card);

        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        outer.append(&container);

        let p = Self {
            root,
            container,
            compact_box,
            expanded_agents: Rc::new(RefCell::new(HashSet::new())),
            runtime,
            on_open_login,
            on_open_agent_logs,
            on_open_add_agent,
            on_open_edit_agent,
            on_open_add_task,
            on_open_info,
            on_toast,
        };
        p.rebuild();
        p
    }

    pub fn rebuild(&self) {
        clear_box(&self.container);
        let actions = AgentCardActions {
            on_open: {
                let info = self.on_open_info.clone();
                Rc::new(move |id: &str| info(InfoTarget::Agent(id.to_string())))
            },
            on_logs: self.on_open_agent_logs.clone(),
            on_edit: self.on_open_edit_agent.clone(),
            on_assign: {
                let oat = self.on_open_add_task.clone();
                Rc::new(move |id: &str| oat(Some(id)))
            },
            on_add: self.on_open_add_agent.clone(),
            on_toast: self.on_toast.clone(),
        };
        rebuild_cards(&self.compact_box, &self.runtime, None, &actions);
        let auth_profiles = self.runtime.db.list_auth_profiles();
        let all_agents = self.runtime.db.list_agent_profiles();
        let total_agents = all_agents.len();

        for (idx, profile) in all_agents.into_iter().enumerate() {
            let st = self.runtime.sessions.get_state(&profile.agent_id);
            let color_idx = (idx % 6) + 1;
            let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            card.add_css_class(&format!("agent-card-{color_idx}"));

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let pos_badge = gtk4::Label::new(Some(&format!("#{}", profile.position)));
            pos_badge.add_css_class("agent-num-badge");
            pos_badge.add_css_class(&format!("badge-{color_idx}"));
            let status_dot = make_status_dot(st.status);
            let title = gtk4::Label::builder()
                .label(&profile.display_name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            title.add_css_class("neo-section-title");
            let prov_pill = make_pill(profile.provider.label(), "pill-idle");
            let bound_acct = auth_profiles
                .iter()
                .find(|a| a.profile_id == profile.auth_profile_id);
            let (acct_pill_txt, acct_pill_cls) = match bound_acct {
                Some(a) if a.verification_status.is_online() => {
                    let hint = if a.account_hint.is_empty() { a.name.as_str() } else { a.account_hint.as_str() };
                    (hint.to_string(), "pill-verified")
                }
                Some(a) => (format!("{} (Login)", a.name), auth_pill_class(a.verification_status)),
                None => (format!("{} (Unbound)", profile.auth_profile_id), "pill-unverified"),
            };
            let acct_pill = make_pill(&acct_pill_txt, acct_pill_cls);
            let pill = make_pill(st.status.label(), status_pill_class(st.status));

            let is_expanded = self.expanded_agents.borrow().contains(&profile.agent_id);
            let cfg_btn = make_toggle_icon_btn(
                "preferences-system-symbolic",
                Some(if is_expanded { "Hide" } else { "Configure" }),
                "Show or hide full agent settings",
                true,
            );
            cfg_btn.set_active(is_expanded);

            let up_btn = make_icon_btn("go-up-symbolic", None, "Move Agent Up", true);
            up_btn.set_sensitive(profile.position > 1);
            let rt_up = self.runtime.clone();
            let aid_up = profile.agent_id.clone();
            let pos_up = profile.position;
            up_btn.connect_clicked(move |_| {
                if rt_up.db.move_agent_position(&aid_up, pos_up.saturating_sub(1)).is_ok() {
                    rt_up.bus.publish(crate::events::AppEvent::AgentStateChanged(aid_up.clone()));
                }
            });

            let down_btn = make_icon_btn("go-down-symbolic", None, "Move Agent Down", true);
            down_btn.set_sensitive((profile.position as usize) < total_agents);
            let rt_dn = self.runtime.clone();
            let aid_dn = profile.agent_id.clone();
            let pos_dn = profile.position;
            down_btn.connect_clicked(move |_| {
                if rt_dn.db.move_agent_position(&aid_dn, pos_dn + 1).is_ok() {
                    rt_dn.bus.publish(crate::events::AppEvent::AgentStateChanged(aid_dn.clone()));
                }
            });

            top.append(&pos_badge);
            top.append(&status_dot);
            if profile.is_custom || profile.position >= 5 {
                top.append(&make_pill("5+", "pill-shared"));
            }
            top.append(&title);
            top.append(&acct_pill);
            top.append(&prov_pill);
            top.append(&pill);
            top.append(&cfg_btn);
            top.append(&up_btn);
            top.append(&down_btn);
            card.append(&top);

            // Concise single-line spec & telemetry summary
            let info = gtk4::Label::builder()
                .label(format!(
                    "{}  •  {}  •  Mode: {}  •  Effort: {}  •  Tokens: {}  •  Done: {}",
                    profile.role.short_name(),
                    if profile.model.is_empty() { "(default model)" } else { &profile.model },
                    profile.cli_mode.as_str(),
                    profile.effort.as_str(),
                    st.total_tokens,
                    st.completed_tasks_count,
                ))
                .xalign(0.0)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            info.add_css_class("neo-muted");
            card.append(&info);

            if !st.last_error.is_empty() {
                let err_l = gtk4::Label::builder()
                    .label(format!("Error: {}", st.last_error))
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                err_l.add_css_class("pill-error");
                card.append(&err_l);
            }

            let config_body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            let config_rev = gtk4::Revealer::builder()
                .reveal_child(is_expanded)
                .transition_type(gtk4::RevealerTransitionType::SlideDown)
                .transition_duration(140)
                .build();
            config_rev.set_child(Some(&config_body));
            {
                let rev_c = config_rev.clone();
                let exp_set = self.expanded_agents.clone();
                let aid_cfg = profile.agent_id.clone();
                cfg_btn.connect_toggled(move |b| {
                    let open = b.is_active();
                    if open {
                        exp_set.borrow_mut().insert(aid_cfg.clone());
                    } else {
                        exp_set.borrow_mut().remove(&aid_cfg);
                    }
                    rev_c.set_reveal_child(open);
                    set_icon_btn(
                        b.upcast_ref(),
                        "preferences-system-symbolic",
                        Some(if open { "Hide" } else { "Configure" }),
                        "Show or hide full agent settings",
                    );
                });
            }

            // Config grid (collapsed by default inside Revealer)
            let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

            let name_entry = gtk4::Entry::builder().text(&profile.display_name).hexpand(true).build();
            let provs = [
                AiProvider::Agy,
                AiProvider::Codex,
                AiProvider::OpenCode,
                AiProvider::Claude,
                AiProvider::Gemini,
                AiProvider::Custom,
            ];
            let prov_lbls: Vec<&str> = provs.iter().map(AiProvider::label).collect();
            let prov_dd = gtk4::DropDown::from_strings(&prov_lbls);
            if let Some(p_idx) = provs.iter().position(|p| *p == profile.provider) {
                prov_dd.set_selected(p_idx as u32);
            }

            let roles = [
                AgentRole::Architect,
                AgentRole::Developer,
                AgentRole::Tester,
                AgentRole::Reviewer,
            ];
            let role_lbls = ["Architect", "Developer", "Tester / QA", "Reviewer"];
            let role_dd = gtk4::DropDown::from_strings(&role_lbls);
            if let Some(r_idx) = roles.iter().position(|r| *r == profile.role) {
                role_dd.set_selected(r_idx as u32);
            }

            let bin_entry = gtk4::Entry::builder()
                .text(&profile.cli_binary)
                .placeholder_text(profile.provider.default_binary())
                .hexpand(true)
                .build();
            let extra_entry = gtk4::Entry::builder()
                .text(&profile.extra_args)
                .placeholder_text("Optional extra CLI flags")
                .hexpand(true)
                .build();

            let model_picker = AccountModelPicker::new(self.runtime.clone());
            model_picker.sync(profile.provider, &profile.auth_profile_id, &profile.model);

            let mode_opts = ["plan", "accept-edits", "auto"];
            let mode_dd = gtk4::DropDown::from_strings(&mode_opts);
            if let Some(pos) = mode_opts.iter().position(|m| *m == profile.cli_mode.as_str()) {
                mode_dd.set_selected(pos as u32);
            }

            let eff_opts = ["low", "medium", "high", "xhigh", "max"];
            let eff_dd = gtk4::DropDown::from_strings(&eff_opts);
            if let Some(pos) = eff_opts.iter().position(|e| *e == profile.effort.as_str()) {
                eff_dd.set_selected(pos as u32);
            }

            let auth_names: Vec<String> = auth_profiles
                .iter()
                .map(|a| format!("{} ({})", a.name, a.verification_status.label()))
                .collect();
            let auth_refs: Vec<&str> = auth_names.iter().map(String::as_str).collect();
            let auth_dd = gtk4::DropDown::from_strings(&auth_refs);
            if let Some(pos) = auth_profiles
                .iter()
                .position(|a| a.profile_id == profile.auth_profile_id)
            {
                auth_dd.set_selected(pos as u32);
            }
            model_picker.bind_to_selectors(
                &prov_dd,
                &auth_dd,
                provs.to_vec(),
                auth_profiles.clone(),
                Some(bin_entry.clone()),
            );

            let sandbox_chk = gtk4::CheckButton::with_label("CLI Sandbox");
            sandbox_chk.set_active(profile.sandbox);
            let wt_chk = gtk4::CheckButton::with_label("Isolate Git Worktree");
            wt_chk.set_active(profile.isolate_worktree);
            let en_chk = gtk4::CheckButton::with_label("Enabled");
            en_chk.set_active(profile.enabled);

            grid.attach(&gtk4::Label::builder().label("Name:").xalign(0.0).build(), 0, 0, 1, 1);
            grid.attach(&name_entry, 1, 0, 1, 1);
            grid.attach(&gtk4::Label::builder().label("Role Position:").xalign(0.0).build(), 2, 0, 1, 1);
            grid.attach(&role_dd, 3, 0, 1, 1);
            grid.attach(&gtk4::Label::builder().label("AI Provider:").xalign(0.0).build(), 0, 1, 1, 1);
            grid.attach(&prov_dd, 1, 1, 1, 1);
            grid.attach(&gtk4::Label::builder().label("CLI Binary:").xalign(0.0).build(), 2, 1, 1, 1);
            grid.attach(&bin_entry, 3, 1, 1, 1);
            grid.attach(&gtk4::Label::builder().label("Model:").xalign(0.0).build(), 0, 2, 1, 1);
            grid.attach(&model_picker.dropdown, 1, 2, 1, 1);
            grid.attach(&gtk4::Label::builder().label("CLI Mode:").xalign(0.0).build(), 2, 2, 1, 1);
            grid.attach(&mode_dd, 3, 2, 1, 1);
            grid.attach(&gtk4::Label::builder().label("Effort:").xalign(0.0).build(), 0, 3, 1, 1);
            grid.attach(&eff_dd, 1, 3, 1, 1);
            grid.attach(&gtk4::Label::builder().label("Account Profile:").xalign(0.0).build(), 2, 3, 1, 1);
            grid.attach(&auth_dd, 3, 3, 1, 1);
            grid.attach(&gtk4::Label::builder().label("Extra CLI Args:").xalign(0.0).build(), 0, 4, 1, 1);
            grid.attach(&extra_entry, 1, 4, 3, 1);
            config_body.append(&grid);

            let flags_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
            flags_row.append(&sandbox_chk);
            flags_row.append(&wt_chk);
            flags_row.append(&en_chk);
            config_body.append(&flags_row);

            let sys_tv = gtk4::TextView::builder()
                .wrap_mode(gtk4::WrapMode::WordChar)
                .top_margin(4)
                .bottom_margin(4)
                .build();
            sys_tv.add_css_class("neo-code-editor");
            sys_tv.buffer().set_text(&profile.system_instructions);
            let sys_sc = gtk4::ScrolledWindow::builder().min_content_height(64).max_content_height(96).build();
            sys_sc.set_child(Some(&sys_tv));
            config_body.append(&sys_sc);

            // Buttons
            let act_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let save_btn = make_icon_btn("document-save-symbolic", Some("Save"), "Save Agent Profile", true);
            save_btn.add_css_class("suggested-action");
            let prof_c = profile.clone();
            let rt_sv = self.runtime.clone();
            let ap_c = auth_profiles.clone();
            let mp_c = model_picker.clone();
            let toast_sv = self.on_toast.clone();
            save_btn.connect_clicked(move |_| {
                let mut updated = prof_c.clone();
                let new_name = name_entry.text().trim().to_string();
                if !new_name.is_empty() {
                    updated.display_name = new_name;
                }
                updated.provider = provs
                    .get(prov_dd.selected() as usize)
                    .copied()
                    .unwrap_or(updated.provider);
                updated.role = roles
                    .get(role_dd.selected() as usize)
                    .copied()
                    .unwrap_or(updated.role);
                updated.cli_binary = bin_entry.text().trim().to_string();
                updated.extra_args = extra_entry.text().trim().to_string();
                updated.model = mp_c.selected_model();
                updated.cli_mode = CliMode::from_str(
                    mode_opts
                        .get(mode_dd.selected() as usize)
                        .copied()
                        .unwrap_or("accept-edits"),
                );
                updated.effort = crate::models::sync_effort_for_model(
                    &updated.model,
                    EffortLevel::from_str(
                        eff_opts
                            .get(eff_dd.selected() as usize)
                            .copied()
                            .unwrap_or("medium"),
                    ),
                );
                if let Some(ap) = ap_c.get(auth_dd.selected() as usize) {
                    updated.auth_profile_id = ap.profile_id.clone();
                }
                updated.sandbox = sandbox_chk.is_active();
                updated.isolate_worktree = wt_chk.is_active();
                updated.enabled = en_chk.is_active();
                let b = sys_tv.buffer();
                updated.system_instructions = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
                match rt_sv.db.upsert_agent_profile(&updated) {
                    Ok(()) => {
                        rt_sv.bus.publish(crate::events::AppEvent::AgentStateChanged(updated.agent_id.clone()));
                        toast_sv(&format!("Saved configuration for {}.", updated.display_name));
                    }
                    Err(e) => toast_sv(&format!("Failed saving agent: {e}")),
                }
            });

            let assign_task_btn = make_icon_btn("list-add-symbolic", Some("Task"), "Assign New Task to Agent", true);
            let aid_at = profile.agent_id.clone();
            let oat_ag = self.on_open_add_task.clone();
            assign_task_btn.connect_clicked(move |_| oat_ag(Some(&aid_at)));

            let start_btn = make_icon_btn("media-playback-start-symbolic", Some("Start"), "Start Agent Session", true);
            let pause_btn = make_icon_btn("media-playback-pause-symbolic", Some("Pause"), "Pause / Resume Agent Session", true);
            let stop_btn = make_icon_btn("media-playback-stop-symbolic", Some("Stop"), "Stop Agent Session", true);
            let login_bind_btn = if bound_acct.is_some_and(|a| a.verification_status.is_online()) {
                make_icon_btn(
                    "object-select-symbolic",
                    Some("Auth OK"),
                    "Account Logged In & Bound — Click to Switch / Re-Auth",
                    true,
                )
            } else {
                let b = make_icon_btn(
                    "dialog-password-symbolic",
                    Some("Login"),
                    "Login & Bind Account for this Agent",
                    true,
                );
                b.add_css_class("suggested-action");
                b
            };

            let aid_lb = profile.agent_id.clone();
            let pid_lb = profile.auth_profile_id.clone();
            let ol_ag = self.on_open_login.clone();
            login_bind_btn.connect_clicked(move |_| ol_ag(Some(&aid_lb), Some(&pid_lb)));

            let aid1 = profile.agent_id.clone();
            let rt1 = self.runtime.clone();
            start_btn.connect_clicked(move |_| {
                let r = rt1.clone();
                let a = aid1.clone();
                rt1.tokio_rt.spawn(async move {
                    let _ = r.sessions.start_agent(&a).await;
                });
            });

            let aid2 = profile.agent_id.clone();
            let rt2 = self.runtime.clone();
            pause_btn.connect_clicked(move |_| {
                let r = rt2.clone();
                let a = aid2.clone();
                let paused = matches!(r.sessions.get_state(&a).status, AgentStatus::Paused | AgentStatus::PausedRateLimit);
                rt2.tokio_rt.spawn(async move {
                    if paused {
                        let _ = r.sessions.resume_agent(&a).await;
                    } else {
                        r.sessions.pause_agent(&a, false, "").await;
                    }
                });
            });

            let aid3 = profile.agent_id.clone();
            let rt3 = self.runtime.clone();
            stop_btn.connect_clicked(move |_| {
                let r = rt3.clone();
                let a = aid3.clone();
                rt3.tokio_rt.spawn(async move {
                    r.sessions.stop_agent(&a).await;
                });
            });

            act_row.append(&save_btn);
            let info_btn = make_icon_btn("dialog-information-symbolic", Some("Info"), "Full Agent Details", true);
            let oinf_ag = self.on_open_info.clone();
            let aid_inf = profile.agent_id.clone();
            info_btn.connect_clicked(move |_| oinf_ag(InfoTarget::Agent(aid_inf.clone())));
            let edit_btn = make_icon_btn("document-edit-symbolic", Some("Edit"), "Open Agent Edit Modal", true);
            let oed_ag = self.on_open_edit_agent.clone();
            let aid_ed = profile.agent_id.clone();
            edit_btn.connect_clicked(move |_| oed_ag(&aid_ed));
            act_row.append(&info_btn);
            act_row.append(&edit_btn);
            act_row.append(&assign_task_btn);
            act_row.append(&login_bind_btn);
            act_row.append(&start_btn);
            act_row.append(&pause_btn);
            act_row.append(&stop_btn);

            let en_toggle_btn = make_icon_btn(
                if profile.enabled { "system-shutdown-symbolic" } else { "object-select-symbolic" },
                Some(if profile.enabled { "Disable" } else { "Enable" }),
                if profile.enabled {
                    "Disable this agent so it does not claim queued tasks"
                } else {
                    "Enable this agent to claim queued tasks"
                },
                true,
            );
            {
                let rt_en = self.runtime.clone();
                let prof_en = profile.clone();
                let t_en = self.on_toast.clone();
                en_toggle_btn.connect_clicked(move |btn| {
                    crate::ui::agent_cards::toggle_agent_enabled(btn, &rt_en, &prof_en, &t_en);
                });
            }
            act_row.append(&en_toggle_btn);

            if profile.is_custom {
                let rm_btn = make_icon_btn("edit-delete-symbolic", Some("Remove"), "Remove Custom Agent", true);
                rm_btn.add_css_class("destructive-action");
                let rt_rm = self.runtime.clone();
                let aid_rm = profile.agent_id.clone();
                let name_rm = profile.display_name.clone();
                let t_rm = self.on_toast.clone();
                rm_btn.connect_clicked(move |btn| {
                    let Some(win) = btn
                        .root()
                        .and_then(|r| r.downcast::<gtk4::Window>().ok())
                    else {
                        return;
                    };
                    let r = rt_rm.clone();
                    let a = aid_rm.clone();
                    let tc = t_rm.clone();
                    confirm_action(
                        &win,
                        "Remove agent?",
                        &format!(
                            "This permanently removes custom agent '{}'. Stop any running work first. This cannot be undone.",
                            name_rm
                        ),
                        "Remove Agent",
                        Rc::new(move || {
                            let r2 = r.clone();
                            let a2 = a.clone();
                            let tc2 = tc.clone();
                            let (tx, rx) = async_channel::bounded::<Result<(), String>>(1);
                            r2.tokio_rt.spawn(async move {
                                let res = r2.sessions.remove_custom_agent(&a2).await;
                                let _ = tx.send(res).await;
                            });
                            gtk4::glib::spawn_future_local(async move {
                                if let Ok(res) = rx.recv().await {
                                    match res {
                                        Ok(()) => tc2("Removed custom agent."),
                                        Err(e) => tc2(&e),
                                    }
                                }
                            });
                        }),
                    );
                });
                act_row.append(&rm_btn);
            }

            config_body.append(&act_row);
            card.append(&config_rev);
            self.container.append(&card);
        }
    }
}

// ============================================================================
// 3. ACCOUNTS PAGE (MULTI-ACCOUNT AUTHENTICATION PROFILES)
// ============================================================================

#[derive(Clone)]
struct AccountCardInputs {
    profile_id: String,
    mode_dd: gtk4::DropDown,
    hint_entry: gtk4::Entry,
    dir_entry: gtk4::Entry,
    adc_entry: gtk4::Entry,
    proj_entry: gtk4::Entry,
}

#[derive(Clone)]
pub struct AccountsPage {
    pub root: gtk4::ScrolledWindow,
    summary_lbl: gtk4::Label,
    cards_box: gtk4::Box,
    card_inputs: Rc<RefCell<Vec<AccountCardInputs>>>,
    runtime: AppRuntime,
    parent_win: libadwaita::ApplicationWindow,
    on_open_login: OpenLoginCb,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl AccountsPage {
    fn save_all_card_inputs(&self) -> Result<usize, String> {
        let modes = [
            AuthMode::OsKeyring,
            AuthMode::Adc,
            AuthMode::CodexHome,
            AuthMode::OpenCodeHome,
        ];
        let inputs = self.card_inputs.borrow().clone();
        let mut count = 0usize;
        for item in inputs {
            if let Some(mut cur) = self.runtime.db.get_auth_profile(&item.profile_id) {
                let new_mode = modes
                    .get(item.mode_dd.selected() as usize)
                    .copied()
                    .unwrap_or(cur.auth_mode);
                let mode_changed = cur.auth_mode != new_mode;
                cur.auth_mode = new_mode;
                cur.account_hint = item.hint_entry.text().trim().to_string();
                if mode_changed {
                    cur.verification_status = AuthVerificationStatus::Unverified;
                    cur.last_error.clear();
                    cur.quota_buckets.clear();
                    if cur.auth_mode.managed_subdir().is_some()
                        && (cur.gcloud_config_dir.trim().is_empty()
                            || cur.gcloud_config_dir.contains("neo-a2a-desktop"))
                    {
                        cur.gcloud_config_dir = self
                            .runtime
                            .auth
                            .managed_profile_dir(cur.auth_mode, &item.profile_id)
                            .to_string_lossy()
                            .into_owned();
                    }
                } else if matches!(
                    cur.auth_mode,
                    AuthMode::Adc | AuthMode::CodexHome | AuthMode::OpenCodeHome
                ) {
                    cur.gcloud_config_dir = item.dir_entry.text().trim().to_string();
                }
                if cur.auth_mode == AuthMode::Adc {
                    cur.adc_credentials_path = item.adc_entry.text().trim().to_string();
                    cur.gcp_project_id = item.proj_entry.text().trim().to_string();
                }
                self.runtime
                    .db
                    .upsert_auth_profile(&cur)
                    .map_err(|e| e.to_string())?;
                count += 1;
            }
        }
        self.runtime
            .db
            .checkpoint_and_sync_db()
            .map_err(|e| e.to_string())?;
        Ok(count)
    }

    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_open_login: OpenLoginCb,
        on_open_info: Rc<dyn Fn(InfoTarget)>,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let outer = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&outer));

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let hdr = gtk4::Label::builder()
            .label("Accounts & Multi-CLI Auth Profiles")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");
        hdr_row.append(&hdr);

        let verify_all_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Verify All"),
            "Verify All Account Logins & Quotas",
            false,
        );
        let rt_va = runtime.clone();
        let toast_va = on_toast.clone();
        verify_all_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let (tx, rx) = async_channel::bounded::<(usize, usize)>(1);
            let rt_i = rt_va.clone();
            rt_va.tokio_rt.spawn(async move {
                let all = rt_i.verify_all_and_models().await;
                let online = all.iter().filter(|p| p.verification_status.is_online()).count();
                let _ = tx.send((online, all.len())).await;
            });
            let bc = btn.clone();
            let tc = toast_va.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok((online, total)) = rx.recv().await {
                    bc.set_sensitive(true);
                    tc(&format!("Verified all accounts: {online}/{total} online."));
                }
            });
        });

        let import_host_btn = make_icon_btn(
            "emblem-system-symbolic",
            Some("Detect Host"),
            "Detect Host Codex / OpenCode Logins",
            false,
        );
        let rt_ih = runtime.clone();
        let toast_ih = on_toast.clone();
        import_host_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let (tx, rx) = async_channel::bounded::<String>(1);
            let rt_i = rt_ih.clone();
            rt_ih.tokio_rt.spawn(async move {
                let mut touched = Vec::new();
                if crate::auth::which_binary("codex").is_some()
                    && rt_i.db.get_auth_profile("account-codex-host").is_none()
                {
                    let codex_hint = crate::platform::platform_home_hint(".codex");
                    let p = AuthProfile {
                        profile_id: "account-codex-host".into(),
                        name: format!("Codex Host ({codex_hint})"),
                        account_hint: String::new(),
                        auth_mode: AuthMode::CodexHome,
                        adc_credentials_path: String::new(),
                        gcloud_config_dir: String::new(),
                        gcp_project_id: String::new(),
                        secret_label: String::new(),
                        verification_status: AuthVerificationStatus::Unverified,
                        last_verified_at: None,
                        last_error: String::new(),
                        quota_buckets: Vec::new(),
                        notes: format!("Default host OpenAI Codex login ({codex_hint}). For additional Codex accounts, add an isolated CODEX_HOME slot."),
                    };
                    if rt_i.db.upsert_auth_profile(&p).is_ok() {
                        touched.push("Codex");
                    }
                }
                if crate::auth::which_binary("opencode").is_some()
                    && rt_i.db.get_auth_profile("account-opencode-host").is_none()
                {
                    let home_hint = crate::platform::platform_home_hint("");
                    let oc_hint = crate::platform::platform_home_hint(".local/share/opencode");
                    let p = AuthProfile {
                        profile_id: "account-opencode-host".into(),
                        name: format!("OpenCode Host ({home_hint})"),
                        account_hint: String::new(),
                        auth_mode: AuthMode::OpenCodeHome,
                        adc_credentials_path: String::new(),
                        gcloud_config_dir: String::new(),
                        gcp_project_id: String::new(),
                        secret_label: String::new(),
                        verification_status: AuthVerificationStatus::Unverified,
                        last_verified_at: None,
                        last_error: String::new(),
                        quota_buckets: Vec::new(),
                        notes: format!("Default host OpenCode login ({oc_hint})."),
                    };
                    if rt_i.db.upsert_auth_profile(&p).is_ok() {
                        touched.push("OpenCode");
                    }
                }
                let all = rt_i.verify_all_and_models().await;
                let online = all.iter().filter(|p| p.verification_status.is_online()).count();
                let msg = if touched.is_empty() {
                    format!("Re-verified all existing accounts ({online}/{} online).", all.len())
                } else {
                    format!("Added & verified host CLI slot(s): {} ({online}/{} online).", touched.join(", "), all.len())
                };
                let _ = tx.send(msg).await;
            });
            let bc = btn.clone();
            let tc = toast_ih.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(m) = rx.recv().await {
                    bc.set_sensitive(true);
                    tc(&m);
                }
            });
        });

        let add_btn = make_icon_btn("list-add-symbolic", Some("Account"), "Add New Account Slot", false);
        let ol_add = on_open_login.clone();
        add_btn.connect_clicked(move |_| ol_add(None, Some("__NEW__")));

        let login_wizard_btn = make_icon_btn(
            "dialog-password-symbolic",
            Some("Login"),
            "Open Login Account Wizard for Agent",
            false,
        );
        login_wizard_btn.add_css_class("suggested-action");
        let ol_ac_hdr = on_open_login.clone();
        login_wizard_btn.connect_clicked(move |_| ol_ac_hdr(Some("architect"), None));

        let acct_flash_btn = make_nonpro_flash_preset_btn(&runtime, &on_toast);
        hdr_row.append(&verify_all_btn);
        hdr_row.append(&import_host_btn);
        hdr_row.append(&acct_flash_btn);
        hdr_row.append(&add_btn);
        hdr_row.append(&login_wizard_btn);
        outer.append(&hdr_row);

        let isolation_banner = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        isolation_banner.add_css_class("neo-banner-error");
        let isolation_title = gtk4::Label::builder()
            .label("BLOCKED: Multi-account isolation not verified")
            .xalign(0.0)
            .build();
        isolation_title.add_css_class("neo-section-title");
        let isolation_short = gtk4::Label::builder()
            .label("agy has no --profile/--account flag. Account A uses OS keyring; B-D are experimental ADC slots; Codex/OpenCode isolate via CODEX_HOME/HOME.")
            .wrap(true)
            .xalign(0.0)
            .build();
        isolation_short.add_css_class("neo-muted");
        let iso_exp = gtk4::Expander::builder()
            .label("Authentication & Isolation Details")
            .expanded(false)
            .build();
        let isolation_body = gtk4::Label::builder()
            .label(concat!(
                "• Antigravity (`agy` v1.5.24): Account A uses OS Keyring OAuth (`agy acp --login`, single session). Accounts B–D use `AGY_ADC_AUTH=true` with isolated `CLOUDSDK_CONFIG` / external ADC JSON.\n",
                "• Gmail Non-Pro Models: `agy` non-Pro defaults to `gemini-4-hydrogen-medium`; Gemini CLI (`gemini`) defaults to `gemini-3.8-flash`.\n",
                "• OpenAI Codex (`codex`): Isolated `CODEX_HOME` profiles via OAuth, `--device-auth`, or `--with-api-key`.\n",
                "• OpenCode (`opencode`): Isolated `HOME` directories via `opencode auth login` and `opencode auth list`.\n",
                "• Zero secrets stored in SQLite; never auto-switches accounts on rate limits."
            ))
            .wrap(true)
            .xalign(0.0)
            .margin_top(6)
            .build();
        isolation_body.add_css_class("neo-muted");
        iso_exp.set_child(Some(&isolation_body));
        isolation_banner.append(&isolation_title);
        isolation_banner.append(&isolation_short);
        isolation_banner.append(&iso_exp);
        outer.append(&isolation_banner);

        let summary_card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        summary_card.add_css_class("neo-card-subtle");
        let summary_lbl = gtk4::Label::builder()
            .label("Checking account login status & CLI versions...")
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        summary_lbl.add_css_class("neo-mono");
        summary_card.append(&summary_lbl);
        outer.append(&summary_card);

        let cards_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        outer.append(&cards_box);
        let card_inputs: Rc<RefCell<Vec<AccountCardInputs>>> = Rc::new(RefCell::new(Vec::new()));

        let db_toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let save_all_db_btn = make_icon_btn(
            "document-save-symbolic",
            Some("Save DB"),
            "Save All Accounts to SQLite DB",
            false,
        );
        save_all_db_btn.add_css_class("suggested-action");
        let export_db_btn = make_icon_btn(
            "document-save-as-symbolic",
            Some("Export DB"),
            "Export Accounts DB Backup (.json)",
            false,
        );
        let import_db_btn = make_icon_btn(
            "folder-symbolic",
            Some("Restore DB"),
            "Restore Accounts DB from Backup (.json)",
            false,
        );
        let db_path_lbl = gtk4::Label::builder()
            .label(format!("SQLite DB: {}", runtime.db.db_path.display()))
            .xalign(1.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::Middle)
            .build();
        db_path_lbl.add_css_class("neo-mono");
        db_toolbar.append(&save_all_db_btn);
        db_toolbar.append(&export_db_btn);
        db_toolbar.append(&import_db_btn);
        db_toolbar.append(&db_path_lbl);
        outer.insert_child_after(&db_toolbar, Some(&summary_card));

        // Quick Login Options Bar by AI Provider (Gemini, OpenCode, Codex, Other AI)
        let prov_login_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        prov_login_bar.add_css_class("neo-card-subtle");
        prov_login_bar.append(
            &gtk4::Label::builder()
                .label("Login by AI Option:")
                .xalign(0.0)
                .build(),
        );
        for (ico, lbl, tip, opt_key, prof_id) in [
            ("dialog-password-symbolic", "Gemini", "Login Gemini (agy OS Keyring OAuth)", "gemini", Some("account-a")),
            ("mail-send-symbolic", "Multi-Gmail", "Login Gemini Multi-Gmail (ADC)", "adc", Some("__NEW__")),
            ("utilities-terminal-symbolic", "OpenCode", "Login OpenCode Isolated HOME", "opencode", Some("__NEW__")),
            ("system-run-symbolic", "Codex", "Login OpenAI Codex (CODEX_HOME)", "codex", Some("__NEW__")),
            ("emblem-system-symbolic", "Other AI", "Login Other AI CLI (Claude / Gemini CLI / Custom)", "other", Some("__NEW__")),
        ] {
            let b = make_icon_btn(ico, Some(lbl), tip, true);
            let pw_o = parent_win.clone();
            let rt_o = runtime.clone();
            let t_o = on_toast.clone();
            let opt_s = opt_key.to_string();
            let pid_s = prof_id.map(str::to_string);
            b.connect_clicked(move |_| {
                crate::ui::login_dialog::open_login_account_dialog_with_option(
                    &pw_o,
                    rt_o.clone(),
                    None,
                    pid_s.as_deref(),
                    Some(&opt_s),
                    t_o.clone(),
                );
            });
            prov_login_bar.append(&b);
        }
        outer.insert_child_after(&prov_login_bar, Some(&db_toolbar));

        let p = Self {
            root,
            summary_lbl,
            cards_box,
            card_inputs,
            runtime: runtime.clone(),
            parent_win: parent_win.clone(),
            on_open_login,
            on_open_info,
            on_toast: on_toast.clone(),
        };

        {
            let p_sv = p.clone();
            let rt_sv = runtime.clone();
            let t_sv = on_toast.clone();
            save_all_db_btn.connect_clicked(move |_| match p_sv.save_all_card_inputs() {
                Ok(n) => {
                    rt_sv
                        .bus
                        .publish(crate::events::AppEvent::AuthProfileUpdated("all".into()));
                    t_sv(&format!(
                        "Saved all {n} accounts & synced SQLite DB ({}).",
                        rt_sv.db.db_path.display()
                    ));
                }
                Err(e) => t_sv(&format!("Save DB blocked: {e}")),
            });
        }
        {
            let p_ex = p.clone();
            let rt_ex = runtime.clone();
            let pw_ex = parent_win.clone();
            let t_ex = on_toast.clone();
            export_db_btn.connect_clicked(move |_| {
                if let Err(e) = p_ex.save_all_card_inputs() {
                    t_ex(&format!("Save DB blocked before export: {e}"));
                    return;
                }
                let dlg = gtk4::FileDialog::builder()
                    .title("Export Accounts DB Snapshot (Zero Secrets)")
                    .initial_name("neo-a2a-accounts-backup.json")
                    .build();
                let rt_c = rt_ex.clone();
                let tc = t_ex.clone();
                dlg.save(Some(&pw_ex), gtk4::gio::Cancellable::NONE, move |res| {
                    if let Ok(file) = res
                        && let Some(path) = file.path()
                    {
                        match rt_c
                            .db
                            .export_accounts_backup_json()
                            .and_then(|json| Ok(std::fs::write(&path, json)?))
                        {
                            Ok(()) => tc(&format!("Exported zero-secret accounts backup to {}", path.display())),
                            Err(e) => tc(&format!("Export failed: {e}")),
                        }
                    }
                });
            });
        }
        {
            let rt_im = runtime;
            let pw_im = parent_win;
            let t_im = on_toast;
            import_db_btn.connect_clicked(move |_| {
                let dlg = gtk4::FileDialog::builder()
                    .title("Restore Accounts DB Snapshot")
                    .build();
                let rt_c = rt_im.clone();
                let tc = t_im.clone();
                dlg.open(Some(&pw_im), gtk4::gio::Cancellable::NONE, move |res| {
                    if let Ok(file) = res
                        && let Some(path) = file.path()
                    {
                        match std::fs::read_to_string(&path)
                            .map_err(anyhow::Error::from)
                            .and_then(|s| rt_c.db.import_accounts_backup_json(&s))
                        {
                            Ok((accts, binds)) => {
                                rt_c.bus
                                    .publish(crate::events::AppEvent::AuthProfileUpdated("all".into()));
                                rt_c.bus
                                    .publish(crate::events::AppEvent::AgentStateChanged("all".into()));
                                tc(&format!(
                                    "Restored {accts} account(s) & {binds} agent bindings into DB (click Verify All to check live sessions)."
                                ));
                            }
                            Err(e) => tc(&format!("Restore failed: {e}")),
                        }
                    }
                });
            });
        }

        p.rebuild();
        p
    }

    pub fn rebuild(&self) {
        clear_box(&self.cards_box);
        self.card_inputs.borrow_mut().clear();
        let profiles = self.runtime.db.list_auth_profiles();
        let online_cnt = profiles
            .iter()
            .filter(|p| p.verification_status.is_online())
            .count();
        let versions = self.runtime.auth.detect_backend_versions();
        let agy_v = versions
            .get(&AuthMode::OsKeyring)
            .map(String::as_str)
            .unwrap_or("agy");
        let codex_v = versions
            .get(&AuthMode::CodexHome)
            .map(String::as_str)
            .unwrap_or("codex");
        let oc_v = versions
            .get(&AuthMode::OpenCodeHome)
            .map(String::as_str)
            .unwrap_or("opencode");
        let gcloud_v = crate::auth::probe_cli_version("gcloud");
        self.summary_lbl.set_text(&format!(
            "LOGIN SUCCESS ✓: {online_cnt}/{} account(s) online   |   CLI Versions: {}  •  {}  •  {}  •  gcloud: {}",
            profiles.len(),
            agy_v,
            codex_v,
            oc_v,
            gcloud_v
        ));

        for profile in profiles {
            let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
            card.add_css_class("neo-card");

            let cli_ver = self.runtime.auth.backend_version_label(profile.auth_mode);
            let done_cls = if profile.verification_status.is_online() {
                "pill-verified"
            } else {
                auth_pill_class(profile.verification_status)
            };
            let done_pill = make_pill(profile.verification_status.login_done_label(), done_cls);
            let ver_pill = make_pill(&format!("ver: {cli_ver}"), "pill-idle");

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let name_lbl = gtk4::Label::builder().label(&profile.name).xalign(0.0).build();
            name_lbl.add_css_class("neo-section-title");
            let mode_pill = make_pill(profile.auth_mode.label(), "pill-idle");
            let spacer = gtk4::Box::builder().hexpand(true).build();
            let st_pill = make_pill(
                profile.verification_status.label(),
                auth_pill_class(profile.verification_status),
            );
            top.append(&name_lbl);
            top.append(&mode_pill);
            top.append(&ver_pill);
            top.append(&spacer);
            top.append(&done_pill);
            top.append(&st_pill);
            card.append(&top);

            let verified_ts_str = profile
                .last_verified_at
                .and_then(|ts| DateTime::from_timestamp(ts as i64, 0))
                .map(|dt| {
                    dt.with_timezone(&Local)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_else(|| "not verified yet".into());
            let meta_lbl = gtk4::Label::builder()
                .label(format!(
                    "Slot ID: {}   •   Backend Version: {}   •   Last Checked: {}",
                    profile.profile_id, cli_ver, verified_ts_str
                ))
                .wrap(true)
                .xalign(0.0)
                .build();
            meta_lbl.add_css_class("neo-mono");
            card.append(&meta_lbl);

            let acct_models = self
                .runtime
                .account_models
                .lock()
                .unwrap()
                .get(&profile.profile_id)
                .cloned()
                .unwrap_or_default();
            let acct_models_summary = if acct_models.is_empty() {
                "Account Models : (verify account to load models)".into()
            } else {
                let preview: Vec<&str> = acct_models
                    .iter()
                    .take(6)
                    .map(|m| m.model_id.as_str())
                    .collect();
                let extra = acct_models.len().saturating_sub(preview.len());
                if extra > 0 {
                    format!(
                        "Account Models ({}) : {}, … (+{} more)",
                        acct_models.len(),
                        preview.join(", "),
                        extra
                    )
                } else {
                    format!("Account Models ({}) : {}", acct_models.len(), preview.join(", "))
                }
            };
            let acct_models_lbl = gtk4::Label::builder()
                .label(acct_models_summary)
                .wrap(true)
                .xalign(0.0)
                .build();
            acct_models_lbl.add_css_class("neo-mono");
            card.append(&acct_models_lbl);

            let notes_lbl = gtk4::Label::builder()
                .label(&profile.notes)
                .wrap(true)
                .xalign(0.0)
                .build();
            notes_lbl.add_css_class("neo-muted");
            card.append(&notes_lbl);

            // Editable mode, label, and isolation paths (zero secrets!)
            let form = gtk4::Grid::builder().column_spacing(10).row_spacing(6).build();

            let modes = [
                AuthMode::OsKeyring,
                AuthMode::Adc,
                AuthMode::CodexHome,
                AuthMode::OpenCodeHome,
            ];
            let mode_labels: Vec<&str> = modes.iter().map(AuthMode::label).collect();
            let mode_dd = gtk4::DropDown::from_strings(&mode_labels);
            if let Some(m_pos) = modes.iter().position(|m| *m == profile.auth_mode) {
                mode_dd.set_selected(m_pos as u32);
            }

            form.attach(&gtk4::Label::builder().label("Auth Backend:").xalign(0.0).build(), 0, 0, 1, 1);
            form.attach(&mode_dd, 1, 0, 2, 1);

            form.attach(&gtk4::Label::builder().label("Account Label:").xalign(0.0).build(), 0, 1, 1, 1);
            let hint_entry = gtk4::Entry::builder()
                .text(&profile.account_hint)
                .placeholder_text("Optional label (e.g., work@gmail.com or codex-work)")
                .hexpand(true)
                .build();
            form.attach(&hint_entry, 1, 1, 2, 1);

            let dir_entry = gtk4::Entry::builder()
                .text(&profile.gcloud_config_dir)
                .placeholder_text("Isolated config dir (empty = host default for Codex/OpenCode)")
                .hexpand(true)
                .build();
            let adc_entry = gtk4::Entry::builder()
                .text(&profile.adc_credentials_path)
                .placeholder_text("/path/to/external-adc.json (never copied into DB)")
                .hexpand(true)
                .build();
            let proj_entry = gtk4::Entry::builder()
                .text(&profile.gcp_project_id)
                .placeholder_text("Optional GOOGLE_CLOUD_QUOTA_PROJECT")
                .hexpand(true)
                .build();

            if matches!(
                profile.auth_mode,
                AuthMode::Adc | AuthMode::CodexHome | AuthMode::OpenCodeHome
            ) {
                let dir_lbl = match profile.auth_mode {
                    AuthMode::CodexHome => "CODEX_HOME Dir:",
                    AuthMode::OpenCodeHome => "OpenCode HOME:",
                    _ => "CLOUDSDK_CONFIG:",
                };
                form.attach(&gtk4::Label::builder().label(dir_lbl).xalign(0.0).build(), 0, 2, 1, 1);
                form.attach(&dir_entry, 1, 2, 2, 1);
            }

            if profile.auth_mode == AuthMode::Adc {
                form.attach(&gtk4::Label::builder().label("ADC JSON Path:").xalign(0.0).build(), 0, 3, 1, 1);
                form.attach(&adc_entry, 1, 3, 1, 1);
                let browse_btn = make_icon_btn(
                    "folder-symbolic",
                    Some("Browse"),
                    "Browse External ADC JSON Credentials File",
                    true,
                );
                let pw_b = self.parent_win.clone();
                let ae_b = adc_entry.clone();
                browse_btn.connect_clicked(move |_| {
                    let dlg = gtk4::FileDialog::builder().title("Select External ADC JSON").build();
                    let ae_c = ae_b.clone();
                    dlg.open(Some(&pw_b), gtk4::gio::Cancellable::NONE, move |res| {
                        if let Ok(f) = res
                            && let Some(p) = f.path()
                        {
                            ae_c.set_text(&p.to_string_lossy());
                        }
                    });
                });
                form.attach(&browse_btn, 2, 3, 1, 1);

                form.attach(&gtk4::Label::builder().label("GCP Project ID:").xalign(0.0).build(), 0, 4, 1, 1);
                form.attach(&proj_entry, 1, 4, 2, 1);
            }
            card.append(&form);

            if profile.verification_status.is_online() {
                let ok_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                ok_box.add_css_class("neo-banner-success");
                let ok_l = gtk4::Label::builder()
                    .label(format!(
                        "✓ LOGIN SUCCESS — Active & verified ({}). Bound agents run directly without re-login.",
                        cli_ver
                    ))
                    .wrap(true)
                    .xalign(0.0)
                    .build();
                ok_box.append(&ok_l);
                card.append(&ok_box);
            } else if !profile.last_error.is_empty() {
                let err_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let is_optional_unconfigured_adc =
                    profile.auth_mode == AuthMode::Adc && profile.last_error.contains("gcloud");
                err_box.add_css_class(if is_optional_unconfigured_adc {
                    "neo-banner-info"
                } else {
                    "neo-banner-error"
                });
                let err_l = gtk4::Label::builder().label(&profile.last_error).wrap(true).xalign(0.0).build();
                err_box.append(&err_l);
                card.append(&err_box);
            }

            if !profile.quota_buckets.is_empty() {
                let qbox = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                qbox.add_css_class("neo-card-subtle");
                for b in profile.quota_buckets.iter().take(4) {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    let lbl = gtk4::Label::builder()
                        .label(format!("{} ({})", b.name, b.window))
                        .xalign(0.0)
                        .hexpand(true)
                        .build();
                    lbl.add_css_class("neo-muted");
                    let pct = gtk4::Label::builder()
                        .label(format!("{:.0}% remaining", b.remaining_fraction * 100.0))
                        .build();
                    pct.add_css_class("neo-mono");
                    row.append(&lbl);
                    row.append(&pct);
                    qbox.append(&row);
                    let bar = gtk4::ProgressBar::new();
                    bar.set_fraction(b.remaining_fraction.clamp(0.0, 1.0));
                    qbox.append(&bar);
                }
                card.append(&qbox);
            }

            // Action Buttons
            let act = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let save_btn = make_icon_btn("document-save-symbolic", Some("Save"), "Save Account Settings", true);
            let connect_btn = if profile.verification_status.is_online() {
                make_icon_btn(
                    "dialog-password-symbolic",
                    Some("Re-Auth"),
                    "Switch or Re-Authenticate Account",
                    true,
                )
            } else {
                let b = make_icon_btn(
                    "dialog-password-symbolic",
                    Some("Connect"),
                    "Connect / Login Account",
                    true,
                );
                b.add_css_class("suggested-action");
                b
            };
            let verify_btn = make_icon_btn(
                "view-refresh-symbolic",
                Some("Verify"),
                "Verify Account Session & Quota Limits",
                true,
            );
            let disconnect_btn = make_icon_btn(
                "process-stop-symbolic",
                Some("Disconnect"),
                "Safely Pause Bound Agents & Disconnect Session",
                true,
            );

            self.card_inputs.borrow_mut().push(AccountCardInputs {
                profile_id: profile.profile_id.clone(),
                mode_dd: mode_dd.clone(),
                hint_entry: hint_entry.clone(),
                dir_entry: dir_entry.clone(),
                adc_entry: adc_entry.clone(),
                proj_entry: proj_entry.clone(),
            });

            let save_fields = {
                let page = self.clone();
                move || -> Result<(), String> {
                    let _ = page.save_all_card_inputs()?;
                    Ok(())
                }
            };

            let sf1 = save_fields.clone();
            let t1 = self.on_toast.clone();
            let rt_s = self.runtime.clone();
            let pid_s = profile.profile_id.clone();
            save_btn.connect_clicked(move |_| match sf1() {
                Ok(()) => {
                    rt_s.bus.publish(crate::events::AppEvent::AuthProfileUpdated(pid_s.clone()));
                    t1("Saved account configuration.");
                }
                Err(e) => t1(&format!("Save blocked: {e}")),
            });

            let sf2 = save_fields.clone();
            let pid_c = profile.profile_id.clone();
            let t2 = self.on_toast.clone();
            let ol_card = self.on_open_login.clone();
            connect_btn.connect_clicked(move |_| {
                if let Err(e) = sf2() {
                    t2(&e);
                    return;
                }
                ol_card(None, Some(&pid_c));
            });

            let sf3 = save_fields;
            let rt_v = self.runtime.clone();
            let pid_v = profile.profile_id.clone();
            let t3 = self.on_toast.clone();
            verify_btn.connect_clicked(move |btn| {
                if let Err(e) = sf3() {
                    t3(&e);
                    return;
                }
                btn.set_sensitive(false);
                let rt_i = rt_v.clone();
                let pid_i = pid_v.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt_v.tokio_rt.spawn(async move {
                    let msg = match rt_i.verify_profile_and_models(&pid_i).await {
                        Ok(p) => format!("{}: {}", p.name, p.verification_status.label()),
                        Err(e) => format!("Verify error: {e}"),
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = t3.clone();
                let bc = btn.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        bc.set_sensitive(true);
                        tc(&m);
                    }
                });
            });

            let rt_d = self.runtime.clone();
            let pid_d = profile.profile_id.clone();
            let t4 = self.on_toast.clone();
            disconnect_btn.connect_clicked(move |_| {
                let rt_i = rt_d.clone();
                let pid_i = pid_d.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt_d.tokio_rt.spawn(async move {
                    // Pause any running agents using this account before clearing session state
                    for ap in rt_i.db.list_agent_profiles() {
                        if ap.auth_profile_id == pid_i {
                            rt_i.sessions
                                .pause_agent(&ap.agent_id, false, "Account disconnected safely.")
                                .await;
                        }
                    }
                    let msg = match rt_i.auth.disconnect_profile(&pid_i, true) {
                        Ok((_, m, _)) => m,
                        Err(e) => format!("Disconnect error: {e}"),
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = t4.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        tc(&m);
                    }
                });
            });

            let info_btn = make_icon_btn(
                "dialog-information-symbolic",
                Some("Info"),
                "Full Account Info & Quota Details",
                true,
            );
            let oinf_ac = self.on_open_info.clone();
            let pid_inf = profile.profile_id.clone();
            info_btn.connect_clicked(move |_| oinf_ac(InfoTarget::Account(pid_inf.clone())));

            act.append(&info_btn);
            act.append(&save_btn);
            act.append(&connect_btn);
            act.append(&verify_btn);
            act.append(&disconnect_btn);

            if !matches!(
                profile.profile_id.as_str(),
                "account-a" | "account-b" | "account-c" | "account-d"
            ) {
                let rm_btn = make_icon_btn(
                    "edit-delete-symbolic",
                    Some("Remove"),
                    "Remove custom account profile",
                    true,
                );
                rm_btn.add_css_class("destructive-action");
                let rt_rm = self.runtime.clone();
                let pid_rm = profile.profile_id.clone();
                let tc_rm = self.on_toast.clone();
                rm_btn.connect_clicked(move |_| match rt_rm.db.delete_auth_profile(&pid_rm) {
                    Ok(true) => {
                        rt_rm
                            .bus
                            .publish(crate::events::AppEvent::AuthProfileUpdated(pid_rm.clone()));
                        tc_rm(&format!("Removed custom account '{pid_rm}'."));
                    }
                    Ok(false) => tc_rm("Account not found."),
                    Err(e) => tc_rm(&format!("Remove failed: {e}")),
                });
                act.append(&rm_btn);
            }

            card.append(&act);
            self.cards_box.append(&card);
        }
    }
}
