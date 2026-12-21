# TikTok Rust Lite

![TikTok Rust Lite](./assets/tiktok-rust-lite-logo.png)

<p align="center">
  <a href="https://github.com/hayzeedsukacuking/tiktok-studio-lite/releases/latest"><img src="https://img.shields.io/badge/Download-v1.6.11-00b8b0?style=for-the-badge&logo=windows&logoColor=white" alt="Download v1.6.11" /></a>
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/Engine-TikTok_MediaSDK_1.41.2-00f2ea?style=for-the-badge&labelColor=131822&color=00b8b0" alt="MediaSDK 1.41.2" /></a>
  <a href="docs/PERFORMANCE.md"><img src="https://img.shields.io/badge/RAM-~200_MB_(-81%25)-10b981?style=for-the-badge&labelColor=131822" alt="RAM -81%" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-3b82f6?style=for-the-badge&labelColor=131822" alt="GPL-3.0" /></a>
</p>

> [!CAUTION]
> Unofficial project provided "as is". Use entirely at your own risk; `hayzeedsukacuking` and contributors are not liable for account restrictions, stream issues, or data loss.

**TikTok Rust Lite** is a fast, ultra-lightweight native **Rust** Windows client for streaming and recording directly through TikTok's official **MediaSDK** — no Stream Key required. It delivers an OBS-style multi-dock workspace with independent **Landscape (`16:9`)** and **Portrait (`9:16`)** scene layouts, zero Lynx/AISDK bloat, and rock-solid multi-hour memory stability.

**Windows 10/11 x64** · [Download Latest Release (`v1.6.11`)](https://github.com/hayzeedsukacuking/tiktok-studio-lite/releases/latest) · [Changelog](CHANGELOG.md) · [User Guide](docs/USER_GUIDE.md) · [Performance & Memory Telemetry](docs/PERFORMANCE.md)

---

## Why TikTok Rust Lite? (Measured Resource Footprint)

![TikTok LIVE Studio 1.41.2 vs TikTok Rust Lite v1.6.3](./assets/benchmark-comparison.png)

### Highlights in `v1.6.11`
- **Host Chat delivery**: Refresh account cookies before sending and retry the Webcast regional endpoint if the selected host rejects the message; keep the draft available after a failed send.
- **Transparent logo**: Removed the logo's square background and preserved its alpha transparency in the app, installer, Windows icons, shortcuts, and screenshots.
- **Complete product rebrand**: The executable and versioned installer use the TikTok Rust Lite name. Existing installations and legacy shortcuts are recognized during upgrade.
- **Seamless Scene Transitions & Live Source Hot-Reload**: Clones shared Media Sources across `Fade`/`Slide`/`Wipe` transitions (`CloneVisual`) with zero video restart or black flicker, hot-reloads Text and Color PNG edits live on air, and follows OBS-standard proportional resize (**Shift+Drag** to stretch, **Alt+Drag** to crop any visual source).
- **Post-Stream LIVE Summary, Appeal Flow & Always-on-Top Glass Feed**: Pop out **Live Feed** above games (**Pin** + background-only **Glass** transparency), open automatic post-stream **LIVE Summary** reports with full searchable chat transcripts, and launch TikTok's official **Appeal...** center directly from moderation notices.
- **Mobile Casting Auto-Rotation & Clean Single Audio**: Automatically tracks live iPhone/Android `Portrait <-> Landscape` rotation on the canvas with `BT.709` color accuracy, and deduplicates monitoring output so Desktop Audio never echoes Mobile Cast sound.
- **Studio-Quality HD Video & Audio on Every PC**: Auto-tunes hardware into `High`, `Balanced`, and `LowSpec` tiers (`NVENC p4 VBR` + `256 kbps` full-bandwidth `FFMPEG_AAC`, default `AINR`/`Speex` microphone noise suppression, and smooth `60 FPS` native preview).
- **Zero-Leak Multi-Hour Endurance & Single-Instance Protection**: Canonical avatar texture deduplication, paused unfocused Browser Source readbacks, bounded `96 MiB` preview caches, automatic log rotation, and a single-instance Win32 lock that focuses your active session instead of restarting the engine.
- **Portable Scene Export & Import**: Back up or share scenes across both orientations (`.zip` bundle or `.json`), import from **OBS Studio** or **Streamlabs Desktop**, and reposition transparent Browser overlays effortlessly between alerts.

## Installation

1. Download **`TikTok-Rust-Lite-Setup-v1.6.11.exe`** (and verify against **`SHA256SUMS.txt`**) from the [latest release](https://github.com/hayzeedsukacuking/tiktok-studio-lite/releases/latest).
2. Close TikTok Rust Lite. Run the installer, choose the install folder and shortcuts, then click **Install Now**.
3. Open **TikTok Rust Lite** from Start Menu or Desktop, sign in, and go LIVE.

To update, install over your existing copy. You can keep your scenes and settings without uninstalling first. If Setup suggests a new folder, check the location and click **Install Now** again to accept it. Files in the original folder stay there.

Setup reuses the registered install folder, including legacy **TikTok LIVE Studio Lite** installations, and replaces the old executable and shortcuts with the TikTok Rust Lite versions.

To uninstall, close TikTok Rust Lite and select **TikTok Rust Lite** in Windows **Installed apps**. For a clean removal, check **Also remove login, profiles and cache**, then click **Uninstall** and **Finish**. The uninstaller removes itself after closing and deletes the installation folder only if empty.

## Landscape and portrait scenes

Choose **Landscape** or **Portrait** above the scene list. Narrow docks show **16:9** and **9:16** instead. The first switch copies the current scenes and fits them to the other orientation. Later edits, scene selection and resolution are saved separately for each mode. Audio mixer settings are shared.

Switching clears undo and redo history. Finish streaming, recording or pending operations before switching. **Settings → Video → Lock orientation outside the Scenes tabs** keeps other controls from changing orientation accidentally.

## Adaptive preview

During streaming and recording, the Program monitor shows the scene composed by MediaSDK. In Studio Mode, use **Transition** to put Preview on air. At startup and about every eight seconds during LIVE telemetry, TikTok Rust Lite checks that visible overlays are attached to Program and tries to restore missing layers. A browser page can still load blank. [Check the stream on a second device](docs/USER_GUIDE.md#checking-what-goes-on-air) to confirm what viewers receive.


For Display Capture, enable **Show Cursor** in Properties. The local preview now picks up small pointer movements on a static desktop. During LIVE or recording, check Program to see what MediaSDK captures.

**View > Low Power Preview** is enabled by default. During LIVE or recording, both orientations target about 30 FPS in focus and 15 FPS in the background. Under load, these targets drop to 20 and 10 FPS. During fullscreen gameplay the background preview targets 10 FPS, or 4 FPS under load. The JPEG fallback allows up to eight requests per second during output.

For a full-size preview, turn off Low Power Preview and resync the scene before going live. Minimize the app or enable Eco Mode during LIVE to pause preview. These targets apply to the editor. Encoder resolution, frame rate and bitrate stay unchanged. See [preview settings](docs/USER_GUIDE.md#workspace-and-sources).

## Scene backups

Use **Scenes > Export Scenes...** to save both configured layouts in one JSON file. **Scenes > Import Scenes...** loads the layout matching the active orientation. Switch orientation and import again to restore the other layout. The backup excludes account and mixer settings. Keep media, fonts and LUTs at their original paths or relink them after import. Keep backups private because browser URLs can contain private overlay links.

## Sources and Virtual Camera

Choose **Sources > +** to create a source or copy a compatible source from another scene in the current layout. Uncheck **Make source visible** to prepare it off air. In Properties, choose **Defaults** to reset controls, **Cancel** to undo edits or **Done** to save them. Changes can be visible immediately on Program, so use Studio Mode to prepare edits.

To position a transparent alert overlay between events, select its Browser in **Sources**. Drag inside the empty frame to move it or drag a handle to resize it. When an alert appears, the handles follow the visible content.

Dragging a resize handle keeps the source proportions by default; hold **Shift** while dragging to stretch freely, or hold **Alt** before dragging an edge or corner to crop any visual source. Choose **Properties > Reset Crop** to restore the full image. The original file stays intact.

**Tools > Start OBS Virtual Camera (Program)** sends video only to the modern OBS Virtual Camera Windows driver. This experimental output requires a confirmed MediaSDK texture. The driver is separate and the camera starts only on request. [Setup and limits](docs/USER_GUIDE.md#virtual-camera).

## Studio workflow

- **Sources** supports game, window and display capture, cameras, local media, Mobile Cast (auto-rotating portrait/landscape) and browser overlays. Import scenes from OBS Studio or Streamlabs Desktop, or export both layouts via **Scenes > Export Scenes...**.
- **Studio Mode** separates Preview and Program. Transition a scene to Program to change what viewers see.
- **Live Feed** shows chat, gifts, follows, shares, likes and real viewer avatars. Pop it out with **Pin** (always-on-top over games, stays visible when minimized) and **Glass** (`0%–100%` background-only transparency with **Clear** backdrop while chat text and profile photos stay 100% opaque). Customize card styles under **Live Feed > Settings > Custom CSS**. Alert Box styling is independent.
- **Tools > Extension Hub** provides optional Mobile Casting, Camera Support, the Viewer Wishes gift catalog, Scene Transitions FX, Graffiti Drawing Source, Browser Source Support and a Language Pack (all from TikTok's official CDN package), plus asset-pack extensions installed from your own `.zip` file or `https://` link.
- **Help > LIVE Diagnostics** shows recent capture, encoder and outgoing video statistics. Auto-sync can retry a reconnect up to three times. Selecting Stop cancels pending retries.

See [source controls and troubleshooting](docs/USER_GUIDE.md#source-controls) and [preview memory tests and measurement guidance](docs/PERFORMANCE.md).

## Supported TikTok LIVE Studio Runtime

TikTok Rust Lite uses **TikTok LIVE Studio `1.41.2`** (Windows x64). If the official app updates to an unsupported version such as `1.42.0`, TikTok Rust Lite keeps its compatible engine. If the engine is missing, incompatible or lacks the browser capture schema, let Engine Setup finish downloading a compatible engine from TikTok. You do not need to downgrade the official app or delete your profile.

## Screenshots

*Real Windows 11 native UI captures (`v1.6.10`).*

### Main Studio Workspace & Live Feed

![TikTok Rust Lite Workspace & Live Feed](./assets/screenshots/workspace-live-feed.png)

### Key Menus

Select a menu name to view its full-size screenshot.

| [Manage Broadcast](./assets/screenshots/manage-broadcast.png) | [Settings & Hotkeys](./assets/screenshots/settings-hotkeys.png) | [Live Feed Settings](./assets/screenshots/live-feed-settings.png) |
| :---: | :---: | :---: |
| ![Manage Broadcast](./assets/screenshots/manage-broadcast.png) | ![Settings & Hotkeys](./assets/screenshots/settings-hotkeys.png) | ![Live Feed Settings](./assets/screenshots/live-feed-settings.png) |
| Stream title, Gaming Category & Game Tag picker, Boost Cards | Stream, Output, Audio, Video, Adaptive, Hotkeys & About | Event filters, Dark/Light appearance and custom CSS |

## Build from Source

On Windows x64, install Rust `1.88+` (`cargo`, Edition 2024), Node.js `20+` and npm. Use the Windows SDK with MSVC or make `windres` available for the GNU toolchain. Run these commands from the parent of the cloned repository.

```powershell
Set-Location tiktok-studio-lite
.\scripts\build_setup.ps1
```

The script writes the installer to `target\release\TikTok-Rust-Lite-Setup-v1.6.11.exe`.

For contributor workflow and test commands, see **[CONTRIBUTING.md](./CONTRIBUTING.md)** and **[SECURITY.md](./SECURITY.md)**.

## License

**[GPL-3.0-only](./LICENSE)** with preservation of legal notices and author attribution under GPL-3.0 Section 7(b) in **[NOTICE](./NOTICE)**. Copies and derivative works must keep `LICENSE` and `NOTICE` intact (and preserve the credit to `hayzeedsukacuking` and repository URL in any About/Legal screen they display), and comply with GPL-3.0 Sections 4–6. *(A link back to this repository in your project's README is appreciated as a courtesy, though not a license condition.)*

For an inventory of modules that reimplement TikTok LIVE Studio 1.41.2 protocols and behaviors for local interoperability, see **[docs/PROVENANCE.md](./docs/PROVENANCE.md)**.
