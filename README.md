<p align="center">
  <img src="assets/icons/io.neoa2a.Desktop.svg" width="84" alt="Neo A2A Desktop Icon" />
</p>

# Neo A2A Desktop

Cross-platform **Rust + GTK4 + Libadwaita** desktop orchestrator for **Linux, macOS, and Windows** that coordinates AI engineering agents (`Architect`, `Developer`, `Tester / QA`, `Reviewer`, plus configurable **Agents 5+** running **Codex**, **OpenCode**, **Gemini**, **Claude**, **Agy**, or **Custom** CLIs) inside a unified studio workspace with a live 2D pixel-art isometric office.

---

## Visual Overview

### Unified Dashboard & Isometric AI Agent Office
![Neo A2A Desktop Unified Office Dashboard](docs/images/office-dashboard.png)

### 2D Isometric Studio (Agents 1–4 + Agents 5+ Expansion Wing & A2A Beams)
![Neo A2A Desktop Isometric Studio](docs/images/isometric-office-studio.png)

### Core Workspace Views

| Agents Management | Team Overview |
| --- | --- |
| ![Agents Page](docs/images/agents.png) | ![Overview Page](docs/images/overview.png) |

| Tasks & Approval Gates | Shared Data Vault |
| --- | --- |
| ![Tasks and Approval Gates](docs/images/tasks-gates.png) | ![Shared Data Vault](docs/images/shared-data.png) |

| Live Logs | System Monitor |
| --- | --- |
| ![Live Logs](docs/images/logs.png) | ![System Monitor](docs/images/system-monitor.png) |

| Command Palette (`Ctrl+K`) | Settings & Safety Policy |
| --- | --- |
| ![Command Palette](docs/images/command-palette.png) | ![Settings Page](docs/images/settings.png) |

---

## Architecture Overview

- **UI Stack**: Native Rust `gtk4` (`0.11`) + `libadwaita` (`0.9`) single-window workspace (`src/ui/`) with Cairo 2D pixel-art isometric studio rendering, smooth camera zone presets, resizable inspector drawer, inline Task Composer (`Ctrl+Enter`), keyboard-first Command Palette (`Ctrl+K`), floating Toast notifications (`ToastHost`), collapsible prompt viewers, and bounded log/shared-data views.
- **Cross-Platform Runtime**: `src/platform.rs` handles `PATH`/`PATHEXT` binary lookup (Homebrew `/opt/homebrew/bin`, Windows `.cmd`/`.bat` resolution), process-tree supervision (`SIGSTOP`/`SIGCONT`/`SIGTERM`/`SIGKILL` on Unix; `taskkill` on Windows), OS credential stores (`secret-tool`, macOS Keychain, Windows DPAPI), and interactive terminal login helpers.
- **Async Orchestration**: Multi-threaded `tokio` runtime bridged to GTK main loop via `async-channel`, managing an 8-stage workflow (`Plan -> Assign -> Implement -> Test -> Review -> Fix -> Retest -> Report`) with structured A2A handoff packets and human approval gates.
- **Multi-Provider CLI Support**: Official flag mapping and NDJSON/JSON event stream parsing (`src/cli_adapter.rs`, `src/agent_runner.rs`) for `agy`, `codex`, `opencode`, `gemini`, `claude`, and custom binaries, including structured JSON `429` / quota error detection.
- **Persistence & Security**: WAL-enabled SQLite (`rusqlite`) for tasks, DAG dependencies, approval gates, A2A packets, XP/achievements, and audit events. Zero API keys, tokens, or credentials are stored in SQLite; logs and shared-file previews are scrubbed through `src/redaction.rs`.
- **Safety & Git Isolation**: Inspects `git status` before modifying work, runs modifying agents in isolated per-agent Git worktrees outside the source repo, checks for 3-way conflicts before applying patches, and never auto-commits or deletes files without explicit human approval.

---

## Platform Prerequisites (Linux · macOS · Windows)

### Linux (Arch Linux / Ubuntu / Fedora)
```bash
# Arch Linux:
sudo pacman -S --needed rust cargo gtk4 libadwaita sqlite git libsecret pkgconf
# Ubuntu / Debian:
sudo apt install rustc cargo libgtk-4-dev libadwaita-1-dev libsqlite3-dev git libsecret-tools pkg-config
```

### macOS (Apple Silicon / Intel)
```bash
brew install rust gtk4 libadwaita sqlite git pkg-config
```

### Windows (10 / 11 — MSYS2 UCRT64 or MSVC + GTK4/Libadwaita)
```powershell
# In MSYS2 UCRT64 (recommended native Windows build environment):
pacman -S --needed mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-gtk4 mingw-w64-ucrt-x86_64-libadwaita mingw-w64-ucrt-x86_64-sqlite3 mingw-w64-ucrt-x86_64-pkgconf git
```

---

## Build, Test, and Launch

```bash
# Linux & macOS:
cargo clippy --all-targets -- -W clippy::all -D warnings
cargo test --no-fail-fast
./scripts/build.sh
./scripts/launch.sh --project /path/to/your/git/repo
./scripts/install-desktop.sh   # Installs ~/.local/share/applications desktop entry on Linux or ~/Applications bundle on macOS
```

```powershell
# Windows (PowerShell):
cargo test --no-fail-fast
.\scripts\build.ps1
.\scripts\launch.ps1 --project C:\path\to\your\git\repo
.\scripts\install-windows.ps1  # Installs to %LOCALAPPDATA%\NeoA2ADesktop + Start Menu shortcut
```

---

## Project Structure

```text
.
├── Cargo.toml
├── Cargo.lock
├── assets/
│   ├── desktop/io.neoa2a.Desktop.desktop
│   ├── icons/io.neoa2a.Desktop.svg
│   └── macos/Info.plist
├── config/
│   └── neo-a2a.example.json
├── docs/
│   ├── TROUBLESHOOTING.md
│   └── images/
│       ├── agents.png
│       ├── isometric-office-studio.png
│       ├── logs.png
│       ├── office-dashboard.png
│       ├── overview.png
│       ├── settings.png
│       ├── shared-data.png
│       ├── system-monitor.png
│       └── tasks-gates.png
├── scripts/
│   ├── build.ps1
│   ├── build.sh
│   ├── install-desktop.sh
│   ├── install-windows.ps1
│   ├── launch.ps1
│   └── launch.sh
├── src/
│   ├── agent_runner.rs
│   ├── auth.rs
│   ├── cli_adapter.rs
│   ├── db.rs
│   ├── events.rs
│   ├── game_state.rs
│   ├── git_workspace.rs
│   ├── lib.rs
│   ├── main.rs
│   ├── models.rs
│   ├── orchestrator.rs
│   ├── platform.rs
│   ├── redaction.rs
│   ├── runtime.rs
│   ├── shared_data.rs
│   ├── system_metrics.rs
│   └── ui/
│       ├── agent_cards.rs
│       ├── agent_task_dialogs.rs
│       ├── composer.rs
│       ├── crud_info_dialogs.rs
│       ├── game_dialogs.rs
│       ├── login_dialog.rs
│       ├── mod.rs
│       ├── monitor_page.rs
│       ├── office_page.rs
│       ├── office_renderer.rs
│       ├── office_sim.rs
│       ├── pages_primary.rs
│       ├── pages_secondary.rs
│       ├── pixel_sprites.rs
│       ├── project_invite_dialogs.rs
│       ├── prompt_viewer.rs
│       ├── shared_data_page.rs
│       ├── style.css
│       ├── task_composer.rs
│       ├── topbar.rs
│       ├── widgets.rs
│       └── window.rs
└── tests/
    ├── core_tests.rs
    ├── game_and_office_tests.rs
    ├── orchestrator_tests.rs
    ├── runner_tests.rs
    ├── ui_and_cli_tests.rs
    └── fixtures/
        ├── mock_agy.cmd
        └── mock_agy.sh
```

---

## Multi-Account Authentication Limitations & Policy

> **BLOCKED: Multi-account isolation not verified.** `agy` (`v1.5.24`) exposes no `--profile` or `--account` flag for independent consumer sessions, and overriding `HOME` does not guarantee isolated OS keyring sessions.

1. **Antigravity (`agy`)**: `Account A` uses the host OS Secret Service keyring (`agy acp --login`, reported as `SHARED KEYRING` when verified via `agy usage --json`). `Accounts B–D` are strictly experimental `AGY_ADC_AUTH=true` / `CLOUDSDK_CONFIG` Application Default Credentials slots.
2. **OpenAI Codex (`codex`) & OpenCode (`opencode`)**: Isolated via per-profile `CODEX_HOME` and isolated `HOME` (`opencode --standalone auth list/login`), respectively.
3. **Rate-Limit Compliance**: On `429` / quota exhaustion (`RESOURCE_EXHAUSTED`, `FreeUsageLimitError`, etc.), Neo A2A Desktop pauses bound agents (`PausedRateLimit`), preserves queued tasks as `Ready`, and **never** automatically rotates or switches accounts.
