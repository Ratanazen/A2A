//! Multi-account authentication manager, Freedesktop Secret Service integration, and quota policy.

use crate::db::Database;
use crate::events::{AppEvent, EventBus};
use crate::models::{
    AuthMode, AuthProfile, AuthVerificationStatus, LogEntry, QuotaBucket, now_ts,
};
use crate::platform;
use crate::redaction::redact_text;
use anyhow::{Result, bail};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliFailureKind {
    RateLimit,
    AuthError,
}

pub fn classify_cli_failure(output_text: &str) -> Option<(CliFailureKind, String)> {
    static RATE_RE: OnceLock<Regex> = OnceLock::new();
    static AUTH_RE: OnceLock<Regex> = OnceLock::new();

    if output_text.trim().is_empty() {
        return None;
    }
    let safe = redact_text(output_text);
    let rate_re = RATE_RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(RESOURCE_EXHAUSTED|rate[ -]?limit|quota[ -]?exceeded|usage[ -]?limit|free[- ]?usage[- ]?limit|FreeUsageLimitError|provider\.free-limit|too many requests|\bHTTP\s+429\b|\bstatus[=:\s]+429\b|"status"\s*:\s*429)"#,
        )
        .unwrap()
    });
    if let Some(m) = rate_re.find(&safe) {
        return Some((
            CliFailureKind::RateLimit,
            format!("Rate limit or quota reached ({}).", m.as_str()),
        ));
    }

    let auth_re = AUTH_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(secret keyring is locked|failed to retrieve token|not logged in|login required|authentication failed|unauthenticated|invalid_grant|could not find default credentials|application default credentials.*not found|\bHTTP\s+401\b)",
        )
        .unwrap()
    });
    if let Some(m) = auth_re.find(&safe) {
        return Some((
            CliFailureKind::AuthError,
            format!("Authentication error ({}).", m.as_str()),
        ));
    }
    None
}

/// Cross-platform OS credential vault integration:
/// Linux Freedesktop `secret-tool`, macOS Keychain `security`, and Windows DPAPI.
/// Secrets are piped via stdin and never written to SQLite or CLI arguments.
#[derive(Clone, Default)]
pub struct SecretVault;

impl SecretVault {
    pub fn is_available(&self) -> bool {
        platform::vault_is_available()
    }

    pub fn store_secret(&self, profile_id: &str, label: &str, secret_value: &str) -> bool {
        platform::vault_store_secret(profile_id, label, secret_value)
    }

    pub fn lookup_secret(&self, profile_id: &str) -> Option<String> {
        platform::vault_lookup_secret(profile_id)
    }

    pub fn delete_secret(&self, profile_id: &str) -> bool {
        platform::vault_delete_secret(profile_id)
    }
}

pub fn strip_terminal_ansi(input: &str) -> String {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    let re = ANSI_RE.get_or_init(|| {
        Regex::new(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b[@-Z\\-_]|\r")
            .unwrap()
    });
    re.replace_all(input, "").into_owned()
}

pub fn which_binary(name: &str) -> Option<PathBuf> {
    platform::which_binary(name)
}

/// Probe and cache `<binary> --version` cleanly (returns `"not installed"` when absent).
pub fn probe_cli_version(binary_name: &str) -> String {
    use std::sync::Mutex;
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(binary_name)
    {
        return hit.clone();
    }

    let ver = match which_binary(binary_name) {
        None => "not installed".to_string(),
        Some(bin_path) => match platform::std_command(&bin_path.to_string_lossy(), &["--version"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
        {
            Ok(out) => {
                let first = strip_terminal_ansi(&String::from_utf8_lossy(&out.stdout))
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let raw = if first.is_empty() {
                    strip_terminal_ansi(&String::from_utf8_lossy(&out.stderr))
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string()
                } else {
                    first
                };
                if raw.is_empty() {
                    "installed (version unknown)".into()
                } else if raw
                    .to_ascii_lowercase()
                    .contains(&binary_name.to_ascii_lowercase())
                {
                    raw
                } else {
                    format!("{binary_name} {raw}")
                }
            }
            Err(_) => "installed (error probing version)".into(),
        },
    };

    if let Ok(mut guard) = cache.lock() {
        guard.insert(binary_name.to_string(), ver.clone());
    }
    ver
}

#[derive(Clone)]
pub struct AuthProfileManager {
    /// Immutable safety policy: Neo A2A Desktop NEVER auto-switches accounts on rate limits.
    pub auto_switch_on_rate_limit: bool,
    pub db: Database,
    pub event_bus: EventBus,
    pub vault: SecretVault,
}

impl AuthProfileManager {
    pub const AUTO_SWITCH_POLICY_LOCKED_FALSE: bool = false;

    pub fn new(db: Database, event_bus: EventBus) -> Self {
        Self {
            auto_switch_on_rate_limit: Self::AUTO_SWITCH_POLICY_LOCKED_FALSE,
            db,
            event_bus,
            vault: SecretVault,
        }
    }

    pub fn backend_version_label(&self, mode: AuthMode) -> String {
        match mode {
            AuthMode::OsKeyring => {
                let bin = self.db.get_setting_or("cli_binary", "agy");
                probe_cli_version(&bin)
            }
            AuthMode::Adc => {
                let bin = self.db.get_setting_or("cli_binary", "agy");
                let agy_v = probe_cli_version(&bin);
                let gcloud_v = probe_cli_version("gcloud");
                format!("{agy_v} • gcloud: {gcloud_v}")
            }
            AuthMode::CodexHome => probe_cli_version("codex"),
            AuthMode::OpenCodeHome => probe_cli_version("opencode"),
            AuthMode::Mock => "mock-cli 1.0 (local)".into(),
        }
    }

    pub fn detect_backend_versions(&self) -> HashMap<AuthMode, String> {
        let mut out = HashMap::new();
        for mode in [
            AuthMode::OsKeyring,
            AuthMode::Adc,
            AuthMode::CodexHome,
            AuthMode::OpenCodeHome,
        ] {
            out.insert(mode, self.backend_version_label(mode));
        }
        out
    }

    /// Seed host Codex (`~/.codex`) and OpenCode (`$HOME`) profiles once on GUI startup
    /// when those CLIs are installed, so all logged-in accounts appear immediately.
    pub fn ensure_host_cli_slots_seeded(&self) {
        if self.db.get_setting_or("host_cli_slots_seeded", "") == "1" {
            return;
        }
        let codex_hint = platform::platform_home_hint(".codex");
        let home_hint = platform::platform_home_hint("");
        let oc_hint = platform::platform_home_hint(".local/share/opencode");
        if which_binary("codex").is_some()
            && self.db.get_auth_profile("account-codex-host").is_none()
        {
            let _ = self.db.upsert_auth_profile(&AuthProfile {
                profile_id: "account-codex-host".into(),
                name: format!("Codex Host ({codex_hint})"),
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
                notes: format!(
                    "Host OpenAI Codex session ({codex_hint}). Use '+ Add Account' for additional isolated CODEX_HOME slots."
                ),
            });
        }
        if which_binary("opencode").is_some()
            && self.db.get_auth_profile("account-opencode-host").is_none()
        {
            let _ = self.db.upsert_auth_profile(&AuthProfile {
                profile_id: "account-opencode-host".into(),
                name: format!("OpenCode Host ({home_hint})"),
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
                notes: format!("Host OpenCode integrations ({oc_hint})."),
            });
        }
        let _ = self.db.set_setting("host_cli_slots_seeded", "1");
    }

    pub fn managed_profile_dir(&self, mode: AuthMode, profile_id: &str) -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("neo-a2a-desktop")
            .join(mode.managed_subdir().unwrap_or("profiles"))
            .join(profile_id)
    }

    pub fn build_process_env(&self, profile: &AuthProfile) -> HashMap<String, String> {
        let mut env: HashMap<String, String> = std::env::vars().collect();
        let path_val = platform::augmented_path_env(std::env::var_os("PATH").as_deref())
            .to_string_lossy()
            .into_owned();
        if !path_val.is_empty() {
            env.insert("PATH".into(), path_val);
        }
        for key in [
            "AGY_ADC_AUTH",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "CLOUDSDK_CONFIG",
            "GOOGLE_CLOUD_QUOTA_PROJECT",
            "GOOGLE_CLOUD_PROJECT",
            "CODEX_HOME",
            "NEO_A2A_MOCK_PROFILE",
        ] {
            env.remove(key);
        }

        match profile.auth_mode {
            AuthMode::OsKeyring => {}
            AuthMode::Adc => {
                env.insert("AGY_ADC_AUTH".into(), "true".into());
                if !profile.adc_credentials_path.trim().is_empty() {
                    env.insert(
                        "GOOGLE_APPLICATION_CREDENTIALS".into(),
                        profile.adc_credentials_path.trim().into(),
                    );
                }
                if !profile.gcloud_config_dir.trim().is_empty() {
                    env.insert(
                        "CLOUDSDK_CONFIG".into(),
                        profile.gcloud_config_dir.trim().into(),
                    );
                }
                if !profile.gcp_project_id.trim().is_empty() {
                    env.insert(
                        "GOOGLE_CLOUD_QUOTA_PROJECT".into(),
                        profile.gcp_project_id.trim().into(),
                    );
                    env.insert(
                        "GOOGLE_CLOUD_PROJECT".into(),
                        profile.gcp_project_id.trim().into(),
                    );
                }
            }
            AuthMode::CodexHome => {
                if !profile.gcloud_config_dir.trim().is_empty() {
                    env.insert(
                        "CODEX_HOME".into(),
                        profile.gcloud_config_dir.trim().into(),
                    );
                }
            }
            AuthMode::OpenCodeHome => {
                let isolated = profile.gcloud_config_dir.trim();
                if !isolated.is_empty() {
                    let base = PathBuf::from(isolated);
                    let data_home = base.join(".local").join("share");
                    let cfg_home = base.join(".config");
                    env.insert("HOME".into(), isolated.into());
                    env.insert("XDG_DATA_HOME".into(), data_home.to_string_lossy().into_owned());
                    env.insert("XDG_CONFIG_HOME".into(), cfg_home.to_string_lossy().into_owned());
                    if cfg!(windows) {
                        env.insert("USERPROFILE".into(), isolated.into());
                        env.insert("LOCALAPPDATA".into(), data_home.to_string_lossy().into_owned());
                        env.insert("APPDATA".into(), cfg_home.to_string_lossy().into_owned());
                    }
                }
            }
            AuthMode::Mock => {
                env.insert("NEO_A2A_MOCK_PROFILE".into(), profile.profile_id.clone());
            }
        }
        env
    }

    pub fn validate_profile_configuration(&self, profile: &AuthProfile) -> Result<(), String> {
        match profile.auth_mode {
            AuthMode::Adc => {
                let has_adc_file = !profile.adc_credentials_path.trim().is_empty()
                    && Path::new(profile.adc_credentials_path.trim()).is_file();
                let has_gcloud_adc = !profile.gcloud_config_dir.trim().is_empty()
                    && Path::new(profile.gcloud_config_dir.trim())
                        .join("application_default_credentials.json")
                        .is_file();

                if !profile.adc_credentials_path.trim().is_empty() && !has_adc_file {
                    return Err(format!(
                        "ADC credentials file not found: {}",
                        profile.adc_credentials_path
                    ));
                }
                if !has_adc_file && !has_gcloud_adc {
                    return Err(concat!(
                        "ADC profile has no verified credentials yet. Click 'Connect Account' ",
                        "(uses official `gcloud auth application-default login` in an isolated ",
                        "CLOUDSDK_CONFIG directory or an external ADC JSON path)."
                    )
                    .to_string());
                }
            }
            AuthMode::CodexHome => {
                if which_binary("codex").is_none() {
                    return Err("`codex` CLI is not installed on PATH.".into());
                }
                if !profile.gcloud_config_dir.trim().is_empty() {
                    let dir = Path::new(profile.gcloud_config_dir.trim());
                    let has_auth_file = dir.join("auth.json").is_file();
                    if !has_auth_file && !profile.verification_status.is_online() {
                        return Err(concat!(
                            "Isolated Codex account is not logged in yet. Click 'Connect / Login' ",
                            "to run `codex login`, `codex login --device-auth`, or API key login."
                        )
                        .into());
                    }
                }
            }
            AuthMode::OpenCodeHome => {
                if which_binary("opencode").is_none() {
                    return Err("`opencode` CLI is not installed on PATH.".into());
                }
                if !profile.gcloud_config_dir.trim().is_empty() {
                    let dir = Path::new(profile.gcloud_config_dir.trim());
                    let has_auth = dir.join(".local/share/opencode/auth.json").is_file();
                    if !has_auth && !profile.verification_status.is_online() {
                        return Err(concat!(
                            "Isolated OpenCode account is not logged in yet. Click 'Connect / Login' ",
                            "to run `opencode auth login`."
                        )
                        .into());
                    }
                }
            }
            AuthMode::OsKeyring | AuthMode::Mock => {}
        }
        Ok(())
    }

    pub async fn verify_profile(
        &self,
        profile_id: &str,
        cli_binary_override: Option<&str>,
    ) -> Result<AuthProfile> {
        let Some(mut profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };

        if profile.auth_mode == AuthMode::Mock {
            profile.verification_status = AuthVerificationStatus::Verified;
            profile.last_verified_at = Some(now_ts());
            profile.last_error.clear();
            profile.quota_buckets = vec![QuotaBucket {
                bucket_id: "mock-bucket".into(),
                name: "Local Mock CLI Window".into(),
                description: "Deterministic local mock profile (not live Gemini quota)".into(),
                window: "local".into(),
                remaining_fraction: 1.0,
                reset_time: String::new(),
            }];
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        }

        if profile.auth_mode == AuthMode::CodexHome {
            let Some(codex_bin) = which_binary("codex") else {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = "`codex` CLI binary not found on PATH.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            };
            if !profile.gcloud_config_dir.trim().is_empty()
                && !Path::new(profile.gcloud_config_dir.trim()).is_dir()
            {
                profile.verification_status = AuthVerificationStatus::Unverified;
                profile.last_error = "Isolated Codex slot not initialized yet. Click 'Connect / Re-Login' to sign in via browser, device code, or API key.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            }
            let env = self.build_process_env(&profile);
            let out = tokio::time::timeout(
                Duration::from_secs(15),
                platform::tokio_command(&codex_bin.to_string_lossy(), &["login", "status"])
                    .envs(&env)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output(),
            )
            .await;

            match out {
                Ok(Ok(res)) => {
                    let stdout = strip_terminal_ansi(&String::from_utf8_lossy(&res.stdout)).trim().to_string();
                    let stderr = strip_terminal_ansi(&String::from_utf8_lossy(&res.stderr)).trim().to_string();
                    let combined = format!("{stdout}\n{stderr}");
                    let lower = combined.to_ascii_lowercase();
                    if res.status.success() && lower.contains("logged in") && !lower.contains("not logged in") {
                        let isolated = !profile.gcloud_config_dir.trim().is_empty();
                        profile.verification_status = if isolated {
                            AuthVerificationStatus::Verified
                        } else {
                            AuthVerificationStatus::SharedKeyring
                        };
                        profile.last_verified_at = Some(now_ts());
                        profile.last_error.clear();
                        if profile.account_hint.trim().is_empty()
                            && let Some(line) = combined.lines().find(|l| l.to_ascii_lowercase().contains("logged in"))
                        {
                            profile.account_hint = redact_text(line.trim());
                        }
                    } else if lower.contains("not logged in") {
                        profile.verification_status = AuthVerificationStatus::Unverified;
                        profile.last_error = "Codex not logged in for this slot. Click 'Connect / Re-Login' to sign in via browser, device code, or API key.".into();
                    } else {
                        profile.verification_status = AuthVerificationStatus::Failed;
                        profile.last_error = redact_text(if !stderr.is_empty() { &stderr } else { &stdout });
                    }
                }
                Ok(Err(e)) => {
                    profile.verification_status = AuthVerificationStatus::Failed;
                    profile.last_error = format!("Failed invoking `codex login status`: {e}");
                }
                Err(_) => {
                    profile.verification_status = AuthVerificationStatus::Failed;
                    profile.last_error = "Timed out checking `codex login status`.".into();
                }
            }
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        }

        if profile.auth_mode == AuthMode::OpenCodeHome {
            let Some(oc_bin) = which_binary("opencode") else {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = "`opencode` CLI binary not found on PATH.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            };
            if !profile.gcloud_config_dir.trim().is_empty()
                && !Path::new(profile.gcloud_config_dir.trim()).is_dir()
            {
                profile.verification_status = AuthVerificationStatus::Unverified;
                profile.last_error = "Isolated OpenCode slot not initialized yet. Click 'Connect / Re-Login' to run `opencode auth login`.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            }
            let env = self.build_process_env(&profile);
            let out = tokio::time::timeout(
                Duration::from_secs(15),
                platform::tokio_command(&oc_bin.to_string_lossy(), &["--standalone", "auth", "list"])
                    .envs(&env)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output(),
            )
            .await;

            match out {
                Ok(Ok(res)) => {
                    let stdout = strip_terminal_ansi(&String::from_utf8_lossy(&res.stdout)).trim().to_string();
                    let stderr = strip_terminal_ansi(&String::from_utf8_lossy(&res.stderr)).trim().to_string();
                    let combined = format!("{stdout}\n{stderr}");
                    let integrations: Vec<String> = combined
                        .lines()
                        .map(str::trim)
                        .filter(|l| {
                            !l.is_empty()
                                && !l.to_ascii_lowercase().contains("no authenticated integrations")
                                && !l.starts_with("│")
                                && !l.starts_with("┌")
                                && !l.starts_with("└")
                        })
                        .map(ToOwned::to_owned)
                        .collect();
                    if res.status.success() && !integrations.is_empty() {
                        let isolated = !profile.gcloud_config_dir.trim().is_empty();
                        profile.verification_status = if isolated {
                            AuthVerificationStatus::Verified
                        } else {
                            AuthVerificationStatus::SharedKeyring
                        };
                        profile.last_verified_at = Some(now_ts());
                        profile.last_error.clear();
                        if profile.account_hint.trim().is_empty() {
                            profile.account_hint = redact_text(&integrations[0]);
                        }
                    } else if res.status.success() {
                        profile.verification_status = AuthVerificationStatus::Unverified;
                        profile.last_error = "No OpenCode integrations authenticated yet. Click 'Connect / Re-Login' to run `opencode auth login`.".into();
                    } else {
                        profile.verification_status = AuthVerificationStatus::Failed;
                        profile.last_error = redact_text(if !stderr.is_empty() { &stderr } else { &stdout });
                    }
                }
                Ok(Err(e)) => {
                    profile.verification_status = AuthVerificationStatus::Failed;
                    profile.last_error = format!("Failed invoking `opencode auth list`: {e}");
                }
                Err(_) => {
                    profile.verification_status = AuthVerificationStatus::Failed;
                    profile.last_error = "Timed out running `opencode auth list`.".into();
                }
            }
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        }

        if let Err(cfg_err) = self.validate_profile_configuration(&profile) {
            profile.verification_status = AuthVerificationStatus::Failed;
            profile.last_error = cfg_err;
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        }

        let bin_setting = cli_binary_override
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.db.get_setting_or("cli_binary", "agy"));

        let Some(resolved_bin) = which_binary(&bin_setting) else {
            profile.verification_status = AuthVerificationStatus::Failed;
            profile.last_error = format!("CLI binary '{bin_setting}' not found on PATH.");
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        };

        let env = self.build_process_env(&profile);
        let fut = platform::tokio_command(&resolved_bin.to_string_lossy(), &["usage", "--json"])
            .envs(&env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();

        let output = match tokio::time::timeout(Duration::from_secs(20), fut).await {
            Ok(Ok(out)) => out,
            Ok(Err(e)) => {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = format!("Failed invoking CLI: {e}");
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            }
            Err(_) => {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = "Timed out running `agy usage --json`.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let combined = format!("{stdout}\n{stderr}");

        if !output.status.success() {
            if let Some((CliFailureKind::RateLimit, msg)) = classify_cli_failure(&combined) {
                profile.verification_status = AuthVerificationStatus::RateLimited;
                profile.last_error = msg;
            } else if let Some((_, msg)) = classify_cli_failure(&combined) {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = msg;
            } else {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = redact_text(if !stderr.is_empty() { &stderr } else { &stdout });
            }
            self.db.upsert_auth_profile(&profile)?;
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
            return Ok(profile);
        }

        let parsed: Value = match serde_json::from_str(&stdout) {
            Ok(v) => v,
            Err(_) => {
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = "CLI returned invalid JSON for `usage --json`.".into();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok(profile);
            }
        };

        let mut buckets = Vec::new();
        if let Some(groups) = parsed
            .pointer("/command/data/groups")
            .and_then(|v| v.as_array())
        {
            for grp in groups {
                let grp_name = grp.get("name").and_then(|v| v.as_str()).unwrap_or("Quota");
                if let Some(b_arr) = grp.get("buckets").and_then(|v| v.as_array()) {
                    for b in b_arr {
                        let raw_b_name = b
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let full_name = if raw_b_name.is_empty() {
                            grp_name.to_string()
                        } else if raw_b_name.eq_ignore_ascii_case(grp_name) {
                            raw_b_name.to_string()
                        } else {
                            format!("{grp_name} — {raw_b_name}")
                        };
                        buckets.push(QuotaBucket {
                            bucket_id: b
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            name: full_name,
                            description: b
                                .get("description")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            window: b
                                .get("window")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string(),
                            remaining_fraction: b
                                .get("remaining_fraction")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(1.0),
                            reset_time: b
                                .get("reset_time")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string(),
                        });
                    }
                }
            }
        }

        let all_exhausted =
            !buckets.is_empty() && buckets.iter().all(|b| b.remaining_fraction <= 0.0);
        profile.quota_buckets = buckets;
        profile.last_verified_at = Some(now_ts());
        if all_exhausted {
            profile.verification_status = AuthVerificationStatus::RateLimited;
            profile.last_error = "All reported quota buckets are at 0% remaining.".into();
        } else if profile.auth_mode == AuthMode::OsKeyring {
            profile.verification_status = AuthVerificationStatus::SharedKeyring;
            profile.last_error.clear();
        } else {
            profile.verification_status = AuthVerificationStatus::Verified;
            profile.last_error.clear();
        }

        self.db.upsert_auth_profile(&profile)?;
        self.event_bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: "system".into(),
            level: "INFO".into(),
            message: format!(
                "Verified account '{}' ({}) -> {} ({} quota buckets).",
                profile.name,
                profile.auth_mode.as_str(),
                profile.verification_status.label(),
                profile.quota_buckets.len()
            ),
            task_id: None,
        });
        self.event_bus
            .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
        Ok(profile)
    }

    /// Discover the real models usable by ONE specific account profile (never mixing other accounts/providers).
    pub async fn discover_models_for_profile(
        &self,
        profile: &AuthProfile,
    ) -> Vec<crate::cli_adapter::ModelInfo> {
        match profile.auth_mode {
            AuthMode::Mock => vec![crate::cli_adapter::ModelInfo {
                model_id: "mock-model".into(),
                display_name: "Mock CLI Model".into(),
            }],
            AuthMode::CodexHome => {
                let dir = if profile.gcloud_config_dir.trim().is_empty() {
                    None
                } else {
                    Some(profile.gcloud_config_dir.trim())
                };
                if let Some(d) = dir
                    && !Path::new(d).is_dir()
                {
                    return Vec::new();
                }
                crate::cli_adapter::CliAdapter::read_codex_models_from_dir(dir)
            }
            AuthMode::OpenCodeHome => {
                let dir = profile.gcloud_config_dir.trim();
                if !dir.is_empty() && !Path::new(dir).is_dir() {
                    return Vec::new();
                }
                let env = self.build_process_env(profile);
                crate::cli_adapter::CliAdapter::list_opencode_models(&env).await
            }
            AuthMode::OsKeyring | AuthMode::Adc => {
                if self.validate_profile_configuration(profile).is_err() {
                    return Vec::new();
                }
                let bin = self.db.get_setting_or("cli_binary", "agy");
                let env = self.build_process_env(profile);
                crate::cli_adapter::CliAdapter::new(bin)
                    .list_models_with_env(Some(&env))
                    .await
            }
        }
    }

    pub async fn verify_all_profiles(&self) -> Vec<AuthProfile> {
        let profiles = self.db.list_auth_profiles();
        let mut set = tokio::task::JoinSet::new();
        for p in &profiles {
            let mgr = self.clone();
            let pid = p.profile_id.clone();
            set.spawn(async move { mgr.verify_profile(&pid, None).await });
        }
        while let Some(_res) = set.join_next().await {}
        let updated = self.db.list_auth_profiles();
        let online = updated
            .iter()
            .filter(|p| p.verification_status.is_online())
            .count();
        self.event_bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: "system".into(),
            level: "INFO".into(),
            message: format!(
                "Verified all {} account(s): {} online.",
                updated.len(),
                online
            ),
            task_id: None,
        });
        updated
    }

    pub async fn connect_profile(
        &self,
        profile_id: &str,
        allow_interactive: bool,
    ) -> Result<(bool, String, AuthProfile)> {
        let Some(mut profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };

        if profile.auth_mode == AuthMode::Mock {
            let v = self.verify_profile(profile_id, None).await?;
            return Ok((true, format!("Connected mock profile '{}'.", v.name), v));
        }

        if matches!(
            profile.auth_mode,
            AuthMode::CodexHome | AuthMode::OpenCodeHome
        ) {
            let v = self.verify_profile(profile_id, None).await?;
            if v.verification_status.is_online() {
                return Ok((
                    true,
                    format!("Connected '{}' ({}).", v.name, v.verification_status.label()),
                    v,
                ));
            }
            if !allow_interactive {
                return Ok((false, v.last_error.clone(), v));
            }
            if let Ok((argv, env)) = self.prepare_login_command_with_method(profile_id, None)
                && !argv.is_empty()
            {
                let _ = tokio::time::timeout(
                    Duration::from_secs(120),
                    platform::tokio_command(&argv[0], &argv[1..]).envs(&env).status(),
                )
                .await;
            }
            let after = self.verify_profile(profile_id, None).await?;
            let ok = after.verification_status.is_online();
            let msg = if ok {
                format!("Connected '{}' ({}).", after.name, after.verification_status.label())
            } else {
                after.last_error.clone()
            };
            return Ok((ok, msg, after));
        }

        if profile.auth_mode == AuthMode::OsKeyring {
            let v = self.verify_profile(profile_id, None).await?;
            if v.verification_status.is_online() {
                return Ok((
                    true,
                    format!(
                        "Connected '{}' to active OS Keyring OAuth session (shared single-keyring login).",
                        v.name
                    ),
                    v,
                ));
            }
            if !allow_interactive {
                return Ok((false, v.last_error.clone(), v));
            }

            let bin_setting = self.db.get_setting_or("cli_binary", "agy");
            if let Some(bin) = which_binary(&bin_setting) {
                let env = self.build_process_env(&profile);
                let _ = tokio::time::timeout(
                    Duration::from_secs(120),
                    platform::tokio_command(&bin.to_string_lossy(), &["acp", "--login"])
                        .envs(&env)
                        .status(),
                )
                .await;
            }
            let after = self.verify_profile(profile_id, None).await?;
            let ok = after.verification_status.is_online();
            let msg = if ok {
                format!("Connected '{}' via official `agy acp --login`.", after.name)
            } else {
                after.last_error.clone()
            };
            return Ok((ok, msg, after));
        }

        // AuthMode::Adc
        if self.validate_profile_configuration(&profile).is_err() {
            let Some(gcloud_bin) = which_binary("gcloud") else {
                let msg = concat!(
                    "BLOCKED: `gcloud` CLI is not installed on this machine and no external ",
                    "ADC JSON path was supplied. Install Google Cloud CLI (`pacman -S google-cloud-cli` on Arch Linux, ",
                    "`brew install --cask google-cloud-cli` on macOS, or Google Cloud SDK Installer on Windows) ",
                    "to authenticate separate Gmail accounts into isolated `CLOUDSDK_CONFIG` ",
                    "directories, or select an existing ADC JSON file."
                )
                .to_string();
                profile.verification_status = AuthVerificationStatus::Unverified;
                profile.last_error = msg.clone();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok((false, msg, profile));
            };

            if !allow_interactive {
                let msg = "ADC credentials not initialized for this slot.".to_string();
                profile.last_error = msg.clone();
                self.db.upsert_auth_profile(&profile)?;
                return Ok((false, msg, profile));
            }

            let cfg_dir = if profile.gcloud_config_dir.trim().is_empty() {
                dirs::config_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("neo-a2a-desktop")
                    .join("gcloud")
                    .join(&profile.profile_id)
            } else {
                PathBuf::from(&profile.gcloud_config_dir)
            };
            std::fs::create_dir_all(&cfg_dir)?;
            profile.gcloud_config_dir = cfg_dir.to_string_lossy().into_owned();
            self.db.upsert_auth_profile(&profile)?;

            let env = self.build_process_env(&profile);
            let login_res = tokio::time::timeout(
                Duration::from_secs(120),
                platform::tokio_command(
                    &gcloud_bin.to_string_lossy(),
                    &["auth", "application-default", "login"],
                )
                .envs(&env)
                .output(),
            )
            .await;

            if let Ok(Ok(out)) = login_res
                && !out.status.success()
            {
                let err = redact_text(&String::from_utf8_lossy(&out.stderr));
                profile.verification_status = AuthVerificationStatus::Failed;
                profile.last_error = err.clone();
                self.db.upsert_auth_profile(&profile)?;
                self.event_bus
                    .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
                return Ok((false, err, profile));
            }
        }

        let verified = self.verify_profile(profile_id, None).await?;
        let ok = verified.verification_status == AuthVerificationStatus::Verified;
        let msg = if ok {
            format!(
                "Connected & experimentally verified isolated ADC account '{}'.",
                verified.name
            )
        } else {
            verified.last_error.clone()
        };
        Ok((ok, msg, verified))
    }

    pub fn disconnect_profile(
        &self,
        profile_id: &str,
        purge_managed_adc: bool,
    ) -> Result<(bool, String, AuthProfile)> {
        let Some(mut profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };

        if !profile.secret_label.is_empty() {
            self.vault.delete_secret(&profile.profile_id);
            profile.secret_label.clear();
        }

        if purge_managed_adc && !profile.gcloud_config_dir.is_empty() {
            let app_cfg = dirs::config_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("neo-a2a-desktop");
            let base = Path::new(&profile.gcloud_config_dir);
            if base.starts_with(&app_cfg) {
                for rel in [
                    "application_default_credentials.json",
                    "auth.json",
                    ".local/share/opencode/auth.json",
                ] {
                    let f = base.join(rel);
                    if f.is_file() {
                        let _ = std::fs::remove_file(f);
                    }
                }
            }
        }

        profile.verification_status = AuthVerificationStatus::Unverified;
        profile.last_verified_at = None;
        profile.last_error.clear();
        profile.quota_buckets.clear();
        self.db.upsert_auth_profile(&profile)?;
        self.db.record_audit(
            "auth_disconnect",
            profile_id,
            &format!("Safely disconnected account '{}'.", profile.name),
        );
        self.event_bus.emit_log(LogEntry {
            timestamp: now_ts(),
            agent_id: "system".into(),
            level: "INFO".into(),
            message: format!("Disconnected account '{}' safely.", profile.name),
            task_id: None,
        });
        self.event_bus
            .publish(AppEvent::AuthProfileUpdated(profile.profile_id.clone()));
        Ok((
            true,
            format!("Disconnected '{}' safely.", profile.name),
            profile,
        ))
    }

    pub fn mark_rate_limited(&self, profile_id: &str, reason: &str) {
        if let Some(mut profile) = self.db.get_auth_profile(profile_id) {
            profile.verification_status = AuthVerificationStatus::RateLimited;
            profile.last_error = redact_text(reason);
            let _ = self.db.upsert_auth_profile(&profile);
            self.db.record_audit(
                "rate_limit",
                profile_id,
                &format!(
                    "Rate limit reached ({reason}). Auto-switch is policy-locked OFF; pausing bound agents."
                ),
            );
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile_id.to_string()));
        }
    }

    pub fn mark_auth_error(&self, profile_id: &str, reason: &str) {
        if let Some(mut profile) = self.db.get_auth_profile(profile_id) {
            profile.verification_status = AuthVerificationStatus::Failed;
            profile.last_error = redact_text(reason);
            let _ = self.db.upsert_auth_profile(&profile);
            self.db.record_audit("auth_error", profile_id, reason);
            self.event_bus
                .publish(AppEvent::AuthProfileUpdated(profile_id.to_string()));
        }
    }

    pub fn bind_profile_to_agent(&self, profile_id: &str, agent_id: &str) -> Result<()> {
        let Some(profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };
        let Some(mut agent) = self.db.get_agent_profile(agent_id) else {
            bail!("Unknown agent: {agent_id}");
        };
        if agent.auth_profile_id == profile.profile_id {
            return Ok(());
        }
        agent.auth_profile_id = profile.profile_id.clone();
        self.db.upsert_agent_profile(&agent)?;
        self.db.record_audit(
            "agent_auth_bind",
            agent_id,
            &format!(
                "Bound {} to account '{}' ({}).",
                agent.display_name,
                profile.name,
                profile.auth_mode.as_str()
            ),
        );
        self.event_bus
            .publish(AppEvent::AgentStateChanged(agent.agent_id));
        Ok(())
    }

    pub fn prepare_interactive_login_command(
        &self,
        profile_id: &str,
    ) -> Result<(Vec<String>, HashMap<String, String>)> {
        self.prepare_login_command_with_method(profile_id, None)
    }

    pub fn prepare_login_command_with_method(
        &self,
        profile_id: &str,
        method: Option<&str>,
    ) -> Result<(Vec<String>, HashMap<String, String>)> {
        let Some(mut profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };
        match profile.auth_mode {
            AuthMode::OsKeyring => {
                let bin_setting = self.db.get_setting_or("cli_binary", "agy");
                let Some(bin) = which_binary(&bin_setting) else {
                    bail!("CLI binary '{bin_setting}' not found on PATH.");
                };
                let env = self.build_process_env(&profile);
                Ok((
                    vec![
                        bin.to_string_lossy().into_owned(),
                        "acp".into(),
                        "--login".into(),
                    ],
                    env,
                ))
            }
            AuthMode::Adc => {
                let Some(gcloud_bin) = which_binary("gcloud") else {
                    bail!(
                        "BLOCKED: `gcloud` CLI is not installed on PATH. Install `google-cloud-cli` for interactive isolated ADC login, browse to an external ADC JSON file, or switch this slot to Codex/OpenCode in Accounts."
                    );
                };
                let cfg_dir = if profile.gcloud_config_dir.trim().is_empty() {
                    self.managed_profile_dir(AuthMode::Adc, &profile.profile_id)
                } else {
                    PathBuf::from(&profile.gcloud_config_dir)
                };
                std::fs::create_dir_all(&cfg_dir)?;
                profile.gcloud_config_dir = cfg_dir.to_string_lossy().into_owned();
                self.db.upsert_auth_profile(&profile)?;
                let env = self.build_process_env(&profile);
                Ok((
                    vec![
                        gcloud_bin.to_string_lossy().into_owned(),
                        "auth".into(),
                        "application-default".into(),
                        "login".into(),
                    ],
                    env,
                ))
            }
            AuthMode::CodexHome => {
                let Some(codex_bin) = which_binary("codex") else {
                    bail!("`codex` CLI binary is not installed on PATH.");
                };
                if !profile.gcloud_config_dir.trim().is_empty() {
                    std::fs::create_dir_all(profile.gcloud_config_dir.trim())?;
                }
                let env = self.build_process_env(&profile);
                let mut argv = vec![codex_bin.to_string_lossy().into_owned(), "login".into()];
                if method == Some("device") {
                    argv.push("--device-auth".into());
                }
                Ok((argv, env))
            }
            AuthMode::OpenCodeHome => {
                let Some(oc_bin) = which_binary("opencode") else {
                    bail!("`opencode` CLI binary is not installed on PATH.");
                };
                if !profile.gcloud_config_dir.trim().is_empty() {
                    let base = PathBuf::from(profile.gcloud_config_dir.trim());
                    std::fs::create_dir_all(base.join(".local/share/opencode"))?;
                    std::fs::create_dir_all(base.join(".config"))?;
                }
                let env = self.build_process_env(&profile);
                Ok((
                    vec![
                        oc_bin.to_string_lossy().into_owned(),
                        "--standalone".into(),
                        "auth".into(),
                        "login".into(),
                    ],
                    env,
                ))
            }
            AuthMode::Mock => {
                bail!("Mock profile does not require interactive login.");
            }
        }
    }

    pub async fn login_codex_with_api_key(
        &self,
        profile_id: &str,
        api_key: &str,
    ) -> Result<(bool, String, AuthProfile)> {
        let Some(profile) = self.db.get_auth_profile(profile_id) else {
            bail!("Unknown auth profile: {profile_id}");
        };
        if profile.auth_mode != AuthMode::CodexHome {
            bail!("API key login via `codex login --with-api-key` requires a Codex account profile.");
        }
        let key_trimmed = api_key.trim();
        if key_trimmed.is_empty() {
            bail!("API key cannot be empty.");
        }
        let Some(codex_bin) = which_binary("codex") else {
            bail!("`codex` CLI binary not found on PATH.");
        };
        if !profile.gcloud_config_dir.trim().is_empty() {
            std::fs::create_dir_all(profile.gcloud_config_dir.trim())?;
        }
        let env = self.build_process_env(&profile);

        let mut child = platform::tokio_command(
            &codex_bin.to_string_lossy(),
            &["login", "--with-api-key"],
        )
        .envs(&env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            stdin.write_all(key_trimmed.as_bytes()).await?;
            stdin.write_all(b"\n").await?;
            stdin.shutdown().await?;
        }
        let out = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output()).await??;
        let verified = self.verify_profile(profile_id, None).await?;
        let ok = out.status.success() && verified.verification_status.is_online();
        let msg = if ok {
            format!("Connected '{}' via `codex login --with-api-key`.", verified.name)
        } else {
            let err = strip_terminal_ansi(&String::from_utf8_lossy(&out.stderr)).trim().to_string();
            if !err.is_empty() {
                redact_text(&err)
            } else {
                verified.last_error.clone()
            }
        };
        Ok((ok, msg, verified))
    }
}
