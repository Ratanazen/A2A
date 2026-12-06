//! Domain models, enums, and structured A2A data types for Neo A2A Desktop.
#![allow(clippy::should_implement_trait)]

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub const APP_ID: &str = "io.neoa2a.Desktop";
pub const APP_NAME: &str = "Neo A2A Desktop";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn now_ts() -> f64 {
    Utc::now().timestamp_millis() as f64 / 1000.0
}

pub fn new_id(prefix: &str) -> String {
    let ts = Utc::now().timestamp_millis();
    let short = &Uuid::new_v4().simple().to_string()[..8];
    format!("{prefix}-{ts:x}-{short}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Architect,
    Developer,
    Tester,
    Reviewer,
}

impl AgentRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Architect => "architect",
            Self::Developer => "developer",
            Self::Tester => "tester",
            Self::Reviewer => "reviewer",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "architect" => Self::Architect,
            "developer" => Self::Developer,
            "tester" => Self::Tester,
            "reviewer" => Self::Reviewer,
            _ => Self::Developer,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Architect => "Agent 1 – Architect",
            Self::Developer => "Agent 2 – Developer",
            Self::Tester => "Agent 3 – Tester / QA",
            Self::Reviewer => "Agent 4 – Reviewer",
        }
    }

    pub fn short_name(&self) -> &'static str {
        match self {
            Self::Architect => "Architect",
            Self::Developer => "Developer",
            Self::Tester => "Tester / QA",
            Self::Reviewer => "Reviewer",
        }
    }

    pub fn index_number(&self) -> u8 {
        match self {
            Self::Architect => 1,
            Self::Developer => 2,
            Self::Tester => 3,
            Self::Reviewer => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Stopped,
    Idle,
    Running,
    Paused,
    PausedRateLimit,
    AuthError,
    Error,
}

impl AgentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::PausedRateLimit => "paused_rate_limit",
            Self::AuthError => "auth_error",
            Self::Error => "error",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Stopped => "Stopped",
            Self::Idle => "Ready / Idle",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::PausedRateLimit => "Rate Limited",
            Self::AuthError => "Auth Error",
            Self::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliMode {
    Plan,
    AcceptEdits,
    Auto,
}

impl CliMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::AcceptEdits => "accept-edits",
            Self::Auto => "auto",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "plan" => Self::Plan,
            "accept-edits" => Self::AcceptEdits,
            "auto" => Self::Auto,
            _ => Self::Plan,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffortLevel {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl EffortLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            "xhigh" => Self::XHigh,
            "max" => Self::Max,
            _ => Self::Medium,
        }
    }
}

/// Extract explicit effort suffix from `agy` model IDs like `gemini-4-hydrogen-medium`.
pub fn parse_model_effort_suffix(model: &str) -> Option<EffortLevel> {
    let m = model.trim().to_ascii_lowercase();
    if m.ends_with("-xhigh") {
        Some(EffortLevel::XHigh)
    } else if m.ends_with("-high") {
        Some(EffortLevel::High)
    } else if m.ends_with("-medium") {
        Some(EffortLevel::Medium)
    } else if m.ends_with("-low") {
        Some(EffortLevel::Low)
    } else if m.ends_with("-max") {
        Some(EffortLevel::Max)
    } else {
        None
    }
}

/// Ensure `--effort` never conflicts with an effort suffix encoded on the model ID.
pub fn sync_effort_for_model(model: &str, current: EffortLevel) -> EffortLevel {
    parse_model_effort_suffix(model).unwrap_or(current)
}

pub fn is_pro_only_agy_model(model: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    m.starts_with("gemini-4-carbon")
        || m.starts_with("gemini-4-neon")
        || m == "gemini-pro-orchestrator"
}

/// Resolve an `agy` agent model against live `agy models` on the current account tier.
/// For non-Pro Gmail tiers (where only `gemini-4-hydrogen-*` is enabled), maps legacy Pro
/// defaults or `gemini-3.8-flash` requests cleanly to the best available Hydrogen Flash tier.
pub fn resolve_agy_model_for_available(
    model: &str,
    available_ids: &[String],
) -> (String, Option<&'static str>) {
    let trimmed = model.trim();
    if trimmed.is_empty() || available_ids.is_empty() || available_ids.iter().any(|id| id == trimmed) {
        return (trimmed.to_string(), None);
    }
    let lower = trimmed.to_ascii_lowercase();
    let target_preferred = if lower.ends_with("-low") || lower.contains("flash-lite") {
        "gemini-4-hydrogen-low"
    } else {
        "gemini-4-hydrogen-medium"
    };
    if available_ids.iter().any(|id| id == target_preferred) {
        let reason = if is_pro_only_agy_model(trimmed) {
            "Non-Pro Gmail account supports Gemini 4 Hydrogen (Pro Carbon/Neon unavailable)"
        } else {
            "Current Gmail `agy` tier supports Gemini 4 Hydrogen (Flash tier)"
        };
        return (target_preferred.to_string(), Some(reason));
    }
    if let Some(first_hyd) = available_ids
        .iter()
        .find(|id| id.starts_with("gemini-4-hydrogen"))
    {
        return (
            first_hyd.clone(),
            Some("Mapped unavailable model to active Gemini 4 Hydrogen tier"),
        );
    }
    (trimmed.to_string(), None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionBackendType {
    Subprocess,
    Tmux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AiProvider {
    Agy,
    Codex,
    OpenCode,
    Claude,
    Gemini,
    Custom,
}

impl AiProvider {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "codex" => Self::Codex,
            "opencode" => Self::OpenCode,
            "claude" => Self::Claude,
            "gemini" => Self::Gemini,
            "custom" => Self::Custom,
            _ => Self::Agy,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Agy => "Antigravity (agy)",
            Self::Codex => "OpenAI Codex (codex)",
            Self::OpenCode => "OpenCode (opencode)",
            Self::Claude => "Claude Code (claude)",
            Self::Gemini => "Gemini CLI (gemini)",
            Self::Custom => "Custom AI CLI",
        }
    }

    pub fn default_binary(&self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Custom => "",
        }
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Agy => "gemini-4-hydrogen-medium",
            Self::Codex => "",
            Self::OpenCode => "",
            Self::Claude => "",
            Self::Gemini => "gemini-3.8-flash",
            Self::Custom => "",
        }
    }
}

impl SessionBackendType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Subprocess => "subprocess",
            Self::Tmux => "tmux",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "tmux" => Self::Tmux,
            _ => Self::Subprocess,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AuthMode {
    OsKeyring,
    Adc,
    CodexHome,
    OpenCodeHome,
    Mock,
}

impl AuthMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OsKeyring => "os_keyring",
            Self::Adc => "adc",
            Self::CodexHome => "codex_home",
            Self::OpenCodeHome => "opencode_home",
            Self::Mock => "mock",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "adc" => Self::Adc,
            "codex_home" => Self::CodexHome,
            "opencode_home" => Self::OpenCodeHome,
            "mock" => Self::Mock,
            _ => Self::OsKeyring,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::OsKeyring => "OS Keyring OAuth (Agy Shared)",
            Self::Adc => "Isolated Gmail / GCP ADC (Agy)",
            Self::CodexHome => "Isolated OpenAI Codex (CODEX_HOME)",
            Self::OpenCodeHome => "Isolated OpenCode (HOME)",
            Self::Mock => "Local Mock CLI",
        }
    }

    pub fn managed_subdir(&self) -> Option<&'static str> {
        match self {
            Self::Adc => Some("gcloud"),
            Self::CodexHome => Some("codex"),
            Self::OpenCodeHome => Some("opencode"),
            _ => None,
        }
    }

    pub fn matches_provider(&self, provider: AiProvider) -> bool {
        match provider {
            AiProvider::Agy => matches!(self, Self::OsKeyring | Self::Adc | Self::Mock),
            AiProvider::Codex => matches!(self, Self::CodexHome | Self::Mock),
            AiProvider::OpenCode => matches!(self, Self::OpenCodeHome | Self::Mock),
            _ => true,
        }
    }

    pub fn default_for_provider(provider: AiProvider) -> Self {
        match provider {
            AiProvider::Codex => Self::CodexHome,
            AiProvider::OpenCode => Self::OpenCodeHome,
            _ => Self::Adc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthVerificationStatus {
    Unverified,
    SharedKeyring,
    Verified,
    Failed,
    RateLimited,
}

impl AuthVerificationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unverified => "unverified",
            Self::SharedKeyring => "shared_keyring",
            Self::Verified => "verified",
            Self::Failed => "failed",
            Self::RateLimited => "rate_limited",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "shared_keyring" => Self::SharedKeyring,
            "verified" => Self::Verified,
            "failed" => Self::Failed,
            "rate_limited" => Self::RateLimited,
            _ => Self::Unverified,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Unverified => "UNVERIFIED",
            Self::SharedKeyring => "SHARED KEYRING",
            Self::Verified => "VERIFIED ISOLATED",
            Self::Failed => "AUTH ERROR",
            Self::RateLimited => "QUOTA PAUSED",
        }
    }

    pub fn is_online(&self) -> bool {
        matches!(self, Self::Verified | Self::SharedKeyring)
    }

    pub fn login_done_label(&self) -> &'static str {
        match self {
            Self::Verified | Self::SharedKeyring => "LOGIN SUCCESS ✓",
            Self::RateLimited => "QUOTA PAUSED",
            Self::Failed => "AUTH ERROR",
            Self::Unverified => "LOGIN REQUIRED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TaskPriority {
    Low = 25,
    Normal = 50,
    High = 75,
    Critical = 100,
}

impl TaskPriority {
    pub fn from_i64(v: i64) -> Self {
        if v >= 100 {
            Self::Critical
        } else if v >= 75 {
            Self::High
        } else if v >= 50 {
            Self::Normal
        } else {
            Self::Low
        }
    }

    pub fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "critical" => Self::Critical,
            "high" => Self::High,
            "low" => Self::Low,
            _ => Self::Normal,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Critical => "Critical",
            Self::High => "High",
            Self::Normal => "Normal",
            Self::Low => "Low",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    Pending,
    Blocked,
    Ready,
    AwaitingApproval,
    Assigned,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Blocked => "blocked",
            Self::Ready => "ready",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Assigned => "assigned",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed_out",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "pending" => Self::Pending,
            "blocked" => Self::Blocked,
            "ready" => Self::Ready,
            "awaiting_approval" => Self::AwaitingApproval,
            "assigned" => Self::Assigned,
            "running" => Self::Running,
            "paused" => Self::Paused,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "timed_out" => Self::TimedOut,
            _ => Self::Pending,
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::TimedOut
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkflowStage {
    Plan,
    Assign,
    Implement,
    Test,
    Review,
    Fix,
    Retest,
    Report,
    Completed,
    Failed,
    Cancelled,
}

impl WorkflowStage {
    pub const PIPELINE: [WorkflowStage; 8] = [
        Self::Plan,
        Self::Assign,
        Self::Implement,
        Self::Test,
        Self::Review,
        Self::Fix,
        Self::Retest,
        Self::Report,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Assign => "assign",
            Self::Implement => "implement",
            Self::Test => "test",
            Self::Review => "review",
            Self::Fix => "fix",
            Self::Retest => "retest",
            Self::Report => "report",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "plan" => Self::Plan,
            "assign" => Self::Assign,
            "implement" => Self::Implement,
            "test" => Self::Test,
            "review" => Self::Review,
            "fix" => Self::Fix,
            "retest" => Self::Retest,
            "report" => Self::Report,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Plan,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Plan => "1. Plan",
            Self::Assign => "2. Assign",
            Self::Implement => "3. Implement",
            Self::Test => "4. Test",
            Self::Review => "5. Review",
            Self::Fix => "6. Fix",
            Self::Retest => "7. Retest",
            Self::Report => "8. Report",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageType {
    Plan,
    Assignment,
    ImplementationReport,
    TestEvidence,
    ReviewVerdict,
    FixRequest,
    RetestEvidence,
    FinalReport,
    Handoff,
    SystemAlert,
}

impl MessageType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Assignment => "assignment",
            Self::ImplementationReport => "implementation_report",
            Self::TestEvidence => "test_evidence",
            Self::ReviewVerdict => "review_verdict",
            Self::FixRequest => "fix_request",
            Self::RetestEvidence => "retest_evidence",
            Self::FinalReport => "final_report",
            Self::Handoff => "handoff",
            Self::SystemAlert => "system_alert",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "plan" => Self::Plan,
            "assignment" => Self::Assignment,
            "implementation_report" => Self::ImplementationReport,
            "test_evidence" => Self::TestEvidence,
            "review_verdict" => Self::ReviewVerdict,
            "fix_request" => Self::FixRequest,
            "retest_evidence" => Self::RetestEvidence,
            "final_report" => Self::FinalReport,
            "system_alert" => Self::SystemAlert,
            _ => Self::Handoff,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
}

impl ApprovalStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim() {
            "approved" => Self::Approved,
            "rejected" => Self::Rejected,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuotaBucket {
    pub bucket_id: String,
    pub name: String,
    pub description: String,
    pub window: String,
    pub remaining_fraction: f64,
    pub reset_time: String,
}

impl QuotaBucket {
    pub fn remaining_percent(&self) -> f64 {
        (self.remaining_fraction.clamp(0.0, 1.0)) * 100.0
    }
}

pub fn format_token_count(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 10_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthProfile {
    pub profile_id: String,
    pub name: String,
    pub account_hint: String,
    pub auth_mode: AuthMode,
    pub adc_credentials_path: String,
    pub gcloud_config_dir: String,
    pub gcp_project_id: String,
    pub secret_label: String,
    pub verification_status: AuthVerificationStatus,
    pub last_verified_at: Option<f64>,
    pub last_error: String,
    pub quota_buckets: Vec<QuotaBucket>,
    pub notes: String,
}

impl AuthProfile {
    /// Compact limit summary across reported quota buckets (e.g. "5h 75% | Wk 40%").
    pub fn compact_limit_summary(&self) -> String {
        if self.quota_buckets.is_empty() {
            return if self.verification_status.is_online() {
                "No limit API".into()
            } else {
                "Unverified".into()
            };
        }
        let mut parts = Vec::new();
        for b in self.quota_buckets.iter().take(4) {
            let tag = if b.bucket_id.contains("gemini") {
                if b.window == "5h" { "Gem5h" } else { "GemWk" }
            } else if b.bucket_id.contains("3p") {
                if b.window == "5h" { "Cl5h" } else { "ClWk" }
            } else if !b.window.is_empty() {
                b.window.as_str()
            } else {
                "Lim"
            };
            parts.push(format!("{tag} {:.0}%", b.remaining_percent()));
        }
        parts.join(" ")
    }

    pub fn min_remaining_percent(&self) -> Option<f64> {
        self.quota_buckets
            .iter()
            .map(|b| b.remaining_percent())
            .reduce(f64::min)
    }
}

/// Short visible slot badge (`A`, `B`, `C`, `D`, `CX`, `OC`, etc.) for an account profile.
pub fn account_slot_short_badge(profile: &AuthProfile) -> String {
    match profile.profile_id.as_str() {
        "account-a" => "A".into(),
        "account-b" => "B".into(),
        "account-c" => "C".into(),
        "account-d" => "D".into(),
        _ => match profile.auth_mode {
            AuthMode::CodexHome => "CX".into(),
            AuthMode::OpenCodeHome => "OC".into(),
            AuthMode::Mock => "MK".into(),
            _ => {
                let s: String = profile
                    .name
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .take(2)
                    .collect();
                if s.is_empty() {
                    "AC".into()
                } else {
                    s.to_ascii_uppercase()
                }
            }
        },
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProfile {
    pub agent_id: String,
    pub role: AgentRole,
    pub display_name: String,
    pub provider: AiProvider,
    pub cli_binary: String,
    pub extra_args: String,
    pub position: u32,
    pub is_custom: bool,
    pub model: String,
    pub cli_mode: CliMode,
    pub effort: EffortLevel,
    pub sandbox: bool,
    pub auth_profile_id: String,
    pub session_backend: SessionBackendType,
    pub system_instructions: String,
    pub isolate_worktree: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRuntimeState {
    pub agent_id: String,
    pub status: AgentStatus,
    pub current_task_id: Option<String>,
    pub current_task_title: String,
    pub current_stage: String,
    pub conversation_id: String,
    pub pid: Option<u32>,
    pub tmux_session_name: String,
    pub worktree_path: String,
    pub worktree_branch: String,
    pub started_at: Option<f64>,
    pub paused_at: Option<f64>,
    pub accumulated_pause_seconds: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub total_tokens: u64,
    pub step_count: u32,
    pub completed_tasks_count: u32,
    pub last_error: String,
    pub rate_limit_reset_at: String,
}

impl AgentRuntimeState {
    pub fn new(agent_id: &str) -> Self {
        Self {
            agent_id: agent_id.to_string(),
            status: AgentStatus::Stopped,
            current_task_id: None,
            current_task_title: String::new(),
            current_stage: String::new(),
            conversation_id: String::new(),
            pid: None,
            tmux_session_name: String::new(),
            worktree_path: String::new(),
            worktree_branch: String::new(),
            started_at: None,
            paused_at: None,
            accumulated_pause_seconds: 0.0,
            input_tokens: 0,
            output_tokens: 0,
            thinking_tokens: 0,
            total_tokens: 0,
            step_count: 0,
            completed_tasks_count: 0,
            last_error: String::new(),
            rate_limit_reset_at: String::new(),
        }
    }

    pub fn elapsed_seconds(&self, now: f64) -> f64 {
        let Some(start) = self.started_at else {
            return 0.0;
        };
        let end_ref = self.paused_at.unwrap_or(now);
        (end_ref - start - self.accumulated_pause_seconds).max(0.0)
    }

    pub fn format_elapsed(&self, now: f64) -> String {
        let secs = self.elapsed_seconds(now) as u64;
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub task_id: String,
    pub title: String,
    pub description: String,
    pub shared_instructions: String,
    pub acceptance_criteria: String,
    pub priority: i64,
    pub owner_agent_id: String,
    pub target_role: AgentRole,
    pub workflow_id: Option<String>,
    pub workflow_stage: String,
    pub status: TaskStatus,
    pub require_approval: bool,
    pub timeout_seconds: u64,
    pub max_retries: u32,
    pub retry_count: u32,
    pub dependencies: Vec<String>,
    pub project_path: String,
    pub worktree_path: String,
    pub result_summary: String,
    pub error_message: String,
    pub conversation_id: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub started_at: Option<f64>,
    pub completed_at: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub workflow_id: String,
    pub title: String,
    pub project_path: String,
    pub shared_instructions: String,
    pub task_instructions: String,
    pub approval_mode: String,
    pub current_stage: WorkflowStage,
    pub status: String,
    pub fix_cycle: u32,
    pub max_fix_cycles: u32,
    pub final_report: String,
    pub created_at: f64,
    pub updated_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A2AMessage {
    pub message_id: String,
    pub workflow_id: Option<String>,
    pub task_id: Option<String>,
    pub sender_agent_id: String,
    pub recipient_agent_id: String,
    pub message_type: MessageType,
    pub verdict: String,
    pub summary: String,
    pub details: String,
    pub git_diff_stat: String,
    pub modified_files: Vec<String>,
    pub evidence: HashMap<String, String>,
    pub created_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalGate {
    pub gate_id: String,
    pub workflow_id: Option<String>,
    pub task_id: Option<String>,
    pub gate_type: String,
    pub title: String,
    pub description: String,
    pub diff_preview: String,
    pub status: ApprovalStatus,
    pub requested_at: f64,
    pub decided_at: Option<f64>,
    pub decision_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: f64,
    pub agent_id: String,
    pub level: String,
    pub message: String,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmissionReceipt {
    pub agent_id: String,
    pub agent_name: String,
    pub task_id: Option<String>,
    pub accepted: bool,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub agent_id: String,
    pub path: String,
    pub branch: String,
    pub head_commit: String,
    pub dirty_count: usize,
    pub modified_files: Vec<String>,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceStatus {
    pub project_path: String,
    pub project_name: String,
    pub exists: bool,
    pub is_git_repo: bool,
    pub has_commits: bool,
    pub branch: String,
    pub head_commit: String,
    pub last_commit_info: String,
    pub dirty_files: Vec<String>,
    pub untracked_files: Vec<String>,
    pub worktrees: Vec<WorktreeInfo>,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictCheckResult {
    pub clean: bool,
    pub base_branch: String,
    pub source_branch: String,
    pub conflicting_files: Vec<String>,
    pub details: String,
}

#[derive(Debug, Clone, Default)]
pub struct TaskStats {
    pub total: usize,
    pub ready: usize,
    pub running: usize,
    pub awaiting_approval: usize,
    pub completed: usize,
    pub failed: usize,
    pub cancelled: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub project_id: String,
    pub name: String,
    pub path: String,
    pub description: String,
    pub added_at: f64,
    pub last_opened_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkInviteStatus {
    Pending,
    Accepted,
    Declined,
    Revoked,
}

impl WorkInviteStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Declined => "declined",
            Self::Revoked => "revoked",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "accepted" => Self::Accepted,
            "declined" => Self::Declined,
            "revoked" => Self::Revoked,
            _ => Self::Pending,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Pending => "PENDING INVITE",
            Self::Accepted => "JOINED WORK",
            Self::Declined => "DECLINED",
            Self::Revoked => "REVOKED",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkInvite {
    pub invite_id: String,
    pub project_id: String,
    pub project_path: String,
    pub agent_id: String,
    pub role: AgentRole,
    pub scope_note: String,
    pub isolate_worktree: bool,
    pub require_approval: bool,
    pub status: WorkInviteStatus,
    pub created_at: f64,
    pub responded_at: Option<f64>,
}

pub fn build_default_agent_profiles(default_model: &str) -> Vec<AgentProfile> {
    let arch_eff = sync_effort_for_model(default_model, EffortLevel::High);
    let dev_eff = sync_effort_for_model(default_model, EffortLevel::High);
    let test_eff = sync_effort_for_model(default_model, EffortLevel::Medium);
    let rev_eff = sync_effort_for_model(default_model, EffortLevel::High);
    vec![
        AgentProfile {
            agent_id: "architect".into(),
            role: AgentRole::Architect,
            display_name: "Agent 1 – Architect".into(),
            provider: AiProvider::Agy,
            cli_binary: String::new(),
            extra_args: String::new(),
            position: 1,
            is_custom: false,
            model: default_model.into(),
            cli_mode: CliMode::Plan,
            effort: arch_eff,
            sandbox: true,
            auth_profile_id: "account-a".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: concat!(
                "You are Agent 1 (Architect). Inspect project structure and requirements ",
                "without modifying user files. Design clean architecture, break work into ",
                "concrete implementation steps, and define explicit interfaces and acceptance criteria."
            )
            .into(),
            isolate_worktree: false,
            enabled: true,
        },
        AgentProfile {
            agent_id: "developer".into(),
            role: AgentRole::Developer,
            display_name: "Agent 2 – Developer".into(),
            provider: AiProvider::Agy,
            cli_binary: String::new(),
            extra_args: String::new(),
            position: 2,
            is_custom: false,
            model: default_model.into(),
            cli_mode: CliMode::AcceptEdits,
            effort: dev_eff,
            sandbox: true,
            auth_profile_id: "account-b".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: concat!(
                "You are Agent 2 (Developer). Implement assigned tasks cleanly inside your ",
                "isolated workspace. Preserve existing behavior and documentation, never run ",
                "destructive git commands or commit/push, and summarize all modified files."
            )
            .into(),
            isolate_worktree: true,
            enabled: true,
        },
        AgentProfile {
            agent_id: "tester".into(),
            role: AgentRole::Tester,
            display_name: "Agent 3 – Tester / QA".into(),
            provider: AiProvider::Agy,
            cli_binary: String::new(),
            extra_args: String::new(),
            position: 3,
            is_custom: false,
            model: default_model.into(),
            cli_mode: CliMode::Auto,
            effort: test_eff,
            sandbox: true,
            auth_profile_id: "account-c".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: concat!(
                "You are Agent 3 (Tester / QA). Run relevant unit, integration, and regression ",
                "tests inside your isolated QA workspace. Report concrete evidence and conclude ",
                "with explicit `VERDICT: PASS` or `VERDICT: FAIL`."
            )
            .into(),
            isolate_worktree: true,
            enabled: true,
        },
        AgentProfile {
            agent_id: "reviewer".into(),
            role: AgentRole::Reviewer,
            display_name: "Agent 4 – Reviewer".into(),
            provider: AiProvider::Agy,
            cli_binary: String::new(),
            extra_args: String::new(),
            position: 4,
            is_custom: false,
            model: default_model.into(),
            cli_mode: CliMode::Plan,
            effort: rev_eff,
            sandbox: true,
            auth_profile_id: "account-d".into(),
            session_backend: SessionBackendType::Subprocess,
            system_instructions: concat!(
                "You are Agent 4 (Independent Reviewer). Review code quality, security, ",
                "regressions, and adherence to requirements and QA evidence. Conclude with ",
                "explicit `VERDICT: APPROVED` or `VERDICT: CHANGES_REQUESTED`."
            )
            .into(),
            isolate_worktree: true,
            enabled: true,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEventRecord {
    pub event_id: i64,
    pub timestamp: f64,
    pub category: String,
    pub actor: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XpLedgerEntry {
    pub ledger_key: String,
    pub agent_id: String,
    pub xp_amount: u64,
    pub coins_amount: u64,
    pub reason: String,
    pub created_at: f64,
}
