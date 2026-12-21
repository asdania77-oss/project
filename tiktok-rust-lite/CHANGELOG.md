# Changelog

All notable changes to **TikTok Rust Lite** are documented in this file.

## Unreleased

### Zoom follow cursor centering

- The cursor hotspot pixel center is now the exact center of the zoom window (half-pixel correction, ratio mapping so physical display/window bounds line up with logical source units at any Windows display scaling), clamped flush inside the source's visible region at the edges.
- Zoom no longer engages when the cursor is over source area the user cropped away; the unzoomed crop is kept instead of centering on the crop edge.
- Live zoom updates dedupe on the geometry actually sent, so a window/display moving or resizing under a stationary cursor recenters the zoom, and a failed update retries (with 1s backoff) instead of staying off-center until the pointer moves.
- Local preview capture rects round both interval edges, keeping fractional zoom crops centered within half a pixel.

### Extension Hub: more installable extensions

- New official packs in **Tools > Extension Hub**, carved out of the same TikTok LIVE Studio package on TikTok's official CDN as the engine/Camera/Mobile Casting (package MD5 + Authenticode verified, no new download URLs): **Scene Transitions FX** (`effect_universal_canvas_filter.dll`), **Graffiti Drawing Source** (`graffiti_visual_source.dll`, plug-in only — drawing UI not wired up yet), **Browser Source Support** (add/repair the browser plug-in without reinstalling the engine) and **Language Pack** (non-English `locales/*.pak`). Installed packs are preserved across engine updates and can be removed (deferred to restart while files are locked).
- **Your extensions**: install asset packs (overlays, backgrounds, sounds, HTML widgets) from a local `.zip` or a user-pasted `https://` URL, with size caps, safe extraction (path-traversal/symlink/CRC checks), native-executable rejection, optional `extension.json` manifest, install registry in userdata `extensions/installed.json`, Open folder and Remove. The hub list now scrolls.

### Gift Goal (Target Hadiah) + Top 3 Pemberi Hadiah

- Live Feed now has a **Gift Goal (Target Hadiah)** panel: every gift adds its coins/diamonds automatically (combo streaks count their delta only, never double), with collected/target, a progress bar and percent (display capped at 100% while the total keeps counting), an editable target with presets, Reset, and Copy text. Target and collected persist in the profile.
- **Top 3 Pemberi Hadiah**: per-viewer gift totals for the session (reset per room/account) ranked 1-3 with names and coin totals, updated on every gift.
- Both can be added to the scene as auto-updating text overlay sources ("Add goal overlay" / "Add Top 3 overlay"); they are ordinary text sources recognised by name, so they can be moved/resized/restyled, and re-render at most once a second (immediately on a whole-percent change).

### Guest requests (tamu / co-host)

- Live Feed now has a **Guest Requests (Tamu)** panel: viewers who ask in chat ("request tamu", "minta naik", "co-host", ...) are queued with Pending/Accepted/Rejected status, and unknown guest/link-mic IM events are surfaced instead of dropped. Accept/Reject only mark the local queue — this public source has no MediaSDK/bridge guest API (Multi-Guest is only in the closed beta installer), so a guest cannot be brought on air from here yet.

## [1.6.11] - 2026-12-20

### Live Chat

- Refresh TikTok session cookies before sending host chat and retry Webcast regional hosts when the selected host rejects the request.
- Keep the Send button visible in narrow Live Feed docks and restore the draft when the server rejects a message.

## [1.6.10] - 2026-12-20

### Branding

- Removed the logo's square background and preserved smooth transparency in the app, installer, Windows icons, and screenshots.

## [1.6.9] - 2026-12-20

### Branding

- Replaced the app, installer, executable, Windows resource, runtime-copy, and shortcut logos with the supplied TikTok Rust Lite artwork.
- Renamed the product and versioned installer to **TikTok Rust Lite**; existing legacy install folders and shortcuts remain upgrade-compatible.

## [1.6.8] - 2026-12-20

### Reliability

- **Preview rendering**: Restore local rendering for still images while retaining animated image support.
- **Startup readiness**: Retry transient bridge ping failures and report the last connection error if readiness times out.

## [1.6.7] - 2026-12-20

### Performance

- **Lighter editor preview**: Cap local Preview and Program canvases at 30 FPS and 1280 pixels on the long edge by default, without changing LIVE or recording output settings. Skip cursor/display polling when cursor-follow zoom is not enabled.

### Boost Cards

- **Visible load failures**: Distinguish an empty account inventory from a failed Boost Cards request and show the request error in the modal.

## [1.6.6] - 2026-12-20

### Scene Sources

- **Zoom follow cursor controls**: Fixed capture transform updates, applied zoom-follow to the local scene preview, and added a per-source zoom level from 1× to 4×.

## [1.6.5] - 2026-12-20

### Scene Sources

- **Per-source Zoom follow cursor**: Display, Game, and Window sources can independently apply 2× zoom that follows the pointer, with each scene retaining its own setting.

## Unreleased

## [1.6.5 Beta](https://github.com/hayzeedsukacuking/tiktok-studio-lite/releases/tag/v1.6.5)

The changes below are in the public source. The Windows beta installer also includes Double Layout, YouTube Double Stream, Multi-Guest, Goody Bag and Mobile Casting fixes. See the release notes for known issues.

### Studio controls

- Switch between up to 12 TikTok sign-ins while offline. Accounts share scenes and settings. TikTok may ask you to sign in again when a session expires.
- Press **Ctrl+H** during an eligible LIVE to request a highlight after the first two minutes. Change the shortcut under **Settings > Hotkeys**.
- Choose Comic Pop, Royal Gold or Signal HUD for Live Feed and Alert Box. Adjust supported CSS variables and preview an alert before using it.
- Manage camera support in Extension Hub. Review viewer and gift activity in the updated LIVE summary.

### Preview and reliability

- Restore layer sizes after scene transitions and keep the canvas dimensions when switching encoders.
- Match the selection area to Color Source bounds and correct Browser Source scaling on small overlays.
- Reduce idle browser work and limit preview cache growth under memory pressure. Add an 8 FPS compatibility preview for troubleshooting.
- Open the current log or earlier sessions from Help. Record stream health and rendering progress to investigate stalls.
- Publish generated MediaSDK schemas only after the file finishes writing, so parallel tests cannot read a partial file.

## [1.6.4] - 2026-12-16

### Scene Transitions, Live Overlays & Preview

- **Live Text & Color Source hot-reload**: Editing a Text or Color Source now bumps `assetRev` and hot-reloads the updated PNG in MediaSDK in-place (`replaceImageSource`) while previewing, recording, or LIVE without recreating the visual layer. Multi-line `ratio_locked` Text sources expand naturally without squashing while preserving user scale.
- **Seamless Media Source `CloneVisual` transitions**: Scene transitions (`Fade`, `Slide`, `Luma Wipe`, `Fade to Color`) now clone shared Media Sources onto the incoming scene via `ls_visual.CloneVisual` and retain shared `sourceId` decoders across deferred scene cleanup, eliminating black flashes and video restarts.
- **Unfocused & Snipping Tool preview retention**: Keeps full native preview active while TikTok Rust Lite is unfocused (such as during Windows Snipping Tool `Win+Shift+S` or multi-window workflows) whenever **Eco Mode** is off, throttling background preview only during foreground fullscreen gameplay or when Eco Mode is enabled.

### OBS Canvas, Source Editing & Anti-Cheat Capture

- **OBS-standard proportional resize & `Shift+Drag` stretch**: Dragging any canvas handle now preserves aspect ratio by default; hold **Shift** while dragging to stretch freely. Unlocked Text, Image, and Color sources default to proportional resize.
- **Universal `Alt+Drag` crop & Group drag-and-drop**: Hold **Alt** while dragging a handle on any visual source (Browser, Game, Window, Display, Camera, Media, Image, Text, Mobile Cast, Alert Box) to crop it, and use **Transform > Reset Crop** or **Properties > Reset Crop** to restore the full source. Drag and drop sources directly onto or inside **Group** folders in the Sources dock and reorder groups together with their member sources.
- **Thin Browser HUDs & zero-injection Riot Vanguard (`WGC`) capture**: Support thin Browser HUD overlays down to `16 × 16 px`, wrap Browser **Custom CSS** inside a fixed-height scrollable code editor, route Riot Vanguard titles (`VALORANT`, `League of Legends`) directly to zero-injection Windows Graphics Capture (`WGC`) so anti-cheat hook notifications are never triggered, and fall back to MediaSDK preview frames before going LIVE when `PrintWindow` returns a blank DirectX flip-model surface.

### Live Feed, Post-Stream Summary & Host Tools

- **Automatic Post-Stream LIVE Summary & Chat Transcript**: Ending a broadcast now opens a **LIVE Summary** report (also accessible anytime via **Help > LIVE Summary...**) showing duration, peak & unique viewers, likes, diamonds, gifts, new followers, shares, top supporters, average/peak FPS, bitrate, dropped frames, CPU/GPU load, and a searchable transcript of up to `2,000` chat messages (never evicted by join/like traffic), auto-saved locally under `.userdata/stream_reports/`.
- **LIVE violation `Appeal...` modal action**: Host moderation notices and restriction dialogs now extract Webcast penalty/appeal metadata and surface a direct **Appeal...** button to open TikTok's official appeal center (or copy violation details for support).
- **Viewer Wishes guidance & `Quick starter`**: Added clear setup guidance, target/progress explanations, and a one-click **Quick starter** goal template in the Viewer Wishes editor.
- **Live Feed `Pop Out` / `Pin` & Audio Mixer clarity**: Added explicit **Pop Out** and **Pin** toolbar labels and tooltips in Live Feed, plus clearer channel and monitoring labels in the Audio Mixer.

### Sources Menu & Cold-Boot Reliability

- **`Camera / Capture Card` & always-visible `Mobile Cast (USB / AirPlay)`**: Clarified camera and HDMI capture card labeling in the `+` Sources menu and kept **Mobile Cast (USB / AirPlay)** always visible, guiding users directly to Extension Hub installation when the optional casting pack is not yet installed.
- **35s cold-boot retry, `Retry Engine`, & offline `Import Session`**: Increased headless bridge cold-boot startup tolerance to `35s` with automatic retry on transient initialization timeouts, added a one-click **Retry Engine** button on startup error banners, and enabled offline **Import Session** from official TikTok LIVE Studio AppData even when the engine is still booting or offline.

## [1.6.3] - 2026-12-16

### Live Feed & Pop-Out Overlay

- **Always-on-top & independent pop-out**: Pop-out Live Feed now defaults to floating above games and other apps (**Pin**), detaches from the main owner window so minimizing TikTok Rust Lite never hides Live Feed, and keeps smooth 60 FPS preview pacing active.
- **Background-only Glass transparency**: **Glass** mode uses Win32 DWM per-pixel alpha compositing (**Background** `0%–100%` and **Clear**) so only the window and card backgrounds become transparent while viewer chat text, usernames, badges, and profile photos stay 100% crisp and opaque with high-contrast text shadows.
- **Flicker-free viewer profile photos**: Canonical query-stripped CDN caching, per-viewer avatar memory across events, iOS `.heic`/`.heif` fallback URLs, and 512-slot pinned LRU GPU caching eliminate blinking between real TikTok profile photos and letter monograms.

### Audio, Video & Mobile Casting

- **Eliminated double Mobile Cast audio**: Automatically switches Mobile Cast and Media Source effective monitoring from stream+device to device-only whenever an active Desktop Audio channel captures the same output endpoint.
- **Auto-follow phone rotation & BT.709 color**: Mobile Cast tracks live `Portrait <-> Landscape` phone rotation events (`sourceID` & `visualID`) to re-fit and center on the canvas automatically, with explicit `BT.709` color configuration.
- **Studio-grade audio & default anti-noise**: Prioritizes full-bandwidth `FFMPEG_AAC` (`256 kbps` AAC-LC) over SBR-forced `FDK_AAC`, enables microphone noise suppression by default (`Lyrax AINR` / `Speex` DSP), and warns in Mic Properties when the Windows microphone input is muted or below `20%`.
- **Universal HD & Low-Spec hardware tiers**: Automatically classifies hardware into `High`, `Balanced`, and `LowSpec` tiers (`NVENC p4 VBR` with 2 B-frames on dedicated GPUs; `ByteVC0 ultrafast`/`superfast` and adaptive preview caps on CPU-only PCs).

### Installation & Single-Instance Safety

- **Single-instance guard**: Launching TikTok Rust Lite while an instance is already open now restores and focuses the active window instead of restarting `.runtime` processes, and `--self-check` automatically runs in non-destructive offline mode when a session is active.
- During reinstall, move a leftover MediaSDK game capture plugin to a separate backup folder when it is the only file in the old runtime. Keep saved profiles in place.
- If Setup finds other files or cannot move the plugin, suggest an unused folder. Review the location and click Install Now again to confirm.

### Program, Overlays & Scene Backups

- Show the MediaSDK composition during streaming and recording. Check overlay visibility and layer order before LIVE, after confirmation and periodically during LIVE. Try to reattach missing layers.
- Update Alert Box on Program while editing another scene in Studio Mode.
- Retry rejected sources individually, release stale canvases when switching orientation and rebuild an empty standalone canvas once while offline.
- Export scenes (portable `.zip` bundle with local assets or JSON collection) across both configured orientations, and import each orientation separately.

### Source Editing & Virtual Camera

- Move and resize a selected Browser between alerts, even when the page is fully transparent.
- Hold Ctrl while resizing to preserve proportions. Alt-drag a Media Source handle to crop it. Reset Crop restores the full image.
- Copy sources independently, choose initial visibility, filter devices and cancel property edits.
- Improve DirectShow Camera and Virtual Camera compatibility: accept variable-rate (`rate = 0`), inverted-interval, and top-down RGB camera pins (Camo, OBS Virtual Camera), automatically capture `FORMAT_VideoInfo2` WDM/AVStream virtual cameras (Iriun Webcam) via Chromium MediaFoundation SharedMemory when rejected by `dshow_visual_source.dll`, rebind replugged USB or OBS-imported cameras by name, and report clear guidance when a camera is busy or blocked.
- Send Program video to the Windows OBS Virtual Camera driver on request (experimental).

### Preview & Resource Optimization

- Smooth `60 FPS` native preview while LIVE/recording or using Pop-Out Live Feed when Low Power Preview is off and the system is not under load, automatically throttling on low-spec or loaded systems without affecting encoder output.
- Draw the visible Windows cursor in local display, window and game previews when Show Cursor is enabled.
- Pause 1080p Browser Source hit-test readbacks while unfocused in gameplay unless auto-fit bounds are active.
- Deduplicate rotating signed CDN avatar textures into single canonical cache slots, reclaim transient viewer avatars and working set pages when a broadcast ends, cap decoded preview caches to `96 MiB`, release WebSocket receive-buffer slabs immediately, and rotate closed `.userdata/logs` files (`<= 24 MiB`).
- Close the offscreen avatar decoder after 30 seconds of inactivity. Limit cached avatar data to 96 entries and 2 MiB of encoded content.

## [1.6.2] - 2026-12-15

### Added
- Switch between Landscape and Portrait in Scenes. Each mode remembers its own scenes, selection and resolution. The first switch copies the existing scenes. Switching clears undo history and is disabled during streaming and recording.
- Live Feed now shows plain messages by default. Open the feed gear → Custom CSS to preview a Tactical HUD preset or your own styles, apply them to both views, or reset to Standard. Alert Box styling is independent.
- Setup now shows engine download size, average speed, estimated time left, elapsed time and unpacked file count separately from overall installation progress.
- Display previews keep moving when a game or window closes. Preview follows the window selected by the engine after reopening, and no longer halves its refresh rate when switching focus before going live.
- **Help > LIVE Diagnostics**: review and copy recent screen capture, encoder and outgoing video statistics during or after a broadcast. Reports exclude account details, source names, images and raw logs.
- **TikTok LIVE notices**: host dialogs and brief notifications show the display text delivered by TikTok, independently of Live Feed filters. Chat messages do not trigger moderation warnings.

### Fixed
- Browser Source selection, movement and resizing now follow the visible overlay as alerts change. Transparent margins no longer block sources underneath.
- Auto-sync reconnect now tries three times with increasing delays before ending the broadcast, and the message says how many attempts failed. Pressing Stop during reconnect cancels retries without reporting a dropped connection.
- A source the canvas rejects once is retried after a short delay before it is reported as failed.
- On PCs with 4 or fewer available CPU threads the editor preview is capped at 1280 pixels (960 with 2 threads or fewer). Streaming and recording output are unchanged.
- Added **Lock orientation outside the Scenes tabs** in Settings > Video (on by default). While it is on, the canvas can change resolution but cannot flip between landscape and portrait, in the View menu, in Settings, or from the bandwidth preset.
- The canvas size and orientation can no longer be changed while streaming or recording, from any code path.
- Preview pixel buffers are recycled between frames instead of being allocated for every frame.
- Preview keeps only the latest frame for each pane and reuses graphics resources across scene changes. Image caches discard the least recently used entries first. Preview copies of large images are scaled to at most 3840 pixels on the longest side.
- When Windows is critically low on memory, the editor temporarily limits preview to 960 pixels on the longest side. Active transitions, LIVE and recording settings are preserved. Memory diagnostics for Lite and its child processes are saved in `memory.log` in the userdata folder (up to 256 KiB).
- Browser Source supports native video capture up to 60 FPS and defaults to Full HD for new landscape or portrait sources. Setup can add browser support to an existing engine without reinstalling optional extensions.
- Media, browser video and phone casting keep the last preview frame during minimize and refresh from the program canvas on restore. Moving focus to another app no longer limits preview frame rate.
- Mobile Cast now checks AirPlay discovery before opening an iPhone receiver, prevents competing phone receivers and updates the preview when the phone rotates. Existing receiver names are preserved.
- Starting LIVE now checks for moving video from the capture itself if the first frame checks fail. Animated overlays cannot stand in for a missing capture. If video is still unavailable, the message identifies the affected source and suggests how to restore it.
- Window Capture labels scrcpy's video window as **Phone screen [scrcpy.exe]** and keeps the top of the phone screen visible from the first frame. Refreshing the list keeps the selected window, and a missing video feed can recover without switching to another device.
- Preview now shows enabled source filters, including Chroma Key. Keyed areas reveal the layers below instead of showing the green backdrop.
- Game Capture and Window Capture now wait for a closed game or app to reopen and reconnect automatically. Minecraft Java can reconnect after restarting without selecting the launcher or an unrelated Java window.
- Media Source now fits video to portrait and landscape canvases, accepts non-ASCII file names, and applies volume and mute changes. Browser overlays such as SociaBuzz and Alert Box now update in the output as well as the preview.
- Centered audio now plays on both sides. New microphones and the default Mic/Aux mix single-channel inputs to both ears. Scene edits and volume changes no longer reset microphone timing. Recording waits for the file to finish closing before reporting success.
- Switching orientation keeps visible locked sources in frame. A rejected layer no longer removes other newly added sources. Studio Mode keeps Program separate from an empty Preview and retains the latest transition request.
- Unreadable profiles no longer get silently overwritten. Invalid scene selections keep the scene collection, and nonpositive dimensions or frame rates revert to valid defaults.
- Fixed zero-byte recordings of still images without mixer channels. Recording now reports empty output instead of treating it as a saved video.
- Updating the official app to 1.42.0 no longer replaces Lite's compatible 1.41.2 engine. Setup also repairs an incomplete engine that causes `ls_browser.CreateParam` errors during device scans.
- Fixed `Uninstall.exe` being left behind when the Finish screen stayed open. Clean removal now preserves unrelated files at the installation folder's top level and reports locked files instead of claiming success.
- Fixed blank portrait previews and failed source attachment when rotating or changing scenes. LIVE setup checks for captures entirely outside the canvas, and output orientation follows the canvas dimensions even with older profiles.

## [1.6.1] - 2026-12-14

### Fixed
- Removed Mobile Casting from Windows Setup. Install it from **Tools > Extension Hub** and restart TikTok Rust Lite.

## [1.6.0] - 2026-12-13

### Added
- **Extension Hub**: use the cloud button or Tools menu to install Viewer Wishes, Camera Support and Mobile Casting. Restart TikTok Rust Lite to activate new extensions.
- Drag the dividers between Scenes, Sources, Audio Mixer, Scene Transitions and Controls, or drag the top edge of the dock row. Sizes are saved. Use **Docks > Reset Docks** to restore the layout.
- **Viewer Wishes**: select Gifts, assign actions and count viewer contributions. Gift images are cached on demand, and empty scores stay hidden.
- **Source controls**: lock position and aspect ratio independently, and select camera resolution and frame rate.

### Changed
- Windows Setup shows progress as a percentage and reuses a compatible installed engine. New standalone downloads skip camera effects and mobile casting. Existing camera installations stay active.
- **Game Capture and Window Capture** now add video only by default. Enable separate audio when creating a source if you need an independent mixer channel. Existing mixer channels are preserved.
- Canvas orientation, Preview, Grid and Eco Mode are under **View**. Grid visibility persists across launches. Live Feed is under **Docks**.

### Fixed
- Improved multi-display selection, source visibility, camera capture setup and vertical mixer layout.
- **Alert Box**: Test Follow, Gift and Share now show a preview in Properties and target only the selected alert.
- **LIVE**: check capture readiness before opening the room, confirm outgoing video and preserve the current source if a capture fallback or scene switch fails.
- Prevented device scans and scene sync from initializing MediaSDK at the same time.

## [1.5.2] - 2026-12-12

### Added
- Added **Import Scenes** (`Import` button in the Scenes dock) supporting **OBS Studio** (`%APPDATA%\obs-studio\basic\scenes\*.json`), **Streamlabs Desktop** (`%APPDATA%\slobs-client\SceneCollections\*.json` with `manifest.json` collection names + Dual Output/Folders + exported `.overlay` ZIP packages with bundled assets), and **TikTok Rust Lite** profile backups (`obs_studio_profile.json`), with Add/Replace import modes and full conversion of Display/Game/Window/Camera/Browser/Image/Media/Color/Text/Slideshow/Nested Scene/Group sources, transforms/crops/bounds/alignment, and visual filters.

### Fixed
- Fixed full-screen / `Fill` Game & Window Capture edge cropping on maximized 16:9 windows (such as windowed maximized `1920x1009` Minecraft on a `1920x1080` canvas): explicitly zeroed `proto3_optional` `prepareClip` in `composeLayerTransformWithClientCrop` so MediaSDK does not double-crop the top edge, updated `ObsLayer::fill_to_canvas` and `should_fill_new_game_layer` with an 8.5% uncropped aspect tolerance (`FILL_UNCROPPED_ASPECT_TOLERANCE = 0.085`), cleared stale symmetric `Fill` crops on `Stretch` / `Fit`, and added startup profile auto-healing (`heal_stale_maximized_fill_crop`).
- Fixed Live Feed viewer profile photos falling back to letter monograms instead of displaying real TikTok profile pictures: added a lazy reusable sandboxed offscreen Chromium `<canvas>` 64×64 PNG decoder (`decodeAvatarViaChromium`) for WebP (including animated/VP8X), AVIF, GIF, and BMP avatars, expanded `collectOrderedImageUrls` to 6 scored candidates (`http://` -> `https://` + `urlListList`), attached `session.defaultSession` + sanitized User-Agent to CDN fetches, upgraded the Rust avatar loader to 3 concurrent workers (`ttl-avatar-worker-0..2`), and used monotonic texture IDs (`avatar_tex_seq`).
- Fixed remaining `v1.5.0` JS modularization missing-reference bugs across `bridge/app/`: exported `clampFinite` from `protocol/stream_audio.js` (fixing `Scene sync failed: clampFinite is not defined` in `buildAudioSettingParam`), injected `app` and `session` into `runtime/live_im.js`, and injected `http` into `runtime/net_auth.js`.
- Eliminated a 2.5-second startup stall when adding or editing Browser Sources (Saweria, SociaBuzz, custom overlays) caused by `mediasdk.syncObsScene` blocking sequentially on `ensureHeadlessSharedTextureSurface` timeout (`2500 ms`) with no retry cooldown. Reduced timeout to `500 ms`, added a 60-second failure cooldown (`shouldSkipStSurfaceRetry`), ran shared-texture negotiation in parallel with visual layer creation, and skipped redundant `ls_monitor.EnumMonitors` calls when existing monitors are unchanged.
- Triggered immediate scene sync (`trigger_scene_sync`) when adding a Browser Source or committing a URL edit instead of waiting for the 250 ms `scene_dirty` debounce.
- Added `browser.status` (`loading` / `ready` / `error` / `closed`) bridge events and a compact `Loading...` indicator on Browser Source rows in the Sources dock until the page finishes loading and settling.
- Cleared the Create Browser URL input (and removed template placeholder text) whenever opening the dialog so previously entered overlay URLs never persist or leak on stream.
- Locked both `studio-app` (including the Live Feed pop-out window) and `studio-installer` to the dark studio theme and dark Windows title bar even when Windows is set to Light Mode.
- Fixed GitHub Actions CI (`cargo-deny` on `ubuntu-latest` scoped to `x86_64-pc-windows-msvc`, updated yanked `owned_ttf_parser` / `ab_glyph`) and `release.yml` optional signing secret check.

## [1.5.1] - 2026-12-12

### Fixed
- Fixed a critical `v1.5.0` regression in `bridge/app/runtime/browser_source.js` where `shuttingDown` was referenced without being injected via `ctx` from `bridge/app/bridge.js`, causing an uncaught `ReferenceError` on Browser Source `did-finish-load` / `paint`. Hoisted `shuttingDown` and injected `isShuttingDown: () => shuttingDown`.
- Fixed missing `net` module injection in `createLiveImRuntime` (`bridge/app/runtime/live_im.js`) for non-TLS `ws://` WebSocket fallback.
- Increased Chromium Browser Source `--disk-cache-size` (32 MB) and `--media-cache-size` (16 MB) so overlay CDN scripts, fonts, and alert GIFs stay cached across cold starts.

### Tests
- Added an isolated Browser Source runtime lifecycle test covering `dom-ready`, `did-frame-finish-load`, `did-finish-load`, initial white-flash skipping, `paint`, URL redaction, and `shuttingDown` gating without real Electron.
- Added a static wiring test verifying `bridge.js` supplies every `ctx` key required by `runtime/*.js` and `rpc/*.js` with no undeclared bridge-scoped references.

## [1.5.0] - 2026-12-12

### Security
- Hardened Browser Source windows with `sandbox: true`, deny-all `setPermissionRequestHandler` / `setPermissionCheckHandler` on `persist:browser-sources`, and `will-navigate` / `will-redirect` `http`/`https`-only navigation guards.
- Added `redactUrl()` and `redactInlineUrls()` to strip query strings, fragments, and credentials from all Browser Source debug logs (`browser_*_debug.log`), with 1024-char line caps on `console-message` entries and size truncation.
- Enforced fail-closed Windows Authenticode verification (`WinVerifyTrust` embedded + Windows Catalog + publisher allowlist) on **all** staged `.exe`/`.dll` binaries in both core engine updates and Mobile Casting before execution or commit, in addition to in-archive MD5 verification.
- Unified `.userdata` resolution via `studio_core::session_import::resolve_userdata_dir()`, strengthened `auth.logout` to stop `liveIm` and wipe `defaultSession` storage/caches without touching `persist:browser-sources`, and documented the `%LOCALAPPDATA%` migration design in `docs/USERDATA_MIGRATION_PROPOSAL.md`.
- Enabled `clippy::undocumented_unsafe_blocks`, extracted shared Win32 RAII helpers (`win32_util.rs` and GDI guards), and documented invariants on every `unsafe` block across the workspace.
- Closed an authority `?`/`#` parsing edge case in `is_allowed_tiktok_release_url`.

### Reliability & Testing
- Classified every empty `catch {}` / `.catch(() => {})` in `bridge/app/bridge.js` into documented best-effort cleanups or redacted debug logging (`TTL_BRIDGE_DEBUG=1`).
- Removed unused `#[allow(unused_imports)]` attributes in `app/mod.rs` and unused `LiveFeedCardPalette::ornament` dead code in `app/docks`.
- Added Rust unit tests for pure logic in `settings`, `state`, `studio_mode`, `login`, and failure-path tests in `engine_updater`.
- Split `bridge/test/bridge_protocol.test.js` into domain suites: `auth`, `stream`, `scene`, `feed`, `boost`, and `browser`.

### Architecture & Tooling
- Refactored large Rust and JS files into cohesive domain submodules (`app/settings/*`, `app/docks/*`, `app/state/*`, `win_preview/*`, `engine_updater/*`, `bridge/app/protocol/*`, `bridge/app/runtime/*`) while keeping public APIs, staging scripts, and provenance comments intact.
- Unified workspace and bridge versions to `1.5.0` via `[workspace.package]` with `rust-version = "1.88"`, added `rust-toolchain.toml`, `.editorconfig`, `dependabot.yml`, `SECURITY.md`, `CONTRIBUTING.md`, `deny.toml`, parallel CI jobs (including `reference-js/rust/*` fmt/clippy/test, security audits, and `--self-check` smoke test), and automated `.github/workflows/release.yml`.
- Updated `scripts/build_setup.ps1` to run `npm ci --omit=dev` and pack only runtime-required files; removed the unused `scripts/extract_mediasdk_proto.py` script.

## [1.4.0] - 2026-12-11

### Added
- Browser Source offscreen overlay rendering (SociaBuzz, Saweria, custom URLs) with visibility override, Mediashare OOPIF support, monotonic auto-fit borders, and white-flash suppression.
- On-screen Alert Box source (Follow/Gift/Share) with OG and custom alert sounds, custom background images, and Live Feed transparent pop-out window.
- Optional Mobile Casting add-on with atomic staging commit, offline MD5 + Authenticode USB driver verification, and single-run UAC setup.
- Named pipe IPC CSPRNG authentication, runtime version guard (`1.41.2`), and `docs/PROVENANCE.md` license/notice accuracy updates.

## [1.3.0] - 2026-12-11

### Added
- Single-file Windows installer with Start Menu/Desktop shortcuts, standalone core engine CDN bootstrap, and uninstall option.
