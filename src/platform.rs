//! Cross-platform OS helpers for Linux, macOS, and Windows:
//! - Binary discovery (`PATH`, Windows `PATHEXT`, Homebrew/desktop/user tool locations)
//! - Command construction (`.cmd`/`.bat` wrapping and `CREATE_NO_WINDOW` on Windows)
//! - Process tree lifecycle (`SIGSTOP`/`SIGCONT`/`SIGTERM`/`SIGKILL` on Unix, `taskkill` on Windows)
//! - Native OS credential storage hints and telemetry formatting

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
#[cfg(not(unix))]
use sysinfo::{Pid, ProcessesToUpdate};
use sysinfo::System;
use tokio::process::Command as TokioCommand;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Human-friendly OS family label.
pub fn host_os_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "Linux"
    }
}

/// Real host OS + GTK4 badge for UI headers.
pub fn host_ui_banner() -> String {
    let os_label = System::name()
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| host_os_family().to_string());
    if cfg!(target_os = "macos")
        && let Ok(ver) = System::os_version()
        && !ver.trim().is_empty()
        && !os_label.contains(ver.trim())
    {
        return format!("macOS {} • GTK4", ver.trim());
    }
    if cfg!(target_os = "windows")
        && let Ok(long_ver) = System::long_os_version()
        && !long_ver.trim().is_empty()
    {
        return format!("{} • GTK4", long_ver.trim());
    }
    format!("{os_label} • GTK4")
}

/// Format an OS-appropriate user-home hint (`~/...` on Unix, `%USERPROFILE%\...` on Windows).
pub fn platform_home_hint(rel: &str) -> String {
    let clean = rel.trim_start_matches(['/', '\\']);
    if cfg!(windows) {
        if clean.is_empty() {
            "%USERPROFILE%".into()
        } else {
            format!("%USERPROFILE%\\{}", clean.replace('/', "\\"))
        }
    } else if clean.is_empty() {
        "$HOME".into()
    } else {
        format!("~/{clean}")
    }
}

/// Standard non-login desktop install directories searched when desktop launchers
/// (Linux `.desktop`, macOS Finder/Dock, Windows Explorer) omit login shell `PATH` entries.
pub fn standard_bin_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        dirs_out.push(PathBuf::from("/opt/homebrew/bin"));
        dirs_out.push(PathBuf::from("/usr/local/bin"));
        dirs_out.push(PathBuf::from("/opt/homebrew/share/google-cloud-sdk/bin"));
        dirs_out.push(PathBuf::from("/usr/local/share/google-cloud-sdk/bin"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs_out.push(PathBuf::from("/usr/local/bin"));
        dirs_out.push(PathBuf::from("/opt/google-cloud-cli/bin"));
        dirs_out.push(PathBuf::from("/opt/google-cloud-sdk/bin"));
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs_out.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local_p = PathBuf::from(local);
            dirs_out.push(local_p.join("Programs"));
            dirs_out.push(local_p.join("Google/Cloud SDK/google-cloud-sdk/bin"));
        }
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            dirs_out.push(PathBuf::from(pf).join("Google/Cloud SDK/google-cloud-sdk/bin"));
        }
    }
    if let Some(h) = home {
        dirs_out.push(h.join(".local/bin"));
        dirs_out.push(h.join(".cargo/bin"));
        dirs_out.push(h.join(".bun/bin"));
        dirs_out.push(h.join(".npm-global/bin"));
        dirs_out.push(h.join("google-cloud-sdk/bin"));
        #[cfg(windows)]
        dirs_out.push(h.join("scoop/shims"));
    }
    dirs_out
}

/// Return an augmented `PATH` appending missing standard OS tool directories.
pub fn augmented_path_env(current: Option<&OsStr>) -> OsString {
    let mut list: Vec<PathBuf> = current
        .map(std::env::split_paths)
        .map(|it| it.collect())
        .unwrap_or_default();
    let home = dirs::home_dir();
    for extra in standard_bin_dirs(home.as_deref()) {
        if extra.is_dir() && !list.iter().any(|p| p == &extra) {
            list.push(extra);
        }
    }
    std::env::join_paths(list).unwrap_or_else(|_| current.unwrap_or_default().to_os_string())
}

fn find_in_dir(dir: &Path, name: &str, windows_exts: &[String]) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    for ext in windows_exts {
        let candidate = dir.join(format!("{name}{ext}"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn windows_pathext_list() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let raw = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD;.PS1".into());
    let mut out = Vec::new();
    for item in raw.split(';') {
        let t = item.trim();
        if !t.is_empty() {
            let dot = if t.starts_with('.') {
                t.to_string()
            } else {
                format!(".{t}")
            };
            if !out.iter().any(|e: &String| e.eq_ignore_ascii_case(&dot)) {
                out.push(dot);
            }
        }
    }
    out
}

/// Cross-platform executable discovery (`PATH`, `PATHEXT` on Windows, plus desktop app install dirs).
pub fn which_binary(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = Path::new(trimmed);
    let win_exts = if candidate.extension().is_none() {
        windows_pathext_list()
    } else {
        Vec::new()
    };

    if candidate.is_file() {
        return candidate
            .canonicalize()
            .ok()
            .or_else(|| Some(candidate.to_path_buf()));
    }
    for ext in &win_exts {
        let with_ext = PathBuf::from(format!("{trimmed}{ext}"));
        if with_ext.is_file() {
            return with_ext.canonicalize().ok().or(Some(with_ext));
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if let Some(hit) = find_in_dir(&dir, trimmed, &win_exts) {
                return Some(hit);
            }
        }
    }

    let home = dirs::home_dir();
    for dir in standard_bin_dirs(home.as_deref()) {
        if let Some(hit) = find_in_dir(&dir, trimmed, &win_exts) {
            return Some(hit);
        }
    }
    None
}

/// Pure helper to wrap `.cmd`/`.bat` programs under `cmd.exe /D /S /C` when running on Windows.
pub fn wrap_batch_command_for_os(
    program: &str,
    args: &[String],
    is_windows: bool,
) -> (String, Vec<String>) {
    if is_windows {
        let lower = program.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut wrapped = vec![
                "/D".into(),
                "/S".into(),
                "/C".into(),
                program.to_string(),
            ];
            wrapped.extend(args.iter().cloned());
            return ("cmd.exe".into(), wrapped);
        }
    }
    (program.to_string(), args.to_vec())
}

pub fn wrap_command_program(program: &str, args: &[String]) -> (String, Vec<String>) {
    wrap_batch_command_for_os(program, args, cfg!(windows))
}

#[allow(unused_variables)]
pub fn apply_no_window_std(cmd: &mut StdCommand) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

#[allow(unused_variables)]
pub fn apply_no_window_tokio(cmd: &mut TokioCommand) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Build a `std::process::Command` that handles Windows `.cmd`/`.bat` scripts and hides console popups.
pub fn std_command<S: AsRef<str>>(program: &str, args: &[S]) -> StdCommand {
    let owned_args: Vec<String> = args.iter().map(|s| s.as_ref().to_string()).collect();
    let (prog, final_args) = wrap_command_program(program, &owned_args);
    let mut cmd = StdCommand::new(prog);
    cmd.args(&final_args);
    apply_no_window_std(&mut cmd);
    cmd
}

/// Build a `tokio::process::Command` that handles Windows `.cmd`/`.bat` scripts and hides console popups.
pub fn tokio_command<S: AsRef<str>>(program: &str, args: &[S]) -> TokioCommand {
    let owned_args: Vec<String> = args.iter().map(|s| s.as_ref().to_string()).collect();
    let (prog, final_args) = wrap_command_program(program, &owned_args);
    let mut cmd = TokioCommand::new(prog);
    cmd.args(&final_args);
    apply_no_window_tokio(&mut cmd);
    cmd
}

/// Configure OS process isolation for long-running agent workers (`process_group(0)` on Unix,
/// `CREATE_NO_WINDOW` on Windows).
pub fn configure_agent_worker_command(cmd: &mut TokioCommand) {
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(windows)]
    apply_no_window_tokio(cmd);
}

/// Cross-platform check whether a process ID is currently alive.
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }
    #[cfg(not(unix))]
    {
        let Ok(mut sys) = System::new_all() else {
            return false;
        };
        let target = Pid::from_u32(pid);
        let _ = sys.refresh_processes(ProcessesToUpdate::Some(&[target]), true);
        sys.process(target).is_some()
    }
}

#[cfg(unix)]
fn signal_group(pid: u32, sig: libc::c_int) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe { libc::kill(-(pid as libc::pid_t), sig) == 0 }
}

/// Pause a managed agent process group (`SIGSTOP` on Linux/macOS).
pub fn pause_process_tree(pid: u32) -> bool {
    #[cfg(unix)]
    {
        signal_group(pid, libc::SIGSTOP)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// Resume a paused process group (`SIGCONT` on Linux/macOS; checks PID liveness on Windows).
pub fn resume_process_tree(pid: u32) -> bool {
    #[cfg(unix)]
    {
        signal_group(pid, libc::SIGCONT)
    }
    #[cfg(not(unix))]
    {
        is_pid_alive(pid)
    }
}

/// Gracefully terminate a managed process group/tree (`SIGTERM` on Unix, `taskkill /T` on Windows).
pub fn terminate_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        signal_group(pid, libc::SIGCONT);
        signal_group(pid, libc::SIGTERM);
    }
    #[cfg(windows)]
    {
        let _ = std_command("taskkill", &["/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Force-kill a managed process group/tree (`SIGKILL` on Unix, `taskkill /F /T` on Windows).
pub fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        signal_group(pid, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = std_command("taskkill", &["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

// ---------------- Cross-Platform OS Secret Vault ----------------

pub const KEYCHAIN_SERVICE_ID: &str = "io.neoa2a.Desktop";

#[cfg(target_os = "macos")]
fn quote_security_arg(val: &str) -> String {
    let escaped = val.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(windows)]
fn windows_dpapi_vault_path(profile_id: &str) -> PathBuf {
    let safe_id: String = profile_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("neo-a2a-desktop")
        .join("vault")
        .join(format!("{safe_id}.dpapi"))
}

pub fn vault_is_available() -> bool {
    if cfg!(target_os = "macos") {
        which_binary("security").is_some()
    } else if cfg!(windows) {
        which_binary("powershell").is_some()
    } else {
        which_binary("secret-tool").is_some()
    }
}

pub fn vault_store_secret(profile_id: &str, label: &str, secret_value: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        let Some(bin) = which_binary("security") else {
            return false;
        };
        let Ok(mut child) = StdCommand::new(bin)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let line = format!(
                "add-generic-password -U -s {} -a {} -l {} -w {}\n",
                quote_security_arg(KEYCHAIN_SERVICE_ID),
                quote_security_arg(profile_id),
                quote_security_arg(label),
                quote_security_arg(secret_value),
            );
            let _ = stdin.write_all(line.as_bytes());
        }
        child.wait().map(|s| s.success()).unwrap_or(false)
    }

    #[cfg(windows)]
    {
        let _ = label;
        use std::io::Write;
        let path = windows_dpapi_vault_path(profile_id);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let ps = r#"$s = [Console]::In.ReadToEnd(); $sec = ConvertTo-SecureString -String $s -AsPlainText -Force; $enc = ConvertFrom-SecureString $sec; Set-Content -Path $env:NEO_VAULT_FILE -Value $enc -Encoding UTF8"#;
        let mut cmd = std_command(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", ps],
        );
        let Ok(mut child) = cmd
            .env("NEO_VAULT_FILE", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(secret_value.as_bytes());
        }
        child.wait().map(|s| s.success()).unwrap_or(false)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::io::Write;
        let Some(bin) = which_binary("secret-tool") else {
            return false;
        };
        let Ok(mut child) = StdCommand::new(bin)
            .args([
                "store",
                "--label",
                label,
                "application",
                KEYCHAIN_SERVICE_ID,
                "profile_id",
                profile_id,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(secret_value.as_bytes());
        }
        child.wait().map(|s| s.success()).unwrap_or(false)
    }
}

pub fn vault_lookup_secret(profile_id: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let bin = which_binary("security")?;
        let out = StdCommand::new(bin)
            .args([
                "find-generic-password",
                "-s",
                KEYCHAIN_SERVICE_ID,
                "-a",
                profile_id,
                "-w",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    #[cfg(windows)]
    {
        let path = windows_dpapi_vault_path(profile_id);
        if !path.is_file() {
            return None;
        }
        let ps = r#"$enc = Get-Content -Path $env:NEO_VAULT_FILE -Raw; if ([string]::IsNullOrWhiteSpace($enc)) { exit 1 }; $sec = ConvertTo-SecureString $enc.Trim(); $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec); try { [Console]::Out.Write([Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }"#;
        let out = std_command(
            "powershell",
            &["-NoProfile", "-NonInteractive", "-Command", ps],
        )
        .env("NEO_VAULT_FILE", &path)
        .output()
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let bin = which_binary("secret-tool")?;
        let out = StdCommand::new(bin)
            .args([
                "lookup",
                "application",
                KEYCHAIN_SERVICE_ID,
                "profile_id",
                profile_id,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

pub fn vault_delete_secret(profile_id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let Some(bin) = which_binary("security") else {
            return false;
        };
        StdCommand::new(bin)
            .args([
                "delete-generic-password",
                "-s",
                KEYCHAIN_SERVICE_ID,
                "-a",
                profile_id,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    #[cfg(windows)]
    {
        let path = windows_dpapi_vault_path(profile_id);
        if path.is_file() {
            return std::fs::remove_file(path).is_ok();
        }
        true
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let Some(bin) = which_binary("secret-tool") else {
            return false;
        };
        StdCommand::new(bin)
            .args([
                "clear",
                "application",
                KEYCHAIN_SERVICE_ID,
                "profile_id",
                profile_id,
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}
