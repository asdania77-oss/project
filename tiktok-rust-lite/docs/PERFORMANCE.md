# Measuring TikTok Rust Lite performance

Use **Help > LIVE Diagnostics** to inspect capture, encoder and outgoing video statistics. Compare the same scene, frame rate, resolution and encoder over the same interval. Record which other apps are using the GPU. GPU utilization and encoder utilization are separate counters.

Include the editor, bridge, MediaSDK and browser processes when reporting memory. In development builds, open **Help > Open Log Folder** to find memory samples. Older builds wrote them to `.userdata/memory.log`. Summed working sets can count shared pages multiple times. Private bytes measure committed memory and can include pages outside physical RAM.

While LIVE, recording, and offline, the local Preview and Program canvases refresh at up to 30 FPS and 1280 pixels on the long edge by default. When a Display/Window/Game/Camera capture source is visible, the editor preview budget drops to 20 FPS and 960 pixels on the long edge (10 FPS / 720 pixels under memory pressure or a stressed LIVE output), because every editor frame then pays for a capture blit or PrintWindow plus compositing and upload. This lowers repeated preview/compositing work while leaving the encoder's configured frame rate and output resolution unchanged. Low Power Preview and memory pressure lower the preview budget further.

**Smooth preview & 2-hour LIVE endurance tests on Windows, 16 December 2026**

- Across a continuous **120.4-minute `1080p60` LIVE broadcast** (`124` periodic telemetry snapshots in `.userdata/memory.log` with Desktop Capture, Browser Source overlay, Mobile Cast, and Live Feed active), the Rust editor held **37 GDI objects** from start to finish (no change in the sampled GDI count), and total process-tree working set plateaued steadily around `~1.03 GB`.
- At startup with MediaSDK and `1080p60` preview active, the process tree measured **`~200 MB` working set** (`~357 MB` private commit) across `6` processes.
- Unfocused gameplay pauses 1080p Browser Source hit-test readbacks automatically, rotating signed CDN avatar URLs share a single canonical texture slot without duplicating raw pixel buffers, and ending a broadcast trims transient viewer textures and working set pages immediately.
- After 1,000 switches between 960 x 540 and 396 x 704 preview buffers, the isolated test process had one GDI object, the same count as before the loop.
- Across 10,000 buffer reuse cycles, the preview pool retained at most four buffers totaling at most 8 MiB. Decoded preview image caches are bounded to `64 MiB` originals and `32 MiB` resized variants.

The [buffer test](../crates/studio-app/src/win_preview/pool.rs) runs with `cargo test --workspace`. Run the [GDI test](../crates/studio-app/src/win_preview/win32.rs) separately on an interactive Windows desktop. It is marked `#[ignore]` because other tests in the same process can change the object count.

## Resource comparison (v1.6.3)

![TikTok LIVE Studio vs TikTok Rust Lite v1.6.3 Benchmark](../assets/benchmark-comparison.png)

*Measured on Windows 11 x64 (i5-13500HX · 16 GB RAM · RTX 4050): official TikTok LIVE Studio 1.41.2 vs TikTok Rust Lite v1.6.3.*
