# Neo A2A Desktop — Troubleshooting Guide

## 1. Authentication & Multi-Account Issues

### `secret keyring is locked` or `failed to retrieve token`
- **Cause**: The GNOME Keyring / KWallet daemon is locked or `DBUS_SESSION_BUS_ADDRESS` is missing in headless/SSH sessions.
- **Fix**:
  1. Ensure your desktop keyring daemon is running and unlocked (`gnome-keyring-daemon`).
  2. Verify `secret-tool` can access the D-Bus Secret Service (`secret-tool search application io.neoa2a.Desktop`).
  3. Test CLI auth directly with `agy usage --json`.

### Accounts B–D show `UNVERIFIED` or `BLOCKED: gcloud CLI is not installed`
- **Cause**: `agy` v1.5.22 only supports one consumer OAuth session in the OS keyring (`Account A`). Separate isolated accounts (`B`, `C`, `D`) require Google Cloud Application Default Credentials (`AGY_ADC_AUTH=true`).
- **Fix**:
  - Either install `google-cloud-cli` (`gcloud`) so Neo A2A's **Connect Account** button can run `gcloud auth application-default login` inside an isolated `CLOUDSDK_CONFIG` directory per slot, **or**
  - Point the account's **ADC JSON Path** field to an existing external Application Default Credentials JSON file, then click **Verify & Quota**.

### Rate Limit / Quota Exhausted (`QUOTA PAUSED`)
- **Behavior**: Agents bound to the rate-limited profile are automatically paused (`PausedRateLimit`), active tasks are returned cleanly to `ready` without burning retries, and Neo A2A **refuses to switch accounts automatically**.
- **Fix**: Wait for the quota reset timestamp shown in the Accounts page, click **Verify & Quota**, and then click **Resume** on the paused agents.

---

## 2. Git Workspace & Worktree Issues

### "Isolated Git worktrees require a Git repository with at least one commit"
- **Cause**: The selected folder is not a Git repository or has an unborn `HEAD` (zero commits).
- **Fix**: Initialize Git and create an initial commit (`git init && git add ... && git commit -m "init"`), or run read-only `plan` agents directly without worktree isolation.

### Conflict Error when Approving `apply_worktree` Gate
- **Cause**: Files changed inside the isolated agent worktree also changed in your main checkout, creating a conflict.
- **Behavior**: Neo A2A refuses to overwrite your edits and prints the exact conflicting filenames.
- **Fix**: Inspect both versions (`Project` page -> `Check Conflicts`), resolve or commit/stash your local edits cleanly, and re-approve or manually inspect the worktree path.

---

## 3. Cross-Platform Display, CLI & Build Notes

### Linux / SSH Session
- Check `echo "$WAYLAND_DISPLAY $DISPLAY"`. Launch inside an active Wayland/X11 desktop session or via `dbus-run-session`.

### macOS
- Ensure `gtk4`, `libadwaita`, and `pkg-config` are installed via Homebrew (`brew install gtk4 libadwaita sqlite git pkg-config`).
- Keychain credentials use `/usr/bin/security`; Finder launches automatically augment `PATH` with `/opt/homebrew/bin` and `/usr/local/bin`.

### Windows
- npm-installed CLIs (`codex.cmd`, `opencode.cmd`, `claude.cmd`, `gcloud.cmd`) are automatically resolved via `PATHEXT`, `%APPDATA%\npm`, and `%LOCALAPPDATA%\Programs`.
- Ensure GTK4 & Libadwaita runtime DLLs (from MSYS2 UCRT64 or `gvsbuild`) are on `PATH`.

### CLI Binary Not Found
- Ensure `agy`, `codex`, or `opencode` is on `$PATH` (or configure the exact path per agent / in **Settings -> CLI Binary**).
