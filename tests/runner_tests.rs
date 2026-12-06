use neo_a2a::agent_runner::AgentSessionManager;
use neo_a2a::auth::AuthProfileManager;
use neo_a2a::db::Database;
use neo_a2a::events::EventBus;
use neo_a2a::git_workspace::GitWorkspaceManager;
use neo_a2a::models::*;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Env {
    _dir: TempDir,
    proj: TempDir,
    db: Database,
    mgr: AgentSessionManager,
}

fn env() -> Env {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("t.sqlite3")).unwrap();
    let mock = if cfg!(windows) {
        format!("{}/tests/fixtures/mock_agy.cmd", env!("CARGO_MANIFEST_DIR"))
    } else {
        format!("{}/tests/fixtures/mock_agy.sh", env!("CARGO_MANIFEST_DIR"))
    };
    db.set_setting("cli_binary", &mock).unwrap();
    for id in ["account-a", "account-b", "account-c", "account-d"] {
        if let Some(mut ap) = db.get_auth_profile(id) {
            ap.auth_mode = AuthMode::Mock;
            ap.verification_status = AuthVerificationStatus::Verified;
            db.upsert_auth_profile(&ap).unwrap();
        }
    }
    let bus = EventBus::new(1000);
    let auth = AuthProfileManager::new(db.clone(), bus.clone());
    let git = GitWorkspaceManager::new(db.clone(), dir.path().join("wt")).unwrap();
    let mgr = AgentSessionManager::new(db.clone(), bus, auth, git);
    Env { _dir: dir, proj: TempDir::new().unwrap(), db, mgr }
}

fn mk(e: &Env, agent: &str, role: AgentRole, marker: &str, timeout: u64, retries: u32) -> TaskRecord {
    e.db.create_task(TaskRecord {
        task_id: new_id("TSK"),
        title: format!("task {marker}"),
        description: marker.into(),
        shared_instructions: String::new(),
        acceptance_criteria: String::new(),
        priority: 50,
        owner_agent_id: agent.into(),
        target_role: role,
        workflow_id: None,
        workflow_stage: String::new(),
        status: TaskStatus::Pending,
        require_approval: false,
        timeout_seconds: timeout,
        max_retries: retries,
        retry_count: 0,
        dependencies: vec![],
        project_path: e.proj.path().to_string_lossy().into(),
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

#[cfg(target_os = "linux")]
fn proc_state(pid: u32) -> Option<char> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    s.rsplit(')').next()?.trim().chars().next()
}

fn process_exited(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        proc_state(pid).is_none() || proc_state(pid) == Some('Z')
    }
    #[cfg(not(target_os = "linux"))]
    {
        !neo_a2a::platform::is_pid_alive(pid)
    }
}

#[tokio::test]
async fn success_completes_task_and_records_tokens() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "hello", 20, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Completed).await);
    let done = e.db.get_task(&t.task_id).unwrap();
    assert!(done.result_summary.contains("mock response"));
    let st = e.mgr.get_state("developer");
    assert_eq!(st.total_tokens, 16);
    assert_eq!(st.completed_tasks_count, 1);
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn rate_limit_pauses_agent_requeues_and_never_switches_account() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "MOCK_RATE_LIMIT", 20, 2);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.mgr.get_state("developer").status == AgentStatus::PausedRateLimit).await);
    assert_eq!(e.db.get_task(&t.task_id).unwrap().status, TaskStatus::Ready, "task must be re-queued, not lost");
    assert_eq!(e.db.get_auth_profile("account-b").unwrap().verification_status, AuthVerificationStatus::RateLimited);
    assert_eq!(e.db.get_agent_profile("developer").unwrap().auth_profile_id, "account-b", "must not switch accounts");
    // Paused agent must not pick the task up again
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(e.db.get_task(&t.task_id).unwrap().status, TaskStatus::Ready);
    assert_eq!(e.db.get_task(&t.task_id).unwrap().retry_count, 0, "rate limit must not burn retries");
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn auth_failure_sets_auth_error_state() {
    let e = env();
    mk(&e, "developer", AgentRole::Developer, "MOCK_AUTH", 20, 2);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.mgr.get_state("developer").status == AgentStatus::AuthError).await);
    assert!(e.mgr.get_state("developer").last_error.to_lowercase().contains("not logged in"));
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn failures_retry_boundedly_then_fail() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "MOCK_FAIL", 20, 1);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(20, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Failed).await);
    assert_eq!(e.db.get_task(&t.task_id).unwrap().retry_count, 1);
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn timeout_kills_process_group() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "MOCK_SLEEP_LONG", 1, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(5, || e.mgr.get_state("developer").pid.is_some()).await);
    let pid = e.mgr.get_state("developer").pid.unwrap();
    assert!(wait_for(12, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::TimedOut).await);
    assert!(wait_for(5, || process_exited(pid)).await, "process leaked");
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn pause_really_stops_process_and_resume_completes() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "MOCK_SLEEP_3", 30, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(5, || e.mgr.get_state("developer").pid.is_some()).await);
    let pid = e.mgr.get_state("developer").pid.unwrap();
    e.mgr.pause_agent("developer", false, "").await;
    #[cfg(target_os = "linux")]
    assert!(wait_for(3, || proc_state(pid) == Some('T')).await, "process not SIGSTOPped");
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
    assert_eq!(e.mgr.get_state("developer").status, AgentStatus::Paused);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(e.db.get_task(&t.task_id).unwrap().status, TaskStatus::Running);
    e.mgr.resume_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Completed).await);
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn stop_kills_process_and_requeues_task() {
    let e = env();
    let t = mk(&e, "developer", AgentRole::Developer, "MOCK_SLEEP_LONG", 60, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(5, || e.mgr.get_state("developer").pid.is_some()).await);
    let pid = e.mgr.get_state("developer").pid.unwrap();
    e.mgr.stop_agent("developer").await;
    assert!(wait_for(5, || process_exited(pid)).await, "process leaked after stop");
    assert_eq!(e.mgr.get_state("developer").status, AgentStatus::Stopped);
    assert_eq!(e.db.get_task(&t.task_id).unwrap().status, TaskStatus::Ready);
}

#[tokio::test]
async fn four_agents_run_simultaneously() {
    let e = env();
    let ids = [("architect", AgentRole::Architect), ("developer", AgentRole::Developer), ("tester", AgentRole::Tester), ("reviewer", AgentRole::Reviewer)];
    let tasks: Vec<_> = ids.iter().map(|(a, r)| mk(&e, a, *r, "MOCK_SLEEP_1", 30, 0)).collect();
    let t0 = Instant::now();
    for (a, _) in ids {
        e.mgr.start_agent(a).await.unwrap();
    }
    assert!(wait_for(10, || tasks.iter().all(|t| e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Completed)).await);
    assert!(t0.elapsed() < Duration::from_millis(3500), "not parallel: {:?}", t0.elapsed());
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn logs_are_redacted_end_to_end() {
    let e = env();
    let key = format!("AIza{}", "q".repeat(35));
    let t = mk(&e, "developer", AgentRole::Developer, &format!("leak {key}"), 20, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Completed).await);
    assert!(!e.db.get_task(&t.task_id).unwrap().description.contains(&key));
    assert!(e.mgr.bus.get_logs(None, None, None).iter().all(|l| !l.message.contains(&key)));
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn auth_error_clears_when_profile_verified() {
    let e = env();
    mk(&e, "developer", AgentRole::Developer, "MOCK_AUTH", 20, 2);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.mgr.get_state("developer").status == AgentStatus::AuthError).await);

    e.mgr.clear_auth_errors_for_profile("account-b");
    let st = e.mgr.get_state("developer");
    assert_eq!(st.status, AgentStatus::Idle);
    assert!(st.last_error.is_empty());
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn raw_json_protocol_lines_do_not_pollute_response_text() {
    let e = env();
    let script_path = if cfg!(windows) {
        let p = e._dir.path().join("proto_mock.cmd");
        std::fs::write(
            &p,
            "@echo off\r\n\
             echo {\"type\":\"step_start\",\"part\":{\"id\":\"s1\"}}\r\n\
             echo {\"type\":\"step_finish\",\"part\":{\"tokens\":{\"input\":10,\"output\":20,\"reasoning\":5,\"total\":35}}}\r\n\
             echo {\"event\":\"step_update\",\"step_update\":{\"conversation_id\":\"c1\",\"step_index\":0,\"state\":\"DONE\",\"step_type\":\"text\",\"text_delta\":\"CLEAN_DELTA_OUTPUT\"}}\r\n",
        )
        .unwrap();
        p
    } else {
        let p = e._dir.path().join("proto_mock.sh");
        std::fs::write(
            &p,
            "#!/usr/bin/env bash\n\
             echo '{\"type\":\"step_start\",\"part\":{\"id\":\"s1\"}}'\n\
             echo '{\"type\":\"step_finish\",\"part\":{\"tokens\":{\"input\":10,\"output\":20,\"reasoning\":5,\"total\":35}}}'\n\
             echo '{\"event\":\"step_update\",\"step_update\":{\"conversation_id\":\"c1\",\"step_index\":0,\"state\":\"DONE\",\"step_type\":\"text\",\"text_delta\":\"CLEAN_DELTA_OUTPUT\"}}'\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
        }
        p
    };
    e.db.set_setting("cli_binary", &script_path.to_string_lossy())
        .unwrap();

    let t = mk(&e, "developer", AgentRole::Developer, "proto_check", 20, 0);
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(15, || e.db.get_task(&t.task_id).unwrap().status == TaskStatus::Completed).await);
    let done = e.db.get_task(&t.task_id).unwrap();
    assert_eq!(done.result_summary.trim(), "CLEAN_DELTA_OUTPUT");
    assert!(!done.result_summary.contains("step_start"));
    assert_eq!(e.mgr.get_state("developer").total_tokens, 35);
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn pause_all_and_resume_all_manage_active_workers() {
    let e = env();
    mk(&e, "architect", AgentRole::Architect, "MOCK_SLEEP_3", 30, 0);
    mk(&e, "developer", AgentRole::Developer, "MOCK_SLEEP_3", 30, 0);

    e.mgr.start_agent("architect").await.unwrap();
    e.mgr.start_agent("developer").await.unwrap();
    assert!(wait_for(10, || {
        e.mgr.get_state("architect").status == AgentStatus::Running
            && e.mgr.get_state("developer").status == AgentStatus::Running
    })
    .await);

    let paused = e.mgr.pause_all().await;
    assert_eq!(paused, 2);
    assert_eq!(e.mgr.get_state("architect").status, AgentStatus::Paused);
    assert_eq!(e.mgr.get_state("developer").status, AgentStatus::Paused);
    assert_eq!(e.mgr.get_state("tester").status, AgentStatus::Stopped);

    let resumed = e.mgr.resume_all().await;
    assert_eq!(resumed, 2);
    assert!(matches!(
        e.mgr.get_state("architect").status,
        AgentStatus::Running | AgentStatus::Idle
    ));
    e.mgr.stop_all().await;
}

#[tokio::test]
async fn opencode_json_429_error_pauses_agent_and_requeues_task() {
    let e = env();
    let script_path = {
        let p = e.proj.path().join("mock_opencode_429.sh");
        std::fs::write(
            &p,
            r#"#!/usr/bin/env bash
printf '%s\n' '{"type":"error","timestamp":1770000000000,"sessionID":"ses_rl429","error":{"type":"provider.free-limit","name":"FreeUsageLimitError","message":"Free usage limit reached. Connect a provider or subscribe to OpenCode Go to keep going, or switch models.","status":429}}'
exit 1
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&p).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&p, perms).unwrap();
        }
        p
    };

    let mut oc = e.db.get_agent_profile("developer").unwrap();
    oc.agent_id = "opencode-rl-test".into();
    oc.display_name = "OpenCode Rate Limit Test".into();
    oc.provider = neo_a2a::models::AiProvider::OpenCode;
    oc.cli_binary = script_path.to_string_lossy().into_owned();
    oc.model = "opencode/deepseek-v4.1-flash-free".into();
    oc.position = 5;
    oc.is_custom = true;
    e.db.upsert_agent_profile(&oc).unwrap();

    let t = mk(&e, "opencode-rl-test", AgentRole::Developer, "opencode_429_check", 20, 0);
    e.mgr.start_agent("opencode-rl-test").await.unwrap();
    assert!(
        wait_for(15, || {
            e.mgr.get_state("opencode-rl-test").status == AgentStatus::PausedRateLimit
        })
        .await
    );

    let st = e.mgr.get_state("opencode-rl-test");
    assert_eq!(st.status, AgentStatus::PausedRateLimit);
    assert!(
        st.last_error.contains("Free usage limit reached"),
        "expected structured OpenCode error in agent state, got: {}",
        st.last_error
    );

    let after = e.db.get_task(&t.task_id).unwrap();
    assert_eq!(after.status, TaskStatus::Ready);
    assert!(
        after.error_message.contains("Free usage limit reached"),
        "expected structured OpenCode error on task, got: {}",
        after.error_message
    );
    e.mgr.stop_all().await;
}
