//! Project-scoped shared data vault: safe file discovery, redacted summaries and
//! bounded content reads. No credentials, tokens or secret files are exposed.

use crate::models::now_ts;
use crate::redaction::redact_text;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_SCAN_ENTRIES: usize = 240;
const MAX_DEPTH: usize = 4;
const MAX_PREVIEW_BYTES: u64 = 4096;
const MAX_DETAIL_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone)]
pub struct SharedFile {
    pub relative_path: String,
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: f64,
    pub kind: String,
    pub status: String,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct SharedDataSnapshot {
    pub root: PathBuf,
    pub project_path: String,
    pub exists: bool,
    pub files: Vec<SharedFile>,
    pub skipped_sensitive: usize,
    pub total_bytes: u64,
    pub linked_agents: usize,
    pub scanned_at: f64,
    pub error: String,
}

impl SharedDataSnapshot {
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn status_label(&self) -> &'static str {
        if !self.error.is_empty() {
            "ERROR"
        } else if !self.exists {
            "NOT INITIALIZED"
        } else if self.files.is_empty() {
            "EMPTY"
        } else {
            "READY"
        }
    }

    pub fn summary_line(&self) -> String {
        if !self.error.is_empty() {
            return format!("Shared data unavailable: {}", self.error);
        }
        if !self.exists {
            return "Shared data vault has not been created for this project yet.".into();
        }
        format!(
            "{} file(s) • {} • {} agent(s) linked • scanned {}",
            self.files.len(),
            format_bytes(self.total_bytes),
            self.linked_agents,
            chrono::DateTime::from_timestamp(self.scanned_at as i64, 0)
                .map(|d| d
                    .with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string())
                .unwrap_or_else(|| "--:--".into())
        )
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn short_hash(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    let digest = hasher.finalize();
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn safe_dir_component(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "workspace".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Per-project shared data directory under the application data dir.
pub fn shared_root(data_dir: &Path, project_path: &str) -> PathBuf {
    let canonical = Path::new(project_path)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(project_path));
    let label = canonical
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "workspace".into());
    let key = canonical.to_string_lossy();
    data_dir.join("shared").join(format!(
        "{}-{}",
        safe_dir_component(&label),
        short_hash(&key)
    ))
}

pub fn ensure_shared_root(data_dir: &Path, project_path: &str) -> Result<PathBuf, String> {
    let root = shared_root(data_dir, project_path);
    fs::create_dir_all(&root).map_err(|e| format!("Cannot create shared data folder: {e}"))?;
    Ok(root)
}

fn is_sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".env",
        "secret",
        "credential",
        "token",
        "password",
        "passwd",
        "id_rsa",
        "id_ed25519",
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".netrc",
        ".npmrc",
        "auth.json",
        "cookies",
        "keyring",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_text_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "txt"
            | "md"
            | "markdown"
            | "json"
            | "jsonl"
            | "ndjson"
            | "toml"
            | "yaml"
            | "yml"
            | "csv"
            | "tsv"
            | "log"
            | "rs"
            | "py"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "html"
            | "css"
            | "scss"
            | "xml"
            | "sql"
            | "diff"
            | "patch"
            | "ini"
            | "cfg"
            | "conf"
            | "c"
            | "h"
            | "hpp"
            | "cpp"
            | "go"
            | "java"
            | "kt"
            | "swift"
            | "rb"
            | "php"
            | "lua"
            | "nix"
    )
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    file.take(limit)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn is_probably_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(4096).any(|b| *b == 0)
}

fn preview_for(path: &Path, ext: &str) -> (String, String) {
    if !is_text_extension(ext) {
        return ("binary".into(), "Binary file — preview hidden.".into());
    }
    match read_limited(path, MAX_PREVIEW_BYTES) {
        Ok(bytes) if is_probably_binary(&bytes) => {
            ("binary".into(), "Binary file — preview hidden.".into())
        }
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let redacted = redact_text(&text);
            let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
            let preview: String = collapsed.chars().take(180).collect();
            (
                "text".into(),
                if preview.is_empty() {
                    "Empty text file.".into()
                } else {
                    preview
                },
            )
        }
        Err(e) => ("unknown".into(), format!("Unreadable: {e}")),
    }
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    files: &mut Vec<SharedFile>,
    skipped_sensitive: &mut usize,
    total_bytes: &mut u64,
) {
    if depth > MAX_DEPTH || files.len() >= MAX_SCAN_ENTRIES {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read_dir.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if files.len() >= MAX_SCAN_ENTRIES {
            break;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_sensitive_name(&name) {
            *skipped_sensitive += 1;
            continue;
        }
        if name.starts_with('.') && name != ".gitkeep" {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk_dir(
                root,
                &path,
                depth + 1,
                files,
                skipped_sensitive,
                total_bytes,
            );
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size_bytes = meta.len();
        let modified_at = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (kind, summary) = preview_for(&path, &ext);
        let relative_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        let status = if size_bytes == 0 { "EMPTY" } else { "READY" };
        *total_bytes += size_bytes;
        files.push(SharedFile {
            relative_path,
            name,
            size_bytes,
            modified_at,
            kind,
            status: status.into(),
            summary,
        });
    }
}

pub fn scan_shared_data(
    data_dir: &Path,
    project_path: &str,
    linked_agents: usize,
) -> SharedDataSnapshot {
    let root = shared_root(data_dir, project_path);
    let exists = root.is_dir();
    let mut snapshot = SharedDataSnapshot {
        root: root.clone(),
        project_path: project_path.to_string(),
        exists,
        files: Vec::new(),
        skipped_sensitive: 0,
        total_bytes: 0,
        linked_agents,
        scanned_at: now_ts(),
        error: String::new(),
    };
    if !exists {
        return snapshot;
    }
    let mut files = Vec::new();
    let mut skipped = 0usize;
    let mut total = 0u64;
    walk_dir(&root, &root, 0, &mut files, &mut skipped, &mut total);
    files.sort_by(|a, b| b.modified_at.total_cmp(&a.modified_at));
    snapshot.files = files;
    snapshot.skipped_sensitive = skipped;
    snapshot.total_bytes = total;
    snapshot
}

/// Read one shared file for the detail view. Bounded, redacted, and refuses
/// sensitive filenames even if the caller constructs a path manually.
pub fn read_shared_file_detail(root: &Path, relative_path: &str) -> Result<String, String> {
    let rel = Path::new(relative_path);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Invalid shared file path.".into());
    }
    let name = rel
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_sensitive_name(&name) {
        return Err("This file is classified as sensitive and is not shown.".into());
    }
    let path = root.join(rel);
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&canonical_root) {
        return Err("Invalid shared file path.".into());
    }
    let meta = fs::metadata(&canonical).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Not a file.".into());
    }
    let ext = canonical
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_text_extension(&ext) {
        return Err("Binary or unsupported file — only metadata is available.".into());
    }
    let bytes = read_limited(&canonical, MAX_DETAIL_BYTES)?;
    if is_probably_binary(&bytes) {
        return Err("Binary file — content is not displayed.".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut safe = redact_text(&text);
    if meta.len() > MAX_DETAIL_BYTES {
        safe.push_str("\n\n[Content truncated at 256 KB]");
    }
    Ok(safe)
}

pub fn open_shared_root(data_dir: &Path, project_path: &str) -> Result<PathBuf, String> {
    let root = ensure_shared_root(data_dir, project_path)?;
    let command = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(command)
        .arg(&root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Cannot open shared data folder: {e}"))?;
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_root_is_stable_and_project_scoped() {
        let tmp = std::env::temp_dir().join(format!("neo-shared-test-{}", std::process::id()));
        let a = shared_root(&tmp, "/tmp/project-a");
        let b = shared_root(&tmp, "/tmp/project-a");
        let c = shared_root(&tmp, "/tmp/project-b");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with(&tmp));
    }

    #[test]
    fn scan_hides_sensitive_files_and_redacts_preview() {
        let tmp = std::env::temp_dir().join(format!("neo-shared-scan-{}", std::process::id()));
        let root = ensure_shared_root(&tmp, "/tmp/project").unwrap();
        fs::write(
            root.join("notes.md"),
            "Build status: green\napi_key=AIzaSyDummyGoogleApiKey1234567890abcdef",
        )
        .unwrap();
        fs::write(root.join(".env"), "TOKEN=should-not-appear").unwrap();
        let snap = scan_shared_data(&tmp, "/tmp/project", 4);
        assert!(snap.exists);
        assert!(snap.files.iter().any(|f| f.name == "notes.md"));
        assert!(!snap.files.iter().any(|f| f.name == ".env"));
        assert!(snap.skipped_sensitive >= 1);
        let notes = snap.files.iter().find(|f| f.name == "notes.md").unwrap();
        assert!(!notes.summary.contains("AIza"));
        let detail = read_shared_file_detail(&root, "notes.md").unwrap();
        assert!(!detail.contains("AIza"));
        assert!(read_shared_file_detail(&root, ".env").is_err());
        let _ = fs::remove_dir_all(&tmp);
    }
}
