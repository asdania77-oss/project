# TikTok Rust Lite user guide

## Scene backup and restore

Choose **Scenes > Export Scenes...** to save a TikTok Rust Lite JSON collection containing all scenes in both configured orientations, including layer order, crops, filters and browser URLs. Keep the file private. It omits account and audio mixer settings. Files such as videos, images, fonts and LUTs are not embedded. Keep them at their original paths or relink them in Properties.

Select the target orientation, then choose **Scenes > Import Scenes... > Browse...** and pick the JSON. Choose **Add to existing scenes** or **Replace current scenes**. Repeat in the other orientation to restore both layouts. Studio Mode sends Program to viewers. Use Transition to put Preview on air.

Use the **Landscape** and **Portrait** tabs in the Scenes dock to switch layouts, including during LIVE; the selected layout is sent to Program immediately. Stop recording and the Virtual Camera before switching.

## Checking what goes on air

While streaming or recording, the Program monitor uses the MediaSDK compositor. In Studio Mode the separate Preview can contain edits that have not gone live. Use Transition to send them to Program. A missing SDK frame keeps the previous picture until a new frame arrives. Check the viewer feed on a second device to confirm end-to-end delivery.

TikTok Rust Lite checks the Program layout when streaming starts and about every eight seconds during live telemetry when overlays are present. This checks attachment and visibility, not the actual contents of a website or the received stream. Hidden sources stay hidden. JPEG fallback requests are capped at eight per second during output. Shared texture preview and the live encoder keep their separate frame rates.

## Workspace and sources

- **One-Click Installer & Updates**: Single `.exe` setup with Start Menu, Desktop shortcut, and in-app engine updates.
- **Direct TikTok Login**: Sign in via QR Code, Official Browser, or Session Import (no Stream Key).
- **OBS Workspace & HD Icons**: Multi-layer canvas, dockable Preview, Scenes, Sources, Audio Mixer, Scene Transitions, Controls and Live Feed panels, Studio Mode, scene import (OBS Studio / Streamlabs Desktop / `.overlay`), filters, custom hotkeys, and 4x4 SSAA HD icons. Drag tabs to move panels, drag splitters to resize, close panels with their tab controls, and reopen them from **Docks**. Layouts are saved per profile; use **Docks > Reset Docks** to restore the default. Use **A** for the previous scene and **S** for the next scene; navigation wraps at either end. In Studio Mode, these keys change Preview only. Press **Space** to send Preview to Program; outside Studio Mode, A/S switch the on-air scene directly.
- **Scene Transitions**: The dock configures native MediaSDK GPU transitions (`Cut`, `Fade`, `Slide`, `Swipe`, `Fade to Color`), including duration, direction, and color. The selected settings apply on the next scene switch.
- **View**: toggle Preview, Grid, Canvas Magnet or Eco Mode. Grid and magnet settings are saved across launches. The magnet snaps dragged sources to canvas edges and center guides. Show or hide **Live Feed** under **Docks**.
- **Live Feed & Alert Box**: Chat, gifts, follows, shares, likes, joins, host replies and avatars appear as plain messages. The on-screen Alert Box has separate styling and sound settings.
- **Live Feed → Settings → Custom CSS**: Try **Tactical HUD** for a framed ribbon, or **Standard** to clear all styling. Preview changes before **Apply**. The dock and pop-out share the saved style. Native CSS supports `.username { color: #57c7ff; }`, `.message { font-size: 14px; }`, `.avatar { width: 32px; }`, `.card` background, color, radius and border width, and event accents such as `.join { border-color: #2e769a; }`. Use `:root` for `--ribbon`, `--inner-border`, `--avatar-brackets` and `--corner-bars`. Browser stylesheets and scripts are not supported.
- **Guest Requests (Tamu)**: The Live Feed dock queues viewers who explicitly ask to join as a guest in chat ("request tamu", "minta naik", "co-host", ...), with Pending / Accepted (local mark) / Rejected status and Accept/Reject buttons. This is a local queue only: this source has no MediaSDK/bridge guest or co-host API (Multi-Guest exists only in the closed beta installer), so Accept does not bring the guest on air. If TikTok prompts you to accept a guest elsewhere, use that prompt.
- **Host notices**: TikTok LIVE notices, moderation dialogs and brief alerts appear in the main window, not in the Alert Box. Violation notices include **Troubleshoot** guidance and an official **Appeal...** action. TikTok Rust Lite cannot remove a TikTok restriction; only TikTok can review or lift it. Some messages may lack display text or require the official app for details. If you capture the entire display, keep TikTok Rust Lite off that display to avoid sharing private notices.
- **Browser and Media properties** apply page and playback edits together on **Done**. Cancel discards those edits. Transform, Auto-fit and Refresh Cache remain immediate. Hiding a source in Program closes it after scene synchronization or transition cleanup. Showing it opens it again. Switching off editor preview keeps Program running.
- **Canvas resizing**. Hold Ctrl while dragging a handle to preserve the current aspect ratio. Release Ctrl for free resizing unless Lock aspect ratio is enabled. For a Media Source, hold Alt before dragging an edge or corner to crop. Drag outward to reveal more, or use Properties > Reset Crop. Cropping affects the scene only and keeps the original file intact.
- **Media Source**: Add local video or audio with **Sources > + > Media Source > Browse**. Video initially fits the canvas without stretching. Use Properties to change the file, volume, mute, loop or hardware decoding.
- **Microphones**: New microphones and the default Mic/Aux use mono so a single input reaches both ears. For an existing custom microphone that only plays on one side, enable **Downmix to Mono** in its Filters and center **Balance** at `0.00` in **Settings > Audio > Open Advanced Audio Properties**. Disable mono for a stereo microphone.
- **Browser Source**: native transparent web video and overlays for SociaBuzz, Saweria, StreamElements and custom URLs. New landscape and portrait sources use Full HD at the profile frame rate (up to 60 FPS). Existing sources keep their settings; adjust width, height and FPS in Properties.
- **Auto-Sync & Dynamic Resize**: Low-latency ABR, automatic delay resync, and live game resize sync.
- **Smooth Preview & Gaming**: configurable preview frame rate, low-latency NVENC, EcoQoS bypass, auto-default Windows audio, local recording, Game tags, and Boost Cards.
- **Preview sharpness**: **Scale to Window** fits the canvas into the available panel. For small text, turn off Eco Mode and select **View > Actual Size (100%)**. Middle-drag to pan. To keep the editor responsive, Preview and Program are capped at 30 FPS and 1280 pixels on the long edge by default; this does not change the stream or recording quality. With **View > Low Power Preview** enabled, landscape LIVE and recording previews use at most 960 pixels in focus or 640 in the background, reduced to 640 and 480 under load. Turn it off for finer detail. Under load, the preview is capped at 960 pixels, and critical memory pressure applies the same cap. These preview-only limits and zoom do not change recording or LIVE resolution.

## Source controls

For Display Capture, enable **Show Cursor** in Properties. Local window and game previews also respect the saved cursor setting. Windows can hide the pointer during gameplay. During LIVE and recording, Program uses the SDK capture. Check a recording to confirm the cursor appears with your capture method.

- **Zoom follow cursor**: Enable **Zoom follow cursor** in Display, Game, or Window Properties and set the **Zoom level** from 1× to 4× (2× by default). The zoom follows the pointer while it is over that source. Both settings are saved per source, so scenes can use different zoom settings.
- **Game Capture / Window Capture**: separate audio is off for each new source. Leave it off if Desktop Audio already captures the app. For independent volume, enable **Capture Game Audio** or **Capture Window Audio** and mute Desktop Audio if it captures the same sound. Existing mixer channels are preserved.
- **Camera / Video Capture Device**: select a camera and a supported 720p or 1080p mode at 30 or 60 FPS. Start with 720p30 if the camera is busy or the driver rejects a mode.
- **Position and aspect ratio**: right-click a source or open Properties. Lock position (`L`) pins the top-left corner. Lock aspect ratio keeps width and height proportional. The locks are independent.
- **Text sources**: choose an animation in Properties: Static, Scroll left/right, Fade, Pulse, Blink or Bounce. For scrolling text, adjust **Scroll speed** in pixels per second. Animated text loops in LIVE output and recording.
- **Viewer Wishes**: install the Gift catalog in **Tools > Extension Hub** and restart TikTok Rust Lite. Open **Tools > Viewer Wishes > + Add**. Gift images are cached as needed; uncheck **Download Gift images** for text only. **All** combines the [downloaded catalog](https://github.com/WaGi-Coding/tiktok-gift-ids), [additional Gifts](https://www.eulerstream.com/docs/tiktok-gifts-list) and TikTok's current response. **TikTok** filters to Gifts reported for your session; **Refresh** updates prices and availability. Search by name or ID and select 2–6 different Gifts. Set an action for each, then choose **Start now** while LIVE. This local overlay counts matching Gifts including combo increments. **Stop & reset** ends the round.

## Extension Hub

**Tools > Extension Hub** installs optional packs. Viewer Wishes, Mobile Casting and Camera Support are joined by packs carved out of the same official TikTok LIVE Studio package on TikTok's CDN (MD5-verified against the package manifest, Authenticode-verified for plug-ins): **Scene Transitions FX** (canvas transition filter), **Graffiti Drawing Source** (MediaSDK plug-in; drawing UI not wired up yet), **Browser Source Support** (add/repair without reinstalling the engine) and **Language Pack** (extra UI languages). Installed packs survive engine updates; restart TikTok Rust Lite to activate or remove them.

**Your extensions** installs asset packs (overlays, backgrounds, sounds, HTML widgets) from a `.zip` file or an `https://` link you paste yourself — the app never downloads from a URL it invented. Archives are size-capped and checked for safe contents (no path traversal, no native executables/scripts). Packs may include an `extension.json` (`id`, `name`, `version`, `description`, `kind`). Files are stored under your userdata `extensions/<id>/` folder with the install recorded in `extensions/installed.json`; use **Open folder** to pick files as sources, and **Remove** to uninstall.

## Mobile Casting (Optional)

iOS and TikTok-mediated Android screen casting (wireless AirPlay/Android Wireless and wired USB) is an optional add-on in **Tools > Extension Hub**. Restart TikTok Rust Lite after installation to enable casting. Downloading it adds an additional ~6.5 MB pack from TikTok's official CDN (verified with both in-archive MD5 and Windows Authenticode before commit). For TikTok's wired USB casting, the **Install USB Driver (1x)** button re-verifies the bundled driver installer's recorded MD5 and Authenticode signature before installing the USB driver once with Windows administrator permission (UAC), so subsequent launches do not prompt for admin.

For **iOS Wireless (AirPlay)**, add Mobile Cast to the active scene and leave it visible. In iPhone Control Center, open **Screen Mirroring** and select the exact receiver name shown in Properties (`TTLiveStudioIOS` for new sources). A PC on Ethernet and a phone on Wi-Fi can share a local network. Guest Wi-Fi or isolated clients can prevent discovery. If TikTok Rust Lite reports that Bonjour is missing, use the Apple link in Properties and restart the app. Use only one active phone receiver at a time.

Direct iPhone screen mirroring over a USB data cable is not supported by this Windows source. For wired iPhone capture, use an Apple HDMI adapter and a UVC-compatible USB capture card, then add it under **Sources > + > Camera / Capture Card**.

## Troubleshooting

- **Profile recovery**: if TikTok Rust Lite cannot parse your profile, it saves the original as `obs_studio_profile.corrupt-*.json` beside the profile in `.userdata` before starting with defaults. If the original cannot be read or backed up, saving is disabled for that session. Check folder permissions and free space, then restart.
- **Preview looks fine but viewers see flicker or a black screen**: open **Help > LIVE Diagnostics** as soon as it happens, then **Copy report**. Paste the report and describe what viewers saw. The last 20 polls stay in memory after you stop, until your next LIVE or app exit. Nothing is uploaded automatically. Screen checks cover Game, Window and Display Capture from the preceding poll; missing textures are different from unknown results. Encoder and network counters cannot confirm what viewers saw.

- **Web video is choppy on an older install**: keep **Install TikTok LIVE core engine if needed** checked during Setup. Alternatively, when not live or recording, choose **Settings > Stream > Check Update > Repair Browser Source** if offered. This adds native browser capture without removing Mobile Casting. Set the source FPS to match your stream; try 30 FPS on slower PCs. Minimizing Lite pauses the editor preview, not the output.
- **Browser Source overlay (SociaBuzz / Saweria / Mediashare) does not trigger or stays blank**:
  - Add **Browser** under Sources and paste the full provider overlay URL, not the dashboard URL. A transparent overlay is normal between events. In Studio Mode, transition the scene to Program before sending a test from the provider.
  - Between alerts, select the Browser in **Sources** to move or resize its full frame. A click through an empty overlay still selects the source underneath. When an alert appears, the handles follow its visible content. This does not crop the next alert.
  - If a previous crop cuts off part of an alert, click **Reset Border** in Properties. Leave **Auto-fit border to content** off for changing animations.
  - Click **Refresh Cache** in the Browser Source properties panel and trigger a test alert.
  - Inspect `.userdata/browser_frames/browser_<layer_id>_debug.log` (URL query tokens are automatically redacted).
- **"Streaming engine failed to connect" on startup**:
  - Close any running official TikTok LIVE Studio instance or leftover `MediaSDK_Server.exe` process, then relaunch TikTok Rust Lite.
- **Engine download rejected by Authenticode / integrity check**:
  - TikTok Rust Lite verifies every downloaded `.exe` and `.dll` with MD5 and Windows Authenticode (`WinVerifyTrust`) before running or committing files. Ensure Windows Root Certificates are up to date and retry the download on a clean network connection.
- **USB Mobile Casting driver fails integrity check**:
  - Reinstall the optional Mobile Casting add-on in **Tools > Extension Hub** and restart TikTok Rust Lite so fresh MD5 and Authenticode signer records are available in `.mobile_cast_installed`.

## Source selection

Select a type from Sources and choose **Create new** or a **Copy** entry. The list shows compatible sources in the current orientation. Copies retain source settings and position, have their own ID and are independent of the original. A copy does not duplicate mixer channels. Switching visibility does not mute existing mixer inputs. Groups, nested scenes, mobile receivers, Alert Box and Viewer Wishes use their own workflows. Camera support requires the Camera extension.

In Properties, Defaults resets applicable source controls and unlocked transforms while keeping the chosen file or device. Cancel restores the opening settings. It cannot retract output already shown on air. Use Studio Mode for edits away from Program.

## Virtual Camera

1. Use the modern Windows **OBS Virtual Camera** DirectShow component provided by OBS Studio. The legacy OBS-Camera devices use another protocol. Stop any existing producer.
2. Check the Program scene and choose **Tools > Start OBS Virtual Camera (Program)**. Select **OBS Virtual Camera** in the receiving app. Video is sent to local camera clients even when the editor is minimized. Audio stays separate.
3. Use **CAM ON • Stop** or **Tools > Stop Virtual Camera** before switching orientation or closing the editor.

This experimental output uses a separate readback worker. It adds load only when active. The queue carries 640×360 or 360×640 NV12 video at a target of 25 FPS. It does not start a LIVE room. A confirmed Program texture and compatible driver are required. If the texture becomes unavailable, output stops. No driver is installed by TikTok Rust Lite.

## Shared texture

Low Power Preview requests a display texture up to 960 pixels on the long edge in landscape or 704 in portrait. Both orientations target about 30 FPS in focus and 15 FPS in the background during LIVE or recording. Under load these targets drop to 20 and 10 FPS. During fullscreen gameplay the background target drops to 10 FPS, or 4 FPS under load. The JPEG fallback remains limited to eight requests per second during output. Unsupported compact requests retry at canvas size. The display copy is separate from the encoder resolution and canvas layout. Turning off Low Power Preview uses the standard 1280-pixel editor preview cap; it does not change the stream or recording resolution. A working display is kept during streaming and recording. The SDK render clock stays active even if the editor preview is hidden.
