//! Main GTK4 + Libadwaita window with left sidebar navigation, top header, bottom status bar,
//! live event bus subscriptions, and 1-second telemetry updates.

use crate::models::{APP_NAME, APP_VERSION, now_ts};
use crate::runtime::AppRuntime;
use crate::ui::agent_task_dialogs::{open_add_agent_dialog, open_add_task_dialog};
use crate::ui::composer::open_prompt_composer;
use crate::ui::crud_info_dialogs::{
    InfoTarget, open_edit_agent_dialog, open_edit_project_dialog, open_edit_task_dialog,
    open_info_dialog,
};
use crate::ui::login_dialog::open_login_account_dialog;
use crate::ui::monitor_page::{ServerRoomPage, SystemMonitorPage};
use crate::ui::office_page::OfficePage;
use crate::ui::pages_primary::{AccountsPage, AgentsPage, DashboardPage};
use crate::ui::pages_secondary::{
    AboutPage, AdminPage, LogsPage, ProjectPage, SettingsPage, TasksPage,
};
use crate::ui::project_invite_dialogs::{open_add_project_dialog, open_work_invite_dialog};
use crate::ui::shared_data_page::SharedDataPage;
use crate::ui::topbar::{ProjectSelector, build_global_search};
use crate::ui::widgets::{
    OpenAddTaskCb, OpenLoginCb, OpenWorkInviteCb, build_infinity_logo, make_icon_btn, set_icon_btn,
};
use chrono::Local;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use std::rc::Rc;
use std::time::Duration;

pub fn build_main_window(
    app: &libadwaita::Application,
    runtime: AppRuntime,
) -> libadwaita::ApplicationWindow {
    let window = libadwaita::ApplicationWindow::builder()
        .application(app)
        .title(APP_NAME)
        .default_width(1480)
        .default_height(900)
        .build();
    window.add_css_class("neo-window");

    let root_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    window.set_content(Some(&root_vbox));

    let toast_host = crate::ui::toast::ToastHost::new(
        crate::ui::toast::ToastPosition::BottomRight,
        crate::ui::toast::ToastDirection::BottomUp,
    );

    let toast_host_c = toast_host.clone();
    let on_toast: Rc<dyn Fn(&str)> = Rc::new(move |msg: &str| {
        toast_host_c.notify(msg);
    });

    // ---- Top HeaderBar ----
    let header = libadwaita::HeaderBar::new();
    header.add_css_class("neo-topbar");
    header.set_show_title(false);

    let brand = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    brand.append(&build_infinity_logo(30, 20));
    let brand_col = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let app_title = gtk4::Label::builder()
        .label(APP_NAME)
        .xalign(0.0)
        .build();
    app_title.add_css_class("neo-section-title");
    let brand_sub = gtk4::Label::builder()
        .label("AI Agent Office")
        .xalign(0.0)
        .build();
    brand_sub.add_css_class("neo-muted");
    brand_col.append(&app_title);
    brand_col.append(&brand_sub);
    brand.append(&brand_col);
    header.pack_start(&brand);

    let project_selector = ProjectSelector::new(runtime.clone(), on_toast.clone());
    header.pack_start(&project_selector.root);

    let prompt_hdr_btn = make_icon_btn(
        "document-send-symbolic",
        Some("Prompt"),
        "Open the full Prompt Composer",
        false,
    );
    prompt_hdr_btn.add_css_class("suggested-action");
    let notif_hdr_btn = make_icon_btn(
        "bell-outline-symbolic",
        Some("0"),
        "Pending human approval gates (click to review Tasks)",
        false,
    );
    let auto_perm_hdr_btn = make_icon_btn(
        "security-high-symbolic",
        Some("Auto: OFF"),
        "Toggle Auto Permission: auto-approve gates & pass full-auto CLI flags",
        false,
    );
    let settings_hdr_btn = make_icon_btn(
        "emblem-system-symbolic",
        Some("Settings"),
        "Open Settings, safety policy and persistence options",
        false,
    );
    let invite_hdr_btn = make_icon_btn(
        "mail-send-symbolic",
        Some("Invite"),
        "Invite agent(s) to project",
        false,
    );
    let add_proj_hdr_btn = make_icon_btn(
        "folder-new-symbolic",
        Some("Project"),
        "Add workspace project folder",
        false,
    );
    let add_task_hdr_btn = make_icon_btn(
        "list-add-symbolic",
        Some("New Task"),
        "Add task to agent or role position",
        false,
    );
    let add_agent_hdr_btn = make_icon_btn(
        "list-add-symbolic",
        Some("Agent"),
        "Add new AI agent (Codex, OpenCode, Gemini, Custom)",
        false,
    );
    let login_hdr_btn = make_icon_btn(
        "dialog-password-symbolic",
        Some("Accounts"),
        "Open AI Login & Account Slots (Gemini, OpenCode, Codex, Other AI)",
        false,
    );

    let more_btn = gtk4::MenuButton::builder()
        .tooltip_text("More actions: tasks, agents, projects, invites, accounts")
        .build();
    {
        let mb_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(5)
            .valign(gtk4::Align::Center)
            .build();
        let mb_ico = gtk4::Image::from_icon_name("open-menu-symbolic");
        mb_ico.set_pixel_size(15);
        mb_box.append(&mb_ico);
        mb_box.append(&gtk4::Label::new(Some("More")));
        more_btn.set_child(Some(&mb_box));
    }
    more_btn.add_css_class("neo-icon-btn");
    more_btn.add_css_class("flat");
    let more_menu = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    more_menu.set_margin_top(6);
    more_menu.set_margin_bottom(6);
    more_menu.set_margin_start(6);
    more_menu.set_margin_end(6);
    for btn in [
        &invite_hdr_btn,
        &add_proj_hdr_btn,
        &add_task_hdr_btn,
        &add_agent_hdr_btn,
        &login_hdr_btn,
    ] {
        btn.add_css_class("flat");
        btn.set_halign(gtk4::Align::Fill);
        more_menu.append(btn);
    }
    let more_popover = gtk4::Popover::new();
    more_popover.set_child(Some(&more_menu));
    more_btn.set_popover(Some(&more_popover));
    for btn in [
        &invite_hdr_btn,
        &add_proj_hdr_btn,
        &add_task_hdr_btn,
        &add_agent_hdr_btn,
        &login_hdr_btn,
    ] {
        let pop = more_popover.clone();
        btn.connect_clicked(move |_| pop.popdown());
    }

    header.pack_end(&settings_hdr_btn);
    header.pack_end(&notif_hdr_btn);
    header.pack_end(&auto_perm_hdr_btn);
    header.pack_end(&prompt_hdr_btn);
    header.pack_end(&more_btn);
    root_vbox.append(&header);

    // ---- Main Horizontal Split: Left Sidebar + Page Stack ----
    let hbox = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .hexpand(true)
        .vexpand(true)
        .build();
    toast_host.set_child(&hbox);
    root_vbox.append(toast_host.widget());

    let sidebar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .width_request(192)
        .vexpand(true)
        .build();
    sidebar.add_css_class("neo-sidebar");

    let nav_section = gtk4::Label::builder()
        .label("WORKSPACE")
        .xalign(0.0)
        .margin_top(12)
        .margin_bottom(4)
        .margin_start(20)
        .margin_end(20)
        .build();
    nav_section.add_css_class("neo-nav-section");
    sidebar.append(&nav_section);

    let nav_list = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::Single)
        .vexpand(true)
        .build();
    nav_list.add_css_class("neo-nav-list");
    let nav_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .build();

    let pages_meta = [
        ("office", "Dashboard", "view-grid-symbolic"),
        ("agents", "Agents", "system-users-symbolic"),
        ("tasks", "Tasks", "view-list-symbolic"),
        ("project", "Projects", "folder-symbolic"),
        ("shared", "Shared Data", "folder-documents-symbolic"),
        ("logs", "Logs", "utilities-terminal-symbolic"),
        ("dashboard", "Overview", "go-home-symbolic"),
        ("accounts", "Accounts", "dialog-password-symbolic"),
        ("messages", "Meeting Room", "mail-send-symbolic"),
        ("server", "Server Room", "network-server-symbolic"),
        ("monitor", "System Monitor", "utilities-system-monitor-symbolic"),
        ("settings", "Settings", "emblem-system-symbolic"),
        ("about", "About", "help-about-symbolic"),
    ];
    for (id, label, icon_name) in pages_meta {
        let row_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(10)
            .valign(gtk4::Align::Center)
            .build();
        let ico = gtk4::Image::from_icon_name(icon_name);
        ico.set_pixel_size(15);
        ico.set_valign(gtk4::Align::Center);
        let lbl = gtk4::Label::builder().label(label).xalign(0.0).build();
        row_box.append(&ico);
        row_box.append(&lbl);
        let row = gtk4::ListBoxRow::new();
        row.set_widget_name(id);
        row.set_child(Some(&row_box));
        nav_list.append(&row);
    }
    nav_scroll.set_child(Some(&nav_list));
    sidebar.append(&nav_scroll);

    let sb_footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .margin_top(8)
        .margin_bottom(10)
        .margin_start(14)
        .margin_end(14)
        .build();
    sb_footer.append(&build_infinity_logo(30, 18));
    let ver_lbl = gtk4::Label::builder()
        .label(format!("Neo A2A v{APP_VERSION}"))
        .xalign(0.0)
        .build();
    ver_lbl.add_css_class("neo-muted");
    sb_footer.append(&ver_lbl);
    sidebar.append(&sb_footer);
    hbox.append(&sidebar);

    let reduced_motion = gtk4::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations())
        || runtime.db.get_setting_or("reduced_motion", "false") == "true";
    if reduced_motion {
        window.add_css_class("neo-reduced-motion");
    }
    let stack = gtk4::Stack::builder()
        .transition_type(if reduced_motion {
            gtk4::StackTransitionType::None
        } else {
            gtk4::StackTransitionType::Crossfade
        })
        .transition_duration(if reduced_motion { 0 } else { 120 })
        .hexpand(true)
        .vexpand(true)
        .build();
    hbox.append(&stack);

    // ---- Build 8 Pages ----
    let win_c1 = window.clone();
    let rt_c1 = runtime.clone();
    let toast_c1 = on_toast.clone();
    let on_open_composer: Rc<dyn Fn()> = Rc::new(move || {
        open_prompt_composer(&win_c1, rt_c1.clone(), toast_c1.clone());
    });

    let win_l1 = window.clone();
    let rt_l1 = runtime.clone();
    let toast_l1 = on_toast.clone();
    let on_open_login: OpenLoginCb = Rc::new(move |agent_id, prof_id| {
        open_login_account_dialog(&win_l1, rt_l1.clone(), agent_id, prof_id, toast_l1.clone());
    });

    let win_a1 = window.clone();
    let rt_a1 = runtime.clone();
    let toast_a1 = on_toast.clone();
    let on_open_add_agent: Rc<dyn Fn()> = Rc::new(move || {
        open_add_agent_dialog(&win_a1, rt_a1.clone(), toast_a1.clone());
    });

    let win_t1 = window.clone();
    let rt_t1 = runtime.clone();
    let toast_t1 = on_toast.clone();
    let on_open_add_task: OpenAddTaskCb = Rc::new(move |agent_id| {
        open_add_task_dialog(&win_t1, rt_t1.clone(), agent_id, toast_t1.clone());
    });

    let win_p1 = window.clone();
    let rt_p1 = runtime.clone();
    let toast_p1 = on_toast.clone();
    let on_open_add_project: Rc<dyn Fn()> = Rc::new(move || {
        open_add_project_dialog(&win_p1, rt_p1.clone(), toast_p1.clone());
    });

    let win_i1 = window.clone();
    let rt_i1 = runtime.clone();
    let toast_i1 = on_toast.clone();
    let on_open_work_invite: OpenWorkInviteCb = Rc::new(move |proj_id, ag_id| {
        open_work_invite_dialog(&win_i1, rt_i1.clone(), proj_id, ag_id, toast_i1.clone());
    });

    let win_ea = window.clone();
    let rt_ea = runtime.clone();
    let ol_ea = on_open_login.clone();
    let toast_ea = on_toast.clone();
    let on_open_edit_agent: Rc<dyn Fn(&str)> = Rc::new(move |aid: &str| {
        open_edit_agent_dialog(&win_ea, rt_ea.clone(), aid, ol_ea.clone(), toast_ea.clone());
    });

    let win_et = window.clone();
    let rt_et = runtime.clone();
    let toast_et = on_toast.clone();
    let on_open_edit_task: Rc<dyn Fn(&str)> = Rc::new(move |tid: &str| {
        open_edit_task_dialog(&win_et, rt_et.clone(), tid, toast_et.clone());
    });

    let win_ep = window.clone();
    let rt_ep = runtime.clone();
    let toast_ep = on_toast.clone();
    let on_open_edit_project: Rc<dyn Fn(&str)> = Rc::new(move |pid: &str| {
        open_edit_project_dialog(&win_ep, rt_ep.clone(), pid, toast_ep.clone());
    });

    let win_inf = window.clone();
    let rt_inf = runtime.clone();
    let ea_inf = on_open_edit_agent.clone();
    let et_inf = on_open_edit_task.clone();
    let ep_inf = on_open_edit_project.clone();
    let ol_inf = on_open_login.clone();
    let on_open_info: Rc<dyn Fn(InfoTarget)> = Rc::new(move |target: InfoTarget| {
        let on_edit: Option<Rc<dyn Fn()>> = match &target {
            InfoTarget::Agent(id) => {
                let id_c = id.clone();
                let cb = ea_inf.clone();
                Some(Rc::new(move || cb(&id_c)))
            }
            InfoTarget::Account(id) => {
                let id_c = id.clone();
                let cb = ol_inf.clone();
                Some(Rc::new(move || cb(None, Some(&id_c))))
            }
            InfoTarget::Task(id) => {
                let id_c = id.clone();
                let cb = et_inf.clone();
                Some(Rc::new(move || cb(&id_c)))
            }
            InfoTarget::Project(id) => {
                let id_c = id.clone();
                let cb = ep_inf.clone();
                Some(Rc::new(move || cb(&id_c)))
            }
            InfoTarget::ManagerAgentA => None,
        };
        open_info_dialog(&win_inf, rt_inf.clone(), target, on_edit);
    });

    let select_nav_row = |nav: &gtk4::ListBox, target_name: &str| {
        let mut idx = 0;
        while let Some(row) = nav.row_at_index(idx) {
            if row.widget_name() == target_name {
                nav.select_row(Some(&row));
                break;
            }
            idx += 1;
        }
    };

    let stack_n1 = stack.clone();
    let nav_n1 = nav_list.clone();
    let on_navigate: Rc<dyn Fn(&str)> = {
        let s = stack_n1.clone();
        let n = nav_n1.clone();
        Rc::new(move |target: &str| {
            s.set_visible_child_name(target);
            select_nav_row(&n, target);
        })
    };

    let logs_page = LogsPage::new(runtime.clone(), window.clone(), on_toast.clone());
    let stack_c1 = stack.clone();
    let nav_c1 = nav_list.clone();
    let lp_c1 = logs_page.clone();
    let on_open_agent_logs: Rc<dyn Fn(&str)> = Rc::new(move |agent_id: &str| {
        lp_c1.select_agent(agent_id);
        stack_c1.set_visible_child_name("logs");
        select_nav_row(&nav_c1, "logs");
    });

    let on_search_logs: Rc<dyn Fn(&str)> = {
        let lp = logs_page.clone();
        let nav = on_navigate.clone();
        Rc::new(move |query: &str| {
            lp.set_search(query);
            nav("logs");
        })
    };
    let search_entry = build_global_search(
        runtime.clone(),
        on_navigate.clone(),
        on_open_info.clone(),
        on_search_logs,
    );
    search_entry.set_width_request(230);
    header.pack_start(&search_entry);

    let cmd_palette_btn = crate::ui::command_palette::build_command_palette_trigger();
    header.pack_start(&cmd_palette_btn);
    {
        let cmd_open_guard = Rc::new(std::cell::Cell::new(false));
        let cmd_cbs = crate::ui::command_palette::CommandPaletteCallbacks {
            on_navigate: on_navigate.clone(),
            on_open_composer: on_open_composer.clone(),
            on_open_add_task: on_open_add_task.clone(),
            on_open_add_agent: on_open_add_agent.clone(),
            on_open_add_project: on_open_add_project.clone(),
            on_open_work_invite: on_open_work_invite.clone(),
            on_open_login: on_open_login.clone(),
            on_open_info: on_open_info.clone(),
            on_open_agent_logs: on_open_agent_logs.clone(),
            on_toast: on_toast.clone(),
        };
        let open_palette: Rc<dyn Fn()> = {
            let w_cp = window.clone();
            let rt_cp = runtime.clone();
            let cbs_cp = cmd_cbs;
            let guard_cp = cmd_open_guard;
            Rc::new(move || {
                crate::ui::command_palette::open_command_palette(
                    &w_cp,
                    rt_cp.clone(),
                    cbs_cp.clone(),
                    guard_cp.clone(),
                );
            })
        };
        let op_btn = open_palette.clone();
        cmd_palette_btn.connect_clicked(move |_| op_btn());

        let win_key = gtk4::EventControllerKey::new();
        win_key.set_propagation_phase(gtk4::PropagationPhase::Capture);
        win_key.connect_key_pressed(move |_, key, _, mods| {
            let ctrl = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK)
                || mods.contains(gtk4::gdk::ModifierType::META_MASK);
            if ctrl && matches!(key, gtk4::gdk::Key::k | gtk4::gdk::Key::K) {
                open_palette();
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
        window.add_controller(win_key);
    }
    {
        let nav = on_navigate.clone();
        settings_hdr_btn.connect_clicked(move |_| nav("settings"));
    }

    let stack_t1 = stack.clone();
    let nav_t1 = nav_list.clone();
    let on_open_tasks: Rc<dyn Fn()> = Rc::new(move || {
        stack_t1.set_visible_child_name("tasks");
        select_nav_row(&nav_t1, "tasks");
    });

    let office_page = OfficePage::new(
        runtime.clone(),
        window.clone(),
        on_navigate,
        on_open_agent_logs.clone(),
        on_open_login.clone(),
        on_open_add_agent.clone(),
        on_open_add_task.clone(),
        on_open_edit_agent.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let monitor_page = SystemMonitorPage::new(runtime.clone(), on_toast.clone());
    let server_page = ServerRoomPage::new(runtime.clone(), on_toast.clone());

    let dashboard_page = DashboardPage::new(
        runtime.clone(),
        &window,
        on_open_agent_logs.clone(),
        on_open_composer.clone(),
        on_open_login.clone(),
        on_open_add_agent.clone(),
        on_open_add_task.clone(),
        on_open_add_project.clone(),
        on_open_work_invite.clone(),
        on_open_edit_agent.clone(),
        on_open_edit_task.clone(),
        on_open_edit_project.clone(),
        on_open_info.clone(),
        on_open_tasks.clone(),
        on_toast.clone(),
    );
    let agents_page = AgentsPage::new(
        runtime.clone(),
        on_open_agent_logs.clone(),
        on_open_login.clone(),
        on_open_add_agent.clone(),
        on_open_edit_agent.clone(),
        on_open_add_task.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let accounts_page = AccountsPage::new(
        runtime.clone(),
        window.clone(),
        on_open_login.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let admin_page = AdminPage::new(
        runtime.clone(),
        window.clone(),
        on_open_login.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let tasks_page = TasksPage::new(
        runtime.clone(),
        on_open_composer.clone(),
        on_open_add_task.clone(),
        on_open_edit_task.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let project_page = ProjectPage::new(
        runtime.clone(),
        window.clone(),
        on_open_add_project.clone(),
        on_open_edit_project.clone(),
        on_open_work_invite.clone(),
        on_open_info.clone(),
        on_toast.clone(),
    );
    let settings_page = SettingsPage::new(runtime.clone(), on_toast.clone());
    let shared_page = SharedDataPage::new(runtime.clone(), on_toast.clone());
    let about_page = AboutPage::new(runtime.clone(), window.clone(), on_toast.clone());

    stack.add_named(&office_page.root, Some("office"));
    stack.add_named(&dashboard_page.root, Some("dashboard"));
    stack.add_named(&agents_page.root, Some("agents"));
    stack.add_named(&accounts_page.root, Some("accounts"));
    stack.add_named(&tasks_page.root, Some("tasks"));
    stack.add_named(&admin_page.root, Some("messages"));
    stack.add_named(&server_page.root, Some("server"));
    stack.add_named(&project_page.root, Some("project"));
    stack.add_named(&shared_page.root, Some("shared"));
    stack.add_named(&monitor_page.root, Some("monitor"));
    stack.add_named(&logs_page.root, Some("logs"));
    stack.add_named(&settings_page.root, Some("settings"));
    stack.add_named(&about_page.root, Some("about"));

    let oc_hdr = on_open_composer.clone();
    prompt_hdr_btn.connect_clicked(move |_| oc_hdr());
    let ol_hdr = on_open_login;
    login_hdr_btn.connect_clicked(move |_| ol_hdr(Some("architect"), None));
    let oa_hdr = on_open_add_agent;
    add_agent_hdr_btn.connect_clicked(move |_| oa_hdr());
    let ot_hdr = on_open_add_task;
    add_task_hdr_btn.connect_clicked(move |_| ot_hdr(None));
    let op_hdr = on_open_add_project;
    add_proj_hdr_btn.connect_clicked(move |_| op_hdr());
    let ot_notif = on_open_tasks;
    notif_hdr_btn.connect_clicked(move |_| ot_notif());
    let oi_hdr = on_open_work_invite;
    invite_hdr_btn.connect_clicked(move |_| oi_hdr(None, None));
    let rt_ap = runtime.clone();
    let toast_ap = on_toast.clone();
    auto_perm_hdr_btn.connect_clicked(move |_| {
        let next = !rt_ap.db.is_auto_permission();
        if let Err(e) = rt_ap.db.set_auto_permission(next) {
            toast_ap(&format!("Failed toggling Auto Permission: {e}"));
            return;
        }
        let approved = if next {
            let n = rt_ap.db.auto_approve_pending_gates();
            rt_ap.sessions.notify_queue_changed();
            n
        } else {
            0
        };
        let _ = rt_ap.db.checkpoint_and_sync_db();
        rt_ap.bus.publish(crate::events::AppEvent::SettingsChanged);
        rt_ap.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
        rt_ap.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
        if next {
            toast_ap(&format!(
                "Auto Permission ON ✓ (CLI auto flags active; auto-approved {approved} pending gate(s))."
            ));
        } else {
            toast_ap("Auto Permission OFF (manual approval gates restored).");
        }
    });

    let stack_nav = stack.clone();
    let dp_nav = dashboard_page.clone();
    let ag_nav = agents_page.clone();
    let ac_nav = accounts_page.clone();
    let tk_nav = tasks_page.clone();
    let pr_nav = project_page.clone();
    let sd_nav = shared_page.clone();
    let lg_nav = logs_page.clone();
    let st_nav = settings_page.clone();
    let ad_nav = admin_page.clone();
    let ab_nav = about_page.clone();
    let of_nav = office_page.clone();
    let mon_nav = monitor_page.clone();
    let srv_nav = server_page.clone();
    let rt_nav = runtime.clone();
    nav_list.connect_row_selected(move |_, row_opt| {
        if let Some(row) = row_opt {
            let name = row.widget_name();
            match name.as_str() {
                "office" => of_nav.sync_from_backend(None),
                "dashboard" => dp_nav.refresh_all(),
                "agents" => ag_nav.rebuild(),
                "accounts" => ac_nav.rebuild(),
                "tasks" => tk_nav.rebuild(),
                "project" => pr_nav.rebuild(),
                "shared" => sd_nav.refresh(),
                "logs" => lg_nav.rebuild(),
                "settings" => st_nav.refresh(),
                "messages" => ad_nav.rebuild(),
                "about" => ab_nav.refresh(),
                "server" => srv_nav.refresh(),
                "monitor" => {
                    let pids = rt_nav.sessions.active_pids();
                    let proj = rt_nav.db.get_setting_or("project_path", ".");
                    let snap = rt_nav.metrics.lock().unwrap().sample(&pids, &proj);
                    mon_nav.update(&snap);
                }
                _ => {}
            }
            stack_nav.set_visible_child_name(&name);
        }
    });
    if let Some(first) = nav_list.row_at_index(0) {
        nav_list.select_row(Some(&first));
    }

    // ---- Bottom Status Bar ----
    let statusbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    statusbar.add_css_class("neo-statusbar");
    let sb_conn_lbl = gtk4::Label::builder().label("Accounts: checking...").xalign(0.0).build();
    let sb_project_lbl = gtk4::Label::builder()
        .label("Project: —")
        .xalign(0.0)
        .ellipsize(gtk4::pango::EllipsizeMode::Middle)
        .max_width_chars(30)
        .build();
    sb_project_lbl.add_css_class("neo-muted");
    let sb_tasks_lbl = gtk4::Label::builder().label("Total Tasks: 0").hexpand(true).xalign(0.5).build();
    let sb_clock_lbl = gtk4::Label::builder().label("").xalign(1.0).build();
    sb_clock_lbl.add_css_class("neo-mono");
    statusbar.append(&sb_conn_lbl);
    statusbar.append(&sb_project_lbl);
    statusbar.append(&sb_tasks_lbl);
    statusbar.append(&sb_clock_lbl);
    root_vbox.append(&statusbar);

    let last_sys_summary: Rc<std::cell::RefCell<String>> =
        Rc::new(std::cell::RefCell::new("Sys: Ready".into()));

    let update_statusbar = {
        let rt = runtime.clone();
        let conn_l = sb_conn_lbl.clone();
        let project_l = sb_project_lbl.clone();
        let tasks_l = sb_tasks_lbl.clone();
        let clk_l = sb_clock_lbl.clone();
        let lh_btn = login_hdr_btn.clone();
        let nh_btn = notif_hdr_btn.clone();
        let ap_btn = auto_perm_hdr_btn.clone();
        let ps = project_selector.clone();
        let sys_l = last_sys_summary.clone();
        Rc::new(move || {
            let auths = rt.db.list_auth_profiles();
            let online = auths
                .iter()
                .filter(|a| a.verification_status.is_online())
                .count();
            if online > 0 {
                set_icon_btn(
                    &lh_btn,
                    "dialog-password-symbolic",
                    Some(&format!("Accounts ({online}/{})", auths.len())),
                    "Manage & login accounts (Gemini, OpenCode, Codex, Other AI)",
                );
            } else {
                set_icon_btn(
                    &lh_btn,
                    "dialog-password-symbolic",
                    Some("Login"),
                    "Sign in to AI provider accounts",
                );
            }
            let proj = rt.db.get_setting_or("project_path", ".");
            let proj_name = std::path::Path::new(&proj)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&proj);
            let proj_txt = format!("Project: {proj_name}");
            if project_l.text() != proj_txt {
                project_l.set_text(&proj_txt);
            }
            project_l.set_tooltip_text(Some(&proj));
            ps.refresh();
            let pending_gates = rt.db.list_approval_gates(true).len();
            set_icon_btn(
                &nh_btn,
                "bell-outline-symbolic",
                Some(&pending_gates.to_string()),
                "Pending human approval gates",
            );
            let auto_perm = rt.db.is_auto_permission();
            if auto_perm {
                set_icon_btn(
                    &ap_btn,
                    "security-high-symbolic",
                    Some("Auto: ON"),
                    "Auto Permission ON (click to disable)",
                );
                if !ap_btn.has_css_class("pill-verified") {
                    ap_btn.add_css_class("pill-verified");
                }
            } else {
                set_icon_btn(
                    &ap_btn,
                    "security-medium-symbolic",
                    Some("Auto: OFF"),
                    "Auto Permission OFF (click to enable)",
                );
                if ap_btn.has_css_class("pill-verified") {
                    ap_btn.remove_css_class("pill-verified");
                }
            }
            let cli_ver = {
                let c = rt.cli_info.lock().unwrap();
                if c.installed && !c.version.is_empty() {
                    format!(" • agy {}", c.version)
                } else {
                    String::new()
                }
            };
            let prefix = if online > 0 {
                format!("{online}/{} Online", auths.len())
            } else {
                format!("0/{} Offline", auths.len())
            };
            let conn_str = format!("{prefix}{cli_ver}");
            if conn_l.text() != conn_str {
                conn_l.set_text(&conn_str);
            }
            let st = rt.db.get_task_stats();
            let states = rt.sessions.list_states();
            let active_agents = states
                .iter()
                .filter(|s| s.status != crate::models::AgentStatus::Stopped)
                .count();
            let err_agents = states
                .iter()
                .filter(|s| {
                    matches!(
                        s.status,
                        crate::models::AgentStatus::Error | crate::models::AgentStatus::AuthError
                    )
                })
                .count();
            let queued = st
                .total
                .saturating_sub(st.running + st.completed + st.failed + st.cancelled);
            let errors = st.failed + err_agents;
            let (_, _, _, tot_tok) = rt.sessions.team_token_totals();
            let lv = rt.progression.level_info();
            let sys_txt = sys_l.borrow().clone();
            let tasks_str = format!(
                "Agents {}/{}  •  Q {} (Run {})  •  Done {}  •  Err {}  •  {}  •  {} tok  •  Lv.{}",
                active_agents,
                states.len(),
                queued,
                st.running,
                st.completed,
                errors,
                sys_txt,
                crate::models::format_token_count(tot_tok),
                lv.level
            );
            if tasks_l.text() != tasks_str {
                tasks_l.set_text(&tasks_str);
            }
            let clk_str = Local::now().format("%H:%M:%S").to_string();
            if clk_l.text() != clk_str {
                clk_l.set_text(&clk_str);
            }
        })
    };
    update_statusbar();

    // ---- Live EventBus -> GTK Main Loop ----
    let rx = runtime.bus.subscribe();
    let rt_ev = runtime.clone();
    let stack_ev = stack.clone();
    let win_ev_rm = window.clone();
    let of_ev = office_page.clone();
    let dp_ev = dashboard_page.clone();
    let ag_ev = agents_page.clone();
    let ac_ev = accounts_page.clone();
    let ad_ev = admin_page;
    let tk_ev = tasks_page.clone();
    let pr_ev = project_page.clone();
    let lg_ev = logs_page.clone();
    let sd_ev = shared_page.clone();
    let ps_ev = project_selector.clone();
    let st_ev = settings_page.clone();
    let ab_ev = about_page.clone();
    let sr_ev = server_page;
    let mon_ev = monitor_page.clone();
    let sb_ev = update_statusbar.clone();
    let toast_ev = on_toast.clone();

    let refresh_mon_if_visible = {
        let s_m = stack_ev.clone();
        let m_m = mon_ev.clone();
        let r_m = rt_ev.clone();
        move || {
            if s_m.visible_child_name().as_deref() == Some("monitor") {
                let pids = r_m.sessions.active_pids();
                let proj = r_m.db.get_setting_or("project_path", ".");
                let snap = r_m.metrics.lock().unwrap().sample(&pids, &proj);
                m_m.update(&snap);
            }
        }
    };

    gtk4::glib::spawn_future_local(async move {
        use crate::events::AppEvent;
        while let Ok(ev) = rx.recv().await {
            match ev {
                AppEvent::LogAdded(_) | AppEvent::LogsCleared => {
                    dp_ev.refresh_logs();
                    if stack_ev.visible_child_name().as_deref() == Some("logs") {
                        lg_ev.rebuild();
                    }
                    of_ev.refresh_ticker();
                    of_ev.rebuild_inspector_if_needed(false);
                }
                AppEvent::AgentStateChanged(_) => {
                    dp_ev.refresh_hero_and_cards();
                    of_ev.sync_from_backend(None);
                    ag_ev.rebuild();
                    ad_ev.rebuild();
                    tk_ev.rebuild();
                    sr_ev.refresh();
                    lg_ev.sync_agent_filter();
                    refresh_mon_if_visible();
                    sb_ev();
                }
                AppEvent::AuthProfileUpdated(_) => {
                    dp_ev.refresh_hero_and_cards();
                    of_ev.sync_from_backend(None);
                    ac_ev.rebuild();
                    ag_ev.rebuild();
                    ad_ev.rebuild();
                    ab_ev.refresh();
                    sr_ev.refresh();
                    refresh_mon_if_visible();
                    sb_ev();
                }
                AppEvent::TaskUpdated(_)
                | AppEvent::WorkflowUpdated(_)
                | AppEvent::ApprovalGateChanged => {
                    dp_ev.refresh_hero_and_cards();
                    dp_ev.refresh_workspace_and_queue();
                    of_ev.sync_from_backend(None);
                    ad_ev.rebuild();
                    tk_ev.rebuild();
                    sr_ev.refresh();
                    refresh_mon_if_visible();
                    sb_ev();
                }
                AppEvent::A2AMessageRecorded => {
                    dp_ev.refresh_messages();
                    of_ev.sync_from_backend(None);
                    ad_ev.rebuild();
                    tk_ev.rebuild();
                }
                AppEvent::WorkspaceChanged | AppEvent::WorkInvitesChanged => {
                    dp_ev.refresh_hero_and_cards();
                    dp_ev.refresh_workspace_and_queue();
                    of_ev.sync_from_backend(None);
                    pr_ev.rebuild();
                    ps_ev.refresh();
                    sd_ev.refresh();
                    ad_ev.rebuild();
                    tk_ev.rebuild();
                    sr_ev.refresh();
                    refresh_mon_if_visible();
                    sb_ev();
                }
                AppEvent::CliInfoUpdated | AppEvent::ModelsUpdated => {
                    dp_ev.refresh_hero_and_cards();
                    of_ev.sync_from_backend(None);
                    ac_ev.rebuild();
                    ag_ev.rebuild();
                    ad_ev.rebuild();
                    ab_ev.refresh();
                    sr_ev.refresh();
                }
                AppEvent::SettingsChanged => {
                    let rm = gtk4::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations())
                        || rt_ev.db.get_setting_or("reduced_motion", "false") == "true";
                    stack_ev.set_transition_duration(if rm { 0 } else { 120 });
                    if rm {
                        win_ev_rm.add_css_class("neo-reduced-motion");
                    } else {
                        win_ev_rm.remove_css_class("neo-reduced-motion");
                    }
                    dp_ev.refresh_hero_and_cards();
                    dp_ev.refresh_workspace_and_queue();
                    of_ev.sync_from_backend(None);
                    ag_ev.rebuild();
                    ps_ev.refresh();
                    sd_ev.refresh();
                    ad_ev.rebuild();
                    tk_ev.rebuild();
                    st_ev.refresh();
                    ab_ev.refresh();
                    sr_ev.refresh();
                    refresh_mon_if_visible();
                    sb_ev();
                }
                AppEvent::SystemAlert { message, .. } => {
                    toast_ev(&message);
                    dp_ev.refresh_hero_and_cards();
                    of_ev.sync_from_backend(None);
                }
            }
        }
    });

    // ---- ~30 FPS Isometric Office Animation Loop (active only when Office HQ visible) ----
    let of_anim = office_page.clone();
    let stack_anim = stack.clone();
    gtk4::glib::timeout_add_local(Duration::from_millis(33), move || {
        if stack_anim.visible_child_name().as_deref() == Some("office") {
            of_anim.tick_frame(0.033);
        }
        gtk4::glib::ControlFlow::Continue
    });

    // ---- 1s Telemetry & Elapsed Runtime Timer ----
    let rt_tm = runtime.clone();
    let stack_tm = stack;
    let dp_tm = dashboard_page;
    let of_tm = office_page;
    let mon_tm = monitor_page;
    let sb_tm = update_statusbar;
    let sys_tm = last_sys_summary;
    gtk4::glib::timeout_add_local(Duration::from_secs(1), move || {
        let _ = now_ts();
        let pids = rt_tm.sessions.active_pids();
        let proj = rt_tm.db.get_setting_or("project_path", ".");
        let snap = rt_tm.metrics.lock().unwrap().sample(&pids, &proj);
        if snap.available {
            *sys_tm.borrow_mut() =
                format!("CPU {:.0}% RAM {:.0}%", snap.cpu_percent, snap.memory_percent);
        }
        let vis = stack_tm.visible_child_name();
        of_tm.sync_from_backend(Some(&snap));
        if vis.as_deref() == Some("dashboard") {
            dp_tm.update_metrics(&snap);
            dp_tm.refresh_hero_and_cards();
        }
        if vis.as_deref() == Some("monitor") {
            mon_tm.update(&snap);
        } else {
            mon_tm.record_sample(&snap);
        }
        sb_tm();
        gtk4::glib::ControlFlow::Continue
    });

    window
}
