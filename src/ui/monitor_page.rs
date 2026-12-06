//! Dedicated Real-Time System Monitor Page showing all 11 live backend telemetry metrics:
//! Active Agents, Total Tasks, Completed Tasks, Running Tasks, Awaiting Approval,
//! CPU Usage, RAM Usage, Disk Usage, Token Usage, Runtime, and Success Rate.

use crate::models::{AgentStatus, format_token_count, now_ts};
use crate::runtime::AppRuntime;
use crate::system_metrics::SystemMetricsSnapshot;
use crate::ui::widgets::{clear_box, make_icon_btn, make_pill, status_pill_class};
use gtk4::cairo;
use gtk4::prelude::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone)]
pub struct SystemMonitorPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    cpu_history: Rc<RefCell<VecDeque<f64>>>,
    ram_history: Rc<RefCell<VecDeque<f64>>>,
    chart_area: gtk4::DrawingArea,
    tile_active_agents: gtk4::Label,
    tile_total_tasks: gtk4::Label,
    tile_completed_tasks: gtk4::Label,
    tile_running_tasks: gtk4::Label,
    tile_awaiting_approval: gtk4::Label,
    tile_success_rate: gtk4::Label,
    tile_tokens: gtk4::Label,
    tile_runtime: gtk4::Label,
    cpu_bar: gtk4::ProgressBar,
    cpu_lbl: gtk4::Label,
    ram_bar: gtk4::ProgressBar,
    ram_lbl: gtk4::Label,
    disk_bar: gtk4::ProgressBar,
    disk_lbl: gtk4::Label,
    rss_lbl: gtk4::Label,
    agents_box: gtk4::Box,
    last_agents_sig: Rc<RefCell<String>>,
    started_epoch: f64,
}

impl SystemMonitorPage {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&body));

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let hdr = gtk4::Label::builder()
            .label("Real-Time System & Orchestration Monitor")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");
        let refresh_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Refresh"),
            "Refresh live telemetry & account quotas",
            false,
        );
        hdr_row.append(&hdr);
        hdr_row.append(&refresh_btn);
        body.append(&hdr_row);

        // 8 KPI Tiles Grid (2x4)
        let kpi_grid = gtk4::Grid::builder()
            .column_spacing(10)
            .row_spacing(10)
            .column_homogeneous(true)
            .build();
        let make_kpi = |title: &str, col: i32, row: i32| -> gtk4::Label {
            let tile = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(4)
                .build();
            tile.add_css_class("neo-stat-tile");
            let val = gtk4::Label::builder().label("--").xalign(0.0).build();
            val.add_css_class("neo-stat-value");
            let lbl = gtk4::Label::builder().label(title).xalign(0.0).build();
            lbl.add_css_class("neo-stat-label");
            tile.append(&val);
            tile.append(&lbl);
            kpi_grid.attach(&tile, col, row, 1, 1);
            val
        };
        let tile_active_agents = make_kpi("Active Agents", 0, 0);
        let tile_total_tasks = make_kpi("Total Tasks", 1, 0);
        let tile_completed_tasks = make_kpi("Completed Tasks", 2, 0);
        let tile_running_tasks = make_kpi("Running Tasks", 3, 0);
        let tile_awaiting_approval = make_kpi("Awaiting Approval", 0, 1);
        let tile_success_rate = make_kpi("Success Rate", 1, 1);
        let tile_tokens = make_kpi("Token Usage", 2, 1);
        let tile_runtime = make_kpi("Active / Session Runtime", 3, 1);
        body.append(&kpi_grid);

        // Host Resource Bars + Sparkline Card
        let res_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        res_card.add_css_class("neo-card");
        let res_hdr = gtk4::Label::builder()
            .label("Host Telemetry (CPU, RAM, Disk & Rolling History)")
            .xalign(0.0)
            .build();
        res_hdr.add_css_class("neo-section-title");
        res_card.append(&res_hdr);

        let make_bar = |title: &str| -> (gtk4::ProgressBar, gtk4::Label) {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let l = gtk4::Label::builder().label(title).xalign(0.0).hexpand(true).build();
            let v = gtk4::Label::builder().label("--").xalign(1.0).build();
            v.add_css_class("neo-mono");
            row.append(&l);
            row.append(&v);
            res_card.append(&row);
            let bar = gtk4::ProgressBar::new();
            res_card.append(&bar);
            (bar, v)
        };
        let (cpu_bar, cpu_lbl) = make_bar("CPU Usage");
        let (ram_bar, ram_lbl) = make_bar("RAM Usage");
        let (disk_bar, disk_lbl) = make_bar("Disk Usage");

        let rss_lbl = gtk4::Label::builder()
            .label("Managed Agent Processes: 0 active (0.0 MiB RSS)")
            .xalign(0.0)
            .build();
        rss_lbl.add_css_class("neo-mono");
        res_card.append(&rss_lbl);

        let cpu_history = Rc::new(RefCell::new(VecDeque::from([0.0_f64; 60])));
        let ram_history = Rc::new(RefCell::new(VecDeque::from([0.0_f64; 60])));
        let chart_area = gtk4::DrawingArea::builder()
            .hexpand(true)
            .content_height(150)
            .build();
        {
            let ch = cpu_history.clone();
            let rh = ram_history.clone();
            chart_area.set_draw_func(move |_, cr, w, h| {
                let w = w.max(1) as f64;
                let h = h.max(1) as f64;
                cr.set_source_rgb(0.05, 0.08, 0.16);
                cr.rectangle(0.0, 0.0, w, h);
                let _ = cr.fill();

                cr.set_source_rgba(0.35, 0.55, 0.95, 0.15);
                cr.set_line_width(1.0);
                for pct in [0.25, 0.5, 0.75] {
                    let y = h * (1.0 - pct);
                    cr.move_to(0.0, y);
                    cr.line_to(w, y);
                    let _ = cr.stroke();
                }

                let draw_series = |vals: &VecDeque<f64>, col: (f64, f64, f64)| {
                    if vals.len() < 2 {
                        return;
                    }
                    let step = w / (vals.len() - 1) as f64;
                    cr.set_source_rgba(col.0, col.1, col.2, 0.92);
                    cr.set_line_width(2.0);
                    for (i, v) in vals.iter().enumerate() {
                        let x = i as f64 * step;
                        let y = h - (v.clamp(0.0, 100.0) / 100.0) * (h - 14.0) - 7.0;
                        if i == 0 {
                            cr.move_to(x, y);
                        } else {
                            cr.line_to(x, y);
                        }
                    }
                    let _ = cr.stroke();
                };
                draw_series(&ch.borrow(), (0.18, 0.86, 1.0));
                draw_series(&rh.borrow(), (0.64, 0.44, 1.0));

                cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size(11.0);
                cr.set_source_rgb(0.18, 0.86, 1.0);
                cr.move_to(10.0, 18.0);
                let _ = cr.show_text("CPU %");
                cr.set_source_rgb(0.64, 0.44, 1.0);
                cr.move_to(65.0, 18.0);
                let _ = cr.show_text("RAM %");
            });
        }
        res_card.append(&chart_area);
        body.append(&res_card);

        // Per-Agent Process & Token Breakdown Card
        let ag_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        ag_card.add_css_class("neo-card");
        let ag_hdr = gtk4::Label::builder()
            .label("Per-Agent Runtime, PID, Tokens & Quotas")
            .xalign(0.0)
            .build();
        ag_hdr.add_css_class("neo-section-title");
        ag_card.append(&ag_hdr);
        let agents_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        ag_card.append(&agents_box);
        body.append(&ag_card);

        let page = Self {
            root,
            runtime: runtime.clone(),
            cpu_history,
            ram_history,
            chart_area,
            tile_active_agents,
            tile_total_tasks,
            tile_completed_tasks,
            tile_running_tasks,
            tile_awaiting_approval,
            tile_success_rate,
            tile_tokens,
            tile_runtime,
            cpu_bar,
            cpu_lbl,
            ram_bar,
            ram_lbl,
            disk_bar,
            disk_lbl,
            rss_lbl,
            agents_box,
            last_agents_sig: Rc::new(RefCell::new(String::new())),
            started_epoch: now_ts(),
        };

        {
            let rt_r = runtime;
            let p_r = page.clone();
            let t_r = on_toast;
            refresh_btn.connect_clicked(move |_| {
                let pids = rt_r.sessions.active_pids();
                let proj = rt_r.db.get_setting_or("project_path", ".");
                let snap = rt_r.metrics.lock().unwrap().sample(&pids, &proj);
                p_r.update(&snap);
                t_r("Refreshed live system monitor metrics.");
            });
        }

        page
    }

    pub fn update(&self, snap: &SystemMetricsSnapshot) {
        let now = now_ts();
        let profiles = self.runtime.db.list_agent_profiles();
        let states = self.runtime.sessions.list_states();
        let active = states.iter().filter(|s| s.status != AgentStatus::Stopped).count();
        let stats = self.runtime.db.get_task_stats();
        let (in_t, out_t, think_t, tot_t) = self.runtime.sessions.team_token_totals();
        let pending_gates = self.runtime.db.list_approval_gates(true).len();
        let awaiting = stats.awaiting_approval.max(pending_gates);
        let success_rate = self.runtime.progression.compute_success_rate();

        let longest_agent = states
            .iter()
            .map(|s| s.elapsed_seconds(now))
            .fold(0.0_f64, f64::max) as u64;
        let session_up = (now - self.started_epoch).max(0.0) as u64;

        self.tile_active_agents
            .set_text(&format!("{active}/{}", profiles.len()));
        self.tile_total_tasks.set_text(&stats.total.to_string());
        self.tile_completed_tasks
            .set_text(&stats.completed.to_string());
        self.tile_running_tasks.set_text(&stats.running.to_string());
        self.tile_awaiting_approval.set_text(&awaiting.to_string());
        self.tile_success_rate.set_text(
            &success_rate
                .map(|r| format!("{r:.1}%"))
                .unwrap_or_else(|| "--".into()),
        );
        self.tile_tokens.set_text(&format!(
            "{} ({}/{}/{})",
            format_token_count(tot_t),
            format_token_count(in_t),
            format_token_count(out_t),
            format_token_count(think_t),
        ));
        self.tile_runtime.set_text(&format!(
            "{:02}:{:02} / {:02}:{:02}",
            longest_agent / 60,
            longest_agent % 60,
            session_up / 60,
            session_up % 60
        ));

        if snap.available {
            self.record_sample(snap);
            self.cpu_bar
                .set_fraction((snap.cpu_percent as f64 / 100.0).clamp(0.0, 1.0));
            self.cpu_lbl
                .set_text(&format!("{:.1}%", snap.cpu_percent));

            self.ram_bar
                .set_fraction((snap.memory_percent as f64 / 100.0).clamp(0.0, 1.0));
            self.ram_lbl.set_text(&format!(
                "{:.1}% ({:.1}/{:.1} GiB)",
                snap.memory_percent,
                snap.memory_used_mb / 1024.0,
                snap.memory_total_mb / 1024.0
            ));

            self.disk_bar
                .set_fraction((snap.disk_percent as f64 / 100.0).clamp(0.0, 1.0));
            self.disk_lbl.set_text(&format!(
                "{:.1}% ({:.1}/{:.1} GB)",
                snap.disk_percent, snap.disk_used_gb, snap.disk_total_gb
            ));

            self.rss_lbl.set_text(&format!(
                "Managed Agent Processes: {} active ({:.1} MiB RSS)  •  Host: {}",
                snap.active_agent_pids, snap.agents_rss_mb, snap.host_os
            ));
            self.chart_area.queue_draw();
        }

        let auths = self.runtime.db.list_auth_profiles();
        let mut rows_data = Vec::with_capacity(profiles.len());
        let mut sig = String::new();
        for prof in profiles {
            let st = states
                .iter()
                .find(|s| s.agent_id == prof.agent_id)
                .cloned()
                .unwrap_or_else(|| crate::models::AgentRuntimeState::new(&prof.agent_id));
            let acct_lim = auths
                .iter()
                .find(|a| a.profile_id == prof.auth_profile_id)
                .map(|a| a.compact_limit_summary())
                .unwrap_or_else(|| "-".into());
            let el = st.format_elapsed(now);
            let pid_str = st.pid.map(|p| p.to_string()).unwrap_or_else(|| "--".into());
            sig.push_str(&format!(
                "{}|{}|{}|{}|{}|{}|{}|{}|{};",
                prof.position,
                prof.agent_id,
                prof.display_name,
                prof.provider.as_str(),
                st.status.as_str(),
                pid_str,
                el,
                st.total_tokens,
                st.completed_tasks_count,
            ));
            sig.push_str(&acct_lim);
            sig.push(';');
            rows_data.push((prof, st, acct_lim, el, pid_str));
        }

        if *self.last_agents_sig.borrow() == sig {
            return;
        }
        *self.last_agents_sig.borrow_mut() = sig;

        clear_box(&self.agents_box);
        for (prof, st, acct_lim, el, pid_str) in rows_data {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("neo-card-subtle");
            let name = gtk4::Label::builder()
                .label(format!("#{} {} ({})", prof.position, prof.display_name, prof.provider.as_str()))
                .xalign(0.0)
                .hexpand(true)
                .build();
            let stats_lbl = gtk4::Label::builder()
                .label(format!(
                    "PID: {pid_str}  |  Time: {el}  |  Tok: {}  |  Done: {}  |  Lim: {acct_lim}",
                    format_token_count(st.total_tokens),
                    st.completed_tasks_count,
                ))
                .xalign(1.0)
                .build();
            stats_lbl.add_css_class("neo-mono");
            let pill = make_pill(st.status.label(), status_pill_class(st.status));
            row.append(&name);
            row.append(&stats_lbl);
            row.append(&pill);
            self.agents_box.append(&row);
        }
    }

    pub fn record_sample(&self, snap: &SystemMetricsSnapshot) {
        if !snap.available {
            return;
        }
        {
            let mut ch = self.cpu_history.borrow_mut();
            ch.pop_front();
            ch.push_back(snap.cpu_percent as f64);
        }
        {
            let mut rh = self.ram_history.borrow_mut();
            rh.pop_front();
            rh.push_back(snap.memory_percent as f64);
        }
    }
}

/// Dedicated Server Room View: Host CLI Engines, Worker Process Racks, Worktrees & Quota Guard.
#[derive(Clone)]
pub struct ServerRoomPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    engines_lbl: gtk4::Label,
    guard_lbl: gtk4::Label,
    racks_box: gtk4::Box,
    worktrees_box: gtk4::Box,
}

impl ServerRoomPage {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&body));

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let hdr = gtk4::Label::builder()
            .label("Server Room — AI Engines, Worker Processes & Worktrees")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");
        let probe_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Probe Racks"),
            "Re-probe installed CLIs, account quotas & process racks",
            false,
        );
        probe_btn.add_css_class("suggested-action");
        hdr_row.append(&hdr);
        hdr_row.append(&probe_btn);
        body.append(&hdr_row);

        let eng_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        eng_card.add_css_class("neo-card");
        let eh = gtk4::Label::builder()
            .label("Installed CLI Racks & Infrastructure")
            .xalign(0.0)
            .build();
        eh.add_css_class("neo-section-title");
        let engines_lbl = gtk4::Label::builder().xalign(0.0).wrap(true).build();
        engines_lbl.add_css_class("neo-mono");
        let guard_lbl = gtk4::Label::builder().xalign(0.0).wrap(true).build();
        guard_lbl.add_css_class("neo-muted");
        eng_card.append(&eh);
        eng_card.append(&engines_lbl);
        eng_card.append(&guard_lbl);
        body.append(&eng_card);

        let racks_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        racks_card.add_css_class("neo-card");
        let rh = gtk4::Label::builder()
            .label("Agent Worker Nodes & Process Telemetry")
            .xalign(0.0)
            .build();
        rh.add_css_class("neo-section-title");
        let racks_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        racks_card.append(&rh);
        racks_card.append(&racks_box);
        body.append(&racks_card);

        let wt_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        wt_card.add_css_class("neo-card");
        let wth = gtk4::Label::builder()
            .label("Isolated Agent Git Worktrees")
            .xalign(0.0)
            .build();
        wth.add_css_class("neo-section-title");
        let worktrees_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        wt_card.append(&wth);
        wt_card.append(&worktrees_box);
        body.append(&wt_card);

        let page = Self {
            root,
            runtime: runtime.clone(),
            engines_lbl,
            guard_lbl,
            racks_box,
            worktrees_box,
        };

        {
            let rt = runtime;
            let p = page.clone();
            let t = on_toast;
            probe_btn.connect_clicked(move |_| {
                rt.spawn_environment_discovery();
                p.refresh();
                t("Probing CLI engines and server racks...");
            });
        }

        page.refresh();
        page
    }

    pub fn refresh(&self) {
        let cli = self.runtime.cli_info.lock().unwrap().clone();
        let codex_v = self
            .runtime
            .auth
            .backend_version_label(crate::models::AuthMode::CodexHome);
        let oc_v = self
            .runtime
            .auth
            .backend_version_label(crate::models::AuthMode::OpenCodeHome);
        let gcloud_ok = crate::auth::which_binary("gcloud").is_some();
        let cryo = self
            .runtime
            .db
            .list_unlocked_upgrades()
            .contains_key("quantum_cooling");

        self.engines_lbl.set_text(&format!(
            "agy     : {} ({})  |  codex: {}  |  opencode: {}\ngcloud  : {}  |  git: {}  |  tmux: {}  |  Cooling: {}",
            if cli.installed { "ONLINE" } else { "MISSING" },
            if cli.version.is_empty() { "--" } else { &cli.version },
            codex_v,
            oc_v,
            if gcloud_ok { "installed" } else { "not installed" },
            if cli.git_version.is_empty() { "--" } else { &cli.git_version },
            if cli.tmux_available { "available" } else { "subprocess" },
            if cryo { "Quantum Cryo Active ❄" } else { "Standard Air" },
        ));

        let guarded = self.runtime.db.get_guarded_profiles();
        let res_pct = self.runtime.db.token_reserve_percent();
        let rec_pct = self.runtime.db.token_recovery_percent();
        self.guard_lbl.set_text(&format!(
            "Token Reserve Guard: <={res_pct:.0}% Auto OFF / >={rec_pct:.0}% Auto Open  •  Guarded Profiles: {}",
            if guarded.is_empty() { "none".into() } else { guarded.join(", ") }
        ));

        clear_box(&self.racks_box);
        let states = self.runtime.sessions.list_states();
        for prof in self.runtime.db.list_agent_profiles() {
            let st = states
                .iter()
                .find(|s| s.agent_id == prof.agent_id)
                .cloned()
                .unwrap_or_else(|| crate::models::AgentRuntimeState::new(&prof.agent_id));
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("neo-card-subtle");
            let lbl = gtk4::Label::builder()
                .label(format!(
                    "Rack #{} {} [{} • {}]",
                    prof.position,
                    prof.role.short_name(),
                    prof.provider.as_str(),
                    if prof.model.is_empty() { "default" } else { &prof.model }
                ))
                .xalign(0.0)
                .hexpand(true)
                .build();
            let pid_lbl = gtk4::Label::builder()
                .label(format!(
                    "PID: {} | Steps: {} | Tok: {}",
                    st.pid.map(|p| p.to_string()).unwrap_or_else(|| "--".into()),
                    st.step_count,
                    format_token_count(st.total_tokens)
                ))
                .xalign(1.0)
                .build();
            pid_lbl.add_css_class("neo-mono");
            let pill = make_pill(st.status.label(), status_pill_class(st.status));
            row.append(&lbl);
            row.append(&pid_lbl);
            row.append(&pill);
            self.racks_box.append(&row);
        }

        clear_box(&self.worktrees_box);
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        let ws = self.runtime.git.inspect_workspace(&proj);
        if ws.worktrees.is_empty() {
            let empty = gtk4::Label::builder()
                .label("No isolated agent worktrees created for the active workspace yet.")
                .xalign(0.0)
                .build();
            empty.add_css_class("neo-muted");
            self.worktrees_box.append(&empty);
        } else {
            for wt in ws.worktrees {
                let l = gtk4::Label::builder()
                    .label(format!(
                        "{} -> {} (branch: {}, dirty: {})",
                        wt.agent_id, wt.path, wt.branch, wt.dirty_count
                    ))
                    .xalign(0.0)
                    .wrap(true)
                    .build();
                l.add_css_class("neo-mono");
                self.worktrees_box.append(&l);
            }
        }
    }
}
