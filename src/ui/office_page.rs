//! Interactive 2D Isometric Office Simulation Game Page with Live HUD,
//! Camera Pan/Zoom, Hit-Testing, Contextual Inspector Drawer, Direct Agent Prompting,
//! Approval Workflow, and Real-Time Activity Ticker.

use crate::game_state::compute_level_info;
use crate::models::{
    AgentStatus, TaskPriority, TaskStatus, WorkflowStage, account_slot_short_badge,
    format_token_count, now_ts,
};
use crate::runtime::AppRuntime;
use crate::system_metrics::SystemMetricsSnapshot;
use crate::ui::crud_info_dialogs::InfoTarget;
use crate::ui::game_dialogs::{open_achievements_milestones_dialog, open_task_result_review_dialog};
use crate::ui::office_renderer::render_office;
use crate::ui::office_sim::{InteractiveTarget, OfficeWorld};
use crate::ui::pages_primary::format_log_line;
use crate::ui::pixel_sprites::PixelSpriteAtlas;
use crate::ui::prompt_viewer::build_prompt_section;
use crate::ui::shared_data_page::SharedDataStrip;
use crate::ui::task_composer::TaskComposer;
use crate::ui::widgets::{
    OpenAddTaskCb, OpenLoginCb, build_diagnostics_txt_report, clear_box, make_icon_btn, make_pill,
    make_status_dot, save_text_file_dialog, status_pill_class,
};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Reusable HUD, Monitor, AgentProfile & TaskBoard markers matching the game UI architecture.
pub struct GameHUD;
pub struct LiveMonitor;
pub struct AgentProfilePanel;
pub struct TaskBoardPanel;

#[derive(Clone)]
pub struct OfficePage {
    pub root: gtk4::Box,
    runtime: AppRuntime,
    parent_win: libadwaita::ApplicationWindow,
    world: Rc<RefCell<OfficeWorld>>,
    canvas: gtk4::DrawingArea,
    hud_level_lbl: gtk4::Label,
    hud_xp_bar: gtk4::ProgressBar,
    hud_xp_lbl: gtk4::Label,
    hud_coins_btn: gtk4::Button,
    hud_gate_btn: gtk4::Button,
    hud_ach_btn: gtk4::Button,
    hud_stage_pill: gtk4::Label,
    pause_resume_btn: gtk4::Button,
    squad_strip_box: gtk4::Box,
    last_squad_sig: Rc<RefCell<String>>,
    mon_agents_lbl: gtk4::Label,
    mon_total_lbl: gtk4::Label,
    mon_done_lbl: gtk4::Label,
    mon_run_lbl: gtk4::Label,
    mon_sys_lbl: gtk4::Label,
    mon_success_lbl: gtk4::Label,
    inspector_title: gtk4::Label,
    inspector_sub: gtk4::Label,
    inspector_box: gtk4::Box,
    ticker_lbl: gtk4::Label,
    last_sys_snap: Rc<RefCell<Option<SystemMetricsSnapshot>>>,
    last_inspector_sig: Rc<RefCell<String>>,
    prompt_drafts: Rc<RefCell<HashMap<String, String>>>,
    focused_entry: Rc<RefCell<Option<gtk4::Entry>>>,
    live_timer_lbl: Rc<RefCell<Option<(String, gtk4::Label)>>>,
    task_composer: TaskComposer,
    shared_strip: SharedDataStrip,
    on_navigate: Rc<dyn Fn(&str)>,
    on_open_agent_logs: Rc<dyn Fn(&str)>,
    on_open_login: OpenLoginCb,
    on_open_add_agent: Rc<dyn Fn()>,
    on_open_add_task: OpenAddTaskCb,
    on_open_edit_agent: Rc<dyn Fn(&str)>,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
}

fn add_kv_row(grid: &gtk4::Grid, row: i32, key: &str, val: &str) {
    let k = gtk4::Label::builder().label(key).xalign(0.0).build();
    k.add_css_class("neo-kv-key");
    let v = gtk4::Label::builder()
        .label(val)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk4::pango::EllipsizeMode::Middle)
        .build();
    v.add_css_class("neo-kv-val");
    v.set_tooltip_text(Some(val));
    grid.attach(&k, 0, row, 1, 1);
    grid.attach(&v, 1, row, 1, 1);
}

impl OfficePage {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_navigate: Rc<dyn Fn(&str)>,
        on_open_agent_logs: Rc<dyn Fn(&str)>,
        on_open_composer: Rc<dyn Fn()>,
        on_open_login: OpenLoginCb,
        on_open_add_agent: Rc<dyn Fn()>,
        on_open_add_task: OpenAddTaskCb,
        on_open_edit_agent: Rc<dyn Fn(&str)>,
        on_open_info: Rc<dyn Fn(InfoTarget)>,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(12)
            .margin_end(12)
            .hexpand(true)
            .vexpand(true)
            .build();

        // ---- 1. Top GameHUD Bar (Player Profile, Level, XP, Coins, Notifications, Settings) ----
        let hud = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        hud.add_css_class("neo-game-hud");

        // Player Profile Pill
        let player_btn = make_icon_btn(
            "avatar-default-symbolic",
            Some("Manager HQ"),
            "Manager Profile & Briefing",
            true,
        );
        player_btn.add_css_class("neo-hud-chip");
        {
            let omi = on_open_info.clone();
            player_btn.connect_clicked(move |_| omi(InfoTarget::ManagerAgentA));
        }
        hud.append(&player_btn);

        // Manager Level & XP Progress Cluster
        let lvl_col = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(3)
            .width_request(210)
            .valign(gtk4::Align::Center)
            .build();
        let lvl_top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let hud_level_lbl = gtk4::Label::builder()
            .label("Lv.1 • Startup Lab")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hud_level_lbl.add_css_class("neo-section-title");
        let hud_xp_lbl = gtk4::Label::builder().label("0/100 XP").xalign(1.0).build();
        hud_xp_lbl.add_css_class("neo-mono");
        lvl_top.append(&hud_level_lbl);
        lvl_top.append(&hud_xp_lbl);
        let hud_xp_bar = gtk4::ProgressBar::new();
        hud_xp_bar.add_css_class("neo-xp-bar");
        lvl_col.append(&lvl_top);
        lvl_col.append(&hud_xp_bar);
        hud.append(&lvl_col);

        // Coins Balance Pill
        let hud_coins_btn = make_icon_btn(
            "starred-symbolic",
            Some("0 Coins"),
            "Earned Coins — Click to open Rewards & Office Upgrades",
            true,
        );
        hud_coins_btn.add_css_class("neo-hud-chip");
        {
            let pw = parent_win.clone();
            let rt_c = runtime.clone();
            let t_c = on_toast.clone();
            hud_coins_btn.connect_clicked(move |_| {
                open_achievements_milestones_dialog(&pw, rt_c.clone(), t_c.clone());
            });
        }
        hud.append(&hud_coins_btn);

        let hud_stage_pill = make_pill("Stage: Ready", "pill-idle");
        hud_stage_pill.set_valign(gtk4::Align::Center);
        hud_stage_pill.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        hud_stage_pill.set_max_width_chars(28);
        hud.append(&hud_stage_pill);

        let hud_spacer = gtk4::Box::builder().hexpand(true).build();
        hud.append(&hud_spacer);

        // Quick Game Action Controls + Notifications + Settings
        let hud_gate_btn = make_icon_btn(
            "bell-outline-symbolic",
            Some("0"),
            "Notifications & Pending Human Approvals — Click to inspect",
            true,
        );
        let hud_ach_btn = make_icon_btn(
            "emblem-favorite-symbolic",
            Some("0/10"),
            "Achievements, Rewards & Project Milestones",
            true,
        );
        let start_all_btn = make_icon_btn(
            "media-playback-start-symbolic",
            Some("Start"),
            "Start all enabled AI agents in the office",
            true,
        );
        let pause_resume_btn = make_icon_btn(
            "media-playback-pause-symbolic",
            Some("Pause"),
            "Pause active AI agents or resume paused agents",
            true,
        );
        let stop_all_btn = make_icon_btn(
            "media-playback-stop-symbolic",
            Some("Stop"),
            "Stop all active AI agent sessions",
            true,
        );
        let add_agent_hud_btn = make_icon_btn(
            "list-add-symbolic",
            Some("Agent"),
            "Add Agent 5+ (Codex, OpenCode, Gemini, Agy, Custom)",
            true,
        );
        {
            let oaa = on_open_add_agent.clone();
            add_agent_hud_btn.connect_clicked(move |_| oaa());
        }

        for b in [
            &hud_gate_btn,
            &hud_ach_btn,
            &add_agent_hud_btn,
            &start_all_btn,
            &pause_resume_btn,
            &stop_all_btn,
        ] {
            b.set_valign(gtk4::Align::Center);
            hud.append(b);
        }
        root.append(&hud);

        // ---- 1.5. Scrollable Quick Squad Jump Strip (#1..#N + Add Agent) ----
        let squad_bar = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .build();
        squad_bar.add_css_class("neo-squad-strip");
        let squad_title_lbl = gtk4::Label::builder().label("Squad:").xalign(0.0).build();
        squad_title_lbl.add_css_class("neo-muted");
        squad_bar.append(&squad_title_lbl);
        let squad_scroll = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .build();
        let squad_strip_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        squad_scroll.set_child(Some(&squad_strip_box));
        squad_bar.append(&squad_scroll);
        root.append(&squad_bar);

        // ---- 1.6. Inline Task Composer (prompt, options, Run / Queue / Clear) ----
        let task_composer = TaskComposer::new(runtime.clone(), on_toast.clone());
        root.append(&task_composer.root);

        // ---- 2. Center Split: Resizable Isometric Canvas + Contextual Inspector Drawer ----
        let center_split = gtk4::Paned::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .wide_handle(true)
            .resize_start_child(true)
            .shrink_start_child(false)
            .resize_end_child(false)
            .shrink_end_child(false)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Canvas Card + Overlay
        let canvas_frame = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .build();
        canvas_frame.add_css_class("neo-office-viewport");
        canvas_frame.set_overflow(gtk4::Overflow::Hidden);

        let overlay = gtk4::Overlay::builder().hexpand(true).vexpand(true).build();
        let canvas = gtk4::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .content_width(480)
            .content_height(420)
            .build();
        overlay.set_child(Some(&canvas));

        // Top-left interactive hover indicator pill
        let hover_lbl = gtk4::Label::builder()
            .label("Click agent or room to inspect")
            .xalign(0.0)
            .halign(gtk4::Align::Start)
            .valign(gtk4::Align::Start)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(38)
            .margin_top(10)
            .margin_start(12)
            .build();
        hover_lbl.add_css_class("neo-canvas-hint");
        overlay.add_overlay(&hover_lbl);

        let world = Rc::new(RefCell::new(OfficeWorld::new()));

        // Top-right quick camera zone focus pills
        let zone_bar = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(3)
            .halign(gtk4::Align::End)
            .valign(gtk4::Align::Start)
            .margin_top(10)
            .margin_end(12)
            .build();
        zone_bar.add_css_class("neo-cam-bar");
        for (lbl, zone_key, tip) in [
            ("All", "all", "Fit whole isometric studio diorama (R)"),
            ("Mgr", "manager", "Focus Manager Command Suite"),
            ("Squad", "squad", "Focus Primary IT Squad (Agents 1-4)"),
            ("5+", "expansion", "Focus Agents 5+ Expansion Wing"),
            ("Server", "server", "Focus Server Rack Room"),
            ("Meet", "meeting", "Focus Meeting & A2A Comms Room"),
            ("Lounge", "relax", "Focus Relaxation Lounge"),
        ] {
            let zbtn = gtk4::Button::builder()
                .label(lbl)
                .tooltip_text(tip)
                .valign(gtk4::Align::Center)
                .build();
            zbtn.add_css_class("flat");
            zbtn.add_css_class("neo-zone-pill");
            let w_z = world.clone();
            let c_z = canvas.clone();
            let zk = zone_key;
            zbtn.connect_clicked(move |_| {
                w_z.borrow_mut().set_camera_preset(zk);
                c_z.queue_draw();
            });
            zone_bar.append(&zbtn);
        }
        overlay.add_overlay(&zone_bar);

        // Bottom-right camera controls
        let cam_bar = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(4)
            .halign(gtk4::Align::End)
            .valign(gtk4::Align::End)
            .margin_bottom(10)
            .margin_end(12)
            .build();
        cam_bar.add_css_class("neo-cam-bar");
        let zoom_out_btn = make_icon_btn("zoom-out-symbolic", None, "Zoom Out (-)", true);
        let zoom_rst_btn = make_icon_btn("zoom-fit-best-symbolic", Some("Reset"), "Reset Camera View (R)", true);
        let zoom_in_btn = make_icon_btn("zoom-in-symbolic", None, "Zoom In (+)", true);
        let clear_beams_btn = make_icon_btn(
            "edit-clear-symbolic",
            None,
            "Clear active A2A beam arcs",
            true,
        );
        let freeze_anim_btn = gtk4::ToggleButton::builder()
            .label("Freeze")
            .active(false)
            .tooltip_text("Freeze / Resume isometric office animations")
            .valign(gtk4::Align::Center)
            .build();
        freeze_anim_btn.add_css_class("neo-btn-mini");
        let grid_tgl_btn = gtk4::ToggleButton::builder()
            .label("Grid")
            .active(true)
            .tooltip_text("Toggle isometric floor tile grid")
            .valign(gtk4::Align::Center)
            .build();
        grid_tgl_btn.add_css_class("neo-btn-mini");
        let plates_tgl_btn = gtk4::ToggleButton::builder()
            .label("Plates")
            .active(true)
            .tooltip_text("Toggle floating workstation plates & zone labels")
            .valign(gtk4::Align::Center)
            .build();
        plates_tgl_btn.add_css_class("neo-btn-mini");
        cam_bar.append(&clear_beams_btn);
        cam_bar.append(&freeze_anim_btn);
        cam_bar.append(&grid_tgl_btn);
        cam_bar.append(&plates_tgl_btn);
        cam_bar.append(&zoom_out_btn);
        cam_bar.append(&zoom_rst_btn);
        cam_bar.append(&zoom_in_btn);
        overlay.add_overlay(&cam_bar);

        canvas_frame.append(&overlay);
        center_split.set_start_child(Some(&canvas_frame));

        // Right Panel: LiveMonitor KPIs + Contextual Inspector Drawer
        let inspector_card = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(6)
            .width_request(356)
            .margin_start(6)
            .hexpand(false)
            .vexpand(true)
            .build();
        inspector_card.add_css_class("neo-card");

        // Pinned LiveMonitor Strip (Active Agents, Total Tasks, Completed, Running, CPU/RAM/Disk, Success Rate)
        let mon_grid = gtk4::Grid::builder()
            .column_spacing(6)
            .row_spacing(6)
            .column_homogeneous(true)
            .build();
        let make_mon_tile = |title: &str, col: i32, row: i32| -> gtk4::Label {
            let box_t = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(1)
                .build();
            box_t.add_css_class("neo-stat-tile");
            let val = gtk4::Label::builder().label("--").xalign(0.0).ellipsize(gtk4::pango::EllipsizeMode::End).build();
            val.add_css_class("neo-mono");
            let lbl = gtk4::Label::builder().label(title).xalign(0.0).build();
            lbl.add_css_class("neo-stat-label");
            box_t.append(&val);
            box_t.append(&lbl);
            mon_grid.attach(&box_t, col, row, 1, 1);
            val
        };
        let mon_agents_lbl = make_mon_tile("Active", 0, 0);
        let mon_total_lbl = make_mon_tile("Tasks", 1, 0);
        let mon_done_lbl = make_mon_tile("Done", 2, 0);
        let mon_run_lbl = make_mon_tile("Running", 0, 1);
        let mon_sys_lbl = make_mon_tile("CPU / RAM", 1, 1);
        let mon_success_lbl = make_mon_tile("Success", 2, 1);
        inspector_card.append(&mon_grid);
        inspector_card.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        let insp_hdr = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let inspector_title = gtk4::Label::builder()
            .label("Manager HQ")
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        inspector_title.add_css_class("neo-page-header");
        let inspector_sub = gtk4::Label::builder()
            .label("Select agent or room")
            .xalign(0.0)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        inspector_sub.add_css_class("neo-muted");
        insp_hdr.append(&inspector_title);
        insp_hdr.append(&inspector_sub);
        inspector_card.append(&insp_hdr);
        inspector_card.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        let insp_scroll = gtk4::ScrolledWindow::builder()
            .hexpand(false)
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let inspector_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .build();
        insp_scroll.set_child(Some(&inspector_box));
        inspector_card.append(&insp_scroll);
        center_split.set_end_child(Some(&inspector_card));

        root.append(&center_split);

        // ---- 3. Bottom Live Activity Ticker + Game Bottom Navigation ----
        let atlas = Rc::new(RefCell::new(PixelSpriteAtlas::default()));
        let last_sys_snap = Rc::new(RefCell::new(None));

        // ---- 1.7. Shared Data strip: visual link between the project vault and agents ----
        let shared_strip = SharedDataStrip::new(runtime.clone(), on_toast.clone());
        root.append(&shared_strip.root);

        let ticker = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        ticker.add_css_class("neo-card-subtle");
        let ticker_pill = make_pill("LIVE", "pill-running");
        let ticker_lbl = gtk4::Label::builder()
            .label("Studio ready. Real-time logs and A2A handoffs appear here.")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        ticker_lbl.add_css_class("neo-mono");
        ticker.append(&ticker_pill);
        ticker.append(&ticker_lbl);
        root.append(&ticker);

        // Bottom Game Navigation Dock: Work | Team | Projects | Deploy | Rewards | Reports
        let bottom_nav = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .homogeneous(true)
            .build();
        bottom_nav.add_css_class("neo-game-dock");

        let btn_work = make_icon_btn("document-send-symbolic", Some("Work"), "Assign Work & Prompt AI Squad", true);
        btn_work.add_css_class("suggested-action");
        let btn_team = make_icon_btn("system-users-symbolic", Some("Team"), "Manage AI Agents & Squad", true);
        let btn_projects = make_icon_btn("folder-symbolic", Some("Projects"), "Manage Projects & Git Worktrees", true);
        let btn_data = make_icon_btn("folder-documents-symbolic", Some("Data"), "Open project-shared data vault", true);
        let btn_deploy = make_icon_btn("emblem-default-symbolic", Some("Deploy"), "Review Gates & Approve Worktree Patches", true);
        let btn_rewards = make_icon_btn("starred-symbolic", Some("Rewards"), "XP, Coins, Office Upgrades & Achievements", true);
        let btn_reports = make_icon_btn("document-save-as-symbolic", Some("Reports"), "Export Redacted Diagnostics & A2A Report (.txt)", true);

        {
            let oc = on_open_composer.clone();
            btn_work.connect_clicked(move |_| oc());
        }
        {
            let nav = on_navigate.clone();
            btn_team.connect_clicked(move |_| nav("agents"));
        }
        {
            let nav = on_navigate.clone();
            btn_projects.connect_clicked(move |_| nav("project"));
        }
        {
            let nav = on_navigate.clone();
            btn_data.connect_clicked(move |_| nav("shared"));
        }
        {
            let nav = on_navigate.clone();
            btn_deploy.connect_clicked(move |_| nav("tasks"));
        }
        {
            let pw = parent_win.clone();
            let rt_r = runtime.clone();
            let t_r = on_toast.clone();
            btn_rewards.connect_clicked(move |_| {
                open_achievements_milestones_dialog(&pw, rt_r.clone(), t_r.clone());
            });
        }
        {
            let rt_rep = runtime.clone();
            let pw_rep = parent_win.clone();
            let t_rep = on_toast.clone();
            btn_reports.connect_clicked(move |_| {
                let txt = build_diagnostics_txt_report(&rt_rep);
                save_text_file_dialog(
                    &pw_rep,
                    "Export Neo A2A Studio Report (.txt)",
                    "neo-a2a-studio-report.txt",
                    txt,
                    t_rep.clone(),
                );
            });
        }
        for b in [&btn_work, &btn_team, &btn_projects, &btn_data, &btn_deploy, &btn_rewards, &btn_reports] {
            bottom_nav.append(b);
        }
        root.append(&bottom_nav);

        let page = Self {
            root,
            runtime: runtime.clone(),
            parent_win: parent_win.clone(),
            world: world.clone(),
            canvas: canvas.clone(),
            hud_level_lbl,
            hud_xp_bar,
            hud_xp_lbl,
            hud_coins_btn,
            hud_gate_btn: hud_gate_btn.clone(),
            hud_ach_btn: hud_ach_btn.clone(),
            hud_stage_pill,
            pause_resume_btn: pause_resume_btn.clone(),
            squad_strip_box,
            last_squad_sig: Rc::new(RefCell::new(String::new())),
            mon_agents_lbl,
            mon_total_lbl,
            mon_done_lbl,
            mon_run_lbl,
            mon_sys_lbl,
            mon_success_lbl,
            inspector_title,
            inspector_sub,
            inspector_box,
            ticker_lbl,
            last_sys_snap,
            last_inspector_sig: Rc::new(RefCell::new(String::new())),
            prompt_drafts: Rc::new(RefCell::new(HashMap::new())),
            focused_entry: Rc::new(RefCell::new(None)),
            live_timer_lbl: Rc::new(RefCell::new(None)),
            task_composer: task_composer.clone(),
            shared_strip: shared_strip.clone(),
            on_navigate: on_navigate.clone(),
            on_open_agent_logs,
            on_open_login,
            on_open_add_agent,
            on_open_add_task,
            on_open_edit_agent,
            on_open_info,
            on_toast: on_toast.clone(),
        };

        // Cairo Draw Function (with PixelSpriteAtlas)
        let w_draw = world.clone();
        let a_draw = atlas;
        canvas.set_draw_func(move |_, cr, w, h| {
            let mut world_mut = w_draw.borrow_mut();
            let mut atlas_mut = a_draw.borrow_mut();
            render_office(cr, w, h, &mut world_mut, &mut atlas_mut);
        });

        // Hover Picking
        let w_mov = world.clone();
        let c_mov = canvas.clone();
        let hl_mov = hover_lbl;
        let motion = gtk4::EventControllerMotion::new();
        motion.connect_motion(move |_, x, y| {
            let mut w = w_mov.borrow_mut();
            let hit = w.pick_target(x, y);
            let changed = match (&w.hovered_target, &hit) {
                (None, None) => false,
                (Some(a), Some((b, _))) => a != b,
                _ => true,
            };
            if let Some((target, tip)) = hit {
                w.hovered_target = Some(target);
                hl_mov.set_text(&tip);
                c_mov.set_cursor_from_name(Some("pointer"));
            } else {
                w.hovered_target = None;
                hl_mov.set_text("Click agent or room to inspect");
                c_mov.set_cursor_from_name(Some("default"));
            }
            if changed {
                c_mov.queue_draw();
            }
        });
        canvas.add_controller(motion);

        // Click Selection
        let p_clk = page.clone();
        let click = gtk4::GestureClick::new();
        click.connect_released(move |_, n_press, x, y| {
            let picked = {
                let mut w = p_clk.world.borrow_mut();
                if let Some((target, _)) = w.pick_target(x, y) {
                    w.selected_target = Some(target.clone());
                    Some(target)
                } else {
                    None
                }
            };
            if let Some(target) = picked {
                if n_press >= 2 {
                    if let Some(aid) = target.agent_id() {
                        (p_clk.on_open_info)(InfoTarget::Agent(aid.to_string()));
                    } else if target == InteractiveTarget::ServerRoom {
                        (p_clk.on_navigate)("monitor");
                    } else if target == InteractiveTarget::MeetingRoom {
                        (p_clk.on_navigate)("messages");
                    } else if matches!(target, InteractiveTarget::TaskKiosk | InteractiveTarget::ProjectBoard) {
                        (p_clk.on_navigate)("tasks");
                    }
                }
                p_clk.rebuild_inspector();
                p_clk.canvas.queue_draw();
            }
        });
        canvas.add_controller(click);

        // Drag to Pan
        let pan_start = Rc::new(RefCell::new((0.0, 0.0)));
        let drag = gtk4::GestureDrag::new();
        {
            let w_ds = world.clone();
            let ps_ds = pan_start.clone();
            drag.connect_drag_begin(move |_, _, _| {
                *ps_ds.borrow_mut() = w_ds.borrow().camera_pan;
            });
        }
        {
            let w_du = world.clone();
            let ps_du = pan_start;
            let c_du = canvas.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                if dx.abs() + dy.abs() > 4.0 {
                    let base = *ps_du.borrow();
                    let mut w = w_du.borrow_mut();
                    w.camera_target = None;
                    w.camera_pan = (
                        (base.0 + dx).clamp(-560.0, 560.0),
                        (base.1 + dy).clamp(-520.0, 520.0),
                    );
                    c_du.queue_draw();
                }
            });
        }
        canvas.add_controller(drag);

        // Scroll to Zoom
        let scroll_ctl = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
        {
            let w_sc = world.clone();
            let c_sc = canvas.clone();
            scroll_ctl.connect_scroll(move |_, _, dy| {
                let mut w = w_sc.borrow_mut();
                w.camera_target = None;
                let factor = if dy < 0.0 { 1.10 } else { 0.91 };
                w.camera_zoom = (w.camera_zoom * factor).clamp(0.60, 2.0);
                c_sc.queue_draw();
                gtk4::glib::Propagation::Stop
            });
        }
        canvas.add_controller(scroll_ctl);

        // Camera & Overlay Buttons
        {
            let w_cb = world.clone();
            let c_cb = canvas.clone();
            clear_beams_btn.connect_clicked(move |_| {
                w_cb.borrow_mut().clear_beams();
                c_cb.queue_draw();
            });
            let w_fa = world.clone();
            freeze_anim_btn.connect_toggled(move |b| {
                w_fa.borrow_mut().animations_paused = b.is_active();
            });
            let w_g = world.clone();
            let c_g = canvas.clone();
            grid_tgl_btn.connect_toggled(move |b| {
                w_g.borrow_mut().show_grid = b.is_active();
                c_g.queue_draw();
            });
            let w_p = world.clone();
            let c_p = canvas.clone();
            plates_tgl_btn.connect_toggled(move |b| {
                w_p.borrow_mut().show_plates = b.is_active();
                c_p.queue_draw();
            });
            let w_zi = world.clone();
            let c_zi = canvas.clone();
            zoom_in_btn.connect_clicked(move |_| {
                let mut w = w_zi.borrow_mut();
                w.camera_target = None;
                w.camera_zoom = (w.camera_zoom * 1.15).clamp(0.60, 2.0);
                c_zi.queue_draw();
            });
            let w_zo = world.clone();
            let c_zo = canvas.clone();
            zoom_out_btn.connect_clicked(move |_| {
                let mut w = w_zo.borrow_mut();
                w.camera_target = None;
                w.camera_zoom = (w.camera_zoom * 0.87).clamp(0.60, 2.0);
                c_zo.queue_draw();
            });
            let w_zr = world;
            let c_zr = canvas;
            zoom_rst_btn.connect_clicked(move |_| {
                w_zr.borrow_mut().reset_camera_smooth();
                c_zr.queue_draw();
            });
        }

        // Keyboard shortcuts for camera & squad selection (guarded when text entry has focus)
        {
            let key_ctl = gtk4::EventControllerKey::new();
            let p_k = page.clone();
            key_ctl.connect_key_pressed(move |_, key, _, _| {
                let entry_focused = p_k.focused_entry.borrow().as_ref().is_some_and(|e| e.has_focus())
                    || p_k.root.root().and_then(|r| r.focus()).is_some_and(|w| {
                        w.is::<gtk4::Text>() || w.is::<gtk4::Entry>() || w.is::<gtk4::TextView>()
                    });
                if entry_focused {
                    return gtk4::glib::Propagation::Proceed;
                }
                let handled = match key {
                    gtk4::gdk::Key::_0 | gtk4::gdk::Key::m | gtk4::gdk::Key::M => {
                        {
                            let mut w = p_k.world.borrow_mut();
                            w.selected_target = Some(InteractiveTarget::ManagerDesk);
                            w.set_camera_preset("manager");
                        }
                        p_k.rebuild_inspector();
                        p_k.refresh_squad_strip();
                        p_k.canvas.queue_draw();
                        true
                    }
                    gtk4::gdk::Key::_1
                    | gtk4::gdk::Key::_2
                    | gtk4::gdk::Key::_3
                    | gtk4::gdk::Key::_4
                    | gtk4::gdk::Key::_5
                    | gtk4::gdk::Key::_6
                    | gtk4::gdk::Key::_7
                    | gtk4::gdk::Key::_8
                    | gtk4::gdk::Key::_9 => {
                        let idx = match key {
                            gtk4::gdk::Key::_1 => 0,
                            gtk4::gdk::Key::_2 => 1,
                            gtk4::gdk::Key::_3 => 2,
                            gtk4::gdk::Key::_4 => 3,
                            gtk4::gdk::Key::_5 => 4,
                            gtk4::gdk::Key::_6 => 5,
                            gtk4::gdk::Key::_7 => 6,
                            gtk4::gdk::Key::_8 => 7,
                            _ => 8,
                        };
                        let aid = {
                            let w = p_k.world.borrow();
                            w.desks.get(idx).map(|d| d.agent_id.clone())
                        };
                        if let Some(id) = aid {
                            {
                                let mut w = p_k.world.borrow_mut();
                                w.selected_target = Some(InteractiveTarget::AgentCharacter(id.clone()));
                                w.focus_agent_camera(&id);
                            }
                            p_k.rebuild_inspector();
                            p_k.refresh_squad_strip();
                            p_k.canvas.queue_draw();
                        }
                        true
                    }
                    gtk4::gdk::Key::plus | gtk4::gdk::Key::equal | gtk4::gdk::Key::KP_Add => {
                        let mut w = p_k.world.borrow_mut();
                        w.camera_target = None;
                        w.camera_zoom = (w.camera_zoom * 1.12).clamp(0.60, 2.0);
                        p_k.canvas.queue_draw();
                        true
                    }
                    gtk4::gdk::Key::minus | gtk4::gdk::Key::KP_Subtract => {
                        let mut w = p_k.world.borrow_mut();
                        w.camera_target = None;
                        w.camera_zoom = (w.camera_zoom * 0.89).clamp(0.60, 2.0);
                        p_k.canvas.queue_draw();
                        true
                    }
                    gtk4::gdk::Key::r | gtk4::gdk::Key::R => {
                        p_k.world.borrow_mut().reset_camera_smooth();
                        p_k.canvas.queue_draw();
                        true
                    }
                    _ => false,
                };
                if handled {
                    gtk4::glib::Propagation::Stop
                } else {
                    gtk4::glib::Propagation::Proceed
                }
            });
            page.root.add_controller(key_ctl);
        }

        // HUD Buttons
        {
            let pw = parent_win;
            let rt_ach = runtime.clone();
            let t_ach = on_toast.clone();
            hud_ach_btn.connect_clicked(move |_| {
                open_achievements_milestones_dialog(&pw, rt_ach.clone(), t_ach.clone());
            });
        }
        {
            let p_g = page.clone();
            hud_gate_btn.connect_clicked(move |_| {
                p_g.world.borrow_mut().selected_target = Some(InteractiveTarget::ApprovalArea);
                p_g.rebuild_inspector();
                p_g.canvas.queue_draw();
            });
        }
        {
            let rt_sa = runtime.clone();
            let t_sa = on_toast.clone();
            start_all_btn.connect_clicked(move |_| {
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
                    tc("Started all enabled AI agents in the office.");
                });
            });
        }
        {
            let rt_pr = runtime.clone();
            let t_pr = on_toast.clone();
            pause_resume_btn.connect_clicked(move |_| {
                let any_paused = rt_pr
                    .sessions
                    .list_states()
                    .iter()
                    .any(|s| matches!(s.status, AgentStatus::Paused | AgentStatus::PausedRateLimit));
                let rt_i = rt_pr.clone();
                let (tx, rx) = async_channel::bounded::<(bool, usize)>(1);
                rt_pr.tokio_rt.spawn(async move {
                    let count = if any_paused {
                        rt_i.sessions.resume_all().await
                    } else {
                        rt_i.sessions.pause_all().await
                    };
                    let _ = tx.send((any_paused, count)).await;
                });
                let tc = t_pr.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok((resumed, n)) = rx.recv().await {
                        if resumed {
                            tc(&format!("Resumed {n} paused agent(s)."));
                        } else if n > 0 {
                            tc(&format!("Paused {n} active agent(s)."));
                        } else {
                            tc("No running or paused agents to toggle.");
                        }
                    }
                });
            });
        }
        {
            let rt_st = runtime;
            let t_st = on_toast;
            stop_all_btn.connect_clicked(move |_| {
                let rt_i = rt_st.clone();
                let (tx, rx) = async_channel::bounded::<()>(1);
                rt_st.tokio_rt.spawn(async move {
                    rt_i.sessions.stop_all().await;
                    let _ = tx.send(()).await;
                });
                let tc = t_st.clone();
                gtk4::glib::spawn_future_local(async move {
                    let _ = rx.recv().await;
                    tc("Stopped all running agents.");
                });
            });
        }

        page.sync_from_backend(None);
        page
    }

    pub fn is_reduced_motion(&self) -> bool {
        let gtk_disabled = gtk4::Settings::default()
            .map(|s| !s.is_gtk_enable_animations())
            .unwrap_or(false);
        gtk_disabled || self.runtime.db.get_setting_or("reduced_motion", "false") == "true"
    }

    pub fn tick_frame(&self, dt: f64) {
        if self.is_reduced_motion() {
            let mut w = self.world.borrow_mut();
            if let Some((pan, zoom)) = w.camera_target.take() {
                w.camera_pan = pan;
                w.camera_zoom = zoom;
                drop(w);
                self.canvas.queue_draw();
            }
            return;
        }
        self.world.borrow_mut().tick(dt);
        self.canvas.queue_draw();
    }

    pub fn sync_from_backend(&self, sys_snap: Option<&SystemMetricsSnapshot>) {
        if let Some(s) = sys_snap {
            *self.last_sys_snap.borrow_mut() = Some(s.clone());
        }
        let delta = self.runtime.progression.reconcile_from_backend();
        let snap_guard = self.last_sys_snap.borrow();
        let snap_ref = sys_snap.or(snap_guard.as_ref());

        {
            let mut w = self.world.borrow_mut();
            w.sync_from_backend(&self.runtime, snap_ref, Some(&delta));
        }

        if delta.newly_unlocked.len() == 1 {
            let ach = &delta.newly_unlocked[0];
            (self.on_toast)(&format!("Unlocked: {} (+{} XP)", ach.title, ach.xp_bonus));
        } else if delta.newly_unlocked.len() > 1 {
            let tot_xp: u64 = delta.newly_unlocked.iter().map(|a| a.xp_bonus).sum();
            (self.on_toast)(&format!(
                "Unlocked {} achievements (+{} XP)",
                delta.newly_unlocked.len(),
                tot_xp
            ));
        }
        if let Some(lv) = delta.leveled_up_to {
            (self.on_toast)(&format!("Studio Leveled Up to Lv.{lv}"));
        }

        self.refresh_hud();
        self.refresh_squad_strip();
        self.refresh_ticker();
        self.task_composer.refresh_choices(false);
        self.shared_strip.refresh_throttled();
        // Update live timer label in-place without tearing down focused inputs
        if let Some((ref aid, ref lbl)) = *self.live_timer_lbl.borrow() {
            let st = self.runtime.sessions.get_state(aid);
            let txt = st.format_elapsed(now_ts());
            if lbl.text() != txt {
                lbl.set_text(&txt);
            }
        }
        self.rebuild_inspector_if_needed(false);
        self.canvas.queue_draw();
    }

    pub fn refresh_ticker(&self) {
        let logs = self.runtime.bus.get_logs(None, None, None);
        if let Some(last) = logs.last() {
            let txt = format_log_line(last);
            if self.ticker_lbl.text() != txt {
                self.ticker_lbl.set_text(&txt);
            }
        } else {
            let msgs = self.runtime.db.list_a2a_messages(None, None, 1);
            if let Some(m) = msgs.first() {
                let txt = format!(
                    "[A2A] {} -> {} ({}): {}",
                    m.sender_agent_id, m.recipient_agent_id, m.verdict, m.summary
                );
                if self.ticker_lbl.text() != txt {
                    self.ticker_lbl.set_text(&txt);
                }
            }
        }
    }

    fn refresh_hud(&self) {
        let m = self.world.borrow().metrics.clone();
        let lv_txt = format!("Lv.{} • {}", m.level, m.rank_title);
        if self.hud_level_lbl.text() != lv_txt {
            self.hud_level_lbl.set_text(&lv_txt);
        }
        let xp_txt = format!("{}/{} XP", m.xp, m.xp_next);
        if self.hud_xp_lbl.text() != xp_txt {
            self.hud_xp_lbl.set_text(&xp_txt);
        }
        if (self.hud_xp_bar.fraction() - m.xp_progress).abs() > 0.001 {
            self.hud_xp_bar.set_fraction(m.xp_progress);
        }

        crate::ui::widgets::set_icon_btn(
            &self.hud_coins_btn,
            "starred-symbolic",
            Some(&format!("{} Coins", m.available_coins)),
            "Earned Coins — Click to open Rewards & Office Upgrades",
        );

        let stage_txt = match m.workflow_stage {
            Some(st) if !m.workflow_title.is_empty() => format!("{} • {}", m.project_name, st.label()),
            _ => format!("{} • Ready", m.project_name),
        };
        if self.hud_stage_pill.text() != stage_txt {
            self.hud_stage_pill.set_text(&stage_txt);
        }
        let stage_cls = match m.workflow_stage {
            Some(WorkflowStage::Completed) => "pill-verified",
            Some(_) if m.task_stats.running > 0 => "pill-running",
            _ => "pill-idle",
        };
        if !self.hud_stage_pill.has_css_class(stage_cls) {
            self.hud_stage_pill.remove_css_class("pill-idle");
            self.hud_stage_pill.remove_css_class("pill-running");
            self.hud_stage_pill.remove_css_class("pill-verified");
            self.hud_stage_pill.add_css_class(stage_cls);
        }

        // Right-panel LiveMonitor KPIs
        let set_if_diff = |lbl: &gtk4::Label, val: &str| {
            if lbl.text() != val {
                lbl.set_text(val);
            }
        };
        set_if_diff(&self.mon_agents_lbl, &format!("{}/{}", m.active_agents, m.total_agents));
        set_if_diff(&self.mon_total_lbl, &m.task_stats.total.to_string());
        set_if_diff(&self.mon_done_lbl, &m.task_stats.completed.to_string());
        set_if_diff(&self.mon_run_lbl, &m.task_stats.running.to_string());
        set_if_diff(
            &self.mon_sys_lbl,
            &format!("{:.0}% / {:.0}%", m.cpu_percent, m.memory_percent),
        );
        let suc_txt = m
            .success_rate
            .map(|r| format!("{r:.0}%"))
            .unwrap_or_else(|| "--".into());
        set_if_diff(&self.mon_success_lbl, &suc_txt);

        if m.pending_gates > 0 {
            if !self.hud_gate_btn.has_css_class("pill-paused") {
                self.hud_gate_btn.add_css_class("pill-paused");
            }
        } else if self.hud_gate_btn.has_css_class("pill-paused") {
            self.hud_gate_btn.remove_css_class("pill-paused");
        }
        crate::ui::widgets::set_icon_btn(
            &self.hud_gate_btn,
            "bell-outline-symbolic",
            Some(&m.pending_gates.to_string()),
            "Pending Human Approvals — Click to inspect",
        );
        crate::ui::widgets::set_icon_btn(
            &self.hud_ach_btn,
            "emblem-favorite-symbolic",
            Some(&format!("{}/{}", m.unlocked_achievements, m.total_achievements)),
            "Achievements, Rewards & Project Milestones",
        );

        let states = self.runtime.sessions.list_states();
        let any_paused = states
            .iter()
            .any(|s| matches!(s.status, AgentStatus::Paused | AgentStatus::PausedRateLimit));
        let any_toggleable = states
            .iter()
            .any(|s| matches!(s.status, AgentStatus::Running | AgentStatus::Idle | AgentStatus::Paused | AgentStatus::PausedRateLimit));
        self.pause_resume_btn.set_sensitive(any_toggleable);
        let (pr_icon, pr_lbl, pr_tip) = if any_paused {
            ("media-playback-start-symbolic", "Resume", "Resume paused AI agents")
        } else {
            ("media-playback-pause-symbolic", "Pause", "Pause all active AI agents")
        };
        if self.pause_resume_btn.tooltip_text().as_deref() != Some(pr_tip) {
            crate::ui::widgets::set_icon_btn(
                &self.pause_resume_btn,
                pr_icon,
                Some(pr_lbl),
                pr_tip,
            );
        }
    }

    pub fn refresh_squad_strip(&self) {
        let profiles = self.runtime.db.list_agent_profiles();
        let selected_aid = self
            .world
            .borrow()
            .selected_target
            .as_ref()
            .and_then(|t| t.agent_id().map(str::to_string));
        let sig: String = profiles
            .iter()
            .map(|p| {
                let st = self.runtime.sessions.get_state(&p.agent_id);
                let sel = selected_aid.as_deref() == Some(p.agent_id.as_str());
                format!("{}:{}:{}:{}:{sel}", p.agent_id, p.position, p.display_name, st.status.as_str())
            })
            .collect::<Vec<_>>()
            .join("|");
        if *self.last_squad_sig.borrow() == sig {
            return;
        }
        *self.last_squad_sig.borrow_mut() = sig;
        clear_box(&self.squad_strip_box);

        for prof in profiles {
            let st = self.runtime.sessions.get_state(&prof.agent_id);
            let inner = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(6)
                .valign(gtk4::Align::Center)
                .build();
            inner.append(&make_status_dot(st.status));
            let short_lbl = match prof.position {
                1..=4 => format!("#{} {}", prof.position, prof.role.short_name()),
                _ => format!("#{} {}", prof.position, prof.provider.as_str()),
            };
            let lbl = gtk4::Label::new(Some(&short_lbl));
            inner.append(&lbl);
            let chip = gtk4::Button::builder()
                .tooltip_text(format!(
                    "#{} {} ({}) — Click to inspect",
                    prof.position,
                    prof.display_name,
                    st.status.label()
                ))
                .build();
            chip.set_child(Some(&inner));
            chip.add_css_class("flat");
            chip.add_css_class("neo-squad-pill");
            if st.status == AgentStatus::Running {
                chip.add_css_class("neo-squad-pill-running");
            }
            if selected_aid.as_deref() == Some(prof.agent_id.as_str()) {
                chip.add_css_class("neo-squad-pill-selected");
            }
            let p_c = self.clone();
            let aid = prof.agent_id.clone();
            chip.connect_clicked(move |_| {
                {
                    let mut w = p_c.world.borrow_mut();
                    w.selected_target = Some(InteractiveTarget::AgentCharacter(aid.clone()));
                    w.focus_agent_camera(&aid);
                }
                p_c.rebuild_inspector();
                p_c.refresh_squad_strip();
                p_c.canvas.queue_draw();
            });
            self.squad_strip_box.append(&chip);
        }

        let add_chip = make_icon_btn(
            "list-add-symbolic",
            Some("Agent"),
            "Add Custom Agent #5+ (Codex, OpenCode, Gemini, Agy, Custom)",
            true,
        );
        add_chip.add_css_class("flat");
        let oaa = self.on_open_add_agent.clone();
        add_chip.connect_clicked(move |_| oaa());
        self.squad_strip_box.append(&add_chip);
    }

    pub fn rebuild_inspector(&self) {
        self.rebuild_inspector_if_needed(true);
    }

    pub fn rebuild_inspector_if_needed(&self, force: bool) {
        if !force
            && self
                .focused_entry
                .borrow()
                .as_ref()
                .is_some_and(|e| e.has_focus())
        {
            return;
        }
        let selected = self
            .world
            .borrow()
            .selected_target
            .clone()
            .unwrap_or(InteractiveTarget::ManagerDesk);
        let sig = self.compute_inspector_sig(&selected);
        if !force && *self.last_inspector_sig.borrow() == sig {
            return;
        }
        *self.last_inspector_sig.borrow_mut() = sig;
        *self.focused_entry.borrow_mut() = None;
        *self.live_timer_lbl.borrow_mut() = None;
        clear_box(&self.inspector_box);

        match selected {
            InteractiveTarget::AgentCharacter(aid) => {
                self.build_agent_inspector(&aid);
            }
            InteractiveTarget::AgentDesk(aid) => {
                self.build_workstation_inspector(&aid);
            }
            InteractiveTarget::ApprovalArea => {
                self.build_approval_inspector();
            }
            InteractiveTarget::MeetingRoom => {
                self.build_meeting_inspector();
            }
            InteractiveTarget::ServerRoom => {
                self.build_server_inspector();
            }
            InteractiveTarget::ProjectBoard | InteractiveTarget::TaskKiosk => {
                self.build_tasks_board_inspector();
            }
            InteractiveTarget::StorageEquipment | InteractiveTarget::RelaxationArea => {
                self.build_storage_lounge_inspector();
            }
            InteractiveTarget::ManagerDesk => {
                self.build_manager_inspector();
            }
        }
    }

    fn build_agent_inspector(&self, agent_id: &str) {
        let Some(prof) = self.runtime.db.get_agent_profile(agent_id) else {
            self.build_manager_inspector();
            return;
        };
        let st = self.runtime.sessions.get_state(agent_id);
        let now = now_ts();
        let acct = self.runtime.db.get_auth_profile(&prof.auth_profile_id);
        let online = acct.as_ref().is_some_and(|a| a.verification_status.is_online());
        let axp = self.runtime.db.agent_xp_map().get(agent_id).copied().unwrap_or(0);
        let alv = compute_level_info(axp);

        self.inspector_title
            .set_text(&format!("#{} {}", prof.position, prof.display_name));
        self.inspector_sub.set_text(&format!(
            "Role: {}  •  Lv.{} ({} XP)  •  Provider: {}",
            prof.role.short_name(),
            alv.level,
            axp,
            prof.provider.label()
        ));

        // Status & Execution Telemetry Card
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        card.add_css_class("neo-card-subtle");
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        top.append(&make_pill(st.status.label(), status_pill_class(st.status)));
        top.append(&make_pill(
            if online { "Account Online ✓" } else { "Account Offline" },
            if online { "pill-verified" } else { "pill-unverified" },
        ));
        let timer_lbl = gtk4::Label::builder()
            .label(st.format_elapsed(now))
            .xalign(1.0)
            .hexpand(true)
            .build();
        timer_lbl.add_css_class("neo-mono");
        *self.live_timer_lbl.borrow_mut() = Some((agent_id.to_string(), timer_lbl.clone()));
        top.append(&timer_lbl);
        card.append(&top);

        let proj_dir = self.runtime.db.get_setting_or("project_path", ".");
        let cur_task = if st.current_task_title.is_empty() {
            format!("Idle ({} done)", st.completed_tasks_count)
        } else {
            st.current_task_title.clone()
        };
        let kv_grid = gtk4::Grid::builder().column_spacing(10).row_spacing(3).build();
        add_kv_row(&kv_grid, 0, "Task", &cur_task);
        add_kv_row(
            &kv_grid,
            1,
            "Model",
            if prof.model.is_empty() { "(default)" } else { &prof.model },
        );
        add_kv_row(
            &kv_grid,
            2,
            "Tokens",
            &format!("{} (Step {})", format_token_count(st.total_tokens), st.step_count),
        );
        add_kv_row(&kv_grid, 3, "Dir", &proj_dir);
        card.append(&kv_grid);
        self.inspector_box.append(&card);

        // Agent Control Grid
        let ctl_grid = gtk4::Grid::builder()
            .column_spacing(6)
            .row_spacing(6)
            .column_homogeneous(true)
            .build();
        let is_stopped = st.status == AgentStatus::Stopped;
        let is_paused = matches!(st.status, AgentStatus::Paused | AgentStatus::PausedRateLimit);

        let ss_btn = make_icon_btn(
            if is_stopped { "media-playback-start-symbolic" } else { "media-playback-stop-symbolic" },
            Some(if is_stopped { "Start" } else { "Stop" }),
            "Start or Stop this Agent",
            true,
        );
        let pr_btn = make_icon_btn(
            if is_paused { "media-playback-start-symbolic" } else { "media-playback-pause-symbolic" },
            Some(if is_paused { "Resume" } else { "Pause" }),
            "Pause or Resume this Agent",
            true,
        );
        pr_btn.set_sensitive(!is_stopped);
        let tk_btn = make_icon_btn("list-add-symbolic", Some("Assign Task"), "Assign Task Dialog", true);
        let lg_btn = make_icon_btn("utilities-terminal-symbolic", Some("Logs"), "View Agent Live Logs", true);
        let ed_btn = make_icon_btn("document-edit-symbolic", Some("Edit"), "Edit Agent Profile", true);
        let ac_btn = make_icon_btn("dialog-password-symbolic", Some("Account"), "Manage Bound Account", true);

        {
            let rt = self.runtime.clone();
            let aid = prof.agent_id.clone();
            let toast = self.on_toast.clone();
            ss_btn.connect_clicked(move |_| {
                let cur = rt.sessions.get_state(&aid).status;
                let rt_i = rt.clone();
                let aid_i = aid.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt.tokio_rt.spawn(async move {
                    let msg = if cur == AgentStatus::Stopped {
                        match rt_i.sessions.start_agent(&aid_i).await {
                            Ok(()) => format!("Started {aid_i}."),
                            Err(e) => e,
                        }
                    } else {
                        rt_i.sessions.stop_agent(&aid_i).await;
                        format!("Stopped {aid_i}.")
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = toast.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        tc(&m);
                    }
                });
            });
        }
        {
            let rt = self.runtime.clone();
            let aid = prof.agent_id.clone();
            let toast = self.on_toast.clone();
            pr_btn.connect_clicked(move |_| {
                let cur = rt.sessions.get_state(&aid).status;
                let rt_i = rt.clone();
                let aid_i = aid.clone();
                let (tx, rx) = async_channel::bounded::<String>(1);
                rt.tokio_rt.spawn(async move {
                    let msg = if matches!(cur, AgentStatus::Paused | AgentStatus::PausedRateLimit) {
                        match rt_i.sessions.resume_agent(&aid_i).await {
                            Ok(()) => format!("Resumed {aid_i}."),
                            Err(e) => e,
                        }
                    } else {
                        rt_i.sessions.pause_agent(&aid_i, false, "").await;
                        format!("Paused {aid_i}.")
                    };
                    let _ = tx.send(msg).await;
                });
                let tc = toast.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        tc(&m);
                    }
                });
            });
        }
        {
            let oat = self.on_open_add_task.clone();
            let aid = prof.agent_id.clone();
            tk_btn.connect_clicked(move |_| oat(Some(&aid)));
        }
        {
            let ol = self.on_open_agent_logs.clone();
            let aid = prof.agent_id.clone();
            lg_btn.connect_clicked(move |_| ol(&aid));
        }
        {
            let oe = self.on_open_edit_agent.clone();
            let aid = prof.agent_id.clone();
            ed_btn.connect_clicked(move |_| oe(&aid));
        }
        {
            let olg = self.on_open_login.clone();
            let aid = prof.agent_id.clone();
            ac_btn.connect_clicked(move |_| olg(Some(&aid), None));
        }

        ctl_grid.attach(&ss_btn, 0, 0, 1, 1);
        ctl_grid.attach(&pr_btn, 1, 0, 1, 1);
        ctl_grid.attach(&tk_btn, 0, 1, 1, 1);
        ctl_grid.attach(&lg_btn, 1, 1, 1, 1);
        ctl_grid.attach(&ed_btn, 0, 2, 1, 1);
        ctl_grid.attach(&ac_btn, 1, 2, 1, 1);
        self.inspector_box.append(&ctl_grid);

        // Direct Prompt Box for this Individual Agent
        let prompt_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        prompt_card.add_css_class("neo-card-subtle");
        let p_hdr = gtk4::Label::builder()
            .label("Direct Prompt")
            .xalign(0.0)
            .build();
        p_hdr.add_css_class("neo-section-title");
        prompt_card.append(&p_hdr);

        let p_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let p_entry = gtk4::Entry::builder()
            .placeholder_text(format!("Ask {}...", prof.role.short_name()))
            .hexpand(true)
            .build();
        if let Some(draft) = self.prompt_drafts.borrow().get(&prof.agent_id)
            && !draft.is_empty()
        {
            p_entry.set_text(draft);
        }
        {
            let drafts = self.prompt_drafts.clone();
            let aid_d = prof.agent_id.clone();
            p_entry.connect_changed(move |e| {
                drafts.borrow_mut().insert(aid_d.clone(), e.text().to_string());
            });
        }
        *self.focused_entry.borrow_mut() = Some(p_entry.clone());
        let p_send = make_icon_btn("document-send-symbolic", Some("Send"), "Send prompt to this agent", true);
        p_send.add_css_class("suggested-action");
        let rt_p = self.runtime.clone();
        let aid_p = prof.agent_id.clone();
        let t_p = self.on_toast.clone();
        let pe_c = p_entry.clone();
        let drafts_clr = self.prompt_drafts.clone();
        let p_sub = self.clone();
        let do_send_prompt: Rc<dyn Fn()> = Rc::new(move || {
            let txt = pe_c.text().trim().to_string();
            if txt.is_empty() {
                t_p("Enter a prompt before sending.");
                return;
            }
            drafts_clr.borrow_mut().remove(&aid_p);
            pe_c.set_text("");
            p_sub.canvas.set_focusable(true);
            p_sub.canvas.grab_focus();
            let proj = rt_p.db.get_setting_or("project_path", ".");
            let rt_i = rt_p.clone();
            let aid_i = aid_p.clone();
            let (tx, rx) = async_channel::bounded::<String>(1);
            rt_p.tokio_rt.spawn(async move {
                let (_, msg, _, _) = rt_i
                    .orchestrator
                    .submit_prompt_to_agents(
                        "",
                        "",
                        &txt,
                        &[aid_i],
                        &proj,
                        false,
                        false,
                        TaskPriority::Normal,
                        &HashMap::new(),
                        true,
                    )
                    .await;
                let _ = tx.send(msg).await;
            });
            let tc = t_p.clone();
            let p_done = p_sub.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(m) = rx.recv().await {
                    p_done.sync_from_backend(None);
                    p_done.rebuild_inspector();
                    tc(&m);
                }
            });
        });
        {
            let sp1 = do_send_prompt.clone();
            p_send.connect_clicked(move |_| sp1());
            let sp2 = do_send_prompt;
            p_entry.connect_activate(move |_| sp2());
        }
        p_row.append(&p_entry);
        p_row.append(&p_send);
        prompt_card.append(&p_row);
        self.inspector_box.append(&prompt_card);

        // Activity History & Results Review
        let hist_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        hist_card.add_css_class("neo-card-subtle");
        let h_hdr = gtk4::Label::builder().label("Recent Tasks").xalign(0.0).build();
        h_hdr.add_css_class("neo-section-title");
        hist_card.append(&h_hdr);

        let agent_tasks = self.runtime.db.list_tasks(None, Some(agent_id), None);
        if agent_tasks.is_empty() {
            let em = gtk4::Label::builder().label("No tasks assigned.").xalign(0.0).build();
            em.add_css_class("neo-muted");
            hist_card.append(&em);
        } else {
            for (idx, t) in agent_tasks.into_iter().rev().take(3).enumerate() {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let l = gtk4::Label::builder()
                    .label(format!("[{}] {}", t.status.as_str(), t.title))
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                l.add_css_class("neo-mono");
                let rev_btn = make_icon_btn("dialog-information-symbolic", Some("Review"), "Inspect Task Output & Review", true);
                let pw = self.parent_win.clone();
                let rt_r = self.runtime.clone();
                let t_r = self.on_toast.clone();
                let task_c = t.clone();
                rev_btn.connect_clicked(move |_| {
                    open_task_result_review_dialog(&pw, rt_r.clone(), task_c.clone(), t_r.clone());
                });
                row.append(&l);
                row.append(&rev_btn);
                hist_card.append(&row);
                if idx == 0 && !t.description.trim().is_empty() {
                    let shared = if t.shared_instructions.trim().is_empty() {
                        self.runtime.db.get_setting_or("shared_instructions", "")
                    } else {
                        t.shared_instructions.clone()
                    };
                    hist_card.append(&build_prompt_section(
                        &format!("Prompt — {}", t.title),
                        &t.description,
                        &shared,
                        None,
                    ));
                }
            }
        }
        self.inspector_box.append(&hist_card);

        // Inline Live Logs for this Agent
        let logs_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        logs_card.add_css_class("neo-card-subtle");
        let lg_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let lg_lbl = gtk4::Label::builder().label("Recent Logs").xalign(0.0).hexpand(true).build();
        lg_lbl.add_css_class("neo-section-title");
        let full_lg_btn = make_icon_btn("utilities-terminal-symbolic", Some("All"), "Open Live Logs Page", true);
        let ol_f = self.on_open_agent_logs.clone();
        let aid_f = prof.agent_id.clone();
        full_lg_btn.connect_clicked(move |_| ol_f(&aid_f));
        lg_hdr.append(&lg_lbl);
        lg_hdr.append(&full_lg_btn);
        logs_card.append(&lg_hdr);

        let agent_logs = self.runtime.bus.get_logs(Some(agent_id), None, None);
        if agent_logs.is_empty() {
            let em = gtk4::Label::builder().label("No logs yet.").xalign(0.0).build();
            em.add_css_class("neo-muted");
            logs_card.append(&em);
        } else {
            let skip = agent_logs.len().saturating_sub(3);
            let txt: String = agent_logs[skip..].iter().map(format_log_line).collect::<Vec<_>>().join("\n");
            let log_l = gtk4::Label::builder()
                .label(txt)
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .build();
            log_l.add_css_class("neo-mono");
            logs_card.append(&log_l);
        }
        self.inspector_box.append(&logs_card);
    }

    fn build_workstation_inspector(&self, agent_id: &str) {
        let Some(prof) = self.runtime.db.get_agent_profile(agent_id) else {
            self.build_manager_inspector();
            return;
        };
        let st = self.runtime.sessions.get_state(agent_id);
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        let ws = self.runtime.git.inspect_workspace(&proj);
        let wt_info = ws.worktrees.iter().find(|w| w.agent_id == agent_id);

        self.inspector_title
            .set_text(&format!("Workstation #{} • {}", prof.position, prof.role.short_name()));
        self.inspector_sub
            .set_text("Connected Agent, Computer Status & Assigned Tasks");

        // Connected Agent Card
        let ag_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        ag_card.add_css_class("neo-card-subtle");
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let conn_lbl = gtk4::Label::builder()
            .label(format!("Connected: {}", prof.display_name))
            .xalign(0.0)
            .hexpand(true)
            .build();
        conn_lbl.add_css_class("neo-section-title");
        let open_prof_btn = make_icon_btn("avatar-default-symbolic", Some("Agent Profile"), "Open Connected Agent Profile", true);
        open_prof_btn.add_css_class("suggested-action");
        {
            let p_c = self.clone();
            let aid_c = prof.agent_id.clone();
            open_prof_btn.connect_clicked(move |_| {
                p_c.world.borrow_mut().selected_target = Some(InteractiveTarget::AgentCharacter(aid_c.clone()));
                p_c.rebuild_inspector();
                p_c.canvas.queue_draw();
            });
        }
        top.append(&conn_lbl);
        top.append(&open_prof_btn);
        ag_card.append(&top);

        let cli_bin = if prof.cli_binary.trim().is_empty() {
            prof.provider.default_binary()
        } else {
            prof.cli_binary.trim()
        };
        let cli_found = crate::auth::which_binary(cli_bin).is_some();
        let ws_grid = gtk4::Grid::builder().column_spacing(10).row_spacing(3).build();
        add_kv_row(&ws_grid, 0, "Status", st.status.label());
        add_kv_row(
            &ws_grid,
            1,
            "Provider",
            &format!(
                "{} ({} • {})",
                prof.provider.label(),
                cli_bin,
                if cli_found { "OK" } else { "MISSING" }
            ),
        );
        add_kv_row(
            &ws_grid,
            2,
            "Model",
            if prof.model.is_empty() { "(default)" } else { &prof.model },
        );
        add_kv_row(
            &ws_grid,
            3,
            "Worktree",
            &wt_info
                .map(|w| w.branch.clone())
                .unwrap_or_else(|| if prof.isolate_worktree { "pending".into() } else { "shared".into() }),
        );
        ag_card.append(&ws_grid);
        self.inspector_box.append(&ag_card);

        // Assigned Tasks at this Workstation
        let tk_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        tk_card.add_css_class("neo-card-subtle");
        let tk_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let th_l = gtk4::Label::builder().label("Tasks").xalign(0.0).hexpand(true).build();
        th_l.add_css_class("neo-section-title");
        let add_tk_btn = make_icon_btn("list-add-symbolic", Some("Assign"), "Assign Task to Workstation", true);
        {
            let oat = self.on_open_add_task.clone();
            let aid_t = prof.agent_id.clone();
            add_tk_btn.connect_clicked(move |_| oat(Some(&aid_t)));
        }
        tk_hdr.append(&th_l);
        tk_hdr.append(&add_tk_btn);
        tk_card.append(&tk_hdr);

        let tasks = self.runtime.db.list_tasks(None, Some(agent_id), None);
        if tasks.is_empty() {
            let em = gtk4::Label::builder().label("No tasks assigned to this workstation.").xalign(0.0).build();
            em.add_css_class("neo-muted");
            tk_card.append(&em);
        } else {
            for t in tasks.into_iter().rev().take(6) {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let l = gtk4::Label::builder()
                    .label(&t.title)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                let p = make_pill(
                    t.status.as_str(),
                    match t.status {
                        TaskStatus::Completed => "pill-verified",
                        TaskStatus::Running => "pill-running",
                        TaskStatus::Failed | TaskStatus::TimedOut => "pill-error",
                        TaskStatus::AwaitingApproval => "pill-paused",
                        _ => "pill-idle",
                    },
                );
                row.append(&l);
                row.append(&p);
                tk_card.append(&row);
            }
        }
        self.inspector_box.append(&tk_card);
    }

    fn build_manager_inspector(&self) {
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        let ws = self.runtime.git.inspect_workspace(&proj);
        self.inspector_title.set_text("Manager HQ");
        self.inspector_sub.set_text(&format!(
            "{}  •  {}",
            ws.project_name,
            if ws.branch.is_empty() { "main" } else { &ws.branch }
        ));

        // 1. Pending Approvals Banner/List
        let gates = self.runtime.db.list_approval_gates(true);
        if !gates.is_empty() {
            let g_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            g_card.add_css_class("neo-banner-warn");
            let g_hdr = gtk4::Label::builder()
                .label(format!("Pending Decision Gates ({})", gates.len()))
                .xalign(0.0)
                .build();
            g_hdr.add_css_class("neo-section-title");
            g_card.append(&g_hdr);
            for g in gates.into_iter().take(3) {
                let t = gtk4::Label::builder().label(&g.title).xalign(0.0).wrap(true).build();
                g_card.append(&t);
                let btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let app = make_icon_btn("object-select-symbolic", Some("Approve"), "Approve Gate", true);
                app.add_css_class("suggested-action");
                let rej = make_icon_btn("process-stop-symbolic", Some("Reject"), "Reject Gate", true);
                rej.add_css_class("destructive-action");

                let o1 = self.runtime.orchestrator.clone();
                let gid1 = g.gate_id.clone();
                let t1 = self.on_toast.clone();
                app.connect_clicked(move |_| {
                    let (_, msg) = o1.decide_approval_gate(&gid1, true, "Approved from Manager Office");
                    t1(&msg);
                });
                let o2 = self.runtime.orchestrator.clone();
                let gid2 = g.gate_id.clone();
                let t2 = self.on_toast.clone();
                rej.connect_clicked(move |_| {
                    let (_, msg) = o2.decide_approval_gate(&gid2, false, "Rejected from Manager Office");
                    t2(&msg);
                });
                btns.append(&app);
                btns.append(&rej);
                g_card.append(&btns);
            }
            self.inspector_box.append(&g_card);
        }

        // 1.5 Active Workspace Switcher
        let projects = self.runtime.db.list_projects();
        if !projects.is_empty() {
            let ws_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            ws_card.add_css_class("neo-card-subtle");
            let wh = gtk4::Label::builder().label("Active Workspace").xalign(0.0).build();
            wh.add_css_class("neo-section-title");
            ws_card.append(&wh);

            let ws_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let p_labels: Vec<String> = projects.iter().map(|p| p.name.clone()).collect();
            let p_refs: Vec<&str> = p_labels.iter().map(String::as_str).collect();
            let p_ids: Vec<String> = projects.iter().map(|p| p.project_id.clone()).collect();
            let ws_dd = gtk4::DropDown::from_strings(&p_refs);
            ws_dd.set_hexpand(true);
            if let Some(cur_idx) = projects.iter().position(|p| p.path == proj) {
                ws_dd.set_selected(cur_idx as u32);
            }
            let sw_btn = make_icon_btn("folder-open-symbolic", Some("Switch"), "Switch active project workspace", true);
            {
                let rt_w = self.runtime.clone();
                let dd_w = ws_dd.clone();
                let p_w = self.clone();
                sw_btn.connect_clicked(move |_| {
                    if let Some(pid) = p_ids.get(dd_w.selected() as usize) {
                        match rt_w.db.set_active_project(pid) {
                            Ok(rec) => {
                                rt_w.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                                p_w.sync_from_backend(None);
                                p_w.rebuild_inspector();
                                (p_w.on_toast)(&format!("Switched workspace to '{}'.", rec.name));
                            }
                            Err(e) => (p_w.on_toast)(&format!("Switch failed: {e}")),
                        }
                    }
                });
            }
            ws_row.append(&ws_dd);
            ws_row.append(&sw_btn);
            ws_card.append(&ws_row);
            self.inspector_box.append(&ws_card);
        }

        // 2. Quick Broadcast to All Agents
        let cmd_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        cmd_card.add_css_class("neo-card-subtle");
        let ch = gtk4::Label::builder().label("Squad Broadcast").xalign(0.0).build();
        ch.add_css_class("neo-section-title");
        cmd_card.append(&ch);

        let bc_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let bc_entry = gtk4::Entry::builder()
            .placeholder_text("Broadcast task to squad...")
            .hexpand(true)
            .build();
        if let Some(draft) = self.prompt_drafts.borrow().get("__mgr_broadcast__")
            && !draft.is_empty()
        {
            bc_entry.set_text(draft);
        }
        {
            let drafts = self.prompt_drafts.clone();
            bc_entry.connect_changed(move |e| {
                drafts.borrow_mut().insert("__mgr_broadcast__".into(), e.text().to_string());
            });
        }
        *self.focused_entry.borrow_mut() = Some(bc_entry.clone());
        let bc_send = make_icon_btn(
            "document-send-symbolic",
            Some("Send"),
            "Launch task across enabled squad agents",
            true,
        );
        bc_send.add_css_class("suggested-action");
        {
            let do_dispatch: Rc<dyn Fn()> = {
                let p_sub = self.clone();
                let ent_s = bc_entry.clone();
                let drafts_clr = self.prompt_drafts.clone();
                let proj_s = proj.clone();
                Rc::new(move || {
                    let instr = ent_s.text().trim().to_string();
                    let enabled_ids: Vec<String> = p_sub
                        .runtime
                        .db
                        .list_agent_profiles()
                        .into_iter()
                        .filter(|p| p.enabled)
                        .map(|p| p.agent_id)
                        .collect();
                    if let Err(err) = p_sub
                        .runtime
                        .orchestrator
                        .validate_prompt_submission(&instr, &enabled_ids, &proj_s)
                    {
                        (p_sub.on_toast)(&err);
                        return;
                    }
                    drafts_clr.borrow_mut().remove("__mgr_broadcast__");
                    ent_s.set_text("");
                    p_sub.canvas.set_focusable(true);
                    p_sub.canvas.grab_focus();
                    let short_title: String = instr.lines().next().unwrap_or("Squad Broadcast").chars().take(60).collect();
                    let rt_i = p_sub.runtime.clone();
                    let proj_i = proj_s.clone();
                    let (tx, rx) = async_channel::bounded::<String>(1);
                    p_sub.runtime.tokio_rt.spawn(async move {
                        let (_, msg, _, _) = rt_i
                            .orchestrator
                            .submit_prompt_to_agents(
                                &short_title,
                                &rt_i.db.get_setting_or("shared_instructions", ""),
                                &instr,
                                &enabled_ids,
                                &proj_i,
                                false,
                                true,
                                TaskPriority::Normal,
                                &HashMap::new(),
                                true,
                            )
                            .await;
                        let _ = tx.send(msg).await;
                    });
                    let p_done = p_sub.clone();
                    gtk4::glib::spawn_future_local(async move {
                        if let Ok(msg) = rx.recv().await {
                            p_done.sync_from_backend(None);
                            p_done.rebuild_inspector();
                            (p_done.on_toast)(&msg);
                        }
                    });
                })
            };
            let d1 = do_dispatch.clone();
            bc_send.connect_clicked(move |_| d1());
            let d2 = do_dispatch;
            bc_entry.connect_activate(move |_| d2());
        }
        bc_row.append(&bc_entry);
        bc_row.append(&bc_send);
        cmd_card.append(&bc_row);

        let b_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let mgr_info_btn = make_icon_btn("dialog-information-symbolic", Some("Briefing"), "Full Manager Briefing", true);
        let omi = self.on_open_info.clone();
        mgr_info_btn.connect_clicked(move |_| omi(InfoTarget::ManagerAgentA));
        let pause_all_btn = make_icon_btn("media-playback-pause-symbolic", Some("Pause All"), "Pause active agents", true);
        {
            let rt_pa = self.runtime.clone();
            let t_pa = self.on_toast.clone();
            pause_all_btn.connect_clicked(move |_| {
                let rt_i = rt_pa.clone();
                let (tx, rx) = async_channel::bounded::<usize>(1);
                rt_pa.tokio_rt.spawn(async move {
                    let _ = tx.send(rt_i.sessions.pause_all().await).await;
                });
                let tc = t_pa.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(n) = rx.recv().await {
                        tc(&format!("Paused {n} active agent(s)."));
                    }
                });
            });
        }
        let resume_all_btn = make_icon_btn("media-playback-start-symbolic", Some("Resume All"), "Resume paused agents", true);
        {
            let rt_ra = self.runtime.clone();
            let t_ra = self.on_toast.clone();
            resume_all_btn.connect_clicked(move |_| {
                let rt_i = rt_ra.clone();
                let (tx, rx) = async_channel::bounded::<usize>(1);
                rt_ra.tokio_rt.spawn(async move {
                    let _ = tx.send(rt_i.sessions.resume_all().await).await;
                });
                let tc = t_ra.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(n) = rx.recv().await {
                        tc(&format!("Resumed {n} paused agent(s)."));
                    }
                });
            });
        }
        b_row.append(&mgr_info_btn);
        b_row.append(&pause_all_btn);
        b_row.append(&resume_all_btn);
        cmd_card.append(&b_row);
        self.inspector_box.append(&cmd_card);

        // 3. Squad Quick Roster
        let sq_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        sq_card.add_css_class("neo-card-subtle");
        let sq_hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let sq_h = gtk4::Label::builder()
            .label("Squad")
            .xalign(0.0)
            .hexpand(true)
            .build();
        sq_h.add_css_class("neo-section-title");
        let add_ag_sq_btn = make_icon_btn("list-add-symbolic", Some("Add Agent"), "Create Custom Agent #5+", true);
        add_ag_sq_btn.add_css_class("suggested-action");
        {
            let oaa = self.on_open_add_agent.clone();
            add_ag_sq_btn.connect_clicked(move |_| oaa());
        }
        sq_hdr.append(&sq_h);
        sq_hdr.append(&add_ag_sq_btn);
        sq_card.append(&sq_hdr);

        for prof in self.runtime.db.list_agent_profiles() {
            let st = self.runtime.sessions.get_state(&prof.agent_id);
            let inner = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .spacing(6)
                .build();
            inner.append(&make_status_dot(st.status));
            let name_l = gtk4::Label::builder()
                .label(format!("#{} {}", prof.position, prof.display_name))
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            let tag_l = gtk4::Label::builder().label(prof.provider.as_str()).xalign(1.0).build();
            tag_l.add_css_class("neo-muted");
            inner.append(&name_l);
            inner.append(&tag_l);
            let btn = gtk4::Button::builder().hexpand(true).build();
            btn.set_child(Some(&inner));
            btn.add_css_class("flat");
            let p_c = self.clone();
            let aid = prof.agent_id.clone();
            btn.connect_clicked(move |_| {
                {
                    let mut w = p_c.world.borrow_mut();
                    w.selected_target = Some(InteractiveTarget::AgentCharacter(aid.clone()));
                    w.focus_agent_camera(&aid);
                }
                p_c.rebuild_inspector();
                p_c.refresh_squad_strip();
                p_c.canvas.queue_draw();
            });
            sq_card.append(&btn);
        }
        self.inspector_box.append(&sq_card);

        // 4. Project Milestones Preview
        let ms_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        ms_card.add_css_class("neo-card-subtle");
        let ms_h = gtk4::Label::builder().label("Project Milestones").xalign(0.0).build();
        ms_h.add_css_class("neo-section-title");
        ms_card.append(&ms_h);
        for ms in self.runtime.progression.compute_project_milestones(&proj) {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let l = gtk4::Label::builder().label(&ms.title).xalign(0.0).hexpand(true).build();
            l.add_css_class("neo-muted");
            let pill = make_pill(
                &ms.progress_label,
                if ms.completed { "pill-verified" } else { "pill-stopped" },
            );
            row.append(&l);
            row.append(&pill);
            ms_card.append(&row);
        }
        self.inspector_box.append(&ms_card);
    }

    fn build_approval_inspector(&self) {
        self.inspector_title.set_text("Decision & Approval Station");
        self.inspector_sub
            .set_text("Review pending human approval gates and completed agent results.");

        let gates = self.runtime.db.list_approval_gates(true);
        if gates.is_empty() {
            let ok_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            ok_box.add_css_class("neo-card-subtle");
            ok_box.append(&gtk4::Label::builder().label("No pending approval gates.").xalign(0.0).build());
            self.inspector_box.append(&ok_box);
        } else {
            for g in gates {
                let gbox = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
                gbox.add_css_class("neo-banner-warn");
                let t = gtk4::Label::builder().label(&g.title).xalign(0.0).wrap(true).build();
                t.add_css_class("neo-section-title");
                let d = gtk4::Label::builder().label(&g.description).xalign(0.0).wrap(true).build();
                d.add_css_class("neo-muted");
                gbox.append(&t);
                gbox.append(&d);
                if !g.diff_preview.is_empty() {
                    let preview: String = g.diff_preview.lines().take(8).collect::<Vec<_>>().join("\n");
                    let dl = gtk4::Label::builder().label(preview).xalign(0.0).wrap(true).build();
                    dl.add_css_class("neo-mono");
                    gbox.append(&dl);
                }
                let btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let app = make_icon_btn("object-select-symbolic", Some("Approve"), "Approve", true);
                app.add_css_class("suggested-action");
                let rej = make_icon_btn("process-stop-symbolic", Some("Reject"), "Reject", true);
                rej.add_css_class("destructive-action");

                let o1 = self.runtime.orchestrator.clone();
                let gid1 = g.gate_id.clone();
                let t1 = self.on_toast.clone();
                app.connect_clicked(move |_| {
                    let (_, msg) = o1.decide_approval_gate(&gid1, true, "Approved by user");
                    t1(&msg);
                });
                let o2 = self.runtime.orchestrator.clone();
                let gid2 = g.gate_id.clone();
                let t2 = self.on_toast.clone();
                rej.connect_clicked(move |_| {
                    let (_, msg) = o2.decide_approval_gate(&gid2, false, "Rejected by user");
                    t2(&msg);
                });
                btns.append(&app);
                btns.append(&rej);
                gbox.append(&btns);
                self.inspector_box.append(&gbox);
            }
        }

        // Completed Results to review
        let completed = self.runtime.db.list_tasks(Some(TaskStatus::Completed), None, None);
        if !completed.is_empty() {
            let c_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            c_card.add_css_class("neo-card-subtle");
            let h = gtk4::Label::builder().label("Completed Results Review").xalign(0.0).build();
            h.add_css_class("neo-section-title");
            c_card.append(&h);
            for t in completed.into_iter().rev().take(5) {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                let lbl = gtk4::Label::builder()
                    .label(&t.title)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk4::pango::EllipsizeMode::End)
                    .build();
                let btn = make_icon_btn("dialog-information-symbolic", Some("Inspect"), "Review Result", true);
                let pw = self.parent_win.clone();
                let rt_r = self.runtime.clone();
                let t_r = self.on_toast.clone();
                let tc = t.clone();
                btn.connect_clicked(move |_| {
                    open_task_result_review_dialog(&pw, rt_r.clone(), tc.clone(), t_r.clone());
                });
                row.append(&lbl);
                row.append(&btn);
                c_card.append(&row);
            }
            self.inspector_box.append(&c_card);
        }
    }

    fn build_meeting_inspector(&self) {
        self.inspector_title.set_text("Meeting Room • A2A Comms");
        self.inspector_sub
            .set_text("Send live information packets between agents or open the full Agent Messages hub.");

        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        card.add_css_class("neo-card-subtle");
        let agents = self.runtime.db.list_agent_profiles();
        let mut from_ids: Vec<String> = agents.iter().map(|a| a.agent_id.clone()).collect();
        let mut from_lbls: Vec<String> = agents
            .iter()
            .map(|a| format!("From: #{} {}", a.position, a.role.short_name()))
            .collect();
        from_ids.push("admin".into());
        from_lbls.push("From: Manager / Admin".into());

        let mut to_ids: Vec<String> = vec!["all_workers".into(), "all".into()];
        let mut to_lbls: Vec<String> = vec![
            "To: All Workers (B..N)".into(),
            "To: All Agents (A..N)".into(),
        ];
        for a in &agents {
            to_ids.push(a.agent_id.clone());
            to_lbls.push(format!("To: #{} {} ({})", a.position, a.display_name, a.role.short_name()));
        }
        let f_refs: Vec<&str> = from_lbls.iter().map(String::as_str).collect();
        let from_dd = gtk4::DropDown::from_strings(&f_refs);
        let t_refs: Vec<&str> = to_lbls.iter().map(String::as_str).collect();
        let to_dd = gtk4::DropDown::from_strings(&t_refs);
        if let Some(dev_idx) = to_ids.iter().position(|id| id == "developer") {
            to_dd.set_selected(dev_idx as u32);
        }
        let msg_entry = gtk4::Entry::builder()
            .placeholder_text("Share context, plan, or handoff packet...")
            .hexpand(true)
            .build();
        if let Some(draft) = self.prompt_drafts.borrow().get("__a2a_meeting__")
            && !draft.is_empty()
        {
            msg_entry.set_text(draft);
        }
        {
            let drafts = self.prompt_drafts.clone();
            msg_entry.connect_changed(move |e| {
                drafts.borrow_mut().insert("__a2a_meeting__".into(), e.text().to_string());
            });
        }
        *self.focused_entry.borrow_mut() = Some(msg_entry.clone());
        let send_btn = make_icon_btn("document-send-symbolic", Some("Send A2A Packet"), "Record & animate A2A handoff", true);
        send_btn.add_css_class("suggested-action");

        let rt_s = self.runtime.clone();
        let t_s = self.on_toast.clone();
        let fdd = from_dd.clone();
        let tdd = to_dd.clone();
        let ent = msg_entry.clone();
        let drafts_mclr = self.prompt_drafts.clone();
        let p_msub = self.clone();
        let do_send_a2a: Rc<dyn Fn()> = Rc::new(move || {
            let sender = from_ids.get(fdd.selected() as usize).cloned().unwrap_or_else(|| "architect".into());
            let recip = to_ids.get(tdd.selected() as usize).cloned().unwrap_or_else(|| "developer".into());
            let text = ent.text().trim().to_string();
            drafts_mclr.borrow_mut().remove("__a2a_meeting__");
            ent.set_text("");
            p_msub.canvas.set_focusable(true);
            p_msub.canvas.grab_focus();
            let rt_i = rt_s.clone();
            let (tx, rx) = async_channel::bounded::<String>(1);
            rt_s.tokio_rt.spawn(async move {
                let (_, m) = rt_i.orchestrator.share_a2a_data(&sender, &recip, &text, true, false).await;
                let _ = tx.send(m).await;
            });
            let tc = t_s.clone();
            let p_done = p_msub.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(m) = rx.recv().await {
                    p_done.sync_from_backend(None);
                    p_done.rebuild_inspector();
                    tc(&m);
                }
            });
        });
        {
            let sa1 = do_send_a2a.clone();
            send_btn.connect_clicked(move |_| sa1());
            let sa2 = do_send_a2a;
            msg_entry.connect_activate(move |_| sa2());
        }

        card.append(&from_dd);
        card.append(&to_dd);
        card.append(&msg_entry);
        card.append(&send_btn);
        self.inspector_box.append(&card);

        let feed = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        feed.add_css_class("neo-card-subtle");
        let fh = gtk4::Label::builder().label("Recent Agent Messages").xalign(0.0).build();
        fh.add_css_class("neo-section-title");
        feed.append(&fh);
        for m in self.runtime.db.list_a2a_messages(None, None, 6).into_iter().rev() {
            let l = gtk4::Label::builder()
                .label(format!("{} -> {} [{}]: {}", m.sender_agent_id, m.recipient_agent_id, m.verdict, m.summary))
                .xalign(0.0)
                .wrap(true)
                .build();
            l.add_css_class("neo-mono");
            feed.append(&l);
        }
        let open_btn = make_icon_btn("mail-send-symbolic", Some("Open Agent Messages Hub"), "Open full A2A Exchange view", true);
        let nav = self.on_navigate.clone();
        open_btn.connect_clicked(move |_| nav("messages"));
        feed.append(&open_btn);
        self.inspector_box.append(&feed);
    }

    fn build_server_inspector(&self) {
        self.inspector_title.set_text("Server Room Telemetry");
        self.inspector_sub
            .set_text("Live host resources, active CLI processes, and token metrics.");

        let m = self.world.borrow().metrics.clone();
        let snap = self.last_sys_snap.borrow().clone();
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        card.add_css_class("neo-card-subtle");

        let add_bar = |lbl: &str, pct: f32| {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let l = gtk4::Label::builder().label(lbl).xalign(0.0).hexpand(true).build();
            let v = gtk4::Label::builder().label(format!("{pct:.1}%")).xalign(1.0).build();
            v.add_css_class("neo-mono");
            row.append(&l);
            row.append(&v);
            card.append(&row);
            let pb = gtk4::ProgressBar::new();
            pb.set_fraction((pct as f64 / 100.0).clamp(0.0, 1.0));
            card.append(&pb);
        };
        add_bar("CPU Usage", m.cpu_percent);
        add_bar("RAM Usage", m.memory_percent);
        add_bar("Disk Usage", m.disk_percent);

        let (in_t, out_t, think_t, tot_t) = self.runtime.sessions.team_token_totals();
        let extra = gtk4::Label::builder()
            .label(format!(
                "Active PIDs : {} ({:.1} MiB RSS)\nTokens      : {} (In {} / Out {} / Thk {})\nSuccess Rate: {}",
                m.active_pids,
                snap.map(|s| s.agents_rss_mb).unwrap_or(0.0),
                format_token_count(tot_t),
                format_token_count(in_t),
                format_token_count(out_t),
                format_token_count(think_t),
                m.success_rate.map(|r| format!("{r:.1}%")).unwrap_or_else(|| "--".into()),
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        extra.add_css_class("neo-mono");
        card.append(&extra);

        let open_btn = make_icon_btn("utilities-system-monitor-symbolic", Some("Open System Monitor"), "Open full System Monitor page", true);
        open_btn.add_css_class("suggested-action");
        let nav = self.on_navigate.clone();
        open_btn.connect_clicked(move |_| nav("monitor"));
        card.append(&open_btn);
        self.inspector_box.append(&card);
    }

    fn build_tasks_board_inspector(&self) {
        self.inspector_title.set_text("Planning Board & Task Queue");
        self.inspector_sub
            .set_text("Active 8-stage A2A workflow and persistent SQLite tasks.");

        let wf_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        wf_card.add_css_class("neo-card-subtle");
        if let Some(wf) = self.runtime.db.list_workflows(1).first() {
            let wl = gtk4::Label::builder()
                .label(format!("Workflow: {}\nStage: {} ({})", wf.title, wf.current_stage.label(), wf.status))
                .xalign(0.0)
                .wrap(true)
                .build();
            wl.add_css_class("neo-mono");
            wf_card.append(&wl);

            let chips = gtk4::Box::new(gtk4::Orientation::Horizontal, 3);
            let cur_idx = WorkflowStage::PIPELINE.iter().position(|s| *s == wf.current_stage).unwrap_or(0);
            for (i, st) in WorkflowStage::PIPELINE.iter().enumerate() {
                let c = gtk4::Label::new(Some(&(i + 1).to_string()));
                c.add_css_class("stage-chip");
                if wf.current_stage == WorkflowStage::Completed || i < cur_idx {
                    c.add_css_class("stage-chip-done");
                } else if i == cur_idx {
                    c.add_css_class("stage-chip-active");
                }
                c.set_tooltip_text(Some(st.label()));
                chips.append(&c);
            }
            wf_card.append(&chips);
        } else {
            let nl = gtk4::Label::builder().label("No active workflow yet.").xalign(0.0).build();
            nl.add_css_class("neo-muted");
            wf_card.append(&nl);
        }
        self.inspector_box.append(&wf_card);

        let list_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        list_card.add_css_class("neo-card-subtle");
        let add_btn = make_icon_btn("list-add-symbolic", Some("+ Add Task"), "Create New Task", true);
        let oat = self.on_open_add_task.clone();
        add_btn.connect_clicked(move |_| oat(None));
        let open_btn = make_icon_btn("view-list-symbolic", Some("Full Task Queue"), "Open Task Queue Page", true);
        let nav = self.on_navigate.clone();
        open_btn.connect_clicked(move |_| nav("tasks"));
        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        bar.append(&add_btn);
        let all_tasks = self.runtime.db.list_tasks(None, None, None);
        let failed_n = all_tasks
            .iter()
            .filter(|t| matches!(t.status, TaskStatus::Failed | TaskStatus::TimedOut))
            .count();
        if failed_n > 0 {
            let rf_btn = make_icon_btn(
                "view-refresh-symbolic",
                Some(&format!("Retry ({failed_n})")),
                "Re-queue all failed and timed-out tasks to Ready",
                true,
            );
            let p_rf = self.clone();
            rf_btn.connect_clicked(move |_| {
                let n = p_rf.runtime.db.retry_all_failed_tasks();
                p_rf.runtime.sessions.notify_queue_changed();
                p_rf.runtime.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
                p_rf.rebuild_inspector();
                (p_rf.on_toast)(&format!("Re-queued {n} failed task(s) to Ready."));
            });
            bar.append(&rf_btn);
        }
        bar.append(&open_btn);
        list_card.append(&bar);

        for t in all_tasks.into_iter().take(6) {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let l = gtk4::Label::builder()
                .label(&t.title)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            let p = make_pill(
                t.status.as_str(),
                match t.status {
                    TaskStatus::Completed => "pill-verified",
                    TaskStatus::Running => "pill-running",
                    TaskStatus::Failed | TaskStatus::TimedOut => "pill-error",
                    TaskStatus::AwaitingApproval => "pill-paused",
                    _ => "pill-idle",
                },
            );
            row.append(&l);
            row.append(&p);
            list_card.append(&row);
        }
        self.inspector_box.append(&list_card);
    }

    fn build_storage_lounge_inspector(&self) {
        self.inspector_title.set_text("Storage, Equipment & Lounge");
        self.inspector_sub
            .set_text("Account slots, diagnostics export, and office status.");

        let ac_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        ac_card.add_css_class("neo-card-subtle");
        let h = gtk4::Label::builder().label("Account Slots Status").xalign(0.0).build();
        h.add_css_class("neo-section-title");
        ac_card.append(&h);

        for ap in self.runtime.db.list_auth_profiles() {
            let slot = account_slot_short_badge(&ap);
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let l = gtk4::Label::builder()
                .label(format!("[{slot}] {} • {}", ap.name, ap.compact_limit_summary()))
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            l.add_css_class("neo-mono");
            let p = make_pill(
                ap.verification_status.label(),
                if ap.verification_status.is_online() { "pill-verified" } else { "pill-unverified" },
            );
            row.append(&l);
            row.append(&p);
            ac_card.append(&row);
        }

        let btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let exp_btn = make_icon_btn("document-save-as-symbolic", Some("Export Report"), "Export Diagnostics .txt", true);
        let rt_e = self.runtime.clone();
        let pw_e = self.parent_win.clone();
        let t_e = self.on_toast.clone();
        exp_btn.connect_clicked(move |_| {
            let txt = build_diagnostics_txt_report(&rt_e);
            save_text_file_dialog(&pw_e, "Export Diagnostics (.txt)", "neo-a2a-report.txt", txt, t_e.clone());
        });
        let acct_btn = make_icon_btn("dialog-password-symbolic", Some("Accounts"), "Open Accounts Page", true);
        let nav = self.on_navigate.clone();
        acct_btn.connect_clicked(move |_| nav("accounts"));
        btns.append(&exp_btn);
        btns.append(&acct_btn);
        ac_card.append(&btns);
        self.inspector_box.append(&ac_card);
    }

    fn compute_inspector_sig(&self, target: &InteractiveTarget) -> String {
        let stats = self.runtime.db.get_task_stats();
        let gates = self.runtime.db.list_approval_gates(true).len();
        let msgs = self.runtime.db.list_a2a_messages(None, None, 20).len();
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        let upgs = self.world.borrow().metrics.unlocked_upgrades.len();
        let coins = self.world.borrow().metrics.available_coins;
        let wf_sig = self
            .runtime
            .db
            .list_workflows(1)
            .first()
            .map(|w| format!("{}:{}:{}", w.workflow_id, w.current_stage.label(), w.status))
            .unwrap_or_default();
        let profs_sig: String = self
            .runtime
            .db
            .list_agent_profiles()
            .into_iter()
            .map(|p| {
                format!(
                    "{}:{}:{}:{}:{}:{}:{}",
                    p.agent_id,
                    p.display_name,
                    p.model,
                    p.effort.as_str(),
                    p.cli_mode.as_str(),
                    p.auth_profile_id,
                    p.enabled
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        let auths_sig: String = self
            .runtime
            .db
            .list_auth_profiles()
            .into_iter()
            .map(|a| {
                format!(
                    "{}:{}:{}",
                    a.profile_id,
                    a.verification_status.as_str(),
                    a.compact_limit_summary()
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        let tasks_sig: String = self
            .runtime
            .db
            .list_tasks(None, target.agent_id(), None)
            .into_iter()
            .rev()
            .take(8)
            .map(|t| format!("{}:{}:{}:{}", t.task_id, t.status.as_str(), t.owner_agent_id, t.priority))
            .collect::<Vec<_>>()
            .join("|");
        let states: String = self
            .runtime
            .sessions
            .list_states()
            .into_iter()
            .map(|s| {
                format!(
                    "{}:{}:{}:{}:{}:{}",
                    s.agent_id,
                    s.status.as_str(),
                    s.step_count,
                    s.completed_tasks_count,
                    s.total_tokens,
                    s.current_task_id.as_deref().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        let extra = match target {
            InteractiveTarget::ServerRoom => {
                let m = &self.world.borrow().metrics;
                format!("cpu:{:.0}-ram:{:.0}-dsk:{:.0}", m.cpu_percent, m.memory_percent, m.disk_percent)
            }
            InteractiveTarget::AgentCharacter(aid) | InteractiveTarget::AgentDesk(aid) => {
                let lg = self.runtime.bus.get_logs(Some(aid), None, None).len();
                let au = self.runtime.db.list_audit_events(Some(aid), 4).len();
                format!("logs:{lg}-au:{au}")
            }
            _ => String::new(),
        };
        format!(
            "{target:?}#{proj}#u{upgs}#c{coins}#{wf_sig}#{}-{}-{}-{}#g{gates}#m{msgs}#{profs_sig}#{auths_sig}#{tasks_sig}#{states}#{extra}",
            stats.total, stats.completed, stats.running, stats.awaiting_approval
        )
    }
}
