//! Multi-provider CLI adapter (`agy`, `codex`, `opencode`, `claude`, `gemini`, `custom`)
//! using verified flags from each tool's `--help` output and parsing NDJSON/JSONL events.

use crate::auth::{strip_terminal_ansi, which_binary};
use crate::models::{AgentProfile, AiProvider, CliMode, sync_effort_for_model};
use crate::platform;
use crate::redaction::redact_text;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct CliInfo {
    pub binary_path: String,
    pub installed: bool,
    pub version: String,
    pub tmux_available: bool,
    pub git_version: String,
    pub error: String,
}

#[derive(Debug, Clone)]
pub struct ProviderStatus {
    pub provider: AiProvider,
    pub binary: String,
    pub installed: bool,
    pub resolved_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub model_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnStatus {
    Success,
    Error,
    Timeout,
    Cancelled,
    RateLimited,
    AuthError,
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub exit_code: i32,
    pub status: TurnStatus,
    pub response_text: String,
    pub stderr_text: String,
    pub conversation_id: String,
    pub reported_model: String,
    pub duration_seconds: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub total_tokens: u64,
    pub step_count: u32,
}

impl TurnResult {
    pub fn empty(status: TurnStatus, exit_code: i32) -> Self {
        Self {
            exit_code,
            status,
            response_text: String::new(),
            stderr_text: String::new(),
            conversation_id: String::new(),
            reported_model: String::new(),
            duration_seconds: 0.0,
            input_tokens: 0,
            output_tokens: 0,
            thinking_tokens: 0,
            total_tokens: 0,
            step_count: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedEvent {
    pub kind: String, // init | step_update | result | raw
    pub conversation_id: String,
    pub model: String,
    pub permission_mode: String,
    pub step_index: Option<u32>,
    pub step_type: String,
    pub step_state: String,
    pub text_delta: String,
    pub final_response: String,
    pub status: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub total_tokens: u64,
    pub raw: String,
}

fn s(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string()
}
fn n(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(|x| x.as_u64()).unwrap_or(0)
}

pub fn split_args_safely(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in raw.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && !in_single {
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if ch.is_whitespace() && !in_single && !in_double {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn detect_installed_providers(agy_override: &str) -> Vec<ProviderStatus> {
    [
        AiProvider::Agy,
        AiProvider::Codex,
        AiProvider::OpenCode,
        AiProvider::Claude,
        AiProvider::Gemini,
    ]
    .into_iter()
    .map(|provider| {
        let bin = if provider == AiProvider::Agy && !agy_override.trim().is_empty() {
            agy_override.trim().to_string()
        } else {
            provider.default_binary().to_string()
        };
        let resolved = which_binary(&bin)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        ProviderStatus {
            provider,
            binary: bin,
            installed: !resolved.is_empty(),
            resolved_path: resolved,
        }
    })
    .collect()
}

/// Parse one NDJSON/JSONL line emitted by `agy --output-format stream-json`,
/// `codex exec --json`, or `opencode run --format json`.
pub fn parse_stream_json_line(line: &str) -> ParsedEvent {
    let line = line.trim();
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return ParsedEvent {
            kind: "raw".into(),
            raw: redact_text(line),
            ..Default::default()
        };
    };

    // 1. Official `agy` schema (`event`: init | step_update | result)
    if let Some(ev) = v.get("event").and_then(|e| e.as_str()) {
        return match ev {
            "init" => {
                let init = v.get("init").cloned().unwrap_or(Value::Null);
                ParsedEvent {
                    kind: "init".into(),
                    conversation_id: s(&v, "conversation_id"),
                    model: s(&init, "model"),
                    permission_mode: s(&init, "permission_mode"),
                    raw: redact_text(line),
                    ..Default::default()
                }
            }
            "step_update" => {
                let st = v.get("step_update").cloned().unwrap_or(Value::Null);
                let usage = st.get("usage").cloned().unwrap_or(Value::Null);
                ParsedEvent {
                    kind: "step_update".into(),
                    conversation_id: s(&st, "conversation_id"),
                    step_index: st.get("step_index").and_then(|x| x.as_u64()).map(|x| x as u32),
                    step_type: s(&st, "step_type"),
                    step_state: s(&st, "state"),
                    text_delta: redact_text(&s(&st, "text_delta")),
                    input_tokens: n(&usage, "input_tokens"),
                    output_tokens: n(&usage, "output_tokens"),
                    thinking_tokens: n(&usage, "thinking_tokens"),
                    total_tokens: n(&usage, "total_tokens"),
                    raw: redact_text(line),
                    ..Default::default()
                }
            }
            "result" => {
                let r = v.get("result").cloned().unwrap_or(Value::Null);
                let usage = r.get("usage").cloned().unwrap_or(Value::Null);
                ParsedEvent {
                    kind: "result".into(),
                    conversation_id: s(&r, "conversation_id"),
                    status: s(&r, "status"),
                    final_response: redact_text(&s(&r, "response")),
                    input_tokens: n(&usage, "input_tokens"),
                    output_tokens: n(&usage, "output_tokens"),
                    thinking_tokens: n(&usage, "thinking_tokens"),
                    total_tokens: n(&usage, "total_tokens"),
                    raw: redact_text(line),
                    ..Default::default()
                }
            }
            _ => ParsedEvent {
                kind: "raw".into(),
                raw: redact_text(line),
                ..Default::default()
            },
        };
    }

    // 2. Official `codex exec --json` & `opencode run --format json` (`type` field)
    if let Some(ty) = v.get("type").and_then(|t| t.as_str()) {
        match ty {
            "thread.started" => {
                return ParsedEvent {
                    kind: "init".into(),
                    conversation_id: s(&v, "thread_id"),
                    model: "codex".into(),
                    permission_mode: "exec".into(),
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            "item.completed" => {
                let item = v.get("item").cloned().unwrap_or(Value::Null);
                let item_type = s(&item, "type");
                let text = s(&item, "text");
                if item_type == "agent_message" && !text.is_empty() {
                    return ParsedEvent {
                        kind: "step_update".into(),
                        step_type: "agent_message".into(),
                        step_state: "DONE".into(),
                        text_delta: redact_text(&text),
                        raw: redact_text(line),
                        ..Default::default()
                    };
                }
                return ParsedEvent {
                    kind: "step_update".into(),
                    step_type: if item_type.is_empty() { "item".into() } else { item_type },
                    step_state: "DONE".into(),
                    text_delta: redact_text(&text),
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            "turn.completed" => {
                let usage = v.get("usage").cloned().unwrap_or(Value::Null);
                let in_t = n(&usage, "input_tokens");
                let out_t = n(&usage, "output_tokens");
                let think_t = n(&usage, "reasoning_output_tokens");
                return ParsedEvent {
                    kind: "result".into(),
                    status: "SUCCESS".into(),
                    input_tokens: in_t,
                    output_tokens: out_t,
                    thinking_tokens: think_t,
                    total_tokens: in_t + out_t + think_t,
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            "step_start" => {
                // OpenCode session start event (`{"type":"step_start","sessionID":"ses_..."}`)
                return ParsedEvent {
                    kind: "init".into(),
                    conversation_id: s(&v, "sessionID"),
                    model: "opencode".into(),
                    permission_mode: "run".into(),
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            "text" => {
                // OpenCode JSON event (`{"type":"text","sessionID":"...","part":{"text":"..."}}`)
                let part_txt = v
                    .pointer("/part/text")
                    .and_then(|x| x.as_str())
                    .map(redact_text)
                    .unwrap_or_default();
                return ParsedEvent {
                    kind: "step_update".into(),
                    conversation_id: s(&v, "sessionID"),
                    step_type: "text".into(),
                    step_state: "DONE".into(),
                    text_delta: part_txt,
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            "step_finish" => {
                // OpenCode step usage (`{"type":"step_finish","sessionID":"...","part":{"tokens":{"input":...,"output":...,"reasoning":...,"total":...}}}`)
                let tok = v.pointer("/part/tokens").cloned().unwrap_or(Value::Null);
                let in_t = n(&tok, "input");
                let out_t = n(&tok, "output");
                let think_t = n(&tok, "reasoning");
                let tot_raw = n(&tok, "total");
                let tot = if tot_raw > 0 { tot_raw } else { in_t + out_t + think_t };
                return ParsedEvent {
                    kind: "step_update".into(),
                    conversation_id: s(&v, "sessionID"),
                    step_type: "step_finish".into(),
                    step_state: "DONE".into(),
                    input_tokens: in_t,
                    output_tokens: out_t,
                    thinking_tokens: think_t,
                    total_tokens: tot,
                    raw: redact_text(line),
                    ..Default::default()
                };
            }
            _ => {}
        }
        if matches!(ty, "error" | "turn.failed") || (ty.is_empty() && v.get("error").is_some()) {
            let err_val = v.get("error");
            let err_obj = err_val.filter(|x| x.is_object());
            let mut parts: Vec<String> = Vec::new();
            if let Some(msg) = err_obj
                .and_then(|o| o.get("message").or_else(|| o.pointer("/data/message")))
                .or_else(|| err_val.filter(|x| x.is_string()))
                .or_else(|| v.get("message"))
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|x| !x.is_empty())
            {
                parts.push(msg.to_string());
            }
            let code_str = err_obj
                .and_then(|o| {
                    o.get("type")
                        .or_else(|| o.get("name"))
                        .or_else(|| o.get("code"))
                        .and_then(|x| x.as_str())
                })
                .unwrap_or("")
                .trim()
                .to_string();
            let status_num = err_obj.and_then(|o| {
                o.get("status")
                    .or_else(|| o.pointer("/data/statusCode"))
                    .and_then(|x| x.as_u64())
            });
            let mut meta = Vec::new();
            if !code_str.is_empty() {
                meta.push(code_str.clone());
            }
            if let Some(st) = status_num {
                meta.push(format!("status {st}"));
            }
            let detail = match (parts.first(), meta.is_empty()) {
                (Some(msg), false) => format!("{msg} ({})", meta.join(", ")),
                (Some(msg), true) => msg.clone(),
                (None, false) => meta.join(", "),
                (None, true) => line.trim().to_string(),
            };
            let conv_id = ["sessionID", "session_id", "conversation_id"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
                .unwrap_or("")
                .to_string();
            return ParsedEvent {
                kind: "error".into(),
                conversation_id: conv_id,
                status: code_str,
                final_response: redact_text(&detail),
                raw: redact_text(line),
                ..Default::default()
            };
        }
    }

    ParsedEvent {
        kind: "raw".into(),
        raw: redact_text(line),
        ..Default::default()
    }
}

#[derive(Clone)]
pub struct CliAdapter {
    pub binary: String,
}

impl CliAdapter {
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    pub fn resolve_binary(&self) -> Option<String> {
        which_binary(&self.binary).map(|p| p.to_string_lossy().into_owned())
    }

    pub fn resolve_binary_for_profile(&self, profile: &AgentProfile) -> String {
        let candidate = if !profile.cli_binary.trim().is_empty() {
            profile.cli_binary.trim()
        } else if profile.provider == AiProvider::Agy {
            &self.binary
        } else {
            profile.provider.default_binary()
        };
        which_binary(candidate)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| candidate.to_string())
    }

    pub async fn inspect_environment(&self) -> CliInfo {
        let mut info = CliInfo {
            tmux_available: which_binary("tmux").is_some(),
            ..Default::default()
        };
        if let Ok(Ok(o)) = tokio::time::timeout(
            Duration::from_secs(5),
            platform::tokio_command("git", &["--version"]).output(),
        )
        .await
        {
            info.git_version = String::from_utf8_lossy(&o.stdout).trim().to_string();
        }
        let Some(bin) = self.resolve_binary() else {
            info.binary_path = self.binary.clone();
            info.error = format!("CLI binary '{}' not found on PATH.", self.binary);
            return info;
        };
        info.binary_path = bin.clone();
        match tokio::time::timeout(
            Duration::from_secs(10),
            platform::tokio_command(&bin, &["--version"]).output(),
        )
        .await
        {
            Ok(Ok(o)) if o.status.success() => {
                info.installed = true;
                info.version = String::from_utf8_lossy(&o.stdout).trim().to_string();
            }
            Ok(Ok(o)) => info.error = redact_text(String::from_utf8_lossy(&o.stderr).trim()),
            Ok(Err(e)) => info.error = e.to_string(),
            Err(_) => info.error = "Timed out running --version".into(),
        }
        info
    }

    /// Parse `agy models` (`id  Display`) or `opencode models` (`provider/id`) output.
    pub fn parse_cli_model_lines(text: &str) -> Vec<ModelInfo> {
        let cleaned = strip_terminal_ansi(text);
        let mut models = Vec::new();
        for raw in cleaned.split(['\n', '\r']) {
            let line = raw.trim();
            if line.is_empty()
                || line.contains("Fetching available models")
                || line.starts_with("Available ")
            {
                continue;
            }
            let mut it = line.splitn(2, char::is_whitespace);
            let id = it.next().unwrap_or("").trim();
            let disp = it.next().unwrap_or(id).trim();
            let valid = !id.is_empty()
                && !id.starts_with('-')
                && !id.ends_with(':')
                && id
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && id.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':')
                });
            if valid && !models.iter().any(|m: &ModelInfo| m.model_id == id) {
                models.push(ModelInfo {
                    model_id: id.into(),
                    display_name: disp.into(),
                });
            }
        }
        models
    }

    /// Query `agy models` with optional isolated account environment.
    pub async fn list_models_with_env(&self, env: Option<&HashMap<String, String>>) -> Vec<ModelInfo> {
        let Some(bin) = self.resolve_binary() else {
            return Vec::new();
        };
        let mut cmd = platform::tokio_command(&bin, &["models"]);
        if let Some(vars) = env {
            cmd.env_clear().envs(vars);
        }
        let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        Self::parse_cli_model_lines(&String::from_utf8_lossy(&out.stdout))
    }

    /// Query `agy models`. Returns an empty list on any failure (never fabricates models).
    pub async fn list_models(&self) -> Vec<ModelInfo> {
        self.list_models_with_env(None).await
    }

    /// Query `opencode --standalone models` for a specific OpenCode account environment.
    pub async fn list_opencode_models(env: &HashMap<String, String>) -> Vec<ModelInfo> {
        let Some(oc_bin) = which_binary("opencode") else {
            return Vec::new();
        };
        let Ok(Ok(out)) = tokio::time::timeout(
            Duration::from_secs(15),
            platform::tokio_command(&oc_bin.to_string_lossy(), &["--standalone", "models"])
                .env_clear()
                .envs(env)
                .output(),
        )
        .await
        else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        Self::parse_cli_model_lines(&String::from_utf8_lossy(&out.stdout))
    }

    /// Read real visible Codex models for a specific `CODEX_HOME` directory (or default `~/.codex`)
    /// from `models_cache.json` + top-level `model = "..."` in `config.toml` (zero secrets read).
    pub fn read_codex_models_from_dir(codex_home: Option<&str>) -> Vec<ModelInfo> {
        let dir = match codex_home.map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => PathBuf::from(p),
            None => match dirs::home_dir() {
                Some(h) => h.join(".codex"),
                None => return Vec::new(),
            },
        };
        let cache_path = dir.join("models_cache.json");
        let Ok(raw) = std::fs::read_to_string(&cache_path) else {
            return Vec::new();
        };
        let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
            return Vec::new();
        };
        let Some(arr) = parsed.get("models").and_then(|v| v.as_array()) else {
            return Vec::new();
        };

        let mut list_visible = Vec::new();
        let mut all_slugs = Vec::new();
        for item in arr {
            let slug = item
                .get("slug")
                .or_else(|| item.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if slug.is_empty() {
                continue;
            }
            let disp = item
                .get("display_name")
                .and_then(|v| v.as_str())
                .unwrap_or(slug)
                .trim();
            let info = ModelInfo {
                model_id: slug.into(),
                display_name: disp.into(),
            };
            if item.get("visibility").and_then(|v| v.as_str()) == Some("list") {
                list_visible.push(info.clone());
            }
            all_slugs.push(info);
        }
        let mut models = if list_visible.is_empty() {
            all_slugs
        } else {
            list_visible
        };

        // Put the account's active configured default model from `config.toml` first if present.
        if let Ok(cfg) = std::fs::read_to_string(dir.join("config.toml")) {
            for line in cfg.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("model")
                    && let Some(rhs) = rest.trim_start().strip_prefix('=')
                {
                    let val = rhs.trim().trim_matches(['"', '\'']).trim();
                    if !val.is_empty() {
                        if let Some(pos) = models.iter().position(|m| m.model_id == val) {
                            let m = models.remove(pos);
                            models.insert(0, m);
                        } else {
                            models.insert(
                                0,
                                ModelInfo {
                                    model_id: val.into(),
                                    display_name: format!("{val} (Account Config)"),
                                },
                            );
                        }
                    }
                    break;
                }
            }
        }
        models
    }

    /// Backwards-compatible `agy` command builder (element 0 is executable).
    pub fn build_command(
        &self,
        profile: &AgentProfile,
        prompt: &str,
        timeout_seconds: u64,
        conversation_id: &str,
    ) -> Vec<String> {
        self.build_command_with_cwd(profile, prompt, ".", timeout_seconds, conversation_id)
    }

    /// Build exact non-interactive CLI argument vector for any configured `AiProvider`.
    pub fn build_command_with_cwd(
        &self,
        profile: &AgentProfile,
        prompt: &str,
        cwd: &str,
        timeout_seconds: u64,
        conversation_id: &str,
    ) -> Vec<String> {
        self.build_command_with_options(
            profile,
            prompt,
            cwd,
            timeout_seconds,
            conversation_id,
            false,
        )
    }

    /// Build exact non-interactive CLI argument vector with explicit global Auto-Permission override.
    pub fn build_command_with_options(
        &self,
        profile: &AgentProfile,
        prompt: &str,
        cwd: &str,
        timeout_seconds: u64,
        conversation_id: &str,
        auto_permission: bool,
    ) -> Vec<String> {
        let bin = self.resolve_binary_for_profile(profile);
        let extras = split_args_safely(&profile.extra_args);
        let effective_auto = auto_permission && profile.cli_mode != CliMode::Plan;

        match profile.provider {
            AiProvider::Agy => {
                let effective_mode = if effective_auto {
                    CliMode::Auto.as_str()
                } else {
                    profile.cli_mode.as_str()
                };
                let model_trim = profile.model.trim();
                let effective_effort = sync_effort_for_model(model_trim, profile.effort);
                let mut c = vec![
                    bin,
                    "-p".into(),
                    prompt.into(),
                    "--output-format".into(),
                    "stream-json".into(),
                    "--mode".into(),
                    effective_mode.into(),
                ];
                if !model_trim.is_empty() {
                    c.push("--model".into());
                    c.push(model_trim.into());
                }
                c.push("--effort".into());
                c.push(effective_effort.as_str().into());
                if auto_permission && profile.cli_mode != CliMode::Plan {
                    c.push("--dangerously-skip-permissions".into());
                }
                if timeout_seconds > 0 {
                    c.push("--print-timeout".into());
                    c.push(format!("{timeout_seconds}s"));
                }
                if profile.sandbox {
                    c.push("--sandbox".into());
                }
                if !conversation_id.is_empty() {
                    c.push("--conversation".into());
                    c.push(conversation_id.into());
                }
                c.extend(extras);
                c
            }
            AiProvider::Codex => {
                let mut c = vec![
                    bin,
                    "exec".into(),
                    "--json".into(),
                    "--skip-git-repo-check".into(),
                    "-C".into(),
                    cwd.into(),
                ];
                if effective_auto && !profile.sandbox {
                    c.push("--dangerously-bypass-approvals-and-sandbox".into());
                } else {
                    c.push("-s".into());
                    c.push(
                        if profile.cli_mode == CliMode::Plan {
                            "read-only".into()
                        } else {
                            "workspace-write".into()
                        },
                    );
                    if effective_auto || profile.cli_mode == CliMode::Auto {
                        c.push("--approve-for-me".into());
                    }
                }
                if !profile.model.trim().is_empty() {
                    c.push("-m".into());
                    c.push(profile.model.trim().into());
                }
                c.extend(extras);
                c.push(prompt.into());
                c
            }
            AiProvider::OpenCode => {
                let mut c = vec![
                    bin,
                    "--standalone".into(),
                    "run".into(),
                    "--format".into(),
                    "json".into(),
                ];
                if !profile.model.trim().is_empty() {
                    c.push("-m".into());
                    c.push(profile.model.trim().into());
                }
                if !conversation_id.is_empty() {
                    c.push("--session".into());
                    c.push(conversation_id.into());
                }
                if profile.cli_mode == CliMode::Auto || effective_auto {
                    c.push("--auto".into());
                }
                c.extend(extras);
                c.push(prompt.into());
                c
            }
            AiProvider::Claude => {
                let mut c = vec![
                    bin,
                    "-p".into(),
                    prompt.into(),
                    "--output-format".into(),
                    "stream-json".into(),
                ];
                if !profile.model.trim().is_empty() {
                    c.push("--model".into());
                    c.push(profile.model.trim().into());
                }
                c.extend(extras);
                c
            }
            AiProvider::Gemini => {
                let mut c = vec![bin, "-p".into(), prompt.into()];
                if !profile.model.trim().is_empty() {
                    c.push("-m".into());
                    c.push(profile.model.trim().into());
                }
                c.extend(extras);
                c
            }
            AiProvider::Custom => {
                let mut c = vec![bin];
                let mut replaced = false;
                for tok in extras {
                    if tok.contains("{prompt}") {
                        c.push(tok.replace("{prompt}", prompt));
                        replaced = true;
                    } else {
                        c.push(tok);
                    }
                }
                if !replaced {
                    c.push(prompt.into());
                }
                c
            }
        }
    }
}
