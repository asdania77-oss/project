# Proposal: Migrating `.userdata` to `%LOCALAPPDATA%`

This proposal predates the TikTok Rust Lite rebrand. The legacy names and paths below are retained to document existing installations and upgrade compatibility.

## 1. Current State (Measured in Codebase)

Right now, runtime user data lives under `<project_root>/.userdata` unless overridden by `TTL_USERDATA_DIR`:

| Deployment Mode | `project_root` | Current `.userdata` Location |
|---|---|---|
| Installed via `TikTok-LIVE-Studio-Lite-Setup.exe` | `%LOCALAPPDATA%\Programs\TikTok LIVE Studio Lite` | `%LOCALAPPDATA%\Programs\TikTok LIVE Studio Lite\.userdata` |
| Development (`cargo run`) | Repository root (`<repo>`) | `<repo>\.userdata` (gitignored, risky if zipped or shared) |

What lives inside `.userdata`:
- Chromium/Electron `defaultSession` (`Local State`, `Network/Cookies`, `Local Storage`, `Session Storage`, `Preferences`) holding TikTok login credentials protected by Windows DPAPI (`os_crypt`).
- Isolated Browser Source partition (`Partitions/browser-sources/`) holding overlay state/cookies (e.g., SociaBuzz / Saweria).
- `obs_studio_profile.json` (scenes, sources, audio mixer, hotkeys, custom alert assets).
- `generated/` (rendered Text/Color/Alert PNGs) and `browser_frames/` (offscreen PNG frames + redacted `_debug.log`).

### Changes Already Applied in Phase 1 (Safe, Non-Breaking)
1. Unified all `.userdata` path lookups (`bridge_client.rs`, `app/state.rs`, `app/login.rs`) onto one helper: `studio_core::session_import::resolve_userdata_dir(project_root)`.
2. Hardened `auth.logout` (`bridge/app/rpc/auth.js`) to stop `liveIm`, remove cookies, and call `clearStorageData` / `clearAuthCache` / `clearCache` / `flushStore` on `session.defaultSession` without touching `persist:browser-sources`.

## 2. Why Moving `.userdata` Automatically Mid-Flight Is Risky

Moving `.userdata` silently without coordinated installer + app changes carries four real risks:

1. **DPAPI Key Continuity (`Local State` + `Network/Cookies`)**: Electron encrypts Chromium cookies using an AES-256-GCM key stored in `Local State` (`os_crypt.encrypted_key`), wrapped with the current Windows user's DPAPI key. A partial copy or mismatch between `Local State` and `Network/Cookies` silently invalidates existing logins.
2. **Uninstaller Desync (`crates/studio-installer/src/main.rs`)**: The uninstaller checkbox *"Also remove saved TikTok login & OBS profile (.userdata)"* currently removes `target_dir.join(".userdata")` only. Moving user data outside `target_dir` without updating `studio-installer` would leave orphaned cookies behind after uninstall.
3. **File Locks from Running Bridge/Electron**: If a stale headless `TikTok LIVE Studio.exe` process still holds SQLite WAL handles (`Network/Cookies-journal`, `LOCK`), moving directories fails partway and can split profile vs. cookie state.
4. **Profile Relative/Generated Paths**: While Browser Source `_latest.png` paths are already computed at runtime from `userdata_dir()`, generated assets and existing user backup workflows expect a single atomic directory.

## 3. Proposed Target Layout & Safe Migration Plan

### Target Default Location
- **Installed Windows build** (when `TTL_USERDATA_DIR` is unset and not running from a Cargo dev workspace):
  `%LOCALAPPDATA%\TikTok LIVE Studio Lite\userdata`
- **Dev / Portable override**:
  Honor `TTL_USERDATA_DIR` first; in dev workspaces (detected via `Cargo.toml` next to `project_root`) or when a `.portable` marker exists next to the executable, continue using `<project_root>/.userdata`.

### Safe Atomic Migration Sequence (Single-Run)
1. **Precondition**: Execute inside `studio-app` startup *before* spawning `BridgeClient` and *after* `cleanup_stale_staged_runtime_processes(project_root)` confirms no bridge process holds locks.
2. **Detection**: Run migration only when:
   - `legacy = project_root.join(".userdata")` exists,
   - `target = %LOCALAPPDATA%\TikTok LIVE Studio Lite\userdata` does **not** yet contain `.migrated_v1`, and
   - `TTL_USERDATA_DIR` is not explicitly overridden.
3. **Copy-Then-Verify (Never Destructive Rename Across Volumes)**:
   - Copy `legacy` into `target_staging` (`%LOCALAPPDATA%\TikTok LIVE Studio Lite\userdata.migrating`).
   - Verify critical files copied cleanly (if present in `legacy`, verify exact byte size for `obs_studio_profile.json`, `Local State`, and `Network/Cookies`).
   - Atomically rename `target_staging` -> `target`, write `.migrated_v1` marker recording source path & timestamp.
   - Rename `legacy` -> `project_root/.userdata.migrated_backup` (keep intact for one release cycle or remove only after a successful boot + user confirmation).
4. **Rollback**:
   - If any step fails before `.migrated_v1` is written, delete `target_staging`, log the reason, and fall back cleanly to `legacy` so the user is never logged out or left with an empty scene profile.
5. **Coordinated Uninstaller Update (`crates/studio-installer`)**:
   - Update the uninstaller's *"Also remove saved TikTok login & OBS profile"* option to remove both `target_dir.join(".userdata")` (legacy) and `%LOCALAPPDATA%\TikTok LIVE Studio Lite\userdata` (new).

## 4. Open Decision Before Implementing Migration

Before implementing Section 3 in a follow-up phase, confirm:
- Whether installed builds should default to `%LOCALAPPDATA%\TikTok LIVE Studio Lite\userdata` while keeping dev/portable builds on `<project_root>/.userdata` (via `Cargo.toml` or `.portable` marker), and
- Whether `.userdata.migrated_backup` should be kept until manual cleanup or removed after the first verified login/profile load.
