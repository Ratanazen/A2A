# Neo A2A Desktop

Cross-platform **Rust + GTK4 + Libadwaita** desktop orchestrator for **Linux, macOS, and Windows** that coordinates Agents 1–4 (`Architect`, `Developer`, `Tester / QA`, `Reviewer`) plus scalable custom **Agents 5+** (`Codex`, `OpenCode`, `Gemini`, `Claude`, `Agy`, `Custom`) collaborating on software projects inside a 2D pixel-art isometric studio.

## Architecture Overview

- **UI Stack**: Native Rust `gtk4` (`0.11`) + `libadwaita` (`0.9`) dark interface with Cairo custom vector/pixel-art rendering (dynamic isometric expansion wing for Agents 5..N, `ProgressRing`, and infinity emblem).
- **Cross-Platform Runtime**: Shared `platform` abstraction handling `PATH`/`PATHEXT` binary discovery (Homebrew `/opt/homebrew/bin`, npm `.cmd`/`.bat` wrapping with `CREATE_NO_WINDOW`, Linux `.local/bin`), process tree lifecycle (`SIGSTOP`/`SIGCONT`/`SIGTERM`/`SIGKILL` on Unix; `taskkill` on Windows), native OS credential vaults (`secret-tool` on Linux, Keychain `security` on macOS, DPAPI on Windows), and isolated interactive terminal logins (`openpty` on Unix; piped console on Windows).
- **Async Runtime**: Multi-threaded `tokio` runtime communicating with GTK main loop via `async-channel` and `glib::spawn_future_local`.
- **Persistence**: WAL-enabled SQLite (`rusqlite`) storing tasks, DAG dependencies, workflow runs, structured A2A handoff messages, approval gates, and audit events. Zero secrets or tokens are permitted in SQLite.
- **Safety & Git Isolation**: Always inspects `git status` before work; isolates modifying agents into per-agent Git worktrees outside the source checkout (`~/.local/share/neo-a2a-desktop/worktrees` on Linux, `~/Library/Application Support/neo-a2a-desktop/worktrees` on macOS, `%LOCALAPPDATA%\neo-a2a-desktop\worktrees` on Windows); checks 3-way conflicts before applying patches; requires explicit human approval gates before workspace modification.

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

## Project Structure

```text
.
├── Cargo.toml
├── assets/
│   ├── desktop/io.neoa2a.Desktop.desktop
│   └── icons/io.neoa2a.Desktop.svg
├── config/
│   └── neo-a2a.example.json
├── docs/
│   └── TROUBLESHOOTING.md
├── scripts/
│   ├── build.sh
│   ├── install-desktop.sh
│   └── launch.sh
├── src/
│   ├── agent_runner.rs     # Supervised process-group runners (start/stop/pause/resume/timeout)
│   ├── auth.rs             # Account A (OS Keyring) + Accounts B-D (ADC) + quota pause policy
│   ├── cli_adapter.rs      # Official `agy` CLI flags & stream-json NDJSON parser
│   ├── db.rs               # WAL SQLite persistence + DAG cycle detection + restart recovery
│   ├── events.rs           # Redacted thread-safe EventBus
│   ├── git_workspace.rs    # Non-destructive Git status, isolated worktrees, conflict checks
│   ├── lib.rs
│   ├── main.rs             # CLI arg parsing (--project, --data-dir, --version) & GTK entry
│   ├── models.rs           # Domain enums & structs
│   ├── orchestrator.rs     # 8-stage A2A workflow (Plan -> Assign -> Implement -> Test -> Review -> Fix -> Retest -> Report)
│   ├── redaction.rs        # Secret/cookie/API-key scrubber + DB storage assertion guard
│   ├── runtime.rs          # AppRuntime wiring Tokio, SQLite, Metrics, Orchestrator
│   ├── shared_data.rs      # Project-scoped, redacted shared-data vault backend
│   ├── system_metrics.rs   # Real CPU / Memory / Disk / Agent RSS via sysinfo
│   └── ui/
│       ├── agent_cards.rs     # Compact Open / Run / Stop / More agent cards
│       ├── composer.rs     # Prompt for All Agents Composer modal
│       ├── mod.rs
│       ├── pages_primary.rs   # Dashboard, Agents, Accounts
│       ├── pages_secondary.rs # Tasks, Projects, Logs, Settings, About
│       ├── prompt_viewer.rs   # Collapsed prompt summary + expand/copy/edit
│       ├── shared_data_page.rs # Shared Data page, files dialog, dashboard strip
│       ├── style.css
│       ├── task_composer.rs   # Inline Run Task / Add to Queue composer
│       ├── topbar.rs          # Project selector + bounded global search
│       ├── widgets.rs      # Cairo infinity emblem & circular progress rings
│       └── window.rs       # Sidebar navigation, top header, bottom status bar, event loop
└── tests/
    ├── core_tests.rs
    ├── orchestrator_tests.rs
    ├── runner_tests.rs
    ├── ui_and_cli_tests.rs
    └── fixtures/mock_agy.sh
```

## Build, Test, and Launch (All Platforms)

```bash
# Linux & macOS:
cargo test
./scripts/build.sh
./scripts/launch.sh --project /path/to/your/git/repo
./scripts/install-desktop.sh   # Installs .desktop entry on Linux or ~/Applications bundle on macOS
```

```powershell
# Windows (PowerShell):
cargo test
.\scripts\build.ps1
.\scripts\launch.ps1 --project C:\path\to\your\git\repo
.\scripts\install-windows.ps1  # Installs to %LOCALAPPDATA%\NeoA2ADesktop + Start Menu shortcut
```

## Multi-Account Authentication Truth & Limitations (`agy` v1.5.24)

> **BLOCKED: Multi-account isolation not verified.** The installed `agy` exposes no verified `--profile`/`--account` consumer-session flag. Account A uses the shared OS keyring; Accounts B–D are experimental ADC/`CLOUDSDK_CONFIG` slots, not proven isolated consumer accounts. The Accounts page states this inline and never presents those slots as independent Gmail logins.

1. **OS Keyring Login (`Account A`)**: `agy` v1.5.24 has **no `--account` or `--profile` flag** for consumer Gmail OAuth sessions. Standard interactive login (`agy acp --login`) stores one active session per desktop user inside the Linux Secret Service keyring. `Account A` therefore reports `SHARED KEYRING` when verified via `agy usage --json`.
2. **Isolated Gmail / GCP ADC Profiles (`Accounts B, C, D`)**: Official isolated authentication uses `AGY_ADC_AUTH=true` paired with per-profile `CLOUDSDK_CONFIG` directories (via `gcloud auth application-default login`) or separate external `GOOGLE_APPLICATION_CREDENTIALS` JSON paths. Profiles stay `UNVERIFIED` until `agy usage --json` succeeds experimentally.
3. **No Quota Evasion**: When any account hits `429` / `RESOURCE_EXHAUSTED`, Neo A2A Desktop pauses affected agents, preserves queued tasks, and **never** automatically rotates or switches accounts.
