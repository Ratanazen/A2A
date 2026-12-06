//! 8-Stage A2A Workflow Orchestrator:
//! Plan -> Assign -> Implement -> Test -> Review -> Fix -> Retest -> Report.
//! Handles prompt validation, multi-agent dispatch, structured A2A handoffs, worktree snapshot
//! propagation, bounded fix/retest loops, and human approval gates.

use crate::agent_runner::AgentSessionManager;
use crate::cli_adapter::{TurnResult, TurnStatus};
use crate::db::Database;
use crate::events::{AppEvent, EventBus};
use crate::git_workspace::GitWorkspaceManager;
use crate::models::{
    A2AMessage, AgentProfile, AgentRole, AgentStatus, ApprovalGate, ApprovalStatus, LogEntry,
    MessageType, SubmissionReceipt, TaskPriority, TaskRecord, TaskStatus, WorkInvite,
    WorkInviteStatus, WorkflowRun, WorkflowStage, account_slot_short_badge, format_token_count,
    new_id, now_ts,
};
use regex::Regex;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub fn parse_qa_verdict(text: &str) -> &'static str {
    static FAIL_EXPLICIT: OnceLock<Regex> = OnceLock::new();
    static PASS_EXPLICIT: OnceLock<Regex> = OnceLock::new();
    static FAIL_GENERIC: OnceLock<Regex> = OnceLock::new();
    static ZERO_FAILED: OnceLock<Regex> = OnceLock::new();

    let upper = text.to_ascii_uppercase();
    let fail_exp =
        FAIL_EXPLICIT.get_or_init(|| Regex::new(r"\b(?:VERDICT|STATUS)\s*:\s*FAIL\b").unwrap());
    if fail_exp.is_match(&upper) {
        return "FAIL";
    }
    let pass_exp =
        PASS_EXPLICIT.get_or_init(|| Regex::new(r"\b(?:VERDICT|STATUS)\s*:\s*PASS\b").unwrap());
    if pass_exp.is_match(&upper) {
        return "PASS";
    }
    let zero_fail = ZERO_FAILED.get_or_init(|| Regex::new(r"\b0\s+FAILED\b").unwrap());
    let fail_gen = FAIL_GENERIC.get_or_init(|| Regex::new(r"\bFAIL(?:ED|URE)?\b").unwrap());
    if fail_gen.is_match(&upper) && !zero_fail.is_match(&upper) {
        return "FAIL";
    }
    "PASS"
}

pub fn parse_review_verdict(text: &str) -> &'static str {
    static REQ_RE: OnceLock<Regex> = OnceLock::new();
    static APP_RE: OnceLock<Regex> = OnceLock::new();

    let upper = text.to_ascii_uppercase();
    let req_re = REQ_RE
        .get_or_init(|| Regex::new(r"\bVERDICT\s*:\s*(?:CHANGES_REQUESTED|REJECT(?:ED)?)\b").unwrap());
    if req_re.is_match(&upper) {
        return "CHANGES_REQUESTED";
    }
    let app_re = APP_RE.get_or_init(|| Regex::new(r"\bVERDICT\s*:\s*APPROVED\b").unwrap());
    if app_re.is_match(&upper) {
        return "APPROVED";
    }
    if upper.contains("CHANGES_REQUESTED") || upper.contains("REJECTED") {
        return "CHANGES_REQUESTED";
    }
    "APPROVED"
}

#[derive(Clone)]
pub struct A2AOrchestrator {
    pub db: Database,
    pub bus: EventBus,
    pub git: GitWorkspaceManager,
    pub sessions: AgentSessionManager,
    pub recovered_task_ids: Vec<String>,
}

impl A2AOrchestrator {
    pub fn new(
        db: Database,
        bus: EventBus,
        git: GitWorkspaceManager,
        sessions: AgentSessionManager,
    ) -> Self {
        let recovered = db.recover_after_restart();
        let orch = Self {
            db,
            bus,
            git,
            sessions,
            recovered_task_ids: recovered,
        };
        let hook_orch = orch.clone();
        orch.sessions.set_completion_hook(Arc::new(
            move |profile, task, result, cwd| {
                hook_orch.on_agent_task_finished(&profile, &task, &result, &cwd);
            },
        ));
        orch
    }

    pub fn validate_prompt_submission(
        &self,
        task_instructions: &str,
        selected_agent_ids: &[String],
        project_path: &str,
    ) -> Result<(), String> {
        if task_instructions.trim().is_empty() {
            return Err("Task-specific instructions cannot be empty.".into());
        }
        if selected_agent_ids.is_empty() {
            return Err("Select at least one target agent before submitting.".into());
        }
        if project_path.trim().is_empty() || !Path::new(project_path.trim()).is_dir() {
            return Err(format!(
                "Project workspace directory does not exist: {project_path}"
            ));
        }

        let known: HashMap<String, AgentProfile> = self
            .db
            .list_agent_profiles()
            .into_iter()
            .map(|p| (p.agent_id.clone(), p))
            .collect();

        for aid in selected_agent_ids {
            let Some(prof) = known.get(aid) else {
                return Err(format!("Unknown agent '{aid}'."));
            };
            if !prof.enabled {
                return Err(format!(
                    "Agent '{}' is disabled. Enable it in Agents before dispatching.",
                    prof.display_name
                ));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn submit_prompt_to_agents(
        &self,
        title: &str,
        shared_instructions: &str,
        task_instructions: &str,
        selected_agent_ids: &[String],
        project_path: &str,
        approval_required: bool,
        orchestrated_pipeline: bool,
        priority: TaskPriority,
        role_assignments: &HashMap<String, String>,
        auto_start_agents: bool,
    ) -> (bool, String, Vec<SubmissionReceipt>, Option<WorkflowRun>) {
        // Deduplicate while preserving order
        let mut seen = BTreeSet::new();
        let unique_ids: Vec<String> = selected_agent_ids
            .iter()
            .filter(|id| seen.insert((*id).clone()))
            .cloned()
            .collect();

        if let Err(err) =
            self.validate_prompt_submission(task_instructions, &unique_ids, project_path)
        {
            return (false, err, Vec::new(), None);
        }

        let resolved_proj = Path::new(project_path.trim())
            .canonicalize()
            .unwrap_or_else(|_| Path::new(project_path.trim()).to_path_buf())
            .to_string_lossy()
            .into_owned();

        // Safety rule: inspect git status before dispatching any work
        let ws = self.git.inspect_workspace(&resolved_proj);
        self.db.record_audit(
            "prompt_submit",
            "user",
            &format!(
                "Inspected workspace '{}' (git={}, branch={}, dirty={}) before submission.",
                resolved_proj,
                ws.is_git_repo,
                ws.branch,
                ws.dirty_files.len()
            ),
        );

        let effective_title = if title.trim().is_empty() {
            task_instructions
                .trim()
                .lines()
                .next()
                .unwrap_or("A2A Task")
                .chars()
                .take(72)
                .collect::<String>()
        } else {
            title.trim().to_string()
        };

        if orchestrated_pipeline {
            match self
                .start_workflow_pipeline(
                    &effective_title,
                    &resolved_proj,
                    shared_instructions,
                    task_instructions,
                    approval_required,
                    priority,
                    auto_start_agents,
                )
                .await
            {
                Ok((wf, receipts)) => {
                    return (
                        true,
                        format!("Started 8-stage A2A workflow {}.", wf.workflow_id),
                        receipts,
                        Some(wf),
                    );
                }
                Err(e) => return (false, format!("Failed starting workflow: {e}"), Vec::new(), None),
            }
        }

        let timeout_sec: u64 = self
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180);
        let max_retries: u32 = self
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2);

        let mut receipts = Vec::new();
        for aid in &unique_ids {
            let Some(profile) = self.db.get_agent_profile(aid) else {
                continue;
            };
            let st = self.sessions.get_state(aid);
            if st.status == AgentStatus::PausedRateLimit {
                receipts.push(SubmissionReceipt {
                    agent_id: aid.clone(),
                    agent_name: profile.display_name.clone(),
                    task_id: None,
                    accepted: false,
                    status: "rejected_rate_limited".into(),
                    detail: "Agent is paused due to quota/rate limit.".into(),
                });
                continue;
            }

            let role_note = role_assignments
                .get(aid)
                .map(|s| s.trim())
                .unwrap_or_default();
            let desc = if role_note.is_empty() {
                task_instructions.trim().to_string()
            } else {
                format!(
                    "### Agent-Specific Assignment ({})\n{role_note}\n\n{}",
                    profile.role.short_name(),
                    task_instructions.trim()
                )
            };

            let task = TaskRecord {
                task_id: new_id("TSK"),
                title: format!("[{}] {}", profile.role.short_name(), effective_title),
                description: desc,
                shared_instructions: shared_instructions.trim().to_string(),
                acceptance_criteria: String::new(),
                priority: priority as i64,
                owner_agent_id: aid.clone(),
                target_role: profile.role,
                workflow_id: None,
                workflow_stage: String::new(),
                status: TaskStatus::Pending,
                require_approval: approval_required,
                timeout_seconds: timeout_sec,
                max_retries,
                retry_count: 0,
                dependencies: Vec::new(),
                project_path: resolved_proj.clone(),
                worktree_path: String::new(),
                result_summary: String::new(),
                error_message: String::new(),
                conversation_id: String::new(),
                created_at: now_ts(),
                updated_at: now_ts(),
                started_at: None,
                completed_at: None,
            };
            match self.db.create_task(task) {
                Ok(created) => {
                    if auto_start_agents && st.status == AgentStatus::Stopped {
                        let _ = self.sessions.start_agent(aid).await;
                    }
                    receipts.push(SubmissionReceipt {
                        agent_id: aid.clone(),
                        agent_name: profile.display_name,
                        task_id: Some(created.task_id.clone()),
                        accepted: true,
                        status: created.status.as_str().into(),
                        detail: if approval_required {
                            "Queued awaiting human approval gate".into()
                        } else {
                            "Queued and ready for execution".into()
                        },
                    });
                    self.bus.publish(AppEvent::TaskUpdated(created.task_id));
                }
                Err(e) => {
                    receipts.push(SubmissionReceipt {
                        agent_id: aid.clone(),
                        agent_name: profile.display_name,
                        task_id: None,
                        accepted: false,
                        status: "db_error".into(),
                        detail: e.to_string(),
                    });
                }
            }
        }

        if approval_required {
            self.bus.publish(AppEvent::ApprovalGateChanged);
        }
        self.sessions.notify_queue_changed();

        let accepted_cnt = receipts.iter().filter(|r| r.accepted).count();
        if accepted_cnt == 0 {
            (
                false,
                "No selected agents could accept tasks.".into(),
                receipts,
                None,
            )
        } else {
            (
                true,
                format!("Dispatched task to {accepted_cnt}/{} selected agent(s).", receipts.len()),
                receipts,
                None,
            )
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_workflow_pipeline(
        &self,
        title: &str,
        project_path: &str,
        shared_instructions: &str,
        task_instructions: &str,
        approval_required: bool,
        priority: TaskPriority,
        auto_start_agents: bool,
    ) -> anyhow::Result<(WorkflowRun, Vec<SubmissionReceipt>)> {
        let max_fix: u32 = self
            .db
            .get_setting_or("max_fix_cycles", "2")
            .parse()
            .unwrap_or(2);
        let timeout_sec: u64 = self
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180);
        let max_retries: u32 = self
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2);

        let wf = self.db.create_workflow(WorkflowRun {
            workflow_id: new_id("WF"),
            title: title.into(),
            project_path: project_path.into(),
            shared_instructions: shared_instructions.into(),
            task_instructions: task_instructions.into(),
            approval_mode: if approval_required {
                "approval_required".into()
            } else {
                "auto".into()
            },
            current_stage: WorkflowStage::Plan,
            status: "running".into(),
            fix_cycle: 0,
            max_fix_cycles: max_fix,
            final_report: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
        })?;

        let plan_task = self.db.create_task(TaskRecord {
            task_id: new_id("TSK"),
            title: format!("[Stage 1: Plan] {title}"),
            description: format!(
                "Analyze the workspace and requirements below. Produce:\n\
                 1. Architectural design & affected modules\n\
                 2. Concrete implementation steps for Agent 2 (Developer)\n\
                 3. Verification test plan for Agent 3 (Tester / QA)\n\
                 4. Acceptance & security criteria for Agent 4 (Reviewer)\n\n\
                 ### User Task\n{task_instructions}"
            ),
            shared_instructions: shared_instructions.into(),
            acceptance_criteria: "Architecture plan, interfaces, and acceptance criteria defined."
                .into(),
            priority: priority as i64,
            owner_agent_id: "architect".into(),
            target_role: AgentRole::Architect,
            workflow_id: Some(wf.workflow_id.clone()),
            workflow_stage: WorkflowStage::Plan.as_str().into(),
            status: TaskStatus::Pending,
            require_approval: false, // Plan is read-only; Assign/Implement gates modifications
            timeout_seconds: timeout_sec,
            max_retries,
            retry_count: 0,
            dependencies: Vec::new(),
            project_path: project_path.into(),
            worktree_path: String::new(),
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
            started_at: None,
            completed_at: None,
        })?;

        let mut receipts = Vec::new();
        for profile in self.db.list_agent_profiles() {
            if auto_start_agents && profile.enabled {
                let st = self.sessions.get_state(&profile.agent_id);
                if st.status == AgentStatus::Stopped {
                    let _ = self.sessions.start_agent(&profile.agent_id).await;
                }
            }
            let is_arch = profile.agent_id == "architect";
            receipts.push(SubmissionReceipt {
                agent_id: profile.agent_id,
                agent_name: profile.display_name,
                task_id: if is_arch {
                    Some(plan_task.task_id.clone())
                } else {
                    None
                },
                accepted: true,
                status: if is_arch {
                    "running_plan".into()
                } else {
                    "standby_pipeline".into()
                },
                detail: if is_arch {
                    format!("Assigned Stage 1 (Plan) in {}", wf.workflow_id)
                } else {
                    format!("Enrolled in workflow {} ({} stage)", wf.workflow_id, profile.role.short_name())
                },
            });
        }

        self.bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: "system".into(),
            level: "INFO".into(),
            message: format!(
                "Launched 8-stage A2A workflow '{}' ({}) -> Stage: Plan.",
                wf.title, wf.workflow_id
            ),
            task_id: Some(plan_task.task_id.clone()),
        });
        self.bus.publish(AppEvent::TaskUpdated(plan_task.task_id));
        self.bus
            .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
        self.sessions.notify_queue_changed();
        Ok((wf, receipts))
    }

    fn on_agent_task_finished(
        &self,
        profile: &AgentProfile,
        task: &TaskRecord,
        result: &TurnResult,
        cwd_path: &str,
    ) {
        let mut diff_stat = String::new();
        let mut modified_files = Vec::new();
        if !cwd_path.is_empty() && Path::new(cwd_path).starts_with(&self.git.worktree_root) {
            let (ds, _, files) = self.git.capture_worktree_diff(cwd_path);
            diff_stat = ds;
            modified_files = files;
        }

        let Some(wf_id) = task.workflow_id.as_deref() else {
            let summary = result
                .response_text
                .lines()
                .next()
                .unwrap_or(&task.title)
                .chars()
                .take(180)
                .collect::<String>();
            let recip = if profile.agent_id != "architect" {
                "architect"
            } else {
                "all"
            };
            let mut ev = HashMap::new();
            ev.insert("exit_code".into(), result.exit_code.to_string());
            ev.insert("tokens".into(), result.total_tokens.to_string());
            self.attach_a2a_agent_evidence(&mut ev, &profile.agent_id, recip);
            let _ = self.db.record_a2a_message(&A2AMessage {
                message_id: new_id("MSG"),
                workflow_id: None,
                task_id: Some(task.task_id.clone()),
                sender_agent_id: profile.agent_id.clone(),
                recipient_agent_id: recip.into(),
                message_type: MessageType::Handoff,
                verdict: if result.status == TurnStatus::Success {
                    "PASS".into()
                } else {
                    "FAIL".into()
                },
                summary,
                details: if result.response_text.is_empty() {
                    result.stderr_text.clone()
                } else {
                    result.response_text.clone()
                },
                git_diff_stat: diff_stat,
                modified_files,
                evidence: ev,
                created_at: now_ts(),
            });
            self.bus.publish(AppEvent::A2AMessageRecorded);
            return;
        };

        let Some(wf) = self.db.get_workflow(wf_id) else {
            return;
        };
        if matches!(wf.status.as_str(), "cancelled" | "failed" | "completed") {
            return;
        }

        if result.status != TurnStatus::Success {
            let rep = format!(
                "Workflow halted at stage '{}': {}",
                task.workflow_stage, task.error_message
            );
            self.db.update_workflow(
                &wf.workflow_id,
                Some(WorkflowStage::Failed),
                Some("failed"),
                None,
                Some(&rep),
            );
            self.bus
                .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
            return;
        }

        let timeout_sec: u64 = self
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180);
        let max_retries: u32 = self
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2);

        match WorkflowStage::from_str(&task.workflow_stage) {
            WorkflowStage::Plan => {
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: new_id("MSG"),
                    workflow_id: Some(wf.workflow_id.clone()),
                    task_id: Some(task.task_id.clone()),
                    sender_agent_id: "architect".into(),
                    recipient_agent_id: "developer".into(),
                    message_type: MessageType::Plan,
                    verdict: "APPROVED".into(),
                    summary: format!("Architecture plan ready for '{}'.", wf.title),
                    details: result.response_text.clone(),
                    git_diff_stat: String::new(),
                    modified_files: Vec::new(),
                    evidence: HashMap::new(),
                    created_at: now_ts(),
                });

                self.db.update_workflow(
                    &wf.workflow_id,
                    Some(WorkflowStage::Assign),
                    Some("running"),
                    None,
                    None,
                );
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: new_id("MSG"),
                    workflow_id: Some(wf.workflow_id.clone()),
                    task_id: Some(task.task_id.clone()),
                    sender_agent_id: "orchestrator".into(),
                    recipient_agent_id: "developer".into(),
                    message_type: MessageType::Assignment,
                    verdict: "ASSIGNED".into(),
                    summary: "Assigned implementation to Agent 2 (Developer) in isolated worktree."
                        .into(),
                    details: format!("Approval mode: {}", wf.approval_mode),
                    git_diff_stat: String::new(),
                    modified_files: Vec::new(),
                    evidence: HashMap::new(),
                    created_at: now_ts(),
                });
                self.bus.publish(AppEvent::A2AMessageRecorded);

                let gate_impl = wf.approval_mode == "approval_required";
                self.db.update_workflow(
                    &wf.workflow_id,
                    Some(WorkflowStage::Implement),
                    Some(if gate_impl {
                        "awaiting_approval"
                    } else {
                        "running"
                    }),
                    None,
                    None,
                );
                let _ = self.db.create_task(TaskRecord {
                    task_id: new_id("TSK"),
                    title: format!("[Stage 3: Implement] {}", wf.title),
                    description: format!(
                        "Implement the Architect's plan inside your isolated workspace.\n\n\
                         ### Original Task\n{}",
                        wf.task_instructions
                    ),
                    shared_instructions: wf.shared_instructions.clone(),
                    acceptance_criteria: "Clean implementation matching Architect's plan.".into(),
                    priority: TaskPriority::High as i64,
                    owner_agent_id: "developer".into(),
                    target_role: AgentRole::Developer,
                    workflow_id: Some(wf.workflow_id.clone()),
                    workflow_stage: WorkflowStage::Implement.as_str().into(),
                    status: TaskStatus::Pending,
                    require_approval: gate_impl,
                    timeout_seconds: timeout_sec,
                    max_retries,
                    retry_count: 0,
                    dependencies: vec![task.task_id.clone()],
                    project_path: wf.project_path.clone(),
                    worktree_path: String::new(),
                    result_summary: String::new(),
                    error_message: String::new(),
                    conversation_id: String::new(),
                    created_at: now_ts(),
                    updated_at: now_ts(),
                    started_at: None,
                    completed_at: None,
                });
                if gate_impl {
                    self.bus.publish(AppEvent::ApprovalGateChanged);
                }
                self.bus
                    .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
                self.sessions.notify_queue_changed();
            }

            WorkflowStage::Implement | WorkflowStage::Fix => {
                let is_fix = WorkflowStage::from_str(&task.workflow_stage) == WorkflowStage::Fix;
                let mut ev = HashMap::new();
                if !cwd_path.is_empty() {
                    ev.insert("worktree_path".into(), cwd_path.into());
                }
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: new_id("MSG"),
                    workflow_id: Some(wf.workflow_id.clone()),
                    task_id: Some(task.task_id.clone()),
                    sender_agent_id: "developer".into(),
                    recipient_agent_id: "tester".into(),
                    message_type: MessageType::ImplementationReport,
                    verdict: "IMPLEMENTED".into(),
                    summary: format!(
                        "Developer completed {} ({} file(s) changed).",
                        if is_fix {
                            format!("fix cycle {}", wf.fix_cycle)
                        } else {
                            "implementation".into()
                        },
                        modified_files.len()
                    ),
                    details: result.response_text.clone(),
                    git_diff_stat: diff_stat,
                    modified_files,
                    evidence: ev,
                    created_at: now_ts(),
                });
                self.bus.publish(AppEvent::A2AMessageRecorded);

                let mut tester_wt = String::new();
                let ws = self.git.inspect_workspace(&wf.project_path);
                if ws.is_git_repo
                    && ws.has_commits
                    && !cwd_path.is_empty()
                    && Path::new(cwd_path).starts_with(&self.git.worktree_root)
                    && let Ok(tw) = self
                        .git
                        .ensure_agent_worktree(&wf.project_path, "tester", false)
                    && self.git.sync_worktree_snapshot(cwd_path, &tw.path).is_ok()
                {
                    tester_wt = tw.path;
                }

                let qa_stage = if is_fix {
                    WorkflowStage::Retest
                } else {
                    WorkflowStage::Test
                };
                self.db
                    .update_workflow(&wf.workflow_id, Some(qa_stage), Some("running"), None, None);
                let _ = self.db.create_task(TaskRecord {
                    task_id: new_id("TSK"),
                    title: format!(
                        "[Stage {}: {}] {}",
                        if is_fix { "7" } else { "4" },
                        if is_fix { "Retest" } else { "Test" },
                        wf.title
                    ),
                    description: concat!(
                        "Run unit, integration, and regression checks against the Developer's ",
                        "changes in your isolated QA workspace. Provide exit codes and conclude ",
                        "with `VERDICT: PASS` or `VERDICT: FAIL`."
                    )
                    .into(),
                    shared_instructions: wf.shared_instructions.clone(),
                    acceptance_criteria: "Tests executed with explicit PASS or FAIL verdict.".into(),
                    priority: TaskPriority::High as i64,
                    owner_agent_id: "tester".into(),
                    target_role: AgentRole::Tester,
                    workflow_id: Some(wf.workflow_id.clone()),
                    workflow_stage: qa_stage.as_str().into(),
                    status: TaskStatus::Pending,
                    require_approval: false,
                    timeout_seconds: timeout_sec,
                    max_retries,
                    retry_count: 0,
                    dependencies: vec![task.task_id.clone()],
                    project_path: wf.project_path.clone(),
                    worktree_path: tester_wt,
                    result_summary: String::new(),
                    error_message: String::new(),
                    conversation_id: String::new(),
                    created_at: now_ts(),
                    updated_at: now_ts(),
                    started_at: None,
                    completed_at: None,
                });
                self.bus
                    .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
                self.sessions.notify_queue_changed();
            }

            WorkflowStage::Test | WorkflowStage::Retest => {
                let is_retest =
                    WorkflowStage::from_str(&task.workflow_stage) == WorkflowStage::Retest;
                let verdict = parse_qa_verdict(&result.response_text);
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: new_id("MSG"),
                    workflow_id: Some(wf.workflow_id.clone()),
                    task_id: Some(task.task_id.clone()),
                    sender_agent_id: "tester".into(),
                    recipient_agent_id: if verdict == "PASS" {
                        "reviewer".into()
                    } else {
                        "developer".into()
                    },
                    message_type: if is_retest {
                        MessageType::RetestEvidence
                    } else {
                        MessageType::TestEvidence
                    },
                    verdict: verdict.into(),
                    summary: format!(
                        "QA {} verdict: {verdict}",
                        if is_retest { "retest" } else { "test" }
                    ),
                    details: result.response_text.clone(),
                    git_diff_stat: diff_stat,
                    modified_files,
                    evidence: HashMap::new(),
                    created_at: now_ts(),
                });
                self.bus.publish(AppEvent::A2AMessageRecorded);

                if verdict == "FAIL" {
                    if wf.fix_cycle < wf.max_fix_cycles {
                        self.schedule_fix_stage(
                            &wf,
                            &task.task_id,
                            &format!("QA reported FAIL:\n{}", result.response_text),
                        );
                    } else {
                        self.finalize_workflow_report(
                            &wf,
                            "FAILED_MAX_FIX_CYCLES",
                            "QA still failing after maximum bounded fix cycles.",
                        );
                    }
                    return;
                }

                let mut rev_wt = String::new();
                let dev_wt = self.latest_developer_worktree(&wf.workflow_id);
                let ws = self.git.inspect_workspace(&wf.project_path);
                if ws.is_git_repo
                    && ws.has_commits
                    && !dev_wt.is_empty()
                    && Path::new(&dev_wt).is_dir()
                    && let Ok(rw) = self
                        .git
                        .ensure_agent_worktree(&wf.project_path, "reviewer", false)
                    && self.git.sync_worktree_snapshot(&dev_wt, &rw.path).is_ok()
                {
                    rev_wt = rw.path;
                }

                self.db.update_workflow(
                    &wf.workflow_id,
                    Some(WorkflowStage::Review),
                    Some("running"),
                    None,
                    None,
                );
                let _ = self.db.create_task(TaskRecord {
                    task_id: new_id("TSK"),
                    title: format!("[Stage 5: Review] {}", wf.title),
                    description: concat!(
                        "Independently review code quality, security, regressions, and ",
                        "requirements adherence using QA evidence. Conclude with ",
                        "`VERDICT: APPROVED` or `VERDICT: CHANGES_REQUESTED`."
                    )
                    .into(),
                    shared_instructions: wf.shared_instructions.clone(),
                    acceptance_criteria: "Explicit APPROVED or CHANGES_REQUESTED verdict.".into(),
                    priority: TaskPriority::High as i64,
                    owner_agent_id: "reviewer".into(),
                    target_role: AgentRole::Reviewer,
                    workflow_id: Some(wf.workflow_id.clone()),
                    workflow_stage: WorkflowStage::Review.as_str().into(),
                    status: TaskStatus::Pending,
                    require_approval: false,
                    timeout_seconds: timeout_sec,
                    max_retries,
                    retry_count: 0,
                    dependencies: vec![task.task_id.clone()],
                    project_path: wf.project_path.clone(),
                    worktree_path: rev_wt,
                    result_summary: String::new(),
                    error_message: String::new(),
                    conversation_id: String::new(),
                    created_at: now_ts(),
                    updated_at: now_ts(),
                    started_at: None,
                    completed_at: None,
                });
                self.bus
                    .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
                self.sessions.notify_queue_changed();
            }

            WorkflowStage::Review => {
                let verdict = parse_review_verdict(&result.response_text);
                let _ = self.db.record_a2a_message(&A2AMessage {
                    message_id: new_id("MSG"),
                    workflow_id: Some(wf.workflow_id.clone()),
                    task_id: Some(task.task_id.clone()),
                    sender_agent_id: "reviewer".into(),
                    recipient_agent_id: if verdict == "APPROVED" {
                        "orchestrator".into()
                    } else {
                        "developer".into()
                    },
                    message_type: MessageType::ReviewVerdict,
                    verdict: verdict.into(),
                    summary: format!("Independent Reviewer verdict: {verdict}"),
                    details: result.response_text.clone(),
                    git_diff_stat: diff_stat,
                    modified_files,
                    evidence: HashMap::new(),
                    created_at: now_ts(),
                });
                self.bus.publish(AppEvent::A2AMessageRecorded);

                if verdict == "CHANGES_REQUESTED" {
                    if wf.fix_cycle < wf.max_fix_cycles {
                        self.schedule_fix_stage(
                            &wf,
                            &task.task_id,
                            &format!("Reviewer requested changes:\n{}", result.response_text),
                        );
                    } else {
                        self.finalize_workflow_report(
                            &wf,
                            "REJECTED_BY_REVIEWER",
                            "Reviewer requested changes after maximum bounded fix cycles.",
                        );
                    }
                    return;
                }

                self.finalize_workflow_report(
                    &wf,
                    "APPROVED",
                    "All stages (Plan, Implement, Test, Review) passed with evidence.",
                );
            }
            _ => {}
        }
    }

    fn latest_developer_worktree(&self, workflow_id: &str) -> String {
        for m in self
            .db
            .list_a2a_messages(Some(workflow_id), None, 200)
            .into_iter()
            .rev()
        {
            if m.sender_agent_id == "developer"
                && let Some(wt) = m.evidence.get("worktree_path")
                && !wt.is_empty()
            {
                return wt.clone();
            }
        }
        String::new()
    }

    fn schedule_fix_stage(&self, wf: &WorkflowRun, parent_task_id: &str, reason: &str) {
        let next_cycle = wf.fix_cycle + 1;
        self.db.update_workflow(
            &wf.workflow_id,
            Some(WorkflowStage::Fix),
            Some("running"),
            Some(next_cycle),
            None,
        );
        let _ = self.db.record_a2a_message(&A2AMessage {
            message_id: new_id("MSG"),
            workflow_id: Some(wf.workflow_id.clone()),
            task_id: Some(parent_task_id.into()),
            sender_agent_id: "orchestrator".into(),
            recipient_agent_id: "developer".into(),
            message_type: MessageType::FixRequest,
            verdict: "FIX_REQUIRED".into(),
            summary: format!("Scheduled Fix Cycle {next_cycle}/{}.", wf.max_fix_cycles),
            details: reason.into(),
            git_diff_stat: String::new(),
            modified_files: Vec::new(),
            evidence: HashMap::new(),
            created_at: now_ts(),
        });
        self.bus.publish(AppEvent::A2AMessageRecorded);

        let dev_wt = self.latest_developer_worktree(&wf.workflow_id);
        let timeout_sec: u64 = self
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180);
        let max_retries: u32 = self
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2);

        let _ = self.db.create_task(TaskRecord {
            task_id: new_id("TSK"),
            title: format!("[Stage 6: Fix #{next_cycle}] {}", wf.title),
            description: format!(
                "Address all issues raised in Fix Cycle {next_cycle}:\n\n{reason}\n\n\
                 Apply minimal, clean fixes inside your isolated workspace."
            ),
            shared_instructions: wf.shared_instructions.clone(),
            acceptance_criteria: "All QA/Reviewer defects fixed cleanly.".into(),
            priority: TaskPriority::Critical as i64,
            owner_agent_id: "developer".into(),
            target_role: AgentRole::Developer,
            workflow_id: Some(wf.workflow_id.clone()),
            workflow_stage: WorkflowStage::Fix.as_str().into(),
            status: TaskStatus::Pending,
            require_approval: false,
            timeout_seconds: timeout_sec,
            max_retries,
            retry_count: 0,
            dependencies: vec![parent_task_id.into()],
            project_path: wf.project_path.clone(),
            worktree_path: dev_wt,
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: now_ts(),
            updated_at: now_ts(),
            started_at: None,
            completed_at: None,
        });
        self.bus
            .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
        self.sessions.notify_queue_changed();
    }

    fn finalize_workflow_report(&self, wf: &WorkflowRun, overall_verdict: &str, note: &str) {
        self.db.update_workflow(
            &wf.workflow_id,
            Some(WorkflowStage::Report),
            Some("running"),
            None,
            None,
        );
        let msgs = self.db.list_a2a_messages(Some(&wf.workflow_id), None, 200);
        let dev_wt = self.latest_developer_worktree(&wf.workflow_id);
        let (diff_stat, full_diff, modified_files) = if !dev_wt.is_empty() && Path::new(&dev_wt).is_dir()
        {
            self.git.capture_worktree_diff(&dev_wt)
        } else {
            (String::new(), String::new(), Vec::new())
        };

        let mut lines = vec![
            format!("# A2A Workflow Report: {}", wf.title),
            format!("- Workflow ID: {}", wf.workflow_id),
            format!("- Project: {}", wf.project_path),
            format!("- Overall Verdict: {overall_verdict}"),
            format!("- Fix Cycles Used: {} / {}", wf.fix_cycle, wf.max_fix_cycles),
            format!("- Summary: {note}"),
            String::new(),
            "## Stage Handoff Timeline".into(),
        ];
        for m in &msgs {
            lines.push(format!(
                "- [{}] {} -> {} ({}): {}",
                m.message_type.as_str().to_uppercase(),
                m.sender_agent_id,
                m.recipient_agent_id,
                m.verdict,
                m.summary
            ));
        }
        if !diff_stat.is_empty() {
            lines.push(String::new());
            lines.push("## Isolated Worktree Diff Stat".into());
            lines.push(diff_stat.clone());
        }
        let report_text = lines.join("\n");

        let mut ev = HashMap::new();
        if !dev_wt.is_empty() {
            ev.insert("worktree_path".into(), dev_wt.clone());
        }
        let _ = self.db.record_a2a_message(&A2AMessage {
            message_id: new_id("MSG"),
            workflow_id: Some(wf.workflow_id.clone()),
            task_id: None,
            sender_agent_id: "orchestrator".into(),
            recipient_agent_id: "all".into(),
            message_type: MessageType::FinalReport,
            verdict: overall_verdict.into(),
            summary: note.into(),
            details: report_text.clone(),
            git_diff_stat: diff_stat,
            modified_files: modified_files.clone(),
            evidence: ev,
            created_at: now_ts(),
        });
        self.bus.publish(AppEvent::A2AMessageRecorded);

        if overall_verdict == "APPROVED" && !modified_files.is_empty() && !dev_wt.is_empty() {
            let gate = ApprovalGate {
                gate_id: new_id("GATE"),
                workflow_id: Some(wf.workflow_id.clone()),
                task_id: None,
                gate_type: "apply_worktree".into(),
                title: format!("Apply Approved Changes to Workspace ({})", wf.title),
                description: format!(
                    "Workflow {} passed QA and Independent Review.\n\
                     Source isolated worktree: {}\n\
                     Modified files ({}): {}\n\
                     Approve to apply patch to main workspace (no automatic git commit/push).",
                    wf.workflow_id,
                    dev_wt,
                    modified_files.len(),
                    modified_files.join(", ")
                ),
                diff_preview: full_diff.chars().take(12000).collect(),
                status: ApprovalStatus::Pending,
                requested_at: now_ts(),
                decided_at: None,
                decision_note: String::new(),
            };
            let _ = self.db.create_approval_gate(&gate);
            self.bus.publish(AppEvent::ApprovalGateChanged);
        }

        let (stage, status) = if overall_verdict == "APPROVED" {
            (WorkflowStage::Completed, "completed")
        } else {
            (WorkflowStage::Failed, "failed")
        };
        self.db.update_workflow(
            &wf.workflow_id,
            Some(stage),
            Some(status),
            None,
            Some(&report_text),
        );
        self.bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: "system".into(),
            level: if overall_verdict == "APPROVED" {
                "INFO".into()
            } else {
                "WARN".into()
            },
            message: format!(
                "Workflow {} finished ({overall_verdict}): {note}",
                wf.workflow_id
            ),
            task_id: None,
        });
        self.bus
            .publish(AppEvent::WorkflowUpdated(wf.workflow_id.clone()));
    }

    pub fn decide_approval_gate(
        &self,
        gate_id: &str,
        approved: bool,
        note: &str,
    ) -> (bool, String) {
        let Some(gate) = self.db.get_approval_gate(gate_id) else {
            return (false, format!("Approval gate '{gate_id}' not found."));
        };
        if gate.status != ApprovalStatus::Pending {
            return (
                false,
                format!("Gate '{gate_id}' was already {}.", gate.status.as_str()),
            );
        }

        if let Err(e) = self.db.resolve_approval_gate(gate_id, approved, note) {
            return (false, format!("Failed updating gate: {e}"));
        }

        if approved && gate.gate_type == "apply_worktree"
            && let Some(wf_id) = gate.workflow_id.as_deref()
            && let Some(wf) = self.db.get_workflow(wf_id)
        {
            let dev_wt = self.latest_developer_worktree(wf_id);
            if !dev_wt.is_empty() {
                match self
                    .git
                    .apply_worktree_to_workspace(&wf.project_path, &dev_wt, gate_id)
                {
                    Ok(applied) => {
                        self.bus.publish(AppEvent::WorkspaceChanged);
                        self.bus.publish(AppEvent::ApprovalGateChanged);
                        return (
                            true,
                            format!("Approved and applied {} file(s) to workspace.", applied.len()),
                        );
                    }
                    Err(e) => {
                        return (
                            false,
                            format!("Gate approved, but applying patch failed safely: {e}"),
                        );
                    }
                }
            }
        }

        if gate.gate_type == "task_execution"
            && let Some(wf_id) = gate.workflow_id.as_deref()
        {
            if approved {
                self.db
                    .update_workflow(wf_id, None, Some("running"), None, None);
            } else {
                self.db.update_workflow(
                    wf_id,
                    Some(WorkflowStage::Cancelled),
                    Some("cancelled"),
                    None,
                    None,
                );
            }
            self.bus
                .publish(AppEvent::WorkflowUpdated(wf_id.to_string()));
        }

        self.sessions.notify_queue_changed();
        self.bus.publish(AppEvent::ApprovalGateChanged);
        if let Some(tid) = gate.task_id {
            self.bus.publish(AppEvent::TaskUpdated(tid));
        }
        (
            true,
            if approved {
                "Approval granted; execution unlocked.".into()
            } else {
                "Rejected at human approval gate.".into()
            },
        )
    }

    // ------------------------------------------------------------------
    // Multi-Project Work Invites
    // ------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub async fn send_work_invite(
        &self,
        project_id: &str,
        agent_id: &str,
        role: AgentRole,
        scope_note: &str,
        isolate_worktree: bool,
        require_approval: bool,
        auto_accept_and_enroll: bool,
        create_onboarding_task: bool,
    ) -> anyhow::Result<WorkInvite> {
        let Some(proj) = self.db.get_project(project_id) else {
            anyhow::bail!("Unknown project '{project_id}'.");
        };
        if !Path::new(&proj.path).is_dir() {
            anyhow::bail!("Project directory does not exist: {}", proj.path);
        }
        let Some(agent) = self.db.get_agent_profile(agent_id) else {
            anyhow::bail!("Unknown agent '{agent_id}'.");
        };

        let invite = self.db.create_work_invite(&WorkInvite {
            invite_id: new_id("INV"),
            project_id: proj.project_id.clone(),
            project_path: proj.path.clone(),
            agent_id: agent.agent_id.clone(),
            role,
            scope_note: scope_note.trim().to_string(),
            isolate_worktree,
            require_approval,
            status: WorkInviteStatus::Pending,
            created_at: now_ts(),
            responded_at: None,
        })?;

        self.db.record_audit(
            "work_invite_sent",
            "user",
            &format!(
                "Invited {} ({}) to project '{}' ({})",
                agent.display_name,
                role.short_name(),
                proj.name,
                invite.invite_id
            ),
        );
        self.bus.publish(AppEvent::WorkInvitesChanged);

        if auto_accept_and_enroll {
            let (_, _, updated) = self
                .respond_to_work_invite(&invite.invite_id, true, create_onboarding_task, true)
                .await;
            if let Some(inv) = updated {
                return Ok(inv);
            }
        }
        Ok(invite)
    }

    pub async fn respond_to_work_invite(
        &self,
        invite_id: &str,
        accept: bool,
        create_onboarding_task: bool,
        auto_start_agent: bool,
    ) -> (bool, String, Option<WorkInvite>) {
        let Some(invite) = self.db.get_work_invite(invite_id) else {
            return (false, format!("Work invite '{invite_id}' not found."), None);
        };
        let Some(agent) = self.db.get_agent_profile(&invite.agent_id) else {
            return (false, format!("Invited agent '{}' no longer exists.", invite.agent_id), None);
        };

        if !accept {
            let updated = self
                .db
                .update_work_invite_status(invite_id, WorkInviteStatus::Declined)
                .ok()
                .flatten();
            self.db.record_audit(
                "work_invite_declined",
                &invite.agent_id,
                &format!("Declined work invite {invite_id}."),
            );
            self.bus.publish(AppEvent::WorkInvitesChanged);
            return (true, format!("Declined invite for {}.", agent.display_name), updated);
        }

        // Inspect Git status first (Requirement: always inspect Git status before preparing workspaces)
        let ws = self.git.inspect_workspace(&invite.project_path);
        let mut wt_info_str = "main/read-only".to_string();
        let mut wt_path = String::new();
        if invite.isolate_worktree && ws.exists && ws.is_git_repo && ws.has_commits {
            match self
                .git
                .ensure_agent_worktree(&invite.project_path, &invite.agent_id, true)
            {
                Ok(wt) => {
                    wt_info_str = format!("isolated worktree {} ({})", wt.branch, wt.path);
                    wt_path = wt.path;
                }
                Err(e) => {
                    return (false, format!("Failed preparing isolated worktree: {e}"), Some(invite));
                }
            }
        }

        let updated = self
            .db
            .update_work_invite_status(invite_id, WorkInviteStatus::Accepted)
            .ok()
            .flatten();

        // Update agent's role/worktree policy to match accepted invitation
        let mut updated_agent = agent.clone();
        updated_agent.role = invite.role;
        updated_agent.isolate_worktree = invite.isolate_worktree;
        let _ = self.db.upsert_agent_profile(&updated_agent);

        let mut ev = HashMap::new();
        ev.insert("invite_id".into(), invite.invite_id.clone());
        ev.insert("project_path".into(), invite.project_path.clone());
        if !wt_path.is_empty() {
            ev.insert("worktree_path".into(), wt_path.clone());
        }
        let _ = self.db.record_a2a_message(&A2AMessage {
            message_id: new_id("MSG"),
            workflow_id: None,
            task_id: None,
            sender_agent_id: agent.agent_id.clone(),
            recipient_agent_id: "all".into(),
            message_type: MessageType::Handoff,
            verdict: "JOINED".into(),
            summary: format!(
                "{} joined '{}' as {} ({}).",
                agent.display_name,
                ws.project_name,
                invite.role.short_name(),
                wt_info_str
            ),
            details: invite.scope_note.clone(),
            git_diff_stat: String::new(),
            modified_files: Vec::new(),
            evidence: ev,
            created_at: now_ts(),
        });

        self.bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: agent.agent_id.clone(),
            level: "INFO".into(),
            message: format!(
                "Accepted work invite {} for '{}' ({}) -> {}",
                invite.invite_id, ws.project_name, invite.role.short_name(), wt_info_str
            ),
            task_id: None,
        });

        if create_onboarding_task && !invite.scope_note.trim().is_empty() {
            let timeout_sec: u64 = self
                .db
                .get_setting_or("default_timeout_seconds", "180")
                .parse()
                .unwrap_or(180);
            let max_retries: u32 = self
                .db
                .get_setting_or("default_max_retries", "2")
                .parse()
                .unwrap_or(2);
            if let Ok(t) = self.db.create_task(TaskRecord {
                task_id: new_id("TSK"),
                title: format!("[Invite: {}] {}", ws.project_name, agent.display_name),
                description: invite.scope_note.clone(),
                shared_instructions: format!(
                    "Invited to project '{}' ({}) as {}.",
                    ws.project_name, invite.project_path, invite.role.short_name()
                ),
                acceptance_criteria: "Complete invited work scope cleanly inside workspace rules.".into(),
                priority: TaskPriority::High as i64,
                owner_agent_id: agent.agent_id.clone(),
                target_role: invite.role,
                workflow_id: None,
                workflow_stage: String::new(),
                status: TaskStatus::Pending,
                require_approval: invite.require_approval,
                timeout_seconds: timeout_sec,
                max_retries,
                retry_count: 0,
                dependencies: Vec::new(),
                project_path: invite.project_path.clone(),
                worktree_path: wt_path,
                result_summary: String::new(),
                error_message: String::new(),
                conversation_id: String::new(),
                created_at: now_ts(),
                updated_at: now_ts(),
                started_at: None,
                completed_at: None,
            }) {
                if t.require_approval {
                    self.bus.publish(AppEvent::ApprovalGateChanged);
                }
                self.bus.publish(AppEvent::TaskUpdated(t.task_id));
            }
        }

        if auto_start_agent {
            let _ = self.sessions.start_agent(&agent.agent_id).await;
            self.sessions.notify_queue_changed();
        }

        self.bus.publish(AppEvent::A2AMessageRecorded);
        self.bus.publish(AppEvent::AgentStateChanged(agent.agent_id));
        self.bus.publish(AppEvent::WorkspaceChanged);
        self.bus.publish(AppEvent::WorkInvitesChanged);
        (
            true,
            format!("{} joined '{}' ({wt_info_str}).", agent.display_name, ws.project_name),
            updated,
        )
    }

    fn attach_a2a_agent_evidence(
        &self,
        ev: &mut HashMap<String, String>,
        sender_id: &str,
        recip_id: &str,
    ) {
        let agents = self.db.list_agent_profiles();
        let auths = self.db.list_auth_profiles();
        if let Some(s_ag) = agents.iter().find(|a| a.agent_id == sender_id) {
            ev.insert("sender_provider".into(), s_ag.provider.as_str().into());
            ev.insert(
                "sender_model".into(),
                if s_ag.model.is_empty() {
                    "default".into()
                } else {
                    s_ag.model.clone()
                },
            );
            if let Some(ap) = auths.iter().find(|a| a.profile_id == s_ag.auth_profile_id) {
                ev.insert("sender_slot".into(), account_slot_short_badge(ap));
                ev.insert(
                    "sender_account".into(),
                    if ap.account_hint.is_empty() {
                        ap.name.clone()
                    } else {
                        format!("{} ({})", ap.name, ap.account_hint)
                    },
                );
                ev.insert("sender_login".into(), ap.verification_status.label().into());
            }
        }
        if let Some(r_ag) = agents.iter().find(|a| a.agent_id == recip_id) {
            ev.insert("recipient_model".into(), r_ag.model.clone());
            if let Some(ap) = auths.iter().find(|a| a.profile_id == r_ag.auth_profile_id) {
                ev.insert("recipient_slot".into(), account_slot_short_badge(ap));
            }
        }
    }

    /// Build a structured zero-secret A2A information packet from Sender AI / Admin for sharing
    /// across AI A -> AI B / C / D / ALL.
    pub fn build_a2a_information_packet(&self, sender_agent_id: &str, custom_note: &str) -> String {
        let proj = self.db.get_setting_or("project_path", ".");
        let ws = self.git.inspect_workspace(&proj);
        let agents = self.db.list_agent_profiles();
        let auths = self.db.list_auth_profiles();
        let states = self.sessions.list_states();
        let (in_t, out_t, think_t, total_t) = self.sessions.team_token_totals();

        let mut lines = Vec::new();
        if let Some(s_ag) = agents.iter().find(|a| a.agent_id == sender_agent_id) {
            let slot = auths
                .iter()
                .find(|a| a.profile_id == s_ag.auth_profile_id)
                .map(|a| {
                    format!(
                        "Slot {} ({}) [{}]",
                        account_slot_short_badge(a),
                        a.name,
                        a.verification_status.label()
                    )
                })
                .unwrap_or_else(|| s_ag.auth_profile_id.clone());
            lines.push(format!(
                "Sender AI  : #{} {} [{}] • {} • model={} • {}",
                s_ag.position,
                s_ag.display_name,
                s_ag.agent_id,
                s_ag.provider.as_str(),
                if s_ag.model.is_empty() { "default" } else { &s_ag.model },
                slot
            ));
        } else {
            lines.push(format!("Sender     : {sender_agent_id} (Admin / Operator)"));
        }
        lines.push(format!(
            "Workspace  : {} ({}) • branch={} • dirty={}, untracked={}",
            ws.project_name,
            ws.project_path,
            if ws.branch.is_empty() { "non-git" } else { &ws.branch },
            ws.dirty_files.len(),
            ws.untracked_files.len()
        ));
        lines.push(format!(
            "Team Tokens: {} total (in {}, out {}, think {})",
            format_token_count(total_t),
            format_token_count(in_t),
            format_token_count(out_t),
            format_token_count(think_t)
        ));

        lines.push("Account Logins (A..N):".into());
        for a in &auths {
            let bound: Vec<String> = agents
                .iter()
                .filter(|ag| ag.auth_profile_id == a.profile_id)
                .map(|ag| format!("#{}", ag.position))
                .collect();
            let b_str = if bound.is_empty() {
                "unbound".into()
            } else {
                bound.join(",")
            };
            lines.push(format!(
                "- [{}] {} ({}) : {} | Agents={} | Limit={}",
                account_slot_short_badge(a),
                a.name,
                if a.account_hint.is_empty() { a.auth_mode.label() } else { &a.account_hint },
                a.verification_status.label(),
                b_str,
                a.compact_limit_summary()
            ));
        }

        lines.push("Agents State:".into());
        for ag in &agents {
            let st = states.iter().find(|s| s.agent_id == ag.agent_id);
            let status_s = st.map(|s| s.status.label()).unwrap_or("Stopped");
            let tok = st.map(|s| s.total_tokens).unwrap_or(0);
            lines.push(format!(
                "- #{} {} [{}] status={} model={} tokens={}",
                ag.position,
                ag.agent_id,
                ag.auth_profile_id,
                status_s,
                if ag.model.is_empty() { "default" } else { &ag.model },
                tok
            ));
        }

        if !custom_note.trim().is_empty() {
            lines.push(String::new());
            lines.push("Shared Message / Data:".into());
            lines.push(custom_note.trim().to_string());
        }
        crate::redaction::redact_text(&lines.join("\n"))
    }

    async fn dispatch_a2a_tasks(
        &self,
        sender_agent_id: &str,
        recipient_target: &str,
        description_body: &str,
    ) -> Result<(usize, usize), String> {
        let proj_path = self.db.get_setting_or("project_path", ".");
        let all_agents = self.db.list_agent_profiles();
        let targets: Vec<AgentProfile> = match recipient_target {
            "all" => all_agents.into_iter().filter(|a| a.enabled).collect(),
            "all_workers" => all_agents
                .into_iter()
                .filter(|a| a.enabled && a.agent_id != "architect")
                .collect(),
            specific => all_agents
                .into_iter()
                .filter(|a| a.agent_id == specific && a.enabled)
                .collect(),
        };
        if targets.is_empty() {
            return Err("no enabled target agents found for task execution".into());
        }

        let guarded = self.db.get_guarded_profiles();
        let auto_perm = self.db.is_auto_permission();
        let timeout_sec: u64 = self
            .db
            .get_setting_or("default_timeout_seconds", "180")
            .parse()
            .unwrap_or(180);
        let max_retries: u32 = self
            .db
            .get_setting_or("default_max_retries", "2")
            .parse()
            .unwrap_or(2);

        let mut launched = 0usize;
        let mut held_guard = 0usize;
        for ag in targets {
            if guarded.contains(&ag.auth_profile_id) {
                held_guard += 1;
                continue;
            }
            let st = self.sessions.get_state(&ag.agent_id);
            if st.status == AgentStatus::PausedRateLimit {
                held_guard += 1;
                continue;
            }
            let title_preview: String = description_body
                .lines()
                .next()
                .unwrap_or("A2A Data Share")
                .chars()
                .take(64)
                .collect();
            let t = TaskRecord {
                task_id: new_id("TSK"),
                title: format!("[A2A: {sender_agent_id}→{}] {title_preview}", ag.agent_id),
                description: format!(
                    "AI-to-AI information packet from `{sender_agent_id}`:\n{description_body}\n\nRespond cleanly and record results to Manager/A2A log."
                ),
                shared_instructions: "Use the shared AI-to-AI packet context cleanly.".into(),
                acceptance_criteria: "Clear actionable reply recorded to A2A log.".into(),
                priority: TaskPriority::High as i64,
                owner_agent_id: ag.agent_id.clone(),
                target_role: ag.role,
                workflow_id: None,
                workflow_stage: String::new(),
                status: TaskStatus::Ready,
                require_approval: !auto_perm
                    && self.db.get_setting_or("approval_mode", "approval_required")
                        == "approval_required",
                timeout_seconds: timeout_sec,
                max_retries,
                retry_count: 0,
                dependencies: Vec::new(),
                project_path: proj_path.clone(),
                worktree_path: String::new(),
                result_summary: String::new(),
                error_message: String::new(),
                conversation_id: String::new(),
                created_at: now_ts(),
                updated_at: now_ts(),
                started_at: None,
                completed_at: None,
            };
            if self.db.create_task(t).is_ok() {
                if st.status == AgentStatus::Stopped {
                    let _ = self.sessions.start_agent(&ag.agent_id).await;
                }
                launched += 1;
            }
        }
        self.sessions.notify_queue_changed();
        if launched > 0 && !auto_perm {
            self.bus.publish(AppEvent::ApprovalGateChanged);
        }
        self.bus.publish(AppEvent::TaskUpdated("all".into()));
        Ok((launched, held_guard))
    }

    /// Share structured AI-to-AI information/data packet (e.g. AI A -> AI B / C / D / ALL).
    pub async fn share_a2a_data(
        &self,
        sender_agent_id: &str,
        recipient_target: &str,
        note: &str,
        include_system_snapshot: bool,
        execute_task: bool,
    ) -> (bool, String) {
        let trimmed = note.trim();
        if trimmed.is_empty() && !include_system_snapshot {
            return (false, "Enter a message or enable System Info Snapshot first.".into());
        }
        let details = if include_system_snapshot {
            self.build_a2a_information_packet(sender_agent_id, trimmed)
        } else {
            crate::redaction::redact_text(trimmed)
        };
        let summary_src = if !trimmed.is_empty() {
            trimmed
        } else {
            "Shared live Admin/AI system, account login, token & project data packet"
        };
        let summary: String = summary_src.chars().take(180).collect();

        let mut ev = HashMap::new();
        self.attach_a2a_agent_evidence(&mut ev, sender_agent_id, recipient_target);
        if include_system_snapshot {
            ev.insert("data_packet".into(), "live_telemetry".into());
        }

        let rec = A2AMessage {
            message_id: new_id("MSG"),
            workflow_id: None,
            task_id: None,
            sender_agent_id: sender_agent_id.to_string(),
            recipient_agent_id: recipient_target.to_string(),
            message_type: if execute_task {
                MessageType::Assignment
            } else {
                MessageType::Handoff
            },
            verdict: if include_system_snapshot {
                "SHARED_DATA".into()
            } else if execute_task {
                "DELEGATED".into()
            } else {
                "SENT".into()
            },
            summary: summary.clone(),
            details: details.clone(),
            git_diff_stat: String::new(),
            modified_files: Vec::new(),
            evidence: ev,
            created_at: now_ts(),
        };
        if let Err(e) = self.db.record_a2a_message(&rec) {
            return (false, format!("Failed recording A2A data share: {e}"));
        }
        self.bus.publish(AppEvent::A2AMessageRecorded);
        self.bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: sender_agent_id.to_string(),
            level: "INFO".into(),
            message: format!("[A2A {sender_agent_id} -> {recipient_target}] {summary}"),
            task_id: None,
        });

        if !execute_task {
            return (true, format!("Shared A2A info packet: {sender_agent_id} → {recipient_target}."));
        }

        let exec_text = if trimmed.is_empty() { &details } else { trimmed };
        match self
            .dispatch_a2a_tasks(sender_agent_id, recipient_target, exec_text)
            .await
        {
            Ok((launched, held_guard)) if held_guard > 0 && launched == 0 => (
                true,
                "Recorded A2A packet; execution held by 5% Quota Reserve Guard until recovery.".into(),
            ),
            Ok((launched, held_guard)) => (
                true,
                format!(
                    "Shared A2A data ({sender_agent_id} → {recipient_target}) & queued {launched} agent(s){}.",
                    if held_guard > 0 {
                        format!(" ({held_guard} held by Quota Guard)")
                    } else {
                        String::new()
                    }
                ),
            ),
            Err(note_msg) => (true, format!("Recorded A2A data packet ({note_msg}).")),
        }
    }

    /// Live Manager <-> Team communication: logs structured A2AMessage and optionally delegates
    /// an executable task directly to target agent(s) so Manager (Agent A) and workers communicate & run.
    pub async fn send_manager_communication(
        &self,
        sender_agent_id: &str,
        recipient_target: &str,
        message_text: &str,
        execute_task: bool,
    ) -> (bool, String) {
        self.share_a2a_data(sender_agent_id, recipient_target, message_text, false, execute_task)
            .await
    }
}
