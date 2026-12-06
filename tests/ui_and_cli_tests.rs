use gtk4::prelude::*;
use neo_a2a::auth::which_binary;
use neo_a2a::cli_adapter::CliAdapter;
use neo_a2a::models::*;
use neo_a2a::runtime::AppRuntime;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[test]
fn real_cli_environment_and_account_a_verification() {
    if which_binary("agy").is_none() {
        eprintln!("SKIPPED: agy not installed on PATH");
        return;
    }
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    let info = rt.tokio_rt.block_on(async {
        CliAdapter::new("agy").inspect_environment().await
    });
    assert!(info.installed);
    assert!(!info.version.is_empty(), "expected agy version string");

    let models = rt.tokio_rt.block_on(async {
        CliAdapter::new("agy").list_models().await
    });
    assert!(!models.is_empty(), "expected non-empty model list from agy models");

    // Verify Account A (OS Keyring) experimentally via `agy usage --json`
    let acct_a = rt.tokio_rt.block_on(async {
        rt.auth.verify_profile("account-a", None).await.unwrap()
    });
    assert_eq!(
        acct_a.verification_status,
        AuthVerificationStatus::SharedKeyring,
        "Account A verification error: {}",
        acct_a.last_error
    );
    assert!(!acct_a.quota_buckets.is_empty(), "expected live quota buckets");

    // Verify isolated ADC Account B fails honestly when unconfigured (never claims multi-account without evidence)
    let acct_b = rt.tokio_rt.block_on(async {
        rt.auth.verify_profile("account-b", None).await.unwrap()
    });
    assert_eq!(acct_b.verification_status, AuthVerificationStatus::Failed);
    assert!(!acct_b.last_error.is_empty());

    // Execute one real read-only agy CLI turn through AgentSessionManager
    let mut arch = rt.db.get_agent_profile("architect").unwrap();
    arch.model = "gemini-4-hydrogen-low".into();
    arch.effort = EffortLevel::Low;
    arch.cli_mode = CliMode::AcceptEdits;
    arch.sandbox = true;
    rt.db.upsert_agent_profile(&arch).unwrap();

    let (ok, msg, receipts, _) = rt.tokio_rt.block_on(async {
        rt.orchestrator
            .submit_prompt_to_agents(
                "Real CLI Smoke",
                "",
                "Reply with only the exact token: NEO_CLI_OK",
                &["architect".into()],
                &proj.path().to_string_lossy(),
                false,
                false,
                TaskPriority::Normal,
                &HashMap::new(),
                true,
            )
            .await
    });
    assert!(ok, "submit failed: {msg}");
    let tid = receipts[0].task_id.clone().unwrap();

    let done = rt.tokio_rt.block_on(async {
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end {
            if let Some(t) = rt.db.get_task(&tid)
                && t.status.is_terminal()
            {
                return Some(t);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        None
    });

    let finished = done.expect("real agy turn timed out");
    assert_eq!(
        finished.status,
        TaskStatus::Completed,
        "real agy turn failed: {}",
        finished.error_message
    );
    assert!(
        finished.result_summary.contains("NEO_CLI_OK"),
        "unexpected agy output: {}",
        finished.result_summary
    );

    // If OpenAI Codex CLI is installed and logged in, run a minimal read-only Codex agent turn too
    if which_binary("codex").is_some()
        && std::process::Command::new("codex")
            .args(["login", "status"])
            .output()
            .is_ok_and(|o| o.status.success())
    {
        let codex_prof = AgentProfile {
            agent_id: "codex-smoke".into(),
            role: AgentRole::Reviewer,
            display_name: "Agent 5 – Codex".into(),
            provider: AiProvider::Codex,
            cli_binary: "codex".into(),
            extra_args: String::new(),
            position: 5,
            is_custom: true,
            model: String::new(),
            cli_mode: CliMode::Plan,
            effort: EffortLevel::Low,
            sandbox: true,
            auth_profile_id: "account-a".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: "Reply concisely.".into(),
            isolate_worktree: false,
            enabled: true,
        };
        rt.db.insert_agent_at_position(codex_prof, 5).unwrap();
        let (ok_c, msg_c, rec_c, _) = rt.tokio_rt.block_on(async {
            rt.orchestrator
                .submit_prompt_to_agents(
                    "Real Codex Smoke",
                    "",
                    "Reply with only the exact token: CODEX_A2A_OK",
                    &["codex-smoke".into()],
                    &proj.path().to_string_lossy(),
                    false,
                    false,
                    TaskPriority::Normal,
                    &HashMap::new(),
                    true,
                )
                .await
        });
        assert!(ok_c, "codex submit failed: {msg_c}");
        let ctid = rec_c[0].task_id.clone().unwrap();
        let cdone = rt.tokio_rt.block_on(async {
            let end = Instant::now() + Duration::from_secs(45);
            while Instant::now() < end {
                if let Some(t) = rt.db.get_task(&ctid)
                    && t.status.is_terminal()
                {
                    return Some(t);
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            None
        });
        let cfin = cdone.expect("real codex turn timed out");
        assert_eq!(
            cfin.status,
            TaskStatus::Completed,
            "real codex turn failed: {}",
            cfin.error_message
        );
        assert!(
            cfin.result_summary.contains("CODEX_A2A_OK"),
            "unexpected codex output: {}",
            cfin.result_summary
        );
    }

    // If OpenCode CLI is installed and has an authenticated integration, run a minimal read-only turn too
    if which_binary("opencode").is_some()
        && std::process::Command::new("opencode")
            .args(["--standalone", "auth", "list"])
            .output()
            .is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("stored"))
    {
        let available_oc = std::process::Command::new("opencode")
            .args(["--standalone", "models"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| CliAdapter::parse_cli_model_lines(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        let oc_model = [
            "venice/claude-haiku-5-5",
            "opencode/deepseek-v4.1-flash-free",
            "opencode/big-pickle",
        ]
        .iter()
        .find(|cand| available_oc.iter().any(|m| m.model_id == **cand))
        .copied()
        .or_else(|| available_oc.first().map(|m| m.model_id.as_str()))
        .unwrap_or("opencode/deepseek-v4.1-flash-free")
        .to_string();

        let oc_prof = AgentProfile {
            agent_id: "opencode-smoke".into(),
            role: AgentRole::Tester,
            display_name: "Agent 6 – OpenCode".into(),
            provider: AiProvider::OpenCode,
            cli_binary: "opencode".into(),
            extra_args: String::new(),
            position: 6,
            is_custom: true,
            model: oc_model,
            cli_mode: CliMode::Plan,
            effort: EffortLevel::Low,
            sandbox: true,
            auth_profile_id: "account-c".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: "Reply concisely.".into(),
            isolate_worktree: false,
            enabled: true,
        };
        let insert_pos = rt.db.list_agent_profiles().len() as u32 + 1;
        rt.db.insert_agent_at_position(oc_prof, insert_pos).unwrap();
        let (ok_o, msg_o, rec_o, _) = rt.tokio_rt.block_on(async {
            rt.orchestrator
                .submit_prompt_to_agents(
                    "Real OpenCode Smoke",
                    "",
                    "Reply with only the exact token: OPENCODE_A2A_OK",
                    &["opencode-smoke".into()],
                    &proj.path().to_string_lossy(),
                    false,
                    false,
                    TaskPriority::Normal,
                    &HashMap::new(),
                    true,
                )
                .await
        });
        assert!(ok_o, "opencode submit failed: {msg_o}");
        let otid = rec_o[0].task_id.clone().unwrap();
        let odone = rt.tokio_rt.block_on(async {
            let end = Instant::now() + Duration::from_secs(45);
            while Instant::now() < end {
                let paused_rl = rt.sessions.get_state("opencode-smoke").status
                    == AgentStatus::PausedRateLimit;
                if let Some(t) = rt.db.get_task(&otid)
                    && (t.status.is_terminal() || paused_rl)
                {
                    return Some((t, paused_rl));
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            None
        });
        let (ofin, paused_rl) = odone.expect("real opencode turn timed out");
        if paused_rl {
            assert_eq!(ofin.status, TaskStatus::Ready);
            let err_msg = if !ofin.error_message.is_empty() {
                ofin.error_message
            } else {
                rt.sessions.get_state("opencode-smoke").last_error
            };
            let low = err_msg.to_lowercase();
            assert!(
                low.contains("limit") || low.contains("429") || low.contains("quota"),
                "expected clear quota/rate-limit reason, got: {err_msg}"
            );
            assert!(
                !low.contains("cli exited with code 1"),
                "unexpected opaque exit code error: {err_msg}"
            );
        } else {
            assert_eq!(
                ofin.status,
                TaskStatus::Completed,
                "real opencode turn failed: {}",
                ofin.error_message
            );
            assert!(
                ofin.result_summary.contains("OPENCODE_A2A_OK"),
                "unexpected opencode output: {}",
                ofin.result_summary
            );
        }
    }

    let diag_txt = neo_a2a::ui::widgets::build_diagnostics_txt_report(&rt);
    assert!(diag_txt.contains(neo_a2a::models::APP_VERSION));
    assert!(diag_txt.contains("AI CLIs Host"));
    assert!(diag_txt.contains("MANAGER BRIEFING"));
    assert!(!diag_txt.contains("AIza"));

    rt.shutdown();
}

#[test]
fn gtk_ui_builds_and_updates_when_display_available() {
    let has_display = std::env::var("WAYLAND_DISPLAY").is_ok() || std::env::var("DISPLAY").is_ok();
    if !has_display {
        eprintln!("SKIPPED UI test: no WAYLAND_DISPLAY or DISPLAY");
        return;
    }

    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    // Run a non-interactive GTK/Libadwaita window construction & CSS check
    if gtk4::init().is_err() || libadwaita::init().is_err() {
        eprintln!("SKIPPED UI test: display rejected GTK init");
        return;
    }
    neo_a2a::ui::load_css();
    let app = libadwaita::Application::builder()
        .application_id("io.neoa2a.Desktop.Test")
        .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let rt_c = rt.clone();
    app.connect_activate(move |a| {
        let win = neo_a2a::ui::window::build_main_window(a, rt_c.clone());
        assert_eq!(win.title().as_deref(), Some(APP_NAME));
        win.present();
        let ctx = gtk4::glib::MainContext::default();
        for _ in 0..20 {
            ctx.iteration(false);
        }
        let ico_btn =
            neo_a2a::ui::widgets::make_icon_btn("system-run-symbolic", Some("Build"), "Run Build", true);
        assert!(ico_btn.has_css_class("neo-btn-mini"));
        let orig_child = ico_btn.child().unwrap();
        neo_a2a::ui::widgets::set_icon_btn(&ico_btn, "object-select-symbolic", Some("OK"), "Done");
        // In-place update must keep the exact same container widget so hover/clicks aren't dropped
        assert_eq!(ico_btn.child().unwrap(), orig_child);
        assert_eq!(ico_btn.tooltip_text().as_deref(), Some("Done"));
        let psw = neo_a2a::ui::widgets::make_pill_switch(true, Some("Switch"));
        assert!(psw.is_active());
        psw.set_active(false);
        assert!(!psw.is_active());
        let diag_txt = neo_a2a::ui::widgets::build_diagnostics_txt_report(&rt_c);
        assert!(diag_txt.contains(neo_a2a::models::APP_VERSION));

        // Verify per-account model scoping: Agy, Codex, OpenCode & Gemini never mix all models
        {
            let mut map = rt_c.account_models.lock().unwrap();
            map.insert(
                "account-a".into(),
                vec![neo_a2a::cli_adapter::ModelInfo {
                    model_id: "gemini-4-hydrogen-medium".into(),
                    display_name: "Gemini 4 Hydrogen (Medium)".into(),
                }],
            );
            map.insert(
                "acct-codex".into(),
                vec![neo_a2a::cli_adapter::ModelInfo {
                    model_id: "gpt-6-luna".into(),
                    display_name: "GPT-6-Luna".into(),
                }],
            );
            map.insert(
                "acct-oc".into(),
                vec![neo_a2a::cli_adapter::ModelInfo {
                    model_id: "opencode/deepseek-v4.1-flash-free".into(),
                    display_name: "opencode/deepseek-v4.1-flash-free".into(),
                }],
            );
        }
        let mut codex_ap = rt_c.db.get_auth_profile("account-b").unwrap();
        codex_ap.profile_id = "acct-codex".into();
        codex_ap.auth_mode = AuthMode::CodexHome;
        rt_c.db.upsert_auth_profile(&codex_ap).unwrap();
        let mut oc_ap = rt_c.db.get_auth_profile("account-c").unwrap();
        oc_ap.profile_id = "acct-oc".into();
        oc_ap.auth_mode = AuthMode::OpenCodeHome;
        rt_c.db.upsert_auth_profile(&oc_ap).unwrap();

        let picker = neo_a2a::ui::widgets::AccountModelPicker::new(rt_c.clone());
        picker.sync(AiProvider::Codex, "acct-codex", "");
        assert_eq!(
            rt_c.models_for_agent_selection(AiProvider::Codex, "acct-codex", "")
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec!["", "gpt-6-luna"]
        );
        picker.sync(AiProvider::OpenCode, "acct-oc", "");
        assert_eq!(
            rt_c.models_for_agent_selection(AiProvider::OpenCode, "acct-oc", "")
                .iter()
                .map(|m| m.model_id.as_str())
                .collect::<Vec<_>>(),
            vec!["", "opencode/deepseek-v4.1-flash-free"]
        );
        picker.sync(AiProvider::Agy, "account-a", "gemini-4-hydrogen-medium");
        assert_eq!(picker.selected_model(), "gemini-4-hydrogen-medium");
        assert!(
            rt_c.models_for_agent_selection(AiProvider::Agy, "account-b", "")
                .iter()
                .all(|m| !m.model_id.starts_with("gpt-") && !m.model_id.starts_with("opencode/"))
        );

        let a2a_rep = neo_a2a::ui::widgets::build_a2a_report_txt(&rt_c);
        assert!(a2a_rep.contains("ACCOUNT LOGINS (A..N)"));
        assert!(a2a_rep.contains("[A]"));
        assert!(a2a_rep.contains("[B]"));
        assert!(a2a_rep.contains("AI-TO-AI DATA EXCHANGE LOG"));

        neo_a2a::ui::login_dialog::open_login_account_dialog_with_option(
            &win,
            rt_c.clone(),
            Some("developer"),
            None,
            Some("other"),
            std::rc::Rc::new(|_| {}),
        );
        neo_a2a::ui::game_dialogs::open_achievements_milestones_dialog(
            &win,
            rt_c.clone(),
            std::rc::Rc::new(|_| {}),
        );
        let mon = neo_a2a::ui::monitor_page::SystemMonitorPage::new(
            rt_c.clone(),
            std::rc::Rc::new(|_| {}),
        );
        let snap = rt_c.metrics.lock().unwrap().sample(&[], ".");
        mon.update(&snap);
        let srv = neo_a2a::ui::monitor_page::ServerRoomPage::new(
            rt_c.clone(),
            std::rc::Rc::new(|_| {}),
        );
        srv.refresh();

        // Add Custom Agent 5 to verify dynamic UI updates across Logs, Admin, Dashboard & Office
        let ag5 = AgentProfile {
            agent_id: "agent-codex-5".into(),
            role: AgentRole::Developer,
            display_name: "Agent 5 – Codex Worker".into(),
            provider: AiProvider::Codex,
            cli_binary: "codex".into(),
            extra_args: String::new(),
            position: 5,
            is_custom: true,
            model: "gpt-5.6-luna".into(),
            cli_mode: CliMode::AcceptEdits,
            effort: EffortLevel::Medium,
            sandbox: true,
            auth_profile_id: "account-b".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: "Work in expansion bay.".into(),
            isolate_worktree: true,
            enabled: true,
        };
        rt_c.db.insert_agent_at_position(ag5, 5).unwrap();
        rt_c.bus.publish(neo_a2a::events::AppEvent::AgentStateChanged("agent-codex-5".into()));
        let lg = neo_a2a::ui::pages_secondary::LogsPage::new(
            rt_c.clone(),
            win.clone(),
            std::rc::Rc::new(|_| {}),
        );
        lg.select_agent("agent-codex-5");
        let adm = neo_a2a::ui::pages_secondary::AdminPage::new(
            rt_c.clone(),
            win.clone(),
            std::rc::Rc::new(|_, _| {}),
            std::rc::Rc::new(|_| {}),
            std::rc::Rc::new(|_| {}),
        );
        adm.rebuild();
        for _ in 0..10 {
            ctx.iteration(false);
        }

        // Visit all navigation pages while window is realized to verify clean GTK layout/baseline
        fn find_listbox(w: &gtk4::Widget) -> Option<gtk4::ListBox> {
            if let Ok(lb) = w.clone().downcast::<gtk4::ListBox>() {
                return Some(lb);
            }
            let mut ch = w.first_child();
            while let Some(c) = ch {
                if let Some(found) = find_listbox(&c) {
                    return Some(found);
                }
                ch = c.next_sibling();
            }
            None
        }
        if let Some(lb) = find_listbox(win.upcast_ref()) {
            let mut idx = 0;
            while let Some(row) = lb.row_at_index(idx) {
                lb.select_row(Some(&row));
                for _ in 0..8 {
                    ctx.iteration(false);
                }
                idx += 1;
            }
            assert!(idx >= 12, "expected all 12 navigation pages, got {idx}");
        }

        // Verify OfficePage uses a resizable gtk4::Paned split and SettingsPage exposes the isolation status
        fn has_widget_type<W: IsA<gtk4::Widget>>(root: &gtk4::Widget) -> bool {
            if root.downcast_ref::<W>().is_some() {
                return true;
            }
            let mut ch = root.first_child();
            while let Some(c) = ch {
                if has_widget_type::<W>(&c) {
                    return true;
                }
                ch = c.next_sibling();
            }
            false
        }
        assert!(
            has_widget_type::<gtk4::Paned>(win.upcast_ref()),
            "expected resizable gtk4::Paned panel split inside unified dashboard"
        );
        let settings_p = neo_a2a::ui::pages_secondary::SettingsPage::new(
            rt_c.clone(),
            std::rc::Rc::new(|_| {}),
        );
        assert!(settings_p.root.child().is_some());

        // Verify prompt visibility helper collapses display while preserving full content
        let prompt_blk = neo_a2a::ui::prompt_viewer::build_prompt_section(
            "Test Prompt",
            "First line summary\nSecond detailed line preserved verbatim.",
            "",
            None,
        );
        assert!(prompt_blk.first_child().is_some());

        win.close();
        a.quit();
    });
    let empty: [&str; 0] = [];
    let code = gtk4::prelude::ApplicationExtManual::run_with_args(&app, &empty);
    assert_eq!(i32::from(code), 0);

    rt.shutdown();
}

#[test]
fn real_codex_opencode_and_verify_all_profiles_work_honestly() {
    let data = TempDir::new().unwrap();
    let proj = TempDir::new().unwrap();
    let empty_codex_dir = TempDir::new().unwrap();
    let empty_oc_dir = TempDir::new().unwrap();
    let rt = AppRuntime::initialize(Some(data.path()), Some(proj.path())).unwrap();

    if which_binary("codex").is_some() {
        let host_codex = AuthProfile {
            profile_id: "account-codex-host".into(),
            name: "Codex Host".into(),
            account_hint: String::new(),
            auth_mode: AuthMode::CodexHome,
            adc_credentials_path: String::new(),
            gcloud_config_dir: String::new(),
            gcp_project_id: String::new(),
            secret_label: String::new(),
            verification_status: AuthVerificationStatus::Unverified,
            last_verified_at: None,
            last_error: String::new(),
            quota_buckets: Vec::new(),
            notes: String::new(),
        };
        let iso_codex = AuthProfile {
            profile_id: "account-codex-empty".into(),
            name: "Codex Empty".into(),
            account_hint: String::new(),
            auth_mode: AuthMode::CodexHome,
            adc_credentials_path: String::new(),
            gcloud_config_dir: empty_codex_dir.path().to_string_lossy().into_owned(),
            gcp_project_id: String::new(),
            secret_label: String::new(),
            verification_status: AuthVerificationStatus::Unverified,
            last_verified_at: None,
            last_error: String::new(),
            quota_buckets: Vec::new(),
            notes: String::new(),
        };
        rt.db.upsert_auth_profile(&host_codex).unwrap();
        rt.db.upsert_auth_profile(&iso_codex).unwrap();
    }

    if which_binary("opencode").is_some() {
        let host_oc = AuthProfile {
            profile_id: "account-oc-host".into(),
            name: "OpenCode Host".into(),
            account_hint: String::new(),
            auth_mode: AuthMode::OpenCodeHome,
            adc_credentials_path: String::new(),
            gcloud_config_dir: String::new(),
            gcp_project_id: String::new(),
            secret_label: String::new(),
            verification_status: AuthVerificationStatus::Unverified,
            last_verified_at: None,
            last_error: String::new(),
            quota_buckets: Vec::new(),
            notes: String::new(),
        };
        let iso_oc = AuthProfile {
            profile_id: "account-oc-empty".into(),
            name: "OpenCode Empty".into(),
            account_hint: String::new(),
            auth_mode: AuthMode::OpenCodeHome,
            adc_credentials_path: String::new(),
            gcloud_config_dir: empty_oc_dir.path().to_string_lossy().into_owned(),
            gcp_project_id: String::new(),
            secret_label: String::new(),
            verification_status: AuthVerificationStatus::Unverified,
            last_verified_at: None,
            last_error: String::new(),
            quota_buckets: Vec::new(),
            notes: String::new(),
        };
        rt.db.upsert_auth_profile(&host_oc).unwrap();
        rt.db.upsert_auth_profile(&iso_oc).unwrap();
    }

    let results = rt.tokio_rt.block_on(rt.auth.verify_all_profiles());
    assert!(results.len() >= 4);

    if which_binary("codex").is_some() {
        let iso = results
            .iter()
            .find(|p| p.profile_id == "account-codex-empty")
            .unwrap();
        assert_eq!(
            iso.verification_status,
            AuthVerificationStatus::Unverified,
            "codex empty last_error={}",
            iso.last_error
        );
    }
    if which_binary("opencode").is_some() {
        let iso = results
            .iter()
            .find(|p| p.profile_id == "account-oc-empty")
            .unwrap();
        assert_eq!(
            iso.verification_status,
            AuthVerificationStatus::Unverified,
            "opencode empty last_error={}",
            iso.last_error
        );
    }

    rt.shutdown();
}
