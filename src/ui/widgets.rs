//! Custom Cairo DrawingArea widgets (Neo A2A infinity mark + circular progress rings) and GTK helpers.

use crate::models::{
    A2AMessage, APP_ID, APP_NAME, APP_VERSION, AgentProfile, AgentStatus, AiProvider, AuthProfile,
    AuthVerificationStatus, account_slot_short_badge,
};
use crate::runtime::AppRuntime;
use chrono::{DateTime, Local};
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

pub type OpenLoginCb = Rc<dyn Fn(Option<&str>, Option<&str>)>;
pub type OpenAddTaskCb = Rc<dyn Fn(Option<&str>)>;
pub type OpenWorkInviteCb = Rc<dyn Fn(Option<&str>, Option<&str>)>;
pub type RelayMsgCb = Rc<dyn Fn(&A2AMessage)>;

/// Reusable per-account/per-provider Model dropdown so agents only display models
/// available in their assigned account slot rather than mixing all providers.
#[derive(Clone)]
pub struct AccountModelPicker {
    pub dropdown: gtk4::DropDown,
    model_ids: Rc<RefCell<Vec<String>>>,
    runtime: AppRuntime,
}

impl AccountModelPicker {
    pub fn new(runtime: AppRuntime) -> Self {
        let dropdown = gtk4::DropDown::from_strings(&["(CLI default)"]);
        dropdown.set_hexpand(true);
        Self {
            dropdown,
            model_ids: Rc::new(RefCell::new(vec![String::new()])),
            runtime,
        }
    }

    pub fn sync(&self, provider: AiProvider, auth_profile_id: &str, preferred_model: &str) {
        let list = self
            .runtime
            .models_for_agent_selection(provider, auth_profile_id, preferred_model);
        let ids: Vec<String> = list.iter().map(|m| m.model_id.clone()).collect();
        let labels: Vec<String> = list
            .iter()
            .map(|m| {
                if m.model_id.is_empty()
                    || m.display_name.ends_with("(saved)")
                    || m.display_name.ends_with("(Pro only)")
                {
                    m.display_name.clone()
                } else {
                    m.model_id.clone()
                }
            })
            .collect();
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let str_list = gtk4::StringList::new(&label_refs);
        self.dropdown.set_model(Some(&str_list));
        self.dropdown.set_enable_search(labels.len() > 8);
        self.dropdown.set_tooltip_text(Some(&format!(
            "Models available for {} • slot '{}'",
            provider.label(),
            if auth_profile_id.is_empty() {
                "default"
            } else {
                auth_profile_id
            }
        )));

        let target_idx = ids
            .iter()
            .position(|id| id == preferred_model.trim())
            .or_else(|| {
                let def = provider.default_model();
                if def.is_empty() {
                    None
                } else {
                    ids.iter().position(|id| id == def)
                }
            })
            .unwrap_or(0);
        *self.model_ids.borrow_mut() = ids;
        self.dropdown.set_selected(target_idx as u32);
    }

    pub fn selected_model(&self) -> String {
        let ids = self.model_ids.borrow();
        ids.get(self.dropdown.selected() as usize)
            .cloned()
            .unwrap_or_default()
    }

    /// Connect provider & account selectors so changing either immediately filters models to that account.
    pub fn bind_to_selectors(
        &self,
        prov_dd: &gtk4::DropDown,
        auth_dd: &gtk4::DropDown,
        provs: Vec<AiProvider>,
        auths: Vec<AuthProfile>,
        bin_entry: Option<gtk4::Entry>,
    ) {
        let guard = Rc::new(Cell::new(false));
        {
            let picker = self.clone();
            let ad = auth_dd.clone();
            let p_list = provs.clone();
            let a_list = auths.clone();
            let g = guard.clone();
            let be = bin_entry;
            prov_dd.connect_selected_notify(move |dd| {
                let Some(&prov) = p_list.get(dd.selected() as usize) else {
                    return;
                };
                if let Some(ref b) = be {
                    b.set_text(prov.default_binary());
                }
                if let Some(a_idx) = a_list
                    .iter()
                    .position(|a| a.auth_mode.matches_provider(prov) && a.verification_status.is_online())
                    .or_else(|| a_list.iter().position(|a| a.auth_mode.matches_provider(prov)))
                {
                    g.set(true);
                    ad.set_selected(a_idx as u32);
                    g.set(false);
                }
                let auth_id = a_list
                    .get(ad.selected() as usize)
                    .map(|a| a.profile_id.as_str())
                    .unwrap_or("");
                picker.sync(prov, auth_id, prov.default_model());
            });
        }
        {
            let picker = self.clone();
            let pd = prov_dd.clone();
            let p_list = provs;
            let a_list = auths;
            let g = guard;
            auth_dd.connect_selected_notify(move |dd| {
                if g.get() {
                    return;
                }
                let Some(&prov) = p_list.get(pd.selected() as usize) else {
                    return;
                };
                let auth_id = a_list
                    .get(dd.selected() as usize)
                    .map(|a| a.profile_id.as_str())
                    .unwrap_or("");
                picker.sync(prov, auth_id, "");
            });
        }
    }
}

pub fn make_icon_btn(
    icon_name: &str,
    label: Option<&str>,
    tooltip: &str,
    mini: bool,
) -> gtk4::Button {
    let btn = gtk4::Button::new();
    btn.add_css_class("neo-icon-btn");
    set_icon_btn(&btn, icon_name, label, tooltip);
    if mini {
        btn.add_css_class("neo-btn-mini");
    }
    btn
}

pub fn make_toggle_icon_btn(
    icon_name: &str,
    label: Option<&str>,
    tooltip: &str,
    mini: bool,
) -> gtk4::ToggleButton {
    let btn = gtk4::ToggleButton::new();
    btn.add_css_class("neo-icon-btn");
    set_icon_btn(btn.upcast_ref(), icon_name, label, tooltip);
    if mini {
        btn.add_css_class("neo-btn-mini");
    }
    btn
}

pub fn set_icon_btn(btn: &gtk4::Button, icon_name: &str, label: Option<&str>, tooltip: &str) {
    if btn.tooltip_text().as_deref() != Some(tooltip) {
        btn.set_tooltip_text(Some(tooltip));
    }
    if !btn.has_css_class("neo-icon-btn") {
        btn.add_css_class("neo-icon-btn");
    }
    match label {
        Some(text) if !text.is_empty() => {
            if let Some(child) = btn.child()
                && let Ok(box_h) = child.downcast::<gtk4::Box>()
                && let Some(first) = box_h.first_child()
                && let Ok(ico) = first.downcast::<gtk4::Image>()
                && let Some(last) = box_h.last_child()
                && let Ok(lbl) = last.downcast::<gtk4::Label>()
            {
                if ico.icon_name().as_deref() != Some(icon_name) {
                    ico.set_icon_name(Some(icon_name));
                }
                if ico.pixel_size() != 15 {
                    ico.set_pixel_size(15);
                }
                if lbl.text() != text {
                    lbl.set_text(text);
                }
                return;
            }
            let ico = gtk4::Image::from_icon_name(icon_name);
            ico.set_pixel_size(15);
            ico.set_valign(gtk4::Align::Center);
            let box_h = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(5)
                .halign(gtk4::Align::Center)
                .valign(gtk4::Align::Center)
                .build();
            let lbl = gtk4::Label::new(Some(text));
            lbl.set_valign(gtk4::Align::Center);
            box_h.append(&ico);
            box_h.append(&lbl);
            btn.set_child(Some(&box_h));
        }
        _ => {
            if let Some(child) = btn.child()
                && let Ok(ico) = child.downcast::<gtk4::Image>()
            {
                if ico.icon_name().as_deref() != Some(icon_name) {
                    ico.set_icon_name(Some(icon_name));
                }
                if ico.pixel_size() != 15 {
                    ico.set_pixel_size(15);
                }
                return;
            }
            let ico = gtk4::Image::from_icon_name(icon_name);
            ico.set_pixel_size(15);
            ico.set_valign(gtk4::Align::Center);
            btn.set_child(Some(&ico));
        }
    }
}

/// Pill-style ON/OFF toggle button that avoids GTK 4.24 GtkSwitch internal GtkImage baseline warnings.
pub fn make_pill_switch(active: bool, tooltip: Option<&str>) -> gtk4::ToggleButton {
    let btn = gtk4::ToggleButton::builder()
        .active(active)
        .halign(gtk4::Align::Start)
        .valign(gtk4::Align::Center)
        .build();
    btn.add_css_class("neo-pill-switch");
    if let Some(tip) = tooltip {
        btn.set_tooltip_text(Some(tip));
    }
    let row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .halign(gtk4::Align::Center)
        .valign(gtk4::Align::Center)
        .build();
    let dot = gtk4::Box::builder()
        .width_request(12)
        .height_request(12)
        .valign(gtk4::Align::Center)
        .build();
    dot.add_css_class("neo-switch-knob");
    let lbl = gtk4::Label::new(Some(if active { "ON" } else { "OFF" }));
    lbl.add_css_class("neo-switch-label");
    lbl.set_valign(gtk4::Align::Center);
    if active {
        row.append(&lbl);
        row.append(&dot);
    } else {
        row.append(&dot);
        row.append(&lbl);
    }
    btn.set_child(Some(&row));

    let row_c = row;
    let dot_c = dot;
    let lbl_c = lbl;
    btn.connect_toggled(move |b| {
        let on = b.is_active();
        lbl_c.set_text(if on { "ON" } else { "OFF" });
        row_c.remove(&dot_c);
        row_c.remove(&lbl_c);
        if on {
            row_c.append(&lbl_c);
            row_c.append(&dot_c);
        } else {
            row_c.append(&dot_c);
            row_c.append(&lbl_c);
        }
    });
    btn
}

pub fn save_text_file_dialog(
    parent: &impl IsA<gtk4::Window>,
    title: &str,
    initial_name: &str,
    content: String,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let dlg = gtk4::FileDialog::builder()
        .title(title)
        .initial_name(initial_name)
        .build();
    dlg.save(Some(parent), gtk4::gio::Cancellable::NONE, move |res| {
        if let Ok(file) = res
            && let Some(path) = file.path()
        {
            match std::fs::write(&path, &content) {
                Ok(()) => on_toast(&format!("Exported .txt -> {}", path.display())),
                Err(e) => on_toast(&format!("Export .txt failed: {e}")),
            }
        }
    });
}

/// Build a zero-secret `.txt` summary report covering environment, tokens, quota limits & manager state.
pub fn build_diagnostics_txt_report(runtime: &AppRuntime) -> String {
    let cli = runtime.cli_info.lock().unwrap().clone();
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S %Z").to_string();
    let briefing = runtime.sessions.manager_briefing();
    let agy_inst = crate::auth::which_binary(&runtime.db.get_setting_or("cli_binary", "agy")).is_some();
    let codex_ver = runtime.auth.backend_version_label(crate::models::AuthMode::CodexHome);
    let oc_ver = runtime.auth.backend_version_label(crate::models::AuthMode::OpenCodeHome);
    let gcloud_ok = crate::auth::which_binary("gcloud").is_some();

    let report = format!(
        "=== {APP_NAME} v{APP_VERSION} ({APP_ID}) Diagnostics & Manager Report ===\n\
         Generated At   : {ts}\n\
         CLI Binary     : {} (installed={}, version={})\n\
         AI CLIs Host   : agy={} | codex={} | opencode={} | gcloud={}\n\
         Git            : {}\n\
         tmux           : {}\n\
         SQLite DB      : {}\n\
         Worktree Root  : {}\n\
         Auto Perm      : {}\n\
         Reserve Guard  : <= {:.0}% OFF / >= {:.0}% Auto-Open\n\n\
         --- MANAGER BRIEFING (TEAM, TOKENS & QUOTA LIMITS) ---\n\
         {briefing}\n",
        cli.binary_path,
        cli.installed,
        if cli.version.is_empty() { "--" } else { &cli.version },
        if agy_inst { "installed" } else { "absent" },
        codex_ver,
        oc_ver,
        if gcloud_ok { "installed" } else { "absent" },
        if cli.git_version.is_empty() { "--" } else { &cli.git_version },
        if cli.tmux_available { "available" } else { "not installed (process-group supervision)" },
        runtime.db.db_path.display(),
        runtime.git.worktree_root.display(),
        if runtime.db.is_auto_permission() { "ON" } else { "OFF" },
        runtime.db.token_reserve_percent(),
        runtime.db.token_recovery_percent(),
    );
    crate::redaction::redact_text(&report)
}

fn format_agent_badge_name(
    agent_id: &str,
    agents: &[AgentProfile],
    auths: &[AuthProfile],
    slot_hint: Option<&str>,
) -> String {
    match agent_id {
        "all" => "ALL AI (A..N)".into(),
        "all_workers" => "ALL WORKERS (B..N)".into(),
        "architect" => {
            let slot = slot_hint
                .or_else(|| {
                    agents
                        .iter()
                        .find(|a| a.agent_id == "architect")
                        .and_then(|ag| auths.iter().find(|p| p.profile_id == ag.auth_profile_id))
                        .map(|_| "A")
                })
                .unwrap_or("A");
            format!("AI A (Architect • Slot {slot})")
        }
        "user" | "admin" => "Admin / User".into(),
        "orchestrator" => "A2A Orchestrator".into(),
        other => {
            if let Some(ag) = agents.iter().find(|a| a.agent_id == other) {
                let slot = slot_hint
                    .map(ToOwned::to_owned)
                    .or_else(|| {
                        auths
                            .iter()
                            .find(|p| p.profile_id == ag.auth_profile_id)
                            .map(account_slot_short_badge)
                    })
                    .unwrap_or_else(|| "?".into());
                format!("AI #{} {} [Slot {slot}]", ag.position, ag.role.short_name())
            } else {
                other.to_string()
            }
        }
    }
}

/// Render clickable Account Login badges (`A`, `B`, `C`, `D`, `CX`, `OC`... ALL) into a container.
pub fn rebuild_account_login_strip(
    container: &gtk4::Box,
    runtime: &AppRuntime,
    on_open_login: OpenLoginCb,
) {
    clear_box(container);
    let auths = runtime.db.list_auth_profiles();
    let agents = runtime.db.list_agent_profiles();

    let lbl = gtk4::Label::builder().label("Accounts:").xalign(0.0).build();
    lbl.add_css_class("neo-muted");
    lbl.set_valign(gtk4::Align::Center);
    container.append(&lbl);

    for ap in auths {
        let slot = account_slot_short_badge(&ap);
        let online = ap.verification_status.is_online();
        let bound_ag = agents
            .iter()
            .find(|a| a.auth_profile_id == ap.profile_id)
            .map(|a| a.agent_id.clone());
        let bound_lbl = agents
            .iter()
            .filter(|a| a.auth_profile_id == ap.profile_id)
            .map(|a| format!("#{}", a.position))
            .collect::<Vec<_>>()
            .join(",");

        let hint_short = if !ap.account_hint.is_empty() {
            let short: String = ap.account_hint.chars().take(16).collect();
            short
        } else if !bound_lbl.is_empty() {
            bound_lbl.clone()
        } else {
            ap.name.clone()
        };

        let text = format!("{slot} · {hint_short}");
        let icon = if online {
            "object-select-symbolic"
        } else {
            "dialog-password-symbolic"
        };
        let tip = format!(
            "{} [{}] — {}\nMode: {}\nBound Agents: {}\nLimit: {}\nClick to login / manage account",
            ap.name,
            slot,
            ap.verification_status.label(),
            ap.auth_mode.label(),
            if bound_lbl.is_empty() { "unbound" } else { &bound_lbl },
            ap.compact_limit_summary(),
        );
        let btn = make_icon_btn(icon, Some(&text), &tip, true);
        if online {
            btn.add_css_class("pill-verified");
        } else if ap.verification_status == AuthVerificationStatus::RateLimited {
            btn.add_css_class("pill-ratelimit");
        } else {
            btn.add_css_class("suggested-action");
        }
        let pid = ap.profile_id.clone();
        let ol = on_open_login.clone();
        btn.connect_clicked(move |_| ol(bound_ag.as_deref(), Some(&pid)));
        container.append(&btn);
    }
}

/// Shared AI-to-AI information exchange card renderer (Dashboard Comms + Admin & A2A Hub + Tasks).
pub fn build_a2a_exchange_card(
    msg: &A2AMessage,
    agents: &[AgentProfile],
    auths: &[AuthProfile],
    auto_expand: bool,
    on_relay: Option<RelayMsgCb>,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    card.add_css_class("neo-card-subtle");

    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let s_slot = msg.evidence.get("sender_slot").map(String::as_str);
    let r_slot = msg.evidence.get("recipient_slot").map(String::as_str);
    let sender_disp = format_agent_badge_name(&msg.sender_agent_id, agents, auths, s_slot);
    let recip_disp = format_agent_badge_name(&msg.recipient_agent_id, agents, auths, r_slot);

    let flow_lbl = gtk4::Label::builder()
        .label(format!("{sender_disp}  ➔  {recip_disp}"))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk4::pango::EllipsizeMode::End)
        .build();
    flow_lbl.add_css_class("neo-section-title");

    let ts_str = DateTime::from_timestamp(msg.created_at as i64, 0)
        .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "--:--:--".into());
    let ts_lbl = gtk4::Label::new(Some(&ts_str));
    ts_lbl.add_css_class("neo-mono");

    let type_pill = make_pill(&msg.message_type.as_str().to_uppercase(), "pill-idle");
    let verdict_cls = match msg.verdict.as_str() {
        "APPROVED" | "PASS" | "AUTO_OPEN" | "SHARED_DATA" => "pill-verified",
        "FAIL" | "CHANGES_REQUESTED" | "GUARD_OFF" => "pill-error",
        _ => "pill-paused",
    };
    let verdict_pill = make_pill(&msg.verdict, verdict_cls);

    top.append(&flow_lbl);
    top.append(&type_pill);
    top.append(&verdict_pill);
    top.append(&ts_lbl);

    if let Some(relay_cb) = on_relay {
        let relay_btn = make_icon_btn(
            "document-send-symbolic",
            Some("Relay"),
            "Relay / Share this AI packet forward to next agent or all workers",
            true,
        );
        let msg_c = msg.clone();
        relay_btn.connect_clicked(move |_| relay_cb(&msg_c));
        top.append(&relay_btn);
    }
    card.append(&top);

    let sum_lbl = gtk4::Label::builder()
        .label(&msg.summary)
        .xalign(0.0)
        .wrap(true)
        .build();
    card.append(&sum_lbl);

    let mut meta_parts = Vec::new();
    if let Some(m) = msg.evidence.get("sender_model").filter(|s| !s.is_empty()) {
        meta_parts.push(format!("Model: {m}"));
    }
    if let Some(tok) = msg.evidence.get("tokens") {
        meta_parts.push(format!("Tokens: {tok}"));
    }
    if !msg.modified_files.is_empty() {
        meta_parts.push(format!("Files ({}): {}", msg.modified_files.len(), msg.modified_files.join(", ")));
    }
    if let Some(tid) = &msg.task_id {
        meta_parts.push(format!("Task: {tid}"));
    }
    if !meta_parts.is_empty() {
        let meta_lbl = gtk4::Label::builder()
            .label(meta_parts.join("  •  "))
            .xalign(0.0)
            .wrap(true)
            .build();
        meta_lbl.add_css_class("neo-mono");
        card.append(&meta_lbl);
    }

    let mut body_sections = Vec::new();
    if !msg.details.trim().is_empty() && msg.details.trim() != msg.summary.trim() {
        body_sections.push(msg.details.trim().to_string());
    }
    if !msg.git_diff_stat.trim().is_empty() {
        body_sections.push(format!("--- Git Diff Stat ---\n{}", msg.git_diff_stat.trim()));
    }
    if !body_sections.is_empty() {
        let exp = gtk4::Expander::builder()
            .label("Shared Information & Payload Data")
            .expanded(auto_expand)
            .build();
        let data_lbl = gtk4::Label::builder()
            .label(crate::redaction::redact_text(&body_sections.join("\n\n")))
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .margin_top(6)
            .margin_start(6)
            .margin_end(6)
            .margin_bottom(6)
            .build();
        data_lbl.add_css_class("neo-mono");
        exp.set_child(Some(&data_lbl));
        card.append(&exp);
    }
    card
}

/// Build a redacted `.txt` export of Accounts A..N login matrix and AI-to-AI exchanged data.
pub fn build_a2a_report_txt(runtime: &AppRuntime) -> String {
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S %Z").to_string();
    let agents = runtime.db.list_agent_profiles();
    let auths = runtime.db.list_auth_profiles();
    let msgs = runtime.db.list_a2a_messages(None, None, 100);

    let mut out = vec![
        format!("=== {APP_NAME} v{APP_VERSION} Admin & AI-to-AI (A2A) Data Report ==="),
        format!("Generated At: {ts}"),
        String::new(),
        "--- ACCOUNT LOGINS (A..N) ---".into(),
    ];
    for a in &auths {
        out.push(format!(
            "[{}] {} | mode={} | status={} | hint={} | limits={}",
            account_slot_short_badge(a),
            a.name,
            a.auth_mode.label(),
            a.verification_status.label(),
            if a.account_hint.is_empty() { "-" } else { &a.account_hint },
            a.compact_limit_summary(),
        ));
    }
    out.push(String::new());
    out.push("--- AI-TO-AI DATA EXCHANGE LOG ---".into());
    for m in &msgs {
        let s = format_agent_badge_name(&m.sender_agent_id, &agents, &auths, m.evidence.get("sender_slot").map(String::as_str));
        let r = format_agent_badge_name(&m.recipient_agent_id, &agents, &auths, m.evidence.get("recipient_slot").map(String::as_str));
        out.push(format!(
            "[{}] {s} -> {r} ({})\nSummary: {}\n{}",
            m.message_type.as_str().to_uppercase(),
            m.verdict,
            m.summary,
            if m.details.is_empty() { String::new() } else { format!("Details:\n{}\n", m.details) },
        ));
    }
    crate::redaction::redact_text(&out.join("\n"))
}

pub fn clear_box(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn make_pill(text: &str, css_class: &str) -> gtk4::Label {
    let lbl = gtk4::Label::new(Some(text));
    lbl.add_css_class("neo-pill");
    lbl.add_css_class(css_class);
    lbl
}

pub fn status_pill_class(status: AgentStatus) -> &'static str {
    match status {
        AgentStatus::Running => "pill-running",
        AgentStatus::Idle => "pill-idle",
        AgentStatus::Stopped => "pill-stopped",
        AgentStatus::Paused => "pill-paused",
        AgentStatus::PausedRateLimit => "pill-ratelimit",
        AgentStatus::AuthError | AgentStatus::Error => "pill-error",
    }
}

pub fn make_status_dot(status: AgentStatus) -> gtk4::Box {
    let dot = gtk4::Box::builder()
        .width_request(8)
        .height_request(8)
        .valign(gtk4::Align::Center)
        .build();
    dot.add_css_class("neo-status-dot");
    let cls = match status {
        AgentStatus::Running => "dot-running",
        AgentStatus::Idle => "dot-idle",
        AgentStatus::Paused | AgentStatus::PausedRateLimit => "dot-paused",
        AgentStatus::AuthError | AgentStatus::Error => "dot-error",
        AgentStatus::Stopped => "dot-stopped",
    };
    dot.add_css_class(cls);
    dot
}

pub fn auth_pill_class(status: AuthVerificationStatus) -> &'static str {
    match status {
        AuthVerificationStatus::Verified => "pill-verified",
        AuthVerificationStatus::SharedKeyring => "pill-shared",
        AuthVerificationStatus::Unverified => "pill-unverified",
        AuthVerificationStatus::Failed => "pill-error",
        AuthVerificationStatus::RateLimited => "pill-ratelimit",
    }
}

/// Renders the glowing cyan-to-blue infinity emblem seen in the Neo A2A Desktop header & sidebar.
pub fn build_infinity_logo(width: i32, height: i32) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::builder()
        .content_width(width)
        .content_height(height)
        .build();

    area.set_draw_func(|_, cr, w, h| {
        let w = w as f64;
        let h = h as f64;
        let cx = w / 2.0;
        let cy = h / 2.0;
        let rx = w * 0.22;
        let ry = h * 0.28;
        let left_cx = cx - rx * 0.92;
        let right_cx = cx + rx * 0.92;

        let draw_path = |cr: &gtk4::cairo::Context| {
            cr.new_path();
            cr.move_to(cx, cy);
            cr.curve_to(left_cx + rx * 0.2, cy - ry * 1.4, left_cx - rx * 1.35, cy - ry * 1.25, left_cx - rx * 1.35, cy);
            cr.curve_to(left_cx - rx * 1.35, cy + ry * 1.25, left_cx + rx * 0.2, cy + ry * 1.4, cx, cy);
            cr.curve_to(right_cx - rx * 0.2, cy - ry * 1.4, right_cx + rx * 1.35, cy - ry * 1.25, right_cx + rx * 1.35, cy);
            cr.curve_to(right_cx + rx * 1.35, cy + ry * 1.25, right_cx - rx * 0.2, cy + ry * 1.4, cx, cy);
        };

        // Soft outer glow
        draw_path(cr);
        cr.set_source_rgba(0.18, 0.72, 1.0, 0.24);
        cr.set_line_width((h * 0.24).max(6.0));
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.set_line_join(gtk4::cairo::LineJoin::Round);
        let _ = cr.stroke();

        // Crisp inner ribbon
        draw_path(cr);
        let grad = gtk4::cairo::LinearGradient::new(0.0, 0.0, w, h);
        grad.add_color_stop_rgba(0.0, 0.16, 0.85, 1.0, 1.0);
        grad.add_color_stop_rgba(0.55, 0.28, 0.56, 1.0, 1.0);
        grad.add_color_stop_rgba(1.0, 0.56, 0.42, 1.0, 1.0);
        let _ = cr.set_source(&grad);
        cr.set_line_width((h * 0.12).max(3.2));
        let _ = cr.stroke();
    });
    area
}

/// Renders a crisp Cairo AI provider emblem (Gemini sparkle, Codex >_, OpenCode bot, Claude star).
pub fn build_provider_emblem(provider: AiProvider, size: i32) -> gtk4::DrawingArea {
    let area = gtk4::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .build();

    area.set_draw_func(move |_, cr, w, h| {
        let s = (w.min(h) as f64).max(16.0);
        let cx = w as f64 / 2.0;
        let cy = h as f64 / 2.0;
        let r = s * 0.42;

        match provider {
            AiProvider::Agy | AiProvider::Gemini => {
                // Glowing 4-point Gemini sparkle
                let grad = gtk4::cairo::LinearGradient::new(cx - r, cy - r, cx + r, cy + r);
                grad.add_color_stop_rgba(0.0, 0.18, 0.88, 1.0, 1.0);
                grad.add_color_stop_rgba(0.6, 0.36, 0.56, 1.0, 1.0);
                grad.add_color_stop_rgba(1.0, 0.72, 0.42, 1.0, 1.0);
                cr.move_to(cx, cy - r);
                cr.curve_to(cx + r * 0.16, cy - r * 0.16, cx + r * 0.16, cy - r * 0.16, cx + r, cy);
                cr.curve_to(cx + r * 0.16, cy + r * 0.16, cx + r * 0.16, cy + r * 0.16, cx, cy + r);
                cr.curve_to(cx - r * 0.16, cy + r * 0.16, cx - r * 0.16, cy + r * 0.16, cx - r, cy);
                cr.curve_to(cx - r * 0.16, cy - r * 0.16, cx - r * 0.16, cy - r * 0.16, cx, cy - r);
                cr.close_path();
                let _ = cr.set_source(&grad);
                let _ = cr.fill();
            }
            AiProvider::Codex => {
                // Terminal >_ inside emerald badge
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_source_rgba(0.12, 0.78, 0.55, 0.24);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(0.24, 0.90, 0.65, 0.95);
                cr.set_line_width(1.6);
                let _ = cr.stroke();

                cr.move_to(cx - r * 0.42, cy - r * 0.28);
                cr.line_to(cx - r * 0.06, cy);
                cr.line_to(cx - r * 0.42, cy + r * 0.28);
                cr.move_to(cx + r * 0.04, cy + r * 0.28);
                cr.line_to(cx + r * 0.46, cy + r * 0.28);
                cr.set_source_rgba(0.50, 1.0, 0.80, 1.0);
                cr.set_line_width(2.0);
                cr.set_line_cap(gtk4::cairo::LineCap::Round);
                let _ = cr.stroke();
            }
            AiProvider::OpenCode => {
                // Violet bot visor
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_source_rgba(0.58, 0.36, 0.96, 0.26);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(0.72, 0.50, 1.0, 0.95);
                cr.set_line_width(1.6);
                let _ = cr.stroke();

                cr.arc(cx - r * 0.28, cy, r * 0.15, 0.0, 2.0 * PI);
                cr.arc(cx + r * 0.28, cy, r * 0.15, 0.0, 2.0 * PI);
                cr.set_source_rgba(0.45, 0.95, 1.0, 1.0);
                let _ = cr.fill();
            }
            AiProvider::Claude | AiProvider::Custom => {
                // Warm amber 6-ray spark
                cr.arc(cx, cy, r, 0.0, 2.0 * PI);
                cr.set_source_rgba(0.95, 0.58, 0.18, 0.22);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(1.0, 0.68, 0.28, 0.95);
                cr.set_line_width(1.5);
                let _ = cr.stroke();

                for k in 0..3 {
                    let a = (k as f64) * PI / 3.0;
                    cr.move_to(cx - r * 0.55 * a.cos(), cy - r * 0.55 * a.sin());
                    cr.line_to(cx + r * 0.55 * a.cos(), cy + r * 0.55 * a.sin());
                }
                cr.set_source_rgba(1.0, 0.80, 0.42, 1.0);
                cr.set_line_width(1.8);
                let _ = cr.stroke();
            }
        }
    });
    area
}

/// Circular progress ring backed by real state (never displays fabricated progress).
#[derive(Clone)]
pub struct ProgressRing {
    pub widget: gtk4::DrawingArea,
    fraction: Rc<Cell<f64>>,
    text: Rc<std::cell::RefCell<String>>,
}

impl ProgressRing {
    pub fn new(size: i32, color: (f64, f64, f64)) -> Self {
        let fraction = Rc::new(Cell::new(0.0_f64));
        let text = Rc::new(std::cell::RefCell::new("Idle".to_string()));
        let area = gtk4::DrawingArea::builder()
            .content_width(size)
            .content_height(size)
            .halign(gtk4::Align::Center)
            .build();

        let frac_c = fraction.clone();
        let text_c = text.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let w = w as f64;
            let h = h as f64;
            let cx = w / 2.0;
            let cy = h / 2.0;
            let radius = (w.min(h) / 2.0) - 8.0;
            let stroke = 7.0;

            // Background track
            cr.arc(cx, cy, radius, 0.0, 2.0 * PI);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
            cr.set_line_width(stroke);
            let _ = cr.stroke();

            let f = frac_c.get().clamp(0.0_f64, 1.0_f64);
            if f > 0.005 {
                let start = -PI / 2.0;
                let end = start + f * 2.0 * PI;
                // Glow arc
                cr.arc(cx, cy, radius, start, end);
                cr.set_source_rgba(color.0, color.1, color.2, 0.25);
                cr.set_line_width(stroke + 4.0);
                cr.set_line_cap(gtk4::cairo::LineCap::Round);
                let _ = cr.stroke();

                // Primary arc
                cr.arc(cx, cy, radius, start, end);
                cr.set_source_rgba(color.0, color.1, color.2, 0.96);
                cr.set_line_width(stroke);
                let _ = cr.stroke();
            }

            // Center label
            let label = text_c.borrow();
            cr.select_font_face(
                "Sans",
                gtk4::cairo::FontSlant::Normal,
                gtk4::cairo::FontWeight::Bold,
            );
            cr.set_font_size(if label.len() <= 4 { 15.0 } else { 12.0 });
            if let Ok(ext) = cr.text_extents(&label) {
                cr.set_source_rgba(0.95, 0.97, 1.0, 0.96);
                cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), cy + ext.height() / 2.0);
                let _ = cr.show_text(&label);
            }
        });

        Self {
            widget: area,
            fraction,
            text,
        }
    }

    pub fn set_value(&self, fraction: f64, center_label: &str) {
        self.fraction.set(fraction.clamp(0.0, 1.0));
        *self.text.borrow_mut() = center_label.to_string();
        self.widget.queue_draw();
    }
}

/// Destructive-action confirmation dialog. The callback runs only when the user
/// explicitly confirms; dismissing the dialog is always a cancel.
pub fn confirm_action(
    parent: &impl IsA<gtk4::Widget>,
    title: &str,
    body: &str,
    confirm_label: &str,
    on_confirm: Rc<dyn Fn()>,
) {
    use libadwaita::prelude::{AlertDialogExt, AlertDialogExtManual};
    let dialog = libadwaita::AlertDialog::builder()
        .heading(title)
        .body(body)
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("confirm", confirm_label);
    dialog.set_response_appearance(
        "confirm",
        libadwaita::ResponseAppearance::Destructive,
    );
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose(
        Some(parent),
        None::<&gtk4::gio::Cancellable>,
        move |response| {
            if response == "confirm" {
                on_confirm();
            }
        },
    );
}
