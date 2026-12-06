use neo_a2a::models::*;
use neo_a2a::orchestrator::{parse_qa_verdict, parse_review_verdict};
use neo_a2a::runtime::AppRuntime;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn make_git_repo() -> TempDir {
    let d = TempDir::new().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(d.path().join("README.md"), "# Test Project\n").unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "initial commit"]);
    d
}

async fn wait_for<F: Fn() -> bool>(secs: u64, f: F) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[test]
fn verdict_parsers_are_deterministic() {
    assert_eq!(parse_qa_verdict("All green\nVERDICT: PASS"), "PASS");
    assert_eq!(parse_qa_verdict("Broken\nVERDICT: FAIL"), "FAIL");
    assert_eq!(parse_qa_verdict("0 failed, 4 passed"), "PASS");
    assert_eq!(
        parse_review_verdict("Clean patch\nVERDICT: APPROVED"),
        "APPROVED"
    );
    assert_eq!(
        parse_review_verdict("Missing check\nVERDICT: CHANGES_REQUESTED"),
        "CHANGES_REQUESTED"
    );
}

#[test]
fn prompt_validation_rejects_empty_and_missing_dir() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    assert!(
        rt.orchestrator
            .validate_prompt_submission("", &["architect".into()], &proj.path().to_string_lossy())
            .is_err()
    );
    assert!(
        rt.orchestrator
            .validate_prompt_submission("Do work", &[], &proj.path().to_string_lossy())
            .is_err()
    );
    assert!(
        rt.orchestrator
            .validate_prompt_submission("Do work", &["architect".into()], "/nonexistent/path/xyz")
            .is_err()
    );
    assert!(
        rt.orchestrator
            .validate_prompt_submission(
                "Do work",
                &["architect".into()],
                &proj.path().to_string_lossy()
            )
            .is_ok()
    );
}

#[test]
fn system_metrics_collector_reports_real_host_values() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();
    let snap = rt
        .metrics
        .lock()
        .unwrap()
        .sample(&[std::process::id()], &proj.path().to_string_lossy());
    assert!(snap.available);
    assert!(snap.memory_total_mb > 0.0);
    assert!(snap.disk_total_gb > 0.0);
    assert_eq!(snap.active_agent_pids, 1);
}

#[test]
fn full_eight_stage_workflow_with_fix_retest_and_approval_gate() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    rt.db.set_setting("cli_binary", &mock).unwrap();
    for id in ["account-a", "account-b", "account-c", "account-d"] {
        if let Some(mut ap) = rt.db.get_auth_profile(id) {
            ap.auth_mode = AuthMode::Mock;
            ap.verification_status = AuthVerificationStatus::Verified;
            rt.db.upsert_auth_profile(&ap).unwrap();
        }
    }

    let (ok, msg, receipts, wf_opt) = rt.tokio_rt.block_on(async {
        rt.orchestrator
            .submit_prompt_to_agents(
                "Feature X",
                "Follow strict safety rules",
                "SIMULATE_BUG_THEN_FIX create feature_out.txt",
                &[
                    "architect".into(),
                    "developer".into(),
                    "tester".into(),
                    "reviewer".into(),
                ],
                &proj.path().to_string_lossy(),
                true,  // approval-required mode!
                true,  // full 8-stage A2A workflow!
                TaskPriority::High,
                &HashMap::new(),
                true,
            )
            .await
    });
    assert!(ok, "submit failed: {msg}");
    assert_eq!(receipts.len(), 4);
    assert!(receipts.iter().all(|r| r.accepted));
    let wf = wf_opt.unwrap();

    // Stage 1 (Plan) finishes and creates Stage 3 (Implement) awaiting human approval
    let gate_ready = rt.tokio_rt.block_on(async {
        wait_for(15, || {
            rt.db
                .list_approval_gates(true)
                .iter()
                .any(|g| g.gate_type == "task_execution" && g.workflow_id.as_deref() == Some(&wf.workflow_id))
        })
        .await
    });
    assert!(gate_ready, "Implement approval gate was not created after Plan");

    // Approve Implement gate -> triggers Developer (buggy V1) -> Tester (FAIL) -> Fix Cycle 1 -> Tester (Retest PASS) -> Reviewer (APPROVED) -> Report + apply_worktree gate
    let impl_gate = rt
        .db
        .list_approval_gates(true)
        .into_iter()
        .find(|g| g.gate_type == "task_execution")
        .unwrap();
    let (dec_ok, dec_msg) = rt
        .orchestrator
        .decide_approval_gate(&impl_gate.gate_id, true, "Go implement");
    assert!(dec_ok, "{dec_msg}");

    let wf_done = rt.tokio_rt.block_on(async {
        wait_for(25, || {
            rt.db
                .get_workflow(&wf.workflow_id)
                .is_some_and(|w| w.status == "completed")
        })
        .await
    });
    assert!(wf_done, "8-stage workflow did not complete");

    let final_wf = rt.db.get_workflow(&wf.workflow_id).unwrap();
    assert_eq!(final_wf.current_stage, WorkflowStage::Completed);
    assert_eq!(final_wf.fix_cycle, 1, "expected 1 QA->Fix->Retest cycle");
    assert!(final_wf.final_report.contains("APPROVED"));

    // Verify main project checkout STILL untouched before final apply_worktree approval
    assert!(
        !proj.path().join("feature_out.txt").exists(),
        "isolated worktree leaked into user checkout before approval!"
    );

    // Approve apply_worktree gate -> cleanly patches user's checkout without committing
    let apply_gate = rt
        .db
        .list_approval_gates(true)
        .into_iter()
        .find(|g| g.gate_type == "apply_worktree")
        .expect("missing apply_worktree approval gate");
    let (ap_ok, ap_msg) = rt
        .orchestrator
        .decide_approval_gate(&apply_gate.gate_id, true, "Apply verified fix");
    assert!(ap_ok, "{ap_msg}");
    assert_eq!(
        std::fs::read_to_string(proj.path().join("feature_out.txt")).unwrap(),
        "OK_FIXED\n"
    );

    // Ensure no unauthorized git commit was made
    let log_out = Command::new("git")
        .args(["log", "--oneline"])
        .current_dir(proj.path())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&log_out.stdout).lines().count(),
        1
    );

    // Verify structured A2A handoff chain includes Plan, Assignment, ImplementationReport, TestEvidence (FAIL), FixRequest, RetestEvidence (PASS), ReviewVerdict (APPROVED), FinalReport
    let msgs = rt.db.list_a2a_messages(Some(&wf.workflow_id), None, 100);
    let types: Vec<_> = msgs.iter().map(|m| m.message_type).collect();
    assert!(types.contains(&MessageType::Plan));
    assert!(types.contains(&MessageType::Assignment));
    assert!(types.contains(&MessageType::ImplementationReport));
    assert!(types.contains(&MessageType::TestEvidence));
    assert!(types.contains(&MessageType::FixRequest));
    assert!(types.contains(&MessageType::RetestEvidence));
    assert!(types.contains(&MessageType::ReviewVerdict));
    assert!(types.contains(&MessageType::FinalReport));

    rt.shutdown();
}

#[test]
fn direct_send_to_selected_and_all_agents_generates_receipts() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();
    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    rt.db.set_setting("cli_binary", &mock).unwrap();
    for id in ["account-a", "account-b", "account-c", "account-d"] {
        if let Some(mut ap) = rt.db.get_auth_profile(id) {
            ap.auth_mode = AuthMode::Mock;
            ap.verification_status = AuthVerificationStatus::Verified;
            rt.db.upsert_auth_profile(&ap).unwrap();
        }
    }

    let (ok, _msg, receipts, _) = rt.tokio_rt.block_on(async {
        rt.orchestrator
            .submit_prompt_to_agents(
                "Parallel Audit",
                "Shared rules",
                "Check module layout",
                &["architect".into(), "reviewer".into()],
                &proj.path().to_string_lossy(),
                false, // Auto mode
                false, // Direct parallel dispatch
                TaskPriority::Normal,
                &HashMap::new(),
                true,
            )
            .await
    });
    assert!(ok);
    assert_eq!(receipts.len(), 2);
    assert!(receipts.iter().all(|r| r.accepted && r.task_id.is_some()));

    let completed = rt.tokio_rt.block_on(async {
        wait_for(15, || rt.db.get_task_stats().completed == 2).await
    });
    assert!(completed);
    rt.shutdown();
}

#[test]
fn multi_project_persistence_switches_and_removes_safely() {
    let data = TempDir::new().unwrap();
    let proj1 = make_git_repo();
    let proj2 = make_git_repo();

    let rt = AppRuntime::initialize(Some(data.path()), Some(proj1.path())).unwrap();
    let initial = rt.db.list_projects();
    let initial_len = initial.len();
    assert!(initial_len >= 1);
    let canon1 = proj1.path().canonicalize().unwrap();
    let p1_rec = rt
        .db
        .get_project_by_path(&canon1.to_string_lossy())
        .expect("proj1 must be registered in projects table");
    assert_eq!(
        rt.db.get_setting_or("project_path", ""),
        canon1.to_string_lossy()
    );

    let second = rt
        .db
        .upsert_project(&ProjectRecord {
            project_id: new_id("PRJ"),
            name: "Second Repo".into(),
            path: proj2.path().canonicalize().unwrap().to_string_lossy().to_string(),
            description: "Added from test".into(),
            added_at: 0.0,
            last_opened_at: 0.0,
        })
        .unwrap();

    let all = rt.db.list_projects();
    assert_eq!(all.len(), initial_len + 1);

    let active = rt.db.set_active_project(&second.project_id).unwrap();
    let canon2 = proj2.path().canonicalize().unwrap();
    assert_eq!(active.path, canon2.to_string_lossy());
    assert_eq!(
        rt.db.get_setting_or("project_path", ""),
        canon2.to_string_lossy()
    );

    // Removing a saved project bookmark must not delete files from disk.
    assert!(rt.db.remove_project(&p1_rec.project_id).unwrap());
    assert_eq!(rt.db.list_projects().len(), initial_len);
    assert!(proj1.path().join("README.md").exists());

    rt.shutdown();
}

#[test]
fn work_invite_decline_accept_revoke_and_onboarding_flow() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();
    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    rt.db.set_setting("cli_binary", &mock).unwrap();
    for id in ["account-a", "account-b", "account-c", "account-d"] {
        if let Some(mut ap) = rt.db.get_auth_profile(id) {
            ap.auth_mode = AuthMode::Mock;
            ap.verification_status = AuthVerificationStatus::Verified;
            rt.db.upsert_auth_profile(&ap).unwrap();
        }
    }

    let project_id = rt
        .db
        .get_project_by_path(&proj.path().to_string_lossy())
        .expect("temp git repo should be active project")
        .project_id;

    // 1. Send a pending invite to reviewer and decline it.
    let declined_inv = rt
        .tokio_rt
        .block_on(rt.orchestrator.send_work_invite(
            &project_id,
            "reviewer",
            AgentRole::Reviewer,
            "Audit PR diffs only",
            false,
            true,
            false,
            false,
        ))
        .unwrap();
    assert_eq!(declined_inv.status, WorkInviteStatus::Pending);

    let (dec_ok, dec_msg, dec_updated) = rt.tokio_rt.block_on(async {
        rt.orchestrator
            .respond_to_work_invite(&declined_inv.invite_id, false, false, false)
            .await
    });
    assert!(dec_ok, "{dec_msg}");
    assert_eq!(dec_updated.unwrap().status, WorkInviteStatus::Declined);

    // 2. Send a pending invite to developer with worktree isolation, then accept with onboarding.
    let dev_inv = rt
        .tokio_rt
        .block_on(rt.orchestrator.send_work_invite(
            &project_id,
            "developer",
            AgentRole::Developer,
            "Implement invited milestone",
            true,
            true,
            false,
            false,
        ))
        .unwrap();
    assert_eq!(dev_inv.status, WorkInviteStatus::Pending);

    let (acc_ok, acc_msg, acc_updated) = rt.tokio_rt.block_on(async {
        rt.orchestrator
            .respond_to_work_invite(&dev_inv.invite_id, true, true, true)
            .await
    });
    assert!(acc_ok, "{acc_msg}");
    let acc_inv = acc_updated.unwrap();
    assert_eq!(acc_inv.status, WorkInviteStatus::Accepted);
    assert!(acc_inv.responded_at.is_some());

    // Invite requested require_approval=true -> task should await human gate until approved
    let gate = rt
        .db
        .list_approval_gates(true)
        .into_iter()
        .find(|g| g.gate_type == "task_execution")
        .expect("expected task_execution approval gate for onboarding invite task");
    let (g_ok, g_msg) = rt
        .orchestrator
        .decide_approval_gate(&gate.gate_id, true, "Approve invited work");
    assert!(g_ok, "{g_msg}");

    // Onboarding task should complete using mock_agy.sh and create an isolated worktree + JOINED A2A message.
    let completed = rt.tokio_rt.block_on(async {
        wait_for(15, || rt.db.get_task_stats().completed >= 1).await
    });
    assert!(completed, "onboarding invite task did not complete");

    let msgs = rt.db.list_a2a_messages(None, None, 50);
    let joined_msg = msgs
        .iter()
        .find(|m| m.verdict == "JOINED")
        .expect("expected JOINED A2A message after accepting invite");
    assert!(
        joined_msg.evidence.contains_key("worktree_path"),
        "expected isolated worktree path in JOINED message evidence"
    );

    // 3. Send a pending invite to tester and revoke it directly via database status update.
    let qa_inv = rt
        .tokio_rt
        .block_on(rt.orchestrator.send_work_invite(
            &project_id,
            "tester",
            AgentRole::Tester,
            "Run regression checks",
            false,
            false,
            false,
            false,
        ))
        .unwrap();
    let revoked = rt
        .db
        .update_work_invite_status(&qa_inv.invite_id, WorkInviteStatus::Revoked)
        .unwrap();
    assert_eq!(revoked.unwrap().status, WorkInviteStatus::Revoked);

    let project_invites = rt.db.list_work_invites(Some(&project_id));
    assert_eq!(project_invites.len(), 3);

    rt.shutdown();
}

#[test]
fn five_percent_token_reserve_guard_auto_recovery_and_manager_comms() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();
    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    rt.db.set_setting("cli_binary", &mock).unwrap();
    rt.db.set_auto_permission(true).unwrap();

    for id in ["account-a", "account-b", "account-c", "account-d"] {
        if let Some(mut ap) = rt.db.get_auth_profile(id) {
            ap.auth_mode = AuthMode::Mock;
            ap.verification_status = AuthVerificationStatus::Verified;
            rt.db.upsert_auth_profile(&ap).unwrap();
        }
    }

    // Start Agent A cleanly first
    rt.tokio_rt
        .block_on(rt.sessions.start_agent("architect"))
        .unwrap();
    assert_eq!(rt.sessions.get_state("architect").status, AgentStatus::Idle);

    // 1. Simulate Account A dropping to 4.0% remaining (<= 5% reserve threshold)
    let mut acct_a = rt.db.get_auth_profile("account-a").unwrap();
    acct_a.quota_buckets = vec![QuotaBucket {
        bucket_id: "gemini-5h".into(),
        name: "Gemini Models — Five Hour Limit Remaining".into(),
        description: "Low quota test".into(),
        window: "5h".into(),
        remaining_fraction: 0.04,
        reset_time: "2026-12-03T18:00:00Z".into(),
    }];
    rt.db.upsert_auth_profile(&acct_a).unwrap();

    let cutoff_rep = rt
        .tokio_rt
        .block_on(rt.sessions.evaluate_quota_reserve_and_recovery());
    assert_eq!(cutoff_rep.newly_guarded, vec!["account-a".to_string()]);
    assert!(!rt.db.is_auto_permission());
    assert_eq!(
        rt.sessions.get_state("architect").status,
        AgentStatus::PausedRateLimit
    );
    assert_eq!(rt.db.get_guarded_profiles(), vec!["account-a".to_string()]);

    // 2. Recover Account A back to 85% (>= 10% auto-open threshold) -> should restore AutoPerm & re-open Agent A
    acct_a.quota_buckets[0].remaining_fraction = 0.85;
    rt.db.upsert_auth_profile(&acct_a).unwrap();

    let rec_rep = rt
        .tokio_rt
        .block_on(rt.sessions.evaluate_quota_reserve_and_recovery());
    assert_eq!(rec_rep.recovered, vec!["account-a".to_string()]);
    assert!(rec_rep.still_guarded.is_empty());
    assert!(rt.db.is_auto_permission());
    assert_eq!(rt.sessions.get_state("architect").status, AgentStatus::Idle);

    // 3. Manager -> Worker live communication executes and delivers reply back to Manager (architect)
    let (ok, msg) = rt.tokio_rt.block_on(rt.orchestrator.send_manager_communication(
        "architect",
        "developer",
        "Implement ping health check and report back to Agent A.",
        true,
    ));
    assert!(ok, "{msg}");

    let done = rt.tokio_rt.block_on(async {
        wait_for(15, || {
            rt.db.get_task_stats().completed >= 1
                && rt
                    .db
                    .list_a2a_messages(None, None, 30)
                    .iter()
                    .any(|m| m.sender_agent_id == "developer" && m.recipient_agent_id == "architect")
        })
        .await
    });
    assert!(done, "communicated task to developer did not complete");

    let msgs = rt.db.list_a2a_messages(None, None, 30);
    assert!(msgs.iter().any(|m| m.verdict == "GUARD_OFF"));
    assert!(msgs.iter().any(|m| m.verdict == "AUTO_OPEN"));
    assert!(
        msgs.iter()
            .any(|m| m.sender_agent_id == "architect" && m.recipient_agent_id == "developer")
    );
    assert!(
        msgs.iter()
            .any(|m| m.sender_agent_id == "developer" && m.recipient_agent_id == "architect")
    );

    rt.shutdown();
}

#[test]
fn ai_a_shares_information_packet_to_ai_b_and_filters_upstream() {
    let data = TempDir::new().unwrap();
    let proj = make_git_repo();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    let a_a = rt.db.get_auth_profile("account-a").unwrap();
    let a_b = rt.db.get_auth_profile("account-b").unwrap();
    let a_c = rt.db.get_auth_profile("account-c").unwrap();
    let a_d = rt.db.get_auth_profile("account-d").unwrap();
    assert_eq!(account_slot_short_badge(&a_a), "A");
    assert_eq!(account_slot_short_badge(&a_b), "B");
    assert_eq!(account_slot_short_badge(&a_c), "C");
    assert_eq!(account_slot_short_badge(&a_d), "D");

    // Share live A -> B information packet + unrelated C -> D packet
    let (ok, msg) = rt.tokio_rt.block_on(rt.orchestrator.share_a2a_data(
        "architect",
        "developer",
        "Check API schema & token quota for Account B",
        true,
        false,
    ));
    assert!(ok, "{msg}");
    let (ok2, _) = rt.tokio_rt.block_on(rt.orchestrator.share_a2a_data(
        "tester",
        "reviewer",
        "Private C->D review note",
        false,
        false,
    ));
    assert!(ok2);

    let msgs = rt.db.list_a2a_messages(None, None, 20);
    let a_to_b = msgs
        .iter()
        .find(|m| m.sender_agent_id == "architect" && m.recipient_agent_id == "developer")
        .expect("missing A->B shared packet");
    assert_eq!(a_to_b.verdict, "SHARED_DATA");
    assert_eq!(a_to_b.evidence.get("sender_slot").map(String::as_str), Some("A"));
    assert_eq!(a_to_b.evidence.get("recipient_slot").map(String::as_str), Some("B"));
    assert!(a_to_b.details.contains("Account Logins (A..N):"));
    assert!(a_to_b.details.contains("Team Tokens:"));
    assert!(a_to_b.details.contains("Check API schema & token quota for Account B"));

    let dev = rt.db.get_agent_profile("developer").unwrap();
    let dummy_task = TaskRecord {
        task_id: "TSK-FILTER-TEST".into(),
        title: "Verify A2A context".into(),
        description: "Run step".into(),
        shared_instructions: String::new(),
        acceptance_criteria: String::new(),
        priority: 2,
        owner_agent_id: "developer".into(),
        target_role: AgentRole::Developer,
        workflow_id: None,
        workflow_stage: String::new(),
        status: TaskStatus::Ready,
        require_approval: false,
        timeout_seconds: 60,
        max_retries: 1,
        retry_count: 0,
        dependencies: Vec::new(),
        project_path: ".".into(),
        worktree_path: String::new(),
        result_summary: String::new(),
        error_message: String::new(),
        conversation_id: String::new(),
        created_at: now_ts(),
        updated_at: now_ts(),
        started_at: None,
        completed_at: None,
    };
    let dev_prompt = neo_a2a::agent_runner::format_prompt_with_manager_briefing(
        &dev,
        &dummy_task,
        &msgs,
        None,
    );
    assert!(dev_prompt.contains("[Slot A] -> `developer`"));
    assert!(dev_prompt.contains("Check API schema & token quota for Account B"));
    assert!(!dev_prompt.contains("Private C->D review note"));

    rt.shutdown();
}
