//! Interactive "Add & Login Account for Agent" modal supporting ALL providers & accounts:
//! - Antigravity (`agy acp --login` OS Keyring + isolated `CLOUDSDK_CONFIG` / external ADC JSON)
//! - OpenAI Codex (`codex login`, `codex login --device-auth`, `codex login --with-api-key` in isolated `CODEX_HOME`)
//! - OpenCode (`opencode --standalone auth login` in isolated `HOME` or host store)
//!   Includes sticky action footer, anti-login-loop guard, rolling OAuth URL capture, and 1-click Account B–D working backend switches when `gcloud` is not installed.

use crate::auth::{strip_terminal_ansi, which_binary};
use crate::models::{AiProvider, AuthMode, AuthProfile, AuthVerificationStatus};
use crate::redaction::redact_text;
use crate::runtime::AppRuntime;
use crate::ui::widgets::{auth_pill_class, make_icon_btn, make_pill, set_icon_btn};
use gtk4::prelude::*;
use libadwaita::prelude::AdwWindowExt;
use regex::Regex;
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

struct ActivePtySession {
    #[cfg(unix)]
    master_file: Arc<Mutex<std::fs::File>>,
    #[cfg(not(unix))]
    stdin_pipe: Arc<Mutex<Option<std::process::ChildStdin>>>,
    child: Arc<Mutex<Option<Child>>>,
}

impl ActivePtySession {
    fn write_line(&self, line: &str) {
        #[cfg(unix)]
        if let Ok(mut f) = self.master_file.lock() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.write_all(b"\n");
            let _ = f.flush();
        }
        #[cfg(not(unix))]
        if let Ok(mut guard) = self.stdin_pipe.lock()
            && let Some(ref mut sin) = *guard
        {
            let _ = sin.write_all(line.as_bytes());
            let _ = sin.write_all(b"\n");
            let _ = sin.flush();
        }
    }

    fn terminate(&self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(ref mut ch) = *guard
        {
            crate::platform::terminate_process_tree(ch.id());
            crate::platform::kill_process_tree(ch.id());
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}

fn extract_latest_https_url(text: &str) -> Option<String> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_RE.get_or_init(|| Regex::new(r"https://[^\s\x22'<>\]\)]+").unwrap());
    re.find_iter(text)
        .last()
        .map(|m| m.as_str().trim_end_matches(['.', ',', ';', ':', ')']).to_string())
}

enum PtyEvent {
    Output(String),
    Exited(i32),
}

#[cfg(unix)]
fn spawn_pty_command(
    argv: &[String],
    env: &std::collections::HashMap<String, String>,
) -> Result<(ActivePtySession, async_channel::Receiver<PtyEvent>), String> {
    if argv.is_empty() {
        return Err("Empty login command.".into());
    }
    let mut master_raw: libc::c_int = -1;
    let mut slave_raw: libc::c_int = -1;
    let rc = unsafe {
        libc::openpty(
            &mut master_raw,
            &mut slave_raw,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err("Failed allocating pseudo-terminal (openpty).".into());
    }

    let master_fd = unsafe { OwnedFd::from_raw_fd(master_raw) };
    let slave_fd = unsafe { OwnedFd::from_raw_fd(slave_raw) };
    let slave_in = slave_fd
        .try_clone()
        .map_err(|e| format!("PTY clone failed: {e}"))?;
    let slave_out = slave_fd
        .try_clone()
        .map_err(|e| format!("PTY clone failed: {e}"))?;
    let slave_err = slave_fd;
    let slave_num = slave_in.as_raw_fd();

    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .env_clear()
        .envs(env)
        .stdin(Stdio::from(slave_in))
        .stdout(Stdio::from(slave_out))
        .stderr(Stdio::from(slave_err));

    unsafe {
        cmd.pre_exec(move || {
            libc::setsid();
            libc::ioctl(slave_num, libc::TIOCSCTTY as _, 0);
            Ok(())
        });
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed launching '{}': {e}", argv[0]))?;
    let child_arc = Arc::new(Mutex::new(Some(child)));

    let master_read_fd = master_fd
        .try_clone()
        .map_err(|e| format!("PTY master clone failed: {e}"))?;
    let master_file = Arc::new(Mutex::new(std::fs::File::from(master_fd)));
    let (tx, rx) = async_channel::unbounded::<PtyEvent>();

    let child_wait = child_arc.clone();
    std::thread::spawn(move || {
        let mut reader = std::fs::File::from(master_read_fd);
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let cleaned = redact_text(&strip_terminal_ansi(&chunk));
                    if !cleaned.is_empty() {
                        let _ = tx.send_blocking(PtyEvent::Output(cleaned));
                    }
                }
            }
        }
        let code = child_wait
            .lock()
            .ok()
            .and_then(|mut g| g.as_mut().and_then(|c| c.wait().ok()))
            .and_then(|s| s.code())
            .unwrap_or(-1);
        let _ = tx.send_blocking(PtyEvent::Exited(code));
    });

    Ok((
        ActivePtySession {
            master_file,
            child: child_arc,
        },
        rx,
    ))
}

#[cfg(not(unix))]
fn spawn_pipe_reader<R: Read + Send + 'static>(
    stream: Option<R>,
    tx_c: async_channel::Sender<PtyEvent>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let Some(mut r) = stream else {
            return;
        };
        let mut buf = [0u8; 4096];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let cleaned = redact_text(&strip_terminal_ansi(&chunk));
                    if !cleaned.is_empty() {
                        let _ = tx_c.send_blocking(PtyEvent::Output(cleaned));
                    }
                }
            }
        }
    })
}

#[cfg(not(unix))]
fn spawn_pty_command(
    argv: &[String],
    env: &std::collections::HashMap<String, String>,
) -> Result<(ActivePtySession, async_channel::Receiver<PtyEvent>), String> {
    if argv.is_empty() {
        return Err("Empty login command.".into());
    }
    let (prog, final_args) = crate::platform::wrap_command_program(&argv[0], &argv[1..]);
    let mut cmd = Command::new(&prog);
    cmd.args(&final_args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::platform::apply_no_window_std(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed launching '{}': {e}", argv[0]))?;
    let stdin_pipe = Arc::new(Mutex::new(child.stdin.take()));
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let child_arc = Arc::new(Mutex::new(Some(child)));
    let (tx, rx) = async_channel::unbounded::<PtyEvent>();

    let t_out = spawn_pipe_reader(stdout, tx.clone());
    let t_err = spawn_pipe_reader(stderr, tx.clone());
    let child_wait = child_arc.clone();
    std::thread::spawn(move || {
        let _ = t_out.join();
        let _ = t_err.join();
        let code = child_wait
            .lock()
            .ok()
            .and_then(|mut g| g.as_mut().and_then(|c| c.wait().ok()))
            .and_then(|s| s.code())
            .unwrap_or(-1);
        let _ = tx.send_blocking(PtyEvent::Exited(code));
    });

    Ok((
        ActivePtySession {
            stdin_pipe,
            child: child_arc,
        },
        rx,
    ))
}

fn slot_modes() -> [AuthMode; 4] {
    [
        AuthMode::OsKeyring,
        AuthMode::Adc,
        AuthMode::CodexHome,
        AuthMode::OpenCodeHome,
    ]
}

pub fn open_login_account_dialog(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    preselect_agent_id: Option<&str>,
    preselect_profile_id: Option<&str>,
    on_toast: Rc<dyn Fn(&str)>,
) {
    open_login_account_dialog_with_option(
        parent,
        runtime,
        preselect_agent_id,
        preselect_profile_id,
        None,
        on_toast,
    );
}

pub fn open_login_account_dialog_with_option(
    parent: &impl IsA<gtk4::Window>,
    runtime: AppRuntime,
    preselect_agent_id: Option<&str>,
    preselect_profile_id: Option<&str>,
    preselect_option: Option<&str>,
    on_toast: Rc<dyn Fn(&str)>,
) {
    let win = libadwaita::Window::builder()
        .transient_for(parent)
        .modal(true)
        .default_width(840)
        .default_height(760)
        .title("Add & Login Account (All Providers & Profiles)")
        .build();
    win.add_css_class("neo-window");

    let toolbar = libadwaita::ToolbarView::new();
    let header = libadwaita::HeaderBar::new();
    toolbar.add_top_bar(&header);

    // Sticky container: ScrollView above + sticky footer buttons ALWAYS visible
    let dialog_vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let scroll = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .build();
    let body = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(14)
        .margin_bottom(14)
        .margin_start(18)
        .margin_end(18)
        .build();
    scroll.set_child(Some(&body));
    dialog_vbox.append(&scroll);

    let footer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(10)
        .halign(gtk4::Align::End)
        .margin_top(10)
        .margin_bottom(12)
        .margin_start(18)
        .margin_end(18)
        .build();
    let verify_all_btn = make_icon_btn(
        "view-refresh-symbolic",
        Some("Verify All Accounts"),
        "Check authentication status across all configured account slots",
        false,
    );
    let del_acct_btn = make_icon_btn(
        "edit-delete-symbolic",
        Some("Delete Account"),
        "Delete selected custom account slot",
        false,
    );
    del_acct_btn.add_css_class("destructive-action");
    del_acct_btn.set_visible(false);
    let save_acct_btn = make_icon_btn(
        "document-save-symbolic",
        Some("Save Account"),
        "Save account slot configuration",
        false,
    );
    let close_btn = make_icon_btn("window-close-symbolic", Some("Done"), "Close login dialog", false);
    let verify_bind_btn = make_icon_btn(
        "object-select-symbolic",
        Some("Verify & Bind to Agent"),
        "Verify credentials and bind account to target agent",
        false,
    );
    verify_bind_btn.add_css_class("suggested-action");
    footer.append(&del_acct_btn);
    footer.append(&verify_all_btn);
    footer.append(&save_acct_btn);
    footer.append(&close_btn);
    footer.append(&verify_bind_btn);
    dialog_vbox.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    dialog_vbox.append(&footer);

    toolbar.set_content(Some(&dialog_vbox));
    win.set_content(Some(&toolbar));

    // Section 0: All AI Provider Login Options (Gemini, OpenCode, Codex, Other AI)
    let opt_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    opt_card.add_css_class("neo-card");
    let opt_hdr = gtk4::Label::builder()
        .label("0. Choose AI Login Option (Gemini • OpenCode • Codex • Other AI)")
        .xalign(0.0)
        .build();
    opt_hdr.add_css_class("neo-section-title");
    opt_card.append(&opt_hdr);

    let agy_inst = which_binary(&runtime.db.get_setting_or("cli_binary", "agy")).is_some();
    let oc_inst = which_binary("opencode").is_some();
    let codex_inst = which_binary("codex").is_some();
    let gcloud_inst = which_binary("gcloud").is_some();
    let gem_cli_inst = which_binary("gemini").is_some();
    let claude_inst = which_binary("claude").is_some();

    let opt_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    opt_row.set_homogeneous(true);
    let opt_gemini_btn = make_icon_btn(
        "starred-symbolic",
        Some(if agy_inst {
            "Gemini (OAuth Ready)"
        } else {
            "Gemini (agy)"
        }),
        "Google OAuth via `agy acp --login` (Account A / Keyring)",
        false,
    );
    let opt_adc_btn = make_icon_btn(
        "mail-send-symbolic",
        Some(if gcloud_inst {
            "Gemini ADC (gcloud Ready)"
        } else {
            "Gemini ADC (JSON)"
        }),
        "Isolated Multi-Gmail ADC JSON / `gcloud auth application-default login`",
        false,
    );
    let opt_oc_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some(if oc_inst { "OpenCode (Installed)" } else { "OpenCode" }),
        "Isolated OpenCode account (`opencode --standalone auth login`) — OpenAI/Anthropic/Gemini/etc.",
        false,
    );
    let opt_codex_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some(if codex_inst {
            "Codex (Installed)"
        } else {
            "Codex (OpenAI)"
        }),
        "Isolated OpenAI Codex (`codex login`, `--device-auth`, or `--with-api-key`)",
        false,
    );
    let opt_other_btn = make_icon_btn(
        "preferences-system-symbolic",
        Some("Other AI (Claude/Gemini/Custom)"),
        "Configure Claude Code, Gemini CLI, Ollama, Aider, or Custom AI CLI",
        false,
    );

    opt_row.append(&opt_gemini_btn);
    opt_row.append(&opt_adc_btn);
    opt_row.append(&opt_oc_btn);
    opt_row.append(&opt_codex_btn);
    opt_row.append(&opt_other_btn);
    opt_card.append(&opt_row);

    let cli_matrix_lbl = gtk4::Label::builder()
        .label(format!(
            "Detected Host CLIs: agy={}  |  opencode={}  |  codex={}  |  gcloud={}  |  gemini={}  |  claude={}",
            if agy_inst { "✓" } else { "absent" },
            if oc_inst { "✓" } else { "absent" },
            if codex_inst { "✓" } else { "absent" },
            if gcloud_inst { "✓" } else { "absent" },
            if gem_cli_inst { "✓" } else { "absent" },
            if claude_inst { "✓" } else { "absent" },
        ))
        .wrap(true)
        .xalign(0.0)
        .build();
    cli_matrix_lbl.add_css_class("neo-mono");
    opt_card.append(&cli_matrix_lbl);

    // Collapsible Other AI CLI Panel (Gemini CLI / Claude Code / Custom Binary)
    let other_ai_box = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    other_ai_box.add_css_class("neo-card-subtle");
    other_ai_box.set_visible(preselect_option == Some("other"));
    let other_grid = gtk4::Grid::builder().column_spacing(10).row_spacing(6).build();
    let other_provs = [AiProvider::Gemini, AiProvider::Claude, AiProvider::Custom];
    let other_prov_dd = gtk4::DropDown::from_strings(&[
        "Gemini CLI (`gemini`)",
        "Claude Code (`claude`)",
        "Custom AI CLI",
    ]);
    let other_bin_entry = gtk4::Entry::builder()
        .text("gemini")
        .placeholder_text("CLI binary name or path (e.g., gemini, claude, aider)")
        .hexpand(true)
        .build();
    let other_args_entry = gtk4::Entry::builder()
        .text("")
        .placeholder_text("Optional login args (e.g., `auth login` or `setup-token`; blank = interactive)")
        .hexpand(true)
        .build();
    {
        let ob = other_bin_entry.clone();
        let oa = other_args_entry.clone();
        other_prov_dd.connect_selected_notify(move |dd| match dd.selected() {
            0 => {
                ob.set_text("gemini");
                oa.set_text("");
            }
            1 => {
                ob.set_text("claude");
                oa.set_text("setup-token");
            }
            _ => {
                ob.set_text("");
                oa.set_text("");
            }
        });
    }
    let other_bind_btn = make_icon_btn(
        "object-select-symbolic",
        Some("Bind Agent to Selected Other AI"),
        "Bind selected custom AI CLI provider to agent",
        false,
    );
    let other_run_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some("Run Custom AI Login in Terminal"),
        "Launch custom AI CLI login flow",
        false,
    );
    other_run_btn.add_css_class("suggested-action");
    let other_btn_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    other_btn_row.append(&other_bind_btn);
    other_btn_row.append(&other_run_btn);

    other_grid.attach(&gtk4::Label::builder().label("Other AI:").xalign(0.0).build(), 0, 0, 1, 1);
    other_grid.attach(&other_prov_dd, 1, 0, 1, 1);
    other_grid.attach(&gtk4::Label::builder().label("CLI Binary:").xalign(0.0).build(), 2, 0, 1, 1);
    other_grid.attach(&other_bin_entry, 3, 0, 1, 1);
    other_grid.attach(&gtk4::Label::builder().label("Login Args:").xalign(0.0).build(), 0, 1, 1, 1);
    other_grid.attach(&other_args_entry, 1, 1, 3, 1);
    other_ai_box.append(&other_grid);
    other_ai_box.append(&other_btn_row);
    opt_card.append(&other_ai_box);
    body.append(&opt_card);

    // Toggle Other AI panel cleanly
    {
        let oa_b = other_ai_box.clone();
        opt_other_btn.connect_clicked(move |_| {
            oa_b.set_visible(!oa_b.is_visible());
        });
    }

    // Card 1: Target Agent & Account Slot
    let sel_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    sel_card.add_css_class("neo-card");
    let sel_hdr = gtk4::Label::builder()
        .label("1. Target Agent & Account Slot")
        .xalign(0.0)
        .build();
    sel_hdr.add_css_class("neo-section-title");
    sel_card.append(&sel_hdr);

    let grid = gtk4::Grid::builder().column_spacing(12).row_spacing(8).build();

    let agents = runtime.db.list_agent_profiles();
    let mut agent_ids: Vec<Option<String>> = agents.iter().map(|a| Some(a.agent_id.clone())).collect();
    agent_ids.push(None);
    let mut agent_labels: Vec<String> = agents
        .iter()
        .map(|a| format!("{} [{}]", a.display_name, a.provider.as_str()))
        .collect();
    agent_labels.push("(Account Only — Do Not Bind to Agent)".into());
    let agent_refs: Vec<&str> = agent_labels.iter().map(String::as_str).collect();
    let agent_dd = gtk4::DropDown::from_strings(&agent_refs);
    if let Some(pre_ag) = preselect_agent_id
        && let Some(pos) = agent_ids.iter().position(|id| id.as_deref() == Some(pre_ag))
    {
        agent_dd.set_selected(pos as u32);
    } else if preselect_agent_id.is_none() && preselect_profile_id.is_some() {
        agent_dd.set_selected((agent_ids.len() - 1) as u32);
    }

    let profiles_rc: Rc<RefCell<Vec<AuthProfile>>> =
        Rc::new(RefCell::new(runtime.db.list_auth_profiles()));
    let prof_ids_rc: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));

    let build_prof_dropdown_items = |profs: &[AuthProfile]| -> (Vec<Option<String>>, Vec<String>) {
        let mut ids: Vec<Option<String>> = profs.iter().map(|p| Some(p.profile_id.clone())).collect();
        ids.push(None);
        let mut labels: Vec<String> = profs
            .iter()
            .map(|p| {
                format!(
                    "{} — {} ({})",
                    p.name,
                    p.auth_mode.label(),
                    p.verification_status.login_done_label()
                )
            })
            .collect();
        labels.push("+ Create New Account Slot".into());
        (ids, labels)
    };

    let (init_ids, init_labels) = build_prof_dropdown_items(&profiles_rc.borrow());
    *prof_ids_rc.borrow_mut() = init_ids;
    let init_refs: Vec<&str> = init_labels.iter().map(String::as_str).collect();
    let prof_dd = gtk4::DropDown::from_strings(&init_refs);

    let initial_prof_idx = {
        let ids = prof_ids_rc.borrow();
        if preselect_profile_id == Some("__NEW__") {
            ids.len().saturating_sub(1)
        } else if let Some(pre_p) = preselect_profile_id {
            ids.iter()
                .position(|id| id.as_deref() == Some(pre_p))
                .unwrap_or(0)
        } else if let Some(pre_ag) = preselect_agent_id
            && let Some(ag) = agents.iter().find(|a| a.agent_id == pre_ag)
        {
            ids.iter()
                .position(|id| id.as_deref() == Some(ag.auth_profile_id.as_str()))
                .unwrap_or(0)
        } else {
            0
        }
    };
    prof_dd.set_selected(initial_prof_idx as u32);

    let modes = slot_modes();
    let mode_labels: Vec<&str> = modes.iter().map(AuthMode::label).collect();
    let mode_dd = gtk4::DropDown::from_strings(&mode_labels);

    let slot_name_entry = gtk4::Entry::builder()
        .placeholder_text("New slot name (e.g., Codex Work or Gmail 5)")
        .hexpand(true)
        .build();
    let hint_entry = gtk4::Entry::builder()
        .placeholder_text("Gmail / Account Label (e.g., gmail2@gmail.com)")
        .hexpand(true)
        .build();
    let iso_dir_entry = gtk4::Entry::builder()
        .placeholder_text("Isolated profile dir (leave blank for host default where supported)")
        .hexpand(true)
        .build();
    let adc_entry = gtk4::Entry::builder()
        .placeholder_text("External ADC JSON path (/path/to/application_default_credentials.json)")
        .hexpand(true)
        .build();
    let project_entry = gtk4::Entry::builder()
        .placeholder_text("Optional GOOGLE_CLOUD_QUOTA_PROJECT")
        .hexpand(true)
        .build();
    let browse_adc_btn = make_icon_btn(
        "folder-open-symbolic",
        Some("Browse JSON"),
        "Select external ADC credentials JSON file",
        false,
    );

    let win_br = win.clone();
    let ae_br = adc_entry.clone();
    browse_adc_btn.connect_clicked(move |_| {
        let dlg = gtk4::FileDialog::builder()
            .title("Select External ADC Credentials JSON")
            .build();
        let ae_c = ae_br.clone();
        dlg.open(Some(&win_br), gtk4::gio::Cancellable::NONE, move |res| {
            if let Ok(f) = res
                && let Some(path) = f.path()
            {
                ae_c.set_text(&path.to_string_lossy());
            }
        });
    });

    let slot_name_lbl = gtk4::Label::builder().label("Slot Name:").xalign(0.0).build();
    let iso_dir_lbl = gtk4::Label::builder().label("Isolated Dir:").xalign(0.0).build();
    let adc_lbl = gtk4::Label::builder().label("ADC JSON Path:").xalign(0.0).build();
    let gcp_lbl = gtk4::Label::builder().label("GCP Project ID:").xalign(0.0).build();

    grid.attach(&gtk4::Label::builder().label("Bind to Agent:").xalign(0.0).build(), 0, 0, 1, 1);
    grid.attach(&agent_dd, 1, 0, 2, 1);
    grid.attach(&gtk4::Label::builder().label("Account Slot:").xalign(0.0).build(), 0, 1, 1, 1);
    grid.attach(&prof_dd, 1, 1, 2, 1);
    grid.attach(&gtk4::Label::builder().label("Auth Backend:").xalign(0.0).build(), 0, 2, 1, 1);
    grid.attach(&mode_dd, 1, 2, 2, 1);
    grid.attach(&slot_name_lbl, 0, 3, 1, 1);
    grid.attach(&slot_name_entry, 1, 3, 2, 1);
    grid.attach(&gtk4::Label::builder().label("Account / Gmail:").xalign(0.0).build(), 0, 4, 1, 1);
    grid.attach(&hint_entry, 1, 4, 2, 1);
    grid.attach(&iso_dir_lbl, 0, 5, 1, 1);
    grid.attach(&iso_dir_entry, 1, 5, 2, 1);
    grid.attach(&adc_lbl, 0, 6, 1, 1);
    grid.attach(&adc_entry, 1, 6, 1, 1);
    grid.attach(&browse_adc_btn, 2, 6, 1, 1);
    grid.attach(&gcp_lbl, 0, 7, 1, 1);
    grid.attach(&project_entry, 1, 7, 2, 1);
    sel_card.append(&grid);

    let status_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let slot_mode_lbl = gtk4::Label::builder().label("").xalign(0.0).hexpand(true).build();
    slot_mode_lbl.add_css_class("neo-muted");
    let slot_ver_pill = make_pill("ver: --", "pill-idle");
    let slot_status_pill = make_pill("LOGIN REQUIRED", "pill-unverified");
    status_row.append(&slot_mode_lbl);
    status_row.append(&slot_ver_pill);
    status_row.append(&slot_status_pill);
    sel_card.append(&status_row);
    body.append(&sel_card);

    // Card 2: Login Success / ADC Helper Banner + Interactive Terminal & API Key Stdin Login
    let term_card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    term_card.add_css_class("neo-card");

    let success_banner = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    success_banner.add_css_class("neo-banner-success");
    let success_lbl = gtk4::Label::builder()
        .label("✓ LOGIN SUCCESS — Account verified and ready.")
        .wrap(true)
        .xalign(0.0)
        .build();
    success_lbl.add_css_class("neo-section-title");
    let force_relogin_chk = gtk4::CheckButton::with_label(
        "Allow manual re-login / overwrite active session (prevents accidental login loops)",
    );
    force_relogin_chk.set_active(false);
    success_banner.append(&success_lbl);
    success_banner.append(&force_relogin_chk);
    success_banner.set_visible(false);
    term_card.append(&success_banner);

    // Helpful recovery/switch banner shown automatically when ADC slot lacks `gcloud` & JSON
    let adc_fix_banner = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    adc_fix_banner.add_css_class("neo-banner-warn");
    let adc_fix_lbl = gtk4::Label::builder()
        .label(concat!(
            "`gcloud` CLI is not installed on this computer, so interactive Google ADC login cannot spawn a browser yet.\n",
            "Choose a working setup for this agent right now, or browse an external ADC JSON above / install `google-cloud-cli` (`yay -S google-cloud-cli`):"
        ))
        .wrap(true)
        .xalign(0.0)
        .build();
    let adc_fix_btns = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let switch_codex_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some("Switch to Isolated Codex Login"),
        "Switch this slot to isolated OpenAI Codex home",
        false,
    );
    switch_codex_btn.add_css_class("suggested-action");
    let switch_oc_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some("Switch to Isolated OpenCode Login"),
        "Switch this slot to isolated OpenCode home",
        false,
    );
    let share_acct_a_btn = make_icon_btn(
        "object-select-symbolic",
        Some("Use Verified Account A (Shared)"),
        "Bind target agent to verified primary Account A",
        false,
    );
    let recheck_gcloud_btn = make_icon_btn(
        "view-refresh-symbolic",
        Some("Re-Check `gcloud`"),
        "Re-scan PATH for gcloud CLI",
        false,
    );
    adc_fix_btns.append(&switch_codex_btn);
    adc_fix_btns.append(&switch_oc_btn);
    adc_fix_btns.append(&share_acct_a_btn);
    adc_fix_btns.append(&recheck_gcloud_btn);
    adc_fix_banner.append(&adc_fix_lbl);
    adc_fix_banner.append(&adc_fix_btns);
    adc_fix_banner.set_visible(false);
    term_card.append(&adc_fix_banner);

    let term_hdr_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let term_hdr = gtk4::Label::builder()
        .label("2. CLI Authentication & Session Status")
        .xalign(0.0)
        .hexpand(true)
        .build();
    term_hdr.add_css_class("neo-section-title");
    let open_url_btn = make_icon_btn(
        "system-run-symbolic",
        Some("Open Login URL"),
        "Open captured OAuth URL in browser",
        false,
    );
    open_url_btn.set_sensitive(false);
    let device_login_btn = make_icon_btn(
        "dialog-password-symbolic",
        Some("Device Code (--device-auth)"),
        "Run headless device authorization login",
        false,
    );
    device_login_btn.set_visible(false);
    let launch_login_btn = make_icon_btn(
        "utilities-terminal-symbolic",
        Some("Start Interactive Login"),
        "Launch CLI login session inside embedded terminal",
        false,
    );
    launch_login_btn.add_css_class("suggested-action");
    term_hdr_row.append(&term_hdr);
    term_hdr_row.append(&open_url_btn);
    term_hdr_row.append(&device_login_btn);
    term_hdr_row.append(&launch_login_btn);
    term_card.append(&term_hdr_row);

    // Codex API key stdin row (hidden unless CodexHome mode)
    let apikey_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let apikey_entry = gtk4::PasswordEntry::builder()
        .placeholder_text("Optional OpenAI API key for `codex login --with-api-key` (never saved in SQLite)")
        .show_peek_icon(true)
        .hexpand(true)
        .build();
    let apikey_btn = make_icon_btn(
        "dialog-password-symbolic",
        Some("Login via API Key"),
        "Authenticate Codex CLI using API key stdin without storing secret in DB",
        false,
    );
    apikey_row.append(&apikey_entry);
    apikey_row.append(&apikey_btn);
    apikey_row.set_visible(false);
    term_card.append(&apikey_row);

    let term_tv = gtk4::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk4::WrapMode::WordChar)
        .build();
    term_tv.add_css_class("neo-terminal");
    term_tv.buffer().set_text(
        "Use the login button above for interactive auth, pick an isolated Codex/OpenCode backend, or select an external ADC JSON and click 'Verify & Bind to Agent'.\n",
    );
    let term_sc = gtk4::ScrolledWindow::builder()
        .min_content_height(135)
        .max_content_height(185)
        .build();
    term_sc.set_child(Some(&term_tv));
    term_card.append(&term_sc);

    let stdin_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let stdin_entry = gtk4::Entry::builder()
        .placeholder_text("Paste authorization code / press Enter to respond to interactive CLI prompt...")
        .hexpand(true)
        .sensitive(false)
        .build();
    let send_stdin_btn = make_icon_btn(
        "document-send-symbolic",
        Some("Send Input"),
        "Send code or confirmation input to interactive CLI session",
        false,
    );
    send_stdin_btn.set_sensitive(false);
    stdin_row.append(&stdin_entry);
    stdin_row.append(&send_stdin_btn);
    term_card.append(&stdin_row);
    body.append(&term_card);

    let active_pty: Rc<RefCell<Option<Rc<ActivePtySession>>>> = Rc::new(RefCell::new(None));
    let detected_url: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let rolling_pty_output: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    let created_custom_id: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let suppress_mode_notify = Rc::new(Cell::new(false));

    type RefreshProfDdCb = Rc<dyn Fn(Option<&str>)>;
    type UpdateAuthStatusCb = Rc<dyn Fn(Option<&AuthProfile>, AuthMode)>;

    // Refresh account list inside dropdown while keeping a target profile selected
    let refresh_prof_dropdown: RefreshProfDdCb = {
        let rt = runtime.clone();
        let profiles_rc = profiles_rc.clone();
        let prof_ids_rc = prof_ids_rc.clone();
        let prof_dd = prof_dd.clone();
        Rc::new(move |select_pid: Option<&str>| {
            let latest = rt.db.list_auth_profiles();
            *profiles_rc.borrow_mut() = latest.clone();
            let (ids, labels) = build_prof_dropdown_items(&latest);
            *prof_ids_rc.borrow_mut() = ids.clone();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let model = gtk4::StringList::new(&refs);
            prof_dd.set_model(Some(&model));
            if let Some(target) = select_pid
                && let Some(pos) = ids.iter().position(|id| id.as_deref() == Some(target))
            {
                prof_dd.set_selected(pos as u32);
            }
        })
    };

    // Shared helper: update visibility of mode-specific fields, Login Success banner, and ADC recovery card
    let update_auth_status_ui: UpdateAuthStatusCb = {
        let rt_u = runtime.clone();
        let slot_mode_lbl = slot_mode_lbl.clone();
        let slot_ver_pill = slot_ver_pill.clone();
        let slot_status_pill = slot_status_pill.clone();
        let success_banner = success_banner.clone();
        let success_lbl = success_lbl.clone();
        let adc_fix_banner = adc_fix_banner.clone();
        let share_acct_a_btn = share_acct_a_btn.clone();
        let force_relogin_chk = force_relogin_chk.clone();
        let launch_login_btn = launch_login_btn.clone();
        let device_login_btn = device_login_btn.clone();
        let del_acct_btn = del_acct_btn.clone();
        let close_btn = close_btn.clone();
        let verify_bind_btn = verify_bind_btn.clone();
        let iso_dir_lbl = iso_dir_lbl.clone();
        let iso_dir_entry = iso_dir_entry.clone();
        let adc_lbl = adc_lbl.clone();
        let adc_entry = adc_entry.clone();
        let browse_adc_btn = browse_adc_btn.clone();
        let gcp_lbl = gcp_lbl.clone();
        let project_entry = project_entry.clone();
        let apikey_row = apikey_row.clone();

        Rc::new(move |prof_opt: Option<&AuthProfile>, mode: AuthMode| {
            let ver_txt = rt_u.auth.backend_version_label(mode);
            slot_ver_pill.set_text(&format!("ver: {ver_txt}"));
            for cls in [
                "pill-verified",
                "pill-shared",
                "pill-unverified",
                "pill-error",
                "pill-ratelimit",
                "pill-idle",
            ] {
                slot_status_pill.remove_css_class(cls);
            }

            let show_iso_dir = matches!(
                mode,
                AuthMode::Adc | AuthMode::CodexHome | AuthMode::OpenCodeHome
            );
            let show_adc = mode == AuthMode::Adc;
            let show_codex = mode == AuthMode::CodexHome;
            iso_dir_lbl.set_visible(show_iso_dir);
            iso_dir_entry.set_visible(show_iso_dir);
            adc_lbl.set_visible(show_adc);
            adc_entry.set_visible(show_adc);
            browse_adc_btn.set_visible(show_adc);
            gcp_lbl.set_visible(show_adc);
            project_entry.set_visible(show_adc);
            device_login_btn.set_visible(show_codex);
            apikey_row.set_visible(show_codex);

            let is_online = prof_opt.is_some_and(|p| p.verification_status.is_online());
            match prof_opt {
                Some(p) => {
                    slot_mode_lbl.set_text(&format!("Backend: {}", mode.label()));
                    let pill_txt = if is_online {
                        format!(
                            "{} • {}",
                            p.verification_status.login_done_label(),
                            p.verification_status.label()
                        )
                    } else {
                        p.verification_status.login_done_label().to_string()
                    };
                    slot_status_pill.add_css_class(auth_pill_class(p.verification_status));
                    slot_status_pill.set_text(&pill_txt);

                    if is_online {
                        let hint_disp = if p.account_hint.trim().is_empty() {
                            p.name.as_str()
                        } else {
                            p.account_hint.as_str()
                        };
                        success_lbl.set_text(&format!(
                            "✓ LOGIN SUCCESS — '{}' ({}) is active & verified [{}]. No further login needed.",
                            p.name, hint_disp, ver_txt
                        ));
                        success_banner.set_visible(true);
                    } else {
                        success_banner.set_visible(false);
                    }
                }
                None => {
                    slot_mode_lbl.set_text(&format!("New Slot Mode: {}", mode.label()));
                    slot_status_pill.add_css_class("pill-unverified");
                    slot_status_pill.set_text("NEW SLOT");
                    success_banner.set_visible(false);
                }
            }

            let has_gcloud = which_binary("gcloud").is_some();
            let has_adc_json = !adc_entry.text().trim().is_empty();
            let adc_blocked_no_gcloud = mode == AuthMode::Adc && !has_gcloud && !has_adc_json && !is_online;
            adc_fix_banner.set_visible(adc_blocked_no_gcloud);
            let acct_a_online = rt_u
                .db
                .get_auth_profile("account-a")
                .is_some_and(|a| a.verification_status.is_online());
            share_acct_a_btn.set_visible(acct_a_online);

            let allow_interactive = (!is_online || force_relogin_chk.is_active()) && !(mode == AuthMode::Adc && !has_gcloud);
            launch_login_btn.set_sensitive(allow_interactive);
            device_login_btn.set_sensitive(!is_online || force_relogin_chk.is_active());
            let is_custom_acct = prof_opt
                .map(|p| !matches!(p.profile_id.as_str(), "account-a" | "account-b" | "account-c" | "account-d"))
                .unwrap_or(false);
            del_acct_btn.set_visible(is_custom_acct);

            if is_online {
                launch_login_btn.remove_css_class("suggested-action");
                verify_bind_btn.remove_css_class("suggested-action");
                close_btn.add_css_class("suggested-action");
                let lbl = match mode {
                    AuthMode::OsKeyring => "Re-Login Google OAuth",
                    AuthMode::Adc => "Re-Login Isolated gcloud",
                    AuthMode::CodexHome => "Re-Login Codex Browser",
                    AuthMode::OpenCodeHome => "Re-Login OpenCode",
                    AuthMode::Mock => "Re-Verify Mock",
                };
                set_icon_btn(
                    &launch_login_btn,
                    "view-refresh-symbolic",
                    Some(lbl),
                    "Re-authenticate this verified account slot",
                );
            } else if adc_blocked_no_gcloud {
                close_btn.remove_css_class("suggested-action");
                launch_login_btn.remove_css_class("suggested-action");
                verify_bind_btn.remove_css_class("suggested-action");
                set_icon_btn(
                    &launch_login_btn,
                    "dialog-warning-symbolic",
                    Some("gcloud CLI Not Installed"),
                    "Install gcloud CLI or switch slot to Codex/OpenCode/Account A",
                );
            } else {
                close_btn.remove_css_class("suggested-action");
                verify_bind_btn.add_css_class("suggested-action");
                launch_login_btn.add_css_class("suggested-action");
                let lbl = match mode {
                    AuthMode::OsKeyring => "Run Google OAuth (`agy acp --login`)",
                    AuthMode::Adc => "Run Isolated gcloud Login",
                    AuthMode::CodexHome => "Codex Browser Login (`codex login`)",
                    AuthMode::OpenCodeHome => "Run OpenCode Login (`opencode auth login`)",
                    AuthMode::Mock => "Verify Mock Slot",
                };
                set_icon_btn(
                    &launch_login_btn,
                    "utilities-terminal-symbolic",
                    Some(lbl),
                    "Launch CLI login session inside embedded terminal",
                );
            }
        })
    };

    // Sync visible fields for currently selected existing or new slot
    let sync_fields: Rc<dyn Fn()> = {
        let prof_dd = prof_dd.clone();
        let prof_ids_rc = prof_ids_rc.clone();
        let profiles_rc = profiles_rc.clone();
        let mode_dd = mode_dd.clone();
        let suppress = suppress_mode_notify.clone();
        let slot_name_lbl = slot_name_lbl.clone();
        let slot_name_entry = slot_name_entry.clone();
        let hint_entry = hint_entry.clone();
        let iso_dir_entry = iso_dir_entry.clone();
        let adc_entry = adc_entry.clone();
        let project_entry = project_entry.clone();
        let force_relogin_chk = force_relogin_chk.clone();
        let update_ui = update_auth_status_ui.clone();
        let rt_s = runtime.clone();
        Rc::new(move || {
            force_relogin_chk.set_active(false);
            let idx = prof_dd.selected() as usize;
            let pid_opt = prof_ids_rc.borrow().get(idx).and_then(|o| o.clone());
            let prof_opt = pid_opt.and_then(|pid| {
                profiles_rc
                    .borrow()
                    .iter()
                    .find(|p| p.profile_id == pid)
                    .cloned()
            });

            let is_new = prof_opt.is_none();
            slot_name_lbl.set_visible(is_new);
            slot_name_entry.set_visible(is_new);

            let mode = match &prof_opt {
                Some(p) => {
                    if let Some(mpos) = modes.iter().position(|m| *m == p.auth_mode) {
                        suppress.set(true);
                        mode_dd.set_selected(mpos as u32);
                        suppress.set(false);
                    }
                    hint_entry.set_text(&p.account_hint);
                    iso_dir_entry.set_text(&p.gcloud_config_dir);
                    adc_entry.set_text(&p.adc_credentials_path);
                    project_entry.set_text(&p.gcp_project_id);
                    p.auth_mode
                }
                None => {
                    let m = modes
                        .get(mode_dd.selected() as usize)
                        .copied()
                        .unwrap_or(AuthMode::OsKeyring);
                    let count = profiles_rc.borrow().len() + 1;
                    let suggested_dir = if matches!(m, AuthMode::OsKeyring | AuthMode::Mock) {
                        String::new()
                    } else {
                        rt_s.auth
                            .managed_profile_dir(m, &format!("account-custom-{count}"))
                            .to_string_lossy()
                            .into_owned()
                    };
                    if slot_name_entry.text().trim().is_empty() {
                        slot_name_entry.set_text(&match m {
                            AuthMode::CodexHome => format!("Codex Account #{count}"),
                            AuthMode::OpenCodeHome => format!("OpenCode Account #{count}"),
                            AuthMode::Adc => format!("Isolated ADC #{count}"),
                            _ => format!("Agy Account #{count}"),
                        });
                    }
                    iso_dir_entry.set_text(&suggested_dir);
                    hint_entry.set_text("");
                    adc_entry.set_text("");
                    project_entry.set_text("");
                    m
                }
            };
            update_ui(prof_opt.as_ref(), mode);
        })
    };
    sync_fields();

    // When `force_relogin_chk` is toggled or user manually switches `Auth Backend:` dropdown
    {
        let prof_dd_chk = prof_dd.clone();
        let prof_ids_chk = prof_ids_rc.clone();
        let profiles_chk = profiles_rc.clone();
        let mode_dd_chk = mode_dd.clone();
        let u_chk = update_auth_status_ui.clone();
        force_relogin_chk.connect_toggled(move |_| {
            let idx = prof_dd_chk.selected() as usize;
            let pid_opt = prof_ids_chk.borrow().get(idx).and_then(|o| o.clone());
            let prof_opt = pid_opt.and_then(|pid| {
                profiles_chk
                    .borrow()
                    .iter()
                    .find(|p| p.profile_id == pid)
                    .cloned()
            });
            let mode = modes
                .get(mode_dd_chk.selected() as usize)
                .copied()
                .unwrap_or(AuthMode::OsKeyring);
            u_chk(prof_opt.as_ref(), mode);
        });
    }
    let sf1 = sync_fields.clone();
    prof_dd.connect_selected_notify(move |_| sf1());

    {
        let suppress = suppress_mode_notify.clone();
        let prof_dd_m = prof_dd.clone();
        let prof_ids_m = prof_ids_rc.clone();
        let rt_m = runtime.clone();
        let ref_m = refresh_prof_dropdown.clone();
        let iso_m = iso_dir_entry.clone();
        let upd_m = update_auth_status_ui.clone();
        let sf_new = sync_fields.clone();
        let toast_m = on_toast.clone();
        mode_dd.connect_selected_notify(move |dd| {
            if suppress.get() {
                return;
            }
            let Some(&new_mode) = modes.get(dd.selected() as usize) else {
                return;
            };
            let idx = prof_dd_m.selected() as usize;
            let pid_opt = prof_ids_m.borrow().get(idx).and_then(|o| o.clone());
            let Some(pid) = pid_opt else {
                sf_new();
                return;
            };
            if let Some(mut cur) = rt_m.db.get_auth_profile(&pid)
                && cur.auth_mode != new_mode
            {
                cur.auth_mode = new_mode;
                cur.verification_status = AuthVerificationStatus::Unverified;
                cur.last_error.clear();
                cur.quota_buckets.clear();
                if new_mode.managed_subdir().is_some() {
                    let dir = rt_m
                        .auth
                        .managed_profile_dir(new_mode, &pid)
                        .to_string_lossy()
                        .into_owned();
                    cur.gcloud_config_dir = dir.clone();
                    iso_m.set_text(&dir);
                } else {
                    cur.gcloud_config_dir.clear();
                    iso_m.set_text("");
                }
                if rt_m.db.upsert_auth_profile(&cur).is_ok() {
                    let _ = rt_m.db.checkpoint_and_sync_db();
                    rt_m.bus.publish(crate::events::AppEvent::AuthProfileUpdated(pid.clone()));
                    ref_m(Some(&pid));
                    upd_m(Some(&cur), new_mode);
                    toast_m(&format!("Switched '{}' backend to {}.", cur.name, new_mode.label()));
                }
            }
        });
    }

    // Re-evaluate ADC warning live when user types/browses ADC JSON path
    {
        let prof_dd_a = prof_dd.clone();
        let prof_ids_a = prof_ids_rc.clone();
        let profiles_a = profiles_rc.clone();
        let mode_dd_a = mode_dd.clone();
        let upd_a = update_auth_status_ui.clone();
        adc_entry.connect_changed(move |_| {
            let idx = prof_dd_a.selected() as usize;
            let pid_opt = prof_ids_a.borrow().get(idx).and_then(|o| o.clone());
            let prof_opt = pid_opt.and_then(|pid| {
                profiles_a
                    .borrow()
                    .iter()
                    .find(|p| p.profile_id == pid)
                    .cloned()
            });
            upd_a(
                prof_opt.as_ref(),
                modes
                    .get(mode_dd_a.selected() as usize)
                    .copied()
                    .unwrap_or(AuthMode::OsKeyring),
            );
        });
    }

    // When target agent changes, switch directly to that agent's bound account (Agent 1->A, 2->B, 3->C, 4->D)
    let prof_dd_ag = prof_dd.clone();
    let prof_ids_ag = prof_ids_rc.clone();
    let rt_ag_sel = runtime.clone();
    let agent_ids_sel = agent_ids.clone();
    agent_dd.connect_selected_notify(move |dd| {
        let sel_idx = dd.selected() as usize;
        let ids = prof_ids_ag.borrow();
        if let Some(Some(ag_id)) = agent_ids_sel.get(sel_idx)
            && let Some(ag) = rt_ag_sel.db.get_agent_profile(ag_id)
            && let Some(pos) = ids
                .iter()
                .position(|id| id.as_deref() == Some(ag.auth_profile_id.as_str()))
        {
            prof_dd_ag.set_selected(pos as u32);
        }
    });

    // Helper: save or create selected account profile, returning its profile_id
    let persist_selected_profile: Rc<dyn Fn() -> Result<String, String>> = {
        let rt = runtime.clone();
        let prof_dd = prof_dd.clone();
        let prof_ids_rc = prof_ids_rc.clone();
        let mode_dd = mode_dd.clone();
        let slot_name_entry = slot_name_entry.clone();
        let hint_entry = hint_entry.clone();
        let iso_dir_entry = iso_dir_entry.clone();
        let adc_entry = adc_entry.clone();
        let project_entry = project_entry.clone();
        let created_custom_id = created_custom_id.clone();
        let refresh_dd = refresh_prof_dropdown.clone();
        Rc::new(move || {
            let idx = prof_dd.selected() as usize;
            let selected_id = prof_ids_rc.borrow().get(idx).and_then(|o| o.clone());
            let mode = modes
                .get(mode_dd.selected() as usize)
                .copied()
                .unwrap_or(AuthMode::OsKeyring);
            if let Some(pid) = selected_id {
                if let Some(mut cur) = rt.db.get_auth_profile(&pid) {
                    cur.auth_mode = mode;
                    cur.account_hint = hint_entry.text().trim().to_string();
                    if matches!(
                        cur.auth_mode,
                        AuthMode::Adc | AuthMode::CodexHome | AuthMode::OpenCodeHome
                    ) {
                        cur.gcloud_config_dir = iso_dir_entry.text().trim().to_string();
                    }
                    if cur.auth_mode == AuthMode::Adc {
                        cur.adc_credentials_path = adc_entry.text().trim().to_string();
                        cur.gcp_project_id = project_entry.text().trim().to_string();
                    }
                    rt.db.upsert_auth_profile(&cur).map_err(|e| e.to_string())?;
                    let _ = rt.db.checkpoint_and_sync_db();
                }
                return Ok(pid);
            }

            let pid = if let Some(existing) = created_custom_id.borrow().clone() {
                existing
            } else {
                let n = rt.db.list_auth_profiles().len() + 1;
                let id = format!("account-custom-{n}");
                *created_custom_id.borrow_mut() = Some(id.clone());
                id
            };
            let dir_val = iso_dir_entry.text().trim().to_string();
            let final_dir = if !dir_val.is_empty() {
                dir_val
            } else if mode.managed_subdir().is_some() {
                rt.auth
                    .managed_profile_dir(mode, &pid)
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::new()
            };
            let slot_name = slot_name_entry.text().trim().to_string();
            let prof = AuthProfile {
                profile_id: pid.clone(),
                name: if !slot_name.is_empty() {
                    slot_name
                } else if !hint_entry.text().trim().is_empty() {
                    hint_entry.text().trim().to_string()
                } else {
                    format!("Custom Account ({pid})")
                },
                account_hint: hint_entry.text().trim().to_string(),
                auth_mode: mode,
                adc_credentials_path: adc_entry.text().trim().to_string(),
                gcloud_config_dir: final_dir,
                gcp_project_id: project_entry.text().trim().to_string(),
                secret_label: String::new(),
                verification_status: AuthVerificationStatus::Unverified,
                last_verified_at: None,
                last_error: String::new(),
                quota_buckets: Vec::new(),
                notes: format!("Created ({}) via Login Account wizard.", mode.label()),
            };
            rt.db.upsert_auth_profile(&prof).map_err(|e| e.to_string())?;
            let _ = rt.db.checkpoint_and_sync_db();
            rt.bus
                .publish(crate::events::AppEvent::AuthProfileUpdated(pid.clone()));
            refresh_dd(Some(&pid));
            Ok(pid)
        })
    };

    // 1-Click working setup actions inside `adc_fix_banner` for Account B–D
    let apply_agent_provider_switch = {
        let psp = persist_selected_profile.clone();
        let rt_sw = runtime.clone();
        let ag_dd_s = agent_dd.clone();
        let ag_ids_s = agent_ids.clone();
        let ref_s = refresh_prof_dropdown.clone();
        let sf_s = sync_fields.clone();
        let tv_s = term_tv.clone();
        let toast_s = on_toast.clone();
        Rc::new(move |new_mode: AuthMode, new_prov: AiProvider| {
            let pid = match psp() {
                Ok(id) => id,
                Err(e) => {
                    toast_s(&e);
                    return;
                }
            };
            if let Some(mut cur) = rt_sw.db.get_auth_profile(&pid) {
                cur.auth_mode = new_mode;
                cur.verification_status = AuthVerificationStatus::Unverified;
                cur.last_error.clear();
                cur.quota_buckets.clear();
                if new_mode.managed_subdir().is_some() {
                    cur.gcloud_config_dir = rt_sw
                        .auth
                        .managed_profile_dir(new_mode, &pid)
                        .to_string_lossy()
                        .into_owned();
                }
                let _ = rt_sw.db.upsert_auth_profile(&cur);
            }
            if let Some(Some(aid)) = ag_ids_s.get(ag_dd_s.selected() as usize)
                && let Some(mut ag) = rt_sw.db.get_agent_profile(aid)
            {
                ag.provider = new_prov;
                ag.cli_binary = new_prov.default_binary().to_string();
                ag.model = new_prov.default_model().to_string();
                ag.effort = crate::models::sync_effort_for_model(&ag.model, ag.effort);
                ag.auth_profile_id = pid.clone();
                let _ = rt_sw.db.upsert_agent_profile(&ag);
                rt_sw.bus.publish(crate::events::AppEvent::AgentStateChanged(aid.clone()));
            }
            let _ = rt_sw.db.checkpoint_and_sync_db();
            rt_sw.bus.publish(crate::events::AppEvent::AuthProfileUpdated(pid.clone()));
            ref_s(Some(&pid));
            sf_s();
            let b = tv_s.buffer();
            let mut end = b.end_iter();
            b.insert(
                &mut end,
                &format!(
                    "\nSwitched slot '{}' to {} and updated bound agent provider to {}. Click login button above to authenticate.\n",
                    pid,
                    new_mode.label(),
                    new_prov.label()
                ),
            );
            toast_s(&format!("Switched '{pid}' to {} — ready to log in!", new_mode.label()));
        })
    };

    {
        let sw1 = apply_agent_provider_switch.clone();
        switch_codex_btn.connect_clicked(move |_| sw1(AuthMode::CodexHome, AiProvider::Codex));
        let sw2 = apply_agent_provider_switch.clone();
        switch_oc_btn.connect_clicked(move |_| sw2(AuthMode::OpenCodeHome, AiProvider::OpenCode));

        // Top AI Provider Quick Option Buttons
        let sw_g = apply_agent_provider_switch.clone();
        opt_gemini_btn.connect_clicked(move |_| sw_g(AuthMode::OsKeyring, AiProvider::Agy));
        let sw_a = apply_agent_provider_switch.clone();
        opt_adc_btn.connect_clicked(move |_| sw_a(AuthMode::Adc, AiProvider::Agy));
        let sw_o = apply_agent_provider_switch.clone();
        opt_oc_btn.connect_clicked(move |_| sw_o(AuthMode::OpenCodeHome, AiProvider::OpenCode));
        let sw_c = apply_agent_provider_switch.clone();
        opt_codex_btn.connect_clicked(move |_| sw_c(AuthMode::CodexHome, AiProvider::Codex));
    }
    if let Some(opt) = preselect_option {
        match opt {
            "gemini" => apply_agent_provider_switch(AuthMode::OsKeyring, AiProvider::Agy),
            "adc" => apply_agent_provider_switch(AuthMode::Adc, AiProvider::Agy),
            "opencode" => apply_agent_provider_switch(AuthMode::OpenCodeHome, AiProvider::OpenCode),
            "codex" => apply_agent_provider_switch(AuthMode::CodexHome, AiProvider::Codex),
            _ => {}
        }
    }
    // Bind Selected Agent to Other AI (Gemini CLI / Claude Code / Custom CLI)
    {
        let rt_oa = runtime.clone();
        let ag_dd_o = agent_dd.clone();
        let ag_ids_o = agent_ids.clone();
        let op_dd = other_prov_dd.clone();
        let ob_ent = other_bin_entry.clone();
        let tv_o = term_tv.clone();
        let toast_o = on_toast.clone();
        other_bind_btn.connect_clicked(move |_| {
            let prov = other_provs.get(op_dd.selected() as usize).copied().unwrap_or(AiProvider::Custom);
            let bin = ob_ent.text().trim().to_string();
            let eff_bin = if bin.is_empty() { prov.default_binary().to_string() } else { bin };
            if eff_bin.is_empty() {
                toast_o("Enter a CLI binary name first.");
                return;
            }
            if let Some(Some(aid)) = ag_ids_o.get(ag_dd_o.selected() as usize)
                && let Some(mut ag) = rt_oa.db.get_agent_profile(aid)
            {
                ag.provider = prov;
                ag.cli_binary = eff_bin.clone();
                ag.model = String::new();
                let _ = rt_oa.db.upsert_agent_profile(&ag);
                let _ = rt_oa.db.checkpoint_and_sync_db();
                rt_oa.bus.publish(crate::events::AppEvent::AgentStateChanged(aid.clone()));
                let inst = which_binary(&eff_bin).is_some();
                let b = tv_o.buffer();
                let mut end = b.end_iter();
                b.insert(
                    &mut end,
                    &format!(
                        "\nBound agent '{aid}' to {} (binary: '{}', installed on PATH: {}).\n",
                        prov.label(),
                        eff_bin,
                        inst
                    ),
                );
                toast_o(&format!(
                    "Bound '{aid}' to {} ({}){}.",
                    prov.label(),
                    eff_bin,
                    if inst { " ✓" } else { " — CLI not installed yet" }
                ));
            } else {
                toast_o("Select a target agent in 'Bind to Agent' above to bind this Other AI provider.");
            }
        });
    }
    // Run Custom / Other AI Login command in PTY terminal cleanly
    {
        let ob_ent = other_bin_entry.clone();
        let oa_ent = other_args_entry.clone();
        let tv_o = term_tv.clone();
        let pty_o = active_pty.clone();
        let in_e = stdin_entry.clone();
        let in_b = send_stdin_btn.clone();
        let url_s = detected_url.clone();
        let roll_s = rolling_pty_output.clone();
        let url_b = open_url_btn.clone();
        let toast_o = on_toast.clone();
        other_run_btn.connect_clicked(move |_| {
            let bin = ob_ent.text().trim().to_string();
            if bin.is_empty() {
                toast_o("Enter the CLI binary name first (e.g. `gemini` or `claude`).");
                return;
            }
            let Some(resolved) = which_binary(&bin) else {
                let msg = format!(
                    "BLOCKED: `{bin}` is not installed on PATH / ~/.local/bin. Install `{bin}` first, then retry."
                );
                tv_o.buffer().set_text(&format!("{msg}\n"));
                toast_o(&msg);
                return;
            };
            let mut argv = vec![resolved.to_string_lossy().into_owned()];
            for tok in oa_ent.text().split_whitespace() {
                argv.push(tok.to_string());
            }
            let env: std::collections::HashMap<String, String> = std::env::vars().collect();
            tv_o.buffer().set_text(&format!("Launching: {}\n\n", argv.join(" ")));
            *url_s.borrow_mut() = None;
            roll_s.borrow_mut().clear();
            url_b.set_sensitive(false);
            let (sess, rx) = match spawn_pty_command(&argv, &env) {
                Ok(p) => p,
                Err(e) => {
                    toast_o(&e);
                    return;
                }
            };
            *pty_o.borrow_mut() = Some(Rc::new(sess));
            in_e.set_sensitive(true);
            in_b.set_sensitive(true);
            let tv_c = tv_o.clone();
            let pty_c = pty_o.clone();
            let in_ec = in_e.clone();
            let in_bc = in_b.clone();
            let roll_c = roll_s.clone();
            let url_sc = url_s.clone();
            let url_bc = url_b.clone();
            gtk4::glib::spawn_future_local(async move {
                while let Ok(ev) = rx.recv().await {
                    match ev {
                        PtyEvent::Output(chunk) => {
                            let b = tv_c.buffer();
                            let mut end = b.end_iter();
                            b.insert(&mut end, &chunk);
                            let mut roll = roll_c.borrow_mut();
                            roll.push_str(&chunk);
                            if let Some(u) = extract_latest_https_url(&roll) {
                                *url_sc.borrow_mut() = Some(u);
                                url_bc.set_sensitive(true);
                            }
                        }
                        PtyEvent::Exited(code) => {
                            *pty_c.borrow_mut() = None;
                            in_ec.set_sensitive(false);
                            in_bc.set_sensitive(false);
                            let b = tv_c.buffer();
                            let mut end = b.end_iter();
                            b.insert(&mut end, &format!("\n[Process exited with code {code}]\n"));
                            break;
                        }
                    }
                }
            });
        });
    }
    {
        let rt_sa = runtime.clone();
        let ag_dd_sa = agent_dd.clone();
        let ag_ids_sa = agent_ids.clone();
        let prof_dd_sa = prof_dd.clone();
        let prof_ids_sa = prof_ids_rc.clone();
        let tv_sa = term_tv.clone();
        let toast_sa = on_toast.clone();
        share_acct_a_btn.connect_clicked(move |_| {
            if let Some(Some(aid)) = ag_ids_sa.get(ag_dd_sa.selected() as usize) {
                if let Err(e) = rt_sa.auth.bind_profile_to_agent("account-a", aid) {
                    toast_sa(&format!("Failed binding Account A: {e}"));
                    return;
                }
                let _ = rt_sa.db.checkpoint_and_sync_db();
                if let Some(pos) = prof_ids_sa
                    .borrow()
                    .iter()
                    .position(|id| id.as_deref() == Some("account-a"))
                {
                    prof_dd_sa.set_selected(pos as u32);
                }
                let b = tv_sa.buffer();
                let mut end = b.end_iter();
                b.insert(&mut end, &format!("\n✓ Bound '{aid}' to verified Account A (OS Keyring).\n"));
                toast_sa(&format!("Bound '{aid}' to verified Account A (LOGIN SUCCESS ✓)."));
            }
        });
    }
    {
        let sf_rc = sync_fields.clone();
        let toast_rc = on_toast.clone();
        recheck_gcloud_btn.connect_clicked(move |_| {
            sf_rc();
            if which_binary("gcloud").is_some() {
                toast_rc("Detected `gcloud` CLI! Click 'Run Isolated gcloud Login' now.");
            } else {
                toast_rc("`gcloud` still not found on PATH or /opt/google-cloud-cli/bin.");
            }
        });
    }

    // Open latest detected OAuth URL in browser
    let det_url_c = detected_url.clone();
    let win_url = win.clone();
    open_url_btn.connect_clicked(move |_| {
        if let Some(url) = det_url_c.borrow().clone() {
            gtk4::UriLauncher::new(&url).launch(Some(&win_url), gtk4::gio::Cancellable::NONE, |_| {});
        }
    });

    // Send input line to PTY
    let pty_in = active_pty.clone();
    let entry_in = stdin_entry.clone();
    let tv_in = term_tv.clone();
    let send_line = Rc::new(move || {
        let line = entry_in.text().to_string();
        if let Some(sess) = pty_in.borrow().as_ref() {
            sess.write_line(&line);
            let buf = tv_in.buffer();
            let mut end = buf.end_iter();
            buf.insert(&mut end, &format!("> {line}\n"));
            entry_in.set_text("");
        }
    });
    let sl1 = send_line.clone();
    send_stdin_btn.connect_clicked(move |_| sl1());
    stdin_entry.connect_activate(move |_| send_line());

    // Helper: run interactive PTY login with optional method ("browser" vs "device")
    let start_pty_login: Rc<dyn Fn(Option<&'static str>)> = {
        let psp_login = persist_selected_profile.clone();
        let rt_login = runtime.clone();
        let tv_login = term_tv.clone();
        let pty_slot = active_pty.clone();
        let url_slot = detected_url.clone();
        let roll_slot = rolling_pty_output.clone();
        let url_btn = open_url_btn.clone();
        let launch_btn = launch_login_btn.clone();
        let dev_btn = device_login_btn.clone();
        let in_ent = stdin_entry.clone();
        let in_btn = send_stdin_btn.clone();
        let ag_dd_l = agent_dd.clone();
        let ag_ids_l = agent_ids.clone();
        let toast_l = on_toast.clone();
        let ref_dd = refresh_prof_dropdown.clone();
        let force_chk_l = force_relogin_chk.clone();
        let update_ui_l = update_auth_status_ui.clone();

        Rc::new(move |method: Option<&'static str>| {
            if let Some(old) = pty_slot.borrow_mut().take() {
                old.terminate();
            }
            let pid = match psp_login() {
                Ok(id) => id,
                Err(e) => {
                    toast_l(&e);
                    return;
                }
            };
            if let Some(cur) = rt_login.db.get_auth_profile(&pid)
                && cur.verification_status.is_online()
                && !force_chk_l.is_active()
            {
                let b = tv_login.buffer();
                b.set_text(&format!(
                    "✓ LOGIN SUCCESS — '{}' is already authenticated. No re-login loop needed.\n",
                    cur.name
                ));
                update_ui_l(Some(&cur), cur.auth_mode);
                toast_l(&format!("'{}' is already logged in (LOGIN SUCCESS ✓).", cur.name));
                return;
            }
            let (argv, env) = match rt_login.auth.prepare_login_command_with_method(&pid, method) {
                Ok(cmd) => cmd,
                Err(e) => {
                    let buf = tv_login.buffer();
                    buf.set_text(&format!("{e}\n"));
                    toast_l(&e.to_string());
                    return;
                }
            };

            let buf = tv_login.buffer();
            buf.set_text(&format!("Launching: {}\n\n", argv.join(" ")));
            *url_slot.borrow_mut() = None;
            roll_slot.borrow_mut().clear();
            url_btn.set_sensitive(false);

            let (sess, rx) = match spawn_pty_command(&argv, &env) {
                Ok(pair) => pair,
                Err(e) => {
                    buf.set_text(&format!("PTY launch error: {e}\n"));
                    toast_l(&e);
                    return;
                }
            };

            *pty_slot.borrow_mut() = Some(Rc::new(sess));
            launch_btn.set_sensitive(false);
            dev_btn.set_sensitive(false);
            in_ent.set_sensitive(true);
            in_btn.set_sensitive(true);

            let tv_c = tv_login.clone();
            let url_s = url_slot.clone();
            let roll_c = roll_slot.clone();
            let url_b = url_btn.clone();
            let lb_c = launch_btn.clone();
            let db_c = dev_btn.clone();
            let in_e = in_ent.clone();
            let in_b = in_btn.clone();
            let pty_c = pty_slot.clone();
            let rt_v = rt_login.clone();
            let pid_v = pid.clone();
            let target_ag = ag_ids_l
                .get(ag_dd_l.selected() as usize)
                .and_then(|o| o.clone());
            let tc = toast_l.clone();
            let ref_c = ref_dd.clone();
            let force_chk_e = force_chk_l.clone();
            let update_ui_e = update_ui_l.clone();

            gtk4::glib::spawn_future_local(async move {
                while let Ok(ev) = rx.recv().await {
                    match ev {
                        PtyEvent::Output(chunk) => {
                            let b = tv_c.buffer();
                            let mut end = b.end_iter();
                            b.insert(&mut end, &chunk);
                            let mut end2 = b.end_iter();
                            tv_c.scroll_to_iter(&mut end2, 0.0, false, 0.0, 1.0);

                            let mut roll = roll_c.borrow_mut();
                            roll.push_str(&chunk);
                            if roll.len() > 16_384 {
                                let keep = roll.len() - 8192;
                                roll.drain(..keep);
                            }
                            if let Some(u) = extract_latest_https_url(&roll) {
                                *url_s.borrow_mut() = Some(u);
                                url_b.set_sensitive(true);
                            }
                        }
                        PtyEvent::Exited(code) => {
                            let b = tv_c.buffer();
                            let mut end = b.end_iter();
                            b.insert(
                                &mut end,
                                &format!("\n[CLI login exited with code {code}]\nVerifying account...\n"),
                            );
                            *pty_c.borrow_mut() = None;
                            lb_c.set_sensitive(true);
                            db_c.set_sensitive(true);
                            in_e.set_sensitive(false);
                            in_b.set_sensitive(false);
                            url_b.set_sensitive(false);

                            let (vtx, vrx) = async_channel::bounded::<String>(1);
                            let rt_i = rt_v.clone();
                            let pid_i = pid_v.clone();
                            let ag_i = target_ag.clone();
                            rt_v.tokio_rt.spawn(async move {
                                let msg = match rt_i.verify_profile_and_models(&pid_i).await {
                                    Ok(p) => {
                                        if p.verification_status.is_online()
                                            && let Some(ref aid) = ag_i
                                        {
                                            let _ = rt_i.auth.bind_profile_to_agent(&p.profile_id, aid);
                                            let _ = rt_i.db.checkpoint_and_sync_db();
                                            format!(
                                                "LOGIN SUCCESS ✓ — Verified '{}' ({}) and bound to '{}'.",
                                                p.name,
                                                p.verification_status.label(),
                                                aid
                                            )
                                        } else {
                                            format!("{}: {}", p.name, p.verification_status.label())
                                        }
                                    }
                                    Err(e) => format!("Verification error: {e}"),
                                };
                                let _ = vtx.send(msg).await;
                            });
                            if let Ok(msg) = vrx.recv().await {
                                ref_c(Some(&pid_v));
                                force_chk_e.set_active(false);
                                if let Some(prof) = rt_v.db.get_auth_profile(&pid_v) {
                                    update_ui_e(Some(&prof), prof.auth_mode);
                                }
                                let mut end2 = b.end_iter();
                                b.insert(&mut end2, &format!("{msg}\n"));
                                tc(&msg);
                            }
                            break;
                        }
                    }
                }
            });
        })
    };

    let s1 = start_pty_login.clone();
    launch_login_btn.connect_clicked(move |_| s1(None));
    device_login_btn.connect_clicked(move |_| start_pty_login(Some("device")));

    // Codex API key stdin login handler
    {
        let psp = persist_selected_profile.clone();
        let rt_k = runtime.clone();
        let ake = apikey_entry.clone();
        let tv_k = term_tv.clone();
        let tc = on_toast.clone();
        let ag_dd_k = agent_dd.clone();
        let ag_ids_k = agent_ids.clone();
        let ref_k = refresh_prof_dropdown.clone();
        let force_k2 = force_relogin_chk.clone();
        let upd_k2 = update_auth_status_ui.clone();
        apikey_btn.connect_clicked(move |btn| {
            let api_key = ake.text().to_string();
            ake.set_text(""); // immediately scrub UI entry buffer
            let pid = match psp() {
                Ok(id) => id,
                Err(e) => {
                    tc(&e);
                    return;
                }
            };
            let target_ag = ag_ids_k
                .get(ag_dd_k.selected() as usize)
                .and_then(|o| o.clone());
            btn.set_sensitive(false);
            let (tx, rx) = async_channel::bounded::<(String, String)>(1);
            let rt_i = rt_k.clone();
            let pid_i = pid.clone();
            rt_k.tokio_rt.spawn(async move {
                let res = match rt_i.auth.login_codex_with_api_key(&pid_i, &api_key).await {
                    Ok((ok, msg, p)) => {
                        let final_msg = if ok && let Some(ref aid) = target_ag {
                            let _ = rt_i.auth.bind_profile_to_agent(&p.profile_id, aid);
                            let _ = rt_i.db.checkpoint_and_sync_db();
                            format!("{msg} Bound to '{aid}'.")
                        } else {
                            msg
                        };
                        (p.verification_status.label().to_string(), final_msg)
                    }
                    Err(e) => ("AUTH ERROR".into(), format!("API key login failed: {e}")),
                };
                let _ = tx.send(res).await;
            });
            let bc = btn.clone();
            let tvc = tv_k.clone();
            let tcc = tc.clone();
            let refc = ref_k.clone();
            let rt_k3 = rt_k.clone();
            let force_k3 = force_k2.clone();
            let upd_k3 = upd_k2.clone();
            let pid_r = pid;
            gtk4::glib::spawn_future_local(async move {
                if let Ok((_, msg)) = rx.recv().await {
                    bc.set_sensitive(true);
                    force_k3.set_active(false);
                    if let Some(prof) = rt_k3.db.get_auth_profile(&pid_r) {
                        upd_k3(Some(&prof), prof.auth_mode);
                    }
                    refc(Some(&pid_r));
                    let b = tvc.buffer();
                    let mut end = b.end_iter();
                    b.insert(&mut end, &format!("\n{msg}\n"));
                    tcc(&msg);
                }
            });
        });
    }

    // Verify All Accounts button
    {
        let rt_va = runtime.clone();
        let tv_va = term_tv.clone();
        let ref_va = refresh_prof_dropdown.clone();
        let prof_dd_va = prof_dd.clone();
        let prof_ids_va = prof_ids_rc.clone();
        let upd_va = update_auth_status_ui.clone();
        let force_va = force_relogin_chk.clone();
        let tc_va = on_toast.clone();
        verify_all_btn.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let cur_pid = prof_ids_va
                .borrow()
                .get(prof_dd_va.selected() as usize)
                .and_then(|o| o.clone());
            let (tx, rx) = async_channel::bounded::<Vec<AuthProfile>>(1);
            let rt_i = rt_va.clone();
            rt_va.tokio_rt.spawn(async move {
                let res = rt_i.verify_all_and_models().await;
                let _ = tx.send(res).await;
            });
            let bc = btn.clone();
            let tvc = tv_va.clone();
            let refc = ref_va.clone();
            let upd_va2 = upd_va.clone();
            let force_va2 = force_va.clone();
            let tcc = tc_va.clone();
            gtk4::glib::spawn_future_local(async move {
                if let Ok(results) = rx.recv().await {
                    bc.set_sensitive(true);
                    refc(cur_pid.as_deref());
                    force_va2.set_active(false);
                    if let Some(ref pid) = cur_pid
                        && let Some(p) = results.iter().find(|r| &r.profile_id == pid)
                    {
                        upd_va2(Some(p), p.auth_mode);
                    }
                    let online = results.iter().filter(|p| p.verification_status.is_online()).count();
                    let summary: Vec<String> = results
                        .iter()
                        .map(|p| {
                            format!(
                                "• {} [{}]: {} {}",
                                p.name,
                                p.auth_mode.label(),
                                p.verification_status.login_done_label(),
                                if p.last_error.is_empty() { String::new() } else { format!("— {}", p.last_error) }
                            )
                        })
                        .collect();
                    let b = tvc.buffer();
                    let mut end = b.end_iter();
                    b.insert(
                        &mut end,
                        &format!("\n=== Verified All Accounts ({online}/{} LOGIN SUCCESS ✓) ===\n{}\n", results.len(), summary.join("\n")),
                    );
                    tcc(&format!("LOGIN SUCCESS ✓: {online}/{} accounts online.", results.len()));
                }
            });
        });
    }

    // Direct Verify & Bind button
    let psp_bind = persist_selected_profile.clone();
    let rt_bind = runtime.clone();
    let ag_dd_b = agent_dd;
    let ag_ids_b = agent_ids;
    let tv_bind = term_tv;
    let toast_b = on_toast.clone();
    let ref_b = refresh_prof_dropdown.clone();
    verify_bind_btn.connect_clicked(move |btn| {
        let pid = match psp_bind() {
            Ok(id) => id,
            Err(e) => {
                toast_b(&e);
                return;
            }
        };
        let target_ag = ag_ids_b
            .get(ag_dd_b.selected() as usize)
            .and_then(|o| o.clone());
        btn.set_sensitive(false);
        let (tx, rx) = async_channel::bounded::<(String, String)>(1);
        let rt_i = rt_bind.clone();
        let pid_i = pid.clone();
        rt_bind.tokio_rt.spawn(async move {
            let res = match rt_i.verify_profile_and_models(&pid_i).await {
                Ok(p) => {
                    if let Some(ref aid) = target_ag {
                        if let Err(e) = rt_i.auth.bind_profile_to_agent(&p.profile_id, aid) {
                            (
                                p.verification_status.label().to_string(),
                                format!("Verify ok, bind failed: {e}"),
                            )
                        } else if p.verification_status.is_online() {
                            let _ = rt_i.db.checkpoint_and_sync_db();
                            (
                                p.verification_status.label().to_string(),
                                format!(
                                    "LOGIN SUCCESS ✓ — Verified '{}' ({}) and bound to '{}'.",
                                    p.name,
                                    p.verification_status.label(),
                                    aid
                                ),
                            )
                        } else {
                            (
                                p.verification_status.label().to_string(),
                                format!(
                                    "Bound '{}' to '{}' (status: {} — {}).",
                                    p.name,
                                    aid,
                                    p.verification_status.label(),
                                    p.last_error
                                ),
                            )
                        }
                    } else {
                        (
                            p.verification_status.label().to_string(),
                            format!("{}: {}", p.name, p.verification_status.label()),
                        )
                    }
                }
                Err(e) => ("AUTH ERROR".into(), format!("Verify error: {e}")),
            };
            let _ = tx.send(res).await;
        });

        let bc = btn.clone();
        let tv_c = tv_bind.clone();
        let tc = toast_b.clone();
        let ref_c = ref_b.clone();
        let rt_ui = rt_bind.clone();
        let force_b2 = force_relogin_chk.clone();
        let upd_b2 = update_auth_status_ui.clone();
        let pid_r = pid;
        gtk4::glib::spawn_future_local(async move {
            if let Ok((_, msg)) = rx.recv().await {
                bc.set_sensitive(true);
                force_b2.set_active(false);
                if let Some(prof) = rt_ui.db.get_auth_profile(&pid_r) {
                    upd_b2(Some(&prof), prof.auth_mode);
                }
                ref_c(Some(&pid_r));
                let b = tv_c.buffer();
                let mut end = b.end_iter();
                b.insert(&mut end, &format!("\n{msg}\n"));
                tc(&msg);
            }
        });
    });

    {
        let psp_sv = persist_selected_profile.clone();
        let toast_sv = on_toast.clone();
        let sf_sv = sync_fields.clone();
        save_acct_btn.connect_clicked(move |_| match psp_sv() {
            Ok(pid) => {
                sf_sv();
                toast_sv(&format!("Saved & updated account '{pid}' in SQLite DB."));
            }
            Err(e) => toast_sv(&e),
        });
    }
    {
        let rt_del = runtime.clone();
        let prof_dd_del = prof_dd.clone();
        let prof_ids_del = prof_ids_rc.clone();
        let ref_del = refresh_prof_dropdown.clone();
        let sf_del = sync_fields.clone();
        let toast_del = on_toast.clone();
        del_acct_btn.connect_clicked(move |_| {
            let sel = prof_dd_del.selected() as usize;
            let Some(Some(pid)) = prof_ids_del.borrow().get(sel).cloned() else {
                return;
            };
            match rt_del.db.delete_auth_profile(&pid) {
                Ok(true) => {
                    let _ = rt_del.db.checkpoint_and_sync_db();
                    rt_del
                        .bus
                        .publish(crate::events::AppEvent::AuthProfileUpdated(pid.clone()));
                    ref_del(Some("account-a"));
                    sf_del();
                    toast_del(&format!("Deleted custom account '{pid}'."));
                }
                Ok(false) => toast_del("Account not found."),
                Err(e) => toast_del(&format!("Delete blocked: {e}")),
            }
        });
    }

    // Cleanly terminate PTY child on close
    let pty_close = active_pty.clone();
    let win_c = win.clone();
    close_btn.connect_clicked(move |_| {
        if let Some(sess) = pty_close.borrow_mut().take() {
            sess.terminate();
        }
        win_c.close();
    });
    win.connect_close_request(move |_| {
        if let Some(sess) = active_pty.borrow_mut().take() {
            sess.terminate();
        }
        gtk4::glib::Propagation::Proceed
    });

    win.present();
}
