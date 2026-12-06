//! Secondary UI pages: Task Queue, Project Workspace, Live Logs, Settings, and About.

use crate::models::{
    A2AMessage, APP_ID, APP_NAME, APP_VERSION, AgentRole, AuthVerificationStatus, LogEntry,
    TaskStatus, WorkInviteStatus, WorkflowStage, account_slot_short_badge, format_token_count,
    now_ts,
};
use crate::runtime::AppRuntime;
use crate::ui::crud_info_dialogs::InfoTarget;
use crate::ui::pages_primary::format_log_line;
use crate::ui::prompt_viewer::build_prompt_section;
use crate::ui::widgets::{
    OpenAddTaskCb, OpenLoginCb, OpenWorkInviteCb, build_a2a_exchange_card, build_a2a_report_txt,
    build_diagnostics_txt_report, build_infinity_logo, clear_box, make_icon_btn, make_pill,
    make_toggle_icon_btn, rebuild_account_login_strip, save_text_file_dialog, set_icon_btn,
    status_pill_class,
};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ============================================================================
// 4. TASK QUEUE & WORKFLOW PIPELINE PAGE
// ============================================================================

#[derive(Clone)]
pub struct TasksPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    pipeline_box: gtk4::Box,
    gates_box: gtk4::Box,
    tasks_box: gtk4::Box,
    msgs_box: gtk4::Box,
    search_entry: gtk4::SearchEntry,
    filter_dd: gtk4::DropDown,
    retry_failed_btn: gtk4::Button,
    on_open_edit_task: Rc<dyn Fn(&str)>,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl TasksPage {
    pub fn new(
        runtime: AppRuntime,
        on_open_composer: Rc<dyn Fn()>,
        on_open_add_task: OpenAddTaskCb,
        on_open_edit_task: Rc<dyn Fn(&str)>,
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

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let hdr = gtk4::Label::builder()
            .label("Tasks & Approval Gates")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");
        let add_task_btn = make_icon_btn("list-add-symbolic", Some("Task"), "Add New Task", false);
        add_task_btn.connect_clicked(move |_| on_open_add_task(None));
        let retry_failed_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Retry Failed"),
            "Re-queue all failed or timed-out tasks to Ready",
            false,
        );
        {
            let rt_rf = runtime.clone();
            let t_rf = on_toast.clone();
            retry_failed_btn.connect_clicked(move |_| {
                let n = rt_rf.db.retry_all_failed_tasks();
                rt_rf.sessions.notify_queue_changed();
                rt_rf.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
                if n > 0 {
                    t_rf(&format!("Re-queued {n} failed/timed-out task(s) to Ready."));
                } else {
                    t_rf("No failed or timed-out tasks to retry.");
                }
            });
        }
        let auto_appr_btn = make_icon_btn(
            "object-select-symbolic",
            Some("Auto-Approve"),
            "Auto-Approve All Pending Human Approval Gates",
            false,
        );
        let rt_aa = runtime.clone();
        let t_aa = on_toast.clone();
        auto_appr_btn.connect_clicked(move |_| {
            let n = rt_aa.db.auto_approve_pending_gates();
            rt_aa.sessions.notify_queue_changed();
            rt_aa.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
            rt_aa.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
            t_aa(&format!("Auto-approved {n} pending task gate(s)."));
        });
        let new_btn = make_icon_btn("document-send-symbolic", Some("Compose"), "Open Prompt Composer", false);
        new_btn.add_css_class("suggested-action");
        new_btn.connect_clicked(move |_| on_open_composer());
        hdr_row.append(&hdr);
        hdr_row.append(&retry_failed_btn);
        hdr_row.append(&auto_appr_btn);
        hdr_row.append(&add_task_btn);
        hdr_row.append(&new_btn);
        outer.append(&hdr_row);

        let wf_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        wf_card.add_css_class("neo-card");
        let wf_hdr = gtk4::Label::builder().label("Latest 8-Stage A2A Pipeline").xalign(0.0).build();
        wf_hdr.add_css_class("neo-section-title");
        wf_card.append(&wf_hdr);
        let pipeline_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        wf_card.append(&pipeline_box);
        outer.append(&wf_card);

        let gates_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        gates_card.add_css_class("neo-card");
        let g_hdr = gtk4::Label::builder().label("Pending Human Approval Gates").xalign(0.0).build();
        g_hdr.add_css_class("neo-section-title");
        gates_card.append(&g_hdr);
        let gates_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        gates_card.append(&gates_box);
        outer.append(&gates_card);

        let tq_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        tq_card.add_css_class("neo-card");
        let t_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let t_hdr = gtk4::Label::builder()
            .label("Persistent Task Queue (SQLite WAL)")
            .xalign(0.0)
            .hexpand(true)
            .build();
        t_hdr.add_css_class("neo-section-title");
        let search_entry = gtk4::SearchEntry::builder()
            .placeholder_text("Filter tasks by ID, title, or agent...")
            .width_chars(24)
            .build();
        let filter_dd = gtk4::DropDown::from_strings(&[
            "All Statuses",
            "Running",
            "Ready",
            "Pending / Blocked",
            "Awaiting Approval",
            "Completed",
            "Failed / Timed Out",
            "Cancelled",
        ]);
        t_hdr_row.append(&t_hdr);
        t_hdr_row.append(&search_entry);
        t_hdr_row.append(&filter_dd);
        tq_card.append(&t_hdr_row);
        let tasks_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        tq_card.append(&tasks_box);
        outer.append(&tq_card);

        let msg_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        msg_card.add_css_class("neo-card");
        let m_hdr = gtk4::Label::builder().label("Shared A2A Agent Handoff Messages").xalign(0.0).build();
        m_hdr.add_css_class("neo-section-title");
        msg_card.append(&m_hdr);
        let msgs_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        msg_card.append(&msgs_box);
        outer.append(&msg_card);

        let page = Self {
            root,
            runtime,
            pipeline_box,
            gates_box,
            tasks_box,
            msgs_box,
            search_entry: search_entry.clone(),
            filter_dd: filter_dd.clone(),
            retry_failed_btn,
            on_open_edit_task,
            on_open_info,
            on_toast,
        };
        {
            let p_s = page.clone();
            search_entry.connect_search_changed(move |_| p_s.rebuild_tasks_only());
            let p_f = page.clone();
            filter_dd.connect_selected_notify(move |_| p_f.rebuild_tasks_only());
        }
        page.rebuild();
        page
    }

    pub fn rebuild(&self) {
        // 1. Pipeline
        clear_box(&self.pipeline_box);
        let workflows = self.runtime.db.list_workflows(5);
        if let Some(wf) = workflows.first() {
            let meta = gtk4::Label::builder()
                .label(format!(
                    "{} ({})  •  Status: {}  •  Fix Cycles: {}/{}",
                    wf.title, wf.workflow_id, wf.status, wf.fix_cycle, wf.max_fix_cycles
                ))
                .xalign(0.0)
                .wrap(true)
                .build();
            self.pipeline_box.append(&meta);

            let chips = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let cur_idx = WorkflowStage::PIPELINE
                .iter()
                .position(|s| *s == wf.current_stage)
                .unwrap_or(if wf.current_stage == WorkflowStage::Completed { 8 } else { 0 });
            for (i, st) in WorkflowStage::PIPELINE.iter().enumerate() {
                let chip = gtk4::Label::new(Some(st.label()));
                chip.add_css_class("stage-chip");
                if wf.current_stage == WorkflowStage::Completed || i < cur_idx {
                    chip.add_css_class("stage-chip-done");
                } else if i == cur_idx {
                    chip.add_css_class("stage-chip-active");
                }
                chips.append(&chip);
            }
            self.pipeline_box.append(&chips);

            if !wf.final_report.is_empty() {
                let rep_tv = gtk4::TextView::builder()
                    .editable(false)
                    .wrap_mode(gtk4::WrapMode::WordChar)
                    .build();
                rep_tv.add_css_class("neo-terminal");
                rep_tv.buffer().set_text(&wf.final_report);
                let sc = gtk4::ScrolledWindow::builder().min_content_height(120).max_content_height(180).build();
                sc.set_child(Some(&rep_tv));
                self.pipeline_box.append(&sc);
            }
        } else {
            let lbl = gtk4::Label::builder()
                .label("No multi-agent workflow started yet. Use Prompt Composer to launch one.")
                .xalign(0.0)
                .build();
            lbl.add_css_class("neo-muted");
            self.pipeline_box.append(&lbl);
        }

        // 2. Approval Gates
        clear_box(&self.gates_box);
        let gates = self.runtime.db.list_approval_gates(true);
        if gates.is_empty() {
            let lbl = gtk4::Label::builder().label("No pending approval gates.").xalign(0.0).build();
            lbl.add_css_class("neo-muted");
            self.gates_box.append(&lbl);
        } else {
            for gate in gates {
                let gbox = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
                gbox.add_css_class("neo-banner-warn");
                let title = gtk4::Label::builder().label(&gate.title).xalign(0.0).build();
                title.add_css_class("neo-section-title");
                let desc = gtk4::Label::builder().label(&gate.description).xalign(0.0).wrap(true).build();
                gbox.append(&title);
                gbox.append(&desc);

                if !gate.diff_preview.is_empty() {
                    let dtv = gtk4::TextView::builder().editable(false).wrap_mode(gtk4::WrapMode::None).build();
                    dtv.add_css_class("neo-terminal");
                    dtv.buffer().set_text(&gate.diff_preview);
                    let dsc = gtk4::ScrolledWindow::builder().min_content_height(110).max_content_height(180).build();
                    dsc.set_child(Some(&dtv));
                    gbox.append(&dsc);
                }

                let btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let app_btn = make_icon_btn("object-select-symbolic", Some("Approve"), "Approve Gate", true);
                app_btn.add_css_class("suggested-action");
                let rej_btn = make_icon_btn("process-stop-symbolic", Some("Reject"), "Reject Gate", true);
                rej_btn.add_css_class("destructive-action");

                let orch1 = self.runtime.orchestrator.clone();
                let gid1 = gate.gate_id.clone();
                let t1 = self.on_toast.clone();
                app_btn.connect_clicked(move |_| {
                    let (_, msg) = orch1.decide_approval_gate(&gid1, true, "Approved by user");
                    t1(&msg);
                });

                let orch2 = self.runtime.orchestrator.clone();
                let gid2 = gate.gate_id.clone();
                let t2 = self.on_toast.clone();
                rej_btn.connect_clicked(move |_| {
                    let (_, msg) = orch2.decide_approval_gate(&gid2, false, "Rejected by user");
                    t2(&msg);
                });

                btn_row.append(&app_btn);
                btn_row.append(&rej_btn);
                gbox.append(&btn_row);
                self.gates_box.append(&gbox);
            }
        }

        // 3. Task Queue (delegated so live search/filter never rebuilds pipeline or gates)
        self.rebuild_tasks_only();

        // 4. Structured A2A Messages
        clear_box(&self.msgs_box);
        let msgs = self.runtime.db.list_a2a_messages(None, None, 30);
        if msgs.is_empty() {
            let lbl = gtk4::Label::builder().label("No A2A messages recorded yet.").xalign(0.0).build();
            lbl.add_css_class("neo-muted");
            self.msgs_box.append(&lbl);
        } else {
            let agents = self.runtime.db.list_agent_profiles();
            let auths = self.runtime.db.list_auth_profiles();
            for (i, m) in msgs.into_iter().rev().take(20).enumerate() {
                self.msgs_box.append(&build_a2a_exchange_card(
                    &m,
                    &agents,
                    &auths,
                    i == 0,
                    None,
                ));
            }
        }
    }

    pub fn rebuild_tasks_only(&self) {
        clear_box(&self.tasks_box);
        let all_tasks = self.runtime.db.list_tasks(None, None, None);
        let failed_cnt = all_tasks
            .iter()
            .filter(|t| matches!(t.status, TaskStatus::Failed | TaskStatus::TimedOut))
            .count();
        self.retry_failed_btn.set_sensitive(failed_cnt > 0);
        let rf_lbl = if failed_cnt > 0 {
            format!("Retry Failed ({failed_cnt})")
        } else {
            "Retry Failed".to_string()
        };
        crate::ui::widgets::set_icon_btn(
            &self.retry_failed_btn,
            "view-refresh-symbolic",
            Some(&rf_lbl),
            "Re-queue all failed or timed-out tasks to Ready",
        );

        let query = self.search_entry.text().trim().to_lowercase();
        let status_idx = self.filter_dd.selected();
        let tasks: Vec<_> = all_tasks
            .into_iter()
            .filter(|t| {
                let status_ok = match status_idx {
                    1 => t.status == TaskStatus::Running,
                    2 => t.status == TaskStatus::Ready,
                    3 => matches!(t.status, TaskStatus::Pending | TaskStatus::Blocked),
                    4 => t.status == TaskStatus::AwaitingApproval,
                    5 => t.status == TaskStatus::Completed,
                    6 => matches!(t.status, TaskStatus::Failed | TaskStatus::TimedOut),
                    7 => t.status == TaskStatus::Cancelled,
                    _ => true,
                };
                if !status_ok {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                t.task_id.to_lowercase().contains(&query)
                    || t.title.to_lowercase().contains(&query)
                    || t.owner_agent_id.to_lowercase().contains(&query)
                    || t.target_role.as_str().to_lowercase().contains(&query)
            })
            .collect();

        let agents_list = self.runtime.db.list_agent_profiles();
        let mut target_opts: Vec<(String, AgentRole, String)> = agents_list
            .iter()
            .map(|a| {
                (
                    a.agent_id.clone(),
                    a.role,
                    format!("#{} {}", a.position, a.display_name),
                )
            })
            .collect();
        for role in [
            AgentRole::Architect,
            AgentRole::Developer,
            AgentRole::Tester,
            AgentRole::Reviewer,
        ] {
            target_opts.push((
                String::new(),
                role,
                format!("Role Position: {}", role.short_name()),
            ));
        }
        let target_labels: Vec<&str> = target_opts.iter().map(|t| t.2.as_str()).collect();
        let project_shared = self
            .runtime
            .db
            .get_setting_or("shared_instructions", "");

        if tasks.is_empty() {
            let msg = if query.is_empty() && status_idx == 0 {
                "No tasks queued yet."
            } else {
                "No tasks match the active filter/search."
            };
            let lbl = gtk4::Label::builder().label(msg).xalign(0.0).build();
            lbl.add_css_class("neo-muted");
            self.tasks_box.append(&lbl);
            return;
        }

        for t in tasks.into_iter().take(60) {
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            row.add_css_class("neo-card-subtle");
            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let title = gtk4::Label::builder()
                .label(format!("{}  •  {}", t.task_id, t.title))
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .build();
            title.add_css_class("neo-section-title");

            let cls = match t.status {
                TaskStatus::Completed => "pill-verified",
                TaskStatus::Running => "pill-running",
                TaskStatus::Failed | TaskStatus::TimedOut => "pill-error",
                TaskStatus::AwaitingApproval => "pill-paused",
                _ => "pill-idle",
            };
            let badge = make_pill(t.status.as_str(), cls);
            top.append(&title);
            top.append(&badge);

            if matches!(
                t.status,
                TaskStatus::Pending | TaskStatus::Blocked | TaskStatus::Ready | TaskStatus::AwaitingApproval
            ) {
                let boost_btn = make_icon_btn("go-up-symbolic", Some("Top"), "Promote Priority", true);
                let rt_b = self.runtime.clone();
                let tid_b = t.task_id.clone();
                let owner_b = t.owner_agent_id.clone();
                let role_b = t.target_role;
                let new_prio = (t.priority + 25).max(100);
                let toast_b = self.on_toast.clone();
                boost_btn.connect_clicked(move |_| {
                    rt_b.db.reassign_task(&tid_b, &owner_b, role_b, new_prio);
                    rt_b.sessions.notify_queue_changed();
                    rt_b.bus.publish(crate::events::AppEvent::TaskUpdated(tid_b.clone()));
                    toast_b(&format!("Promoted task {tid_b} priority to {new_prio}."));
                });
                top.append(&boost_btn);

                let assign_dd = gtk4::DropDown::from_strings(&target_labels);
                if let Some(cur_idx) = target_opts.iter().position(|(aid, role, _)| {
                    if t.owner_agent_id.is_empty() {
                        aid.is_empty() && *role == t.target_role
                    } else {
                        aid == &t.owner_agent_id
                    }
                }) {
                    assign_dd.set_selected(cur_idx as u32);
                }
                let move_btn = make_icon_btn("object-select-symbolic", Some("Move"), "Reassign Task", true);
                let rt_m = self.runtime.clone();
                let tid_m = t.task_id.clone();
                let prio_m = t.priority;
                let topts_c = target_opts.clone();
                let dd_c = assign_dd.clone();
                let toast_m = self.on_toast.clone();
                move_btn.connect_clicked(move |_| {
                    if let Some((aid, role, label)) = topts_c.get(dd_c.selected() as usize) {
                        rt_m.db.reassign_task(&tid_m, aid, *role, prio_m);
                        rt_m.sessions.notify_queue_changed();
                        rt_m.bus.publish(crate::events::AppEvent::TaskUpdated(tid_m.clone()));
                        toast_m(&format!("Moved {tid_m} -> {label}"));
                    }
                });
                top.append(&assign_dd);
                top.append(&move_btn);
            }

            if !t.status.is_terminal() {
                let cancel_btn = make_icon_btn("process-stop-symbolic", None, "Cancel Task", true);
                let sess = self.runtime.sessions.clone();
                let tid = t.task_id.clone();
                let toast_c = self.on_toast.clone();
                cancel_btn.connect_clicked(move |_| {
                    sess.cancel_task(&tid);
                    toast_c(&format!("Cancelled task {tid}."));
                });
                top.append(&cancel_btn);
            } else if matches!(t.status, TaskStatus::Failed | TaskStatus::TimedOut | TaskStatus::Cancelled) {
                let retry_btn = make_icon_btn("view-refresh-symbolic", None, "Retry Failed Task", true);
                let rt_r = self.runtime.clone();
                let tid = t.task_id.clone();
                let toast_r = self.on_toast.clone();
                retry_btn.connect_clicked(move |_| {
                    rt_r.db.retry_failed_task_manually(&tid);
                    rt_r.sessions.notify_queue_changed();
                    rt_r.bus.publish(crate::events::AppEvent::TaskUpdated(tid.clone()));
                    toast_r(&format!("Re-queued task {tid}."));
                });
                top.append(&retry_btn);
            }

            let info_btn = make_icon_btn("dialog-information-symbolic", None, "Task Info", true);
            let oinf_t = self.on_open_info.clone();
            let tid_inf = t.task_id.clone();
            info_btn.connect_clicked(move |_| oinf_t(InfoTarget::Task(tid_inf.clone())));
            top.append(&info_btn);

            let edit_btn = make_icon_btn("document-edit-symbolic", None, "Edit Task", true);
            let oed_t = self.on_open_edit_task.clone();
            let tid_ed = t.task_id.clone();
            edit_btn.connect_clicked(move |_| oed_t(&tid_ed));
            top.append(&edit_btn);

            let del_btn = make_icon_btn("edit-delete-symbolic", None, "Delete Task", true);
            del_btn.add_css_class("destructive-action");
            let rt_del = self.runtime.clone();
            let tid_del = t.task_id.clone();
            let toast_del = self.on_toast.clone();
            del_btn.connect_clicked(move |_| match rt_del.sessions.delete_task(&tid_del) {
                Ok(true) => toast_del(&format!("Deleted task {tid_del}.")),
                Ok(false) => toast_del("Task already removed."),
                Err(e) => toast_del(&format!("Delete failed: {e}")),
            });
            top.append(&del_btn);

            row.append(&top);

            let meta = gtk4::Label::builder()
                .label(format!(
                    "Owner: {}  |  Priority: {}  |  Retries: {}/{}  |  Deps: {}",
                    if t.owner_agent_id.is_empty() { t.target_role.as_str() } else { &t.owner_agent_id },
                    t.priority,
                    t.retry_count,
                    t.max_retries,
                    if t.dependencies.is_empty() { "none".into() } else { t.dependencies.join(", ") }
                ))
                .xalign(0.0)
                .build();
            meta.add_css_class("neo-mono");
            row.append(&meta);

            if !t.error_message.is_empty() {
                let err_l = gtk4::Label::builder().label(&t.error_message).xalign(0.0).wrap(true).build();
                err_l.add_css_class("neo-muted");
                row.append(&err_l);
            } else if !t.result_summary.is_empty() {
                let preview: String = t.result_summary.chars().take(240).collect();
                let res_l = gtk4::Label::builder().label(preview).xalign(0.0).wrap(true).build();
                res_l.add_css_class("neo-muted");
                row.append(&res_l);
            }
            if !t.description.trim().is_empty() {
                let shared = if t.shared_instructions.trim().is_empty() {
                    project_shared.clone()
                } else {
                    t.shared_instructions.clone()
                };
                let tid_edit = t.task_id.clone();
                let oed = self.on_open_edit_task.clone();
                let on_edit: Rc<dyn Fn()> = Rc::new(move || oed(&tid_edit));
                row.append(&build_prompt_section(
                    &format!("Prompt — {}", t.title),
                    &t.description,
                    &shared,
                    Some(on_edit),
                ));
            }
            self.tasks_box.append(&row);
        }
    }
}

// ============================================================================
// 5. PROJECT WORKSPACE PAGE
// ============================================================================

#[derive(Clone)]
pub struct ProjectPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    projects_box: gtk4::Box,
    invites_box: gtk4::Box,
    path_entry: gtk4::Entry,
    status_box: gtk4::Box,
    worktrees_box: gtk4::Box,
    on_open_edit_project: Rc<dyn Fn(&str)>,
    on_open_work_invite: OpenWorkInviteCb,
    on_open_info: Rc<dyn Fn(InfoTarget)>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl ProjectPage {
    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_open_add_project: Rc<dyn Fn()>,
        on_open_edit_project: Rc<dyn Fn(&str)>,
        on_open_work_invite: OpenWorkInviteCb,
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

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let hdr = gtk4::Label::builder()
            .label("Projects, Work Invites & Git Isolation")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");
        let add_proj_btn = make_icon_btn("folder-new-symbolic", Some("Project"), "Add Project", false);
        add_proj_btn.add_css_class("suggested-action");
        add_proj_btn.connect_clicked(move |_| on_open_add_project());
        let inv_btn = make_icon_btn("mail-send-symbolic", Some("Invite"), "Invite Agent to Work", false);
        let owi = on_open_work_invite.clone();
        inv_btn.connect_clicked(move |_| owi(None, None));
        hdr_row.append(&hdr);
        hdr_row.append(&inv_btn);
        hdr_row.append(&add_proj_btn);
        outer.append(&hdr_row);

        let safe_banner = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        safe_banner.add_css_class("neo-banner-info");
        safe_banner.append(
            &gtk4::Label::builder()
                .label("Git Safety Lock: Modifying agents run in isolated worktrees; never auto-commits or deletes files.")
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .xalign(0.0)
                .build(),
        );
        outer.append(&safe_banner);

        // Saved Projects Roster
        let projs_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        projs_card.add_css_class("neo-card");
        let pr_hdr = gtk4::Label::builder().label("Saved Projects").xalign(0.0).build();
        pr_hdr.add_css_class("neo-section-title");
        projs_card.append(&pr_hdr);
        let projects_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        projs_card.append(&projects_box);
        outer.append(&projs_card);

        // Work Invites & Team Roster
        let inv_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        inv_card.add_css_class("neo-card");
        let iv_hdr = gtk4::Label::builder().label("Work Invites & Project Team Roster").xalign(0.0).build();
        iv_hdr.add_css_class("neo-section-title");
        inv_card.append(&iv_hdr);
        let invites_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        inv_card.append(&invites_box);
        outer.append(&inv_card);

        let sel_card = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        sel_card.add_css_class("neo-card");
        let path_entry = gtk4::Entry::builder()
            .text(runtime.db.get_setting_or("project_path", "."))
            .hexpand(true)
            .build();
        let choose_btn = make_icon_btn("folder-symbolic", Some("Browse"), "Choose Existing Project Folder", false);
        let apply_path_btn = make_icon_btn("object-select-symbolic", Some("Activate"), "Add & Set Active Project", false);
        apply_path_btn.add_css_class("suggested-action");
        let refresh_btn = make_icon_btn("view-refresh-symbolic", Some("Git"), "Inspect Git Status", false);

        let pw = parent_win.clone();
        let pe1 = path_entry.clone();
        let rt1 = runtime.clone();
        let t1 = on_toast.clone();
        choose_btn.connect_clicked(move |_| {
            let dlg = gtk4::FileDialog::builder().title("Select Existing Project Directory").build();
            let pe_c = pe1.clone();
            let rt_c = rt1.clone();
            let tc = t1.clone();
            dlg.select_folder(Some(&pw), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(folder) = res
                    && let Some(path) = folder.path()
                {
                    let p_str = path.to_string_lossy().into_owned();
                    pe_c.set_text(&p_str);
                    match rt_c.db.set_active_project(&p_str) {
                        Ok(saved) => {
                            rt_c.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                            rt_c.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                            tc(&format!("Activated project: {} ({})", saved.name, saved.path));
                        }
                        Err(e) => tc(&format!("Project error: {e}")),
                    }
                }
            });
        });

        let pe2 = path_entry.clone();
        let rt2 = runtime.clone();
        let t2 = on_toast.clone();
        apply_path_btn.connect_clicked(move |_| {
            let p = pe2.text().trim().to_string();
            match rt2.db.set_active_project(&p) {
                Ok(saved) => {
                    rt2.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                    rt2.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                    t2(&format!("Activated project '{}' ({}).", saved.name, saved.path));
                }
                Err(e) => t2(&format!("Project error: {e}")),
            }
        });

        let rt3 = runtime.clone();
        refresh_btn.connect_clicked(move |_| {
            rt3.bus.publish(crate::events::AppEvent::WorkspaceChanged);
        });

        sel_card.append(&path_entry);
        sel_card.append(&choose_btn);
        sel_card.append(&apply_path_btn);
        sel_card.append(&refresh_btn);
        outer.append(&sel_card);

        let st_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        st_card.add_css_class("neo-card");
        let st_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let st_hdr = gtk4::Label::builder().label("Git Status Inspection").xalign(0.0).hexpand(true).build();
        st_hdr.add_css_class("neo-section-title");
        let st_info_btn = make_icon_btn(
            "dialog-information-symbolic",
            Some("Info"),
            "Show Full Active Project Info",
            true,
        );
        let rt_si = runtime.clone();
        let oi_si = on_open_info.clone();
        st_info_btn.connect_clicked(move |_| {
            let active = rt_si.db.get_setting_or("project_path", ".");
            oi_si(InfoTarget::Project(active));
        });
        let st_edit_btn = make_icon_btn(
            "document-edit-symbolic",
            Some("Edit"),
            "Edit Active Project",
            true,
        );
        let rt_se = runtime.clone();
        let oe_se = on_open_edit_project.clone();
        st_edit_btn.connect_clicked(move |_| {
            let active = rt_se.db.get_setting_or("project_path", ".");
            oe_se(&active);
        });
        st_hdr_row.append(&st_hdr);
        st_hdr_row.append(&st_info_btn);
        st_hdr_row.append(&st_edit_btn);
        st_card.append(&st_hdr_row);
        let status_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        st_card.append(&status_box);
        outer.append(&st_card);

        let wt_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        wt_card.add_css_class("neo-card");
        let wt_hdr = gtk4::Label::builder().label("Isolated Agent Worktrees").xalign(0.0).build();
        wt_hdr.add_css_class("neo-section-title");
        wt_card.append(&wt_hdr);
        let worktrees_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        wt_card.append(&worktrees_box);
        outer.append(&wt_card);

        let p = Self {
            root,
            runtime,
            projects_box,
            invites_box,
            path_entry,
            status_box,
            worktrees_box,
            on_open_edit_project,
            on_open_work_invite,
            on_open_info,
            on_toast,
        };
        p.rebuild();
        p
    }

    pub fn rebuild(&self) {
        let proj = self.runtime.db.get_setting_or("project_path", ".");
        if self.path_entry.text() != proj {
            self.path_entry.set_text(&proj);
        }

        // 1. Saved Projects List
        clear_box(&self.projects_box);
        let all_projs = self.runtime.db.list_projects();
        let mut active_proj_id: Option<String> = None;
        for pr in &all_projs {
            let is_active = pr.path == proj;
            if is_active {
                active_proj_id = Some(pr.project_id.clone());
            }
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("neo-card-subtle");
            let ws_pr = self.runtime.git.inspect_workspace(&pr.path);
            let lbl = gtk4::Label::builder()
                .label(format!(
                    "{}  •  {}  (branch: {})",
                    pr.name,
                    pr.path,
                    if ws_pr.is_git_repo { &ws_pr.branch } else { "non-git" }
                ))
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk4::pango::EllipsizeMode::Middle)
                .build();
            lbl.add_css_class("neo-mono");
            row.append(&lbl);

            if is_active {
                row.append(&make_pill("ACTIVE", "pill-verified"));
            } else {
                let sw_btn = make_icon_btn(
                    "object-select-symbolic",
                    Some("Use"),
                    "Switch Active Workspace to this Project",
                    true,
                );
                let rt_sw = self.runtime.clone();
                let pid_sw = pr.project_id.clone();
                let t_sw = self.on_toast.clone();
                sw_btn.connect_clicked(move |_| {
                    match rt_sw.db.set_active_project(&pid_sw) {
                        Ok(p) => {
                            rt_sw.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                            rt_sw.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                            t_sw(&format!("Switched active workspace to '{}'.", p.name));
                        }
                        Err(e) => t_sw(&format!("Switch failed: {e}")),
                    }
                });
                row.append(&sw_btn);
            }

            let inv_btn = make_icon_btn("mail-send-symbolic", Some("Invite"), "Invite Agent to Project", true);
            let owi = self.on_open_work_invite.clone();
            let pid_iv = pr.project_id.clone();
            inv_btn.connect_clicked(move |_| owi(Some(&pid_iv), None));
            row.append(&inv_btn);

            let info_btn = make_icon_btn("dialog-information-symbolic", None, "Project Info", true);
            let oinf_p = self.on_open_info.clone();
            let pid_inf = pr.project_id.clone();
            info_btn.connect_clicked(move |_| oinf_p(InfoTarget::Project(pid_inf.clone())));
            row.append(&info_btn);

            let edit_btn = make_icon_btn("document-edit-symbolic", None, "Edit Project", true);
            let oed_p = self.on_open_edit_project.clone();
            let pid_ed = pr.project_id.clone();
            edit_btn.connect_clicked(move |_| oed_p(&pid_ed));
            row.append(&edit_btn);

            if all_projs.len() > 1 {
                let rm_btn = make_icon_btn("edit-delete-symbolic", None, "Remove Project Bookmark", true);
                rm_btn.add_css_class("destructive-action");
                let rt_rm = self.runtime.clone();
                let pid_rm = pr.project_id.clone();
                let t_rm = self.on_toast.clone();
                rm_btn.connect_clicked(move |_| {
                    match rt_rm.db.remove_project(&pid_rm) {
                        Ok(_) => {
                            rt_rm.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                            rt_rm.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                            t_rm("Removed project bookmark (files on disk untouched).");
                        }
                        Err(e) => t_rm(&format!("{e}")),
                    }
                });
                row.append(&rm_btn);
            }
            self.projects_box.append(&row);
        }

        // 2. Work Invites & Team Roster for Active Project
        clear_box(&self.invites_box);
        let invites = self.runtime.db.list_work_invites(active_proj_id.as_deref());
        if invites.is_empty() {
            let empty = gtk4::Label::builder()
                .label("No agents invited to this project yet. Click 'Invite Agent to Work' to enroll agents with role & worktree scope.")
                .xalign(0.0)
                .wrap(true)
                .build();
            empty.add_css_class("neo-muted");
            self.invites_box.append(&empty);
        } else {
            for inv in invites {
                let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                row.add_css_class("neo-card-subtle");
                let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let ag_name = self
                    .runtime
                    .db
                    .get_agent_profile(&inv.agent_id)
                    .map(|a| format!("{} [{}]", a.display_name, a.provider.as_str()))
                    .unwrap_or_else(|| inv.agent_id.clone());
                let title = gtk4::Label::builder()
                    .label(format!("{}  •  Role: {}", ag_name, inv.role.short_name()))
                    .xalign(0.0)
                    .hexpand(true)
                    .build();
                title.add_css_class("neo-section-title");
                let st_cls = match inv.status {
                    WorkInviteStatus::Accepted => "pill-verified",
                    WorkInviteStatus::Pending => "pill-paused",
                    WorkInviteStatus::Declined | WorkInviteStatus::Revoked => "pill-error",
                };
                top.append(&title);
                top.append(&make_pill(inv.status.label(), st_cls));

                if inv.status == WorkInviteStatus::Pending {
                    let acc_btn = make_icon_btn(
                        "object-select-symbolic",
                        Some("Accept"),
                        "Accept Work Invite & Join Project",
                        true,
                    );
                    acc_btn.add_css_class("suggested-action");
                    let dec_btn = make_icon_btn(
                        "process-stop-symbolic",
                        Some("Decline"),
                        "Decline Work Invite",
                        true,
                    );

                    let orch1 = self.runtime.orchestrator.clone();
                    let rt1 = self.runtime.clone();
                    let iid1 = inv.invite_id.clone();
                    let t1 = self.on_toast.clone();
                    acc_btn.connect_clicked(move |_| {
                        let (tx, rx) = async_channel::bounded::<String>(1);
                        let o = orch1.clone();
                        let id = iid1.clone();
                        rt1.tokio_rt.spawn(async move {
                            let (_, msg, _) = o.respond_to_work_invite(&id, true, true, true).await;
                            let _ = tx.send(msg).await;
                        });
                        let tc = t1.clone();
                        gtk4::glib::spawn_future_local(async move {
                            if let Ok(m) = rx.recv().await {
                                tc(&m);
                            }
                        });
                    });

                    let orch2 = self.runtime.orchestrator.clone();
                    let rt2 = self.runtime.clone();
                    let iid2 = inv.invite_id.clone();
                    let t2 = self.on_toast.clone();
                    dec_btn.connect_clicked(move |_| {
                        let (tx, rx) = async_channel::bounded::<String>(1);
                        let o = orch2.clone();
                        let id = iid2.clone();
                        rt2.tokio_rt.spawn(async move {
                            let (_, msg, _) = o.respond_to_work_invite(&id, false, false, false).await;
                            let _ = tx.send(msg).await;
                        });
                        let tc = t2.clone();
                        gtk4::glib::spawn_future_local(async move {
                            if let Ok(m) = rx.recv().await {
                                tc(&m);
                            }
                        });
                    });

                    top.append(&acc_btn);
                    top.append(&dec_btn);
                } else if inv.status == WorkInviteStatus::Accepted {
                    let rev_btn = make_icon_btn("edit-delete-symbolic", Some("Revoke"), "Revoke Work Invite", true);
                    let rt_r = self.runtime.clone();
                    let iid_r = inv.invite_id.clone();
                    let t_r = self.on_toast.clone();
                    rev_btn.connect_clicked(move |_| {
                        let _ = rt_r.db.update_work_invite_status(&iid_r, WorkInviteStatus::Revoked);
                        rt_r.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                        t_r(&format!("Revoked invite {iid_r}."));
                    });
                    top.append(&rev_btn);
                }
                row.append(&top);

                if !inv.scope_note.is_empty() {
                    let sc_lbl = gtk4::Label::builder()
                        .label(format!(
                            "Scope: {}  |  Worktree: {}  |  Approval Gate: {}",
                            inv.scope_note, inv.isolate_worktree, inv.require_approval
                        ))
                        .xalign(0.0)
                        .wrap(true)
                        .build();
                    sc_lbl.add_css_class("neo-muted");
                    row.append(&sc_lbl);
                }
                self.invites_box.append(&row);
            }
        }

        let ws = self.runtime.git.inspect_workspace(&proj);

        clear_box(&self.status_box);
        let summary = gtk4::Label::builder()
            .label(format!(
                "Path: {}\nGit Repo: {}   |   Branch: {}   |   HEAD: {}   |   Last Commit: {}",
                ws.project_path,
                if ws.is_git_repo { "Yes" } else { "No" },
                if ws.branch.is_empty() { "--" } else { &ws.branch },
                if ws.head_commit.is_empty() { "--" } else { &ws.head_commit },
                ws.last_commit_info
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        summary.add_css_class("neo-mono");
        self.status_box.append(&summary);

        if !ws.error.is_empty() {
            let err = gtk4::Label::builder().label(&ws.error).xalign(0.0).wrap(true).build();
            err.add_css_class("neo-banner-warn");
            self.status_box.append(&err);
        }
        if !ws.dirty_files.is_empty() || !ws.untracked_files.is_empty() {
            let files_l = gtk4::Label::builder()
                .label(format!(
                    "Uncommitted User Files (Preserved): dirty={:?}, untracked={:?}",
                    ws.dirty_files, ws.untracked_files
                ))
                .xalign(0.0)
                .wrap(true)
                .build();
            files_l.add_css_class("neo-muted");
            self.status_box.append(&files_l);
        }

        clear_box(&self.worktrees_box);
        if ws.worktrees.is_empty() {
            let l = gtk4::Label::builder()
                .label("No isolated agent worktrees created yet for this repository.")
                .xalign(0.0)
                .build();
            l.add_css_class("neo-muted");
            self.worktrees_box.append(&l);
        } else {
            for wt in ws.worktrees {
                let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                row.add_css_class("neo-card-subtle");
                let info = gtk4::Label::builder()
                    .label(format!(
                        "{}  |  branch: {}  |  modified: {}  |  {}",
                        wt.agent_id, wt.branch, wt.dirty_count, wt.path
                    ))
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk4::pango::EllipsizeMode::Middle)
                    .build();
                info.add_css_class("neo-mono");

                let chk_btn = make_icon_btn(
                    "view-refresh-symbolic",
                    Some("Check Conflicts"),
                    "Check git merge conflicts against main workspace",
                    true,
                );
                let gm = self.runtime.git.clone();
                let p_c = proj.clone();
                let w_c = wt.path.clone();
                let t_c = self.on_toast.clone();
                chk_btn.connect_clicked(move |_| {
                    let res = gm.check_conflicts(&p_c, &w_c);
                    if res.clean {
                        t_c("Conflict check CLEAN against main workspace.");
                    } else {
                        t_c(&format!("CONFLICTS detected in: {:?}", res.conflicting_files));
                    }
                });

                row.append(&info);
                row.append(&chk_btn);
                self.worktrees_box.append(&row);
            }
        }
    }
}

// ============================================================================
// 6. LIVE LOGS PAGE
// ============================================================================

#[derive(Clone)]
pub struct LogsPage {
    pub root: gtk4::Box,
    runtime: AppRuntime,
    agent_dd: gtk4::DropDown,
    agent_ids: Rc<RefCell<Vec<String>>>,
    level_dd: gtk4::DropDown,
    range_dd: gtk4::DropDown,
    search_entry: gtk4::SearchEntry,
    auto_scroll: gtk4::ToggleButton,
    show_all_btn: gtk4::ToggleButton,
    prev_page_btn: gtk4::Button,
    next_page_btn: gtk4::Button,
    page_idx: Rc<Cell<usize>>,
    tv: gtk4::TextView,
    count_lbl: gtk4::Label,
    status_lbl: gtk4::Label,
    view_cleared_at: Rc<Cell<f64>>,
    on_toast: Rc<dyn Fn(&str)>,
}

impl LogsPage {
    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(8)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(18)
            .margin_end(18)
            .hexpand(true)
            .vexpand(true)
            .build();

        let hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let hdr = gtk4::Label::builder()
            .label("Live Logs")
            .xalign(0.0)
            .hexpand(true)
            .build();
        hdr.add_css_class("neo-page-header");

        let show_all_btn = make_toggle_icon_btn(
            "view-list-symbolic",
            Some("Show All Logs"),
            "Show latest 500 lines instead of latest 8",
            true,
        );
        let expand_btn = make_icon_btn(
            "view-fullscreen-symbolic",
            Some("Expand"),
            "Open a large, scrollable log view",
            false,
        );
        let copy_btn = make_icon_btn(
            "edit-copy-symbolic",
            Some("Copy"),
            "Copy the currently visible log lines",
            false,
        );
        let clear_view_btn = make_icon_btn(
            "edit-clear-symbolic",
            Some("Clear View"),
            "Hide current entries from this view only. Persistent logs are never deleted.",
            false,
        );
        let export_btn = make_icon_btn(
            "document-save-as-symbolic",
            Some("Export .txt"),
            "Export all persistent logs to a .txt file",
            false,
        );
        hdr_row.append(&hdr);
        hdr_row.append(&show_all_btn);
        hdr_row.append(&expand_btn);
        hdr_row.append(&copy_btn);
        hdr_row.append(&clear_view_btn);
        hdr_row.append(&export_btn);
        root.append(&hdr_row);

        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let agent_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec!["all".into()]));
        let agent_dd = gtk4::DropDown::from_strings(&["all"]);
        agent_dd.set_tooltip_text(Some("Filter by agent"));
        let level_dd = gtk4::DropDown::from_strings(&[
            "ALL", "INFO", "STREAM", "TOOL", "STDERR", "WARN", "ERROR",
        ]);
        level_dd.set_tooltip_text(Some("Filter by severity"));
        let range_dd = gtk4::DropDown::from_strings(&[
            "All time",
            "Last 5 min",
            "Last 15 min",
            "Last 1 hour",
            "Last 24 hours",
        ]);
        range_dd.set_tooltip_text(Some("Filter by log time"));
        let search_entry = gtk4::SearchEntry::builder()
            .placeholder_text("Filter log lines...")
            .hexpand(true)
            .build();
        let auto_lbl = gtk4::Label::new(Some("Auto Scroll"));
        auto_lbl.add_css_class("neo-muted");
        let auto_scroll = crate::ui::widgets::make_pill_switch(
            true,
            Some("Auto-scroll live logs to bottom"),
        );
        bar.append(&agent_dd);
        bar.append(&level_dd);
        bar.append(&range_dd);
        bar.append(&search_entry);
        bar.append(&auto_lbl);
        bar.append(&auto_scroll);
        root.append(&bar);

        let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let count_lbl = gtk4::Label::builder()
            .label("Loading logs...")
            .xalign(0.0)
            .build();
        count_lbl.add_css_class("neo-mono");
        count_lbl.add_css_class("neo-muted");
        let status_lbl = gtk4::Label::builder()
            .label("")
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .build();
        status_lbl.add_css_class("neo-muted");
        let prev_page_btn = make_icon_btn(
            "go-previous-symbolic",
            Some("Older"),
            "View older page of logs",
            true,
        );
        let next_page_btn = make_icon_btn(
            "go-next-symbolic",
            Some("Newer"),
            "View newer page of logs",
            true,
        );
        status_row.append(&count_lbl);
        status_row.append(&prev_page_btn);
        status_row.append(&next_page_btn);
        status_row.append(&status_lbl);
        root.append(&status_row);

        let tv = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        tv.add_css_class("neo-terminal");
        let sc = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .build();
        sc.set_child(Some(&tv));
        root.append(&sc);

        let page = Self {
            root,
            runtime: runtime.clone(),
            agent_dd: agent_dd.clone(),
            agent_ids,
            level_dd: level_dd.clone(),
            range_dd: range_dd.clone(),
            search_entry: search_entry.clone(),
            auto_scroll,
            show_all_btn: show_all_btn.clone(),
            prev_page_btn: prev_page_btn.clone(),
            next_page_btn: next_page_btn.clone(),
            page_idx: Rc::new(Cell::new(0)),
            tv,
            count_lbl,
            status_lbl,
            view_cleared_at: Rc::new(Cell::new(0.0)),
            on_toast: on_toast.clone(),
        };
        page.sync_agent_filter();

        let p1 = page.clone();
        agent_dd.connect_selected_notify(move |_| {
            p1.page_idx.set(0);
            p1.rebuild();
        });
        let p2 = page.clone();
        level_dd.connect_selected_notify(move |_| {
            p2.page_idx.set(0);
            p2.rebuild();
        });
        let p3 = page.clone();
        range_dd.connect_selected_notify(move |_| {
            p3.page_idx.set(0);
            p3.rebuild();
        });
        let p4 = page.clone();
        search_entry.connect_search_changed(move |_| {
            p4.page_idx.set(0);
            p4.rebuild();
        });
        let p5 = page.clone();
        show_all_btn.connect_toggled(move |btn| {
            let show_all = btn.is_active();
            set_icon_btn(
                btn.upcast_ref(),
                "view-list-symbolic",
                Some(if show_all { "Hide Logs" } else { "Show All Logs" }),
                "Show latest 500 lines instead of latest 8",
            );
            p5.page_idx.set(0);
            p5.rebuild();
        });
        {
            let p_older = page.clone();
            prev_page_btn.connect_clicked(move |_| {
                p_older.page_idx.set(p_older.page_idx.get() + 1);
                p_older.rebuild();
            });
            let p_newer = page.clone();
            next_page_btn.connect_clicked(move |_| {
                p_newer.page_idx.set(p_newer.page_idx.get().saturating_sub(1));
                p_newer.rebuild();
            });
        }

        let p6 = page.clone();
        let pw_expand = parent_win.clone();
        expand_btn.connect_clicked(move |_| {
            p6.open_expanded(&pw_expand);
        });
        let p7 = page.clone();
        copy_btn.connect_clicked(move |_| p7.copy_visible());
        let p8 = page.clone();
        clear_view_btn.connect_clicked(move |_| p8.clear_view());

        let rt_exp = runtime;
        export_btn.connect_clicked(move |_| {
            let lines: Vec<String> = rt_exp
                .bus
                .get_logs(None, None, None)
                .iter()
                .map(format_log_line)
                .collect();
            let count = lines.len();
            save_text_file_dialog(
                &parent_win,
                "Export Logs (.txt)",
                "neo-a2a-logs.txt",
                lines.join("\n"),
                Rc::new({
                    let tc = on_toast.clone();
                    move |msg| tc(&format!("{msg} ({count} lines)"))
                }),
            );
        });

        page.rebuild();
        page
    }

    fn matching_entries(&self, limit: usize) -> (Vec<LogEntry>, usize) {
        let (rows, total, _) = self.matching_entries_page(limit, 0);
        (rows, total)
    }

    fn matching_entries_page(&self, limit: usize, page_idx: usize) -> (Vec<LogEntry>, usize, usize) {
        let af_owned = self
            .agent_ids
            .borrow()
            .get(self.agent_dd.selected() as usize)
            .cloned()
            .unwrap_or_else(|| "all".into());
        let levels = ["ALL", "INFO", "STREAM", "TOOL", "STDERR", "WARN", "ERROR"];
        let lf = levels.get(self.level_dd.selected() as usize).copied();
        let s = self.search_entry.text().to_string();
        let entries = self.runtime.bus.get_logs(Some(&af_owned), lf, Some(&s));
        let cleared = self.view_cleared_at.get();
        let cutoff = match self.range_dd.selected() {
            1 => Some(now_ts() - 300.0),
            2 => Some(now_ts() - 900.0),
            3 => Some(now_ts() - 3_600.0),
            4 => Some(now_ts() - 86_400.0),
            _ => None,
        };
        let filtered: Vec<LogEntry> = entries
            .into_iter()
            .filter(|e| e.timestamp > cleared && cutoff.is_none_or(|c| e.timestamp >= c))
            .collect();
        let total = filtered.len();
        let limit = limit.max(1);
        let page_count = if total == 0 { 1 } else { total.div_ceil(limit) };
        let safe_page = page_idx.min(page_count.saturating_sub(1));
        let end = total.saturating_sub(safe_page * limit);
        let start = end.saturating_sub(limit);
        (filtered[start..end].to_vec(), total, page_count)
    }

    fn visible_text(&self) -> String {
        let limit = if self.show_all_btn.is_active() {
            500
        } else {
            8
        };
        let (entries, _, _) = self.matching_entries_page(limit, self.page_idx.get());
        entries
            .iter()
            .map(format_log_line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn copy_visible(&self) {
        let text = self.visible_text();
        if text.trim().is_empty() {
            (self.on_toast)("No visible log lines to copy.");
            return;
        }
        if crate::ui::prompt_viewer::copy_text(&text) {
            (self.on_toast)("Copied the visible log lines.");
        } else {
            (self.on_toast)("Clipboard is unavailable.");
        }
    }

    fn clear_view(&self) {
        self.page_idx.set(0);
        self.view_cleared_at.set(now_ts());
        self.status_lbl.set_text(&format!(
            "View cleared at {}. Persistent logs were not deleted; new entries will appear here.",
            chrono::Local::now().format("%H:%M:%S")
        ));
        self.rebuild();
    }

    fn open_expanded(&self, parent: &impl IsA<gtk4::Window>) {
        let (entries, total) = self.matching_entries(2000);
        let text = entries
            .iter()
            .map(format_log_line)
            .collect::<Vec<_>>()
            .join("\n");
        let win = libadwaita::Window::builder()
            .transient_for(parent)
            .modal(true)
            .default_width(980)
            .default_height(720)
            .title("Live Logs — Expanded View")
            .build();
        win.add_css_class("neo-window");
        let toolbar = libadwaita::ToolbarView::new();
        let header = libadwaita::HeaderBar::new();
        toolbar.add_top_bar(&header);
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(10)
            .margin_top(14)
            .margin_bottom(14)
            .margin_start(16)
            .margin_end(16)
            .build();
        let meta = gtk4::Label::builder()
            .label(format!(
                "Showing {} of {} matching entries (bounded at 2000). Persistent logs remain in storage.",
                entries.len(),
                total
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        meta.add_css_class("neo-muted");
        body.append(&meta);
        let tv = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .build();
        tv.add_css_class("neo-terminal");
        tv.buffer().set_text(if text.is_empty() {
            "No log entries match the current filters."
        } else {
            &text
        });
        let sc = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        sc.set_child(Some(&tv));
        body.append(&sc);
        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        actions.set_halign(gtk4::Align::End);
        let copy_btn = make_icon_btn(
            "edit-copy-symbolic",
            Some("Copy"),
            "Copy expanded logs to clipboard",
            false,
        );
        let text_c = text.clone();
        let toast_c = self.on_toast.clone();
        copy_btn.connect_clicked(move |_| {
            if crate::ui::prompt_viewer::copy_text(&text_c) {
                toast_c("Copied expanded log view.");
            } else {
                toast_c("Clipboard is unavailable.");
            }
        });
        let close_btn = make_icon_btn(
            "window-close-symbolic",
            Some("Close"),
            "Close expanded logs modal",
            false,
        );
        close_btn.add_css_class("suggested-action");
        let win_c = win.clone();
        close_btn.connect_clicked(move |_| win_c.close());
        actions.append(&copy_btn);
        actions.append(&close_btn);
        body.append(&actions);
        toolbar.set_content(Some(&body));
        win.set_content(Some(&toolbar));
        win.present();
    }

    pub fn sync_agent_filter(&self) {
        let prev = self
            .agent_ids
            .borrow()
            .get(self.agent_dd.selected() as usize)
            .cloned()
            .unwrap_or_else(|| "all".into());
        let mut ids = vec!["all".to_string()];
        let mut labels = vec!["All Agents".to_string()];
        for ag in self.runtime.db.list_agent_profiles() {
            ids.push(ag.agent_id.clone());
            labels.push(format!("#{} {}", ag.position, ag.display_name));
        }
        ids.push("system".to_string());
        labels.push("system".to_string());

        if *self.agent_ids.borrow() != ids {
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            self.agent_dd.set_model(Some(&gtk4::StringList::new(&refs)));
            *self.agent_ids.borrow_mut() = ids.clone();
            if let Some(pos) = ids.iter().position(|id| *id == prev) {
                self.agent_dd.set_selected(pos as u32);
            }
        }
    }

    pub fn select_agent(&self, agent_id: &str) {
        self.sync_agent_filter();
        if let Some(pos) = self.agent_ids.borrow().iter().position(|a| a == agent_id) {
            self.agent_dd.set_selected(pos as u32);
        }
        self.rebuild();
    }

    pub fn set_search(&self, query: &str) {
        self.search_entry.set_text(query);
        self.rebuild();
    }

    pub fn rebuild(&self) {
        self.sync_agent_filter();
        let limit = if self.show_all_btn.is_active() {
            500
        } else {
            8
        };
        let (entries, total, page_count) =
            self.matching_entries_page(limit, self.page_idx.get());
        let safe_page = self.page_idx.get().min(page_count.saturating_sub(1));
        self.page_idx.set(safe_page);
        self.prev_page_btn.set_sensitive(safe_page + 1 < page_count);
        self.next_page_btn.set_sensitive(safe_page > 0);
        let text = entries
            .iter()
            .map(format_log_line)
            .collect::<Vec<_>>()
            .join("\n");
        let buf = self.tv.buffer();
        buf.set_text(if text.is_empty() {
            "No log entries match the current filters."
        } else {
            &text
        });
        if safe_page == 0 && self.auto_scroll.is_active() {
            let mut end = buf.end_iter();
            self.tv.scroll_to_iter(&mut end, 0.0, false, 0.0, 1.0);
        }
        let mode = if self.show_all_btn.is_active() {
            "bounded view • 500/page"
        } else {
            "8/page"
        };
        self.count_lbl.set_text(&format!(
            "Showing {} of {} matching • {} • Page {}/{}",
            entries.len(),
            total,
            mode,
            safe_page + 1,
            page_count
        ));
    }
}

// ============================================================================
// 7. SETTINGS PAGE
// ============================================================================

#[derive(Clone)]
pub struct SettingsPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    auto_perm_sw: gtk4::ToggleButton,
    reduced_motion_sw: gtk4::ToggleButton,
    appr_dd: gtk4::DropDown,
    reserve_spin: gtk4::SpinButton,
    recovery_spin: gtk4::SpinButton,
}

impl SettingsPage {
    pub fn new(runtime: AppRuntime, on_toast: Rc<dyn Fn(&str)>) -> Self {
        let root = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&body));

        let hdr = gtk4::Label::builder().label("Settings, Auto Permission & Safety Policy").xalign(0.0).build();
        hdr.add_css_class("neo-page-header");
        body.append(&hdr);

        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        card.add_css_class("neo-card");

        let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(10).build();
        let cli_entry = gtk4::Entry::builder()
            .text(runtime.db.get_setting_or("cli_binary", "agy"))
            .hexpand(true)
            .build();
        let timeout_spin = gtk4::SpinButton::with_range(10.0, 3600.0, 10.0);
        timeout_spin.set_value(runtime.db.get_setting_or("default_timeout_seconds", "180").parse().unwrap_or(180.0));
        let retries_spin = gtk4::SpinButton::with_range(0.0, 10.0, 1.0);
        retries_spin.set_value(runtime.db.get_setting_or("default_max_retries", "2").parse().unwrap_or(2.0));
        let fix_spin = gtk4::SpinButton::with_range(0.0, 5.0, 1.0);
        fix_spin.set_value(runtime.db.get_setting_or("max_fix_cycles", "2").parse().unwrap_or(2.0));
        let appr_dd = gtk4::DropDown::from_strings(&["approval_required", "auto"]);
        appr_dd.set_selected(if runtime.db.get_setting_or("approval_mode", "approval_required") == "approval_required" { 0 } else { 1 });
        let auto_perm_sw = crate::ui::widgets::make_pill_switch(
            runtime.db.is_auto_permission(),
            Some("Toggle Auto Permission (skip CLI & gate prompts)"),
        );
        let dd_sync = appr_dd.clone();
        auto_perm_sw.connect_toggled(move |sw| {
            dd_sync.set_selected(if sw.is_active() { 1 } else { 0 });
        });
        let reduced_motion_sw = crate::ui::widgets::make_pill_switch(
            runtime.db.get_setting_or("reduced_motion", "false") == "true",
            Some("Minimize UI transitions and continuous isometric animations"),
        );
        let reserve_spin = gtk4::SpinButton::with_range(0.0, 50.0, 1.0);
        reserve_spin.set_value(runtime.db.token_reserve_percent());
        let recovery_spin = gtk4::SpinButton::with_range(1.0, 100.0, 1.0);
        recovery_spin.set_value(runtime.db.token_recovery_percent());
        let wt_entry = gtk4::Entry::builder()
            .text(runtime.db.get_setting_or("worktree_root", ""))
            .hexpand(true)
            .build();

        grid.attach(&gtk4::Label::builder().label("CLI Binary:").xalign(0.0).build(), 0, 0, 1, 1);
        grid.attach(&cli_entry, 1, 0, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Timeout (s):").xalign(0.0).build(), 0, 1, 1, 1);
        grid.attach(&timeout_spin, 1, 1, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Max Retries:").xalign(0.0).build(), 0, 2, 1, 1);
        grid.attach(&retries_spin, 1, 2, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Max Fix Cycles:").xalign(0.0).build(), 0, 3, 1, 1);
        grid.attach(&fix_spin, 1, 3, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Default Approval:").xalign(0.0).build(), 0, 4, 1, 1);
        grid.attach(&appr_dd, 1, 4, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Auto Permission:").xalign(0.0).build(), 0, 5, 1, 1);
        grid.attach(&auto_perm_sw, 1, 5, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Reserve Cutoff %:").xalign(0.0).build(), 0, 6, 1, 1);
        grid.attach(&reserve_spin, 1, 6, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Recovery Open %:").xalign(0.0).build(), 0, 7, 1, 1);
        grid.attach(&recovery_spin, 1, 7, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Worktree Root:").xalign(0.0).build(), 0, 8, 1, 1);
        grid.attach(&wt_entry, 1, 8, 1, 1);
        grid.attach(&gtk4::Label::builder().label("Reduced Motion:").xalign(0.0).build(), 0, 9, 1, 1);
        grid.attach(&reduced_motion_sw, 1, 9, 1, 1);
        card.append(&grid);

        let isolation_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        isolation_box.add_css_class("neo-banner-error");
        let iso_title = gtk4::Label::builder()
            .label("BLOCKED: Multi-account isolation not verified")
            .xalign(0.0)
            .build();
        iso_title.add_css_class("neo-section-title");
        let iso_short = gtk4::Label::builder()
            .label("agy has no --profile/--account flag. Account A uses OS keyring; codex uses CODEX_HOME; opencode uses HOME.")
            .wrap(true)
            .xalign(0.0)
            .build();
        iso_short.add_css_class("neo-muted");
        let policy_exp = gtk4::Expander::builder()
            .label("CLI Isolation & Quota Policy Details")
            .expanded(false)
            .build();
        let iso_body = gtk4::Label::builder()
            .label(concat!(
                "• Inspected `agy --help` (v1.5.24): no `--profile` or `--account` flag isolates consumer sessions; `HOME` override does not guarantee OS keyring isolation.\n",
                "• Auto Permission ON: approves gates and passes CLI auto flags (`agy --mode auto --dangerously-skip-permissions`, `codex --dangerously-bypass-approvals-and-sandbox` / `--approve-for-me`, `opencode --auto`; respects `plan`).\n",
                "• Quota Compliance Lock: Auto account switching is LOCKED OFF. Auth stays separate from prompts; zero secrets in SQLite."
            ))
            .wrap(true)
            .xalign(0.0)
            .margin_top(6)
            .build();
        iso_body.add_css_class("neo-muted");
        policy_exp.set_child(Some(&iso_body));
        isolation_box.append(&iso_title);
        isolation_box.append(&iso_short);
        isolation_box.append(&policy_exp);
        card.append(&isolation_box);

        let save_btn = make_icon_btn(
            "document-save-symbolic",
            Some("Save Settings"),
            "Save Settings, Auto Permission & Quota Guard Policy",
            false,
        );
        save_btn.add_css_class("suggested-action");
        save_btn.set_halign(gtk4::Align::End);
        let rt_sv = runtime.clone();
        let sw_sv = auto_perm_sw.clone();
        let rm_sv = reduced_motion_sw.clone();
        let ap_sv = appr_dd.clone();
        let rs_sv = reserve_spin.clone();
        let rc_sv = recovery_spin.clone();
        save_btn.connect_clicked(move |_| {
            let _ = rt_sv.db.set_setting("cli_binary", cli_entry.text().trim());
            let _ = rt_sv.db.set_setting("default_timeout_seconds", &(timeout_spin.value() as u64).to_string());
            let _ = rt_sv.db.set_setting("default_max_retries", &(retries_spin.value() as u32).to_string());
            let _ = rt_sv.db.set_setting("max_fix_cycles", &(fix_spin.value() as u32).to_string());
            let _ = rt_sv.db.set_token_quota_thresholds(rs_sv.value(), rc_sv.value());
            let _ = rt_sv.db.set_setting("reduced_motion", if rm_sv.is_active() { "true" } else { "false" });
            let enabled = sw_sv.is_active() || ap_sv.selected() == 1;
            let _ = rt_sv.db.set_auto_permission(enabled);
            let approved = if enabled {
                let n = rt_sv.db.auto_approve_pending_gates();
                rt_sv.sessions.notify_queue_changed();
                n
            } else {
                0
            };
            let _ = rt_sv.db.set_setting("worktree_root", wt_entry.text().trim());
            let _ = rt_sv.db.checkpoint_and_sync_db();
            let rt_eval = rt_sv.clone();
            rt_sv.tokio_rt.spawn(async move {
                let _ = rt_eval.sessions.evaluate_quota_reserve_and_recovery().await;
            });
            rt_sv.spawn_environment_discovery();
            rt_sv.bus.publish(crate::events::AppEvent::SettingsChanged);
            rt_sv.bus.publish(crate::events::AppEvent::ApprovalGateChanged);
            rt_sv.bus.publish(crate::events::AppEvent::TaskUpdated("all".into()));
            on_toast(&format!(
                "Saved settings (AutoPerm: {}, Guard: <={:.0}% OFF / >={:.0}% Open{}).",
                if enabled { "ON" } else { "OFF" },
                rs_sv.value(),
                rc_sv.value(),
                if approved > 0 { format!(", auto-approved {approved} gate(s)") } else { String::new() }
            ));
        });
        card.append(&save_btn);
        body.append(&card);
        Self {
            root,
            runtime,
            auto_perm_sw,
            reduced_motion_sw,
            appr_dd,
            reserve_spin,
            recovery_spin,
        }
    }

    pub fn refresh(&self) {
        let on = self.runtime.db.is_auto_permission();
        if self.auto_perm_sw.is_active() != on {
            self.auto_perm_sw.set_active(on);
        }
        let rm = self.runtime.db.get_setting_or("reduced_motion", "false") == "true";
        if self.reduced_motion_sw.is_active() != rm {
            self.reduced_motion_sw.set_active(rm);
        }
        self.appr_dd.set_selected(if on { 1 } else { 0 });
        self.reserve_spin.set_value(self.runtime.db.token_reserve_percent());
        self.recovery_spin.set_value(self.runtime.db.token_recovery_percent());
    }
}

// ============================================================================
// 8. ABOUT PAGE
// ============================================================================

fn make_about_icon_card(
    icon_name: &str,
    title: &str,
    body_lbl: &gtk4::Label,
    footer: Option<&gtk4::Widget>,
) -> gtk4::Box {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.add_css_class("neo-card");

    let hdr = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let ico = gtk4::Image::from_icon_name(icon_name);
    ico.set_pixel_size(18);
    ico.set_valign(gtk4::Align::Center);
    let ttl = gtk4::Label::builder().label(title).xalign(0.0).hexpand(true).build();
    ttl.add_css_class("neo-section-title");
    hdr.append(&ico);
    hdr.append(&ttl);
    card.append(&hdr);

    body_lbl.add_css_class("neo-mono");
    body_lbl.set_xalign(0.0);
    body_lbl.set_wrap(true);
    body_lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    body_lbl.set_selectable(true);
    card.append(body_lbl);

    if let Some(extra) = footer {
        card.append(extra);
    }
    card
}

fn copy_text_to_clipboard(text: &str) -> bool {
    if let Some(disp) = gtk4::gdk::Display::default() {
        disp.clipboard().set_text(text);
        true
    } else {
        false
    }
}

#[derive(Clone)]
pub struct AboutPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    cli_card_lbl: gtk4::Label,
    accounts_card_lbl: gtk4::Label,
    tokens_card_lbl: gtk4::Label,
    paths_card_lbl: gtk4::Label,
    report_tv: gtk4::TextView,
}

impl AboutPage {
    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&body));

        let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
        hero.add_css_class("neo-hero");
        hero.append(&build_infinity_logo(84, 54));
        let txt = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        let t = gtk4::Label::builder().label(format!("{APP_NAME} v{APP_VERSION}")).xalign(0.0).build();
        t.add_css_class("neo-page-header");
        let s = gtk4::Label::builder()
            .label(format!("Application ID: {APP_ID}  •  Native Rust + GTK4 + Libadwaita  •  Zero-Secret SQLite"))
            .xalign(0.0)
            .wrap(true)
            .build();
        s.add_css_class("neo-muted");
        txt.append(&t);
        txt.append(&s);
        hero.append(&txt);

        // Quick 1-click Icon Toolbar: Check, Export .txt, Copy, Build / Verify
        let hero_btns = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .valign(gtk4::Align::Center)
            .build();
        let check_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Check"),
            "Re-check Installed AI CLIs, Quota & System Environment",
            false,
        );
        let export_txt_btn = make_icon_btn(
            "document-save-as-symbolic",
            Some("Export .txt"),
            "Save Redacted About & Diagnostics Report as .txt",
            false,
        );
        export_txt_btn.add_css_class("suggested-action");
        let copy_btn = make_icon_btn(
            "edit-copy-symbolic",
            Some("Copy"),
            "Copy Full About & Diagnostics Report (.txt) to Clipboard",
            false,
        );
        let build_btn = make_icon_btn(
            "system-run-symbolic",
            Some("Build"),
            "Run scripts/build.sh (if present in project) or verify executable version",
            false,
        );
        hero_btns.append(&check_btn);
        hero_btns.append(&export_txt_btn);
        hero_btns.append(&copy_btn);
        hero_btns.append(&build_btn);
        hero.append(&hero_btns);
        body.append(&hero);

        // 2x2 Visual Icon Summary Cards
        let grid = gtk4::Grid::builder()
            .column_spacing(12)
            .row_spacing(12)
            .column_homogeneous(true)
            .build();

        let cli_card_lbl = gtk4::Label::new(None);
        let accounts_card_lbl = gtk4::Label::new(None);
        let tokens_card_lbl = gtk4::Label::new(None);
        let paths_card_lbl = gtk4::Label::new(None);

        let path_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let copy_db_btn = make_icon_btn(
            "edit-copy-symbolic",
            Some("Copy DB"),
            "Copy SQLite Database Path",
            true,
        );
        let copy_wt_btn = make_icon_btn(
            "edit-copy-symbolic",
            Some("Copy WT"),
            "Copy Git Worktree Root Path",
            true,
        );
        let rt_cp_db = runtime.clone();
        let t_cp_db = on_toast.clone();
        copy_db_btn.connect_clicked(move |_| {
            let p = rt_cp_db.db.db_path.display().to_string();
            if copy_text_to_clipboard(&p) {
                t_cp_db(&format!("Copied DB path: {p}"));
            }
        });
        let rt_cp_wt = runtime.clone();
        let t_cp_wt = on_toast.clone();
        copy_wt_btn.connect_clicked(move |_| {
            let p = rt_cp_wt.git.worktree_root.display().to_string();
            if copy_text_to_clipboard(&p) {
                t_cp_wt(&format!("Copied worktree path: {p}"));
            }
        });
        let open_data_btn = make_icon_btn(
            "folder-open-symbolic",
            Some("Open Folder"),
            "Open Neo A2A Data Directory in System File Manager",
            true,
        );
        let rt_od = runtime.clone();
        let pw_od = parent_win.clone();
        let t_od = on_toast.clone();
        open_data_btn.connect_clicked(move |_| {
            let file = gtk4::gio::File::for_path(&rt_od.data_dir);
            let launcher = gtk4::FileLauncher::new(Some(&file));
            let dir_disp = rt_od.data_dir.display().to_string();
            let tc = t_od.clone();
            launcher.launch(Some(&pw_od), gtk4::gio::Cancellable::NONE, move |res| {
                if let Err(e) = res {
                    tc(&format!("Failed opening {dir_disp}: {e}"));
                }
            });
        });
        path_btns.append(&copy_db_btn);
        path_btns.append(&copy_wt_btn);
        path_btns.append(&open_data_btn);

        grid.attach(
            &make_about_icon_card("utilities-terminal-symbolic", "AI CLI Engines & Tools", &cli_card_lbl, None),
            0,
            0,
            1,
            1,
        );
        grid.attach(
            &make_about_icon_card("system-users-symbolic", "Accounts & Quota Limits", &accounts_card_lbl, None),
            1,
            0,
            1,
            1,
        );
        grid.attach(
            &make_about_icon_card("security-high-symbolic", "Tokens, Guard & Policy", &tokens_card_lbl, None),
            0,
            1,
            1,
            1,
        );
        grid.attach(
            &make_about_icon_card(
                "folder-symbolic",
                "Workspace & Storage Paths",
                &paths_card_lbl,
                Some(path_btns.upcast_ref()),
            ),
            1,
            1,
            1,
            1,
        );
        body.append(&grid);

        // Full Exportable .txt Diagnostics Preview Card
        let diag_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        diag_card.add_css_class("neo-card");
        let dh_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let dh_ico = gtk4::Image::from_icon_name("dialog-information-symbolic");
        dh_ico.set_valign(gtk4::Align::Center);
        let dh = gtk4::Label::builder()
            .label("About & Diagnostics .txt Report Preview (Redacted / Zero Secrets)")
            .xalign(0.0)
            .hexpand(true)
            .build();
        dh.add_css_class("neo-section-title");
        dh_row.append(&dh_ico);
        dh_row.append(&dh);
        diag_card.append(&dh_row);

        let report_tv = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        report_tv.add_css_class("neo-terminal");
        let rep_sc = gtk4::ScrolledWindow::builder()
            .min_content_height(210)
            .max_content_height(340)
            .hexpand(true)
            .build();
        rep_sc.set_child(Some(&report_tv));
        diag_card.append(&rep_sc);
        body.append(&diag_card);

        let page = Self {
            root,
            runtime: runtime.clone(),
            cli_card_lbl,
            accounts_card_lbl,
            tokens_card_lbl,
            paths_card_lbl,
            report_tv,
        };
        page.refresh();

        let p_chk = page.clone();
        let rt_chk = runtime.clone();
        let t_chk = on_toast.clone();
        check_btn.connect_clicked(move |_| {
            rt_chk.spawn_environment_discovery();
            p_chk.refresh();
            t_chk("Re-checking CLIs, quotas & environment...");
        });

        let rt_ex = runtime.clone();
        let pw_ex = parent_win;
        let t_ex = on_toast.clone();
        export_txt_btn.connect_clicked(move |_| {
            let txt = build_diagnostics_txt_report(&rt_ex);
            save_text_file_dialog(
                &pw_ex,
                "Export About & Diagnostics (.txt)",
                "neo-a2a-about-report.txt",
                txt,
                t_ex.clone(),
            );
        });

        let rt_cp = runtime.clone();
        let t_cp = on_toast.clone();
        copy_btn.connect_clicked(move |_| {
            let txt = build_diagnostics_txt_report(&rt_cp);
            if copy_text_to_clipboard(&txt) {
                t_cp("Copied full About & Diagnostics .txt report to clipboard.");
            }
        });

        let rt_bld = runtime;
        let p_bld = page.clone();
        let t_bld = on_toast;
        build_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            set_icon_btn(btn, "system-run-symbolic", Some("Building…"), "Build / Verify running...");
            let rt_i = rt_bld.clone();
            let (tx, rx) = async_channel::bounded::<(bool, String)>(1);
            rt_bld.tokio_rt.spawn(async move {
                let proj = rt_i.db.get_setting_or("project_path", ".");
                let script_rel = if cfg!(windows) {
                    "scripts/build.ps1"
                } else {
                    "scripts/build.sh"
                };
                let proj_script = std::path::PathBuf::from(&proj).join(script_rel);
                let cwd_script = std::path::PathBuf::from(script_rel);
                let target_script = if proj_script.exists() {
                    Some(proj_script)
                } else if cwd_script.exists() {
                    Some(cwd_script)
                } else {
                    None
                };

                let (cmd_desc, out) = if let Some(script) = target_script {
                    let dir = script
                        .parent()
                        .and_then(|p| p.parent())
                        .filter(|d| !d.as_os_str().is_empty())
                        .map(|d| d.to_path_buf())
                        .unwrap_or_else(|| std::path::PathBuf::from("."));
                    rt_i.bus.emit_log(LogEntry {
                        timestamp: now_ts(),
                        agent_id: "system".into(),
                        level: "INFO".into(),
                        message: format!("Running build script: {}", script.display()),
                        task_id: None,
                    });
                    if cfg!(windows) {
                        let s_str = script.to_string_lossy().into_owned();
                        let res = crate::platform::tokio_command(
                            "powershell",
                            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &s_str],
                        )
                        .current_dir(&dir)
                        .output()
                        .await;
                        (format!("powershell -File {s_str}"), res)
                    } else {
                        let s_str = script.to_string_lossy().into_owned();
                        let res = crate::platform::tokio_command("bash", &[&s_str])
                            .current_dir(&dir)
                            .output()
                            .await;
                        (format!("bash {s_str}"), res)
                    }
                } else {
                    let exe = std::env::current_exe()
                        .unwrap_or_else(|_| std::path::PathBuf::from("neo-a2a-desktop"));
                    let exe_str = exe.to_string_lossy().into_owned();
                    let res = crate::platform::tokio_command(&exe_str, &["--version"])
                        .output()
                        .await;
                    (format!("{} --version", exe.display()), res)
                };

                match out {
                    Ok(o) => {
                        let code = o.status.code().unwrap_or(-1);
                        let merged = format!(
                            "{}{}",
                            String::from_utf8_lossy(&o.stdout),
                            String::from_utf8_lossy(&o.stderr)
                        );
                        let tail = merged
                            .lines()
                            .rev()
                            .take(3)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect::<Vec<_>>()
                            .join(" | ");
                        rt_i.bus.emit_log(LogEntry {
                            timestamp: now_ts(),
                            agent_id: "system".into(),
                            level: if o.status.success() { "INFO" } else { "ERROR" }.into(),
                            message: format!("{cmd_desc} finished (exit {code}): {tail}"),
                            task_id: None,
                        });
                        let _ = tx
                            .send((
                                o.status.success(),
                                if o.status.success() {
                                    format!("Build/Verify OK (exit 0): {tail}")
                                } else {
                                    format!("Build/Verify failed (exit {code}): {tail}")
                                },
                            ))
                            .await;
                    }
                    Err(e) => {
                        let _ = tx.send((false, format!("Build/Verify error: {e}"))).await;
                    }
                }
            });
            let bc = btn.clone();
            let tc = t_bld.clone();
            let pg = p_bld.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok((_, msg)) = rx.recv().await {
                    bc.set_sensitive(true);
                    set_icon_btn(
                        &bc,
                        "system-run-symbolic",
                        Some("Build"),
                        "Run scripts/build.sh (if present in project) or verify executable version",
                    );
                    pg.refresh();
                    tc(&msg);
                }
            });
        });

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

        self.cli_card_lbl.set_text(&format!(
            "agy     : {} ({})\ncodex   : {}\nopencode: {}\ngcloud  : {}\ngit     : {}\ntmux    : {}",
            if cli.installed { "installed" } else { "missing" },
            if cli.version.is_empty() { "--" } else { &cli.version },
            codex_v,
            oc_v,
            if gcloud_ok { "installed" } else { "not installed" },
            if cli.git_version.is_empty() { "--" } else { &cli.git_version },
            if cli.tmux_available { "available" } else { "subprocess supervision" },
        ));

        let auths = self.runtime.db.list_auth_profiles();
        let online = auths.iter().filter(|a| a.verification_status.is_online()).count();
        let acct_a = auths.iter().find(|a| a.profile_id == "account-a");
        let a_stat = acct_a
            .map(|a| a.verification_status.label())
            .unwrap_or("missing");
        let a_lim = acct_a
            .map(|a| a.compact_limit_summary())
            .unwrap_or_else(|| "-".into());
        let a_min = acct_a
            .and_then(|a| a.min_remaining_percent())
            .map(|m| format!("{m:.0}% min"))
            .unwrap_or_else(|| "n/a".into());
        self.accounts_card_lbl.set_text(&format!(
            "Online Slots : {online}/{}\nAccount A    : {a_stat}\nQuota Limit A: {a_lim} ({a_min})\nAgy Policy   : 1 OS Keyring + B-D ADC",
            auths.len(),
        ));

        let (in_t, out_t, think_t, total_t) = self.runtime.sessions.team_token_totals();
        let guarded = self.runtime.db.get_guarded_profiles();
        let res_pct = self.runtime.db.token_reserve_percent();
        let rec_pct = self.runtime.db.token_recovery_percent();
        self.tokens_card_lbl.set_text(&format!(
            "Team Tokens : {total_t} (In {in_t} / Out {out_t} / Thk {think_t})\nAuto Perm   : {}\nQuota Guard : <={res_pct:.0}% OFF / >={rec_pct:.0}% Open\nGuarded Now : {}",
            if self.runtime.db.is_auto_permission() { "ON" } else { "OFF" },
            if guarded.is_empty() { "none".into() } else { guarded.join(", ") },
        ));

        let proj = self.runtime.db.get_setting_or("project_path", ".");
        self.paths_card_lbl.set_text(&format!(
            "Project  : {proj}\nSQLite   : {}\nWorktrees: {}",
            self.runtime.db.db_path.display(),
            self.runtime.git.worktree_root.display(),
        ));

        let txt = build_diagnostics_txt_report(&self.runtime);
        self.report_tv.buffer().set_text(&txt);
    }
}

// ============================================================================
// 9. ADMIN & AI-TO-AI (A2A) DATA EXCHANGE HUB
// ============================================================================

#[derive(Clone)]
pub struct AdminPage {
    pub root: gtk4::ScrolledWindow,
    runtime: AppRuntime,
    acct_strip: gtk4::Box,
    matrix_box: gtk4::Box,
    from_dd: gtk4::DropDown,
    to_dd: gtk4::DropDown,
    from_ids: Rc<RefCell<Vec<String>>>,
    to_ids: Rc<RefCell<Vec<String>>>,
    filter_dd: gtk4::DropDown,
    filter_ids: Rc<RefCell<Vec<Option<String>>>>,
    a2a_feed_box: gtk4::Box,
    on_open_login: OpenLoginCb,
    on_toast: Rc<dyn Fn(&str)>,
}

impl AdminPage {
    pub fn new(
        runtime: AppRuntime,
        parent_win: libadwaita::ApplicationWindow,
        on_open_login: OpenLoginCb,
        on_open_info: Rc<dyn Fn(InfoTarget)>,
        on_toast: Rc<dyn Fn(&str)>,
    ) -> Self {
        let root = gtk4::ScrolledWindow::builder().hexpand(true).vexpand(true).build();
        let body = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(14)
            .margin_top(16)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        root.set_child(Some(&body));

        // Hero & 1-click Admin A2A Controls
        let hero = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        hero.add_css_class("neo-hero");
        let h_txt = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(3)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .build();
        let h_lbl = gtk4::Label::builder()
            .label("Admin & A2A Exchange")
            .xalign(0.0)
            .build();
        h_lbl.add_css_class("neo-page-header");
        let h_sub = gtk4::Label::builder()
            .label("Account bindings, token-safe state, and live A2A handoffs across active agents.")
            .xalign(0.0)
            .wrap(true)
            .build();
        h_sub.add_css_class("neo-muted");
        h_txt.append(&h_lbl);
        h_txt.append(&h_sub);
        hero.append(&h_txt);

        let a_to_b_btn = make_icon_btn(
            "document-send-symbolic",
            Some("Share A → B"),
            "Send live AI A (Architect / Account A) system, quota & project data packet directly to AI B (Developer)",
            false,
        );
        a_to_b_btn.add_css_class("suggested-action");
        let a_to_all_btn = make_icon_btn(
            "mail-send-symbolic",
            Some("Share A → All"),
            "Broadcast live AI A information packet to all enabled worker AIs (B..N)",
            false,
        );
        let ver_btn = make_icon_btn(
            "view-refresh-symbolic",
            Some("Verify A..N"),
            "Verify all accounts A..N & refresh per-account models",
            false,
        );
        let mgr_btn = make_icon_btn(
            "dialog-information-symbolic",
            Some("Mgr A"),
            "Open full Manager A (Tokens & Quotas) briefing modal",
            false,
        );
        let exp_btn = make_icon_btn(
            "document-save-as-symbolic",
            Some("Export .txt"),
            "Export Admin Accounts (A..N) & AI-to-AI Exchange Log (.txt)",
            false,
        );

        for b in [&a_to_b_btn, &a_to_all_btn, &ver_btn, &mgr_btn, &exp_btn] {
            b.set_valign(gtk4::Align::Center);
            hero.append(b);
        }
        body.append(&hero);

        // Wire quick share helper closure cleanly
        let fire_share_preset = |sender: &'static str, recip: &'static str, btn: &gtk4::Button| {
            let rt_s = runtime.clone();
            let t_s = on_toast.clone();
            btn.connect_clicked(move |b| {
                b.set_sensitive(false);
                let (tx, rx) = async_channel::bounded::<String>(1);
                let rt_i = rt_s.clone();
                rt_s.tokio_rt.spawn(async move {
                    let (_, msg) = rt_i
                        .orchestrator
                        .share_a2a_data(
                            sender,
                            recip,
                            &format!("Admin live handoff packet ({sender} -> {recip})"),
                            true,
                            false,
                        )
                        .await;
                    let _ = tx.send(msg).await;
                });
                let bc = b.clone();
                let tc = t_s.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        bc.set_sensitive(true);
                        tc(&m);
                    }
                });
            });
        };
        fire_share_preset("architect", "developer", &a_to_b_btn);
        fire_share_preset("architect", "all_workers", &a_to_all_btn);

        {
            let rt_v = runtime.clone();
            let t_v = on_toast.clone();
            ver_btn.connect_clicked(move |b| {
                b.set_sensitive(false);
                let (tx, rx) = async_channel::bounded::<(usize, usize)>(1);
                let rt_i = rt_v.clone();
                rt_v.tokio_rt.spawn(async move {
                    let all = rt_i.verify_all_and_models().await;
                    let on = all.iter().filter(|a| a.verification_status.is_online()).count();
                    let _ = tx.send((on, all.len())).await;
                });
                let bc = b.clone();
                let tc = t_v.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok((on, tot)) = rx.recv().await {
                        bc.set_sensitive(true);
                        tc(&format!("Verified accounts: {on}/{tot} online."));
                    }
                });
            });
        }
        {
            let oi = on_open_info;
            mgr_btn.connect_clicked(move |_| oi(InfoTarget::ManagerAgentA));
        }
        {
            let rt_ex = runtime.clone();
            let pw_ex = parent_win;
            let t_ex = on_toast.clone();
            exp_btn.connect_clicked(move |_| {
                let txt = build_a2a_report_txt(&rt_ex);
                save_text_file_dialog(
                    &pw_ex,
                    "Export Admin & A2A Report (.txt)",
                    "neo-a2a-admin-exchange.txt",
                    txt,
                    t_ex.clone(),
                );
            });
        }

        // Section 1: All Accounts Login Strip & Matrix (A, B, C, D... ALL)
        let acct_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        acct_card.add_css_class("neo-card");
        let ac_hdr = gtk4::Label::builder()
            .label("All Account Logins (A · B · C · D · Codex · OpenCode) & Agent Mapping")
            .xalign(0.0)
            .build();
        ac_hdr.add_css_class("neo-section-title");
        acct_card.append(&ac_hdr);

        let acct_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        let strip_sc = gtk4::ScrolledWindow::builder()
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .hexpand(true)
            .build();
        strip_sc.set_child(Some(&acct_strip));
        acct_card.append(&strip_sc);

        let matrix_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        acct_card.append(&matrix_box);
        body.append(&acct_card);

        // Section 2: Interactive AI-to-AI Data Share Composer (supports Agents 1..N dynamically)
        let share_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        share_card.add_css_class("neo-card");
        let sh_hdr = gtk4::Label::builder()
            .label("Send / Share Information Data Between AI Agents (AI A..N)")
            .xalign(0.0)
            .build();
        sh_hdr.add_css_class("neo-section-title");
        share_card.append(&sh_hdr);

        let form_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let from_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let to_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let from_dd = gtk4::DropDown::from_strings(&["From: AI #1"]);
        let to_dd = gtk4::DropDown::from_strings(&["To: All Workers"]);
        let snap_chk = gtk4::CheckButton::with_label("Include System & Account Data");
        snap_chk.set_active(true);
        let exec_chk = gtk4::CheckButton::with_label("Execute Target AI");
        exec_chk.set_active(false);
        let msg_entry = gtk4::Entry::builder()
            .placeholder_text("Write instructions, context, or shared information packet for target AI (including Agent 5+)...")
            .hexpand(true)
            .build();
        let send_btn = make_icon_btn(
            "document-send-symbolic",
            Some("Share Info"),
            "Record & share AI-to-AI information packet",
            false,
        );
        send_btn.add_css_class("suggested-action");

        let opts_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 14);
        opts_row.append(&snap_chk);
        opts_row.append(&exec_chk);

        form_row.append(&from_dd);
        form_row.append(&to_dd);
        form_row.append(&msg_entry);
        form_row.append(&send_btn);
        share_card.append(&form_row);
        share_card.append(&opts_row);
        body.append(&share_card);

        {
            let rt_sd = runtime.clone();
            let t_sd = on_toast.clone();
            let fdd = from_dd.clone();
            let fids_c = from_ids.clone();
            let tdd = to_dd.clone();
            let tids_c = to_ids.clone();
            let sch = snap_chk.clone();
            let ech = exec_chk.clone();
            let ent = msg_entry.clone();
            let do_share: Rc<dyn Fn(&gtk4::Button)> = Rc::new(move |btn| {
                let text = ent.text().trim().to_string();
                let snap = sch.is_active();
                if text.is_empty() && !snap {
                    t_sd("Enter information text or enable Include System & Account Data.");
                    return;
                }
                let sender = fids_c
                    .borrow()
                    .get(fdd.selected() as usize)
                    .cloned()
                    .unwrap_or_else(|| "architect".into());
                let recip = tids_c
                    .borrow()
                    .get(tdd.selected() as usize)
                    .cloned()
                    .unwrap_or_else(|| "developer".into());
                let exec = ech.is_active();
                ent.set_text("");
                btn.set_sensitive(false);
                let (tx, rx) = async_channel::bounded::<String>(1);
                let rt_i = rt_sd.clone();
                rt_sd.tokio_rt.spawn(async move {
                    let (_, m) = rt_i
                        .orchestrator
                        .share_a2a_data(&sender, &recip, &text, snap, exec)
                        .await;
                    let _ = tx.send(m).await;
                });
                let bc = btn.clone();
                let tc = t_sd.clone();
                gtk4::glib::spawn_future_local(async move {
                    if let Ok(m) = rx.recv().await {
                        bc.set_sensitive(true);
                        tc(&m);
                    }
                });
            });
            let ds1 = do_share.clone();
            send_btn.connect_clicked(move |b| ds1(b));
            let sb_c = send_btn.clone();
            let ds2 = do_share;
            msg_entry.connect_activate(move |_| ds2(&sb_c));
        }

        // Section 3: Live AI-to-AI Exchanged Data Feed
        let feed_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        feed_card.add_css_class("neo-card");
        let feed_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let fd_hdr = gtk4::Label::builder()
            .label("AI-to-AI Exchanged Information Feed (Expandable Shared Packets)")
            .xalign(0.0)
            .hexpand(true)
            .build();
        fd_hdr.add_css_class("neo-section-title");
        let filter_ids: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(vec![None]));
        let filter_dd = gtk4::DropDown::from_strings(&["All AI Exchange"]);
        feed_hdr_row.append(&fd_hdr);
        feed_hdr_row.append(&filter_dd);
        feed_card.append(&feed_hdr_row);

        let a2a_feed_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        feed_card.append(&a2a_feed_box);
        body.append(&feed_card);

        let page = Self {
            root,
            runtime,
            acct_strip,
            matrix_box,
            from_dd,
            to_dd,
            from_ids,
            to_ids,
            filter_dd: filter_dd.clone(),
            filter_ids,
            a2a_feed_box,
            on_open_login,
            on_toast,
        };
        page.rebuild();

        let p_flt = page.clone();
        filter_dd.connect_selected_notify(move |_| p_flt.rebuild());

        page
    }

    pub fn sync_agent_selectors(&self) {
        let agents = self.runtime.db.list_agent_profiles();
        let prev_from = self
            .from_ids
            .borrow()
            .get(self.from_dd.selected() as usize)
            .cloned();
        let prev_to = self
            .to_ids
            .borrow()
            .get(self.to_dd.selected() as usize)
            .cloned();
        let prev_flt = self
            .filter_ids
            .borrow()
            .get(self.filter_dd.selected() as usize)
            .cloned()
            .unwrap_or(None);

        let mut f_ids: Vec<String> = Vec::new();
        let mut f_lbls: Vec<String> = Vec::new();
        let mut t_ids: Vec<String> = vec!["all_workers".into(), "all".into()];
        let mut t_lbls: Vec<String> = vec![
            "To: All Workers (B..N)".into(),
            "To: All AI (A..N)".into(),
        ];
        let mut flt_ids: Vec<Option<String>> = vec![None];
        let mut flt_lbls: Vec<String> = vec!["All AI Exchange".into()];

        for ag in &agents {
            let slot = self
                .runtime
                .db
                .get_auth_profile(&ag.auth_profile_id)
                .map(|p| account_slot_short_badge(&p))
                .unwrap_or_else(|| "?".into());
            f_ids.push(ag.agent_id.clone());
            f_lbls.push(format!("From: AI #{pos} [{slot}]", pos = ag.position));
            t_ids.push(ag.agent_id.clone());
            t_lbls.push(format!(
                "To: AI #{pos} [{slot}] {}",
                ag.display_name,
                pos = ag.position
            ));
            flt_ids.push(Some(ag.agent_id.clone()));
            flt_lbls.push(format!("AI #{} ({})", ag.position, ag.display_name));
        }
        f_ids.push("admin".into());
        f_lbls.push("From: Admin".into());
        flt_ids.push(Some("admin".into()));
        flt_lbls.push("Admin".into());

        if *self.from_ids.borrow() != f_ids {
            let refs: Vec<&str> = f_lbls.iter().map(String::as_str).collect();
            self.from_dd.set_model(Some(&gtk4::StringList::new(&refs)));
            *self.from_ids.borrow_mut() = f_ids.clone();
            if let Some(id) = prev_from
                && let Some(pos) = f_ids.iter().position(|x| x == &id)
            {
                self.from_dd.set_selected(pos as u32);
            }
        }
        if *self.to_ids.borrow() != t_ids {
            let refs: Vec<&str> = t_lbls.iter().map(String::as_str).collect();
            self.to_dd.set_model(Some(&gtk4::StringList::new(&refs)));
            *self.to_ids.borrow_mut() = t_ids.clone();
            if let Some(pos) = prev_to
                .and_then(|id| t_ids.iter().position(|x| x == &id))
                .or_else(|| t_ids.iter().position(|id| id == "developer"))
            {
                self.to_dd.set_selected(pos as u32);
            }
        }
        if *self.filter_ids.borrow() != flt_ids {
            let refs: Vec<&str> = flt_lbls.iter().map(String::as_str).collect();
            self.filter_dd.set_model(Some(&gtk4::StringList::new(&refs)));
            *self.filter_ids.borrow_mut() = flt_ids.clone();
            if let Some(pos) = flt_ids.iter().position(|x| *x == prev_flt) {
                self.filter_dd.set_selected(pos as u32);
            }
        }
    }

    pub fn rebuild(&self) {
        self.sync_agent_selectors();
        rebuild_account_login_strip(&self.acct_strip, &self.runtime, self.on_open_login.clone());

        let auths = self.runtime.db.list_auth_profiles();
        let agents = self.runtime.db.list_agent_profiles();
        let states = self.runtime.sessions.list_states();

        clear_box(&self.matrix_box);
        for ap in &auths {
            let slot = account_slot_short_badge(ap);
            let online = ap.verification_status.is_online();
            let bound: Vec<_> = agents
                .iter()
                .filter(|a| a.auth_profile_id == ap.profile_id)
                .collect();

            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row.add_css_class("neo-card-subtle");

            let slot_pill = make_pill(
                &format!("Slot {slot}"),
                if online { "pill-verified" } else { "pill-paused" },
            );
            let name_str = if ap.account_hint.is_empty() {
                format!("{} ({})", ap.name, ap.auth_mode.label())
            } else {
                format!("{} • {} ({})", ap.name, ap.account_hint, ap.auth_mode.label())
            };
            let title_col = gtk4::Box::builder()
                .orientation(gtk4::Orientation::Vertical)
                .spacing(2)
                .hexpand(true)
                .build();
            let t_lbl = gtk4::Label::builder().label(name_str).xalign(0.0).build();
            t_lbl.add_css_class("neo-section-title");

            let ag_desc = if bound.is_empty() {
                "No agent bound yet".into()
            } else {
                bound
                    .iter()
                    .map(|ag| {
                        let st = states.iter().find(|s| s.agent_id == ag.agent_id);
                        let tok = st.map(|s| s.total_tokens).unwrap_or(0);
                        let st_lbl = st.map(|s| s.status.label()).unwrap_or("Stopped");
                        format!(
                            "#{} {} [{} • {} • {} tok • {}]",
                            ag.position,
                            ag.role.short_name(),
                            ag.provider.as_str(),
                            if ag.model.is_empty() { "default" } else { &ag.model },
                            format_token_count(tok),
                            st_lbl
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("  |  ")
            };
            let sub_lbl = gtk4::Label::builder()
                .label(format!("Agents: {ag_desc}  |  Quota: {}", ap.compact_limit_summary()))
                .xalign(0.0)
                .wrap(true)
                .build();
            sub_lbl.add_css_class("neo-mono");
            title_col.append(&t_lbl);
            title_col.append(&sub_lbl);

            let st_cls = match ap.verification_status {
                AuthVerificationStatus::Verified | AuthVerificationStatus::SharedKeyring => "pill-verified",
                AuthVerificationStatus::RateLimited => "pill-ratelimit",
                AuthVerificationStatus::Failed => "pill-error",
                AuthVerificationStatus::Unverified => "pill-unverified",
            };
            let st_pill = make_pill(ap.verification_status.login_done_label(), st_cls);

            let first_ag = bound.first().map(|a| a.agent_id.clone());
            let login_btn = make_icon_btn(
                if online { "object-select-symbolic" } else { "dialog-password-symbolic" },
                Some(if online { "Manage" } else { "Login" }),
                "Sign in, verify, or switch account for this slot",
                true,
            );
            if !online {
                login_btn.add_css_class("suggested-action");
            }
            let pid_c = ap.profile_id.clone();
            let ol_c = self.on_open_login.clone();
            login_btn.connect_clicked(move |_| ol_c(first_ag.as_deref(), Some(&pid_c)));

            row.append(&slot_pill);
            row.append(&title_col);
            row.append(&st_pill);
            row.append(&login_btn);
            self.matrix_box.append(&row);
        }

        // Rebuild A2A Feed
        clear_box(&self.a2a_feed_box);
        let msgs = self.runtime.db.list_a2a_messages(None, None, 60);
        let target_agent = self
            .filter_ids
            .borrow()
            .get(self.filter_dd.selected() as usize)
            .cloned()
            .unwrap_or(None);
        let filtered: Vec<A2AMessage> = msgs
            .into_iter()
            .rev()
            .filter(|m| {
                target_agent.as_deref().is_none_or(|aid| {
                    m.sender_agent_id == aid
                        || m.recipient_agent_id == aid
                        || m.recipient_agent_id == "all"
                })
            })
            .take(30)
            .collect();

        if filtered.is_empty() {
            let empty = gtk4::Label::builder()
                .label("No AI-to-AI packets matching filter yet. Click 'Share A → B' above to exchange a live system packet.")
                .xalign(0.0)
                .wrap(true)
                .build();
            empty.add_css_class("neo-muted");
            self.a2a_feed_box.append(&empty);
            return;
        }

        let rt_r = self.runtime.clone();
        let t_r = self.on_toast.clone();
        let relay_cb: Rc<dyn Fn(&A2AMessage)> = Rc::new(move |m| {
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
                let (_, msg) = rt_i
                    .orchestrator
                    .share_a2a_data(
                        &next_sender,
                        &next_target,
                        &format!("[Relayed from {}] {}", mc.sender_agent_id, mc.details),
                        true,
                        false,
                    )
                    .await;
                let _ = tx.send(msg).await;
            });
            let tc = t_r.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(r) = rx.recv().await {
                    tc(&r);
                }
            });
        });

        // Verify `status_pill_class` import stays used if needed or remove unused warning
        let _ = status_pill_class;
        for (i, m) in filtered.into_iter().enumerate() {
            self.a2a_feed_box.append(&build_a2a_exchange_card(
                &m,
                &agents,
                &auths,
                i < 3,
                Some(relay_cb.clone()),
            ));
        }
    }
}
