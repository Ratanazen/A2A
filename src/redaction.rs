//! Secret and credential redaction plus SQLite credential-storage guards.

use regex::Regex;
use std::sync::OnceLock;
use thiserror_lite::CredentialViolation;

pub const REDACTED_TOKEN: &str = "[REDACTED_SECRET]";

pub mod thiserror_lite {
    use std::fmt;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct CredentialViolation(pub String);

    impl fmt::Display for CredentialViolation {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    impl std::error::Error for CredentialViolation {}
}

struct CompiledRule {
    regex: Regex,
    replacement: &'static str,
}

fn rules() -> &'static Vec<CompiledRule> {
    static RULES: OnceLock<Vec<CompiledRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            CompiledRule {
                regex: Regex::new(
                    r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
                )
                .expect("valid regex"),
                replacement: "-----BEGIN PRIVATE KEY----- [REDACTED_SECRET] -----END PRIVATE KEY-----",
            },
            // Google API keys (AIza...)
            CompiledRule {
                regex: Regex::new(r"\bAIza[0-9A-Za-z_-]{28,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            // Google OAuth2 access tokens (ya29....)
            CompiledRule {
                regex: Regex::new(r"\bya29\.[0-9A-Za-z._-]{16,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            // Google OAuth2 refresh tokens (1//...)
            CompiledRule {
                regex: Regex::new(r"1//[0-9A-Za-z_-]{20,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            // JWT tokens
            CompiledRule {
                regex: Regex::new(
                    r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b",
                )
                .expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            // Provider secret tokens (sk-..., ghp_..., github_pat_..., glpat-...)
            CompiledRule {
                regex: Regex::new(r"\bsk-[A-Za-z0-9_-]{16,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            CompiledRule {
                regex: Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{20,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            CompiledRule {
                regex: Regex::new(r"\bgithub_pat_[A-Za-z0-9_]{20,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            CompiledRule {
                regex: Regex::new(r"\bglpat-[A-Za-z0-9_-]{16,}\b").expect("valid regex"),
                replacement: REDACTED_TOKEN,
            },
            // Authorization headers & Bearer tokens
            CompiledRule {
                regex: Regex::new(
                    r"(?i)(Authorization\s*:\s*(?:Bearer|Basic|Token)\s+)[^\s\x22',;]+",
                )
                .expect("valid regex"),
                replacement: "${1}[REDACTED_SECRET]",
            },
            CompiledRule {
                regex: Regex::new(r"(?i)\b(Bearer\s+)[A-Za-z0-9._~+/=-]{14,}")
                    .expect("valid regex"),
                replacement: "${1}[REDACTED_SECRET]",
            },
            // HTTP Cookies
            CompiledRule {
                regex: Regex::new(r"(?i)((?:Set-)?Cookie\s*:\s*)[^\r\n]+").expect("valid regex"),
                replacement: "${1}[REDACTED_SECRET]",
            },
            // JSON secret fields
            CompiledRule {
                regex: Regex::new(
                    r#"(?i)("(?:access_token|refresh_token|id_token|session_token|api_key|apikey|client_secret|private_key|private_key_id|cookie|cookies|password|secret)"\s*:\s*)"[^"]*""#,
                )
                .expect("valid regex"),
                replacement: "${1}\"[REDACTED_SECRET]\"",
            },
            // Environment / CLI secret assignments
            CompiledRule {
                regex: Regex::new(
                    r#"(?i)\b((?:GEMINI|GOOGLE|ANTHROPIC|OPENAI|AGY)?_?(?:API_KEY|ACCESS_TOKEN|REFRESH_TOKEN|SESSION_TOKEN|CLIENT_SECRET|SECRET_KEY|PASSWORD|AUTH_TOKEN|COOKIE)\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s,;]+)"#,
                )
                .expect("valid regex"),
                replacement: "${1}[REDACTED_SECRET]",
            },
        ]
    })
}

const FORBIDDEN_DB_KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "id_token",
    "session_token",
    "api_key",
    "client_secret",
    "private_key",
    "cookie",
    "cookies",
    "bearer_token",
    "oauth_token",
    "password",
];

pub fn redact_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = input.to_string();
    for rule in rules() {
        out = rule.regex.replace_all(&out, rule.replacement).into_owned();
    }
    out
}

pub fn contains_secret_material(input: &str) -> bool {
    !input.is_empty() && redact_text(input) != input
}

pub fn assert_safe_kv_for_database(key: &str, value: &str) -> Result<(), CredentialViolation> {
    let norm = key.trim().to_ascii_lowercase();
    if FORBIDDEN_DB_KEYS.contains(&norm.as_str()) {
        return Err(CredentialViolation(format!(
            "Refusing to persist forbidden credential field '{key}' in SQLite."
        )));
    }
    if contains_secret_material(value) {
        return Err(CredentialViolation(format!(
            "Refusing to persist raw credential/token material detected in field '{key}'."
        )));
    }
    Ok(())
}
