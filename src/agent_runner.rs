//! Supervised agent sessions: independent start / stop / pause / resume per agent, process-group
//! control, timeouts that exclude paused time, and policy-correct quota/auth handling.

use crate::auth::{AuthProfileManager, CliFailureKind, classify_cli_failure};
use crate::cli_adapter::{CliAdapter, TurnResult, TurnStatus, parse_stream_json_line};
use crate::db::Database;
use crate::events::{AppEvent, EventBus};
use crate::git_workspace::GitWorkspaceManager;
use crate::models::{
    A2AMessage, AgentProfile, AgentRole, AgentRuntimeState, AgentStatus, AiProvider, LogEntry,
    TaskRecord, TaskStatus, now_ts,
};
use crate::platform;
use crate::redaction::redact_text;
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Notify;

pub type CompletionHook = Arc<dyn Fn(AgentProfile, TaskRecord, TurnResult, String) + Send + Sync>;

struct WorkerCtl {
    join: tokio::task::JoinHandle<()>,
    wake: Arc<Notify>,
    paused: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

#[derive(Default)]
struct Acc {
    final_response: String,
    deltas: Vec<String>,
    conv_id: String,
    model: String,
    input: u64,
    output: u64,
    thinking: u64,
    total: u64,
    steps: u32,
}

pub fn is_manager_agent(profile: &AgentProfile) -> bool {
    profile.agent_id == "architect"
        || profile.role == AgentRole::Architect
        || profile.auth_profile_id == "account-a"
}

pub fn build_manager_briefing(
    db: &Database,
    git: &GitWorkspaceManager,
    states: &[AgentRuntimeState],
) -> String {
    let proj_path = db.get_setting_or("project_path", ".");
    let ws = git.inspect_workspace(&proj_path);
    let auto_perm = db.is_auto_permission();
    let stats = db.get_task_stats();
    let pending_gates = db.list_approval_gates(true).len();
    let agents = db.list_agent_profiles();
    let auths = db.list_auth_profiles();
    let tasks = db.list_tasks(None, None, None);

    let mut sum_in = 0u64;
    let mut sum_out = 0u64;
    let mut sum_think = 0u64;
    let mut sum_total = 0u64;
    for st in states {
        sum_in += st.input_tokens;
        sum_out += st.output_tokens;
        sum_think += st.thinking_tokens;
        sum_total += st.total_tokens;
    }

    let mut lines = Vec::new();
    lines.push(format!(
        "Workspace: {} | Path: {} | Git: {} (branch: {}, dirty: {}, untracked: {})",
        ws.project_name,
        ws.project_path,
        if ws.is_git_repo { "yes" } else { "no" },
        if ws.branch.is_empty() { "--" } else { &ws.branch },
        ws.dirty_files.len(),
        ws.untracked_files.len()
    ));
    lines.push(format!(
        "Permissions: AutoPermission={} | ApprovalMode={} | PendingGates={} | ReserveGuard={:.0}% OFF / {:.0}% Open (Guarded: {})",
        if auto_perm { "ON" } else { "OFF" },
        db.get_setting_or("approval_mode", "approval_required"),
        pending_gates,
        db.token_reserve_percent(),
        db.token_recovery_percent(),
        {
            let gp = db.get_guarded_profiles();
            if gp.is_empty() { "none".into() } else { gp.join(", ") }
        }
    ));
    lines.push(format!(
        "Total Team Tokens: {} total (input: {}, output: {}, thinking: {})",
        sum_total, sum_in, sum_out, sum_think
    ));
    lines.push(format!(
        "Tasks Summary: total={} ready={} running={} awaiting_gate={} completed={} failed={} cancelled={}",
        stats.total, stats.ready, stats.running, stats.awaiting_approval, stats.completed, stats.failed, stats.cancelled
    ));

    lines.push("Account Quota & Limits (Zero Secrets):".into());
    for a in &auths {
        let hint = if a.account_hint.is_empty() {
            String::new()
        } else {
            format!(" ({})", a.account_hint)
        };
        if a.quota_buckets.is_empty() {
            lines.push(format!(
                "- {} [{}]{}: status={}, backend={}, limit={}",
                a.name,
                a.profile_id,
                hint,
                a.verification_status.label(),
                a.auth_mode.label(),
                a.compact_limit_summary()
            ));
        } else {
            lines.push(format!(
                "- {} [{}]{}: status={}, backend={}",
                a.name,
                a.profile_id,
                hint,
                a.verification_status.label(),
                a.auth_mode.label()
            ));
            for b in &a.quota_buckets {
                lines.push(format!(
                    "    * {} [{}]: {:.1}% remaining (resets: {})",
                    b.name,
                    b.window,
                    b.remaining_percent(),
                    if b.reset_time.is_empty() { "n/a" } else { &b.reset_time }
                ));
            }
        }
    }

    lines.push("Team Agents (#1..N):".into());
    for ag in &agents {
        let st = states.iter().find(|s| s.agent_id == ag.agent_id);
        let tok = st.map(|s| s.total_tokens).unwrap_or(0);
        let done = st.map(|s| s.completed_tasks_count).unwrap_or(0);
        let cur_st = st.map(|s| s.status.label()).unwrap_or("Stopped");
        let wt = st
            .filter(|s| !s.worktree_branch.is_empty())
            .map(|s| s.worktree_branch.as_str())
            .unwrap_or("main");
        lines.push(format!(
            "- #{} {} [{}] role={} provider={} model={} mode={} acct={} status={} done={} tokens={} worktree={}",
            ag.position,
            ag.display_name,
            ag.agent_id,
            ag.role.short_name(),
            ag.provider.as_str(),
            if ag.model.is_empty() { "default" } else { &ag.model },
            ag.cli_mode.as_str(),
            ag.auth_profile_id,
            cur_st,
            done,
            tok,
            wt
        ));
    }

    if !tasks.is_empty() {
        lines.push("Active & Recent Tasks (top 10):".into());
        for t in tasks.iter().take(10) {
            lines.push(format!(
                "- {} [{}] prio={} owner={} title={}",
                t.task_id,
                t.status.as_str(),
                t.priority,
                if t.owner_agent_id.is_empty() { t.target_role.as_str() } else { &t.owner_agent_id },
                t.title
            ));
        }
    }

    crate::redaction::redact_text(&lines.join("\n"))
}

pub fn format_prompt_with_context(
    profile: &AgentProfile,
    task: &TaskRecord,
    upstream: &[A2AMessage],
) -> String {
    format_prompt_with_manager_briefing(profile, task, upstream, None)
}

pub fn format_prompt_with_manager_briefing(
    profile: &AgentProfile,
    task: &TaskRecord,
    upstream: &[A2AMessage],
    manager_briefing: Option<&str>,
) -> String {
    let mut out = vec![
        format!("# AGENT ROLE: {}", profile.display_name),
        profile.system_instructions.trim().to_string(),
    ];
    if let Some(briefing) = manager_briefing
        && !briefing.trim().is_empty()
    {
        out.push("\n## MANAGER BRIEFING FOR AGENT A (TOTAL TOKENS, LIMITS & TEAM INFO)".into());
        out.push(briefing.trim().into());
    }
    if !task.shared_instructions.trim().is_empty() {
        out.push("\n## SHARED PROJECT INSTRUCTIONS".into());
        out.push(task.shared_instructions.trim().into());
    }
    let relevant: Vec<&A2AMessage> = upstream
        .iter()
        .filter(|m| {
            m.recipient_agent_id == "all"
                || m.recipient_agent_id == "all_workers"
                || m.recipient_agent_id == profile.agent_id
                || m.sender_agent_id == profile.agent_id
                || (task.workflow_id.is_some() && m.workflow_id == task.workflow_id)
        })
        .collect();
    if !relevant.is_empty() {
        out.push("\n## UPSTREAM A2A AGENT FINDINGS & SHARED DATA".into());
        let skip = relevant.len().saturating_sub(8);
        for m in relevant.into_iter().skip(skip) {
            let slot_tag = m
                .evidence
                .get("sender_slot")
                .map(|s| format!(" [Slot {s}]"))
                .unwrap_or_default();
            let model_tag = m
                .evidence
                .get("sender_model")
                .filter(|s| !s.is_empty())
                .map(|s| format!(" model={s}"))
                .unwrap_or_default();
            out.push(format!(
                "### [{}] `{}`{slot_tag} -> `{}` (Verdict: {}{model_tag})\nSummary: {}",
                m.message_type.as_str().to_uppercase(),
                m.sender_agent_id,
                m.recipient_agent_id,
                m.verdict,
                m.summary
            ));
            if !m.modified_files.is_empty() {
                out.push(format!("Modified files: {}", m.modified_files.join(", ")));
            }
            if !m.git_diff_stat.is_empty() {
                out.push(format!("Diff stat:\n{}", m.git_diff_stat));
            }
            if !m.details.is_empty() {
                let d: String = m.details.chars().take(3500).collect();
                out.push(format!("Details:\n{d}"));
            }
        }
    }
    out.push(format!("\n## ASSIGNED TASK ({}): {}", task.task_id, task.title));
    out.push(task.description.trim().into());
    if !task.acceptance_criteria.trim().is_empty() {
        out.push("\n## ACCEPTANCE CRITERIA".into());
        out.push(task.acceptance_criteria.trim().into());
    }
    out.push(
        "\n## SAFETY & REPORTING RULES\n\
         - Never run `git commit`, `git push`, `git reset --hard`, or delete untracked user files.\n\
         - Never print or expose credentials, API keys, or tokens.\n\
         - End with a concise summary, files changed, and an explicit verdict \
         (`VERDICT: PASS`/`FAIL` for QA, `VERDICT: APPROVED`/`CHANGES_REQUESTED` for Reviewer)."
            .into(),
    );
    out.join("\n").trim().to_string()
}

#[derive(Debug, Clone, Default)]
pub struct QuotaGuardReport {
    pub newly_guarded: Vec<String>,
    pub recovered: Vec<String>,
    pub still_guarded: Vec<String>,
}

#[derive(Clone)]
pub struct AgentSessionManager {
    pub db: Database,
    pub bus: EventBus,
    pub auth: AuthProfileManager,
    pub git: GitWorkspaceManager,
    states: Arc<Mutex<HashMap<String, AgentRuntimeState>>>,
    workers: Arc<Mutex<HashMap<String, Arc<WorkerCtl>>>>,
    hook: Arc<Mutex<Option<CompletionHook>>>,
    quota_eval_lock: Arc<tokio::sync::Mutex<()>>,
}

impl AgentSessionManager {
    pub fn new(db: Database, bus: EventBus, auth: AuthProfileManager, git: GitWorkspaceManager) -> Self {
        let states = db
            .list_agent_profiles()
            .into_iter()
            .map(|p| {
                let mut st = AgentRuntimeState::new(&p.agent_id);
                let (in_t, out_t, think_t, total_t, done) = db.get_agent_token_totals(&p.agent_id);
                st.input_tokens = in_t;
                st.output_tokens = out_t;
                st.thinking_tokens = think_t;
                st.total_tokens = total_t;
                st.completed_tasks_count = done;
                (p.agent_id.clone(), st)
            })
            .collect();
        Self {
            db,
            bus,
            auth,
            git,
            states: Arc::new(Mutex::new(states)),
            workers: Arc::new(Mutex::new(HashMap::new())),
            hook: Arc::new(Mutex::new(None)),
            quota_eval_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn team_token_totals(&self) -> (u64, u64, u64, u64) {
        let guard = self.states.lock().unwrap();
        let mut i = 0u64;
        let mut o = 0u64;
        let mut th = 0u64;
        let mut tot = 0u64;
        for st in guard.values() {
            i += st.input_tokens;
            o += st.output_tokens;
            th += st.thinking_tokens;
            tot += st.total_tokens;
        }
        (i, o, th, tot)
    }

    pub fn manager_briefing(&self) -> String {
        let states = self.list_states();
        build_manager_briefing(&self.db, &self.git, &states)
    }

    /// Enforce Manager 5% Quota Reserve Cutoff (non-starting helper safe to call from worker_loop).
    pub async fn trigger_quota_reserve_cutoffs(&self) -> Vec<String> {
        let _guard = self.quota_eval_lock.lock().await;
        self.trigger_quota_reserve_cutoffs_locked().await
    }

    async fn trigger_quota_reserve_cutoffs_locked(&self) -> Vec<String> {
        use crate::models::{A2AMessage, AuthVerificationStatus, MessageType};

        let reserve_pct = self.db.token_reserve_percent();
        let recovery_pct = self.db.token_recovery_percent().max(reserve_pct);
        let mut guarded = self.db.get_guarded_profiles();
        let mut newly_guarded = Vec::new();
        let profiles = self.db.list_auth_profiles();
        let agents = self.db.list_agent_profiles();

        for mut prof in profiles {
            let Some(min_pct) = prof.min_remaining_percent() else {
                continue;
            };
            if guarded.contains(&prof.profile_id) || min_pct > reserve_pct {
                continue;
            }
            if guarded.is_empty() {
                let prev_auto = if self.db.is_auto_permission() { "1" } else { "0" };
                let _ = self.db.set_setting("pre_guard_auto_permission", prev_auto);
            }
            let _ = self.db.set_auto_permission(false);
            guarded.push(prof.profile_id.clone());

            let reason = format!(
                "Manager Reserve Guard triggered on '{}' ({:.1}% remaining <= {:.0}% reserve). Auto AI paused until quota >= {:.0}%.",
                prof.name, min_pct, reserve_pct, recovery_pct
            );
            prof.verification_status = AuthVerificationStatus::RateLimited;
            prof.last_error = reason.clone();
            let _ = self.db.upsert_auth_profile(&prof);

            for ag in &agents {
                if ag.auth_profile_id == prof.profile_id {
                    let st = self.get_state(&ag.agent_id).status;
                    if !matches!(st, AgentStatus::Stopped | AgentStatus::PausedRateLimit) {
                        self.pause_agent(&ag.agent_id, true, &reason).await;
                    }
                }
            }
            let _ = self.db.record_a2a_message(&A2AMessage {
                message_id: crate::models::new_id("MSG"),
                workflow_id: None,
                task_id: None,
                sender_agent_id: "architect".into(),
                recipient_agent_id: "all".into(),
                message_type: MessageType::SystemAlert,
                verdict: "GUARD_OFF".into(),
                summary: format!(
                    "[5% Reserve Guard] Turned OFF auto AI for '{}' ({:.1}% left). Waiting for recovery (>= {:.0}%).",
                    prof.name, min_pct, recovery_pct
                ),
                details: reason.clone(),
                git_diff_stat: String::new(),
                modified_files: Vec::new(),
                evidence: HashMap::new(),
                created_at: now_ts(),
            });
            self.db.record_audit("quota_guard", "architect", &reason);
            self.bus.publish(AppEvent::AuthProfileUpdated(prof.profile_id.clone()));
            self.bus.publish(AppEvent::SettingsChanged);
            self.bus.publish(AppEvent::A2AMessageRecorded);
            self.bus.publish(AppEvent::SystemAlert {
                level: "warning".into(),
                message: reason,
            });
            newly_guarded.push(prof.profile_id);
        }

        if !newly_guarded.is_empty() {
            let _ = self.db.set_guarded_profiles(&guarded);
        }
        newly_guarded
    }

    /// Enforce Manager 5% Quota Reserve Cutoff & Auto-Recovery Open policy:
    /// - If any profile with quota buckets drops `<= token_reserve_percent` (default 5%),
    ///   turns OFF Auto Permission, pauses agents bound to that profile, and alerts team.
    /// - If a previously guarded profile recovers `>= token_recovery_percent` (default 10% or full),
    ///   restores Auto Permission (if previously ON) and auto-resumes guarded agents cleanly.
    pub async fn evaluate_quota_reserve_and_recovery(&self) -> QuotaGuardReport {
        use crate::models::{A2AMessage, AuthVerificationStatus, MessageType};

        let _guard = self.quota_eval_lock.lock().await;
        let report = QuotaGuardReport {
            newly_guarded: self.trigger_quota_reserve_cutoffs_locked().await,
            ..Default::default()
        };
        let mut report = report;

        let reserve_pct = self.db.token_reserve_percent();
        let recovery_pct = self.db.token_recovery_percent().max(reserve_pct);
        let mut guarded = self.db.get_guarded_profiles();
        let profiles = self.db.list_auth_profiles();
        let agents = self.db.list_agent_profiles();

        for mut prof in profiles {
            let Some(min_pct) = prof.min_remaining_percent() else {
                continue;
            };
            let is_guarded = guarded.contains(&prof.profile_id);
            if is_guarded && min_pct >= recovery_pct {
                guarded.retain(|id| id != &prof.profile_id);
                prof.verification_status = if prof.auth_mode == crate::models::AuthMode::OsKeyring {
                    AuthVerificationStatus::SharedKeyring
                } else {
                    AuthVerificationStatus::Verified
                };
                prof.last_error.clear();
                let _ = self.db.upsert_auth_profile(&prof);

                if guarded.is_empty()
                    && self.db.get_setting_or("pre_guard_auto_permission", "0") == "1"
                {
                    let _ = self.db.set_auto_permission(true);
                    let _ = self.db.set_setting("pre_guard_auto_permission", "0");
                }

                for ag in &agents {
                    if ag.auth_profile_id == prof.profile_id && ag.enabled {
                        let st = self.get_state(&ag.agent_id).status;
                        if matches!(st, AgentStatus::Paused | AgentStatus::PausedRateLimit) {
                            let _ = self.resume_agent(&ag.agent_id).await;
                        } else if st == AgentStatus::Stopped {
                            let _ = self.start_agent(&ag.agent_id).await;
                        }
                    }
                }
                self.notify_queue_changed();

                let ok_msg = format!(
                    "Manager Auto-Recovery: '{}' quota recovered to {:.1}% (>= {:.0}%). AI agents re-opened automatically!",
                    prof.name, min_pct, recovery_pct
                );
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: crate::models::new_id("MSG"),
                    workflow_id: None,
                    task_id: None,
                    sender_agent_id: "architect".into(),
                    recipient_agent_id: "all".into(),
                    message_type: MessageType::Handoff,
                    verdict: "AUTO_OPEN".into(),
                    summary: ok_msg.clone(),
                    details: ok_msg.clone(),
                    git_diff_stat: String::new(),
                    modified_files: Vec::new(),
                    evidence: HashMap::new(),
                    created_at: now_ts(),
                });
                self.db.record_audit("quota_recovery", "architect", &ok_msg);
                self.bus.publish(AppEvent::AuthProfileUpdated(prof.profile_id.clone()));
                self.bus.publish(AppEvent::SettingsChanged);
                self.bus.publish(AppEvent::A2AMessageRecorded);
                self.bus.publish(AppEvent::SystemAlert {
                    level: "info".into(),
                    message: ok_msg,
                });
                report.recovered.push(prof.profile_id.clone());
            }
        }

        let _ = self.db.set_guarded_profiles(&guarded);
        report.still_guarded = guarded;
        report
    }

    pub fn set_completion_hook(&self, hook: CompletionHook) {
        *self.hook.lock().unwrap() = Some(hook);
    }

    pub fn get_state(&self, agent_id: &str) -> AgentRuntimeState {
        self.states
            .lock()
            .unwrap()
            .entry(agent_id.to_string())
            .or_insert_with(|| AgentRuntimeState::new(agent_id))
            .clone()
    }

    pub fn list_states(&self) -> Vec<AgentRuntimeState> {
        self.db.list_agent_profiles().iter().map(|p| self.get_state(&p.agent_id)).collect()
    }

    pub fn active_pids(&self) -> Vec<u32> {
        self.states.lock().unwrap().values().filter_map(|s| s.pid).collect()
    }

    fn update<F: FnOnce(&mut AgentRuntimeState)>(&self, agent_id: &str, f: F) {
        {
            let mut g = self.states.lock().unwrap();
            f(g.entry(agent_id.to_string()).or_insert_with(|| AgentRuntimeState::new(agent_id)));
        }
        self.bus.publish(AppEvent::AgentStateChanged(agent_id.to_string()));
    }

    fn log(&self, agent_id: &str, level: &str, msg: String, task_id: Option<String>) {
        self.bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: agent_id.into(),
            level: level.into(),
            message: msg,
            task_id,
        });
    }

    pub fn notify_queue_changed(&self) {
        for w in self.workers.lock().unwrap().values() {
            w.wake.notify_one();
        }
    }

    /// Automatically recover any agent paused in `AuthError` once its bound account slot verifies online.
    pub fn clear_auth_errors_for_profile(&self, profile_id: &str) {
        let mut recovered = false;
        for prof in self.db.list_agent_profiles() {
            if prof.auth_profile_id == profile_id
                && matches!(self.get_state(&prof.agent_id).status, AgentStatus::AuthError)
            {
                self.update(&prof.agent_id, |s| {
                    s.status = AgentStatus::Idle;
                    s.last_error.clear();
                });
                self.log(
                    &prof.agent_id,
                    "INFO",
                    format!("Account '{profile_id}' verified online; recovered from AuthError."),
                    None,
                );
                recovered = true;
            }
        }
        if recovered {
            self.notify_queue_changed();
        }
    }

    // ---------------- Lifecycle ----------------

    pub async fn start_agent(&self, agent_id: &str) -> Result<(), String> {
        let profile = self.db.get_agent_profile(agent_id).ok_or_else(|| format!("Unknown agent '{agent_id}'"))?;
        if let Some(ctl) = self.workers.lock().unwrap().get(agent_id).cloned()
            && !ctl.join.is_finished()
        {
            drop(ctl);
            self.resume_inner(agent_id);
            return Ok(());
        }
        self.update(agent_id, |s| {
            s.status = AgentStatus::Idle;
            s.last_error.clear();
            s.rate_limit_reset_at.clear();
            s.paused_at = None;
        });
        let wake = Arc::new(Notify::new());
        let paused = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let pid = Arc::new(AtomicU32::new(0));
        let this = self.clone();
        let (w2, p2, c2, pid2, id2) = (wake.clone(), paused.clone(), cancel.clone(), pid.clone(), agent_id.to_string());
        let join = tokio::spawn(async move { this.worker_loop(id2, w2, p2, c2, pid2).await });
        self.workers.lock().unwrap().insert(
            agent_id.to_string(),
            Arc::new(WorkerCtl { join, wake, paused, cancel, pid }),
        );
        self.log(agent_id, "INFO", format!("Started {} (model={}, mode={}).", profile.display_name, profile.model, profile.cli_mode.as_str()), None);
        Ok(())
    }

    pub async fn pause_agent(&self, agent_id: &str, rate_limited: bool, reason: &str) {
        let st = self.get_state(agent_id);
        if st.status == AgentStatus::Stopped {
            return;
        }
        if let Some(ctl) = self.workers.lock().unwrap().get(agent_id) {
            ctl.paused.store(true, Ordering::SeqCst);
            let pid = ctl.pid.load(Ordering::SeqCst);
            if pid != 0 {
                platform::pause_process_tree(pid);
            }
        }
        self.update(agent_id, |s| {
            if s.paused_at.is_none() {
                s.paused_at = Some(now_ts());
            }
            s.status = if rate_limited { AgentStatus::PausedRateLimit } else { AgentStatus::Paused };
            if !reason.is_empty() {
                s.last_error = redact_text(reason);
            }
        });
        let (lvl, msg) = if rate_limited {
            ("WARN", format!("Paused '{agent_id}' due to rate limit/quota: {}", redact_text(reason)))
        } else {
            ("INFO", format!("Paused '{agent_id}'."))
        };
        self.log(agent_id, lvl, msg, None);
    }

    pub async fn resume_agent(&self, agent_id: &str) -> Result<(), String> {
        if self.get_state(agent_id).status == AgentStatus::Stopped {
            return self.start_agent(agent_id).await;
        }
        self.resume_inner(agent_id);
        Ok(())
    }

    fn resume_inner(&self, agent_id: &str) {
        let mut had_process = false;
        if let Some(ctl) = self.workers.lock().unwrap().get(agent_id) {
            ctl.paused.store(false, Ordering::SeqCst);
            let pid = ctl.pid.load(Ordering::SeqCst);
            if pid != 0 {
                had_process = platform::resume_process_tree(pid);
            }
            ctl.wake.notify_one();
        }
        self.update(agent_id, |s| {
            if let (Some(p), Some(_)) = (s.paused_at, s.started_at) {
                s.accumulated_pause_seconds += (now_ts() - p).max(0.0);
            }
            s.paused_at = None;
            s.rate_limit_reset_at.clear();
            if matches!(s.status, AgentStatus::PausedRateLimit | AgentStatus::AuthError) {
                s.last_error.clear();
            }
            s.status = if had_process { AgentStatus::Running } else { AgentStatus::Idle };
        });
        self.log(agent_id, "INFO", format!("Resumed '{agent_id}'."), None);
    }

    pub async fn stop_agent(&self, agent_id: &str) {
        let ctl = self.workers.lock().unwrap().remove(agent_id);
        if let Some(ctl) = ctl {
            ctl.cancel.store(true, Ordering::SeqCst);
            let pid = ctl.pid.load(Ordering::SeqCst);
            if pid != 0 {
                platform::terminate_process_tree(pid);
            }
            ctl.wake.notify_one();
            let ctl = Arc::try_unwrap(ctl).ok();
            if let Some(c) = ctl {
                let mut join = c.join;
                if tokio::time::timeout(Duration::from_secs(5), &mut join).await.is_err() {
                    join.abort();
                    let pid = c.pid.load(Ordering::SeqCst);
                    if pid != 0 {
                        platform::kill_process_tree(pid);
                    }
                }
            }
        }
        let st = self.get_state(agent_id);
        if let Some(tid) = st.current_task_id.clone()
            && self.db.get_task(&tid).is_some_and(|t| t.status == TaskStatus::Running)
        {
            self.db.requeue_task_for_pause(&tid, "Agent stopped while task was running; re-queued.");
        }
        self.update(agent_id, |s| {
            s.status = AgentStatus::Stopped;
            s.current_task_id = None;
            s.current_task_title.clear();
            s.current_stage.clear();
            s.pid = None;
            s.started_at = None;
            s.paused_at = None;
            s.accumulated_pause_seconds = 0.0;
        });
        self.log(agent_id, "INFO", format!("Stopped '{agent_id}'."), None);
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.states.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.stop_agent(&id).await;
        }
    }

    pub async fn pause_all(&self) -> usize {
        let ids: Vec<String> = self
            .states
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, s)| matches!(s.status, AgentStatus::Running | AgentStatus::Idle))
            .map(|(id, _)| id.clone())
            .collect();
        let count = ids.len();
        for id in ids {
            self.pause_agent(&id, false, "Paused by user (Pause All).").await;
        }
        count
    }

    pub async fn resume_all(&self) -> usize {
        let ids: Vec<String> = self
            .states
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, s)| matches!(s.status, AgentStatus::Paused | AgentStatus::PausedRateLimit))
            .map(|(id, _)| id.clone())
            .collect();
        let mut resumed = 0usize;
        for id in ids {
            if self.resume_agent(&id).await.is_ok() {
                resumed += 1;
            }
        }
        resumed
    }

    pub async fn remove_custom_agent(&self, agent_id: &str) -> Result<(), String> {
        self.remove_agent(agent_id).await
    }

    pub async fn remove_agent(&self, agent_id: &str) -> Result<(), String> {
        self.stop_agent(agent_id).await;
        match self.db.delete_agent_profile(agent_id) {
            Ok(true) => {
                self.states.lock().unwrap().remove(agent_id);
                self.workers.lock().unwrap().remove(agent_id);
                self.bus.publish(AppEvent::AgentStateChanged(agent_id.to_string()));
                Ok(())
            }
            Ok(false) => Err(format!("Agent '{agent_id}' not found.")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Cancel if active and delete a task cleanly from SQLite.
    pub fn delete_task(&self, task_id: &str) -> Result<bool, String> {
        self.cancel_task(task_id);
        match self.db.delete_task(task_id) {
            Ok(deleted) => {
                self.bus.publish(AppEvent::TaskUpdated(task_id.to_string()));
                self.bus.publish(AppEvent::ApprovalGateChanged);
                Ok(deleted)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Cancel a task; if it's executing right now, terminate its process group.
    pub fn cancel_task(&self, task_id: &str) {
        self.db.cancel_task(task_id, "Cancelled by user");
        for st in self.list_states() {
            if st.current_task_id.as_deref() == Some(task_id)
                && let Some(ctl) = self.workers.lock().unwrap().get(&st.agent_id)
            {
                let pid = ctl.pid.load(Ordering::SeqCst);
                if pid != 0 {
                    platform::terminate_process_tree(pid);
                }
            }
        }
        self.bus.publish(AppEvent::TaskUpdated(task_id.to_string()));
    }

    // ---------------- Worker ----------------

    async fn wait_wake(wake: &Notify, secs: u64) {
        let _ = tokio::time::timeout(Duration::from_secs(secs), wake.notified()).await;
    }

    async fn worker_loop(
        self,
        agent_id: String,
        wake: Arc<Notify>,
        paused: Arc<AtomicBool>,
        cancel: Arc<AtomicBool>,
        pid: Arc<AtomicU32>,
    ) {
        loop {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            if paused.load(Ordering::SeqCst) {
                Self::wait_wake(&wake, 1).await;
                continue;
            }
            let Some(profile) = self.db.get_agent_profile(&agent_id).filter(|p| p.enabled) else {
                Self::wait_wake(&wake, 1).await;
                continue;
            };
            if matches!(self.get_state(&agent_id).status, AgentStatus::AuthError) {
                Self::wait_wake(&wake, 1).await;
                continue;
            }
            if let Some(ap) = self.db.get_auth_profile(&profile.auth_profile_id)
                && ap
                    .min_remaining_percent()
                    .is_some_and(|pct| pct <= self.db.token_reserve_percent())
            {
                let _ = self.trigger_quota_reserve_cutoffs().await;
                Self::wait_wake(&wake, 2).await;
                continue;
            }
            let Some(task) = self.db.claim_next_ready_task(&agent_id, profile.role) else {
                if !paused.load(Ordering::SeqCst)
                    && !matches!(
                        self.get_state(&agent_id).status,
                        AgentStatus::Idle | AgentStatus::Paused | AgentStatus::PausedRateLimit
                    )
                {
                    self.update(&agent_id, |s| s.status = AgentStatus::Idle);
                }
                Self::wait_wake(&wake, 1).await;
                continue;
            };
            self.execute_task(&profile, task, &paused, &cancel, &pid).await;
        }
    }

    async fn execute_task(
        &self,
        profile: &AgentProfile,
        task: TaskRecord,
        paused: &Arc<AtomicBool>,
        cancel: &Arc<AtomicBool>,
        pid_cell: &Arc<AtomicU32>,
    ) {
        let aid = profile.agent_id.clone();
        let ap_candidate = self.db.get_auth_profile(&profile.auth_profile_id);
        let auth_profile_opt = match profile.provider {
            AiProvider::Agy => {
                let Some(ap) = ap_candidate else {
                    let err = format!("Assigned account '{}' not found.", profile.auth_profile_id);
                    self.db.requeue_task_for_pause(&task.task_id, &err);
                    self.update(&aid, |s| {
                        s.status = AgentStatus::AuthError;
                        s.last_error = err.clone();
                    });
                    return;
                };
                if let Err(e) = self.auth.validate_profile_configuration(&ap) {
                    self.auth.mark_auth_error(&ap.profile_id, &e);
                    self.db.requeue_task_for_pause(&task.task_id, &e);
                    self.update(&aid, |s| {
                        s.status = AgentStatus::AuthError;
                        s.last_error = e.clone();
                    });
                    self.log(&aid, "ERROR", format!("Auth validation failed: {e}"), Some(task.task_id.clone()));
                    return;
                }
                Some(ap)
            }
            AiProvider::Codex => {
                if let Some(ap) = ap_candidate.filter(|a| matches!(a.auth_mode, crate::models::AuthMode::CodexHome | crate::models::AuthMode::Mock)) {
                    if let Err(e) = self.auth.validate_profile_configuration(&ap) {
                        self.auth.mark_auth_error(&ap.profile_id, &e);
                        self.db.requeue_task_for_pause(&task.task_id, &e);
                        self.update(&aid, |s| {
                            s.status = AgentStatus::AuthError;
                            s.last_error = e.clone();
                        });
                        self.log(&aid, "ERROR", format!("Codex auth validation failed: {e}"), Some(task.task_id.clone()));
                        return;
                    }
                    Some(ap)
                } else {
                    None
                }
            }
            AiProvider::OpenCode => {
                if let Some(ap) = ap_candidate.filter(|a| matches!(a.auth_mode, crate::models::AuthMode::OpenCodeHome | crate::models::AuthMode::Mock)) {
                    if let Err(e) = self.auth.validate_profile_configuration(&ap) {
                        self.auth.mark_auth_error(&ap.profile_id, &e);
                        self.db.requeue_task_for_pause(&task.task_id, &e);
                        self.update(&aid, |s| {
                            s.status = AgentStatus::AuthError;
                            s.last_error = e.clone();
                        });
                        self.log(&aid, "ERROR", format!("OpenCode auth validation failed: {e}"), Some(task.task_id.clone()));
                        return;
                    }
                    Some(ap)
                } else {
                    None
                }
            }
            _ => None,
        };

        // Working directory: isolated worktree when possible, never the user's checkout for writers.
        let proj = if task.project_path.is_empty() {
            self.db.get_setting_or("project_path", ".")
        } else {
            task.project_path.clone()
        };
        let mut cwd = proj.clone();
        if !task.worktree_path.is_empty() && Path::new(&task.worktree_path).is_dir() {
            cwd = task.worktree_path.clone();
        } else if profile.isolate_worktree {
            let ws = self.git.inspect_workspace(&proj);
            if ws.exists && ws.is_git_repo && ws.has_commits {
                match self.git.ensure_agent_worktree(&proj, &aid, true) {
                    Ok(wt) => {
                        cwd = wt.path.clone();
                        self.update(&aid, |s| {
                            s.worktree_path = wt.path.clone();
                            s.worktree_branch = wt.branch.clone();
                        });
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        self.db.fail_or_retry_task(&task.task_id, &msg, false, false);
                        self.update(&aid, |s| s.last_error = msg.clone());
                        self.bus.publish(AppEvent::TaskUpdated(task.task_id.clone()));
                        return;
                    }
                }
            }
        }

        let upstream = self.db.list_a2a_messages(task.workflow_id.as_deref(), None, 50);
        let mgr_info = if is_manager_agent(profile) {
            Some(self.manager_briefing())
        } else {
            None
        };
        let prompt = format_prompt_with_manager_briefing(
            profile,
            &task,
            &upstream,
            mgr_info.as_deref(),
        );
        let env: HashMap<String, String> = match auth_profile_opt.as_ref() {
            Some(ap) => self.auth.build_process_env(ap),
            None => std::env::vars().collect(),
        };

        self.update(&aid, |s| {
            s.status = AgentStatus::Running;
            s.current_task_id = Some(task.task_id.clone());
            s.current_task_title = task.title.clone();
            s.current_stage = if task.workflow_stage.is_empty() { profile.role.as_str().into() } else { task.workflow_stage.clone() };
            s.started_at = Some(now_ts());
            s.paused_at = None;
            s.accumulated_pause_seconds = 0.0;
            s.step_count = 0;
            s.last_error.clear();
        });
        self.bus.publish(AppEvent::TaskUpdated(task.task_id.clone()));
        self.log(&aid, "INFO", format!("Executing {} ({}) in {cwd}", task.task_id, task.title), Some(task.task_id.clone()));

        let res = self.run_turn(profile, &task, &prompt, &cwd, env, paused, cancel, pid_cell).await;

        pid_cell.store(0, Ordering::SeqCst);
        let completed_delta = u32::from(res.status == TurnStatus::Success);
        let _ = self.db.add_agent_token_usage(
            &aid,
            res.input_tokens,
            res.output_tokens,
            res.thinking_tokens,
            res.total_tokens,
            completed_delta,
        );
        self.update(&aid, |s| {
            s.pid = None;
            if !res.conversation_id.is_empty() {
                s.conversation_id = res.conversation_id.clone();
            }
            s.input_tokens += res.input_tokens;
            s.output_tokens += res.output_tokens;
            s.thinking_tokens += res.thinking_tokens;
            s.total_tokens += res.total_tokens;
        });

        let clear = |s: &mut AgentRuntimeState| {
            s.current_task_id = None;
            s.current_task_title.clear();
            s.started_at = None;
        };
        let hook = self.hook.lock().unwrap().clone();

        match res.status {
            TurnStatus::Cancelled => {
                let user_cancelled = self.db.get_task(&task.task_id).is_some_and(|t| t.status == TaskStatus::Cancelled);
                if !user_cancelled {
                    self.db.requeue_task_for_pause(&task.task_id, "Interrupted; re-queued.");
                }
                self.update(&aid, |s| {
                    clear(s);
                    if !matches!(s.status, AgentStatus::Stopped | AgentStatus::Paused) {
                        s.status = AgentStatus::Idle;
                    }
                });
            }
            TurnStatus::RateLimited => {
                let reason = if res.stderr_text.is_empty() { res.response_text.clone() } else { res.stderr_text.clone() };
                self.db.requeue_task_for_pause(&task.task_id, &format!("Paused on rate limit: {reason}"));
                self.update(&aid, clear);
                if let Some(ref auth_profile) = auth_profile_opt {
                    // POLICY: never switch accounts. Mark the profile and pause every agent bound to it.
                    self.auth.mark_rate_limited(&auth_profile.profile_id, &reason);
                    for p in self.db.list_agent_profiles() {
                        if p.auth_profile_id == auth_profile.profile_id
                            && auth_profile.auth_mode.matches_provider(p.provider)
                        {
                            self.pause_agent(&p.agent_id, true, &reason).await;
                        }
                    }
                    self.bus.publish(AppEvent::SystemAlert { level: "warning".into(), message: format!("Rate limit/quota reached on '{}'. Agents paused; no account switching.", auth_profile.name) });
                } else {
                    self.pause_agent(&aid, true, &reason).await;
                    self.bus.publish(AppEvent::SystemAlert { level: "warning".into(), message: format!("Rate limit reached on '{}'. Agent paused.", profile.display_name) });
                }
            }
            TurnStatus::AuthError => {
                let reason = if res.stderr_text.is_empty() { res.response_text.clone() } else { res.stderr_text.clone() };
                if let Some(ref auth_profile) = auth_profile_opt {
                    self.auth.mark_auth_error(&auth_profile.profile_id, &reason);
                }
                self.db.requeue_task_for_pause(&task.task_id, &format!("Auth error: {reason}"));
                self.update(&aid, |s| {
                    clear(s);
                    s.status = AgentStatus::AuthError;
                    s.last_error = redact_text(&reason);
                });
                self.bus.publish(AppEvent::SystemAlert { level: "error".into(), message: format!("Authentication failed for '{}': {}", profile.display_name, redact_text(&reason)) });
            }
            TurnStatus::Timeout | TurnStatus::Error => {
                let timed_out = res.status == TurnStatus::Timeout;
                let err = if timed_out {
                    format!("Task timed out after {}s.", task.timeout_seconds)
                } else if !res.stderr_text.is_empty() {
                    res.stderr_text.clone()
                } else {
                    format!("CLI exited with code {}", res.exit_code)
                };
                let updated = self.db.fail_or_retry_task(&task.task_id, &err, timed_out, true);
                let is_paused = paused.load(Ordering::SeqCst);
                let is_cancelled = cancel.load(Ordering::SeqCst);
                self.update(&aid, |s| {
                    clear(s);
                    if !is_paused
                        && !is_cancelled
                        && !matches!(
                            s.status,
                            AgentStatus::Stopped | AgentStatus::Paused | AgentStatus::PausedRateLimit
                        )
                    {
                        s.status = AgentStatus::Idle;
                    }
                    s.last_error = redact_text(&err);
                });
                if let Some(t) = updated {
                    if t.status.is_terminal() {
                        if let Some(h) = hook {
                            h(profile.clone(), t, res, cwd);
                        }
                    } else {
                        self.notify_queue_changed();
                    }
                }
            }
            TurnStatus::Success => {
                let unlocked = self.db.complete_task(&task.task_id, &res.response_text, &res.conversation_id).unwrap_or_default();
                let is_paused = paused.load(Ordering::SeqCst);
                let is_cancelled = cancel.load(Ordering::SeqCst);
                self.update(&aid, |s| {
                    clear(s);
                    if !is_paused
                        && !is_cancelled
                        && !matches!(
                            s.status,
                            AgentStatus::Stopped | AgentStatus::Paused | AgentStatus::PausedRateLimit
                        )
                    {
                        s.status = AgentStatus::Idle;
                    }
                    s.completed_tasks_count += 1;
                });
                self.log(&aid, "INFO", format!("Completed {} in {:.1}s (tokens={}, unlocked={}).", task.task_id, res.duration_seconds, res.total_tokens, unlocked.len()), Some(task.task_id.clone()));
                if let Some(t) = self.db.get_task(&task.task_id)
                    && let Some(h) = hook
                {
                    h(profile.clone(), t, res, cwd);
                }
                self.notify_queue_changed();
            }
        }
        self.bus.publish(AppEvent::TaskUpdated(task.task_id.clone()));
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_turn(
        &self,
        profile: &AgentProfile,
        task: &TaskRecord,
        prompt: &str,
        cwd: &str,
        env: HashMap<String, String>,
        paused: &Arc<AtomicBool>,
        cancel: &Arc<AtomicBool>,
        pid_cell: &Arc<AtomicU32>,
    ) -> TurnResult {
        let aid = profile.agent_id.clone();
        let adapter = CliAdapter::new(self.db.get_setting_or("cli_binary", "agy"));
        let auto_perm = self.db.is_auto_permission();
        let argv = adapter.build_command_with_options(
            profile,
            prompt,
            cwd,
            task.timeout_seconds,
            &task.conversation_id,
            auto_perm,
        );

        let mut cmd = platform::tokio_command(&argv[0], &argv[1..]);
        cmd.current_dir(cwd)
            .env_clear()
            .envs(&env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        platform::configure_agent_worker_command(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let mut r = TurnResult::empty(TurnStatus::Error, 127);
                r.stderr_text = format!("Failed to launch '{}': {e}", argv[0]);
                return r;
            }
        };
        let pid = child.id().unwrap_or(0);
        pid_cell.store(pid, Ordering::SeqCst);
        self.db.bind_task_pid(&task.task_id, Some(pid), cwd);
        self.update(&aid, |s| s.pid = Some(pid));

        let acc = Arc::new(Mutex::new(Acc::default()));
        let stderr_buf = Arc::new(Mutex::new(Vec::<String>::new()));

        let out_task = {
            let stdout = child.stdout.take().unwrap();
            let (acc, err_buf, this, aid, tid) = (
                acc.clone(),
                stderr_buf.clone(),
                self.clone(),
                aid.clone(),
                task.task_id.clone(),
            );
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let ev = parse_stream_json_line(&line);
                    let mut a = acc.lock().unwrap();
                    if !ev.conversation_id.is_empty() {
                        a.conv_id = ev.conversation_id.clone();
                    }
                    match ev.kind.as_str() {
                        "init" => {
                            a.model = ev.model.clone();
                            drop(a);
                            this.log(&aid, "STREAM", format!("[init] model={} mode={}", ev.model, ev.permission_mode), Some(tid.clone()));
                        }
                        "step_update" => {
                            if let Some(i) = ev.step_index {
                                a.steps = a.steps.max(i + 1);
                            } else if ev.step_type == "step_finish" {
                                a.steps += 1;
                            }
                            if ev.input_tokens > 0 || ev.output_tokens > 0 || ev.thinking_tokens > 0 || ev.total_tokens > 0 {
                                a.input += ev.input_tokens;
                                a.output += ev.output_tokens;
                                a.thinking += ev.thinking_tokens;
                                a.total += if ev.total_tokens > 0 {
                                    ev.total_tokens
                                } else {
                                    ev.input_tokens + ev.output_tokens + ev.thinking_tokens
                                };
                            }
                            let steps = a.steps;
                            if !ev.text_delta.is_empty() {
                                a.deltas.push(ev.text_delta.clone());
                            }
                            drop(a);
                            this.update(&aid, |s| s.step_count = steps);
                            if !ev.text_delta.is_empty() {
                                this.log(&aid, "STREAM", ev.text_delta, Some(tid.clone()));
                            } else if !ev.step_type.is_empty() {
                                this.log(&aid, "TOOL", format!("[step {}] {} -> {}", ev.step_index.unwrap_or(steps), ev.step_type, ev.step_state), Some(tid.clone()));
                            }
                        }
                        "result" => {
                            if !ev.final_response.is_empty() {
                                a.final_response = ev.final_response;
                            }
                            if ev.total_tokens > 0 || ev.input_tokens > 0 || ev.output_tokens > 0 || ev.thinking_tokens > 0 {
                                a.input = ev.input_tokens;
                                a.output = ev.output_tokens;
                                a.thinking = ev.thinking_tokens;
                                a.total = if ev.total_tokens > 0 {
                                    ev.total_tokens
                                } else {
                                    ev.input_tokens + ev.output_tokens + ev.thinking_tokens
                                };
                            }
                        }
                        "error" => {
                            let msg = if !ev.final_response.is_empty() {
                                ev.final_response.clone()
                            } else {
                                ev.raw.clone()
                            };
                            drop(a);
                            if !msg.trim().is_empty() {
                                err_buf.lock().unwrap().push(msg.clone());
                                this.log(&aid, "ERROR", msg, Some(tid.clone()));
                            }
                        }
                        _ => {
                            let is_json_obj = ev.raw.trim_start().starts_with('{')
                                && serde_json::from_str::<serde_json::Value>(&ev.raw).is_ok();
                            if !is_json_obj {
                                a.deltas.push(ev.raw.clone());
                            }
                            drop(a);
                            this.log(&aid, "STREAM", ev.raw, Some(tid.clone()));
                        }
                    }
                }
            })
        };
        let err_task = {
            let stderr = child.stderr.take().unwrap();
            let (buf, this, aid, tid) = (stderr_buf.clone(), self.clone(), aid.clone(), task.task_id.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let safe = redact_text(&line);
                    if !safe.trim().is_empty() {
                        buf.lock().unwrap().push(safe.clone());
                        this.log(&aid, "STDERR", safe, Some(tid.clone()));
                    }
                }
            })
        };

        // Supervise: the deadline only counts time the agent is NOT paused.
        let t0 = Instant::now();
        let mut remaining = task.timeout_seconds.max(1) as f64;
        let mut last = Instant::now();
        let (mut timed_out, mut cancelled) = (false, false);
        let exit_status = loop {
            tokio::select! {
                st = child.wait() => break st.ok(),
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f64();
            last = now;
            if cancel.load(Ordering::SeqCst) || self.db.get_task(&task.task_id).is_some_and(|t| t.status == TaskStatus::Cancelled) {
                cancelled = true;
            } else if !paused.load(Ordering::SeqCst) {
                remaining -= dt;
                if remaining <= 0.0 {
                    timed_out = true;
                }
            }
            if cancelled || timed_out {
                platform::terminate_process_tree(pid);
                if tokio::time::timeout(Duration::from_millis(1500), child.wait()).await.is_err() {
                    platform::kill_process_tree(pid);
                    let _ = child.wait().await;
                }
                break None;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(3), async {
            let _ = out_task.await;
            let _ = err_task.await;
        })
        .await;

        // The process may have died from our own SIGTERM (stop / user cancel) before the
        // supervisor tick observed the flag; re-check so such exits are never counted as failures.
        if !timed_out
            && (cancel.load(Ordering::SeqCst)
                || self.db.get_task(&task.task_id).is_some_and(|t| t.status == TaskStatus::Cancelled))
        {
            cancelled = true;
        }

        let a = acc.lock().unwrap();
        let stderr_text = stderr_buf.lock().unwrap().join("\n");
        let response = if a.final_response.is_empty() { a.deltas.join("\n") } else { a.final_response.clone() };
        let code = exit_status.and_then(|s| s.code()).unwrap_or(-1);
        let mut r = TurnResult {
            exit_code: code,
            status: TurnStatus::Success,
            response_text: response.trim().to_string(),
            stderr_text,
            conversation_id: a.conv_id.clone(),
            reported_model: a.model.clone(),
            duration_seconds: t0.elapsed().as_secs_f64(),
            input_tokens: a.input,
            output_tokens: a.output,
            thinking_tokens: a.thinking,
            total_tokens: a.total,
            step_count: a.steps,
        };
        r.status = if cancelled {
            TurnStatus::Cancelled
        } else if timed_out {
            TurnStatus::Timeout
        } else if code != 0 {
            match classify_cli_failure(&format!("{}\n{}", r.stderr_text, r.response_text)) {
                Some((CliFailureKind::RateLimit, _)) => TurnStatus::RateLimited,
                Some((CliFailureKind::AuthError, _)) => TurnStatus::AuthError,
                None => TurnStatus::Error,
            }
        } else {
            TurnStatus::Success
        };
        r
    }
}
