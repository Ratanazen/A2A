//! Reusable CRUD (Edit / Update / Delete) and detailed Info inspector modals
//! across Agents, Accounts, Tasks, and Projects.

use crate::cli_adapter::detect_installed_providers;
use crate::models::{
    AgentRole, AiProvider, AuthMode, CliMode, EffortLevel, TaskPriority, TaskRecord, TaskStatus,
    format_token_count, new_id, now_ts,
};
use crate::runtime::AppRuntime;
use crate::ui::widgets::{
    OpenLoginCb, build_diagnostics_txt_report, make_icon_btn, make_pill, save_text_file_dialog,
};
use chrono::{DateTime, Local};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum InfoTarget {
    Agent(String),
    Account(String),
    Task(String),
    Project(String),
    ManagerAgentA,
}

fn fmt_ts(ts: f64) -> String {
    if ts <= 0.0 {
        return "n/a".into();
    }
    DateTime::from_timestamp(ts as i64, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "n/a".into())
}

fn fmt_ts_opt(ts: Option<f64>) -> String {
    ts.map(fmt_ts).unwrap_or_else(|| "n/a".into())
}

fn add_info_row(grid: &gtk4::Grid, row: i32, key: &str, val: &str) {
    let k = gtk4::Label::builder()
        .label(key)
        .xalign(0.0)
        .yalign(0.0)
        .width_chars(20)
        .build();
    k.add_css_class("neo-muted");
    let v = gtk4::Label::builder()
        .label(val)
        .xalign(0.0)
        .yalign(0.0)
        .hexpand(true)
        .wrap(true)
        .selectable(true)
        .build();
    v.add_css_class("neo-mono");
    grid.attach(&k, 0, row, 1, 1);
    grid.attach(&v, 1, row, 1, 1);
}

fn make_sticky_modal(
    parent: &impl IsA<gtk4::Window>,
    title: &str,
    w: i32,
    h: i32,
) -> (libadwaita::Window, gtk4::Box, gtk4::Box) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(w)
        .default_height(h)
        .title(title)
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    let root_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let scroll = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .build();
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
    root_vbox.append(&footer);

    toolbar.set_content(Some(&root_vbox));
    win.set_content(Some(&toolbar));
    (win, body, footer)
}

// ============================================================================
// 1. SHOW INFORMATION MODAL (Agent / Account / Task / Project)
// ============================================================================

pub fn open_info_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    target: InfoTarget,
    on_edit: Option<Rc<dyn Fn()>>,
) {
    let title = match &target {
        InfoTarget::Agent(_) => "Agent Information & Runtime Telemetry",
        InfoTarget::Account(_) => "Account Information & Isolation Status",
        InfoTarget::Task(_) => "Task Information & Execution History",
        InfoTarget::Project(_) => "Project Information & Git Inspection",
        InfoTarget::ManagerAgentA => "Manager Briefing for Agent A — Tokens, Limits & Team Info",
    };
    let (win, body, footer) = make_sticky_modal(parent, title, 760, 660);

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");
    let grid = gtk4::Grid::builder().column_spacing(14).row_spacing(7).build();
    let mut r = 0;

    match target {
        InfoTarget::Agent(aid) => {
            if let Some(p) = runtime.db.get_agent_profile(&aid) {
                let st = runtime.sessions.get_state(&aid);
                let acct = runtime.db.get_auth_profile(&p.auth_profile_id);
                let ver = match p.provider {
                    AiProvider::Agy => runtime.auth.backend_version_label(AuthMode::OsKeyring),
                    AiProvider::Codex => runtime.auth.backend_version_label(AuthMode::CodexHome),
                    AiProvider::OpenCode => runtime.auth.backend_version_label(AuthMode::OpenCodeHome),
                    _ => p.cli_binary.clone(),
                };
                let resolved_bin = crate::auth::which_binary(if p.cli_binary.trim().is_empty() {
                    p.provider.default_binary()
                } else {
                    p.cli_binary.trim()
                })
                .map(|pb| pb.to_string_lossy().into_owned())
                .unwrap_or_else(|| "not found on PATH".into());
                let auto_perm = runtime.db.is_auto_permission();

                let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let h = gtk4::Label::builder()
                    .label(format!("#{} {} [{}]", p.position, p.display_name, p.provider.label()))
                    .xalign(0.0)
                    .hexpand(true)
                    .build();
                h.add_css_class("neo-section-title");
                top.append(&h);
                top.append(&make_pill(
                    st.status.label(),
                    crate::ui::widgets::status_pill_class(st.status),
                ));
                card.append(&top);

                add_info_row(&grid, r, "Agent ID:", &p.agent_id);
                r += 1;
                add_info_row(&grid, r, "Role & Position:", &format!("{} (Position #{})", p.role.short_name(), p.position));
                r += 1;
                add_info_row(&grid, r, "Kind:", if p.is_custom { "Custom Agent (Deletable)" } else { "Core Team Agent (1–4)" });
                r += 1;
                add_info_row(&grid, r, "Provider & CLI:", &format!("{} ({}) • {}", p.provider.label(), resolved_bin, ver));
                r += 1;
                add_info_row(&grid, r, "Model & Effort:", &format!("{}  •  Effort: {}", if p.model.is_empty() { "(CLI default)" } else { &p.model }, p.effort.as_str()));
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Permission Mode:",
                    &format!(
                        "Agent CLI Mode: {}  |  Global Auto Permission: {}",
                        p.cli_mode.as_str(),
                        if auto_perm { "ON (Auto-Approve)" } else { "OFF (Manual Gates)" }
                    ),
                );
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Bound Account:",
                    &match acct {
                        Some(a) => format!(
                            "{} ({}) — {} [{}] {}",
                            a.name,
                            a.profile_id,
                            a.verification_status.label(),
                            a.auth_mode.label(),
                            if a.account_hint.is_empty() { String::new() } else { format!("• Hint: {}", a.account_hint) }
                        ),
                        None => p.auth_profile_id.clone(),
                    },
                );
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Flags:",
                    &format!(
                        "Enabled: {}  |  Sandbox: {}  |  Isolate Worktree: {}  |  Extra Args: {}",
                        p.enabled,
                        p.sandbox,
                        p.isolate_worktree,
                        if p.extra_args.is_empty() { "none" } else { &p.extra_args }
                    ),
                );
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Runtime Stats:",
                    &format!(
                        "PID: {}  |  Done Tasks: {}  |  Tokens: {} (in {}, out {}, think {})",
                        st.pid.map(|x| x.to_string()).unwrap_or_else(|| "none".into()),
                        st.completed_tasks_count,
                        st.total_tokens,
                        st.input_tokens,
                        st.output_tokens,
                        st.thinking_tokens
                    ),
                );
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Active Task:",
                    &st.current_task_id
                        .as_deref()
                        .map(|id| format!("{id} — {}", st.current_task_title))
                        .unwrap_or_else(|| "Idle".into()),
                );
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Worktree:",
                    &if st.worktree_path.is_empty() {
                        "Main / Pending assignment".into()
                    } else {
                        format!("{} ({})", st.worktree_branch, st.worktree_path)
                    },
                );
                r += 1;
                if !st.last_error.is_empty() {
                    add_info_row(&grid, r, "Last Error:", &st.last_error);
                    r += 1;
                }
                add_info_row(
                    &grid,
                    r,
                    "System Instructions:",
                    if p.system_instructions.is_empty() { "(none)" } else { &p.system_instructions },
                );
                card.append(&grid);
            } else {
                card.append(&gtk4::Label::new(Some("Agent profile not found.")));
            }
        }
        InfoTarget::Account(pid) => {
            if let Some(a) = runtime.db.get_auth_profile(&pid) {
                let bound_agents: Vec<String> = runtime
                    .db
                    .list_agent_profiles()
                    .into_iter()
                    .filter(|ag| ag.auth_profile_id == a.profile_id)
                    .map(|ag| format!("#{} {} [{}]", ag.position, ag.display_name, ag.provider.as_str()))
                    .collect();

                let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let h = gtk4::Label::builder()
                    .label(format!("{} ({})", a.name, a.profile_id))
                    .xalign(0.0)
                    .hexpand(true)
                    .build();
                h.add_css_class("neo-section-title");
                top.append(&h);
                top.append(&make_pill(
                    a.verification_status.label(),
                    crate::ui::widgets::auth_pill_class(a.verification_status),
                ));
                card.append(&top);

                add_info_row(&grid, r, "Profile ID:", &a.profile_id);
                r += 1;
                add_info_row(&grid, r, "Email / Hint:", if a.account_hint.is_empty() { "(none)" } else { &a.account_hint });
                r += 1;
                add_info_row(&grid, r, "Auth Backend:", &format!("{} ({})", a.auth_mode.label(), runtime.auth.backend_version_label(a.auth_mode)));
                r += 1;
                add_info_row(&grid, r, "Status Label:", &format!("{}  ({})", a.verification_status.login_done_label(), a.verification_status.as_str()));
                r += 1;
                add_info_row(&grid, r, "Isolated Dir:", if a.gcloud_config_dir.is_empty() { "(host default / N/A)" } else { &a.gcloud_config_dir });
                r += 1;
                add_info_row(&grid, r, "ADC JSON Path:", if a.adc_credentials_path.is_empty() { "(none)" } else { &a.adc_credentials_path });
                r += 1;
                add_info_row(&grid, r, "GCP Project ID:", if a.gcp_project_id.is_empty() { "(none)" } else { &a.gcp_project_id });
                r += 1;
                add_info_row(&grid, r, "Last Verified:", &fmt_ts_opt(a.last_verified_at));
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Bound Agents:",
                    &if bound_agents.is_empty() { "None assigned".into() } else { bound_agents.join("\n") },
                );
                r += 1;
                if !a.last_error.is_empty() {
                    add_info_row(&grid, r, "Last Error:", &a.last_error);
                    r += 1;
                }
                if !a.quota_buckets.is_empty() {
                    let qb: Vec<String> = a
                        .quota_buckets
                        .iter()
                        .map(|q| {
                            format!(
                                "{} ({}) — {:.0}% remaining, resets: {}",
                                if q.name.is_empty() { &q.bucket_id } else { &q.name },
                                q.window,
                                q.remaining_fraction * 100.0,
                                if q.reset_time.is_empty() { "n/a" } else { &q.reset_time }
                            )
                        })
                        .collect();
                    add_info_row(&grid, r, "Quota Buckets:", &qb.join("\n"));
                    r += 1;
                }
                add_info_row(&grid, r, "Notes:", if a.notes.is_empty() { "(none)" } else { &a.notes });
                card.append(&grid);
            } else {
                card.append(&gtk4::Label::new(Some("Account profile not found.")));
            }
        }
        InfoTarget::Task(tid) => {
            if let Some(t) = runtime.db.get_task(&tid) {
                let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let h = gtk4::Label::builder()
                    .label(format!("{}  •  {}", t.task_id, t.title))
                    .xalign(0.0)
                    .hexpand(true)
                    .wrap(true)
                    .build();
                h.add_css_class("neo-section-title");
                top.append(&h);
                let cls = match t.status {
                    TaskStatus::Completed => "pill-verified",
                    TaskStatus::Running => "pill-running",
                    TaskStatus::Failed | TaskStatus::TimedOut => "pill-error",
                    TaskStatus::AwaitingApproval => "pill-paused",
                    _ => "pill-idle",
                };
                top.append(&make_pill(t.status.as_str(), cls));
                card.append(&top);

                add_info_row(&grid, r, "Task ID:", &t.task_id);
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Owner / Role:",
                    &format!(
                        "{}  •  Role: {}",
                        if t.owner_agent_id.is_empty() { "(role pool)" } else { &t.owner_agent_id },
                        t.target_role.short_name()
                    ),
                );
                r += 1;
                add_info_row(&grid, r, "Priority & Gate:", &format!("{}  |  Require Approval Gate: {}", t.priority, t.require_approval));
                r += 1;
                add_info_row(&grid, r, "Timeout & Retries:", &format!("{}s  |  Retries: {}/{}", t.timeout_seconds, t.retry_count, t.max_retries));
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Workflow:",
                    &format!(
                        "{} (Stage: {})",
                        t.workflow_id.as_deref().unwrap_or("Standalone"),
                        if t.workflow_stage.is_empty() { "direct" } else { &t.workflow_stage }
                    ),
                );
                r += 1;
                add_info_row(&grid, r, "Project Path:", if t.project_path.is_empty() { "(default active)" } else { &t.project_path });
                r += 1;
                add_info_row(&grid, r, "Worktree Path:", if t.worktree_path.is_empty() { "(none)" } else { &t.worktree_path });
                r += 1;
                let dep_lines: Vec<String> = t
                    .dependencies
                    .iter()
                    .map(|did| {
                        runtime
                            .db
                            .get_task(did)
                            .map(|dt| format!("{did} — {} ({})", dt.title, dt.status.as_str()))
                            .unwrap_or_else(|| did.clone())
                    })
                    .collect();
                add_info_row(&grid, r, "Dependencies:", &if dep_lines.is_empty() { "None".into() } else { dep_lines.join("\n") });
                r += 1;
                add_info_row(
                    &grid,
                    r,
                    "Timestamps:",
                    &format!(
                        "Created: {}\nUpdated: {}\nStarted: {}\nCompleted: {}",
                        fmt_ts(t.created_at),
                        fmt_ts(t.updated_at),
                        fmt_ts_opt(t.started_at),
                        fmt_ts_opt(t.completed_at)
                    ),
                );
                r += 1;
                add_info_row(&grid, r, "Instructions:", &t.description);
                r += 1;
                if !t.shared_instructions.is_empty() {
                    add_info_row(&grid, r, "Shared Rules:", &t.shared_instructions);
                    r += 1;
                }
                if !t.acceptance_criteria.is_empty() {
                    add_info_row(&grid, r, "Acceptance:", &t.acceptance_criteria);
                    r += 1;
                }
                if !t.result_summary.is_empty() {
                    add_info_row(&grid, r, "Result Summary:", &t.result_summary);
                    r += 1;
                }
                if !t.error_message.is_empty() {
                    add_info_row(&grid, r, "Error:", &t.error_message);
                }
                card.append(&grid);
            } else {
                card.append(&gtk4::Label::new(Some("Task not found.")));
            }
        }
        InfoTarget::Project(pid_or_path) => {
            let proj_opt = runtime
                .db
                .get_project(&pid_or_path)
                .or_else(|| runtime.db.get_project_by_path(&pid_or_path));
            let active_path = runtime.db.get_setting_or("project_path", ".");
            let path = proj_opt
                .as_ref()
                .map(|p| p.path.clone())
                .unwrap_or_else(|| active_path.clone());
            let ws = runtime.git.inspect_workspace(&path);
            let is_active = ws.project_path == active_path || path == active_path;

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let h = gtk4::Label::builder()
                .label(proj_opt.as_ref().map(|p| p.name.as_str()).unwrap_or(&ws.project_name))
                .xalign(0.0)
                .hexpand(true)
                .build();
            h.add_css_class("neo-section-title");
            top.append(&h);
            top.append(&make_pill(
                if is_active { "ACTIVE WORKSPACE" } else { "BOOKMARK" },
                if is_active { "pill-verified" } else { "pill-idle" },
            ));
            card.append(&top);

            if let Some(ref pr) = proj_opt {
                add_info_row(&grid, r, "Project ID:", &pr.project_id);
                r += 1;
                add_info_row(&grid, r, "Added / Opened:", &format!("{}  /  {}", fmt_ts(pr.added_at), fmt_ts(pr.last_opened_at)));
                r += 1;
                if !pr.description.is_empty() {
                    add_info_row(&grid, r, "Description:", &pr.description);
                    r += 1;
                }
            }
            add_info_row(&grid, r, "Directory Path:", &ws.project_path);
            r += 1;
            add_info_row(&grid, r, "Exists / Git Repo:", &format!("Exists: {}  |  Git Repo: {}  |  Commits: {}", ws.exists, ws.is_git_repo, ws.has_commits));
            r += 1;
            add_info_row(&grid, r, "Branch & HEAD:", &format!("{}  (HEAD: {})", if ws.branch.is_empty() { "--" } else { &ws.branch }, if ws.head_commit.is_empty() { "unborn" } else { &ws.head_commit }));
            r += 1;
            add_info_row(&grid, r, "Last Commit:", &ws.last_commit_info);
            r += 1;
            let dirty_preview = if ws.dirty_files.is_empty() {
                "None (clean)".into()
            } else {
                ws.dirty_files.iter().take(15).cloned().collect::<Vec<_>>().join("\n")
            };
            add_info_row(&grid, r, &format!("Dirty Files ({}):", ws.dirty_files.len()), &dirty_preview);
            r += 1;
            let unt_preview = if ws.untracked_files.is_empty() {
                "None".into()
            } else {
                ws.untracked_files.iter().take(15).cloned().collect::<Vec<_>>().join("\n")
            };
            add_info_row(&grid, r, &format!("Untracked ({}):", ws.untracked_files.len()), &unt_preview);
            r += 1;
            let wts = runtime.git.list_managed_worktrees(Path::new(&path));
            let wt_str = if wts.is_empty() {
                "None".into()
            } else {
                wts.iter()
                    .map(|w| format!("{} [{}] ({})", w.agent_id, w.branch, w.path))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            add_info_row(&grid, r, &format!("Worktrees ({}):", wts.len()), &wt_str);
            r += 1;
            let invs = runtime.db.list_work_invites(proj_opt.as_ref().map(|p| p.project_id.as_str()));
            let inv_str = if invs.is_empty() {
                "No invites for this project".into()
            } else {
                invs.iter()
                    .map(|i| format!("{} — {} ({})", i.agent_id, i.role.short_name(), i.status.label()))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            add_info_row(&grid, r, &format!("Work Invites ({}):", invs.len()), &inv_str);
            card.append(&grid);
        }
        InfoTarget::ManagerAgentA => {
            let (in_t, out_t, think_t, total_t) = runtime.sessions.team_token_totals();
            let acct_a = runtime.db.get_auth_profile("account-a");
            let states = runtime.sessions.list_states();
            let agents = runtime.db.list_agent_profiles();
            let briefing = runtime.sessions.manager_briefing();

            let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let h = gtk4::Label::builder()
                .label("Manager Briefing -> Agent 1 (Architect • Account A)")
                .xalign(0.0)
                .hexpand(true)
                .build();
            h.add_css_class("neo-section-title");
            top.append(&h);
            top.append(&make_pill(
                &format!("Total Tokens: {}", format_token_count(total_t)),
                "pill-running",
            ));
            if let Some(ref a) = acct_a {
                top.append(&make_pill(
                    &format!("Limit A: {}", a.compact_limit_summary()),
                    crate::ui::widgets::auth_pill_class(a.verification_status),
                ));
            }
            card.append(&top);

            add_info_row(
                &grid,
                r,
                "Grand Token Total:",
                &format!(
                    "{total_t} total  (Input: {in_t}  •  Output: {out_t}  •  Thinking: {think_t})"
                ),
            );
            r += 1;
            let gp = runtime.db.get_guarded_profiles();
            add_info_row(
                &grid,
                r,
                "Quota Reserve Guard:",
                &format!(
                    "Auto OFF at <= {:.0}%  |  Auto-Open at >= {:.0}%  |  Currently Guarded: {}",
                    runtime.db.token_reserve_percent(),
                    runtime.db.token_recovery_percent(),
                    if gp.is_empty() { "None (Normal)" } else { "Active Guard" }
                ),
            );
            r += 1;
            let per_ag_lines: Vec<String> = agents
                .iter()
                .map(|ag| {
                    let st = states.iter().find(|s| s.agent_id == ag.agent_id);
                    let tok = st.map(|s| s.total_tokens).unwrap_or(0);
                    let in_a = st.map(|s| s.input_tokens).unwrap_or(0);
                    let out_a = st.map(|s| s.output_tokens).unwrap_or(0);
                    let done = st.map(|s| s.completed_tasks_count).unwrap_or(0);
                    format!(
                        "#{} {} [{}] — {} tokens (in {in_a} / out {out_a}), {} done",
                        ag.position,
                        ag.display_name,
                        ag.provider.as_str(),
                        tok,
                        done
                    )
                })
                .collect();
            add_info_row(&grid, r, "Tokens by Agent:", &per_ag_lines.join("\n"));
            card.append(&grid);

            // Live Account A Quota Limit Bars
            let quota_card = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            quota_card.add_css_class("neo-card-subtle");
            let qh = gtk4::Label::builder()
                .label("Account A (Manager) Quota Limits & Reset Times:")
                .xalign(0.0)
                .build();
            qh.add_css_class("neo-section-title");
            quota_card.append(&qh);
            if let Some(ref a) = acct_a
                && !a.quota_buckets.is_empty()
            {
                for b in &a.quota_buckets {
                    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                    let nl = gtk4::Label::builder()
                        .label(format!("{} [{}]", b.name, b.window))
                        .xalign(0.0)
                        .hexpand(true)
                        .build();
                    let pl = gtk4::Label::builder()
                        .label(format!(
                            "{:.1}% left  •  resets {}",
                            b.remaining_percent(),
                            if b.reset_time.is_empty() { "n/a" } else { &b.reset_time }
                        ))
                        .build();
                    pl.add_css_class("neo-mono");
                    row.append(&nl);
                    row.append(&pl);
                    quota_card.append(&row);
                    let bar = gtk4::ProgressBar::new();
                    bar.set_fraction(b.remaining_fraction.clamp(0.0, 1.0));
                    quota_card.append(&bar);
                }
            } else {
                let emp = gtk4::Label::builder()
                    .label("No quota limit buckets loaded yet. Click 'Refresh Limits' below to query `agy usage --json`.")
                    .wrap(true)
                    .xalign(0.0)
                    .build();
                emp.add_css_class("neo-muted");
                quota_card.append(&emp);
            }
            card.append(&quota_card);

            // Full Manager Briefing (automatically injected into Agent A prompts)
            let br_hdr = gtk4::Label::builder()
                .label("Full Manager Briefing Sent to Agent A (Auto-injected on every Architect/Account A run):")
                .xalign(0.0)
                .wrap(true)
                .build();
            br_hdr.add_css_class("neo-section-title");
            card.append(&br_hdr);
            let br_tv = gtk4::TextView::builder()
                .editable(false)
                .wrap_mode(gtk4::WrapMode::WordChar)
                .top_margin(6)
                .bottom_margin(6)
                .build();
            br_tv.add_css_class("neo-terminal");
            br_tv.buffer().set_text(&briefing);
            let br_sc = gtk4::ScrolledWindow::builder()
                .min_content_height(190)
                .max_content_height(260)
                .build();
            br_sc.set_child(Some(&br_tv));
            card.append(&br_sc);

            // Footer extra buttons specifically for Agent A Manager Briefing
            let ref_btn = make_icon_btn(
                "view-refresh-symbolic",
                Some("Refresh"),
                "Refresh live quota limits & tokens",
                false,
            );
            let rt_rf = runtime.clone();
            let w_rf = win.clone();
            let oe_rf = on_edit.clone();
            ref_btn.connect_clicked(move |b| {
                b.set_sensitive(false);
                crate::ui::widgets::set_icon_btn(b, "view-refresh-symbolic", Some("..."), "Refreshing...");
                let (tx, rx) = async_channel::bounded::<()>(1);
                let rt_i = rt_rf.clone();
                rt_rf.tokio_rt.spawn(async move {
                    let _ = rt_i.verify_all_and_models().await;
                    let _ = rt_i.sessions.evaluate_quota_reserve_and_recovery().await;
                    let _ = tx.send(()).await;
                });
                let rt_ui = rt_rf.clone();
                let w_ui = w_rf.clone();
                let oe_ui = oe_rf.clone();
                gtk4::glib::spawn_future_local(async move {
                    let _ = rx.recv().await;
                    let parent_opt = w_ui.transient_for();
                    w_ui.close();
                    if let Some(p_ui) = parent_opt {
                        open_info_dialog(&p_ui, rt_ui, InfoTarget::ManagerAgentA, oe_ui);
                    }
                });
            });
            footer.append(&ref_btn);

            let exp_txt_btn = make_icon_btn(
                "document-save-as-symbolic",
                Some("Export .txt"),
                "Export Manager Briefing & Token/Limit Diagnostics as .txt",
                false,
            );
            let rt_ex = runtime.clone();
            let w_ex = win.clone();
            exp_txt_btn.connect_clicked(move |_| {
                let report = build_diagnostics_txt_report(&rt_ex);
                let rt_t = rt_ex.clone();
                save_text_file_dialog(
                    &w_ex,
                    "Export Manager Briefing (.txt)",
                    "neo-a2a-manager-report.txt",
                    report,
                    Rc::new(move |msg| {
                        rt_t.bus.publish(crate::events::AppEvent::SystemAlert {
                            level: "info".into(),
                            message: msg.to_string(),
                        });
                    }),
                );
            });
            footer.append(&exp_txt_btn);

            let send_btn = make_icon_btn(
                "document-send-symbolic",
                Some("Send to Agent A"),
                "Queue Manager Briefing task directly to Agent A (architect)",
                false,
            );
            let rt_sd = runtime.clone();
            let br_sd = briefing.clone();
            send_btn.connect_clicked(move |b| {
                let proj = rt_sd.db.get_setting_or("project_path", ".");
                let t = TaskRecord {
                    task_id: new_id("TSK"),
                    title: "Manager Status Review: Tokens, Quotas & Team Sync".into(),
                    description: format!(
                        "Review the live Manager Briefing below (team tokens, quota limits, active agents, tasks, and workspace status) and provide a concise coordination summary / next-step plan:\n\n{br_sd}"
                    ),
                    shared_instructions: "Follow workspace rules. Do not modify files or expose secrets.".into(),
                    acceptance_criteria: "Concise manager status summary produced cleanly.".into(),
                    priority: TaskPriority::High as i64,
                    owner_agent_id: "architect".into(),
                    target_role: AgentRole::Architect,
                    workflow_id: None,
                    workflow_stage: String::new(),
                    status: TaskStatus::Ready,
                    require_approval: false,
                    timeout_seconds: rt_sd
                        .db
                        .get_setting_or("default_timeout_seconds", "180")
                        .parse()
                        .unwrap_or(180),
                    max_retries: 1,
                    retry_count: 0,
                    dependencies: Vec::new(),
                    project_path: proj,
                    worktree_path: String::new(),
                    result_summary: String::new(),
                    error_message: String::new(),
                    conversation_id: String::new(),
                    created_at: now_ts(),
                    updated_at: now_ts(),
                    started_at: None,
                    completed_at: None,
                };
                if let Ok(saved) = rt_sd.db.create_task(t) {
                    rt_sd.sessions.notify_queue_changed();
                    rt_sd
                        .bus
                        .publish(crate::events::AppEvent::TaskUpdated(saved.task_id.clone()));
                    rt_sd.bus.publish(crate::events::AppEvent::SystemAlert {
                        level: "info".into(),
                        message: format!(
                            "Queued Manager Briefing task {} for Agent A (architect).",
                            saved.task_id
                        ),
                    });
                    crate::ui::widgets::set_icon_btn(
                        b,
                        "object-select-symbolic",
                        Some("Sent ✓"),
                        "Briefing task queued for Agent A",
                    );
                    b.set_sensitive(false);
                }
            });
            footer.append(&send_btn);
        }
    }

    body.append(&card);

    if let Some(edit_cb) = on_edit {
        let edit_btn = make_icon_btn(
            "document-edit-symbolic",
            Some("Edit..."),
            "Edit details",
            false,
        );
        edit_btn.add_css_class("suggested-action");
        let w_c = win.clone();
        edit_btn.connect_clicked(move |_| {
            w_c.close();
            edit_cb();
        });
        footer.append(&edit_btn);
    }

    let close_btn = make_icon_btn("window-close-symbolic", Some("Close"), "Close dialog", false);
    let w_cl = win.clone();
    close_btn.connect_clicked(move |_| w_cl.close());
    footer.append(&close_btn);

    win.present();
}

// ============================================================================
// 2. EDIT / UPDATE / DELETE AGENT MODAL
// ============================================================================

pub fn open_edit_agent_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    agent_id: &str,
    on_open_login: OpenLoginCb,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let Some(profile) = runtime.db.get_agent_profile(agent_id) else {
        on_toast(&format!("Agent '{agent_id}' not found."));
        return;
    };

    let (win, body, footer) = make_sticky_modal(
        parent,
        &format!("Edit Agent — #{} {}", profile.position, profile.display_name),
        740,
        690,
    );

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");
    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

    let agy_cfg = runtime.db.get_setting_or("cli_binary", "agy");
    let detected = detect_installed_providers(&agy_cfg);
    let max_pos = runtime.db.list_agent_profiles().len().max(1) as f64;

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
    if let Some(i) = provs.iter().position(|p| *p == profile.provider) {
        prov_dd.set_selected(i as u32);
    }

    let roles = [
        AgentRole::Architect,
        AgentRole::Developer,
        AgentRole::Tester,
        AgentRole::Reviewer,
    ];
    let role_dd = gtk4::DropDown::from_strings(&["Architect", "Developer", "Tester / QA", "Reviewer"]);
    if let Some(i) = roles.iter().position(|r| *r == profile.role) {
        role_dd.set_selected(i as u32);
    }

    let pos_spin = gtk4::SpinButton::with_range(1.0, max_pos, 1.0);
    pos_spin.set_value(profile.position as f64);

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

    let model_picker = crate::ui::widgets::AccountModelPicker::new(runtime.clone());
    model_picker.sync(profile.provider, &profile.auth_profile_id, &profile.model);

    let cli_modes = ["plan", "accept-edits", "auto"];
    let mode_dd = gtk4::DropDown::from_strings(&cli_modes);
    if let Some(i) = cli_modes.iter().position(|m| *m == profile.cli_mode.as_str()) {
        mode_dd.set_selected(i as u32);
    }

    let efforts = ["low", "medium", "high", "xhigh", "max"];
    let eff_dd = gtk4::DropDown::from_strings(&efforts);
    if let Some(i) = efforts.iter().position(|e| *e == profile.effort.as_str()) {
        eff_dd.set_selected(i as u32);
    }

    let auths = runtime.db.list_auth_profiles();
    let auth_lbls: Vec<String> = auths
        .iter()
        .map(|a| format!("{} ({})", a.name, a.verification_status.label()))
        .collect();
    let auth_refs: Vec<&str> = auth_lbls.iter().map(String::as_str).collect();
    let auth_dd = gtk4::DropDown::from_strings(&auth_refs);
    if let Some(i) = auths.iter().position(|a| a.profile_id == profile.auth_profile_id) {
        auth_dd.set_selected(i as u32);
    }

    model_picker.bind_to_selectors(
        &prov_dd,
        &auth_dd,
        provs.to_vec(),
        auths.clone(),
        Some(bin_entry.clone()),
    );

    let en_chk = gtk4::CheckButton::with_label("Enabled");
    en_chk.set_active(profile.enabled);
    let sb_chk = gtk4::CheckButton::with_label("CLI Sandbox");
    sb_chk.set_active(profile.sandbox);
    let wt_chk = gtk4::CheckButton::with_label("Isolate Git Worktree");
    wt_chk.set_active(profile.isolate_worktree);

    let detected_str = detected
        .iter()
        .map(|d| {
            if d.installed {
                format!("✓ {}", d.provider.label())
            } else {
                format!("✗ {}", d.provider.label())
            }
        })
        .collect::<Vec<_>>()
        .join("  •  ");
    let info_banner = gtk4::Label::builder()
        .label(format!("Installed Runners: {detected_str}  |  Global Auto Permission: {}", if runtime.db.is_auto_permission() { "ON" } else { "OFF" }))
        .xalign(0.0)
        .wrap(true)
        .build();
    info_banner.add_css_class("neo-banner-info");
    body.append(&info_banner);

    grid.attach(&gtk4::Label::builder().label("Display Name:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&name_entry, 1, 0, 3, 1);
    grid.attach(&gtk4::Label::builder().label("AI Provider:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&prov_dd, 1, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Role:").xalign(0.0).build(), 2, 1, 1, 1);
    grid.attach(&role_dd, 3, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("CLI Binary:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&bin_entry, 1, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Position #:").xalign(0.0).build(), 2, 2, 1, 1);
    grid.attach(&pos_spin, 3, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Model:").xalign(0.0).build(), 0, 3, 1, 1);
    grid.attach(&model_picker.dropdown, 1, 3, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Permission Mode:").xalign(0.0).build(), 2, 3, 1, 1);
    grid.attach(&mode_dd, 3, 3, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Effort:").xalign(0.0).build(), 0, 4, 1, 1);
    grid.attach(&eff_dd, 1, 4, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Account Slot:").xalign(0.0).build(), 2, 4, 1, 1);
    grid.attach(&auth_dd, 3, 4, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Extra Args:").xalign(0.0).build(), 0, 5, 1, 1);
    grid.attach(&extra_entry, 1, 5, 3, 1);
    card.append(&grid);

    let chk_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    chk_row.append(&en_chk);
    chk_row.append(&sb_chk);
    chk_row.append(&wt_chk);
    card.append(&chk_row);

    let inst_lbl = gtk4::Label::builder().label("System Instructions:").xalign(0.0).build();
    inst_lbl.add_css_class("neo-section-title");
    card.append(&inst_lbl);
    let inst_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    inst_tv.buffer().set_text(&profile.system_instructions);
    inst_tv.add_css_class("neo-code-editor");
    let inst_sc = gtk4::ScrolledWindow::builder().min_content_height(100).max_content_height(160).build();
    inst_sc.set_child(Some(&inst_tv));
    card.append(&inst_sc);
    body.append(&card);

    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Cancel"), "Cancel changes", false);
    let wc = win.clone();
    cancel_btn.connect_clicked(move |_| wc.close());
    footer.append(&cancel_btn);

    let login_btn = make_icon_btn(
        "dialog-password-symbolic",
        Some("Login Account..."),
        "Open account login and credential binding dialog",
        false,
    );
    let aid_lg = profile.agent_id.clone();
    let ol_c = on_open_login;
    let w_lg = win.clone();
    login_btn.connect_clicked(move |_| {
        w_lg.close();
        ol_c(Some(&aid_lg), None);
    });
    footer.append(&login_btn);

    let del_btn = make_icon_btn(
        "edit-delete-symbolic",
        Some("Delete Agent"),
        "Delete this custom agent profile",
        false,
    );
    del_btn.add_css_class("destructive-action");
    if !profile.is_custom {
        del_btn.set_sensitive(false);
        del_btn.set_tooltip_text(Some(
            "Core agents 1–4 cannot be deleted; uncheck 'Enabled' or edit provider/account instead.",
        ));
    } else {
        let rt_del = runtime.clone();
        let aid_del = profile.agent_id.clone();
        let w_del = win.clone();
        let t_del = on_toast.clone();
        del_btn.connect_clicked(move |_| {
            let r = rt_del.clone();
            let a = aid_del.clone();
            let (tx, rx) = async_channel::bounded::<Result<(), String>>(1);
            rt_del.tokio_rt.spawn(async move {
                let res = r.sessions.remove_agent(&a).await;
                let _ = tx.send(res).await;
            });
            let wc = w_del.clone();
            let tc = t_del.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(res) = rx.recv().await {
                    match res {
                        Ok(()) => {
                            tc("Deleted custom agent.");
                            wc.close();
                        }
                        Err(e) => tc(&e),
                    }
                }
            });
        });
    }
    footer.append(&del_btn);

    let save_btn = make_icon_btn(
        "document-save-symbolic",
        Some("Save & Update Agent"),
        "Save updated agent configuration",
        false,
    );
    save_btn.add_css_class("suggested-action");
    let w_sv = win.clone();
    save_btn.connect_clicked(move |_| {
        let mut updated = profile.clone();
        let new_name = name_entry.text().trim().to_string();
        if new_name.is_empty() {
            on_toast("Agent display name cannot be empty.");
            return;
        }
        updated.display_name = new_name;
        if let Some(p) = provs.get(prov_dd.selected() as usize) {
            updated.provider = *p;
        }
        if let Some(r) = roles.get(role_dd.selected() as usize) {
            updated.role = *r;
        }
        let raw_bin = bin_entry.text().trim().to_string();
        updated.cli_binary = if raw_bin.is_empty() {
            updated.provider.default_binary().into()
        } else {
            raw_bin
        };
        updated.extra_args = extra_entry.text().trim().to_string();
        updated.model = model_picker.selected_model();
        if let Some(m) = cli_modes.get(mode_dd.selected() as usize) {
            updated.cli_mode = CliMode::from_str(m);
        }
        if let Some(e) = efforts.get(eff_dd.selected() as usize) {
            updated.effort = EffortLevel::from_str(e);
        }
        updated.effort = crate::models::sync_effort_for_model(&updated.model, updated.effort);
        if let Some(a) = auths.get(auth_dd.selected() as usize) {
            updated.auth_profile_id = a.profile_id.clone();
        }
        updated.enabled = en_chk.is_active();
        updated.sandbox = sb_chk.is_active();
        updated.isolate_worktree = wt_chk.is_active();
        let ib = inst_tv.buffer();
        updated.system_instructions = ib.text(&ib.start_iter(), &ib.end_iter(), false).trim().to_string();

        if let Err(e) = runtime.db.upsert_agent_profile(&updated) {
            on_toast(&format!("Save failed: {e}"));
            return;
        }
        let desired_pos = pos_spin.value() as u32;
        if desired_pos != profile.position {
            let _ = runtime.db.move_agent_position(&updated.agent_id, desired_pos);
        }
        let _ = runtime.db.checkpoint_and_sync_db();
        runtime
            .bus
            .publish(crate::events::AppEvent::AgentStateChanged(updated.agent_id.clone()));
        on_toast(&format!("Updated agent '{}'.", updated.display_name));
        w_sv.close();
    });
    footer.append(&save_btn);

    win.present();
}

// ============================================================================
// 3. EDIT / UPDATE / DELETE TASK MODAL
// ============================================================================

pub fn open_edit_task_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    task_id: &str,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let Some(task) = runtime.db.get_task(task_id) else {
        on_toast(&format!("Task '{task_id}' not found."));
        return;
    };

    let (win, body, footer) = make_sticky_modal(
        parent,
        &format!("Edit Task — {}", task.task_id),
        760,
        700,
    );

    if task.status == TaskStatus::Running {
        let warn = gtk4::Label::builder()
            .label("This task is currently RUNNING. Cancel or stop it before saving edits, or click Delete Task to cancel & remove it.")
            .xalign(0.0)
            .wrap(true)
            .build();
        warn.add_css_class("neo-banner-warn");
        body.append(&warn);
    }

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");
    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

    let agents = runtime.db.list_agent_profiles();
    let mut agent_ids: Vec<String> = vec![String::new()];
    let mut agent_lbls: Vec<String> = vec!["(Any Idle Agent in Target Role)".into()];
    for a in &agents {
        agent_ids.push(a.agent_id.clone());
        agent_lbls.push(format!("#{} {} [{}]", a.position, a.display_name, a.provider.as_str()));
    }
    let agent_refs: Vec<&str> = agent_lbls.iter().map(String::as_str).collect();
    let agent_dd = gtk4::DropDown::from_strings(&agent_refs);
    if let Some(pos) = agent_ids.iter().position(|id| id == &task.owner_agent_id) {
        agent_dd.set_selected(pos as u32);
    }

    let roles = [
        AgentRole::Architect,
        AgentRole::Developer,
        AgentRole::Tester,
        AgentRole::Reviewer,
    ];
    let role_dd = gtk4::DropDown::from_strings(&["Architect", "Developer", "Tester / QA", "Reviewer"]);
    if let Some(pos) = roles.iter().position(|r| *r == task.target_role) {
        role_dd.set_selected(pos as u32);
    }

    let title_entry = gtk4::Entry::builder().text(&task.title).hexpand(true).build();
    let prio_spin = gtk4::SpinButton::with_range(1.0, 500.0, 5.0);
    prio_spin.set_value(task.priority as f64);

    let all_tasks = runtime.db.list_tasks(None, None, None);
    let mut dep_ids: Vec<Option<String>> = vec![None];
    let mut dep_lbls: Vec<String> = vec!["(No Dependency)".into()];
    for t in &all_tasks {
        if t.task_id != task.task_id && t.status != TaskStatus::Cancelled {
            dep_ids.push(Some(t.task_id.clone()));
            dep_lbls.push(format!("After {} — {} ({})", t.task_id, t.title, t.status.as_str()));
        }
    }
    let dep_refs: Vec<&str> = dep_lbls.iter().map(String::as_str).collect();
    let dep_dd = gtk4::DropDown::from_strings(&dep_refs);
    if let Some(first_dep) = task.dependencies.first()
        && let Some(pos) = dep_ids.iter().position(|d| d.as_deref() == Some(first_dep.as_str()))
    {
        dep_dd.set_selected(pos as u32);
    }

    let timeout_spin = gtk4::SpinButton::with_range(10.0, 3600.0, 10.0);
    timeout_spin.set_value((task.timeout_seconds as f64).max(10.0));
    let retries_spin = gtk4::SpinButton::with_range(0.0, 10.0, 1.0);
    retries_spin.set_value(task.max_retries as f64);

    let proj_entry = gtk4::Entry::builder()
        .text(&task.project_path)
        .placeholder_text("Active project path")
        .hexpand(true)
        .build();

    let status_actions = [
        "Keep Current Status",
        "Re-queue / Evaluate Dependencies Now",
        "Mark Cancelled",
    ];
    let status_dd = gtk4::DropDown::from_strings(&status_actions);

    let appr_chk = gtk4::CheckButton::with_label("Require Human Approval Gate before execution");
    appr_chk.set_active(task.require_approval);

    grid.attach(&gtk4::Label::builder().label("Title:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&title_entry, 1, 0, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Owner Agent:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&agent_dd, 1, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Role Position:").xalign(0.0).build(), 2, 1, 1, 1);
    grid.attach(&role_dd, 3, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Priority:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&prio_spin, 1, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Run After Task:").xalign(0.0).build(), 2, 2, 1, 1);
    grid.attach(&dep_dd, 3, 2, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Timeout (s):").xalign(0.0).build(), 0, 3, 1, 1);
    grid.attach(&timeout_spin, 1, 3, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Max Retries:").xalign(0.0).build(), 2, 3, 1, 1);
    grid.attach(&retries_spin, 3, 3, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Project Path:").xalign(0.0).build(), 0, 4, 1, 1);
    grid.attach(&proj_entry, 1, 4, 3, 1);
    grid.attach(&gtk4::Label::builder().label("Queue Status:").xalign(0.0).build(), 0, 5, 1, 1);
    grid.attach(&status_dd, 1, 5, 3, 1);
    card.append(&grid);
    card.append(&appr_chk);

    let dl = gtk4::Label::builder().label("Task Instructions:").xalign(0.0).build();
    dl.add_css_class("neo-section-title");
    card.append(&dl);
    let desc_tv = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .build();
    desc_tv.buffer().set_text(&task.description);
    desc_tv.add_css_class("neo-code-editor");
    let desc_sc = gtk4::ScrolledWindow::builder().min_content_height(100).max_content_height(160).build();
    desc_sc.set_child(Some(&desc_tv));
    card.append(&desc_sc);

    let sh_entry = gtk4::Entry::builder()
        .text(&task.shared_instructions)
        .placeholder_text("Optional shared project instructions")
        .hexpand(true)
        .build();
    let ac_entry = gtk4::Entry::builder()
        .text(&task.acceptance_criteria)
        .placeholder_text("Optional acceptance criteria")
        .hexpand(true)
        .build();
    card.append(&gtk4::Label::builder().label("Shared Instructions:").xalign(0.0).build());
    card.append(&sh_entry);
    card.append(&gtk4::Label::builder().label("Acceptance Criteria:").xalign(0.0).build());
    card.append(&ac_entry);
    body.append(&card);

    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Close"), "Close dialog", false);
    let wc = win.clone();
    cancel_btn.connect_clicked(move |_| wc.close());
    footer.append(&cancel_btn);

    let del_btn = make_icon_btn(
        "edit-delete-symbolic",
        Some("Delete Task"),
        "Remove this task permanently",
        false,
    );
    del_btn.add_css_class("destructive-action");
    let rt_del = runtime.clone();
    let tid_del = task.task_id.clone();
    let w_del = win.clone();
    let t_del = on_toast.clone();
    del_btn.connect_clicked(move |_| match rt_del.sessions.delete_task(&tid_del) {
        Ok(true) => {
            t_del(&format!("Deleted task {tid_del}."));
            w_del.close();
        }
        Ok(false) => t_del("Task already removed."),
        Err(e) => t_del(&format!("Delete failed: {e}")),
    });
    footer.append(&del_btn);

    let save_btn = make_icon_btn(
        "document-save-symbolic",
        Some("Save & Update Task"),
        "Save updated task fields",
        false,
    );
    save_btn.add_css_class("suggested-action");
    save_btn.set_sensitive(task.status != TaskStatus::Running);
    let w_sv = win.clone();
    save_btn.connect_clicked(move |_| {
        let ttl = title_entry.text().trim().to_string();
        let dbuf = desc_tv.buffer();
        let dtxt = dbuf.text(&dbuf.start_iter(), &dbuf.end_iter(), false).trim().to_string();
        if ttl.is_empty() || dtxt.is_empty() {
            on_toast("Task title and instructions are required.");
            return;
        }
        let mut updated = task.clone();
        updated.title = ttl;
        updated.description = dtxt;
        updated.shared_instructions = sh_entry.text().trim().to_string();
        updated.acceptance_criteria = ac_entry.text().trim().to_string();
        updated.owner_agent_id = agent_ids.get(agent_dd.selected() as usize).cloned().unwrap_or_default();
        updated.target_role = roles.get(role_dd.selected() as usize).copied().unwrap_or(task.target_role);
        updated.priority = prio_spin.value() as i64;
        updated.timeout_seconds = timeout_spin.value() as u64;
        updated.max_retries = retries_spin.value() as u32;
        updated.project_path = proj_entry.text().trim().to_string();
        updated.require_approval = appr_chk.is_active();
        updated.dependencies = dep_ids
            .get(dep_dd.selected() as usize)
            .and_then(|o| o.clone())
            .into_iter()
            .collect();
        match status_dd.selected() {
            1 => updated.status = TaskStatus::Ready,
            2 => updated.status = TaskStatus::Cancelled,
            _ => {}
        }

        match runtime.db.update_task(updated) {
            Ok(saved) => {
                runtime.sessions.notify_queue_changed();
                runtime
                    .bus
                    .publish(crate::events::AppEvent::TaskUpdated(saved.task_id.clone()));
                runtime
                    .bus
                    .publish(crate::events::AppEvent::ApprovalGateChanged);
                on_toast(&format!("Updated task {} ({}).", saved.task_id, saved.status.as_str()));
                w_sv.close();
            }
            Err(e) => on_toast(&format!("Update task failed: {e}")),
        }
    });
    footer.append(&save_btn);

    win.present();
}

// ============================================================================
// 4. EDIT / UPDATE / DELETE PROJECT MODAL
// ============================================================================

pub fn open_edit_project_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    project_id_or_path: &str,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let proj_opt = runtime
        .db
        .get_project(project_id_or_path)
        .or_else(|| runtime.db.get_project_by_path(project_id_or_path));
    let Some(proj) = proj_opt else {
        on_toast("Project bookmark not found in SQLite.");
        return;
    };

    let (win, body, footer) = make_sticky_modal(
        parent,
        &format!("Edit Project — {}", proj.name),
        680,
        470,
    );

    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("neo-card");
    let grid = gtk4::Grid::builder().column_spacing(10).row_spacing(8).build();

    let name_entry = gtk4::Entry::builder().text(&proj.name).hexpand(true).build();
    let path_entry = gtk4::Entry::builder().text(&proj.path).hexpand(true).build();
    let browse_btn = make_icon_btn(
        "folder-open-symbolic",
        Some("Browse Folder"),
        "Select project folder",
        false,
    );
    let desc_entry = gtk4::Entry::builder().text(&proj.description).hexpand(true).build();
    let preview_lbl = gtk4::Label::builder().label("").xalign(0.0).wrap(true).build();
    preview_lbl.add_css_class("neo-mono");

    let active_chk = gtk4::CheckButton::with_label("Set as Active Workspace");
    active_chk.set_active(runtime.db.get_setting_or("project_path", "") == proj.path);

    let update_preview = {
        let gm = runtime.git.clone();
        let pe = path_entry.clone();
        let pl = preview_lbl.clone();
        Rc::new(move || {
            let ws = gm.inspect_workspace(pe.text().trim());
            if !ws.exists {
                pl.set_text(&format!("Missing directory: {}", ws.project_path));
            } else if ws.is_git_repo {
                pl.set_text(&format!(
                    "Git ✓  |  Branch: {}  |  HEAD: {}  |  Dirty: {}  |  Untracked: {}",
                    ws.branch,
                    if ws.head_commit.is_empty() { "unborn" } else { &ws.head_commit },
                    ws.dirty_files.len(),
                    ws.untracked_files.len()
                ));
            } else {
                pl.set_text("Valid directory (not a Git repo).");
            }
        })
    };
    update_preview();

    let w_br = win.clone();
    let pe_br = path_entry.clone();
    let up_br = update_preview.clone();
    browse_btn.connect_clicked(move |_| {
        let dlg = gtk4::FileDialog::builder().title("Choose Project Folder").build();
        let pe_c = pe_br.clone();
        let up_c = up_br.clone();
        dlg.select_folder(Some(&w_br), gtk4::gio::Cancellable::NONE, move |res| {
            if let Ok(f) = res
                && let Some(p) = f.path()
            {
                pe_c.set_text(&p.to_string_lossy());
                up_c();
            }
        });
    });
    let up_ch = update_preview;
    path_entry.connect_changed(move |_| up_ch());

    grid.attach(&gtk4::Label::builder().label("Project Name:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&name_entry, 1, 0, 2, 1);
    grid.attach(&gtk4::Label::builder().label("Project Path:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&path_entry, 1, 1, 1, 1);
    grid.attach(&browse_btn, 2, 1, 1, 1);
    grid.attach(&gtk4::Label::builder().label("Description:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&desc_entry, 1, 2, 2, 1);
    card.append(&grid);
    card.append(&preview_lbl);
    card.append(&active_chk);
    body.append(&card);

    let cancel_btn = make_icon_btn("window-close-symbolic", Some("Cancel"), "Cancel changes", false);
    let wc = win.clone();
    cancel_btn.connect_clicked(move |_| wc.close());
    footer.append(&cancel_btn);

    let del_btn = make_icon_btn(
        "edit-delete-symbolic",
        Some("Delete Project"),
        "Remove saved project bookmark",
        false,
    );
    del_btn.add_css_class("destructive-action");
    del_btn.set_sensitive(runtime.db.list_projects().len() > 1);
    let rt_del = runtime.clone();
    let pid_del = proj.project_id.clone();
    let w_del = win.clone();
    let t_del = on_toast.clone();
    del_btn.connect_clicked(move |_| match rt_del.db.remove_project(&pid_del) {
        Ok(true) => {
            rt_del.bus.publish(crate::events::AppEvent::WorkspaceChanged);
            rt_del.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
            t_del("Removed project bookmark.");
            w_del.close();
        }
        Ok(false) => t_del("Project not found."),
        Err(e) => t_del(&format!("{e}")),
    });
    footer.append(&del_btn);

    let save_btn = make_icon_btn(
        "document-save-symbolic",
        Some("Save & Update Project"),
        "Save updated project bookmark",
        false,
    );
    save_btn.add_css_class("suggested-action");
    let w_sv = win.clone();
    save_btn.connect_clicked(move |_| {
        let mut updated = proj.clone();
        let nm = name_entry.text().trim().to_string();
        let pt = path_entry.text().trim().to_string();
        if nm.is_empty() || !Path::new(&pt).is_dir() {
            on_toast("Project name and an existing directory path are required.");
            return;
        }
        updated.name = nm;
        updated.path = pt;
        updated.description = desc_entry.text().trim().to_string();
        match runtime.db.update_project(&updated) {
            Ok(saved) => {
                if active_chk.is_active() {
                    let _ = runtime.db.set_active_project(&saved.project_id);
                }
                let _ = runtime.db.checkpoint_and_sync_db();
                runtime.bus.publish(crate::events::AppEvent::WorkspaceChanged);
                runtime.bus.publish(crate::events::AppEvent::WorkInvitesChanged);
                on_toast(&format!("Updated project '{}'.", saved.name));
                w_sv.close();
            }
            Err(e) => on_toast(&format!("Update project failed: {e}")),
        }
    });
    footer.append(&save_btn);

    win.present();
}
