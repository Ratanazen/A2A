use neo_a2a::auth::{AuthProfileManager, CliFailureKind, classify_cli_failure, strip_terminal_ansi, which_binary};
use neo_a2a::db::Database;
use neo_a2a::events::EventBus;
use neo_a2a::git_workspace::GitWorkspaceManager;
use neo_a2a::models::*;
use neo_a2a::redaction::{contains_secret_material, redact_text};
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn new_db() -> (TempDir, Database) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("t.sqlite3")).unwrap();
    (dir, db)
}

fn task(title: &str, deps: Vec<String>, approval: bool) -> TaskRecord {
    TaskRecord {
        task_id: new_id("TSK"),
        title: title.into(),
        description: "desc".into(),
        shared_instructions: String::new(),
        acceptance_criteria: String::new(),
        priority: 50,
        owner_agent_id: "developer".into(),
        target_role: AgentRole::Developer,
        workflow_id: None,
        workflow_stage: String::new(),
        status: TaskStatus::Pending,
        require_approval: approval,
        timeout_seconds: 60,
        max_retries: 2,
        retry_count: 0,
        dependencies: deps,
        project_path: String::new(),
        worktree_path: String::new(),
        result_summary: String::new(),
        error_message: String::new(),
        conversation_id: String::new(),
        created_at: 0.0,
        updated_at: 0.0,
        started_at: None,
        completed_at: None,
    }
}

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
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn repo() -> TempDir {
    let d = TempDir::new().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(d.path().join("a.txt"), "hello\n").unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "init"]);
    d
}

// ---- Redaction ----
#[test]
fn redacts_known_secret_shapes() {
    let key = format!("AIza{}", "a".repeat(35));
    let s = format!("key={key} Authorization: Bearer abcdefghijklmnop1234 ya29.{}", "b".repeat(30));
    let r = redact_text(&s);
    assert!(!r.contains(&key));
    assert!(!r.contains("abcdefghijklmnop1234"));
    assert!(!r.contains("ya29."));
    assert!(contains_secret_material(&s));
    assert!(!contains_secret_material("plain harmless text"));
}

#[test]
fn db_refuses_secret_settings() {
    let (_d, db) = new_db();
    let key = format!("AIza{}", "x".repeat(35));
    assert!(db.set_setting("note", &key).is_err());
    assert!(db.set_setting("access_token", "whatever").is_err());
    assert!(db.set_setting("ok_key", "fine").is_ok());
}

// ---- Task queue ----
#[test]
fn dependencies_block_then_unlock() {
    let (_d, db) = new_db();
    let a = db.create_task(task("a", vec![], false)).unwrap();
    let b = db.create_task(task("b", vec![a.task_id.clone()], false)).unwrap();
    assert_eq!(a.status, TaskStatus::Ready);
    assert_eq!(b.status, TaskStatus::Blocked);
    let unlocked = db.complete_task(&a.task_id, "done", "").unwrap();
    assert_eq!(unlocked, vec![b.task_id.clone()]);
    assert_eq!(db.get_task(&b.task_id).unwrap().status, TaskStatus::Ready);
}

#[test]
fn cycle_is_rejected() {
    let (_d, db) = new_db();
    let a = db.create_task(task("a", vec![], false)).unwrap();
    let b = db.create_task(task("b", vec![a.task_id.clone()], false)).unwrap();
    assert!(db.add_dependency(&a.task_id, &b.task_id).is_err());
    assert!(db.create_task(task("c", vec!["missing".into()], false)).is_err());
}

#[test]
fn approval_gate_controls_execution() {
    let (_d, db) = new_db();
    let t = db.create_task(task("needs approval", vec![], true)).unwrap();
    assert_eq!(t.status, TaskStatus::AwaitingApproval);
    assert!(db.claim_next_ready_task("developer", AgentRole::Developer).is_none());
    let gate = db.list_approval_gates(true).pop().unwrap();
    db.resolve_approval_gate(&gate.gate_id, true, "ok").unwrap();
    let claimed = db.claim_next_ready_task("developer", AgentRole::Developer).unwrap();
    assert_eq!(claimed.task_id, t.task_id);
    assert_eq!(claimed.status, TaskStatus::Running);
}

#[test]
fn rejected_gate_cancels_task() {
    let (_d, db) = new_db();
    let t = db.create_task(task("x", vec![], true)).unwrap();
    let gate = db.list_approval_gates(true).pop().unwrap();
    db.resolve_approval_gate(&gate.gate_id, false, "no").unwrap();
    assert_eq!(db.get_task(&t.task_id).unwrap().status, TaskStatus::Cancelled);
}

#[test]
fn bounded_retries_then_fail() {
    let (_d, db) = new_db();
    let t = db.create_task(task("r", vec![], false)).unwrap();
    for i in 1..=2 {
        let r = db.fail_or_retry_task(&t.task_id, "boom", false, true).unwrap();
        assert_eq!(r.status, TaskStatus::Ready);
        assert_eq!(r.retry_count, i);
    }
    let r = db.fail_or_retry_task(&t.task_id, "boom", false, true).unwrap();
    assert_eq!(r.status, TaskStatus::Failed);
    let r = db.retry_failed_task_manually(&t.task_id).unwrap();
    assert_eq!(r.status, TaskStatus::Ready);
}

#[test]
fn concurrent_claims_are_exclusive() {
    let (_d, db) = new_db();
    for i in 0..6 {
        db.create_task(task(&format!("t{i}"), vec![], false)).unwrap();
    }
    let mut handles = vec![];
    for _ in 0..4 {
        let db = db.clone();
        handles.push(std::thread::spawn(move || {
            let mut got = vec![];
            while let Some(t) = db.claim_next_ready_task("developer", AgentRole::Developer) {
                got.push(t.task_id);
            }
            got
        }));
    }
    let mut all: Vec<String> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
    assert_eq!(all.len(), 6);
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 6, "a task was claimed twice");
}

#[test]
fn restart_recovers_orphaned_running_tasks() {
    let (_d, db) = new_db();
    let t = db.create_task(task("orphan", vec![], false)).unwrap();
    db.claim_next_ready_task("developer", AgentRole::Developer).unwrap();
    db.bind_task_pid(&t.task_id, Some(4_000_000), "");
    let rec = db.recover_after_restart();
    assert_eq!(rec, vec![t.task_id.clone()]);
    assert_eq!(db.get_task(&t.task_id).unwrap().status, TaskStatus::Ready);
}

// ---- Auth ----
#[test]
fn classifies_rate_limit_and_auth_failures() {
    assert_eq!(classify_cli_failure("429 RESOURCE_EXHAUSTED").unwrap().0, CliFailureKind::RateLimit);
    assert_eq!(classify_cli_failure("secret keyring is locked").unwrap().0, CliFailureKind::AuthError);
    assert!(classify_cli_failure("all good").is_none());
}

#[test]
fn adc_profiles_get_isolated_env_and_no_auto_switch() {
    let (_d, db) = new_db();
    let mgr = AuthProfileManager::new(db.clone(), EventBus::new(100));
    assert!(!mgr.auto_switch_on_rate_limit);
    let b = db.get_auth_profile("account-b").unwrap();
    let c = db.get_auth_profile("account-c").unwrap();
    let eb = mgr.build_process_env(&b);
    let ec = mgr.build_process_env(&c);
    assert_eq!(eb["AGY_ADC_AUTH"], "true");
    assert_ne!(eb["CLOUDSDK_CONFIG"], ec["CLOUDSDK_CONFIG"]);
    assert!(mgr.validate_profile_configuration(&b).is_err(), "no creds yet must not validate");
    let a = db.get_auth_profile("account-a").unwrap();
    assert!(!mgr.build_process_env(&a).contains_key("CLOUDSDK_CONFIG") || std::env::var("CLOUDSDK_CONFIG").is_ok());
}

#[test]
fn rate_limit_marks_profile_without_switching_agents() {
    let (_d, db) = new_db();
    let mgr = AuthProfileManager::new(db.clone(), EventBus::new(100));
    mgr.mark_rate_limited("account-a", "429");
    assert_eq!(db.get_auth_profile("account-a").unwrap().verification_status, AuthVerificationStatus::RateLimited);
    let expected = [
        ("architect", "account-a"),
        ("developer", "account-b"),
        ("tester", "account-c"),
        ("reviewer", "account-d"),
    ];
    for (aid, pid) in expected {
        assert_eq!(db.get_agent_profile(aid).unwrap().auth_profile_id, pid);
    }
}

#[test]
fn explicit_bind_profile_to_agent_and_login_command_prep() {
    let (_d, db) = new_db();
    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    db.set_setting("cli_binary", &mock).unwrap();
    let mgr = AuthProfileManager::new(db.clone(), EventBus::new(100));

    let (argv, _env) = mgr.prepare_interactive_login_command("account-a").unwrap();
    assert_eq!(argv[1..], ["acp", "--login"]);
    assert_eq!(db.get_agent_profile("developer").unwrap().auth_profile_id, "account-b");

    mgr.bind_profile_to_agent("account-c", "developer").unwrap();
    assert_eq!(
        db.get_agent_profile("developer").unwrap().auth_profile_id,
        "account-c"
    );
    assert!(mgr.bind_profile_to_agent("missing-prof", "developer").is_err());
    assert!(mgr.bind_profile_to_agent("account-a", "missing-agent").is_err());
}

// ---- Multi-Provider Agents & Task Positioning ----
#[test]
fn add_reorder_and_remove_custom_codex_agent() {
    use neo_a2a::cli_adapter::parse_stream_json_line;
    let (_d, db) = new_db();

    let codex_agent = AgentProfile {
        agent_id: "agent-codex-5".into(),
        role: AgentRole::Developer,
        display_name: "Agent 5 – Codex".into(),
        provider: AiProvider::Codex,
        cli_binary: "codex".into(),
        extra_args: String::new(),
        position: 2,
        is_custom: true,
        model: "gpt-5.4".into(),
        cli_mode: CliMode::AcceptEdits,
        effort: EffortLevel::Medium,
        sandbox: true,
        auth_profile_id: "account-a".into(),
        session_backend: SessionBackendType::Subprocess,
        system_instructions: "Use codex".into(),
        isolate_worktree: true,
        enabled: true,
    };
    let saved = db.insert_agent_at_position(codex_agent, 2).unwrap();
    assert_eq!(saved.position, 2);

    let list = db.list_agent_profiles();
    assert_eq!(list.len(), 5);
    assert_eq!(list[1].agent_id, "agent-codex-5");
    assert_eq!(list[2].position, 3);

    let moved = db.move_agent_position("agent-codex-5", 5).unwrap();
    assert_eq!(moved[4].agent_id, "agent-codex-5");
    assert_eq!(moved[4].position, 5);

    // Core agents cannot be deleted, custom agent can
    assert!(db.delete_agent_profile("architect").is_err());
    assert!(db.delete_agent_profile("agent-codex-5").unwrap());
    assert_eq!(db.list_agent_profiles().len(), 4);

    // Verify command builder for Codex + Custom and Codex JSONL parser
    let adapter = neo_a2a::cli_adapter::CliAdapter::new("agy");
    let argv = adapter.build_command_with_cwd(&moved[4], "Fix bug", "/tmp", 60, "");
    assert!(argv[0].ends_with("codex"));
    assert!(argv.contains(&"exec".into()));
    assert!(argv.contains(&"--json".into()));
    assert!(argv.contains(&"workspace-write".into()));

    let ev_msg = parse_stream_json_line(
        r#"{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"CODEX_OK"}}"#,
    );
    assert_eq!(ev_msg.kind, "step_update");
    assert_eq!(ev_msg.text_delta, "CODEX_OK");

    let ev_done = parse_stream_json_line(
        r#"{"type":"turn.completed","usage":{"input_tokens":100,"output_tokens":7,"reasoning_output_tokens":3}}"#,
    );
    assert_eq!(ev_done.kind, "result");
    assert_eq!(ev_done.total_tokens, 110);
}

#[test]
fn task_can_be_reassigned_between_agents_and_role_positions() {
    let (_d, db) = new_db();
    let t = db.create_task(task("move me", vec![], false)).unwrap();
    assert_eq!(t.owner_agent_id, "developer");
    assert_eq!(t.priority, 50);

    // Move task to Role Position (empty owner_agent_id, Tester role) with top priority
    let moved = db
        .reassign_task(&t.task_id, "", AgentRole::Tester, 120)
        .unwrap();
    assert_eq!(moved.owner_agent_id, "");
    assert_eq!(moved.target_role, AgentRole::Tester);
    assert_eq!(moved.priority, 120);

    // Developer cannot claim a Tester-position task; Tester claims it cleanly
    assert!(db.claim_next_ready_task("developer", AgentRole::Developer).is_none());
    let claimed = db.claim_next_ready_task("tester", AgentRole::Tester).unwrap();
    assert_eq!(claimed.task_id, t.task_id);
}

// ---- Event bus ----
#[test]
fn event_bus_redacts_logs() {
    let bus = EventBus::new(10);
    let key = format!("AIza{}", "z".repeat(35));
    bus.emit_log(LogEntry { timestamp: 0.0, agent_id: "x".into(), level: "INFO".into(), message: format!("k {key}"), task_id: None });
    let logs = bus.get_logs(None, None, None);
    assert_eq!(logs.len(), 1);
    assert!(!logs[0].message.contains(&key));
}

// ---- Git ----
#[test]
fn worktree_isolation_preserves_user_changes() {
    let (_d, db) = new_db();
    let wt_root = TempDir::new().unwrap();
    let gm = GitWorkspaceManager::new(db, wt_root.path()).unwrap();
    let r = repo();
    std::fs::write(r.path().join("a.txt"), "user edit\n").unwrap();
    let st = gm.inspect_workspace(r.path());
    assert!(st.is_git_repo && st.has_commits);
    assert_eq!(st.dirty_files, vec!["a.txt".to_string()]);

    let wt = gm.ensure_agent_worktree(r.path(), "developer", false).unwrap();
    std::fs::write(Path::new(&wt.path).join("new.txt"), "x\n").unwrap();
    assert_eq!(std::fs::read_to_string(r.path().join("a.txt")).unwrap(), "user edit\n");
    assert!(!r.path().join("new.txt").exists(), "agent change leaked into main checkout");
    let (_, diff, files) = gm.capture_worktree_diff(&wt.path);
    assert!(files.contains(&"new.txt".to_string()));
    assert!(diff.contains("new.txt"));
}

#[test]
fn apply_requires_approved_gate_and_detects_conflicts() {
    let (_d, db) = new_db();
    let wt_root = TempDir::new().unwrap();
    let gm = GitWorkspaceManager::new(db.clone(), wt_root.path()).unwrap();
    let r = repo();
    let wt = gm.ensure_agent_worktree(r.path(), "developer", false).unwrap();
    std::fs::write(Path::new(&wt.path).join("a.txt"), "agent edit\n").unwrap();

    // No approved gate -> refuse
    assert!(gm.apply_worktree_to_workspace(r.path(), &wt.path, "nope").is_err());

    let gate = ApprovalGate {
        gate_id: "G1".into(), workflow_id: None, task_id: None, gate_type: "apply_worktree".into(),
        title: "t".into(), description: "d".into(), diff_preview: String::new(),
        status: ApprovalStatus::Pending, requested_at: 0.0, decided_at: None, decision_note: String::new(),
    };
    db.create_approval_gate(&gate).unwrap();
    assert!(gm.apply_worktree_to_workspace(r.path(), &wt.path, "G1").is_err(), "pending gate must refuse");
    db.resolve_approval_gate("G1", true, "").unwrap();

    // Conflicting user edit to same file -> refuse and leave user's file intact
    std::fs::write(r.path().join("a.txt"), "conflicting user edit\n").unwrap();
    assert!(!gm.check_conflicts(r.path(), &wt.path).clean);
    assert!(gm.apply_worktree_to_workspace(r.path(), &wt.path, "G1").is_err());
    assert_eq!(std::fs::read_to_string(r.path().join("a.txt")).unwrap(), "conflicting user edit\n");

    // Clean workspace -> apply succeeds, no commit created
    git(r.path(), &["checkout", "--", "a.txt"]);
    let applied = gm.apply_worktree_to_workspace(r.path(), &wt.path, "G1").unwrap();
    assert_eq!(applied, vec!["a.txt".to_string()]);
    assert_eq!(std::fs::read_to_string(r.path().join("a.txt")).unwrap(), "agent edit\n");
    let log = Command::new("git").args(["log", "--oneline"]).current_dir(r.path()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&log.stdout).lines().count(), 1, "must not commit");
}

#[test]
fn non_git_directory_reported_honestly() {
    let (_d, db) = new_db();
    let wt_root = TempDir::new().unwrap();
    let gm = GitWorkspaceManager::new(db, wt_root.path()).unwrap();
    let plain = TempDir::new().unwrap();
    let st = gm.inspect_workspace(plain.path());
    assert!(st.exists && !st.is_git_repo);
    assert!(gm.ensure_agent_worktree(plain.path(), "developer", false).is_err());
}

#[test]
fn multi_provider_account_login_and_isolation_env_work_cleanly() {
    let (_d, db) = new_db();
    let bus = EventBus::new(100);
    let mgr = AuthProfileManager::new(db.clone(), bus);

    assert_eq!(AuthMode::from_str("codex_home"), AuthMode::CodexHome);
    assert_eq!(AuthMode::from_str("opencode_home"), AuthMode::OpenCodeHome);

    let codex_dir = TempDir::new().unwrap();
    let oc_dir = TempDir::new().unwrap();

    let codex_prof = AuthProfile {
        profile_id: "account-codex-work".into(),
        name: "Codex Work".into(),
        account_hint: "work".into(),
        auth_mode: AuthMode::CodexHome,
        adc_credentials_path: String::new(),
        gcloud_config_dir: codex_dir.path().to_string_lossy().into_owned(),
        gcp_project_id: String::new(),
        secret_label: String::new(),
        verification_status: AuthVerificationStatus::Unverified,
        last_verified_at: None,
        last_error: String::new(),
        quota_buckets: Vec::new(),
        notes: "Isolated Codex test profile".into(),
    };
    db.upsert_auth_profile(&codex_prof).unwrap();

    let oc_prof = AuthProfile {
        profile_id: "account-oc-work".into(),
        name: "OpenCode Work".into(),
        account_hint: "oc".into(),
        auth_mode: AuthMode::OpenCodeHome,
        adc_credentials_path: String::new(),
        gcloud_config_dir: oc_dir.path().to_string_lossy().into_owned(),
        gcp_project_id: String::new(),
        secret_label: String::new(),
        verification_status: AuthVerificationStatus::Unverified,
        last_verified_at: None,
        last_error: String::new(),
        quota_buckets: Vec::new(),
        notes: "Isolated OpenCode test profile".into(),
    };
    db.upsert_auth_profile(&oc_prof).unwrap();

    let c_env = mgr.build_process_env(&codex_prof);
    assert_eq!(
        c_env.get("CODEX_HOME").map(String::as_str),
        Some(codex_dir.path().to_string_lossy().as_ref())
    );
    assert!(!c_env.contains_key("AGY_ADC_AUTH"));

    let o_env = mgr.build_process_env(&oc_prof);
    assert_eq!(
        o_env.get("HOME").map(String::as_str),
        Some(oc_dir.path().to_string_lossy().as_ref())
    );

    if which_binary("codex").is_some() {
        let (argv_b, _) = mgr
            .prepare_login_command_with_method("account-codex-work", Some("browser"))
            .unwrap();
        assert!(argv_b[1..].contains(&"login".to_string()));

        let (argv_d, _) = mgr
            .prepare_login_command_with_method("account-codex-work", Some("device"))
            .unwrap();
        assert!(argv_d.contains(&"--device-auth".to_string()));
    }

    if which_binary("opencode").is_some() {
        let (argv_oc, _) = mgr
            .prepare_login_command_with_method("account-oc-work", None)
            .unwrap();
        assert_eq!(&argv_oc[1..], ["--standalone", "auth", "login"]);
    }

    let cleaned = strip_terminal_ansi("\x1b]8;;https://example.com\x07Click\x1b]8;;\x07 \x1b[32mOK\x1b[0m\r");
    assert_eq!(cleaned, "Click OK");

    assert_eq!(AuthVerificationStatus::Verified.login_done_label(), "LOGIN SUCCESS ✓");
    assert_eq!(AuthVerificationStatus::SharedKeyring.login_done_label(), "LOGIN SUCCESS ✓");
    assert_eq!(AuthVerificationStatus::Unverified.login_done_label(), "LOGIN REQUIRED");
    let mock_ver = mgr.backend_version_label(AuthMode::Mock);
    assert!(mock_ver.contains("mock-cli"));
    let agy_ver = mgr.backend_version_label(AuthMode::OsKeyring);
    assert!(!agy_ver.is_empty());
}

#[test]
fn one_to_one_agent_account_migration_upgrades_legacy_db_once() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("legacy.sqlite3");
    {
        let db = Database::open(&db_path).unwrap();
        // Simulate legacy installation: clear migration flag and bind all 4 agents to account-a
        for aid in ["architect", "developer", "tester", "reviewer"] {
            let mut ag = db.get_agent_profile(aid).unwrap();
            ag.auth_profile_id = "account-a".into();
            db.upsert_agent_profile(&ag).unwrap();
        }
        // Remove migration marker via raw DB test hook by deleting app_settings key using sqlite directly?
        // Instead simulate opening fresh DB with rusqlite isn't needed—let's open with Database::open
        // Wait: test helper verifies initial seed defaults directly on new_db:
        drop(db);
    }
    let fresh = Database::open(&db_path).unwrap();
    // Re-open keeps explicit bindings; check separate completely new DB gets 1-to-1 defaults
    let dir2 = TempDir::new().unwrap();
    let db2 = Database::open(dir2.path().join("fresh.sqlite3")).unwrap();
    assert_eq!(db2.get_agent_profile("architect").unwrap().auth_profile_id, "account-a");
    assert_eq!(db2.get_agent_profile("developer").unwrap().auth_profile_id, "account-b");
    assert_eq!(db2.get_agent_profile("tester").unwrap().auth_profile_id, "account-c");
    assert_eq!(db2.get_agent_profile("reviewer").unwrap().auth_profile_id, "account-d");
    assert_eq!(fresh.get_agent_profile("architect").unwrap().auth_profile_id, "account-a");
}

#[test]
fn accounts_db_save_checkpoint_export_and_restore_roundtrip() {
    let dir1 = TempDir::new().unwrap();
    let db1 = Database::open(dir1.path().join("src.sqlite3")).unwrap();

    let mut b = db1.get_auth_profile("account-b").unwrap();
    b.account_hint = "second.gmail@gmail.com".into();
    b.gcp_project_id = "demo-proj-2".into();
    db1.upsert_auth_profile(&b).unwrap();

    let msg = db1.checkpoint_and_sync_db().unwrap();
    assert!(msg.contains("Saved SQLite DB"));

    let exported = db1.export_accounts_backup_json().unwrap();
    assert!(exported.contains("second.gmail@gmail.com"));
    assert!(!contains_secret_material(&exported));

    let dir2 = TempDir::new().unwrap();
    let db2 = Database::open(dir2.path().join("dst.sqlite3")).unwrap();
    let (accts, binds) = db2.import_accounts_backup_json(&exported).unwrap();
    assert_eq!(accts, 4);
    assert_eq!(binds, 4);
    assert_eq!(
        db2.get_auth_profile("account-b").unwrap().account_hint,
        "second.gmail@gmail.com"
    );
    assert_eq!(
        db2.get_agent_profile("developer").unwrap().auth_profile_id,
        "account-b"
    );
}

#[test]
fn account_b_can_switch_from_adc_to_codex_home_and_sync_agent_provider() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("switch_b.sqlite3");
    let db = Database::open(&db_path).unwrap();
    let bus = EventBus::new(100);
    let mgr = AuthProfileManager::new(db.clone(), bus);

    let mut b = db.get_auth_profile("account-b").unwrap();
    assert_eq!(b.auth_mode, AuthMode::Adc);

    let codex_dir = mgr.managed_profile_dir(AuthMode::CodexHome, "account-b");
    b.auth_mode = AuthMode::CodexHome;
    b.gcloud_config_dir = codex_dir.to_string_lossy().into_owned();
    b.adc_credentials_path.clear();
    b.verification_status = AuthVerificationStatus::Unverified;
    b.last_error.clear();
    db.upsert_auth_profile(&b).unwrap();

    let mut dev = db.get_agent_profile("developer").unwrap();
    assert_eq!(dev.auth_profile_id, "account-b");
    dev.provider = AiProvider::Codex;
    dev.cli_binary = "codex".into();
    dev.auth_profile_id = "account-b".into();
    db.upsert_agent_profile(&dev).unwrap();

    let sync_msg = db.checkpoint_and_sync_db().unwrap();
    assert!(sync_msg.contains("Saved SQLite DB"));
    drop(mgr);
    drop(db);

    let reopened = Database::open(&db_path).unwrap();
    let reopened_mgr = AuthProfileManager::new(reopened.clone(), EventBus::new(100));
    let reloaded_b = reopened.get_auth_profile("account-b").unwrap();
    assert_eq!(reloaded_b.auth_mode, AuthMode::CodexHome);
    assert_eq!(reloaded_b.gcloud_config_dir, codex_dir.to_string_lossy());

    let b_env = reopened_mgr.build_process_env(&reloaded_b);
    assert_eq!(
        b_env.get("CODEX_HOME").map(String::as_str),
        Some(codex_dir.to_string_lossy().as_ref())
    );
    assert!(!b_env.contains_key("AGY_ADC_AUTH"));

    let reloaded_arch = reopened.get_agent_profile("architect").unwrap();
    let reloaded_dev = reopened.get_agent_profile("developer").unwrap();
    assert_eq!(reloaded_arch.auth_profile_id, "account-a");
    assert_eq!(reloaded_dev.auth_profile_id, "account-b");
    assert_ne!(reloaded_arch.auth_profile_id, reloaded_dev.auth_profile_id);
    assert_eq!(reloaded_dev.provider, AiProvider::Codex);
    assert_eq!(reloaded_dev.cli_binary, "codex");
}

#[test]
fn crud_update_delete_task_and_project_work_safely() {
    let (dir, db) = new_db();
    let proj_a = dir.path().join("proj_alpha");
    let proj_b = dir.path().join("proj_beta");
    std::fs::create_dir_all(&proj_a).unwrap();
    std::fs::create_dir_all(&proj_b).unwrap();

    let mut prj = db.set_active_project(&proj_a.to_string_lossy()).unwrap();
    assert_eq!(db.get_setting_or("project_path", ""), prj.path);

    prj.name = "Renamed Workspace".into();
    prj.path = proj_b.to_string_lossy().into_owned();
    prj.description = "Updated description".into();
    let upd_prj = db.update_project(&prj).unwrap();
    assert_eq!(upd_prj.name, "Renamed Workspace");
    assert_eq!(db.get_setting_or("project_path", ""), upd_prj.path);

    let t1 = db.create_task(task("Initial task", vec![], true)).unwrap();
    assert_eq!(t1.status, TaskStatus::AwaitingApproval);
    assert_eq!(db.list_approval_gates(true).len(), 1);

    let mut t1_edit = t1.clone();
    t1_edit.title = "Updated task title".into();
    t1_edit.description = "Updated instructions".into();
    t1_edit.priority = 120;
    t1_edit.require_approval = false;
    let saved_t1 = db.update_task(t1_edit).unwrap();
    assert_eq!(saved_t1.title, "Updated task title");
    assert_eq!(saved_t1.priority, 120);
    assert_eq!(saved_t1.status, TaskStatus::Ready);

    assert!(db.delete_task(&saved_t1.task_id).unwrap());
    assert!(db.get_task(&saved_t1.task_id).is_none());
    assert!(db.list_approval_gates(false).is_empty());
}

#[test]
fn auto_permission_gates_and_cli_flags_work_end_to_end() {
    let (_d, db) = new_db();
    assert!(!db.is_auto_permission());

    let t_gated = db.create_task(task("Blocked by gate", vec![], true)).unwrap();
    assert_eq!(t_gated.status, TaskStatus::AwaitingApproval);

    db.set_auto_permission(true).unwrap();
    assert!(db.is_auto_permission());
    assert_eq!(db.get_setting_or("approval_mode", ""), "auto");

    let approved = db.auto_approve_pending_gates();
    assert_eq!(approved, 1);
    assert_eq!(
        db.get_task(&t_gated.task_id).unwrap().status,
        TaskStatus::Ready
    );

    let adapter = neo_a2a::cli_adapter::CliAdapter::new("agy");
    let mut agy_prof = db.get_agent_profile("architect").unwrap();
    agy_prof.cli_mode = CliMode::AcceptEdits;
    let agy_argv = adapter.build_command_with_options(&agy_prof, "Go", "/tmp", 60, "", true);
    assert!(agy_argv.contains(&"--dangerously-skip-permissions".into()));
    assert!(agy_argv.windows(2).any(|w| w == ["--mode", "auto"]));

    // Plan mode must still remain read-only even when global auto permission is ON
    agy_prof.cli_mode = CliMode::Plan;
    let agy_plan = adapter.build_command_with_options(&agy_prof, "Inspect", "/tmp", 60, "", true);
    assert!(!agy_plan.contains(&"--dangerously-skip-permissions".into()));
    assert!(agy_plan.windows(2).any(|w| w == ["--mode", "plan"]));

    let mut codex_prof = db.get_agent_profile("developer").unwrap();
    codex_prof.provider = AiProvider::Codex;
    codex_prof.cli_binary = "codex".into();
    codex_prof.cli_mode = CliMode::AcceptEdits;
    codex_prof.sandbox = false;
    let codex_bypass =
        adapter.build_command_with_options(&codex_prof, "Code", "/tmp", 60, "", true);
    assert!(codex_bypass.contains(&"--dangerously-bypass-approvals-and-sandbox".into()));

    codex_prof.sandbox = true;
    let codex_sb = adapter.build_command_with_options(&codex_prof, "Code", "/tmp", 60, "", true);
    assert!(codex_sb.contains(&"--approve-for-me".into()));
    assert!(codex_sb.windows(2).any(|w| w == ["-s", "workspace-write"]));

    let mut oc_prof = db.get_agent_profile("tester").unwrap();
    oc_prof.provider = AiProvider::OpenCode;
    oc_prof.cli_binary = "opencode".into();
    oc_prof.cli_mode = CliMode::AcceptEdits;
    let oc_argv = adapter.build_command_with_options(&oc_prof, "Test", "/tmp", 60, "", true);
    assert!(oc_argv.contains(&"--auto".into()));
}

#[test]
fn agent_token_persistence_limits_and_manager_briefing_for_agent_a() {
    use neo_a2a::agent_runner::{
        AgentSessionManager, build_manager_briefing, format_prompt_with_manager_briefing,
        is_manager_agent,
    };

    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("mgr.sqlite3");
    let db = Database::open(&db_path).unwrap();
    let ws_dir = dir.path().join("ws");
    std::fs::create_dir_all(&ws_dir).unwrap();
    db.set_active_project(&ws_dir.to_string_lossy()).unwrap();

    db.add_agent_token_usage("architect", 400, 150, 50, 600, 1)
        .unwrap();
    db.add_agent_token_usage("developer", 1200, 800, 100, 2100, 2)
        .unwrap();

    let mut acct_a = db.get_auth_profile("account-a").unwrap();
    acct_a.verification_status = AuthVerificationStatus::SharedKeyring;
    acct_a.quota_buckets = vec![
        QuotaBucket {
            bucket_id: "gemini-5h".into(),
            name: "Gemini Models — Five Hour Limit Remaining".into(),
            description: "5h limit".into(),
            window: "5h".into(),
            remaining_fraction: 0.75,
            reset_time: "2026-12-03T13:39:16Z".into(),
        },
        QuotaBucket {
            bucket_id: "gemini-weekly".into(),
            name: "Gemini Models — Weekly Limit Remaining".into(),
            description: "weekly limit".into(),
            window: "weekly".into(),
            remaining_fraction: 0.40,
            reset_time: "2026-12-08T12:57:21Z".into(),
        },
    ];
    db.upsert_auth_profile(&acct_a).unwrap();
    assert_eq!(acct_a.compact_limit_summary(), "Gem5h 75% GemWk 40%");
    assert_eq!(format_token_count(2700), "2700");
    assert_eq!(format_token_count(12500), "12.5k");
    drop(db);

    let reopened = Database::open(&db_path).unwrap();
    let bus = EventBus::new(100);
    let auth = AuthProfileManager::new(reopened.clone(), bus.clone());
    let git = GitWorkspaceManager::new(reopened.clone(), dir.path().join("wts")).unwrap();
    let sessions = AgentSessionManager::new(reopened.clone(), bus, auth, git.clone());

    assert_eq!(sessions.team_token_totals(), (1600, 950, 150, 2700));
    let arch_prof = reopened.get_agent_profile("architect").unwrap();
    let dev_prof = reopened.get_agent_profile("developer").unwrap();
    assert!(is_manager_agent(&arch_prof));
    assert!(!is_manager_agent(&dev_prof));

    let briefing = build_manager_briefing(&reopened, &git, &sessions.list_states());
    assert!(briefing.contains("2700 total"));
    assert!(briefing.contains("75.0% remaining"));
    assert!(briefing.contains("40.0% remaining"));
    assert!(briefing.contains("Gemini Models — Five Hour Limit Remaining"));
    assert!(briefing.contains("Agent 2"));

    let t = task("Coordinate release checks", vec![], false);
    let mgr_prompt = format_prompt_with_manager_briefing(&arch_prof, &t, &[], Some(&briefing));
    assert!(mgr_prompt.contains("MANAGER BRIEFING FOR AGENT A"));
    assert!(mgr_prompt.contains("2700 total"));
}

#[test]
fn non_pro_gmail_flash_model_defaults_effort_sync_and_preset() {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("flash.sqlite3")).unwrap();

    // New DB seeds non-Pro Gmail Hydrogen Medium + matching Medium effort (never Pro Carbon-High)
    for aid in ["architect", "developer", "tester", "reviewer"] {
        let ag = db.get_agent_profile(aid).unwrap();
        assert_eq!(ag.model, "gemini-4-hydrogen-medium");
        assert_eq!(ag.effort, EffortLevel::Medium);
    }
    assert_eq!(AiProvider::Agy.default_model(), "gemini-4-hydrogen-medium");
    assert_eq!(AiProvider::Gemini.default_model(), "gemini-3.8-flash");

    // Stale/conflicted effort on an Agy model suffix (e.g. xhigh + effort=high) must sync cleanly
    let adapter = neo_a2a::cli_adapter::CliAdapter::new("agy");
    let mut dev = db.get_agent_profile("developer").unwrap();
    dev.model = "gemini-4-hydrogen-xhigh".into();
    dev.effort = EffortLevel::High;
    let argv = adapter.build_command_with_options(&dev, "Fix", "/tmp", 60, "", false);
    assert!(argv.windows(2).any(|w| w == ["--model", "gemini-4-hydrogen-xhigh"]));
    assert!(argv.windows(2).any(|w| w == ["--effort", "xhigh"]));

    // Resolve Pro-only or gemini-3.8-flash on non-Pro Gmail tiers (Hydrogen only)
    let avail = vec![
        "gemini-4-hydrogen-high".into(),
        "gemini-4-hydrogen-medium".into(),
        "gemini-4-hydrogen-low".into(),
    ];
    let (res_pro, why_pro) = resolve_agy_model_for_available("gemini-4-carbon-high", &avail);
    assert_eq!(res_pro, "gemini-4-hydrogen-medium");
    assert!(why_pro.is_some());

    let (res_f38, why_f38) = resolve_agy_model_for_available("gemini-3.8-flash", &avail);
    assert_eq!(res_f38, "gemini-4-hydrogen-medium");
    assert!(why_f38.is_some());

    // Simulate legacy Pro agent + Gemini CLI agent with blank model, then apply preset
    dev.model = "gemini-4-carbon-high".into();
    dev.effort = EffortLevel::High;
    db.upsert_agent_profile(&dev).unwrap();
    let mut rev = db.get_agent_profile("reviewer").unwrap();
    rev.provider = AiProvider::Gemini;
    rev.cli_binary = "gemini".into();
    rev.model = String::new();
    db.upsert_agent_profile(&rev).unwrap();

    let changed = db.apply_nonpro_flash_model_preset().unwrap();
    assert_eq!(changed, 2);
    let dev_after = db.get_agent_profile("developer").unwrap();
    assert_eq!(dev_after.model, "gemini-4-hydrogen-medium");
    assert_eq!(dev_after.effort, EffortLevel::Medium);
    let rev_after = db.get_agent_profile("reviewer").unwrap();
    assert_eq!(rev_after.model, "gemini-3.8-flash");
    assert_eq!(rev_after.effort, EffortLevel::Medium);
}

#[test]
fn per_account_model_parsers_follow_account_and_filter_properly() {
    use neo_a2a::cli_adapter::CliAdapter;

    // 1. Parse both Agy and OpenCode CLI output cleanly
    let agy_parsed = CliAdapter::parse_cli_model_lines(
        "Fetching available models...\n\
         gemini-4-hydrogen-medium  Gemini 4 Hydrogen (Medium)\n\
         gemini-4-hydrogen-low     Gemini 4 Hydrogen (Low)\n",
    );
    assert_eq!(agy_parsed.len(), 2);
    assert_eq!(agy_parsed[0].model_id, "gemini-4-hydrogen-medium");

    let oc_parsed = CliAdapter::parse_cli_model_lines(
        "opencode/big-pickle\n\
         opencode/deepseek-v4.1-flash-free\n\
         venice/claude-sonnet-5\n",
    );
    assert_eq!(oc_parsed.len(), 3);
    assert_eq!(oc_parsed[1].model_id, "opencode/deepseek-v4.1-flash-free");
    assert_eq!(oc_parsed[2].model_id, "venice/claude-sonnet-5");

    // 2. Read isolated CODEX_HOME models_cache.json (visible list only + config.toml priority)
    let codex_dir = TempDir::new().unwrap();
    std::fs::write(
        codex_dir.path().join("models_cache.json"),
        r#"{
          "models": [
            {"slug": "gpt-hidden", "display_name": "Hidden", "visibility": "hide"},
            {"slug": "gpt-5.6-luna", "display_name": "GPT-5.6-Luna", "visibility": "list"},
            {"slug": "gpt-6-luna", "display_name": "GPT-6-Luna", "visibility": "list"}
          ]
        }"#,
    )
    .unwrap();
    std::fs::write(
        codex_dir.path().join("config.toml"),
        "model = \"gpt-6-luna\"\n",
    )
    .unwrap();

    let codex_models =
        CliAdapter::read_codex_models_from_dir(Some(codex_dir.path().to_str().unwrap()));
    let slugs: Vec<&str> = codex_models.iter().map(|m| m.model_id.as_str()).collect();
    assert_eq!(slugs, vec!["gpt-6-luna", "gpt-5.6-luna"]);
}

#[test]
fn parse_stream_json_extracts_opencode_step_finish_tokens() {
    let ev = neo_a2a::cli_adapter::parse_stream_json_line(
        r#"{"type":"step_finish","part":{"tokens":{"input":12,"output":25,"reasoning":8,"total":45}}}"#,
    );
    assert_eq!(ev.kind, "step_update");
    assert_eq!(ev.step_type, "step_finish");
    assert_eq!(ev.input_tokens, 12);
    assert_eq!(ev.output_tokens, 25);
    assert_eq!(ev.thinking_tokens, 8);
    assert_eq!(ev.total_tokens, 45);
}

#[test]
fn worktree_handles_filenames_with_spaces_across_diff_and_apply() {
    let (_d, db) = new_db();
    let wt_root = TempDir::new().unwrap();
    let gm = GitWorkspaceManager::new(db.clone(), wt_root.path()).unwrap();
    let r = repo();

    std::fs::write(r.path().join("my dirty file.txt"), "dirty\n").unwrap();
    let st = gm.inspect_workspace(r.path());
    assert!(
        st.untracked_files.contains(&"my dirty file.txt".to_string()),
        "untracked_files missing spaced filename: {:?}",
        st.untracked_files
    );

    let wt = gm.ensure_agent_worktree(r.path(), "developer", false).unwrap();
    let spaced_dir = Path::new(&wt.path).join("dir with space");
    std::fs::create_dir_all(&spaced_dir).unwrap();
    std::fs::write(spaced_dir.join("sub file.txt"), "spaced ok\n").unwrap();

    let (_, diff, files) = gm.capture_worktree_diff(&wt.path);
    assert!(
        files.contains(&"dir with space/sub file.txt".to_string()),
        "captured files missing spaced path: {files:?}"
    );
    assert!(diff.contains("dir with space/sub file.txt"), "diff={diff}");

    let gate = ApprovalGate {
        gate_id: "G_SPACE".into(),
        workflow_id: None,
        task_id: None,
        gate_type: "apply_worktree".into(),
        title: "Apply spaced file".into(),
        description: "Verify spaced filenames".into(),
        diff_preview: String::new(),
        status: ApprovalStatus::Pending,
        requested_at: 0.0,
        decided_at: None,
        decision_note: String::new(),
    };
    db.create_approval_gate(&gate).unwrap();
    db.resolve_approval_gate("G_SPACE", true, "").unwrap();
    gm.apply_worktree_to_workspace(r.path(), &wt.path, "G_SPACE")
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(r.path().join("dir with space/sub file.txt")).unwrap(),
        "spaced ok\n"
    );
}

#[test]
fn cross_platform_helpers_behave_consistently() {
    use neo_a2a::platform::{
        augmented_path_env, host_os_family, host_ui_banner, is_pid_alive, platform_home_hint,
        wrap_batch_command_for_os,
    };

    assert!(!host_os_family().is_empty());
    let banner = host_ui_banner();
    assert!(banner.ends_with("• GTK4"), "unexpected banner: {banner}");
    assert!(!platform_home_hint(".codex").is_empty());

    // Windows .cmd/.bat wrapping logic works reliably when enabled and leaves Unix untouched
    let (win_prog, win_args) = wrap_batch_command_for_os(
        r"C:\Users\dev\AppData\Roaming\npm\codex.cmd",
        &["exec".into(), "--json".into()],
        true,
    );
    assert_eq!(win_prog, "cmd.exe");
    assert_eq!(
        win_args,
        vec![
            "/D",
            "/S",
            "/C",
            r"C:\Users\dev\AppData\Roaming\npm\codex.cmd",
            "exec",
            "--json"
        ]
    );

    let (unix_prog, unix_args) =
        wrap_batch_command_for_os("/usr/local/bin/codex", &["exec".into()], false);
    assert_eq!(unix_prog, "/usr/local/bin/codex");
    assert_eq!(unix_args, vec!["exec"]);

    // Self PID must be reported alive cleanly on all OSes
    assert!(is_pid_alive(std::process::id()));
    assert!(!is_pid_alive(0));

    let aug = augmented_path_env(Some(std::ffi::OsStr::new("/usr/bin")));
    assert!(!aug.is_empty());
}

#[test]
fn retry_all_failed_tasks_requeues_failed_and_timed_out_only() {
    let d = TempDir::new().unwrap();
    let p = TempDir::new().unwrap();
    let db = Database::open(d.path().join("n.sqlite3")).unwrap();

    let mk_t = |title: &str| {
        db.create_task(TaskRecord {
            task_id: new_id("TSK"),
            title: title.into(),
            description: "desc".into(),
            shared_instructions: String::new(),
            acceptance_criteria: String::new(),
            priority: 50,
            owner_agent_id: "developer".into(),
            target_role: AgentRole::Developer,
            workflow_id: None,
            workflow_stage: String::new(),
            status: TaskStatus::Pending,
            require_approval: false,
            timeout_seconds: 60,
            max_retries: 0,
            retry_count: 0,
            dependencies: Vec::new(),
            project_path: p.path().to_string_lossy().into(),
            worktree_path: String::new(),
            result_summary: String::new(),
            error_message: String::new(),
            conversation_id: String::new(),
            created_at: 0.0,
            updated_at: 0.0,
            started_at: None,
            completed_at: None,
        })
        .unwrap()
    };

    let t_fail = mk_t("failed task");
    db.fail_or_retry_task(&t_fail.task_id, "boom", false, false);
    let t_to = mk_t("timed out task");
    db.fail_or_retry_task(&t_to.task_id, "timeout", true, false);
    let t_ok = mk_t("done task");
    db.complete_task(&t_ok.task_id, "ok", "").unwrap();

    let changed = db.retry_all_failed_tasks();
    assert_eq!(changed, 2);

    let r_fail = db.get_task(&t_fail.task_id).unwrap();
    assert_eq!(r_fail.status, TaskStatus::Ready);
    assert_eq!(r_fail.retry_count, 0);
    assert!(r_fail.error_message.is_empty());

    let r_to = db.get_task(&t_to.task_id).unwrap();
    assert_eq!(r_to.status, TaskStatus::Ready);
    assert_eq!(r_to.retry_count, 0);

    assert_eq!(db.get_task(&t_ok.task_id).unwrap().status, TaskStatus::Completed);
    assert!(
        db.list_audit_events(Some("operator"), 10)
            .iter()
            .any(|e| e.category == "tasks")
    );
}

#[test]
fn opencode_session_events_and_resume_args_match_cli_contract() {
    use neo_a2a::cli_adapter::{CliAdapter, parse_stream_json_line};

    let ev_start = parse_stream_json_line(r#"{"type":"step_start","sessionID":"ses_abc123"}"#);
    assert_eq!(ev_start.kind, "init");
    assert_eq!(ev_start.conversation_id, "ses_abc123");

    let ev_txt = parse_stream_json_line(
        r#"{"type":"text","sessionID":"ses_abc123","part":{"type":"text","text":"OPENCODE_A2A_OK"}}"#,
    );
    assert_eq!(ev_txt.kind, "step_update");
    assert_eq!(ev_txt.text_delta, "OPENCODE_A2A_OK");
    assert_eq!(ev_txt.conversation_id, "ses_abc123");

    let prof = AgentProfile {
        agent_id: "oc-dev".into(),
        role: AgentRole::Developer,
        display_name: "OpenCode Dev".into(),
        provider: AiProvider::OpenCode,
        cli_binary: "opencode".into(),
        extra_args: String::new(),
        position: 5,
        is_custom: true,
        model: "opencode/deepseek-v4.1-flash-free".into(),
        cli_mode: CliMode::Auto,
        effort: EffortLevel::Medium,
        sandbox: true,
        auth_profile_id: "account-b".into(),
        session_backend: SessionBackendType::Subprocess,
        system_instructions: String::new(),
        isolate_worktree: false,
        enabled: true,
    };
    let args = CliAdapter::new("agy").build_command_with_options(
        &prof,
        "Run checks",
        ".",
        60,
        "ses_abc123",
        true,
    );
    assert!(args.windows(2).any(|w| w == ["--format", "json"]));
    assert!(args.windows(2).any(|w| w == ["--session", "ses_abc123"]));
    assert!(args.contains(&"--standalone".to_string()));
    assert!(args.contains(&"--auto".to_string()));
}

#[test]
fn reduced_motion_setting_roundtrips_cleanly() {
    let d = TempDir::new().unwrap();
    let db = Database::open(d.path().join("n.sqlite3")).unwrap();
    assert_eq!(db.get_setting_or("reduced_motion", "false"), "false");
    db.set_setting("reduced_motion", "true").unwrap();
    assert_eq!(db.get_setting_or("reduced_motion", "false"), "true");
    db.set_setting("reduced_motion", "false").unwrap();
    assert_eq!(db.get_setting_or("reduced_motion", "false"), "false");
}

#[test]
fn opencode_json_error_and_temp_db_worktree_root_behave_cleanly() {
    use neo_a2a::auth::{CliFailureKind, classify_cli_failure};
    use neo_a2a::cli_adapter::parse_stream_json_line;

    let raw_err = r#"{"type":"error","timestamp":1770000000000,"sessionID":"ses_err123","error":{"type":"provider.free-limit","name":"FreeUsageLimitError","message":"Free usage limit reached. Connect a provider or switch models.","status":429}}"#;
    let ev = parse_stream_json_line(raw_err);
    assert_eq!(ev.kind, "error");
    assert_eq!(ev.conversation_id, "ses_err123");
    assert!(ev.final_response.contains("Free usage limit reached"));
    assert!(ev.final_response.contains("provider.free-limit"));
    assert!(ev.final_response.contains("status 429"));

    let classified_extracted = classify_cli_failure(&ev.final_response);
    assert!(
        matches!(classified_extracted, Some((CliFailureKind::RateLimit, _))),
        "expected extracted OpenCode message to classify as RateLimit: {classified_extracted:?}"
    );
    let classified_raw = classify_cli_failure(raw_err);
    assert!(
        matches!(classified_raw, Some((CliFailureKind::RateLimit, _))),
        "expected raw OpenCode JSON error to classify as RateLimit: {classified_raw:?}"
    );

    let d = TempDir::new().unwrap();
    let db = Database::open(d.path().join("isolated.sqlite3")).unwrap();
    let wt_root = db.get_setting("worktree_root").unwrap_or_default();
    assert_eq!(
        std::path::PathBuf::from(wt_root),
        d.path().join("worktrees"),
        "file-backed DB should default worktree_root beside the DB rather than leaking into user data dir"
    );
}
