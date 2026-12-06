//! Safe Git workspace inspection, isolated per-agent Git worktrees, 3-way conflict checking,
//! and human-approval-gated patch application.

use crate::db::Database;
use crate::models::{ApprovalStatus, ConflictCheckResult, WorkspaceStatus, WorktreeInfo};
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\'
                && let Some(next) = chars.next()
            {
                match next {
                    't' => out.push('\t'),
                    'n' => out.push('\n'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    other => out.push(other),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else {
        trimmed.to_string()
    }
}

fn parse_porcelain_status_line(line: &str) -> Option<(&str, String)> {
    if line.len() < 4 {
        return None;
    }
    let code = &line[..2];
    let rest = &line[3..];
    let target = if (code.starts_with('R') || code.starts_with('C'))
        && let Some((_, new_p)) = rest.split_once(" -> ")
    {
        new_p
    } else {
        rest
    };
    Some((code, unquote_git_path(target)))
}

fn slugify(input: &str) -> String {
    let s: String = input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = s.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "project".into()
    } else {
        trimmed
    }
}

#[derive(Clone)]
pub struct GitWorkspaceManager {
    pub db: Database,
    pub worktree_root: PathBuf,
}

impl GitWorkspaceManager {
    pub fn new(db: Database, worktree_root: impl AsRef<Path>) -> Result<Self> {
        let root = worktree_root.as_ref().to_path_buf();
        std::fs::create_dir_all(&root)?;
        let canonical = root.canonicalize().unwrap_or(root);
        Ok(Self {
            db,
            worktree_root: canonical,
        })
    }

    fn run_git(&self, cwd: &Path, args: &[&str], stdin_data: Option<&str>) -> Result<Output> {
        let mut cmd = crate::platform::std_command("git", args);
        cmd.current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if stdin_data.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }

        let mut child = cmd.spawn()?;
        if let Some(input) = stdin_data
            && let Some(mut sin) = child.stdin.take()
        {
            let _ = sin.write_all(input.as_bytes());
        }
        Ok(child.wait_with_output()?)
    }

    fn project_bucket_dir(&self, project_path: &Path) -> PathBuf {
        let resolved = project_path
            .canonicalize()
            .unwrap_or_else(|_| project_path.to_path_buf());
        let mut hasher = Sha256::new();
        hasher.update(resolved.to_string_lossy().as_bytes());
        let hex = format!("{:x}", hasher.finalize());
        let name = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("project");
        self.worktree_root
            .join(format!("{}-{}", slugify(name), &hex[..10]))
    }

    pub fn inspect_workspace(&self, project_path: impl AsRef<Path>) -> WorkspaceStatus {
        let raw = project_path.as_ref();
        let resolved = raw.canonicalize().unwrap_or_else(|_| raw.to_path_buf());
        let project_name = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Workspace")
            .to_string();

        if !resolved.is_dir() {
            return WorkspaceStatus {
                project_path: resolved.to_string_lossy().into_owned(),
                project_name,
                exists: false,
                is_git_repo: false,
                has_commits: false,
                branch: String::new(),
                head_commit: String::new(),
                last_commit_info: String::new(),
                dirty_files: Vec::new(),
                untracked_files: Vec::new(),
                worktrees: Vec::new(),
                error: format!("Directory does not exist: {}", resolved.display()),
            };
        }

        let Ok(rev) = self.run_git(&resolved, &["rev-parse", "--is-inside-work-tree"], None) else {
            return WorkspaceStatus {
                project_path: resolved.to_string_lossy().into_owned(),
                project_name,
                exists: true,
                is_git_repo: false,
                has_commits: false,
                branch: String::new(),
                head_commit: String::new(),
                last_commit_info: String::new(),
                dirty_files: Vec::new(),
                untracked_files: Vec::new(),
                worktrees: Vec::new(),
                error: "Failed to run git.".into(),
            };
        };

        if !rev.status.success() || String::from_utf8_lossy(&rev.stdout).trim() != "true" {
            return WorkspaceStatus {
                project_path: resolved.to_string_lossy().into_owned(),
                project_name,
                exists: true,
                is_git_repo: false,
                has_commits: false,
                branch: "none".into(),
                head_commit: String::new(),
                last_commit_info: "Not a Git repository".into(),
                dirty_files: Vec::new(),
                untracked_files: Vec::new(),
                worktrees: Vec::new(),
                error: "Directory is not a Git repository (worktree isolation requires Git).".into(),
            };
        }

        let head_out = self
            .run_git(&resolved, &["rev-parse", "--short", "HEAD"], None)
            .ok();
        let has_commits = head_out.as_ref().map(|o| o.status.success()).unwrap_or(false);
        let head_commit = head_out
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();

        let branch = self
            .run_git(&resolved, &["symbolic-ref", "--short", "HEAD"], None)
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| {
                if head_commit.is_empty() {
                    "unborn".into()
                } else {
                    format!("detached@{head_commit}")
                }
            });

        let last_commit_info = if has_commits {
            self.run_git(&resolved, &["log", "-1", "--format=%h · %cr"], None)
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|| head_commit.clone())
        } else {
            "No commits yet".into()
        };

        let mut dirty_files = Vec::new();
        let mut untracked_files = Vec::new();
        if let Ok(st) = self.run_git(&resolved, &["status", "--porcelain=v1", "-uall"], None)
            && st.status.success()
        {
            for line in String::from_utf8_lossy(&st.stdout).lines() {
                if let Some((code, rel)) = parse_porcelain_status_line(line) {
                    if code == "??" {
                        untracked_files.push(rel);
                    } else {
                        dirty_files.push(rel);
                    }
                }
            }
        }

        let worktrees = self.list_managed_worktrees(&resolved);
        WorkspaceStatus {
            project_path: resolved.to_string_lossy().into_owned(),
            project_name,
            exists: true,
            is_git_repo: true,
            has_commits,
            branch,
            head_commit,
            last_commit_info,
            dirty_files,
            untracked_files,
            worktrees,
            error: String::new(),
        }
    }

    pub fn list_managed_worktrees(&self, project_path: &Path) -> Vec<WorktreeInfo> {
        let bucket = self.project_bucket_dir(project_path);
        if !bucket.exists() {
            return Vec::new();
        }
        let Ok(out) = self.run_git(project_path, &["worktree", "list", "--porcelain"], None) else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }

        let mut results = Vec::new();
        let text = String::from_utf8_lossy(&out.stdout);
        for block in text.trim().split("\n\n") {
            let mut wt_path = String::new();
            let mut wt_head = String::new();
            let mut wt_branch = "detached".to_string();
            for ln in block.lines() {
                if let Some(rest) = ln.strip_prefix("worktree ") {
                    wt_path = rest.trim().to_string();
                } else if let Some(rest) = ln.strip_prefix("HEAD ") {
                    wt_head = rest.trim().chars().take(8).collect();
                } else if let Some(rest) = ln.strip_prefix("branch refs/heads/") {
                    wt_branch = rest.trim().to_string();
                }
            }
            if wt_path.is_empty() {
                continue;
            }
            let p = PathBuf::from(&wt_path);
            let canon = p.canonicalize().unwrap_or(p);
            if !canon.starts_with(&bucket) {
                continue;
            }
            let agent_id = canon
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("agent")
                .to_string();

            let mut modified = Vec::new();
            if canon.is_dir()
                && let Ok(st) = self.run_git(&canon, &["status", "--porcelain=v1", "-uall"], None)
                && st.status.success()
            {
                for ln in String::from_utf8_lossy(&st.stdout).lines() {
                    if let Some((_, rel)) = parse_porcelain_status_line(ln) {
                        modified.push(rel);
                    }
                }
            }
            results.push(WorktreeInfo {
                agent_id,
                path: canon.to_string_lossy().into_owned(),
                branch: wt_branch,
                head_commit: wt_head,
                dirty_count: modified.len(),
                modified_files: modified,
                exists: canon.is_dir(),
            });
        }
        results
    }

    pub fn ensure_agent_worktree(
        &self,
        project_path: impl AsRef<Path>,
        agent_id: &str,
        preserve_user_tracked_diff: bool,
    ) -> Result<WorktreeInfo> {
        let status = self.inspect_workspace(project_path.as_ref());
        if !status.exists {
            bail!("{}", status.error);
        }
        if !status.is_git_repo || !status.has_commits {
            bail!("Isolated Git worktrees require a Git repository with at least one commit.");
        }

        let proj = PathBuf::from(&status.project_path);
        let bucket = self.project_bucket_dir(&proj);
        std::fs::create_dir_all(&bucket)?;
        let safe_agent = slugify(agent_id);
        let wt_path = bucket.join(&safe_agent);
        let branch_name = format!("neo-a2a/{safe_agent}");

        if wt_path.is_dir()
            && wt_path.join(".git").exists()
            && let Some(found) = self
                .list_managed_worktrees(&proj)
                .into_iter()
                .find(|w| w.agent_id == safe_agent)
        {
            return Ok(found);
        }

        let _ = self.run_git(&proj, &["worktree", "prune"], None);
        let branch_ref = format!("refs/heads/{branch_name}");
        let branch_exists = self
            .run_git(&proj, &["show-ref", "--verify", &branch_ref], None)
            .map(|o| o.status.success())
            .unwrap_or(false);

        let wt_str = wt_path.to_string_lossy().into_owned();
        let add_out = if branch_exists {
            self.run_git(&proj, &["worktree", "add", &wt_str, &branch_name], None)?
        } else {
            self.run_git(
                &proj,
                &["worktree", "add", "-b", &branch_name, &wt_str, "HEAD"],
                None,
            )?
        };
        if !add_out.status.success() {
            bail!(
                "Failed to create isolated worktree for '{agent_id}': {}",
                String::from_utf8_lossy(&add_out.stderr).trim()
            );
        }

        if preserve_user_tracked_diff
            && !status.dirty_files.is_empty()
            && let Ok(diff_out) = self.run_git(&proj, &["diff", "--binary", "HEAD"], None)
        {
            let patch = String::from_utf8_lossy(&diff_out.stdout);
            if !patch.trim().is_empty() {
                let _ = self.run_git(
                    &wt_path,
                    &["apply", "--3way", "--whitespace=nowarn"],
                    Some(&patch),
                );
            }
        }

        Ok(self
            .list_managed_worktrees(&proj)
            .into_iter()
            .find(|w| w.agent_id == safe_agent)
            .unwrap_or(WorktreeInfo {
                agent_id: safe_agent,
                path: wt_str,
                branch: branch_name,
                head_commit: status.head_commit,
                dirty_count: 0,
                modified_files: Vec::new(),
                exists: true,
            }))
    }

    pub fn capture_worktree_diff(
        &self,
        worktree_path: impl AsRef<Path>,
    ) -> (String, String, Vec<String>) {
        let wt = worktree_path.as_ref();
        if !wt.is_dir() {
            return (String::new(), String::new(), Vec::new());
        }

        let mut modified = Vec::new();
        let mut untracked = Vec::new();
        if let Ok(st) = self.run_git(wt, &["status", "--porcelain=v1", "-uall"], None)
            && st.status.success()
        {
            for ln in String::from_utf8_lossy(&st.stdout).lines() {
                if let Some((code, rel)) = parse_porcelain_status_line(ln) {
                    modified.push(rel.clone());
                    if code == "??" {
                        untracked.push(rel);
                    }
                }
            }
        }

        let mut stat_parts = Vec::new();
        let mut diff_parts = Vec::new();
        if let Ok(st_out) = self.run_git(wt, &["diff", "--stat", "HEAD"], None) {
            let s = String::from_utf8_lossy(&st_out.stdout).trim().to_string();
            if !s.is_empty() {
                stat_parts.push(s);
            }
        }
        if let Ok(d_out) = self.run_git(wt, &["diff", "--binary", "HEAD"], None) {
            let s = String::from_utf8_lossy(&d_out.stdout).into_owned();
            if !s.is_empty() {
                diff_parts.push(s);
            }
        }

        for rel in untracked {
            let full_file = wt.join(&rel);
            if full_file.is_file()
                && let Ok(no_idx) = self.run_git(
                    wt,
                    &["diff", "--no-index", "--binary", "--", "/dev/null", &rel],
                    None,
                )
            {
                let patch = String::from_utf8_lossy(&no_idx.stdout).into_owned();
                if !patch.is_empty() {
                    diff_parts.push(patch);
                    stat_parts.push(format!(" {rel} (new untracked file)"));
                }
            }
        }

        (stat_parts.join("\n"), diff_parts.join("\n"), modified)
    }

    pub fn sync_worktree_snapshot(
        &self,
        source_wt: impl AsRef<Path>,
        target_wt: impl AsRef<Path>,
    ) -> Result<Vec<String>> {
        let src = source_wt.as_ref().canonicalize()?;
        let dst = target_wt.as_ref().canonicalize()?;
        if src == dst {
            return Ok(Vec::new());
        }
        if !src.starts_with(&self.worktree_root) || !dst.starts_with(&self.worktree_root) {
            bail!("Refusing to sync directories outside Neo A2A's managed worktree root.");
        }

        let _ = self.run_git(&dst, &["checkout", "--", "."], None);
        let _ = self.run_git(&dst, &["clean", "-fd"], None);

        let mut synced = Vec::new();
        let st = self.run_git(&src, &["status", "--porcelain=v1", "-uall"], None)?;
        if st.status.success() {
            for ln in String::from_utf8_lossy(&st.stdout).lines() {
                let Some((code, rel)) = parse_porcelain_status_line(ln) else {
                    continue;
                };
                let src_f = src.join(&rel);
                let dst_f = dst.join(&rel);
                if code.contains('D') && !src_f.exists() {
                    if dst_f.is_file() {
                        let _ = std::fs::remove_file(&dst_f);
                    }
                    synced.push(rel);
                } else if src_f.is_file() {
                    if let Some(parent) = dst_f.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    std::fs::copy(&src_f, &dst_f)?;
                    synced.push(rel);
                }
            }
        }
        Ok(synced)
    }

    pub fn check_conflicts(
        &self,
        project_path: impl AsRef<Path>,
        source_worktree: impl AsRef<Path>,
    ) -> ConflictCheckResult {
        let proj = project_path
            .as_ref()
            .canonicalize()
            .unwrap_or_else(|_| project_path.as_ref().to_path_buf());
        let src_wt = source_worktree
            .as_ref()
            .canonicalize()
            .unwrap_or_else(|_| source_worktree.as_ref().to_path_buf());

        let base_branch = self
            .run_git(&proj, &["symbolic-ref", "--short", "HEAD"], None)
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "HEAD".into());

        let src_branch = self
            .run_git(&src_wt, &["symbolic-ref", "--short", "HEAD"], None)
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "HEAD".into());

        let mut conflicts = BTreeSet::new();
        let mut detail_lines = Vec::new();

        if let Ok(mt) = self.run_git(
            &proj,
            &["merge-tree", "--write-tree", "HEAD", &src_branch],
            None,
        ) && !mt.status.success()
        {
            for ln in String::from_utf8_lossy(&mt.stdout).lines() {
                if ln.starts_with("CONFLICT ") {
                    detail_lines.push(ln.to_string());
                    if let Some((_, file_part)) = ln.rsplit_once("Merge conflict in ") {
                        conflicts.insert(file_part.trim().to_string());
                    }
                }
            }
        }

        let (_, patch_text, modified_files) = self.capture_worktree_diff(&src_wt);
        if !patch_text.trim().is_empty()
            && let Ok(chk) = self.run_git(
                &proj,
                &["apply", "--check", "--whitespace=nowarn"],
                Some(&patch_text),
            )
            && !chk.status.success()
        {
            let err = String::from_utf8_lossy(&chk.stderr).trim().to_string();
            detail_lines.push(err.clone());
            for ln in err.lines() {
                if let Some(rest) = ln.strip_prefix("error: patch failed: ") {
                    if let Some((f, _)) = rest.split_once(':') {
                        conflicts.insert(f.trim().to_string());
                    }
                } else if let Some(rest) = ln.strip_prefix("error: ")
                    && let Some((f, _)) = rest.split_once(": already exists in working directory")
                {
                    conflicts.insert(f.trim().to_string());
                }
            }
            if conflicts.is_empty() {
                conflicts.extend(modified_files);
            }
        }

        let clean = conflicts.is_empty() && detail_lines.is_empty();
        ConflictCheckResult {
            clean,
            base_branch,
            source_branch: src_branch,
            conflicting_files: conflicts.into_iter().collect(),
            details: if detail_lines.is_empty() {
                "No merge or patch conflicts detected.".into()
            } else {
                detail_lines.join("\n")
            },
        }
    }

    pub fn detect_concurrent_file_overlaps(
        &self,
        worktree_paths: &[PathBuf],
    ) -> BTreeMap<String, Vec<String>> {
        let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for wt in worktree_paths {
            if !wt.is_dir() {
                continue;
            }
            let agent = wt
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("agent")
                .to_string();
            let (_, _, files) = self.capture_worktree_diff(wt);
            for f in files {
                owners.entry(f).or_default().push(agent.clone());
            }
        }
        owners.retain(|_, v| v.len() > 1);
        owners
    }

    pub fn apply_worktree_to_workspace(
        &self,
        project_path: impl AsRef<Path>,
        source_worktree: impl AsRef<Path>,
        approval_gate_id: &str,
    ) -> Result<Vec<String>> {
        let Some(gate) = self.db.get_approval_gate(approval_gate_id) else {
            bail!("ApprovalRequired: Gate '{approval_gate_id}' does not exist.");
        };
        if gate.status != ApprovalStatus::Approved {
            bail!(
                "ApprovalRequired: Refusing to modify main workspace without an explicitly APPROVED human gate."
            );
        }

        let conflict = self.check_conflicts(project_path.as_ref(), source_worktree.as_ref());
        if !conflict.clean {
            bail!(
                "Conflict detected in {:?}: {}",
                conflict.conflicting_files,
                conflict.details
            );
        }

        let proj = project_path.as_ref().canonicalize()?;
        let (_, patch_text, modified_files) = self.capture_worktree_diff(source_worktree.as_ref());
        if patch_text.trim().is_empty() {
            return Ok(Vec::new());
        }

        let apply = self.run_git(&proj, &["apply", "--whitespace=nowarn"], Some(&patch_text))?;
        if !apply.status.success() {
            bail!(
                "git apply failed: {}",
                String::from_utf8_lossy(&apply.stderr).trim()
            );
        }
        self.db.record_audit(
            "workspace_apply",
            "human_approved",
            &format!(
                "Applied {} file(s) to main workspace under gate {}.",
                modified_files.len(),
                approval_gate_id
            ),
        );
        Ok(modified_files)
    }

    pub fn remove_managed_worktree(
        &self,
        project_path: impl AsRef<Path>,
        agent_id: &str,
    ) -> Result<bool> {
        let proj = project_path.as_ref().canonicalize()?;
        let bucket = self.project_bucket_dir(&proj);
        let wt_path = bucket.join(slugify(agent_id));
        if !wt_path.starts_with(&self.worktree_root) {
            bail!("Refusing to remove directory outside managed worktree root.");
        }
        if !wt_path.exists() {
            return Ok(false);
        }
        let wt_str = wt_path.to_string_lossy().into_owned();
        let res = self.run_git(&proj, &["worktree", "remove", "--force", &wt_str], None)?;
        Ok(res.status.success())
    }
}
