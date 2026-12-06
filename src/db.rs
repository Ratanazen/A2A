//! Thread-safe WAL-enabled SQLite persistence for Neo A2A Desktop.

use crate::models::{
    A2AMessage, AgentProfile, AgentRole, AiProvider, ApprovalGate, ApprovalStatus,
    AuditEventRecord, AuthMode, AuthProfile, AuthVerificationStatus, CliMode, EffortLevel,
    MessageType, ProjectRecord, QuotaBucket, SessionBackendType, TaskRecord, TaskStats,
    TaskStatus, WorkInvite, WorkInviteStatus, WorkflowRun, WorkflowStage, XpLedgerEntry,
    build_default_agent_profiles, new_id, now_ts,
};
use crate::redaction::{assert_safe_kv_for_database, redact_text};
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Database {
    pub db_path: PathBuf,
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db_path = path.as_ref().to_path_buf();
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&db_path)
            .with_context(|| format!("Failed to open SQLite DB at {}", db_path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             PRAGMA busy_timeout=5000;",
        )?;

        let db = Self {
            db_path,
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init_schema()?;
        db.seed_defaults()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value_text TEXT NOT NULL,
                updated_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS auth_profiles (
                profile_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                account_hint TEXT NOT NULL DEFAULT '',
                auth_mode TEXT NOT NULL,
                adc_credentials_path TEXT NOT NULL DEFAULT '',
                gcloud_config_dir TEXT NOT NULL DEFAULT '',
                gcp_project_id TEXT NOT NULL DEFAULT '',
                secret_label TEXT NOT NULL DEFAULT '',
                verification_status TEXT NOT NULL DEFAULT 'unverified',
                last_verified_at REAL,
                last_error TEXT NOT NULL DEFAULT '',
                quota_buckets_json TEXT NOT NULL DEFAULT '[]',
                notes TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS agent_profiles (
                agent_id TEXT PRIMARY KEY,
                role TEXT NOT NULL,
                display_name TEXT NOT NULL,
                provider TEXT NOT NULL DEFAULT 'agy',
                cli_binary TEXT NOT NULL DEFAULT '',
                extra_args TEXT NOT NULL DEFAULT '',
                position INTEGER NOT NULL DEFAULT 1,
                is_custom INTEGER NOT NULL DEFAULT 0,
                model TEXT NOT NULL,
                cli_mode TEXT NOT NULL,
                effort TEXT NOT NULL,
                sandbox INTEGER NOT NULL DEFAULT 1,
                auth_profile_id TEXT NOT NULL,
                session_backend TEXT NOT NULL DEFAULT 'subprocess',
                system_instructions TEXT NOT NULL DEFAULT '',
                isolate_worktree INTEGER NOT NULL DEFAULT 1,
                enabled INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS workflow_runs (
                workflow_id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                project_path TEXT NOT NULL,
                shared_instructions TEXT NOT NULL DEFAULT '',
                task_instructions TEXT NOT NULL DEFAULT '',
                approval_mode TEXT NOT NULL DEFAULT 'approval_required',
                current_stage TEXT NOT NULL DEFAULT 'plan',
                status TEXT NOT NULL DEFAULT 'running',
                fix_cycle INTEGER NOT NULL DEFAULT 0,
                max_fix_cycles INTEGER NOT NULL DEFAULT 2,
                final_report TEXT NOT NULL DEFAULT '',
                created_at REAL NOT NULL,
                updated_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tasks (
                task_id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                shared_instructions TEXT NOT NULL DEFAULT '',
                acceptance_criteria TEXT NOT NULL DEFAULT '',
                priority INTEGER NOT NULL DEFAULT 50,
                owner_agent_id TEXT NOT NULL DEFAULT '',
                target_role TEXT NOT NULL DEFAULT 'developer',
                workflow_id TEXT,
                workflow_stage TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'pending',
                require_approval INTEGER NOT NULL DEFAULT 0,
                timeout_seconds INTEGER NOT NULL DEFAULT 180,
                max_retries INTEGER NOT NULL DEFAULT 2,
                retry_count INTEGER NOT NULL DEFAULT 0,
                project_path TEXT NOT NULL DEFAULT '',
                worktree_path TEXT NOT NULL DEFAULT '',
                result_summary TEXT NOT NULL DEFAULT '',
                error_message TEXT NOT NULL DEFAULT '',
                conversation_id TEXT NOT NULL DEFAULT '',
                active_pid INTEGER,
                created_at REAL NOT NULL,
                updated_at REAL NOT NULL,
                started_at REAL,
                completed_at REAL
            );

            CREATE TABLE IF NOT EXISTS task_dependencies (
                task_id TEXT NOT NULL,
                depends_on_task_id TEXT NOT NULL,
                PRIMARY KEY (task_id, depends_on_task_id),
                FOREIGN KEY (task_id) REFERENCES tasks(task_id) ON DELETE CASCADE,
                FOREIGN KEY (depends_on_task_id) REFERENCES tasks(task_id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS a2a_messages (
                message_id TEXT PRIMARY KEY,
                workflow_id TEXT,
                task_id TEXT,
                sender_agent_id TEXT NOT NULL,
                recipient_agent_id TEXT NOT NULL,
                message_type TEXT NOT NULL,
                verdict TEXT NOT NULL DEFAULT 'INFO',
                summary TEXT NOT NULL,
                details TEXT NOT NULL DEFAULT '',
                git_diff_stat TEXT NOT NULL DEFAULT '',
                modified_files_json TEXT NOT NULL DEFAULT '[]',
                evidence_json TEXT NOT NULL DEFAULT '{}',
                created_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS approval_gates (
                gate_id TEXT PRIMARY KEY,
                workflow_id TEXT,
                task_id TEXT,
                gate_type TEXT NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                diff_preview TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'pending',
                requested_at REAL NOT NULL,
                decided_at REAL,
                decision_note TEXT NOT NULL DEFAULT ''
            );

            CREATE TABLE IF NOT EXISTS audit_events (
                event_id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp REAL NOT NULL,
                category TEXT NOT NULL,
                actor TEXT NOT NULL,
                detail TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS projects (
                project_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                path TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL DEFAULT '',
                added_at REAL NOT NULL,
                last_opened_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS work_invites (
                invite_id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                project_path TEXT NOT NULL,
                agent_id TEXT NOT NULL,
                role TEXT NOT NULL,
                scope_note TEXT NOT NULL DEFAULT '',
                isolate_worktree INTEGER NOT NULL DEFAULT 1,
                require_approval INTEGER NOT NULL DEFAULT 1,
                status TEXT NOT NULL DEFAULT 'pending',
                created_at REAL NOT NULL,
                responded_at REAL
            );

            CREATE TABLE IF NOT EXISTS agent_token_totals (
                agent_id TEXT PRIMARY KEY,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                thinking_tokens INTEGER NOT NULL DEFAULT 0,
                total_tokens INTEGER NOT NULL DEFAULT 0,
                completed_tasks INTEGER NOT NULL DEFAULT 0,
                updated_at REAL NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS game_xp_ledger (
                ledger_key TEXT PRIMARY KEY,
                agent_id TEXT NOT NULL DEFAULT '',
                xp_amount INTEGER NOT NULL,
                coins_amount INTEGER NOT NULL DEFAULT 0,
                reason TEXT NOT NULL,
                created_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS game_achievements (
                achievement_id TEXT PRIMARY KEY,
                unlocked_at REAL NOT NULL
            );

            CREATE TABLE IF NOT EXISTS game_upgrades (
                upgrade_id TEXT PRIMARY KEY,
                cost_coins INTEGER NOT NULL DEFAULT 0,
                unlocked_at REAL NOT NULL
            );
            ",
        )?;

        // Safe forward migration for existing SQLite databases created before multi-provider/position support
        let mut cols = HashSet::new();
        {
            let mut stmt = conn.prepare("PRAGMA table_info(agent_profiles)")?;
            let names: Vec<String> = stmt
                .query_map([], |r| r.get(1))?
                .filter_map(|r| r.ok())
                .collect();
            cols.extend(names);
        }
        for (col, ddl) in [
            ("provider", "ALTER TABLE agent_profiles ADD COLUMN provider TEXT NOT NULL DEFAULT 'agy'"),
            ("cli_binary", "ALTER TABLE agent_profiles ADD COLUMN cli_binary TEXT NOT NULL DEFAULT ''"),
            ("extra_args", "ALTER TABLE agent_profiles ADD COLUMN extra_args TEXT NOT NULL DEFAULT ''"),
            ("position", "ALTER TABLE agent_profiles ADD COLUMN position INTEGER NOT NULL DEFAULT 1"),
            ("is_custom", "ALTER TABLE agent_profiles ADD COLUMN is_custom INTEGER NOT NULL DEFAULT 0"),
        ] {
            if !cols.contains(col) {
                conn.execute(ddl, [])?;
            }
        }
        // Ensure existing game_xp_ledger tables have coins_amount column
        let has_coins: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(game_xp_ledger)")?;
            stmt.query_map([], |r| r.get::<_, String>(1))?
                .filter_map(|r| r.ok())
                .any(|c| c == "coins_amount")
        };
        if !has_coins {
            conn.execute(
                "ALTER TABLE game_xp_ledger ADD COLUMN coins_amount INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        // Ensure existing core agents without distinct positions get 1..4
        let _ = conn.execute(
            "UPDATE agent_profiles SET position = CASE agent_id
                WHEN 'architect' THEN 1
                WHEN 'developer' THEN 2
                WHEN 'tester' THEN 3
                WHEN 'reviewer' THEN 4
                ELSE position END
             WHERE agent_id IN ('architect', 'developer', 'tester', 'reviewer') AND position = 1 AND agent_id != 'architect'",
            [],
        );
        Ok(())
    }

    fn seed_defaults(&self) -> Result<()> {
        let auth_count: i64 = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM auth_profiles", [], |r| r.get(0))?
        };
        if auth_count == 0 {
            let cfg_base = dirs::config_dir()
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("neo-a2a-desktop")
                .join("gcloud");

            let defaults = vec![
                AuthProfile {
                    profile_id: "account-a".into(),
                    name: "Account A".into(),
                    account_hint: "Gmail 1 • OS Keyring".into(),
                    auth_mode: AuthMode::OsKeyring,
                    adc_credentials_path: String::new(),
                    gcloud_config_dir: String::new(),
                    gcp_project_id: String::new(),
                    secret_label: String::new(),
                    verification_status: AuthVerificationStatus::Unverified,
                    last_verified_at: None,
                    last_error: String::new(),
                    quota_buckets: Vec::new(),
                    notes: "Agent 1 – Primary desktop OS Keyring OAuth login (`agy` v1.5.22 shares one consumer keyring login per Linux user).".into(),
                },
                AuthProfile {
                    profile_id: "account-b".into(),
                    name: "Account B".into(),
                    account_hint: "Gmail 2 • Agent 2".into(),
                    auth_mode: AuthMode::Adc,
                    adc_credentials_path: String::new(),
                    gcloud_config_dir: cfg_base.join("account-b").to_string_lossy().into_owned(),
                    gcp_project_id: String::new(),
                    secret_label: String::new(),
                    verification_status: AuthVerificationStatus::Unverified,
                    last_verified_at: None,
                    last_error: String::new(),
                    quota_buckets: Vec::new(),
                    notes: "Agent 2 – Isolated Gmail/ADC profile (`AGY_ADC_AUTH=true` + dedicated `CLOUDSDK_CONFIG` or external ADC JSON).".into(),
                },
                AuthProfile {
                    profile_id: "account-c".into(),
                    name: "Account C".into(),
                    account_hint: "Gmail 3 • Agent 3".into(),
                    auth_mode: AuthMode::Adc,
                    adc_credentials_path: String::new(),
                    gcloud_config_dir: cfg_base.join("account-c").to_string_lossy().into_owned(),
                    gcp_project_id: String::new(),
                    secret_label: String::new(),
                    verification_status: AuthVerificationStatus::Unverified,
                    last_verified_at: None,
                    last_error: String::new(),
                    quota_buckets: Vec::new(),
                    notes: "Agent 3 – Isolated Gmail/ADC profile (`AGY_ADC_AUTH=true` + dedicated `CLOUDSDK_CONFIG` or external ADC JSON).".into(),
                },
                AuthProfile {
                    profile_id: "account-d".into(),
                    name: "Account D".into(),
                    account_hint: "Gmail 4 • Agent 4".into(),
                    auth_mode: AuthMode::Adc,
                    adc_credentials_path: String::new(),
                    gcloud_config_dir: cfg_base.join("account-d").to_string_lossy().into_owned(),
                    gcp_project_id: String::new(),
                    secret_label: String::new(),
                    verification_status: AuthVerificationStatus::Unverified,
                    last_verified_at: None,
                    last_error: String::new(),
                    quota_buckets: Vec::new(),
                    notes: "Agent 4 – Isolated Gmail/ADC profile (`AGY_ADC_AUTH=true` + dedicated `CLOUDSDK_CONFIG` or external ADC JSON).".into(),
                },
            ];
            for p in defaults {
                self.upsert_auth_profile(&p)?;
            }
        }

        let agent_count: i64 = {
            let conn = self.conn.lock().unwrap();
            conn.query_row("SELECT COUNT(*) FROM agent_profiles", [], |r| r.get(0))?
        };
        if agent_count == 0 {
            for p in build_default_agent_profiles("gemini-4-hydrogen-medium") {
                self.upsert_agent_profile(&p)?;
            }
        }

        let cwd = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .to_string_lossy()
            .into_owned();
        let is_memory_db = self.db_path.as_os_str() == ":memory:"
            || self.db_path.to_string_lossy().starts_with("file::memory:");
        let wt_root = if is_memory_db {
            std::env::temp_dir()
                .join("neo-a2a-desktop")
                .join("worktrees")
        } else {
            self.db_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.join("worktrees"))
                .unwrap_or_else(|| {
                    dirs::data_local_dir()
                        .unwrap_or_else(|| PathBuf::from("/tmp"))
                        .join("neo-a2a-desktop")
                        .join("worktrees")
                })
        }
        .to_string_lossy()
        .into_owned();

        let seed_settings = [
            ("cli_binary", "agy"),
            ("default_timeout_seconds", "180"),
            ("default_max_retries", "2"),
            ("max_fix_cycles", "2"),
            ("session_backend", "subprocess"),
            ("approval_mode", "approval_required"),
            ("color_scheme", "dark"),
            ("project_path", &cwd),
            ("worktree_root", &wt_root),
        ];
        for (k, v) in seed_settings {
            if self.get_setting(k).is_none() {
                self.set_setting(k, v)?;
            }
        }

        // Seed initial workspace into projects list if empty
        if self.list_projects().is_empty() {
            let active_path = self.get_setting_or("project_path", &cwd);
            let name = Path::new(&active_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Default Project")
                .to_string();
            let now = now_ts();
            let _ = self.upsert_project(&ProjectRecord {
                project_id: new_id("PRJ"),
                name,
                path: active_path,
                description: "Initial workspace project".into(),
                added_at: now,
                last_opened_at: now,
            });
        }

        // One-time migration for existing databases so Agents 1–4 map 1-to-1 to Accounts A–D
        if self.get_setting("migrated_1to1_agent_accounts_v1").is_none() {
            {
                let conn = self.conn.lock().unwrap();
                let all_a: bool = conn
                    .query_row(
                        "SELECT COUNT(*) = 3 FROM agent_profiles WHERE agent_id IN ('developer','tester','reviewer') AND auth_profile_id = 'account-a'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap_or(false);
                if all_a {
                    let _ = conn.execute("UPDATE agent_profiles SET auth_profile_id = 'account-b' WHERE agent_id = 'developer'", []);
                    let _ = conn.execute("UPDATE agent_profiles SET auth_profile_id = 'account-c' WHERE agent_id = 'tester'", []);
                    let _ = conn.execute("UPDATE agent_profiles SET auth_profile_id = 'account-d' WHERE agent_id = 'reviewer'", []);
                    let _ = conn.execute("UPDATE auth_profiles SET account_hint = 'Gmail 1 • OS Keyring' WHERE profile_id = 'account-a' AND account_hint = 'OS Keyring Session'", []);
                    let _ = conn.execute("UPDATE auth_profiles SET account_hint = 'Gmail 2 • Agent 2' WHERE profile_id = 'account-b' AND account_hint LIKE 'Isolated Gmail%'", []);
                    let _ = conn.execute("UPDATE auth_profiles SET account_hint = 'Gmail 3 • Agent 3' WHERE profile_id = 'account-c' AND account_hint LIKE 'Isolated Gmail%'", []);
                    let _ = conn.execute("UPDATE auth_profiles SET account_hint = 'Gmail 4 • Agent 4' WHERE profile_id = 'account-d' AND account_hint LIKE 'Isolated Gmail%'", []);
                }
            }
            let _ = self.set_setting("migrated_1to1_agent_accounts_v1", "1");
        }

        // One-time migration for non-Pro Gmail accounts: move legacy Pro-only / conflicting agy
        // models onto fast non-Pro Flash/Hydrogen tier (`gemini-4-hydrogen-medium`, effort=medium)
        // and seed `gemini-3.8-flash` for Gemini CLI agents without an explicit model.
        if self.get_setting("migrated_nonpro_flash_models_v1").is_none() {
            {
                let conn = self.conn.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE agent_profiles
                     SET model = 'gemini-4-hydrogen-medium', effort = 'medium'
                     WHERE provider = 'agy'
                       AND (
                         model LIKE 'gemini-4-carbon%'
                         OR model LIKE 'gemini-4-neon%'
                         OR model = 'gemini-pro-orchestrator'
                         OR model = 'gemini-3.8-flash'
                         OR agent_id IN ('architect', 'developer', 'tester', 'reviewer')
                       )",
                    [],
                );
                let _ = conn.execute(
                    "UPDATE agent_profiles
                     SET model = 'gemini-3.8-flash', effort = 'medium'
                     WHERE provider = 'gemini' AND TRIM(model) = ''",
                    [],
                );
            }
            let _ = self.set_setting("migrated_nonpro_flash_models_v1", "1");
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Settings & Audit
    // ------------------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT value_text FROM app_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn get_setting_or(&self, key: &str, default: &str) -> String {
        self.get_setting(key).unwrap_or_else(|| default.to_string())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        assert_safe_kv_for_database(key, value)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO app_settings (key, value_text, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_text = excluded.value_text, updated_at = excluded.updated_at",
            params![key, value, now_ts()],
        )?;
        Ok(())
    }

    pub fn is_auto_permission(&self) -> bool {
        self.get_setting_or("auto_permission", "0") == "1"
            || self.get_setting_or("approval_mode", "approval_required") == "auto"
    }

    pub fn set_auto_permission(&self, enabled: bool) -> Result<()> {
        self.set_setting("auto_permission", if enabled { "1" } else { "0" })?;
        self.set_setting(
            "approval_mode",
            if enabled { "auto" } else { "approval_required" },
        )?;
        self.record_audit(
            "permission",
            "user",
            if enabled {
                "Enabled Auto Permission mode (auto-approve task gates and pass CLI auto-permission flags)."
            } else {
                "Disabled Auto Permission mode (manual approval gates restored)."
            },
        );
        Ok(())
    }

    pub fn token_reserve_percent(&self) -> f64 {
        self.get_setting_or("token_reserve_percent", "5.0")
            .parse::<f64>()
            .unwrap_or(5.0)
            .clamp(0.0, 90.0)
    }

    pub fn token_recovery_percent(&self) -> f64 {
        let reserve = self.token_reserve_percent();
        self.get_setting_or("token_recovery_percent", "10.0")
            .parse::<f64>()
            .unwrap_or(10.0)
            .max(reserve)
            .clamp(1.0, 100.0)
    }

    pub fn set_token_quota_thresholds(&self, reserve_pct: f64, recovery_pct: f64) -> Result<()> {
        let res = reserve_pct.clamp(0.0, 90.0);
        let rec = recovery_pct.max(res).clamp(1.0, 100.0);
        self.set_setting("token_reserve_percent", &format!("{res:.1}"))?;
        self.set_setting("token_recovery_percent", &format!("{rec:.1}"))?;
        Ok(())
    }

    pub fn get_guarded_profiles(&self) -> Vec<String> {
        let raw = self.get_setting_or("quota_guarded_profiles", "[]");
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn set_guarded_profiles(&self, ids: &[String]) -> Result<()> {
        let json = serde_json::to_string(ids)?;
        self.set_setting("quota_guarded_profiles", &json)
    }

    /// Resolve pending `task_execution` approval gates and unblock their `awaiting_approval` tasks.
    pub fn auto_approve_pending_gates(&self) -> usize {
        let pending = self.list_approval_gates(true);
        let mut count = 0usize;
        for g in pending {
            if g.gate_type == "task_execution"
                && self
                    .resolve_approval_gate(
                        &g.gate_id,
                        true,
                        "Auto-approved by Auto Permission mode",
                    )
                    .ok()
                    .flatten()
                    .is_some()
            {
                count += 1;
            }
        }
        // Also ensure any orphan awaiting_approval task becomes ready when Auto Permission runs
        let now = now_ts();
        if let Ok(conn) = self.conn.lock()
            && let Ok(n) = conn.execute(
                "UPDATE tasks SET status = 'ready', require_approval = 0, updated_at = ?1 WHERE status = 'awaiting_approval'",
                params![now],
            )
        {
            count = count.max(n);
        }
        count
    }

    pub fn record_audit(&self, category: &str, actor: &str, detail: &str) {
        let safe = redact_text(detail);
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO audit_events (timestamp, category, actor, detail) VALUES (?1, ?2, ?3, ?4)",
                params![now_ts(), category, actor, safe],
            );
        }
    }

    pub fn list_audit_events(
        &self,
        actor_filter: Option<&str>,
        limit: usize,
    ) -> Vec<AuditEventRecord> {
        let conn = self.conn.lock().unwrap();
        let lim = limit.max(1) as i64;
        if let Some(actor) = actor_filter.filter(|a| !a.trim().is_empty()) {
            let mut stmt = conn
                .prepare(
                    "SELECT event_id, timestamp, category, actor, detail
                     FROM audit_events
                     WHERE actor = ?1 OR detail LIKE ?2
                     ORDER BY event_id DESC LIMIT ?3",
                )
                .unwrap();
            let like_pat = format!("%{actor}%");
            stmt.query_map(params![actor, like_pat, lim], |r| {
                Ok(AuditEventRecord {
                    event_id: r.get(0)?,
                    timestamp: r.get(1)?,
                    category: r.get(2)?,
                    actor: r.get(3)?,
                    detail: r.get(4)?,
                })
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT event_id, timestamp, category, actor, detail
                     FROM audit_events
                     ORDER BY event_id DESC LIMIT ?1",
                )
                .unwrap();
            stmt.query_map(params![lim], |r| {
                Ok(AuditEventRecord {
                    event_id: r.get(0)?,
                    timestamp: r.get(1)?,
                    category: r.get(2)?,
                    actor: r.get(3)?,
                    detail: r.get(4)?,
                })
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
        }
    }

    // ------------------------------------------------------------------
    // Auth Profiles (Zero Credentials Permitted)
    // ------------------------------------------------------------------

    pub fn upsert_auth_profile(&self, p: &AuthProfile) -> Result<()> {
        assert_safe_kv_for_database("profile_id", &p.profile_id)?;
        assert_safe_kv_for_database("name", &p.name)?;
        assert_safe_kv_for_database("account_hint", &p.account_hint)?;
        assert_safe_kv_for_database("adc_credentials_path", &p.adc_credentials_path)?;
        assert_safe_kv_for_database("gcloud_config_dir", &p.gcloud_config_dir)?;
        assert_safe_kv_for_database("gcp_project_id", &p.gcp_project_id)?;
        assert_safe_kv_for_database("secret_label", &p.secret_label)?;
        assert_safe_kv_for_database("notes", &p.notes)?;

        let buckets_json = serde_json::to_string(&p.quota_buckets)?;
        let safe_err = redact_text(&p.last_error);
        let safe_notes = redact_text(&p.notes);

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO auth_profiles (
                profile_id, name, account_hint, auth_mode, adc_credentials_path, gcloud_config_dir,
                gcp_project_id, secret_label, verification_status, last_verified_at,
                last_error, quota_buckets_json, notes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(profile_id) DO UPDATE SET
                name = excluded.name,
                account_hint = excluded.account_hint,
                auth_mode = excluded.auth_mode,
                adc_credentials_path = excluded.adc_credentials_path,
                gcloud_config_dir = excluded.gcloud_config_dir,
                gcp_project_id = excluded.gcp_project_id,
                secret_label = excluded.secret_label,
                verification_status = excluded.verification_status,
                last_verified_at = excluded.last_verified_at,
                last_error = excluded.last_error,
                quota_buckets_json = excluded.quota_buckets_json,
                notes = excluded.notes",
            params![
                p.profile_id,
                p.name,
                p.account_hint,
                p.auth_mode.as_str(),
                p.adc_credentials_path,
                p.gcloud_config_dir,
                p.gcp_project_id,
                p.secret_label,
                p.verification_status.as_str(),
                p.last_verified_at,
                safe_err,
                buckets_json,
                safe_notes,
            ],
        )?;
        Ok(())
    }

    fn row_to_auth_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuthProfile> {
        let buckets_str: String = row.get("quota_buckets_json")?;
        let buckets: Vec<QuotaBucket> = serde_json::from_str(&buckets_str).unwrap_or_default();
        let mode_str: String = row.get("auth_mode")?;
        let status_str: String = row.get("verification_status")?;
        Ok(AuthProfile {
            profile_id: row.get("profile_id")?,
            name: row.get("name")?,
            account_hint: row.get("account_hint")?,
            auth_mode: AuthMode::from_str(&mode_str),
            adc_credentials_path: row.get("adc_credentials_path")?,
            gcloud_config_dir: row.get("gcloud_config_dir")?,
            gcp_project_id: row.get("gcp_project_id")?,
            secret_label: row.get("secret_label")?,
            verification_status: AuthVerificationStatus::from_str(&status_str),
            last_verified_at: row.get("last_verified_at")?,
            last_error: row.get("last_error")?,
            quota_buckets: buckets,
            notes: row.get("notes")?,
        })
    }

    pub fn get_auth_profile(&self, profile_id: &str) -> Option<AuthProfile> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM auth_profiles WHERE profile_id = ?1",
            params![profile_id],
            Self::row_to_auth_profile,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_auth_profiles(&self) -> Vec<AuthProfile> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM auth_profiles ORDER BY profile_id ASC")
            .unwrap();
        stmt.query_map([], Self::row_to_auth_profile)
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
    }

    pub fn delete_auth_profile(&self, profile_id: &str) -> Result<bool> {
        if matches!(
            profile_id,
            "account-a" | "account-b" | "account-c" | "account-d"
        ) {
            bail!("Core slots Account A–D cannot be deleted; use Disconnect Account instead.");
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE agent_profiles SET auth_profile_id = 'account-a' WHERE auth_profile_id = ?1",
            params![profile_id],
        )?;
        let n = conn.execute(
            "DELETE FROM auth_profiles WHERE profile_id = ?1",
            params![profile_id],
        )?;
        Ok(n > 0)
    }

    // ------------------------------------------------------------------
    // Agent Profiles
    // ------------------------------------------------------------------

    pub fn upsert_agent_profile(&self, p: &AgentProfile) -> Result<()> {
        assert_safe_kv_for_database("system_instructions", &p.system_instructions)?;
        assert_safe_kv_for_database("extra_args", &p.extra_args)?;
        assert_safe_kv_for_database("cli_binary", &p.cli_binary)?;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO agent_profiles (
                agent_id, role, display_name, provider, cli_binary, extra_args, position, is_custom,
                model, cli_mode, effort, sandbox, auth_profile_id, session_backend,
                system_instructions, isolate_worktree, enabled
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(agent_id) DO UPDATE SET
                role = excluded.role,
                display_name = excluded.display_name,
                provider = excluded.provider,
                cli_binary = excluded.cli_binary,
                extra_args = excluded.extra_args,
                position = excluded.position,
                is_custom = excluded.is_custom,
                model = excluded.model,
                cli_mode = excluded.cli_mode,
                effort = excluded.effort,
                sandbox = excluded.sandbox,
                auth_profile_id = excluded.auth_profile_id,
                session_backend = excluded.session_backend,
                system_instructions = excluded.system_instructions,
                isolate_worktree = excluded.isolate_worktree,
                enabled = excluded.enabled",
            params![
                p.agent_id,
                p.role.as_str(),
                p.display_name,
                p.provider.as_str(),
                p.cli_binary,
                p.extra_args,
                p.position as i64,
                i32::from(p.is_custom),
                p.model,
                p.cli_mode.as_str(),
                p.effort.as_str(),
                i32::from(p.sandbox),
                p.auth_profile_id,
                p.session_backend.as_str(),
                p.system_instructions,
                i32::from(p.isolate_worktree),
                i32::from(p.enabled),
            ],
        )?;
        Ok(())
    }

    /// Switch all `agy` Gmail agents to Non-Pro Flash/Hydrogen Medium (with matching effort)
    /// and any `gemini` CLI agents to `gemini-3.8-flash`.
    pub fn apply_nonpro_flash_model_preset(&self) -> Result<usize> {
        let agents = self.list_agent_profiles();
        let mut updated = 0usize;
        for mut ag in agents {
            let target = match ag.provider {
                AiProvider::Agy => Some(("gemini-4-hydrogen-medium", EffortLevel::Medium)),
                AiProvider::Gemini => Some(("gemini-3.8-flash", EffortLevel::Medium)),
                _ => None,
            };
            if let Some((m, eff)) = target
                && (ag.model != m || ag.effort != eff)
            {
                ag.model = m.to_string();
                ag.effort = eff;
                self.upsert_agent_profile(&ag)?;
                updated += 1;
            }
        }
        let _ = self.checkpoint_and_sync_db();
        Ok(updated)
    }

    fn row_to_agent_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentProfile> {
        let role_s: String = row.get("role")?;
        let prov_s: String = row.get("provider")?;
        let mode_s: String = row.get("cli_mode")?;
        let eff_s: String = row.get("effort")?;
        let back_s: String = row.get("session_backend")?;
        Ok(AgentProfile {
            agent_id: row.get("agent_id")?,
            role: AgentRole::from_str(&role_s),
            display_name: row.get("display_name")?,
            provider: AiProvider::from_str(&prov_s),
            cli_binary: row.get("cli_binary")?,
            extra_args: row.get("extra_args")?,
            position: row.get::<_, i64>("position")?.max(1) as u32,
            is_custom: row.get::<_, i32>("is_custom")? != 0,
            model: row.get("model")?,
            cli_mode: CliMode::from_str(&mode_s),
            effort: EffortLevel::from_str(&eff_s),
            sandbox: row.get::<_, i32>("sandbox")? != 0,
            auth_profile_id: row.get("auth_profile_id")?,
            session_backend: SessionBackendType::from_str(&back_s),
            system_instructions: row.get("system_instructions")?,
            isolate_worktree: row.get::<_, i32>("isolate_worktree")? != 0,
            enabled: row.get::<_, i32>("enabled")? != 0,
        })
    }

    pub fn get_agent_profile(&self, agent_id: &str) -> Option<AgentProfile> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM agent_profiles WHERE agent_id = ?1",
            params![agent_id],
            Self::row_to_agent_profile,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_agent_profiles(&self) -> Vec<AgentProfile> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT * FROM agent_profiles").unwrap();
        let mut items: Vec<AgentProfile> = stmt
            .query_map([], Self::row_to_agent_profile)
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        items.sort_by_key(|p| (p.position, p.role.index_number(), p.agent_id.clone()));
        items
    }

    pub fn insert_agent_at_position(&self, mut profile: AgentProfile, desired_pos: u32) -> Result<AgentProfile> {
        let existing = self.list_agent_profiles();
        let mut ordered: Vec<AgentProfile> = existing
            .into_iter()
            .filter(|a| a.agent_id != profile.agent_id)
            .collect();
        let insert_idx = (desired_pos.saturating_sub(1) as usize).min(ordered.len());
        ordered.insert(insert_idx, profile.clone());
        for (i, mut item) in ordered.into_iter().enumerate() {
            item.position = (i + 1) as u32;
            if item.agent_id == profile.agent_id {
                profile.position = item.position;
            }
            self.upsert_agent_profile(&item)?;
        }
        Ok(self.get_agent_profile(&profile.agent_id).unwrap_or(profile))
    }

    pub fn move_agent_position(&self, agent_id: &str, new_position: u32) -> Result<Vec<AgentProfile>> {
        let mut list = self.list_agent_profiles();
        let Some(cur_idx) = list.iter().position(|a| a.agent_id == agent_id) else {
            bail!("Unknown agent '{agent_id}'");
        };
        let target = (new_position.saturating_sub(1) as usize).min(list.len().saturating_sub(1));
        let item = list.remove(cur_idx);
        list.insert(target, item);
        for (i, mut p) in list.into_iter().enumerate() {
            p.position = (i + 1) as u32;
            self.upsert_agent_profile(&p)?;
        }
        Ok(self.list_agent_profiles())
    }

    pub fn delete_agent_profile(&self, agent_id: &str) -> Result<bool> {
        let Some(prof) = self.get_agent_profile(agent_id) else {
            return Ok(false);
        };
        if !prof.is_custom {
            bail!("Core agents 1–4 cannot be deleted; disable or reconfigure them instead.");
        }
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE tasks SET owner_agent_id = '' WHERE owner_agent_id = ?1",
                params![agent_id],
            )?;
            conn.execute(
                "DELETE FROM work_invites WHERE agent_id = ?1",
                params![agent_id],
            )?;
            conn.execute(
                "DELETE FROM agent_profiles WHERE agent_id = ?1",
                params![agent_id],
            )?;
        }
        for (i, mut p) in self.list_agent_profiles().into_iter().enumerate() {
            p.position = (i + 1) as u32;
            self.upsert_agent_profile(&p)?;
        }
        Ok(true)
    }

    // ------------------------------------------------------------------
    // Tasks & DAG Dependencies
    // ------------------------------------------------------------------

    fn detect_cycle_locked(conn: &Connection, task_id: &str, new_deps: &[String]) -> Result<bool> {
        let mut visited = HashSet::new();
        let mut stack: Vec<String> = new_deps.to_vec();
        while let Some(curr) = stack.pop() {
            if curr == task_id {
                return Ok(true);
            }
            if !visited.insert(curr.clone()) {
                continue;
            }
            let mut stmt =
                conn.prepare("SELECT depends_on_task_id FROM task_dependencies WHERE task_id = ?1")?;
            let upstream: Vec<String> = stmt
                .query_map(params![curr], |r| r.get(0))?
                .filter_map(|r| r.ok())
                .collect();
            stack.extend(upstream);
        }
        Ok(false)
    }

    pub fn create_task(&self, mut task: TaskRecord) -> Result<TaskRecord> {
        let mut conn = self.conn.lock().unwrap();
        for dep_id in &task.dependencies {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT task_id FROM tasks WHERE task_id = ?1",
                    params![dep_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                bail!("Dependency task '{dep_id}' does not exist.");
            }
        }
        if Self::detect_cycle_locked(&conn, &task.task_id, &task.dependencies)? {
            bail!(
                "Dependency cycle detected when adding task '{}' -> {:?}.",
                task.task_id,
                task.dependencies
            );
        }

        let now = now_ts();
        if task.created_at <= 0.0 {
            task.created_at = now;
        }
        task.updated_at = now;

        // Compute initial readiness
        let mut unmet = false;
        for dep_id in &task.dependencies {
            let st: String = conn.query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                params![dep_id],
                |r| r.get(0),
            )?;
            if TaskStatus::from_str(&st) != TaskStatus::Completed {
                unmet = true;
                break;
            }
        }
        task.status = if unmet {
            TaskStatus::Blocked
        } else if task.require_approval {
            TaskStatus::AwaitingApproval
        } else {
            TaskStatus::Ready
        };

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO tasks (
                task_id, title, description, shared_instructions, acceptance_criteria,
                priority, owner_agent_id, target_role, workflow_id, workflow_stage,
                status, require_approval, timeout_seconds, max_retries, retry_count,
                project_path, worktree_path, result_summary, error_message,
                conversation_id, created_at, updated_at, started_at, completed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
            params![
                task.task_id,
                redact_text(&task.title),
                redact_text(&task.description),
                redact_text(&task.shared_instructions),
                redact_text(&task.acceptance_criteria),
                task.priority,
                task.owner_agent_id,
                task.target_role.as_str(),
                task.workflow_id,
                task.workflow_stage,
                task.status.as_str(),
                i32::from(task.require_approval),
                task.timeout_seconds as i64,
                task.max_retries as i64,
                task.retry_count as i64,
                task.project_path,
                task.worktree_path,
                redact_text(&task.result_summary),
                redact_text(&task.error_message),
                task.conversation_id,
                task.created_at,
                task.updated_at,
                task.started_at,
                task.completed_at,
            ],
        )?;
        for dep_id in &task.dependencies {
            tx.execute(
                "INSERT INTO task_dependencies (task_id, depends_on_task_id) VALUES (?1, ?2)",
                params![task.task_id, dep_id],
            )?;
        }
        if task.status == TaskStatus::AwaitingApproval {
            let gate = ApprovalGate {
                gate_id: new_id("GATE"),
                workflow_id: task.workflow_id.clone(),
                task_id: Some(task.task_id.clone()),
                gate_type: "task_execution".into(),
                title: format!("Approve Task: {}", task.title),
                description: format!(
                    "Agent '{}' requests human approval to execute:\n{}",
                    if task.owner_agent_id.is_empty() {
                        task.target_role.as_str()
                    } else {
                        &task.owner_agent_id
                    },
                    task.description
                ),
                diff_preview: String::new(),
                status: ApprovalStatus::Pending,
                requested_at: now,
                decided_at: None,
                decision_note: String::new(),
            };
            Self::insert_gate_tx(&tx, &gate)?;
        }
        tx.commit()?;
        drop(conn);
        self.get_task(&task.task_id)
            .context("Created task missing after commit")
    }

    pub fn add_dependency(&self, task_id: &str, depends_on_task_id: &str) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        if Self::detect_cycle_locked(&conn, task_id, &[depends_on_task_id.to_string()])? {
            bail!("Dependency cycle detected: {task_id} -> {depends_on_task_id}");
        }
        conn.execute(
            "INSERT OR IGNORE INTO task_dependencies (task_id, depends_on_task_id) VALUES (?1, ?2)",
            params![task_id, depends_on_task_id],
        )?;
        let dep_status: Option<String> = conn
            .query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                params![depends_on_task_id],
                |r| r.get(0),
            )
            .optional()?;
        if dep_status.as_deref() != Some("completed") {
            conn.execute(
                "UPDATE tasks SET status = 'blocked', updated_at = ?1 WHERE task_id = ?2 AND status IN ('ready', 'pending')",
                params![now_ts(), task_id],
            )?;
        }
        Ok(())
    }

    fn load_task_deps(conn: &Connection, task_id: &str) -> Vec<String> {
        let Ok(mut stmt) = conn.prepare(
            "SELECT depends_on_task_id FROM task_dependencies WHERE task_id = ?1 ORDER BY rowid ASC",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![task_id], |r| r.get(0))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|r| r.ok())
            .collect()
    }

    fn row_to_task_partial(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRecord> {
        let role_s: String = row.get("target_role")?;
        let status_s: String = row.get("status")?;
        Ok(TaskRecord {
            task_id: row.get("task_id")?,
            title: row.get("title")?,
            description: row.get("description")?,
            shared_instructions: row.get("shared_instructions")?,
            acceptance_criteria: row.get("acceptance_criteria")?,
            priority: row.get("priority")?,
            owner_agent_id: row.get("owner_agent_id")?,
            target_role: AgentRole::from_str(&role_s),
            workflow_id: row.get("workflow_id")?,
            workflow_stage: row.get("workflow_stage")?,
            status: TaskStatus::from_str(&status_s),
            require_approval: row.get::<_, i32>("require_approval")? != 0,
            timeout_seconds: row.get::<_, i64>("timeout_seconds")? as u64,
            max_retries: row.get::<_, i64>("max_retries")? as u32,
            retry_count: row.get::<_, i64>("retry_count")? as u32,
            dependencies: Vec::new(),
            project_path: row.get("project_path")?,
            worktree_path: row.get("worktree_path")?,
            result_summary: row.get("result_summary")?,
            error_message: row.get("error_message")?,
            conversation_id: row.get("conversation_id")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            started_at: row.get("started_at")?,
            completed_at: row.get("completed_at")?,
        })
    }

    pub fn get_task(&self, task_id: &str) -> Option<TaskRecord> {
        let conn = self.conn.lock().unwrap();
        let mut t = conn
            .query_row(
                "SELECT * FROM tasks WHERE task_id = ?1",
                params![task_id],
                Self::row_to_task_partial,
            )
            .optional()
            .ok()??;
        t.dependencies = Self::load_task_deps(&conn, &t.task_id);
        Some(t)
    }

    pub fn list_tasks(
        &self,
        status: Option<TaskStatus>,
        owner_agent_id: Option<&str>,
        workflow_id: Option<&str>,
    ) -> Vec<TaskRecord> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM tasks ORDER BY priority DESC, created_at ASC")
            .unwrap();
        let mut out: Vec<TaskRecord> = stmt
            .query_map([], Self::row_to_task_partial)
            .unwrap()
            .filter_map(|r| r.ok())
            .filter(|t| status.map(|s| t.status == s).unwrap_or(true))
            .filter(|t| {
                owner_agent_id
                    .filter(|o| !o.is_empty() && *o != "all")
                    .map(|o| t.owner_agent_id == o)
                    .unwrap_or(true)
            })
            .filter(|t| {
                workflow_id
                    .filter(|w| !w.is_empty())
                    .map(|w| t.workflow_id.as_deref() == Some(w))
                    .unwrap_or(true)
            })
            .collect();
        for t in &mut out {
            t.dependencies = Self::load_task_deps(&conn, &t.task_id);
        }
        out
    }

    pub fn claim_next_ready_task(&self, agent_id: &str, role: AgentRole) -> Option<TaskRecord> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().ok()?;
        let task_id: Option<String> = tx
            .query_row(
                "SELECT task_id FROM tasks
                 WHERE status = 'ready'
                   AND (owner_agent_id = ?1 OR (owner_agent_id = '' AND target_role = ?2))
                 ORDER BY priority DESC, created_at ASC
                 LIMIT 1",
                params![agent_id, role.as_str()],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();

        let Some(tid) = task_id else {
            let _ = tx.commit();
            return None;
        };
        let now = now_ts();
        tx.execute(
            "UPDATE tasks
             SET status = 'running', owner_agent_id = ?1, started_at = COALESCE(started_at, ?2), updated_at = ?2
             WHERE task_id = ?3",
            params![agent_id, now, tid],
        )
        .ok()?;
        tx.commit().ok()?;
        drop(conn);
        self.get_task(&tid)
    }

    pub fn bind_task_pid(&self, task_id: &str, pid: Option<u32>, worktree_path: &str) {
        if let Ok(conn) = self.conn.lock() {
            let pid_i64 = pid.map(i64::from);
            let _ = conn.execute(
                "UPDATE tasks
                 SET active_pid = ?1,
                     worktree_path = CASE WHEN ?2 != '' THEN ?2 ELSE worktree_path END,
                     updated_at = ?3
                 WHERE task_id = ?4",
                params![pid_i64, worktree_path, now_ts(), task_id],
            );
        }
    }

    pub fn reassign_task(
        &self,
        task_id: &str,
        owner_agent_id: &str,
        target_role: AgentRole,
        priority: i64,
    ) -> Option<TaskRecord> {
        {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute(
                "UPDATE tasks
                 SET owner_agent_id = ?1, target_role = ?2, priority = ?3, updated_at = ?4
                 WHERE task_id = ?5 AND status IN ('pending', 'blocked', 'ready', 'awaiting_approval')",
                params![owner_agent_id, target_role.as_str(), priority, now_ts(), task_id],
            );
        }
        self.get_task(task_id)
    }

    pub fn complete_task(
        &self,
        task_id: &str,
        result_summary: &str,
        conversation_id: &str,
    ) -> Result<Vec<String>> {
        let mut unlocked = Vec::new();
        let now = now_ts();
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute(
            "UPDATE tasks
             SET status = 'completed',
                 result_summary = ?1,
                 conversation_id = CASE WHEN ?2 != '' THEN ?2 ELSE conversation_id END,
                 active_pid = NULL,
                 completed_at = ?3,
                 updated_at = ?3,
                 error_message = ''
             WHERE task_id = ?4",
            params![redact_text(result_summary), conversation_id, now, task_id],
        )?;

        let dependents: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT task_id FROM task_dependencies WHERE depends_on_task_id = ?1")?;
            stmt.query_map(params![task_id], |r| r.get(0))?
                .filter_map(|r| r.ok())
                .collect()
        };

        type ChildTaskInfoRow = (String, i32, String, String, String, String, Option<String>);
        for child_id in dependents {
            let child_info: Option<ChildTaskInfoRow> = tx
                .query_row(
                    "SELECT status, require_approval, title, description, owner_agent_id, target_role, workflow_id
                     FROM tasks WHERE task_id = ?1",
                    params![child_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                        ))
                    },
                )
                .optional()?;

            let Some((st, req_appr, title, desc, owner, role_s, wf_id)) = child_info else {
                continue;
            };
            if st != "blocked" {
                continue;
            }
            let unmet_cnt: i64 = tx.query_row(
                "SELECT COUNT(*)
                 FROM task_dependencies d
                 JOIN tasks t ON t.task_id = d.depends_on_task_id
                 WHERE d.task_id = ?1 AND t.status != 'completed'",
                params![child_id],
                |r| r.get(0),
            )?;
            if unmet_cnt == 0 {
                let next_status = if req_appr != 0 {
                    let gate = ApprovalGate {
                        gate_id: new_id("GATE"),
                        workflow_id: wf_id,
                        task_id: Some(child_id.clone()),
                        gate_type: "task_execution".into(),
                        title: format!("Approve Task: {title}"),
                        description: format!(
                            "Dependencies satisfied. Approve execution by '{}':\n{desc}",
                            if owner.is_empty() { &role_s } else { &owner }
                        ),
                        diff_preview: String::new(),
                        status: ApprovalStatus::Pending,
                        requested_at: now,
                        decided_at: None,
                        decision_note: String::new(),
                    };
                    Self::insert_gate_tx(&tx, &gate)?;
                    "awaiting_approval"
                } else {
                    "ready"
                };
                tx.execute(
                    "UPDATE tasks SET status = ?1, updated_at = ?2 WHERE task_id = ?3",
                    params![next_status, now, child_id],
                )?;
                unlocked.push(child_id);
            }
        }

        tx.commit()?;
        Ok(unlocked)
    }

    pub fn fail_or_retry_task(
        &self,
        task_id: &str,
        error_message: &str,
        timed_out: bool,
        allow_retry: bool,
    ) -> Option<TaskRecord> {
        let now = now_ts();
        let safe_err = redact_text(error_message);
        {
            let conn = self.conn.lock().unwrap();
            let counts: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT retry_count, max_retries FROM tasks WHERE task_id = ?1",
                    params![task_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten();
            let (retry_count, max_retries) = counts?;
            if allow_retry && retry_count < max_retries {
                let _ = conn.execute(
                    "UPDATE tasks
                     SET status = 'ready', retry_count = ?1, error_message = ?2, active_pid = NULL, updated_at = ?3
                     WHERE task_id = ?4",
                    params![retry_count + 1, safe_err, now, task_id],
                );
            } else {
                let term = if timed_out { "timed_out" } else { "failed" };
                let _ = conn.execute(
                    "UPDATE tasks
                     SET status = ?1, error_message = ?2, active_pid = NULL, completed_at = ?3, updated_at = ?3
                     WHERE task_id = ?4",
                    params![term, safe_err, now, task_id],
                );
            }
        }
        self.get_task(task_id)
    }

    pub fn requeue_task_for_pause(&self, task_id: &str, reason: &str) {
        if let Ok(conn) = self.conn.lock() {
            let safe = redact_text(reason);
            let _ = conn.execute(
                "UPDATE tasks
                 SET status = 'ready',
                     error_message = CASE WHEN ?1 != '' THEN ?1 ELSE error_message END,
                     active_pid = NULL,
                     updated_at = ?2
                 WHERE task_id = ?3",
                params![safe, now_ts(), task_id],
            );
        }
    }

    pub fn cancel_task(&self, task_id: &str, reason: &str) -> Option<TaskRecord> {
        let now = now_ts();
        {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute(
                "UPDATE tasks
                 SET status = 'cancelled', error_message = ?1, active_pid = NULL, completed_at = ?2, updated_at = ?2
                 WHERE task_id = ?3 AND status NOT IN ('completed', 'cancelled')",
                params![redact_text(reason), now, task_id],
            );
        }
        self.get_task(task_id)
    }

    pub fn retry_failed_task_manually(&self, task_id: &str) -> Option<TaskRecord> {
        let now = now_ts();
        {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute(
                "UPDATE tasks
                 SET status = 'ready', retry_count = 0, error_message = '', completed_at = NULL, updated_at = ?1
                 WHERE task_id = ?2 AND status IN ('failed', 'timed_out', 'cancelled')",
                params![now, task_id],
            );
        }
        self.get_task(task_id)
    }

    pub fn retry_all_failed_tasks(&self) -> usize {
        let now = now_ts();
        let changed = {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE tasks
                 SET status = 'ready', retry_count = 0, error_message = '', completed_at = NULL, updated_at = ?1
                 WHERE status IN ('failed', 'timed_out')",
                params![now],
            )
            .unwrap_or(0)
        };
        if changed > 0 {
            self.record_audit(
                "tasks",
                "operator",
                &format!("Re-queued {changed} failed/timed-out task(s) to Ready."),
            );
        }
        changed
    }

    pub fn update_task(&self, mut task: TaskRecord) -> Result<TaskRecord> {
        let Some(existing) = self.get_task(&task.task_id) else {
            bail!("Task '{}' not found.", task.task_id);
        };
        if existing.status == TaskStatus::Running {
            bail!("Task '{}' is currently running; pause or cancel before editing.", task.task_id);
        }
        let mut conn = self.conn.lock().unwrap();
        for dep_id in &task.dependencies {
            if dep_id == &task.task_id {
                bail!("A task cannot depend on itself ({dep_id}).");
            }
            let exists: Option<String> = conn
                .query_row(
                    "SELECT task_id FROM tasks WHERE task_id = ?1",
                    params![dep_id],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                bail!("Dependency task '{dep_id}' does not exist.");
            }
        }
        if Self::detect_cycle_locked(&conn, &task.task_id, &task.dependencies)? {
            bail!(
                "Dependency cycle detected when updating task '{}' -> {:?}.",
                task.task_id,
                task.dependencies
            );
        }

        let mut unmet = false;
        for dep_id in &task.dependencies {
            let st: String = conn.query_row(
                "SELECT status FROM tasks WHERE task_id = ?1",
                params![dep_id],
                |r| r.get(0),
            )?;
            if TaskStatus::from_str(&st) != TaskStatus::Completed {
                unmet = true;
                break;
            }
        }

        // Recompute queued readiness automatically unless caller keeps a terminal state
        if matches!(
            task.status,
            TaskStatus::Pending | TaskStatus::Blocked | TaskStatus::Ready | TaskStatus::AwaitingApproval
        ) {
            task.status = if unmet {
                TaskStatus::Blocked
            } else if task.require_approval {
                TaskStatus::AwaitingApproval
            } else {
                TaskStatus::Ready
            };
        }

        let now = now_ts();
        task.updated_at = now;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE tasks SET
                title = ?1,
                description = ?2,
                shared_instructions = ?3,
                acceptance_criteria = ?4,
                priority = ?5,
                owner_agent_id = ?6,
                target_role = ?7,
                status = ?8,
                require_approval = ?9,
                timeout_seconds = ?10,
                max_retries = ?11,
                project_path = ?12,
                updated_at = ?13,
                completed_at = CASE WHEN ?8 IN ('pending', 'blocked', 'ready', 'awaiting_approval') THEN NULL ELSE completed_at END,
                error_message = CASE WHEN ?8 IN ('ready', 'awaiting_approval') THEN '' ELSE error_message END
             WHERE task_id = ?14",
            params![
                redact_text(&task.title),
                redact_text(&task.description),
                redact_text(&task.shared_instructions),
                redact_text(&task.acceptance_criteria),
                task.priority,
                task.owner_agent_id,
                task.target_role.as_str(),
                task.status.as_str(),
                i32::from(task.require_approval),
                task.timeout_seconds as i64,
                task.max_retries as i64,
                task.project_path,
                now,
                task.task_id,
            ],
        )?;
        tx.execute(
            "DELETE FROM task_dependencies WHERE task_id = ?1",
            params![task.task_id],
        )?;
        for dep_id in &task.dependencies {
            tx.execute(
                "INSERT INTO task_dependencies (task_id, depends_on_task_id) VALUES (?1, ?2)",
                params![task.task_id, dep_id],
            )?;
        }
        if task.status == TaskStatus::AwaitingApproval {
            let has_pending: Option<String> = tx
                .query_row(
                    "SELECT gate_id FROM approval_gates WHERE task_id = ?1 AND status = 'pending'",
                    params![task.task_id],
                    |r| r.get(0),
                )
                .optional()?;
            if has_pending.is_none() {
                let gate = ApprovalGate {
                    gate_id: new_id("GATE"),
                    workflow_id: task.workflow_id.clone(),
                    task_id: Some(task.task_id.clone()),
                    gate_type: "task_execution".into(),
                    title: format!("Approve Task: {}", redact_text(&task.title)),
                    description: format!(
                        "Updated task for '{}' requires approval before execution.",
                        if task.owner_agent_id.is_empty() {
                            task.target_role.as_str()
                        } else {
                            &task.owner_agent_id
                        }
                    ),
                    diff_preview: String::new(),
                    status: ApprovalStatus::Pending,
                    requested_at: now,
                    decided_at: None,
                    decision_note: String::new(),
                };
                Self::insert_gate_tx(&tx, &gate)?;
            }
        }
        tx.commit()?;
        drop(conn);
        self.get_task(&task.task_id)
            .context("Updated task missing after commit")
    }

    pub fn delete_task(&self, task_id: &str) -> Result<bool> {
        let Some(t) = self.get_task(task_id) else {
            return Ok(false);
        };
        if t.status == TaskStatus::Running {
            bail!("Task '{task_id}' is running; cancel or stop it first.");
        }
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM task_dependencies WHERE task_id = ?1 OR depends_on_task_id = ?1",
            params![task_id],
        )?;
        conn.execute(
            "DELETE FROM approval_gates WHERE task_id = ?1",
            params![task_id],
        )?;
        let n = conn.execute("DELETE FROM tasks WHERE task_id = ?1", params![task_id])?;
        Ok(n > 0)
    }

    pub fn recover_after_restart(&self) -> Vec<String> {
        let mut recovered = Vec::new();
        let now = now_ts();
        let stale_rows: Vec<(String, Option<i64>)> = {
            let conn = self.conn.lock().unwrap();
            let mut stmt = conn
                .prepare("SELECT task_id, active_pid FROM tasks WHERE status IN ('running', 'assigned')")
                .unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .filter_map(|r| r.ok())
                .collect()
        };

        for (tid, pid_opt) in stale_rows {
            let alive = pid_opt
                .filter(|p| *p > 0)
                .map(|p| crate::platform::is_pid_alive(p as u32))
                .unwrap_or(false);
            if !alive {
                let conn = self.conn.lock().unwrap();
                let _ = conn.execute(
                    "UPDATE tasks
                     SET status = 'ready', active_pid = NULL,
                         error_message = 'Recovered after application restart', updated_at = ?1
                     WHERE task_id = ?2",
                    params![now, tid],
                );
                recovered.push(tid);
            }
        }
        if !recovered.is_empty() {
            self.record_audit(
                "recovery",
                "orchestrator",
                &format!("Recovered {} interrupted task(s) after restart.", recovered.len()),
            );
        }
        recovered
    }

    pub fn get_task_stats(&self) -> TaskStats {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT status, COUNT(*) FROM tasks GROUP BY status")
            .unwrap();
        let mut counts: HashMap<String, usize> = HashMap::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for r in rows.flatten() {
                counts.insert(r.0, r.1 as usize);
            }
        }
        let total = counts.values().sum();
        TaskStats {
            total,
            ready: counts.get("ready").copied().unwrap_or(0)
                + counts.get("pending").copied().unwrap_or(0)
                + counts.get("blocked").copied().unwrap_or(0),
            running: counts.get("running").copied().unwrap_or(0)
                + counts.get("assigned").copied().unwrap_or(0),
            awaiting_approval: counts.get("awaiting_approval").copied().unwrap_or(0),
            completed: counts.get("completed").copied().unwrap_or(0),
            failed: counts.get("failed").copied().unwrap_or(0)
                + counts.get("timed_out").copied().unwrap_or(0),
            cancelled: counts.get("cancelled").copied().unwrap_or(0),
        }
    }

    // ------------------------------------------------------------------
    // Workflows
    // ------------------------------------------------------------------

    pub fn create_workflow(&self, mut wf: WorkflowRun) -> Result<WorkflowRun> {
        let now = now_ts();
        if wf.created_at <= 0.0 {
            wf.created_at = now;
        }
        wf.updated_at = now;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO workflow_runs (
                workflow_id, title, project_path, shared_instructions, task_instructions,
                approval_mode, current_stage, status, fix_cycle, max_fix_cycles,
                final_report, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                wf.workflow_id,
                redact_text(&wf.title),
                wf.project_path,
                redact_text(&wf.shared_instructions),
                redact_text(&wf.task_instructions),
                wf.approval_mode,
                wf.current_stage.as_str(),
                wf.status,
                wf.fix_cycle as i64,
                wf.max_fix_cycles as i64,
                redact_text(&wf.final_report),
                wf.created_at,
                wf.updated_at,
            ],
        )?;
        drop(conn);
        self.get_workflow(&wf.workflow_id)
            .context("Workflow missing after insert")
    }

    pub fn update_workflow(
        &self,
        workflow_id: &str,
        stage: Option<WorkflowStage>,
        status: Option<&str>,
        fix_cycle: Option<u32>,
        final_report: Option<&str>,
    ) -> Option<WorkflowRun> {
        let existing = self.get_workflow(workflow_id)?;
        let new_stage = stage.unwrap_or(existing.current_stage);
        let new_status = status.unwrap_or(&existing.status).to_string();
        let new_fix = fix_cycle.unwrap_or(existing.fix_cycle);
        let new_rep = final_report
            .map(redact_text)
            .unwrap_or(existing.final_report);
        {
            let conn = self.conn.lock().unwrap();
            let _ = conn.execute(
                "UPDATE workflow_runs
                 SET current_stage = ?1, status = ?2, fix_cycle = ?3, final_report = ?4, updated_at = ?5
                 WHERE workflow_id = ?6",
                params![
                    new_stage.as_str(),
                    new_status,
                    new_fix as i64,
                    new_rep,
                    now_ts(),
                    workflow_id
                ],
            );
        }
        self.get_workflow(workflow_id)
    }

    fn row_to_workflow(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowRun> {
        let st_s: String = row.get("current_stage")?;
        Ok(WorkflowRun {
            workflow_id: row.get("workflow_id")?,
            title: row.get("title")?,
            project_path: row.get("project_path")?,
            shared_instructions: row.get("shared_instructions")?,
            task_instructions: row.get("task_instructions")?,
            approval_mode: row.get("approval_mode")?,
            current_stage: WorkflowStage::from_str(&st_s),
            status: row.get("status")?,
            fix_cycle: row.get::<_, i64>("fix_cycle")? as u32,
            max_fix_cycles: row.get::<_, i64>("max_fix_cycles")? as u32,
            final_report: row.get("final_report")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn get_workflow(&self, workflow_id: &str) -> Option<WorkflowRun> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM workflow_runs WHERE workflow_id = ?1",
            params![workflow_id],
            Self::row_to_workflow,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_workflows(&self, limit: usize) -> Vec<WorkflowRun> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM workflow_runs ORDER BY created_at DESC LIMIT ?1")
            .unwrap();
        stmt.query_map(params![limit as i64], Self::row_to_workflow)
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
    }

    // ------------------------------------------------------------------
    // Structured A2A Messages
    // ------------------------------------------------------------------

    pub fn record_a2a_message(&self, msg: &A2AMessage) -> Result<()> {
        let files_json = serde_json::to_string(&msg.modified_files)?;
        let safe_ev: HashMap<String, String> = msg
            .evidence
            .iter()
            .map(|(k, v)| (k.clone(), redact_text(v)))
            .collect();
        let ev_json = serde_json::to_string(&safe_ev)?;

        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO a2a_messages (
                message_id, workflow_id, task_id, sender_agent_id, recipient_agent_id,
                message_type, verdict, summary, details, git_diff_stat,
                modified_files_json, evidence_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                msg.message_id,
                msg.workflow_id,
                msg.task_id,
                msg.sender_agent_id,
                msg.recipient_agent_id,
                msg.message_type.as_str(),
                msg.verdict,
                redact_text(&msg.summary),
                redact_text(&msg.details),
                redact_text(&msg.git_diff_stat),
                files_json,
                ev_json,
                msg.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_a2a_messages(
        &self,
        workflow_id: Option<&str>,
        recipient_agent_id: Option<&str>,
        limit: usize,
    ) -> Vec<A2AMessage> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM a2a_messages ORDER BY created_at ASC")
            .unwrap();
        let all: Vec<A2AMessage> = stmt
            .query_map([], |r| {
                let mt_s: String = r.get("message_type")?;
                let files_s: String = r.get("modified_files_json")?;
                let ev_s: String = r.get("evidence_json")?;
                Ok(A2AMessage {
                    message_id: r.get("message_id")?,
                    workflow_id: r.get("workflow_id")?,
                    task_id: r.get("task_id")?,
                    sender_agent_id: r.get("sender_agent_id")?,
                    recipient_agent_id: r.get("recipient_agent_id")?,
                    message_type: MessageType::from_str(&mt_s),
                    verdict: r.get("verdict")?,
                    summary: r.get("summary")?,
                    details: r.get("details")?,
                    git_diff_stat: r.get("git_diff_stat")?,
                    modified_files: serde_json::from_str(&files_s).unwrap_or_default(),
                    evidence: serde_json::from_str(&ev_s).unwrap_or_default(),
                    created_at: r.get("created_at")?,
                })
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .filter(|m| {
                workflow_id
                    .filter(|w| !w.is_empty())
                    .map(|w| m.workflow_id.as_deref() == Some(w))
                    .unwrap_or(true)
            })
            .filter(|m| {
                recipient_agent_id
                    .filter(|rcp| !rcp.is_empty())
                    .map(|rcp| m.recipient_agent_id == rcp || m.recipient_agent_id == "all")
                    .unwrap_or(true)
            })
            .collect();

        let len = all.len();
        if len > limit {
            all.into_iter().skip(len - limit).collect()
        } else {
            all
        }
    }

    // ------------------------------------------------------------------
    // Human Approval Gates
    // ------------------------------------------------------------------

    fn insert_gate_tx(tx: &rusqlite::Transaction<'_>, gate: &ApprovalGate) -> Result<()> {
        tx.execute(
            "INSERT INTO approval_gates (
                gate_id, workflow_id, task_id, gate_type, title, description,
                diff_preview, status, requested_at, decided_at, decision_note
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                gate.gate_id,
                gate.workflow_id,
                gate.task_id,
                gate.gate_type,
                redact_text(&gate.title),
                redact_text(&gate.description),
                redact_text(&gate.diff_preview),
                gate.status.as_str(),
                gate.requested_at,
                gate.decided_at,
                redact_text(&gate.decision_note),
            ],
        )?;
        Ok(())
    }

    pub fn create_approval_gate(&self, gate: &ApprovalGate) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::insert_gate_tx(&tx, gate)?;
        tx.commit()?;
        Ok(())
    }

    pub fn resolve_approval_gate(
        &self,
        gate_id: &str,
        approved: bool,
        decision_note: &str,
    ) -> Result<Option<ApprovalGate>> {
        let now = now_ts();
        let new_st = if approved {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        {
            let mut conn = self.conn.lock().unwrap();
            let tx = conn.transaction()?;
            let gate_info: Option<(Option<String>, String)> = tx
                .query_row(
                    "SELECT task_id, gate_type FROM approval_gates WHERE gate_id = ?1",
                    params![gate_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((task_id_opt, gate_type)) = gate_info else {
                tx.commit()?;
                return Ok(None);
            };
            tx.execute(
                "UPDATE approval_gates SET status = ?1, decided_at = ?2, decision_note = ?3 WHERE gate_id = ?4",
                params![new_st.as_str(), now, redact_text(decision_note), gate_id],
            )?;
            if gate_type == "task_execution"
                && let Some(tid) = task_id_opt
            {
                if approved {
                    tx.execute(
                        "UPDATE tasks SET status = 'ready', updated_at = ?1 WHERE task_id = ?2 AND status = 'awaiting_approval'",
                        params![now, tid],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE tasks SET status = 'cancelled', error_message = ?1, completed_at = ?2, updated_at = ?2 WHERE task_id = ?3 AND status = 'awaiting_approval'",
                        params![
                            format!("Rejected at human approval gate: {}", redact_text(decision_note)),
                            now,
                            tid
                        ],
                    )?;
                }
            }
            tx.commit()?;
        }
        Ok(self.get_approval_gate(gate_id))
    }

    fn row_to_gate(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalGate> {
        let st_s: String = row.get("status")?;
        Ok(ApprovalGate {
            gate_id: row.get("gate_id")?,
            workflow_id: row.get("workflow_id")?,
            task_id: row.get("task_id")?,
            gate_type: row.get("gate_type")?,
            title: row.get("title")?,
            description: row.get("description")?,
            diff_preview: row.get("diff_preview")?,
            status: ApprovalStatus::from_str(&st_s),
            requested_at: row.get("requested_at")?,
            decided_at: row.get("decided_at")?,
            decision_note: row.get("decision_note")?,
        })
    }

    pub fn get_approval_gate(&self, gate_id: &str) -> Option<ApprovalGate> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM approval_gates WHERE gate_id = ?1",
            params![gate_id],
            Self::row_to_gate,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_approval_gates(&self, pending_only: bool) -> Vec<ApprovalGate> {
        let conn = self.conn.lock().unwrap();
        let sql = if pending_only {
            "SELECT * FROM approval_gates WHERE status = 'pending' ORDER BY requested_at DESC"
        } else {
            "SELECT * FROM approval_gates ORDER BY requested_at DESC"
        };
        let mut stmt = conn.prepare(sql).unwrap();
        stmt.query_map([], Self::row_to_gate)
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
    }

    // ------------------------------------------------------------------
    // Projects & Work Invites
    // ------------------------------------------------------------------

    pub fn upsert_project(&self, proj: &ProjectRecord) -> Result<ProjectRecord> {
        assert_safe_kv_for_database("project_name", &proj.name)?;
        assert_safe_kv_for_database("project_description", &proj.description)?;
        let canon = Path::new(&proj.path)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(&proj.path))
            .to_string_lossy()
            .into_owned();
        let now = now_ts();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO projects (project_id, name, path, description, added_at, last_opened_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(path) DO UPDATE SET
                    name = excluded.name,
                    description = excluded.description,
                    last_opened_at = excluded.last_opened_at",
                params![
                    proj.project_id,
                    redact_text(&proj.name),
                    canon,
                    redact_text(&proj.description),
                    if proj.added_at > 0.0 { proj.added_at } else { now },
                    if proj.last_opened_at > 0.0 { proj.last_opened_at } else { now },
                ],
            )?;
        }
        self.get_project_by_path(&canon)
            .context("Project missing after upsert")
    }

    fn row_to_project(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectRecord> {
        Ok(ProjectRecord {
            project_id: row.get("project_id")?,
            name: row.get("name")?,
            path: row.get("path")?,
            description: row.get("description")?,
            added_at: row.get("added_at")?,
            last_opened_at: row.get("last_opened_at")?,
        })
    }

    pub fn get_project(&self, project_id: &str) -> Option<ProjectRecord> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM projects WHERE project_id = ?1",
            params![project_id],
            Self::row_to_project,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn get_project_by_path(&self, path: &str) -> Option<ProjectRecord> {
        let canon = Path::new(path)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(path))
            .to_string_lossy()
            .into_owned();
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM projects WHERE path = ?1",
            params![canon],
            Self::row_to_project,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_projects(&self) -> Vec<ProjectRecord> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM projects ORDER BY last_opened_at DESC, name ASC")
            .unwrap();
        stmt.query_map([], Self::row_to_project)
            .unwrap()
            .filter_map(|r| r.ok())
            .collect()
    }

    pub fn set_active_project(&self, project_id_or_path: &str) -> Result<ProjectRecord> {
        let existing = self
            .get_project(project_id_or_path)
            .or_else(|| self.get_project_by_path(project_id_or_path));
        let proj = if let Some(mut p) = existing {
            p.last_opened_at = now_ts();
            self.upsert_project(&p)?
        } else {
            let dir = Path::new(project_id_or_path);
            if !dir.is_dir() {
                bail!("Project directory does not exist: {project_id_or_path}");
            }
            let canon = dir
                .canonicalize()
                .unwrap_or_else(|_| dir.to_path_buf())
                .to_string_lossy()
                .into_owned();
            let name = Path::new(&canon)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Project")
                .to_string();
            let now = now_ts();
            self.upsert_project(&ProjectRecord {
                project_id: new_id("PRJ"),
                name,
                path: canon,
                description: String::new(),
                added_at: now,
                last_opened_at: now,
            })?
        };
        self.set_setting("project_path", &proj.path)?;
        Ok(proj)
    }

    pub fn remove_project(&self, project_id: &str) -> Result<bool> {
        let Some(p) = self.get_project(project_id) else {
            return Ok(false);
        };
        let active = self.get_setting_or("project_path", "");
        if active == p.path && self.list_projects().len() <= 1 {
            bail!("Cannot remove the only remaining active project bookmark.");
        }
        let n = {
            let conn = self.conn.lock().unwrap();
            conn.execute("DELETE FROM work_invites WHERE project_id = ?1", params![project_id])?;
            conn.execute("DELETE FROM projects WHERE project_id = ?1", params![project_id])?
        };
        if active == p.path
            && let Some(next) = self.list_projects().first()
        {
            self.set_setting("project_path", &next.path)?;
        }
        Ok(n > 0)
    }

    pub fn update_project(&self, proj: &ProjectRecord) -> Result<ProjectRecord> {
        assert_safe_kv_for_database("project_name", &proj.name)?;
        assert_safe_kv_for_database("project_description", &proj.description)?;
        let Some(existing) = self.get_project(&proj.project_id) else {
            bail!("Project '{}' not found.", proj.project_id);
        };
        let dir = Path::new(proj.path.trim());
        if !dir.is_dir() {
            bail!("Project directory does not exist: {}", proj.path);
        }
        let canon = dir
            .canonicalize()
            .unwrap_or_else(|_| dir.to_path_buf())
            .to_string_lossy()
            .into_owned();
        let active_path = self.get_setting_or("project_path", "");
        let was_active = active_path == existing.path;
        let now = now_ts();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE projects SET name = ?1, path = ?2, description = ?3, last_opened_at = ?4 WHERE project_id = ?5",
                params![
                    redact_text(proj.name.trim()),
                    canon,
                    redact_text(proj.description.trim()),
                    now,
                    proj.project_id,
                ],
            )?;
            conn.execute(
                "UPDATE work_invites SET project_path = ?1 WHERE project_id = ?2",
                params![canon, proj.project_id],
            )?;
        }
        if was_active {
            self.set_setting("project_path", &canon)?;
        }
        self.get_project(&proj.project_id)
            .context("Updated project missing after commit")
    }

    pub fn create_work_invite(&self, inv: &WorkInvite) -> Result<WorkInvite> {
        assert_safe_kv_for_database("scope_note", &inv.scope_note)?;
        let now = now_ts();
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO work_invites (
                    invite_id, project_id, project_path, agent_id, role, scope_note,
                    isolate_worktree, require_approval, status, created_at, responded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    inv.invite_id,
                    inv.project_id,
                    inv.project_path,
                    inv.agent_id,
                    inv.role.as_str(),
                    redact_text(&inv.scope_note),
                    i32::from(inv.isolate_worktree),
                    i32::from(inv.require_approval),
                    inv.status.as_str(),
                    if inv.created_at > 0.0 { inv.created_at } else { now },
                    inv.responded_at,
                ],
            )?;
        }
        self.get_work_invite(&inv.invite_id)
            .context("WorkInvite missing after insert")
    }

    fn row_to_work_invite(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkInvite> {
        let role_s: String = row.get("role")?;
        let st_s: String = row.get("status")?;
        Ok(WorkInvite {
            invite_id: row.get("invite_id")?,
            project_id: row.get("project_id")?,
            project_path: row.get("project_path")?,
            agent_id: row.get("agent_id")?,
            role: AgentRole::from_str(&role_s),
            scope_note: row.get("scope_note")?,
            isolate_worktree: row.get::<_, i32>("isolate_worktree")? != 0,
            require_approval: row.get::<_, i32>("require_approval")? != 0,
            status: WorkInviteStatus::from_str(&st_s),
            created_at: row.get("created_at")?,
            responded_at: row.get("responded_at")?,
        })
    }

    pub fn get_work_invite(&self, invite_id: &str) -> Option<WorkInvite> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT * FROM work_invites WHERE invite_id = ?1",
            params![invite_id],
            Self::row_to_work_invite,
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_work_invites(&self, project_id: Option<&str>) -> Vec<WorkInvite> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT * FROM work_invites ORDER BY created_at DESC")
            .unwrap();
        stmt.query_map([], Self::row_to_work_invite)
            .unwrap()
            .filter_map(|r| r.ok())
            .filter(|i| project_id.map(|p| i.project_id == p).unwrap_or(true))
            .collect()
    }

    pub fn update_work_invite_status(
        &self,
        invite_id: &str,
        status: WorkInviteStatus,
    ) -> Result<Option<WorkInvite>> {
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "UPDATE work_invites SET status = ?1, responded_at = ?2 WHERE invite_id = ?3",
                params![status.as_str(), now_ts(), invite_id],
            )?;
        }
        Ok(self.get_work_invite(invite_id))
    }

    // ------------------------------------------------------------------
    // Account Database Checkpoint, Secret-Free Export & Restore
    // ------------------------------------------------------------------

    pub fn add_agent_token_usage(
        &self,
        agent_id: &str,
        input: u64,
        output: u64,
        thinking: u64,
        total: u64,
        completed_delta: u32,
    ) -> Result<()> {
        let now = now_ts();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO agent_token_totals (
                agent_id, input_tokens, output_tokens, thinking_tokens, total_tokens, completed_tasks, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(agent_id) DO UPDATE SET
                input_tokens = input_tokens + excluded.input_tokens,
                output_tokens = output_tokens + excluded.output_tokens,
                thinking_tokens = thinking_tokens + excluded.thinking_tokens,
                total_tokens = total_tokens + excluded.total_tokens,
                completed_tasks = completed_tasks + excluded.completed_tasks,
                updated_at = excluded.updated_at",
            params![
                agent_id,
                input as i64,
                output as i64,
                thinking as i64,
                total as i64,
                completed_delta as i64,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get_agent_token_totals(&self, agent_id: &str) -> (u64, u64, u64, u64, u32) {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT input_tokens, output_tokens, thinking_tokens, total_tokens, completed_tasks
             FROM agent_token_totals WHERE agent_id = ?1",
            params![agent_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, i64>(3)? as u64,
                    r.get::<_, i64>(4)? as u32,
                ))
            },
        )
        .unwrap_or((0, 0, 0, 0, 0))
    }

    pub fn get_team_token_totals(&self) -> (u64, u64, u64, u64) {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(thinking_tokens), 0),
                    COALESCE(SUM(total_tokens), 0)
             FROM agent_token_totals",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)? as u64,
                    r.get::<_, i64>(3)? as u64,
                ))
            },
        )
        .unwrap_or((0, 0, 0, 0))
    }

    /// Flush SQLite WAL to disk and verify DB integrity, returning a status summary.
    pub fn checkpoint_and_sync_db(&self) -> Result<String> {
        {
            let conn = self.conn.lock().unwrap();
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
            let check: String = conn.query_row("PRAGMA integrity_check;", [], |r| r.get(0))?;
            if !check.trim().eq_ignore_ascii_case("ok") {
                bail!("SQLite integrity check failed: {check}");
            }
        }
        let accts = self.list_auth_profiles().len();
        let agents = self.list_agent_profiles().len();
        let projs = self.list_projects().len();
        self.record_audit(
            "db_checkpoint",
            "user",
            &format!(
                "Checkpointed DB ({accts} accounts, {agents} agents, {projs} projects) at {}",
                self.db_path.display()
            ),
        );
        Ok(format!(
            "Saved SQLite DB ({accts} accounts, {agents} agents, {projs} projects) -> {}",
            self.db_path.display()
        ))
    }

    /// Export a zero-secret JSON snapshot of all account slots and agent-to-account bindings.
    pub fn export_accounts_backup_json(&self) -> Result<String> {
        #[derive(serde::Serialize)]
        struct AgentBindingSnap {
            agent_id: String,
            display_name: String,
            provider: String,
            auth_profile_id: String,
        }
        #[derive(serde::Serialize)]
        struct AccountsBackupSnap {
            schema_version: u32,
            exported_at: f64,
            db_path: String,
            accounts: Vec<AuthProfile>,
            agent_bindings: Vec<AgentBindingSnap>,
        }

        let mut accounts = Vec::new();
        for mut a in self.list_auth_profiles() {
            assert_safe_kv_for_database("account_hint", &a.account_hint)?;
            assert_safe_kv_for_database("adc_credentials_path", &a.adc_credentials_path)?;
            assert_safe_kv_for_database("gcloud_config_dir", &a.gcloud_config_dir)?;
            a.secret_label.clear();
            a.last_error = redact_text(&a.last_error);
            accounts.push(a);
        }

        let agent_bindings = self
            .list_agent_profiles()
            .into_iter()
            .map(|ag| AgentBindingSnap {
                agent_id: ag.agent_id,
                display_name: ag.display_name,
                provider: ag.provider.as_str().to_string(),
                auth_profile_id: ag.auth_profile_id,
            })
            .collect();

        let snap = AccountsBackupSnap {
            schema_version: 1,
            exported_at: now_ts(),
            db_path: self.db_path.to_string_lossy().into_owned(),
            accounts,
            agent_bindings,
        };
        Ok(serde_json::to_string_pretty(&snap)?)
    }

    /// Restore account profiles and agent bindings from a secret-free JSON snapshot.
    pub fn import_accounts_backup_json(&self, json_text: &str) -> Result<(usize, usize)> {
        #[derive(serde::Deserialize)]
        struct AgentBindingSnap {
            agent_id: String,
            auth_profile_id: String,
        }
        #[derive(serde::Deserialize)]
        struct AccountsBackupSnap {
            accounts: Vec<AuthProfile>,
            #[serde(default)]
            agent_bindings: Vec<AgentBindingSnap>,
        }

        let snap: AccountsBackupSnap =
            serde_json::from_str(json_text).context("Invalid accounts DB backup JSON")?;

        let mut restored_accounts = 0usize;
        for mut acct in snap.accounts {
            // Never import pre-verified online claims blindly; require local CLI verification.
            acct.secret_label.clear();
            acct.verification_status = AuthVerificationStatus::Unverified;
            acct.last_verified_at = None;
            acct.quota_buckets.clear();
            self.upsert_auth_profile(&acct)?;
            restored_accounts += 1;
        }

        let mut updated_bindings = 0usize;
        for bind in snap.agent_bindings {
            if let Some(mut ag) = self.get_agent_profile(&bind.agent_id)
                && self.get_auth_profile(&bind.auth_profile_id).is_some()
            {
                ag.auth_profile_id = bind.auth_profile_id;
                self.upsert_agent_profile(&ag)?;
                updated_bindings += 1;
            }
        }
        self.record_audit(
            "db_accounts_restore",
            "user",
            &format!("Restored {restored_accounts} accounts and {updated_bindings} agent bindings."),
        );
        let _ = self.checkpoint_and_sync_db();
        Ok((restored_accounts, updated_bindings))
    }

    // ------------------------------------------------------------------
    // Game Progression & Achievement Persistence (Zero Secrets)
    // ------------------------------------------------------------------

    pub fn award_xp_once(
        &self,
        ledger_key: &str,
        agent_id: &str,
        xp_amount: u64,
        reason: &str,
    ) -> Result<bool> {
        self.award_reward_once(ledger_key, agent_id, xp_amount, 0, reason)
    }

    pub fn award_reward_once(
        &self,
        ledger_key: &str,
        agent_id: &str,
        xp_amount: u64,
        coins_amount: u64,
        reason: &str,
    ) -> Result<bool> {
        if xp_amount == 0 && coins_amount == 0 {
            return Ok(false);
        }
        assert_safe_kv_for_database("ledger_key", ledger_key)?;
        assert_safe_kv_for_database("reason", reason)?;
        let safe_reason = redact_text(reason);
        let conn = self.conn.lock().unwrap();
        let rows = conn.execute(
            "INSERT OR IGNORE INTO game_xp_ledger (ledger_key, agent_id, xp_amount, coins_amount, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ledger_key, agent_id, xp_amount as i64, coins_amount as i64, safe_reason, now_ts()],
        )?;
        Ok(rows > 0)
    }

    pub fn total_xp(&self) -> u64 {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(xp_amount), 0) FROM game_xp_ledger",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as u64
    }

    pub fn total_coins_earned(&self) -> u64 {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(coins_amount), 0) FROM game_xp_ledger",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as u64
    }

    pub fn spent_coins(&self) -> u64 {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COALESCE(SUM(cost_coins), 0) FROM game_upgrades",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as u64
    }

    pub fn available_coins(&self) -> u64 {
        self.total_coins_earned().saturating_sub(self.spent_coins())
    }

    pub fn purchase_office_upgrade(&self, upgrade_id: &str, cost_coins: u64) -> Result<bool> {
        assert_safe_kv_for_database("upgrade_id", upgrade_id)?;
        let avail = self.available_coins();
        if avail < cost_coins {
            bail!("Insufficient coins: need {cost_coins}, have {avail}.");
        }
        let conn = self.conn.lock().unwrap();
        let rows = conn.execute(
            "INSERT OR IGNORE INTO game_upgrades (upgrade_id, cost_coins, unlocked_at)
             VALUES (?1, ?2, ?3)",
            params![upgrade_id, cost_coins as i64, now_ts()],
        )?;
        Ok(rows > 0)
    }

    pub fn list_unlocked_upgrades(&self) -> HashMap<String, f64> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT upgrade_id, unlocked_at FROM game_upgrades")
            .unwrap();
        let mut out = HashMap::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))) {
            for (k, v) in rows.flatten() {
                out.insert(k, v);
            }
        }
        out
    }

    pub fn agent_xp_map(&self) -> HashMap<String, u64> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT agent_id, COALESCE(SUM(xp_amount), 0)
                 FROM game_xp_ledger
                 WHERE agent_id != ''
                 GROUP BY agent_id",
            )
            .unwrap();
        let mut map = HashMap::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for (aid, xp) in rows.flatten() {
                map.insert(aid, xp.max(0) as u64);
            }
        }
        map
    }

    pub fn list_xp_ledger(&self, limit: usize) -> Vec<XpLedgerEntry> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT ledger_key, agent_id, xp_amount, coins_amount, reason, created_at
                 FROM game_xp_ledger
                 ORDER BY created_at DESC LIMIT ?1",
            )
            .unwrap();
        stmt.query_map(params![limit.max(1) as i64], |r| {
            Ok(XpLedgerEntry {
                ledger_key: r.get(0)?,
                agent_id: r.get(1)?,
                xp_amount: r.get::<_, i64>(2)?.max(0) as u64,
                coins_amount: r.get::<_, i64>(3)?.max(0) as u64,
                reason: r.get(4)?,
                created_at: r.get(5)?,
            })
        })
        .unwrap()
        .filter_map(|r| r.ok())
        .collect()
    }

    pub fn unlock_achievement(&self, achievement_id: &str) -> Result<bool> {
        assert_safe_kv_for_database("achievement_id", achievement_id)?;
        let conn = self.conn.lock().unwrap();
        let rows = conn.execute(
            "INSERT OR IGNORE INTO game_achievements (achievement_id, unlocked_at) VALUES (?1, ?2)",
            params![achievement_id, now_ts()],
        )?;
        Ok(rows > 0)
    }

    pub fn list_unlocked_achievements(&self) -> HashMap<String, f64> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT achievement_id, unlocked_at FROM game_achievements")
            .unwrap();
        let mut out = HashMap::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))) {
            for (k, v) in rows.flatten() {
                out.insert(k, v);
            }
        }
        out
    }
}
