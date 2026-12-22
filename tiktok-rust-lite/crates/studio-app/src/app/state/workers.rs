use super::*;
use crate::app::memory_guard::{MemoryGuard, Pressure};
use std::sync::atomic::AtomicU64;
use std::sync::{Condvar, Mutex};

fn lock_or_recover<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|err| err.into_inner())
}

#[test]
fn preview_recovers_after_a_poisoned_frame_lock() {
    let frames = Mutex::new(LatestFrames::default());
    let _ = std::panic::catch_unwind(|| {
        let _guard = lock_or_recover(&frames);
        panic!("simulated worker failure");
    });
    assert!(frames.is_poisoned());
    let mut output = PreviewOutput::default();
    let image = ColorImage::new([1, 1], Color32::WHITE);
    assert!(output.publish(&frames, image, Some(9), None));
    let fresh = std::mem::take(&mut *lock_or_recover(&frames));
    assert!(fresh.current(9, 0).0.is_some());
}

#[test]
fn snapshot_failure_backoff_doubles_to_a_cap() {
    let ms = |failures| snapshot_failure_backoff(failures).as_millis();
    assert_eq!(ms(1), 250);
    assert_eq!(ms(2), 500);
    assert_eq!(ms(3), 1000);
    assert_eq!(ms(4), 2000);
    assert_eq!(ms(5), 4000);
    assert_eq!(ms(50), 4000);
}

#[cfg(windows)]
mod surface;
#[cfg(windows)]
mod virtual_camera;
#[cfg(windows)]
pub(in crate::app) use virtual_camera::VirtualCamera;

pub(in crate::app) struct ActiveCanvasDrag {
    pub(in crate::app) layer_id: String,
    pub(in crate::app) handle: DragHandle,
    pub(in crate::app) last_bridge_push: Instant,
    pub(in crate::app) raw_layer: ObsLayer,
    pub(in crate::app) hit_uv: Rect,
    pub(in crate::app) cropping: bool,
    /// Group header transform in effect when the drag started, for a
    /// child of a moved/resized/flipped group. Canvas deltas/handles are
    /// converted through it so the selection box tracks the cursor.
    pub(in crate::app) parent_transform: Option<ParentTransform>,
    /// Dragging a Group/NestedScene header (or a transformed group
    /// child) cannot be pushed as a single-layer transform — the bridge
    /// only has the flattened children — so drag-end runs a scene sync.
    pub(in crate::app) needs_scene_sync: bool,
}

#[derive(Debug, Clone, Default)]
pub(in crate::app) struct ActiveBoostHandle {
    pub(in crate::app) task_id: String,
    pub(in crate::app) end_time: i64,
}

pub(in crate::app) fn optimize_bridge_response_pids(resp: &Value) {
    let mut pids = Vec::with_capacity(2);
    for key in ["pid", "bridgePid", "mediaServerPid"] {
        if let Some(p) = resp[key].as_u64()
            && p > 0
            && p <= u32::MAX as u64
            && !pids.contains(&(p as u32))
        {
            pids.push(p as u32);
        }
    }
    if !pids.is_empty() {
        let _ = optimize_media_child_processes(&pids);
    }
}

pub(in crate::app) enum ProgramPreview {
    Single,
    Shared,
    Separate(Vec<ObsLayer>),
    OnAirOnly,
}

pub(in crate::app) struct PreviewJob {
    pub(in crate::app) capture_at: Instant,
    pub(in crate::app) cadence_interval: Duration,
    pub(in crate::app) repaint_on_publish: bool,
    pub(in crate::app) preview_gen: u64,
    pub(in crate::app) program_gen: u64,
    pub(in crate::app) canvas_w: i32,
    pub(in crate::app) canvas_h: i32,
    pub(in crate::app) target_phys_size: Option<(u32, u32)>,
    pub(in crate::app) surface: Option<PreviewSurface>,
    pub(in crate::app) userdata_dir: PathBuf,
    pub(in crate::app) layers: Vec<ObsLayer>,
    pub(in crate::app) program: ProgramPreview,
    pub(in crate::app) output_active: bool,
    /// Ready and untouched (see RuntimeCadence::idle_offline): capture
    /// preview work throttles hard; never set while live/recording.
    pub(in crate::app) idle_offline: bool,
    pub(in crate::app) awaiting_scene: bool,
    pub(in crate::app) allow_mediasdk_snapshot: bool,
    pub(in crate::app) fast_scale: bool,
    pub(in crate::app) is_dragging: bool,
    pub(in crate::app) client_opt: Option<Arc<BridgeClient>>,
}

pub(in crate::app) struct ActiveTransitionAnim {
    pub(in crate::app) kind: SceneTransitionKind,
    pub(in crate::app) duration_ms: u32,
    pub(in crate::app) direction: i32,
    pub(in crate::app) color: [u8; 4],
    pub(in crate::app) target_program: bool,
    pub(in crate::app) from_texture: Option<TextureHandle>,
    pub(in crate::app) created_at: Instant,
    pub(in crate::app) started_at: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SnapshotTarget {
    surface: Option<PreviewSurface>,
    program: bool,
    generation: u64,
    size: (u32, u32),
}

/// Retry delay after `failures` consecutive failed snapshot fallbacks:
/// 250 ms doubling to a 4 s cap. A snapshot that keeps failing (e.g. a
/// Mobile Cast source whose phone dropped, so the SDK has no canvas to
/// read back) must not turn into a back-to-back SDK snapshot + disk I/O
/// loop at the fixed 125/250 ms throttle for the whole session.
fn snapshot_failure_backoff(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    Duration::from_millis(250u64 << shift)
}

// SDK snapshots can take seconds on a busy GPU. Keep one readback in flight,
// never a queue of them, and leave GDI, browser overlays and the other pane free.
struct SnapshotWorker {
    requests: mpsc::SyncSender<(Arc<BridgeClient>, SnapshotTarget)>,
    /// (frame, bridge `retryAfterMs` hint on failure)
    results: mpsc::Receiver<(Option<ColorImage>, Option<Duration>)>,
    pending: Option<SnapshotTarget>,
    showing: Option<SnapshotTarget>,
    last_request: Option<Instant>,
    /// Consecutive failures for `backoff_target`; reset on success or when
    /// the target changes (scene switch gets an immediate retry).
    failures: u32,
    backoff_target: Option<SnapshotTarget>,
    retry_after: Option<Instant>,
}

impl SnapshotWorker {
    fn spawn() -> Self {
        let (requests, rx) = mpsc::sync_channel::<(Arc<BridgeClient>, SnapshotTarget)>(1);
        let (tx, results) = mpsc::sync_channel(1);
        let _ = thread::Builder::new()
            .name("ttl-preview-snapshot".into())
            .spawn(move || {
                set_current_thread_below_normal();
                while let Ok((client, target)) = rx.recv() {
                    let (w, h) = target.size;
                    let snap = client
                        .call(
                            "mediasdk.capturePreviewFrame",
                            json!({ "maxWidth": w, "maxHeight": h, "jpegQuality": 92 }),
                            Duration::from_millis(2200),
                        )
                        .ok();
                    // The bridge backs off failed snapshots itself and says
                    // when to retry (`retryAfterMs`); honor it instead of
                    // hammering at the fixed throttle and collecting
                    // `snapshot_backoff` replies.
                    let retry_hint = snap.as_ref().and_then(|snap| {
                        snap["retryAfterMs"]
                            .as_u64()
                            .map(|ms| Duration::from_millis(ms.min(10_000)))
                    });
                    let image = snap.filter(|snap| snap["ok"] == true).and_then(|snap| {
                        load_image_file_to_color_image(
                            Path::new(snap["path"].as_str()?),
                            Some(target.size),
                        )
                    });
                    if tx.send((image, retry_hint)).is_err() {
                        break;
                    }
                }
            });
        Self {
            requests,
            results,
            pending: None,
            showing: None,
            last_request: None,
            failures: 0,
            backoff_target: None,
            retry_after: None,
        }
    }

    fn poll(&mut self, target: Option<SnapshotTarget>) -> Option<ColorImage> {
        if self.showing != target {
            self.showing = None;
        }
        let (image, retry_hint) = self.results.try_recv().ok()?;
        if self.pending.take() != target {
            return None;
        }
        if image.is_some() {
            self.showing = target;
            self.failures = 0;
            self.backoff_target = None;
            self.retry_after = None;
        } else if target.is_some() {
            // The fallback snapshot failed (bridge error, no frame, decode
            // failure): back off before retrying the same target, honoring
            // the bridge's own `retryAfterMs` when it asks for longer.
            self.failures = self.failures.saturating_add(1);
            self.backoff_target = target;
            let delay = snapshot_failure_backoff(self.failures).max(retry_hint.unwrap_or_default());
            self.retry_after = Some(Instant::now() + delay);
        }
        image
    }

    fn request(
        &mut self,
        client: &Arc<BridgeClient>,
        target: SnapshotTarget,
        output_active: bool,
        idle_offline: bool,
    ) {
        // Only the JPEG fallback incurs an SDK snapshot plus disk I/O and a JPEG
        // decode. Throttle it in every mode, not just while LIVE: offline, a
        // capture layer that GDI cannot read (black PrintWindow) otherwise turns
        // into a back-to-back snapshot/decode loop at whatever rate the bridge
        // answers, competing with the cursor and the captured app.
        let min_interval = if output_active {
            Duration::from_millis(125)
        } else if idle_offline {
            // Untouched Ready: the JPEG fallback (SDK snapshot + disk +
            // decode) must not run 4x/s for a preview nobody is touching.
            Duration::from_millis(1000)
        } else {
            Duration::from_millis(250)
        };
        if self
            .last_request
            .is_some_and(|last| last.elapsed() < min_interval)
        {
            return;
        }
        // Failure backoff applies only to the target that failed; a new
        // target (scene switch, resize) retries immediately and clears it.
        if self.backoff_target == Some(target) {
            if self.retry_after.is_some_and(|at| Instant::now() < at) {
                return;
            }
        } else if self.backoff_target.is_some() {
            self.failures = 0;
            self.backoff_target = None;
            self.retry_after = None;
        }
        if self.pending.is_none() && self.requests.try_send((client.clone(), target)).is_ok() {
            self.last_request = Some(Instant::now());
            self.pending = Some(target);
        }
    }
}

impl PreviewJob {
    // Only the preview target changes. Never resize the program canvas or encoder.
    fn limit_for_pressure(&mut self, pressure: Pressure) {
        if pressure != Pressure::Normal {
            self.target_phys_size = effective_preview_target_size(
                self.target_phys_size,
                self.canvas_w,
                self.canvas_h,
                if pressure == Pressure::Critical {
                    960
                } else {
                    1280
                },
            );
        }
    }

    // Few CPU cores leave little room beside the game and encoder, so the editor copy is
    // kept small. The program canvas and encoder are never touched.
    fn limit_for_machine(&mut self, cores: usize) {
        if let Some(cap) = preview_cap_for_cores(cores) {
            self.target_phys_size = effective_preview_target_size(
                self.target_phys_size,
                self.canvas_w,
                self.canvas_h,
                cap,
            );
        }
    }

    fn snapshot_target(&self) -> SnapshotTarget {
        let program = !matches!(self.program, ProgramPreview::Single);
        SnapshotTarget {
            surface: self.surface,
            program,
            generation: if program {
                self.program_gen
            } else {
                self.preview_gen
            },
            // The job already carries the physical stage size and Eco cap.
            // A second, smaller limit here forces a blurry upscale on fallback.
            size: self.target_phys_size.unwrap_or_else(|| {
                effective_preview_target_size(
                    None,
                    self.canvas_w,
                    self.canvas_h,
                    crate::obs_model::MAX_PREVIEW_DIM,
                )
                .expect("positive canvas dimensions")
            }),
        }
    }

    fn on_air_layers(&self) -> Option<&[ObsLayer]> {
        match &self.program {
            ProgramPreview::Single | ProgramPreview::Shared => Some(&self.layers),
            ProgramPreview::Separate(layers) => Some(layers),
            ProgramPreview::OnAirOnly => None,
        }
    }

    #[cfg(windows)]
    fn is_shared_surface_fast_path(&self) -> bool {
        self.surface.is_some()
            && self.allow_mediasdk_snapshot
            && !self.is_dragging
            && matches!(
                self.program,
                ProgramPreview::Single | ProgramPreview::Shared
            )
            && (self.output_active || (!self.awaiting_scene && self.client_opt.is_some()))
    }

    fn compose_on_air(
        &self,
        cache: &mut PreviewImageCache,
        snapshots: &mut Option<SnapshotWorker>,
        #[cfg(windows)] reader: &mut surface::SurfaceReader,
    ) -> Option<ColorImage> {
        let layers = self.on_air_layers();
        #[cfg(windows)]
        let mut tried_shared_surface = false;
        #[cfg(windows)]
        {
            let has_live_capture_layer = layers.is_none_or(|layers| {
                layers.iter().any(|l| {
                    l.visible
                        && (matches!(
                            l.kind,
                            LayerKind::Monitor
                                | LayerKind::Game
                                | LayerKind::Window
                                | LayerKind::Camera
                                | LayerKind::Media
                                | LayerKind::MobileCast
                                | LayerKind::Browser
                        ) || l.filters.iter().any(|f| f.enabled))
                })
            });
            // While LIVE/recording, keep reading the confirmed shared surface even while
            // a scene sync (e.g. AlertBox PNG update) is temporarily in flight.
            let can_read_live_surface = self.output_active
                && self.allow_mediasdk_snapshot
                && !self.is_dragging
                && self.surface.is_some();
            let can_read_offline_surface = self.allow_mediasdk_snapshot
                && self.client_opt.is_some()
                && !self.is_dragging
                && !self.awaiting_scene
                && self.surface.is_some()
                && has_live_capture_layer;
            if can_read_live_surface || can_read_offline_surface {
                let target = self.snapshot_target();
                tried_shared_surface = true;
                match reader.try_frame(target.surface, target.size) {
                    surface::SurfaceRead::Frame(image) => {
                        if let Some(worker) = snapshots {
                            worker.poll(None);
                        }
                        return Some(image);
                    }
                    surface::SurfaceRead::Pending => {
                        // GPU is still drawing the staged slot; keep the last displayed frame
                        // instead of falling back to GDI or a slow JPEG snapshot.
                        return None;
                    }
                    surface::SurfaceRead::Unavailable => {}
                }
            }
        }
        // While transmitting, never substitute an editor-only composite for Program.
        if self.output_active && self.client_opt.is_none() {
            return None;
        }
        let mut compose = || {
            let layers = layers?;
            compose_local_obs_preview(
                self.canvas_w,
                self.canvas_h,
                layers,
                cache,
                self.target_phys_size,
                self.fast_scale,
                Some(&self.userdata_dir),
            )
        };
        // The SDK owns video frames and the complete filter stack. Do not
        // replace its canvas with an unfiltered GDI frame, even in Eco mode.
        let needs_canvas = self.output_active
            || layers.is_some_and(|layers| {
                layers.iter().any(|l| {
                    l.visible
                        && (matches!(
                            l.kind,
                            LayerKind::Camera
                                | LayerKind::Media
                                | LayerKind::MobileCast
                                | LayerKind::Browser
                        ) || l.filters.iter().any(|f| f.enabled)
                            || (matches!(l.kind, LayerKind::Window | LayerKind::Game)
                                && crate::obs_model::is_scrcpy_window(&l.payload)))
                })
            });
        // Do not publish a local frame missing native video during a scene resync.
        if needs_canvas && self.awaiting_scene && self.client_opt.is_none() {
            return None;
        }
        let local = if needs_canvas { None } else { compose() };
        let needs_snapshot = needs_canvas
            || (self.allow_mediasdk_snapshot
                && (layers.is_none()
                    || (!self.is_dragging
                        && local.as_ref().is_some_and(|r| r.needs_mediasdk_fallback))));
        if needs_snapshot && let Some(client) = &self.client_opt {
            let target = self.snapshot_target();
            // Publish shared GPU frames on this tick. Only the slow JPEG fallback
            // needs another thread and a later poll of its single pending result.
            #[cfg(windows)]
            if !tried_shared_surface {
                match reader.try_frame(target.surface, target.size) {
                    surface::SurfaceRead::Frame(image) => return Some(image),
                    surface::SurfaceRead::Pending => return None,
                    surface::SurfaceRead::Unavailable => {}
                }
            }
            let worker = snapshots.get_or_insert_with(SnapshotWorker::spawn);
            let image = worker.poll(Some(target));
            worker.request(client, target, self.output_active, self.idle_offline);
            // Keep native video between captures, including transient readback failures.
            if needs_canvas || worker.showing.is_some() {
                return image;
            }
        } else if let Some(worker) = snapshots {
            worker.poll(None);
        }
        local.or_else(compose).map(|r| r.image)
    }
}

fn preview_cap_for_cores(cores: usize) -> Option<u32> {
    match cores {
        0 => None,
        1..=2 => Some(960),
        3..=4 => Some(1280),
        _ => None,
    }
}

type Frame = Arc<ColorImage>;

// One pending image per pane. Only swap pointers under the lock, never copy
// pixels, upload textures or wait on the UI thread from the renderer.
#[derive(Default)]
pub(in crate::app) struct PreviewMetrics {
    pub(in crate::app) enabled: AtomicBool,
    pub(in crate::app) replaced: AtomicU64,
    pub(in crate::app) gpu_pending: AtomicU64,
    pub(in crate::app) readback_us: AtomicU64,
    pub(in crate::app) stale: AtomicU64,
}

#[derive(Default)]
struct LatestFrames {
    preview: Option<(u64, Frame)>,
    program: Option<(u64, Frame)>,
}

impl LatestFrames {
    fn current(self, preview: u64, program: u64) -> (Option<Frame>, Option<Frame>) {
        let valid = |slot: Option<(u64, Frame)>, generation| {
            slot.filter(|(g, _)| *g == generation).map(|(_, img)| img)
        };
        (valid(self.preview, preview), valid(self.program, program))
    }
}

/// A frame the UI never picked up is replaced; its pixels can be reused when no pane
/// still shares them.
fn recycle_frame(old: Option<(u64, Frame)>) {
    if let Some(image) = old.and_then(|(_, frame)| Arc::into_inner(frame)) {
        recycle_frame_buffer(image.pixels);
    }
}

#[derive(Default)]
struct PreviewOutput {
    preview: Option<(u64, u64)>,
    program: Option<(u64, u64)>,
    changed_streak: u32,
    publish_tick: u64,
}

impl PreviewOutput {
    fn publish(
        &mut self,
        frames: &Mutex<LatestFrames>,
        image: ColorImage,
        preview_gen: Option<u64>,
        program_gen: Option<u64>,
    ) -> bool {
        studio_core::diagnostic_log::render_phase(studio_core::diagnostic_log::Phase::Publish);
        // Adaptive fingerprint: while frames keep changing (moving display
        // overlay), a full-frame CRC32 every publish is a wasted pass over
        // ~2 MB. After 3 changed frames, CRC only every 10th publish to
        // re-arm static detection; skipped frames get a unique hash so
        // they always upload. Static detection itself is unchanged.
        self.publish_tick = self.publish_tick.wrapping_add(1);
        let hash = if self.changed_streak >= 3 && self.publish_tick % 10 != 0 {
            ((image.size[0] as u64) << 48)
                | ((image.size[1] as u64) << 32)
                | (1u64 << 47)
                | (self.publish_tick & 0xffff_ffff)
        } else {
            preview_frame_fingerprint(&image)
        };
        let preview = preview_gen.filter(|&g| self.preview != Some((g, hash)));
        let program = program_gen.filter(|&g| self.program != Some((g, hash)));
        if preview.is_none() && program.is_none() {
            self.changed_streak = 0;
            // Unchanged screen: keep the buffer for the next frame.
            recycle_frame_buffer(image.pixels);
            return false;
        }
        self.changed_streak = self.changed_streak.saturating_add(1);
        let image = Arc::new(image);
        let mut pending = lock_or_recover(frames);
        // The panes share immutable pixels, not texture handles: transitions
        // can still retain one outgoing texture independently of the other.
        if let Some(g) = program {
            self.program = Some((g, hash));
            if preview.is_none() {
                recycle_frame(pending.program.replace((g, image)));
                return true;
            }
            recycle_frame(pending.program.replace((g, image.clone())));
        }
        if let Some(g) = preview {
            self.preview = Some((g, hash));
            recycle_frame(pending.preview.replace((g, image)));
        }
        true
    }
}

enum CacheCommand {
    Invalidate(String),
    ReleaseIdle,
}

const WORKING_SET_TRIM_COOLDOWN: Duration = Duration::from_secs(60);

fn should_trim_working_set(last_trim: Option<Instant>, now: Instant, cooldown: Duration) -> bool {
    last_trim.is_none_or(|prev| now.saturating_duration_since(prev) >= cooldown)
}

#[derive(Default)]
struct WorkerMailbox {
    pending_job: Option<PreviewJob>,
    commands: Vec<CacheCommand>,
    closed: bool,
}

impl WorkerMailbox {
    fn queue_latest(&mut self, mut job: PreviewJob) -> Option<PreviewJob> {
        if let Some(old) = &self.pending_job {
            job.capture_at = job.capture_at.min(old.capture_at);
        }
        self.pending_job.replace(job)
    }
}

enum WorkerWake {
    Job(PreviewJob, Vec<CacheCommand>),
    Commands(Vec<CacheCommand>),
    Timeout,
    Closed,
}

fn wait_worker_mailbox(mailbox: &(Mutex<WorkerMailbox>, Condvar), timeout: Duration) -> WorkerWake {
    let (lock, cvar) = mailbox;
    let deadline = Instant::now() + timeout;
    let mut guard = lock_or_recover(lock);
    loop {
        if guard.closed {
            return WorkerWake::Closed;
        }
        // Leave future jobs in the single slot so replacements can inherit the
        // earlier deadline and commands can interrupt even a long capture wait.
        let now = Instant::now();
        let due = guard.pending_job.as_ref().map(|job| job.capture_at);
        if due.is_some_and(|at| at <= now)
            && let Some(job) = guard.pending_job.take()
        {
            return WorkerWake::Job(job, std::mem::take(&mut guard.commands));
        }
        if !guard.commands.is_empty() {
            return WorkerWake::Commands(std::mem::take(&mut guard.commands));
        }
        if now >= deadline {
            return WorkerWake::Timeout;
        }
        let wake = due.map_or(deadline, |at| at.min(deadline));
        (guard, _) = cvar
            .wait_timeout(guard, wake.saturating_duration_since(now))
            .unwrap_or_else(|e| e.into_inner());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SteadyJobKey {
    pub(super) surface: Option<PreviewSurface>,
    pub(super) preview_gen: u64,
    pub(super) program_gen: u64,
    pub(super) target_phys_size: Option<(u32, u32)>,
    pub(super) interval_ms: u64,
    pub(super) output_active: bool,
    pub(super) program_tag: u8,
}

#[cfg(windows)]
const STEADY_JOB_MAX_STALE: Duration = Duration::from_secs(1);

// Advance on the original clock. Skip missed slots instead of accumulating
// processing time or issuing a burst of catch-up reads.
#[cfg(windows)]
fn next_surface_tick(due: Instant, now: Instant, period: Duration) -> Instant {
    if now < due {
        return due;
    }
    let late = now.duration_since(due);
    if late >= Duration::from_secs(1) {
        return now + period;
    }
    due + period * (1 + (late.as_nanos() / period.as_nanos()) as u32)
}

#[cfg(windows)]
#[test]
fn surface_clock_keeps_phase_after_refresh_and_late_frames() {
    let due = Instant::now() + Duration::from_millis(10);
    let period = Duration::from_secs_f64(1.0 / 60.0);
    assert_eq!(
        next_surface_tick(due, due - Duration::from_millis(2), period),
        due
    );
    assert_eq!(
        next_surface_tick(due, due + Duration::from_millis(22), period),
        due + period * 2
    );
    assert_eq!(next_surface_tick(due, due, period), due + period);
}

#[cfg(windows)]
struct SteadySurfaceJob {
    job: PreviewJob,
    refreshed_at: Instant,
    next_tick: Instant,
}

pub(in crate::app) struct PreviewWorker {
    pub(in crate::app) monitor: Option<MemoryGuard>,
    pub(in crate::app) metrics: Arc<PreviewMetrics>,
    mailbox: Arc<(Mutex<WorkerMailbox>, Condvar)>,
    paused: Arc<AtomicBool>,
    steady_active: Arc<AtomicBool>,
    current_preview_gen: Arc<AtomicU64>,
    current_program_gen: Arc<AtomicU64>,
    last_steady_submit: Mutex<Option<(SteadyJobKey, Instant)>>,
    frames: Arc<Mutex<LatestFrames>>,
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock_or_recover(lock);
        guard.closed = true;
        guard.pending_job = None;
        cvar.notify_all();
    }
}

impl PreviewWorker {
    pub(in crate::app) fn memory_constrained(&self) -> bool {
        self.monitor
            .as_ref()
            .is_some_and(|m| m.pressure() != Pressure::Normal)
    }

    pub(in crate::app) fn surface_steady_active(&self) -> bool {
        self.steady_active.load(Ordering::Acquire)
    }

    pub(super) fn should_submit_steady(
        &self,
        key: SteadyJobKey,
        now: Instant,
        refresh_interval: Duration,
    ) -> bool {
        let guard = lock_or_recover(&self.last_steady_submit);
        match *guard {
            Some((prev_key, at)) if prev_key == key => {
                now.saturating_duration_since(at) >= refresh_interval
            }
            _ => true,
        }
    }

    pub(super) fn mark_steady_submitted(&self, key: SteadyJobKey, now: Instant) {
        *lock_or_recover(&self.last_steady_submit) = Some((key, now));
    }

    pub(in crate::app) fn take_frames(
        &self,
        preview: u64,
        program: u64,
    ) -> (Option<Frame>, Option<Frame>) {
        self.current_preview_gen.store(preview, Ordering::Release);
        self.current_program_gen.store(program, Ordering::Release);
        let pending = std::mem::take(&mut *lock_or_recover(&self.frames));
        pending.current(preview, program)
    }

    pub(in crate::app) fn invalidate_image(&self, path: &str) {
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock_or_recover(lock);
        guard
            .commands
            .push(CacheCommand::Invalidate(path.to_owned()));
        cvar.notify_one();
    }

    pub(in crate::app) fn release_idle_cache(&self) {
        self.pause();
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock_or_recover(lock);
        guard.pending_job = None;
        if !guard
            .commands
            .iter()
            .any(|cmd| matches!(cmd, CacheCommand::ReleaseIdle))
        {
            guard.commands.push(CacheCommand::ReleaseIdle);
        }
        cvar.notify_one();
    }

    pub(super) fn submit(&self, job: PreviewJob) {
        self.current_preview_gen
            .store(job.preview_gen, Ordering::Release);
        self.current_program_gen
            .store(job.program_gen, Ordering::Release);
        self.paused.store(false, Ordering::Release);
        let (lock, cvar) = &*self.mailbox;
        let mut guard = lock_or_recover(lock);
        // Keep the freshest scene, but never postpone a previously scheduled capture.
        let old = guard.queue_latest(job);
        drop(guard);
        cvar.notify_one();
        if old.is_some() && self.metrics.enabled.load(Ordering::Relaxed) {
            self.metrics.replaced.fetch_add(1, Ordering::Relaxed);
        }
        drop(old);
    }

    pub(super) fn pause(&self) {
        if !self.paused.swap(true, Ordering::AcqRel) {
            let (lock, cvar) = &*self.mailbox;
            let cancelled = lock_or_recover(lock).pending_job.take();
            cvar.notify_one();
            drop(cancelled);
        }
        self.steady_active.store(false, Ordering::Release);
        *lock_or_recover(&self.last_steady_submit) = None;
    }
}

pub(in crate::app) fn spawn_preview_worker(
    mut cache: PreviewImageCache,
    monitor: Option<MemoryGuard>,
    tx: mpsc::Sender<WorkerMsg>,
    egui_ctx: egui::Context,
) -> PreviewWorker {
    let mailbox = Arc::new((Mutex::new(WorkerMailbox::default()), Condvar::new()));
    let frames = Arc::new(Mutex::new(LatestFrames::default()));
    let worker = PreviewWorker {
        monitor: monitor.clone(),
        metrics: Arc::default(),
        mailbox: mailbox.clone(),
        frames: frames.clone(),
        paused: Arc::new(AtomicBool::new(false)),
        steady_active: Arc::new(AtomicBool::new(false)),
        current_preview_gen: Arc::new(AtomicU64::new(0)),
        current_program_gen: Arc::new(AtomicU64::new(0)),
        last_steady_submit: Mutex::new(None),
    };
    let metrics = worker.metrics.clone();
    let paused = worker.paused.clone();
    let steady_active = worker.steady_active.clone();
    let current_preview_gen = worker.current_preview_gen.clone();
    let current_program_gen = worker.current_program_gen.clone();
    let _ = thread::Builder::new()
        .name("ttl-preview-worker".into())
        .spawn(move || {
            // Keep the default priority: a below-normal frame pump is starved by a game
            // that saturates every core, which shows up as stuttering monitor preview.
            let mut snapshots = None;
            let mut output = PreviewOutput::default();
            type BoundsCacheVal = ((i32, i32, i32, i32), (u32, u32, u32, u32, u32, u32));
            let mut last_browser_bounds: HashMap<String, BoundsCacheVal> = HashMap::new();
            #[cfg(windows)]
            let mut reader = surface::SurfaceReader::default();
            #[cfg(windows)]
            let mut steady_job: Option<SteadySurfaceJob> = None;
            let mut bounds_generation = None;
            let mut previous = Pressure::Normal;
            let cores = thread::available_parallelism().map_or(0, |n| n.get());
            let mut next_trim = Instant::now();
            use studio_core::diagnostic_log::{Phase, render_phase};
            let mut last_ws_trim: Option<Instant> = None;
            loop {
                #[cfg(windows)]
                if let Some(steady) = &steady_job {
                    let gen_changed = current_preview_gen.load(Ordering::Acquire)
                        != steady.job.preview_gen
                        || current_program_gen.load(Ordering::Acquire) != steady.job.program_gen;
                    // A slow idle cadence (1 FPS) refreshes the steady job
                    // only once a second; expiring it at the 1s stale cap
                    // would tear down and rebuild the surface read every
                    // tick. Allow two cadence periods before it is stale.
                    let stale_after = STEADY_JOB_MAX_STALE.max(steady.job.cadence_interval * 2);
                    if paused.load(Ordering::Acquire)
                        || gen_changed
                        || steady.refreshed_at.elapsed() > stale_after
                    {
                        steady_job = None;
                        steady_active.store(false, Ordering::Release);
                    }
                }

                #[cfg(windows)]
                let steady_wait = steady_job
                    .as_ref()
                    .map(|s| s.next_tick.saturating_duration_since(Instant::now()));
                #[cfg(not(windows))]
                let steady_wait: Option<Duration> = None;

                // Even a minimized editor can age out unused assets. Cache commands wake
                // the worker immediately instead of waiting for the 2-second idle timeout.
                render_phase(Phase::Waiting);
                let (job, pending_commands, steady_tick) = if let Some(wait) = steady_wait {
                    match wait_worker_mailbox(&mailbox, wait) {
                        WorkerWake::Job(job, cmds) => (Some(job), cmds, false),
                        WorkerWake::Commands(cmds) => (None, cmds, false),
                        WorkerWake::Closed => break,
                        WorkerWake::Timeout => (None, Vec::new(), true),
                    }
                } else {
                    match wait_worker_mailbox(&mailbox, Duration::from_secs(2)) {
                        WorkerWake::Job(job, cmds) => (Some(job), cmds, false),
                        WorkerWake::Commands(cmds) => (None, cmds, false),
                        WorkerWake::Closed => break,
                        WorkerWake::Timeout => {
                            #[cfg(windows)]
                            {
                                render_phase(Phase::Release);
                                reader = surface::SurfaceReader::default();
                                steady_job = None;
                            }
                            steady_active.store(false, Ordering::Release);
                            snapshots = None;
                            if paused.load(Ordering::Acquire) {
                                crate::win_preview::clear_frame_buffers();
                                last_browser_bounds.clear();
                                last_browser_bounds.shrink_to_fit();
                            }
                            (None, Vec::new(), false)
                        }
                    }
                };
                render_phase(Phase::Compose);
                for command in pending_commands {
                    match command {
                        CacheCommand::Invalidate(path) => cache.invalidate_path(&path),
                        CacheCommand::ReleaseIdle => {
                            if paused.load(Ordering::Acquire) {
                                #[cfg(windows)]
                                {
                                    reader.release_textures();
                                    steady_job = None;
                                }
                                steady_active.store(false, Ordering::Release);
                                snapshots = None;
                                {
                                    let dropped = std::mem::take(&mut *lock_or_recover(&frames));
                                    drop(dropped);
                                }
                                cache.trim_memory();
                                last_browser_bounds.clear();
                                last_browser_bounds.shrink_to_fit();
                                trim_process_working_set();
                                last_ws_trim = Some(Instant::now());
                            }
                        }
                    }
                }
                let pressure = monitor
                    .as_ref()
                    .map_or(Pressure::Normal, MemoryGuard::pressure);
                // Age out stale scene variants even when Windows still has free RAM.
                let now = Instant::now();
                if pressure != previous || now >= next_trim {
                    let pressured = pressure != Pressure::Normal;
                    cache.trim_inactive(pressured);
                    if pressured {
                        if last_browser_bounds.is_empty() {
                            last_browser_bounds.shrink_to_fit();
                        }
                        if should_trim_working_set(last_ws_trim, now, WORKING_SET_TRIM_COOLDOWN) {
                            trim_process_working_set();
                            last_ws_trim = Some(now);
                        }
                    }
                    next_trim = now
                        + Duration::from_secs(if pressure == Pressure::Normal { 30 } else { 10 });
                }
                previous = pressure;

                #[cfg(windows)]
                if steady_tick {
                    if let Some(steady) = &mut steady_job {
                        let gen_changed = current_preview_gen.load(Ordering::Acquire)
                            != steady.job.preview_gen
                            || current_program_gen.load(Ordering::Acquire)
                                != steady.job.program_gen;
                        let stale_after = STEADY_JOB_MAX_STALE.max(steady.job.cadence_interval * 2);
                        if paused.load(Ordering::Acquire)
                            || gen_changed
                            || steady.refreshed_at.elapsed() > stale_after
                        {
                            steady_job = None;
                            steady_active.store(false, Ordering::Release);
                            continue;
                        }
                        let interval = steady.job.cadence_interval.max(Duration::from_millis(8));
                        let now = Instant::now();
                        steady.next_tick = next_surface_tick(steady.next_tick, now, interval);
                        let target = steady.job.snapshot_target();
                        reader.configure(&metrics, target, interval);
                        match reader.try_frame(target.surface, target.size) {
                            surface::SurfaceRead::Frame(image) => {
                                let single = matches!(steady.job.program, ProgramPreview::Single);
                                let shared = matches!(steady.job.program, ProgramPreview::Shared);
                                let published = output.publish(
                                    &frames,
                                    image,
                                    (single || shared).then_some(steady.job.preview_gen),
                                    (!single).then_some(steady.job.program_gen),
                                );
                                if published {
                                    egui_ctx.request_repaint();
                                }
                            }
                            surface::SurfaceRead::Pending => {}
                            surface::SurfaceRead::Unavailable => {
                                steady_job = None;
                                steady_active.store(false, Ordering::Release);
                            }
                        }
                    }
                    continue;
                }
                #[cfg(not(windows))]
                let _ = (steady_tick, &current_preview_gen, &current_program_gen);

                let Some(mut job) = job else { continue };
                if paused.load(Ordering::Acquire) {
                    #[cfg(windows)]
                    {
                        steady_job = None;
                    }
                    steady_active.store(false, Ordering::Release);
                    continue;
                }
                // A new scene may have arrived while waiting for the capture deadline.
                if current_preview_gen.load(Ordering::Acquire) != job.preview_gen
                    || current_program_gen.load(Ordering::Acquire) != job.program_gen
                {
                    continue;
                }
                job.limit_for_machine(cores);
                job.limit_for_pressure(pressure);
                // A periodic keepalive must not restart the frame clock or
                // perform an extra read between two scheduled frames.
                #[cfg(windows)]
                let keep_clock = steady_job.as_ref().is_some_and(|current| {
                    job.is_shared_surface_fast_path()
                        && current.job.snapshot_target() == job.snapshot_target()
                        && current.job.preview_gen == job.preview_gen
                        && current.job.program_gen == job.program_gen
                        && current.job.cadence_interval == job.cadence_interval
                        && current.job.output_active == job.output_active
                        && std::mem::discriminant(&current.job.program)
                            == std::mem::discriminant(&job.program)
                });
                #[cfg(not(windows))]
                let keep_clock = false;
                #[cfg(windows)]
                if !keep_clock {
                    reader.configure(&metrics, job.snapshot_target(), job.cadence_interval);
                }
                let mut sent_any = false;
                let single = matches!(job.program, ProgramPreview::Single);
                let shared = matches!(job.program, ProgramPreview::Shared);
                cache.idle_offline = job.idle_offline;
                if !keep_clock
                    && let Some(image) = job.compose_on_air(
                        &mut cache,
                        &mut snapshots,
                        #[cfg(windows)]
                        &mut reader,
                    )
                {
                    sent_any |= output.publish(
                        &frames,
                        image,
                        (single || shared).then_some(job.preview_gen),
                        (!single).then_some(job.program_gen),
                    );
                }
                if !single
                    && !shared
                    && !job.layers.is_empty()
                    && let Some(frame) = compose_local_obs_preview(
                        job.canvas_w,
                        job.canvas_h,
                        &job.layers,
                        &mut cache,
                        job.target_phys_size,
                        job.fast_scale,
                        Some(&job.userdata_dir),
                    )
                {
                    sent_any |= output.publish(&frames, frame.image, Some(job.preview_gen), None);
                }
                // A deleted browser must not leave its id in this worker forever.
                let generation = (job.preview_gen, job.program_gen);
                if bounds_generation != Some(generation) {
                    last_browser_bounds.clear();
                    bounds_generation = Some(generation);
                }
                let extra = match &job.program {
                    ProgramPreview::Separate(layers) => layers.as_slice(),
                    _ => &[],
                };
                let mut browsers = job
                    .layers
                    .iter()
                    .chain(extra)
                    .filter(|l| {
                        l.visible && l.kind == LayerKind::Browser && browser_auto_fit_enabled(l)
                    })
                    .peekable();
                if !job.is_dragging && browsers.peek().is_some() {
                    let mut changed_bounds = Vec::new();
                    for layer in browsers {
                        let path = browser_frame_latest_path(&job.userdata_dir, &layer.id);
                        let path_str = path.to_string_lossy();
                        if let Some(b) = cache.visible_content_bounds(path_str.as_ref()) {
                            let crop_key = (
                                layer.crop_left.round() as i32,
                                layer.crop_top.round() as i32,
                                layer.crop_right.round() as i32,
                                layer.crop_bottom.round() as i32,
                            );
                            if last_browser_bounds.get(&layer.id) != Some(&(crop_key, b)) {
                                last_browser_bounds.insert(layer.id.clone(), (crop_key, b));
                                changed_bounds.push(BrowserContentBounds {
                                    layer_id: layer.id.clone(),
                                    img_w: b.0,
                                    img_h: b.1,
                                    min_x: b.2,
                                    min_y: b.3,
                                    max_x: b.4,
                                    max_y: b.5,
                                });
                            }
                        }
                    }
                    if !changed_bounds.is_empty() {
                        let _ = tx.send(WorkerMsg::BrowserContentBoundsReady(changed_bounds));
                        sent_any = true;
                    }
                }

                let repaint = job.repaint_on_publish;
                #[cfg(windows)]
                if job.is_shared_surface_fast_path()
                    && reader.is_open()
                    && !paused.load(Ordering::Acquire)
                {
                    let interval = job.cadence_interval.max(Duration::from_millis(8));
                    let now = Instant::now();
                    let due = steady_job
                        .as_ref()
                        .filter(|_| keep_clock)
                        .map_or(job.capture_at, |s| s.next_tick);
                    steady_job = Some(SteadySurfaceJob {
                        refreshed_at: now,
                        next_tick: if keep_clock {
                            due
                        } else {
                            next_surface_tick(due, now, interval)
                        },
                        job,
                    });
                    steady_active.store(true, Ordering::Release);
                } else {
                    steady_job = None;
                    steady_active.store(false, Ordering::Release);
                }

                if sent_any && repaint {
                    egui_ctx.request_repaint();
                }
            }
        });
    worker
}

#[cfg(test)]
fn next_frames(worker: &PreviewWorker) -> LatestFrames {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let frames = std::mem::take(&mut *worker.frames.lock().unwrap());
        if frames.preview.is_some() || frames.program.is_some() {
            return frames;
        }
        assert!(Instant::now() < deadline, "no preview frame received");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn empty_preview_keeps_program_moving_in_both_orientations() {
    let (tx, _rx) = mpsc::channel();
    let mut cache = PreviewImageCache::default();
    let colors = [[19, 190, 71, 255], [200, 110, 77, 255]];
    for (i, rgba) in colors.into_iter().enumerate() {
        cache.put_original(
            format!("mem://program{i}"),
            image::RgbaImage::from_pixel(64, 64, image::Rgba(rgba)),
        );
    }
    let worker = spawn_preview_worker(cache, None, tx, egui::Context::default());
    for (w, h) in [(160, 90), (90, 160)] {
        for (i, rgba) in colors.into_iter().enumerate() {
            let layer = ObsLayer {
                kind: LayerKind::Image,
                image_path: format!("mem://program{i}"),
                width: w as f32,
                height: h as f32,
                ..Default::default()
            };
            worker.pause();
            worker.submit(PreviewJob {
                capture_at: Instant::now(),
                cadence_interval: Duration::from_millis(16),
                repaint_on_publish: true,
                preview_gen: 1,
                program_gen: 2,
                canvas_w: w,
                canvas_h: h,
                target_phys_size: None,
                surface: None,
                userdata_dir: PathBuf::new(),
                layers: Vec::new(),
                program: ProgramPreview::Separate(vec![layer]),
                output_active: false,
                idle_offline: false,
                awaiting_scene: false,
                allow_mediasdk_snapshot: true,
                fast_scale: true,
                is_dragging: false,
                client_opt: None,
            });
            let pending = next_frames(&worker);
            assert!(pending.preview.is_none());
            let (scene_gen, image) = pending.program.unwrap();
            assert_eq!(scene_gen, 2);
            assert_eq!(image.size, [w as usize, h as usize]);
            assert_eq!(image.pixels.last().unwrap().to_array(), rgba);
        }
    }
}

#[test]
fn shared_program_refreshes_after_preview_switch_even_for_a_static_frame() {
    let frames = Mutex::new(LatestFrames::default());
    let mut output = PreviewOutput::default();
    let frame = || ColorImage::new([90, 160], Color32::BLUE);
    output.publish(&frames, frame(), Some(1), Some(2));
    let (preview, program) = std::mem::take(&mut *frames.lock().unwrap()).current(1, 2);
    assert!(Arc::ptr_eq(&preview.unwrap(), &program.unwrap()));
    output.publish(&frames, frame(), Some(1), Some(3));
    let (preview, program) = frames.into_inner().unwrap().current(1, 3);
    assert!(preview.is_none());
    assert_eq!(program.unwrap().pixels[0], Color32::BLUE);
}

#[test]
fn slow_ui_displays_latest_frame_and_rejects_a_superseded_scene() {
    let frames = Mutex::new(LatestFrames::default());
    let mut output = PreviewOutput::default();
    let image = |value| ColorImage::new([8, 8], Color32::from_gray(value));
    output.publish(&frames, image(0), Some(4), Some(7));
    for value in 1..=100 {
        output.publish(&frames, image(value), Some(4), None);
    }
    let (preview, program) = frames.into_inner().unwrap().current(4, 8);
    assert_eq!(preview.unwrap().pixels[0], Color32::from_gray(100));
    assert!(program.is_none());
}

#[test]
fn critical_pressure_only_downscales_the_editor_and_preserves_a_smaller_eco_target() {
    for (w, h) in [(1920, 1080), (1080, 1920)] {
        let make_job = |target| PreviewJob {
            capture_at: Instant::now(),
            cadence_interval: Duration::from_millis(16),
            repaint_on_publish: true,
            preview_gen: 1,
            program_gen: 2,
            canvas_w: w,
            canvas_h: h,
            target_phys_size: Some(target),
            surface: None,
            userdata_dir: PathBuf::new(),
            layers: Vec::new(),
            program: ProgramPreview::OnAirOnly,
            output_active: false,
            idle_offline: false,
            awaiting_scene: false,
            allow_mediasdk_snapshot: true,
            fast_scale: false,
            is_dragging: false,
            client_opt: None,
        };
        let full = (w as u32, h as u32);
        for pressure in [Pressure::High, Pressure::Critical, Pressure::Normal] {
            let mut job = make_job(full);
            job.limit_for_pressure(pressure);
            let expected = match pressure {
                Pressure::Critical => (full.0 / 2, full.1 / 2),
                Pressure::High => (full.0 * 2 / 3, full.1 * 2 / 3),
                Pressure::Normal => full,
            };
            assert_eq!(job.snapshot_target().size, expected);
            assert_eq!((job.canvas_w, job.canvas_h), (w, h));
        }
        let mut mailbox = WorkerMailbox::default();
        let original = make_job(full);
        let due = original.capture_at;
        mailbox.queue_latest(original);
        let mut newer = make_job(full);
        newer.preview_gen = 44;
        newer.capture_at = due + Duration::from_millis(50);
        assert_eq!(mailbox.queue_latest(newer).unwrap().preview_gen, 1);
        let latest = mailbox.pending_job.take().unwrap();
        assert_eq!(latest.preview_gen, 44);
        assert_eq!(latest.capture_at, due);
        let eco = (full.0 / 3, full.1 / 3);
        let mut job = make_job(eco);
        job.limit_for_pressure(Pressure::Critical);
        assert_eq!(job.snapshot_target().size, eco);
    }
}

#[test]
fn unavailable_capture_does_not_freeze_or_discard_other_sources() {
    let (tx, _rx) = mpsc::channel();
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://visible".into(),
        image::RgbaImage::from_pixel(64, 64, image::Rgba([7, 210, 60, 255])),
    );
    let worker = spawn_preview_worker(cache, None, tx, egui::Context::default());
    for (generation, visible) in [(1, true), (2, false), (3, true)] {
        let layers = vec![
            ObsLayer {
                kind: LayerKind::Window,
                payload: json!({"hwnd":"0"}),
                ..Default::default()
            },
            ObsLayer {
                kind: LayerKind::Image,
                image_path: "mem://visible".into(),
                visible,
                ..Default::default()
            },
        ];
        worker.submit(PreviewJob {
            capture_at: Instant::now(),
            cadence_interval: Duration::from_millis(16),
            repaint_on_publish: true,
            preview_gen: generation,
            program_gen: 0,
            canvas_w: 160,
            canvas_h: 90,
            target_phys_size: Some((160, 90)),
            surface: None,
            userdata_dir: PathBuf::new(),
            layers,
            program: ProgramPreview::Single,
            output_active: false,
            idle_offline: false,
            awaiting_scene: false,
            allow_mediasdk_snapshot: true,
            fast_scale: true,
            is_dragging: false,
            client_opt: None,
        });
        let (scene_gen, image) = next_frames(&worker).preview.unwrap();
        assert_eq!(scene_gen, generation);
        assert_eq!(
            image.pixels[0].to_array(),
            if visible {
                [7, 210, 60, 255]
            } else {
                [11, 13, 17, 255]
            }
        );
    }
}
pub(in crate::app) fn spawn_audio_peaks_worker(
    inflight: Arc<AtomicBool>,
    tx: mpsc::Sender<WorkerMsg>,
) -> mpsc::SyncSender<Arc<BridgeClient>> {
    let (req_tx, req_rx) = mpsc::sync_channel::<Arc<BridgeClient>>(1);
    let _ = thread::Builder::new()
        .name("ttl-peaks-worker".into())
        .spawn(move || {
            let mut prev_nonzero = false;
            while let Ok(client) = req_rx.recv() {
                if let Ok(res) = client.call(
                    "mediasdk.getAudioPeaks",
                    json!({}),
                    Duration::from_millis(900),
                ) && let Some(obj) = res.get("peaks").and_then(Value::as_object)
                {
                    let mut map = HashMap::with_capacity(obj.len());
                    let mut any_nonzero = false;
                    for (k, v) in obj {
                        let l = v
                            .get(0)
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0) as f32;
                        let r = v
                            .get(1)
                            .and_then(Value::as_f64)
                            .unwrap_or(l as f64)
                            .clamp(0.0, 1.0) as f32;
                        if l > 0.0005 || r > 0.0005 {
                            any_nonzero = true;
                        }
                        map.insert(k.clone(), [l, r]);
                    }
                    if any_nonzero || prev_nonzero {
                        let _ = tx.send(WorkerMsg::AudioPeaksUpdated(map));
                    }
                    prev_nonzero = any_nonzero;
                }
                inflight.store(false, Ordering::SeqCst);
            }
        });
    req_tx
}

pub(in crate::app) struct ImageRequest {
    pub client: Option<Arc<BridgeClient>>,
    pub url: String,
    pub fallbacks: Vec<String>,
    pub gift_cache: Option<PathBuf>,
}

fn cached_gift(
    cache: &Path,
    url: &str,
    fetch: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<ColorImage> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    // Renewed signatures on the same CDN asset must not force another download.
    let mut hash = DefaultHasher::new();
    url.split('?').next()?.hash(&mut hash);
    let file = cache.join(format!("{:016x}.img", hash.finish()));
    if let Ok(bytes) = std::fs::read(&file)
        && let Some(image) = decode_avatar_bytes_to_color_image(&bytes)
    {
        return Some(image);
    }
    let bytes = fetch()?;
    let image = decode_avatar_bytes_to_color_image(&bytes)?;
    if std::fs::create_dir_all(cache).is_ok() {
        let _ = std::fs::write(file, bytes);
    }
    Some(image)
}

#[test]
fn gift_cache_skips_download_on_reopen_and_does_not_cache_invalid_images() {
    let dir = std::env::temp_dir().join(next_unique_id("gift_cache"));
    let url = "https://p16-webcast.tiktokcdn.com/img/rose.webp";
    assert!(cached_gift(&dir, url, || Some(vec![0, 1, 2])).is_none());
    assert!(!dir.exists());
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(3, 3, image::Rgba([7, 30, 45, 255]))
        .write_to(&mut bytes, image::ImageFormat::WebP)
        .unwrap();
    let first = cached_gift(&dir, url, || Some(bytes.into_inner())).unwrap();
    let offline = cached_gift(&dir, &format!("{url}?expires=123"), || {
        panic!("already cached")
    })
    .unwrap();
    assert_eq!(first.pixels, offline.pixels);
    assert_eq!(offline.pixels[0].to_array(), [7, 30, 45, 255]);
    std::fs::remove_dir_all(dir).unwrap();
}

pub(in crate::app) fn spawn_avatar_worker(
    tx: mpsc::Sender<WorkerMsg>,
    egui_ctx: egui::Context,
) -> mpsc::SyncSender<ImageRequest> {
    let (req_tx, req_rx) = mpsc::sync_channel::<ImageRequest>(96);
    let shared_rx = Arc::new(std::sync::Mutex::new(req_rx));
    for idx in 0..3 {
        let worker_rx = Arc::clone(&shared_rx);
        let worker_tx = tx.clone();
        let worker_ctx = egui_ctx.clone();
        let _ = thread::Builder::new()
            .name(format!("ttl-avatar-worker-{idx}"))
            .spawn(move || {
                set_current_thread_below_normal();
                loop {
                    let next_item = lock_or_recover(&worker_rx).recv().ok();
                    let Some(ImageRequest {
                        client,
                        url,
                        fallbacks,
                        gift_cache,
                    }) = next_item
                    else {
                        break;
                    };
                    let fetch = || {
                        let res = client
                            .as_ref()?
                            .call(
                                "im.fetchAvatar",
                                json!({"url":url,"fallbackUrls":fallbacks}),
                                Duration::from_millis(12_000),
                            )
                            .ok()?;
                        if !res["ok"].as_bool()? {
                            return None;
                        }
                        decode_base64_bytes(res["pngBase64"].as_str()?)
                    };
                    let image = if let Some(cache) = gift_cache {
                        cached_gift(&cache, &url, fetch)
                    } else {
                        fetch().and_then(|bytes| decode_avatar_bytes_to_color_image(&bytes))
                    };
                    let response = if client.is_none() && image.is_none() {
                        WorkerMsg::GiftCacheMiss(url)
                    } else {
                        WorkerMsg::AvatarLoaded { url, image }
                    };
                    let _ = worker_tx.send(response);
                    worker_ctx.request_repaint();
                }
            });
    }
    req_tx
}

#[test]
fn small_machines_get_a_smaller_editor_preview() {
    assert_eq!(preview_cap_for_cores(2), Some(960));
    assert_eq!(preview_cap_for_cores(4), Some(1280));
    assert_eq!(preview_cap_for_cores(8), None);
    assert_eq!(preview_cap_for_cores(0), None);
}

#[test]
fn program_never_simulates_a_live_overlay_when_sdk_is_missing() {
    let mut cache = PreviewImageCache::default();
    cache.put_original(
        "mem://logo".into(),
        image::RgbaImage::from_pixel(64, 64, image::Rgba([7, 210, 60, 255])),
    );
    let mut job = PreviewJob {
        capture_at: Instant::now(),
        cadence_interval: Duration::from_millis(16),
        repaint_on_publish: false,
        preview_gen: 1,
        program_gen: 1,
        canvas_w: 160,
        canvas_h: 90,
        target_phys_size: Some((160, 90)),
        surface: None,
        userdata_dir: PathBuf::new(),
        layers: vec![ObsLayer {
            kind: LayerKind::Image,
            image_path: "mem://logo".into(),
            visible: true,
            ..Default::default()
        }],
        program: ProgramPreview::Single,
        output_active: true,
        idle_offline: false,
        awaiting_scene: false,
        allow_mediasdk_snapshot: true,
        fast_scale: true,
        is_dragging: false,
        client_opt: None,
    };
    let mut snapshots = None;
    #[cfg(windows)]
    let mut reader = surface::SurfaceReader::default();
    let mut frame = |j: &PreviewJob| {
        j.compose_on_air(
            &mut cache,
            &mut snapshots,
            #[cfg(windows)]
            &mut reader,
        )
    };
    assert!(frame(&job).is_none());
    job.output_active = false;
    assert!(frame(&job).is_some());
}

#[cfg(windows)]
#[test]
fn live_surface_fast_path_stays_active_during_scene_sync_inflight() {
    let dummy_surface = PreviewSurface {
        pid: 1,
        handle: 1,
        serial: 1,
    };
    let job = PreviewJob {
        capture_at: Instant::now(),
        cadence_interval: Duration::from_millis(33),
        repaint_on_publish: true,
        preview_gen: 2,
        program_gen: 2,
        canvas_w: 1920,
        canvas_h: 1080,
        target_phys_size: Some((960, 540)),
        surface: Some(dummy_surface),
        userdata_dir: PathBuf::new(),
        layers: Vec::new(),
        program: ProgramPreview::Single,
        output_active: true,
        idle_offline: false,
        awaiting_scene: true,
        allow_mediasdk_snapshot: true,
        fast_scale: true,
        is_dragging: false,
        client_opt: None,
    };
    assert!(job.is_shared_surface_fast_path());

    // Offline awaiting_scene without client must not claim the fast path.
    let offline_syncing = PreviewJob {
        output_active: false,
        ..job
    };
    assert!(!offline_syncing.is_shared_surface_fast_path());
}

#[test]
fn steady_submit_throttles_unchanged_config_and_resets_on_pause_or_change() {
    let (tx, _rx) = mpsc::channel();
    let worker = spawn_preview_worker(
        PreviewImageCache::default(),
        None,
        tx,
        egui::Context::default(),
    );
    let key = SteadyJobKey {
        surface: None,
        preview_gen: 1,
        program_gen: 1,
        target_phys_size: Some((960, 540)),
        interval_ms: 33,
        output_active: true,
        program_tag: 0,
    };
    let t0 = Instant::now();
    let refresh = Duration::from_millis(250);
    assert!(worker.should_submit_steady(key, t0, refresh));
    worker.mark_steady_submitted(key, t0);
    assert!(!worker.should_submit_steady(key, t0 + Duration::from_millis(100), refresh));
    assert!(worker.should_submit_steady(key, t0 + Duration::from_millis(260), refresh));

    // Any key change (e.g. scene generation bump or resize) submits immediately.
    let changed = SteadyJobKey {
        preview_gen: 2,
        ..key
    };
    assert!(worker.should_submit_steady(changed, t0 + Duration::from_millis(10), refresh));

    // Pause clears steady state so resume submits immediately.
    worker.pause();
    assert!(!worker.surface_steady_active());
    assert!(worker.should_submit_steady(key, t0 + Duration::from_millis(10), refresh));
}

#[test]
fn working_set_trim_cooldown_prevents_thrashing() {
    let t0 = Instant::now();
    assert!(should_trim_working_set(None, t0, WORKING_SET_TRIM_COOLDOWN));
    assert!(!should_trim_working_set(
        Some(t0),
        t0 + Duration::from_secs(59),
        WORKING_SET_TRIM_COOLDOWN,
    ));
    assert!(should_trim_working_set(
        Some(t0),
        t0 + WORKING_SET_TRIM_COOLDOWN,
        WORKING_SET_TRIM_COOLDOWN,
    ));
}

#[test]
fn future_capture_is_interruptible_and_latest_job_can_run_early() {
    let mailbox = (Mutex::new(WorkerMailbox::default()), Condvar::new());
    let job = |at, generation| PreviewJob {
        capture_at: at,
        cadence_interval: Duration::from_millis(16),
        repaint_on_publish: true,
        preview_gen: generation,
        program_gen: 1,
        canvas_w: 160,
        canvas_h: 90,
        target_phys_size: None,
        surface: None,
        userdata_dir: PathBuf::new(),
        layers: vec![],
        program: ProgramPreview::Single,
        output_active: false,
        idle_offline: false,
        awaiting_scene: false,
        allow_mediasdk_snapshot: false,
        fast_scale: false,
        is_dragging: false,
        client_opt: None,
    };
    let future = Instant::now() + Duration::from_secs(10);
    lock_or_recover(&mailbox.0).queue_latest(job(future, 1));
    assert!(matches!(
        wait_worker_mailbox(&mailbox, Duration::ZERO),
        WorkerWake::Timeout
    ));
    lock_or_recover(&mailbox.0)
        .commands
        .push(CacheCommand::ReleaseIdle);
    assert!(matches!(
        wait_worker_mailbox(&mailbox, Duration::ZERO),
        WorkerWake::Commands(_)
    ));
    let old = lock_or_recover(&mailbox.0).queue_latest(job(Instant::now(), 2));
    assert_eq!(old.unwrap().capture_at, future);
    assert!(
        matches!(wait_worker_mailbox(&mailbox,Duration::ZERO),WorkerWake::Job(j,_) if j.preview_gen == 2)
    );
    let (tx, _) = mpsc::channel();
    let worker = spawn_preview_worker(
        PreviewImageCache::default(),
        None,
        tx,
        egui::Context::default(),
    );
    worker.submit(job(future, 3));
    worker.pause();
    assert!(lock_or_recover(&worker.mailbox.0).pending_job.is_none());
}

#[test]
fn release_idle_cache_wakes_worker_promptly_and_clears_pending_frames() {
    let (tx, _rx) = mpsc::channel();
    let worker = spawn_preview_worker(
        PreviewImageCache::default(),
        None,
        tx,
        egui::Context::default(),
    );
    {
        let mut pending = worker.frames.lock().unwrap();
        pending.preview = Some((1, Arc::new(ColorImage::new([4, 4], Color32::WHITE))));
    }
    let started = Instant::now();
    worker.release_idle_cache();
    let deadline = started + Duration::from_millis(500);
    loop {
        let cleared = worker.frames.lock().unwrap().preview.is_none();
        if cleared {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "ReleaseIdle waited too long instead of waking the preview worker immediately"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!worker.surface_steady_active());
}
