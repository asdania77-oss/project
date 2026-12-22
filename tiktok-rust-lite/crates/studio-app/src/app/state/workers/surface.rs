//! Read the confirmed MediaSDK canvas on the snapshot thread, without a JPEG round trip.
use super::{Color32, ColorImage, PreviewMetrics, PreviewSurface};
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

#[derive(Default)]
struct ReadbackClock {
    scene: Option<(bool, u64)>,
    last: Option<Instant>,
    valid_from: Option<Instant>,
}

impl ReadbackClock {
    fn begin(&mut self, scene: (bool, u64), now: Instant, period: Duration) {
        // Invalidate copies submitted before a scene change or a long interruption.
        // Keep mapping in order so we never overwrite a slot owned by the GPU.
        if self.scene != Some(scene)
            || self.last.is_some_and(|t| {
                now.saturating_duration_since(t) > (period * 3).max(Duration::from_millis(120))
            })
        {
            self.valid_from = Some(now);
        }
        self.scene = Some(scene);
        self.last = Some(now);
    }
}

#[test]
fn scene_change_and_stall_invalidate_queued_copies_but_not_slow_cadence() {
    let mut clock = ReadbackClock::default();
    let now = Instant::now();
    let interval = Duration::from_millis(250);
    clock.begin((false, 1), now, interval);
    clock.begin((false, 1), now + interval, interval);
    assert_eq!(clock.valid_from, Some(now));
    clock.begin((true, 1), now + interval * 2, interval);
    assert_eq!(clock.valid_from, Some(now + interval * 2));
    clock.begin((true, 1), now + interval * 6, interval);
    assert_eq!(clock.valid_from, Some(now + interval * 6));
}
use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAS_STILL_DRAWING, IDXGIAdapter1, IDXGIFactory1,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};
use windows::core::{Interface, Owned};

const STAGING_RING_LEN: usize = 3;

pub(super) enum SurfaceRead {
    Frame(ColorImage),
    /// The GPU has not finished copying any staged slot yet. Keep the last displayed
    /// frame without tearing down the D3D11 device or falling back to JPEG.
    Pending,
    /// The shared texture is missing or hit a real D3D11/handle error.
    Unavailable,
}

#[derive(Default)]
pub(super) struct SurfaceReader {
    clock: ReadbackClock,
    metrics: Option<Arc<PreviewMetrics>>,
    key: Option<PreviewSurface>,
    texture: Option<Texture>,
    retry_at: Option<std::time::Instant>,
    failures: u8,
    // Kept across scene syncs: creating a D3D11 device per new surface is costly
    // and some drivers do not return all of its memory.
    device: Option<Device>,
}

struct Device {
    device: ID3D11Device1,
    context: ID3D11DeviceContext,
}

impl SurfaceReader {
    pub(super) fn configure(
        &mut self,
        metrics: &Arc<PreviewMetrics>,
        target: super::SnapshotTarget,
        period: Duration,
    ) {
        if self.metrics.is_none() {
            self.metrics = Some(metrics.clone());
        }
        self.clock
            .begin((target.program, target.generation), Instant::now(), period);
    }
    pub(super) fn is_open(&self) -> bool {
        self.texture.is_some()
    }

    /// Drops the shared texture, mip chain, and 3-slot staging ring immediately while keeping
    /// the cached D3D11 device so resuming preview avoids recreating driver devices.
    pub(super) fn release_textures(&mut self) {
        let had_texture = self.texture.take().is_some();
        self.key = None;
        self.retry_at = None;
        self.failures = 0;
        if had_texture && let Some(device) = &self.device {
            // SAFETY: immediate context is confined to the preview worker thread; unbinding
            // state and flushing lets the D3D11 driver reclaim dropped mip/staging buffers now.
            unsafe {
                device.context.ClearState();
                device.context.Flush();
            }
        }
    }

    fn ensure_open(&mut self, surface: Option<PreviewSurface>) -> bool {
        if surface.is_none() {
            self.key = None;
            self.texture = None;
            self.retry_at = None;
            self.failures = 0;
            return false;
        }
        // An unsupported device must not trigger adapter enumeration on every frame.
        if self.key != surface
            || self
                .retry_at
                .is_some_and(|at| std::time::Instant::now() >= at)
        {
            self.retry_at = None;
            if self.key != surface {
                self.failures = 0;
            }
            self.key = surface;
            self.texture = None;
            self.texture = surface.and_then(|s| Texture::open(s, &mut self.device));
            // The SDK can publish a handle just before duplication becomes possible.
            // Retry at a bounded rate instead of staying on JPEG until scene switch.
            if surface.is_some() && self.texture.is_none() {
                self.schedule_retry();
            }
        }
        self.texture.is_some()
    }

    /// Non-blocking readback through a 3-slot staging ring with optional GPU mip downscale.
    pub(super) fn try_frame(
        &mut self,
        surface: Option<PreviewSurface>,
        size: (u32, u32),
    ) -> SurfaceRead {
        studio_core::diagnostic_log::render_phase(studio_core::diagnostic_log::Phase::OpenSurface);
        if !self.ensure_open(surface) {
            return SurfaceRead::Unavailable;
        }
        let metrics = self
            .metrics
            .as_deref()
            .filter(|m| m.enabled.load(Ordering::Relaxed));
        let outcome = self
            .texture
            .as_mut()
            .map_or(SurfaceRead::Unavailable, |tex| {
                tex.read_nonblocking(size, self.clock.valid_from, metrics)
            });
        match outcome {
            SurfaceRead::Frame(img) => {
                self.failures = 0;
                SurfaceRead::Frame(img)
            }
            SurfaceRead::Pending => {
                if let Some(m) = metrics {
                    m.gpu_pending.fetch_add(1, Ordering::Relaxed);
                }
                SurfaceRead::Pending
            }
            SurfaceRead::Unavailable => {
                self.texture = None;
                self.device = None;
                // A transient read failure should not force JPEG for the rest of LIVE.
                self.schedule_retry();
                SurfaceRead::Unavailable
            }
        }
    }

    /// Blocking readback used by callers that always require a concrete frame (e.g. Virtual Camera).
    pub(super) fn frame(
        &mut self,
        surface: Option<PreviewSurface>,
        size: (u32, u32),
    ) -> Option<ColorImage> {
        if !self.ensure_open(surface) {
            return None;
        }
        let frame = self.texture.as_mut()?.read_blocking(size);
        if frame.is_none() {
            self.texture = None;
            self.device = None;
            self.schedule_retry();
        } else {
            self.failures = 0;
        }
        frame
    }

    fn schedule_retry(&mut self) {
        // Bound device creation even when a driver permanently rejects the format.
        let delays = [1, 3, 10];
        self.retry_at = delays
            .get(self.failures as usize)
            .map(|&seconds| std::time::Instant::now() + std::time::Duration::from_secs(seconds));
        self.failures = self.failures.saturating_add(1);
    }
}

struct MipChain {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    levels: u32,
}

struct StagingRing {
    submitted: [Instant; STAGING_RING_LEN],
    mip_level: u32,
    width: usize,
    height: usize,
    slots: [ID3D11Texture2D; STAGING_RING_LEN],
    head: usize,
    in_flight: usize,
}

struct Texture {
    device: ID3D11Device1,
    context: ID3D11DeviceContext,
    source: ID3D11Texture2D,
    mip_chain: Option<MipChain>,
    ring: Option<StagingRing>,
    width: u32,
    height: u32,
}

/// Choose the smallest mip level whose dimensions are still `>= target` (clamped to source size).
/// Returns `(mip_level, mip_width, mip_height)`.
fn select_mip_level(
    src_w: u32,
    src_h: u32,
    target: (u32, u32),
    mip_levels: u32,
) -> (u32, u32, u32) {
    let src_w = src_w.max(1);
    let src_h = src_h.max(1);
    let tw = target.0.clamp(1, src_w);
    let th = target.1.clamp(1, src_h);
    let levels = mip_levels.max(1);

    let mut level = 0u32;
    let mut mw = src_w;
    let mut mh = src_h;
    while level + 1 < levels {
        let next_level = level + 1;
        let next_w = (src_w >> next_level).max(1);
        let next_h = (src_h >> next_level).max(1);
        if next_w >= tw && next_h >= th {
            level = next_level;
            mw = next_w;
            mh = next_h;
        } else {
            break;
        }
    }
    (level, mw, mh)
}

impl Texture {
    fn open(surface: PreviewSurface, cached: &mut Option<Device>) -> Option<Self> {
        // SAFETY: the bridge supplies the SDK server PID and its confirmed NT handle.
        // Only the process handle and local duplicate are owned by this process.
        unsafe {
            let process = Owned::new(OpenProcess(PROCESS_DUP_HANDLE, false, surface.pid).ok()?);
            let mut local = HANDLE::default();
            DuplicateHandle(
                *process,
                HANDLE(surface.handle as *mut _),
                GetCurrentProcess(),
                &mut local,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
            .ok()?;
            let local = Owned::new(local);
            if let Some(texture) = cached.as_ref().and_then(|d| Self::on_device(d, *local)) {
                return Some(texture);
            }
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            // Hybrid laptops may run the SDK on a different GPU from the UI.
            for index in 0.. {
                let adapter = factory.EnumAdapters1(index).ok()?;
                if let Some(device) = Self::create_device(&adapter)
                    && let Some(texture) = Self::on_device(&device, *local)
                {
                    *cached = Some(device);
                    return Some(texture);
                }
            }
        }
        None
    }

    fn create_device(adapter: &IDXGIAdapter1) -> Option<Device> {
        let mut device = None;
        let mut context = None;
        // SAFETY: the adapter outlives the call; out pointers are valid locals.
        unsafe {
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG::default(),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .ok()?;
        }
        Some(Device {
            device: device?.cast().ok()?,
            context: context?,
        })
    }

    fn create_mip_chain(device: &ID3D11Device1, width: u32, height: u32) -> Option<MipChain> {
        // SAFETY: device is valid; format support and resource creation are checked.
        unsafe {
            let support = device.CheckFormatSupport(DXGI_FORMAT_B8G8R8A8_UNORM).ok()?;
            let needed = (D3D11_FORMAT_SUPPORT_MIP_AUTOGEN.0
                | D3D11_FORMAT_SUPPORT_RENDER_TARGET.0
                | D3D11_FORMAT_SUPPORT_SHADER_SAMPLE.0) as u32;
            if (support & needed) != needed {
                return None;
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 0,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            };
            let mut texture = None;
            device
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .ok()?;
            let texture = texture?;
            let mut actual = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut actual);
            if actual.MipLevels < 2 {
                return None;
            }
            let mut srv = None;
            device
                .CreateShaderResourceView(&texture, None, Some(&mut srv))
                .ok()?;
            Some(MipChain {
                texture,
                srv: srv?,
                levels: actual.MipLevels,
            })
        }
    }

    fn create_staging_ring(
        device: &ID3D11Device1,
        mip_level: u32,
        width: u32,
        height: u32,
    ) -> Option<StagingRing> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut slots = Vec::with_capacity(STAGING_RING_LEN);
        // SAFETY: device is valid; each staging texture has CPU read-only access.
        unsafe {
            for _ in 0..STAGING_RING_LEN {
                let mut tex = None;
                device.CreateTexture2D(&desc, None, Some(&mut tex)).ok()?;
                slots.push(tex?);
            }
        }
        let slots: [ID3D11Texture2D; STAGING_RING_LEN] = slots.try_into().ok()?;
        Some(StagingRing {
            submitted: [Instant::now(); STAGING_RING_LEN],
            mip_level,
            width: width as usize,
            height: height as usize,
            slots,
            head: 0,
            in_flight: 0,
        })
    }

    fn on_device(cached: &Device, handle: HANDLE) -> Option<Self> {
        let device = &cached.device;
        // SAFETY: device and duplicate outlive the calls. Validate format and flags
        // before creating optional mip-downscale resources.
        unsafe {
            let source: ID3D11Texture2D = device.OpenSharedResource1(handle).ok()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                || desc.MipLevels != 1
                || desc.ArraySize != 1
                || desc.SampleDesc.Count != 1
                || desc.MiscFlags & D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32 != 0
            {
                return None;
            }
            let mip_chain = Self::create_mip_chain(device, desc.Width, desc.Height);
            Some(Self {
                device: device.clone(),
                context: cached.context.clone(),
                source,
                mip_chain,
                ring: None,
                width: desc.Width,
                height: desc.Height,
            })
        }
    }

    fn ensure_ring(&mut self, size: (u32, u32), tolerant: bool) -> Option<&mut StagingRing> {
        let mip_levels = self.mip_chain.as_ref().map_or(1, |m| m.levels);
        // Accept a mip up to ~13% smaller than the stage; egui's GPU LINEAR sampling
        // covers the difference and the CPU resample below is skipped entirely.
        let pick = if tolerant {
            ((size.0 * 87).div_ceil(100), (size.1 * 87).div_ceil(100))
        } else {
            size
        };
        let (mip_level, mip_w, mip_h) = select_mip_level(self.width, self.height, pick, mip_levels);
        let needs_rebuild = self.ring.as_ref().is_none_or(|r| {
            r.mip_level != mip_level || r.width != mip_w as usize || r.height != mip_h as usize
        });
        if needs_rebuild {
            self.ring = Self::create_staging_ring(&self.device, mip_level, mip_w, mip_h);
        }
        self.ring.as_mut()
    }

    fn enqueue_copy(
        context: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        mip_chain: Option<&MipChain>,
        slot: &ID3D11Texture2D,
        mip_level: u32,
    ) {
        // SAFETY: source, mip_chain, and slot share DXGI_FORMAT_B8G8R8A8_UNORM and matching
        // dimensions for the selected mip level; the immediate context is confined to this worker.
        unsafe {
            if mip_level > 0
                && let Some(chain) = mip_chain
            {
                context.CopySubresourceRegion(&chain.texture, 0, 0, 0, 0, source, 0, None);
                context.GenerateMips(&chain.srv);
                context.CopySubresourceRegion(slot, 0, 0, 0, 0, &chain.texture, mip_level, None);
            } else {
                context.CopyResource(slot, source);
            }
        }
    }

    fn read_nonblocking(
        &mut self,
        size: (u32, u32),
        valid_from: Option<Instant>,
        metrics: Option<&PreviewMetrics>,
    ) -> SurfaceRead {
        use studio_core::diagnostic_log::{Phase, render_phase};
        render_phase(Phase::Ring);
        if self.ensure_ring(size, true).is_none() {
            return SurfaceRead::Unavailable;
        }
        let context = &self.context;
        let source = &self.source;
        let mip_chain = self.mip_chain.as_ref();
        let ring = self.ring.as_mut().expect("staging ring ensured");
        let do_not_wait = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
        // scale_bgra clamps the target to the available mip. Smaller mips
        // use the direct copy path, while larger ones stay within the UI budget.

        // Drain all completed in-flight slots, keeping only the newest ready frame so a
        // brief GPU spike never leaves permanent multi-frame latency or wasted CPU scaling.
        let mut ready: Option<(usize, D3D11_MAPPED_SUBRESOURCE)> = None;
        while ring.in_flight > 0 {
            let slot_idx = ring.head;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: slot_idx < STAGING_RING_LEN and the immediate context is single-threaded.
            let res = unsafe {
                render_phase(Phase::Map);
                context.Map(
                    &ring.slots[slot_idx],
                    0,
                    D3D11_MAP_READ,
                    do_not_wait,
                    Some(&mut mapped),
                )
            };
            match res {
                Ok(()) => {
                    let submitted = ring.submitted[slot_idx];
                    if valid_from.is_some_and(|t| submitted < t) {
                        // SAFETY: Map succeeded for this slot in the current iteration.
                        unsafe {
                            context.Unmap(&ring.slots[slot_idx], 0);
                        }
                        ring.head = (ring.head + 1) % STAGING_RING_LEN;
                        ring.in_flight -= 1;
                        if let Some(m) = metrics {
                            m.stale.fetch_add(1, Ordering::Relaxed);
                        }
                        continue;
                    }
                    if let Some((prev_idx, _)) = ready.replace((slot_idx, mapped)) {
                        // SAFETY: prev_idx was mapped above on this context and has not been unmapped.
                        unsafe {
                            context.Unmap(&ring.slots[prev_idx], 0);
                        }
                    }
                    ring.head = (ring.head + 1) % STAGING_RING_LEN;
                    ring.in_flight -= 1;
                }
                Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    // Only abandon a full queue when even the newest copy has stalled.
                    // A paused preview or a single slow frame must not recreate a device.
                    if ready.is_none()
                        && ring.in_flight == STAGING_RING_LEN
                        && ring
                            .submitted
                            .iter()
                            .all(|t| t.elapsed() >= Duration::from_secs(3))
                    {
                        studio_core::diagnostic_log::error("preview/gpu-copy", "timeout");
                        return SurfaceRead::Unavailable;
                    }
                    break;
                }
                Err(_) => {
                    // SAFETY: the preview worker owns this live D3D11 device.
                    if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
                        studio_core::diagnostic_log::error("preview/device-lost", "disconnected");
                    }
                    if let Some((prev_idx, _)) = ready {
                        // SAFETY: prev_idx was mapped above on this context.
                        unsafe {
                            context.Unmap(&ring.slots[prev_idx], 0);
                        }
                    }
                    return SurfaceRead::Unavailable;
                }
            }
        }

        if let Some((slot_idx, mapped)) = ready {
            if let Some(m) = metrics {
                m.readback_us.fetch_max(
                    ring.submitted[slot_idx].elapsed().as_micros() as u64,
                    Ordering::Relaxed,
                );
            }
            // SAFETY: mapped.pData points to valid BGRA rows of `ring.width` pixels until Unmap.
            let image = unsafe {
                render_phase(Phase::Scale);
                let img = scale_bgra(ring.width, ring.height, size, |y| {
                    let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                    std::slice::from_raw_parts(row.cast::<[u8; 4]>(), ring.width)
                });
                context.Unmap(&ring.slots[slot_idx], 0);
                img
            };
            // Kick off the next GPU copy right away so DMA finishes during the idle sleep.
            if ring.in_flight < STAGING_RING_LEN {
                let write_idx = (ring.head + ring.in_flight) % STAGING_RING_LEN;
                render_phase(Phase::Copy);
                Self::enqueue_copy(
                    context,
                    source,
                    mip_chain,
                    &ring.slots[write_idx],
                    ring.mip_level,
                );
                ring.submitted[write_idx] = Instant::now();
                ring.in_flight += 1;
                // SAFETY: immediate context is confined to this worker thread.
                unsafe {
                    context.Flush();
                }
            }
            return SurfaceRead::Frame(image);
        }

        // No staged slot was ready yet (cold start or GPU still busy). Enqueue a copy if a
        // free slot exists, without overwriting any slot still owned by the GPU.
        if ring.in_flight < STAGING_RING_LEN {
            let write_idx = (ring.head + ring.in_flight) % STAGING_RING_LEN;
            render_phase(Phase::Copy);
            Self::enqueue_copy(
                context,
                source,
                mip_chain,
                &ring.slots[write_idx],
                ring.mip_level,
            );
            ring.submitted[write_idx] = Instant::now();
            ring.in_flight += 1;
            // SAFETY: immediate context is confined to this worker thread.
            unsafe {
                context.Flush();
            }
            // On cold start (first frame on an idle GPU), attempt a single non-blocking read
            // immediately so fast adapters deliver frame 0 with zero extra tick delay.
            if ring.in_flight == 1 {
                let slot_idx = ring.head;
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                // SAFETY: slot_idx < STAGING_RING_LEN and the immediate context is single-threaded.
                let res = unsafe {
                    render_phase(Phase::Map);
                    context.Map(
                        &ring.slots[slot_idx],
                        0,
                        D3D11_MAP_READ,
                        do_not_wait,
                        Some(&mut mapped),
                    )
                };
                match res {
                    Ok(()) => {
                        // SAFETY: mapped.pData points to valid BGRA rows of `ring.width` pixels until Unmap.
                        let image = unsafe {
                            render_phase(Phase::Scale);
                            let img = scale_bgra(ring.width, ring.height, size, |y| {
                                let row =
                                    mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                                std::slice::from_raw_parts(row.cast::<[u8; 4]>(), ring.width)
                            });
                            context.Unmap(&ring.slots[slot_idx], 0);
                            img
                        };
                        ring.head = (ring.head + 1) % STAGING_RING_LEN;
                        ring.in_flight = 0;
                        return SurfaceRead::Frame(image);
                    }
                    Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => {}
                    Err(_) => return SurfaceRead::Unavailable,
                }
            }
        }

        SurfaceRead::Pending
    }

    fn read_blocking(&mut self, size: (u32, u32)) -> Option<ColorImage> {
        self.ensure_ring(size, false)?;
        let context = &self.context;
        let source = &self.source;
        let mip_chain = self.mip_chain.as_ref();
        let ring = self.ring.as_mut()?;
        ring.head = 0;
        ring.in_flight = 0;
        let slot = &ring.slots[0];
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: slot matches the selected mip level and the immediate context is single-threaded.
        unsafe {
            Self::enqueue_copy(context, source, mip_chain, slot, ring.mip_level);
            context
                .Map(slot, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;
            let image = scale_bgra(ring.width, ring.height, size, |y| {
                let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                std::slice::from_raw_parts(row.cast::<[u8; 4]>(), ring.width)
            });
            context.Unmap(slot, 0);
            Some(image)
        }
    }
}

// Sample pixel centers with 8-bit fractional weights. Fuse scaling and BGRA conversion
// so a small stage doesn't allocate or upload a full-resolution intermediate frame.
fn scale_bgra<'a>(
    width: usize,
    height: usize,
    target: (u32, u32),
    row: impl Fn(usize) -> &'a [[u8; 4]],
) -> ColorImage {
    let w = (target.0 as usize).clamp(1, width);
    let h = (target.1 as usize).clamp(1, height);
    // The tolerant mip pick lands within ~13% of the stage size.
    // Bilinear-resampling that on CPU every readback was a full-frame
    // per-pixel pass for a sub-15% size change; hand egui the mip
    // frame as-is and let its GPU LINEAR sampling cover the small
    // difference at no CPU cost and no visible quality loss.
    let close = width <= w + w / 7 && height <= h + h / 7;
    let (w, h) = if close { (width, height) } else { (w, h) };
    let mut pixels = crate::win_preview::take_frame_buffer(w * h);
    if (w, h) == (width, height) {
        for y in 0..height {
            pixels.extend(row(y).iter().map(|p| Color32::from_rgb(p[2], p[1], p[0])));
        }
    } else {
        pixels.resize(w * h, Color32::BLACK);
        // The horizontal weights only depend on (source width, target width),
        // which are stable across frames. Cache them per thread instead of
        // allocating a fresh Vec on every readback.
        thread_local! {
            static X_WEIGHTS: std::cell::RefCell<Option<((usize, usize), Vec<(usize, usize, u32)>)>> =
                const { std::cell::RefCell::new(None) };
        }
        // Take the table out for the scale and put it back afterwards, so a
        // steady preview size reuses the same allocation every frame.
        let x_weights = X_WEIGHTS.with_borrow_mut(|slot| match slot.take() {
            Some((key, weights)) if key == (width, w) => weights,
            _ => {
                let dx = (width << 16) / w;
                (0..w)
                    .map(|x| {
                        let sx = (x * dx + dx / 2 - 32768) >> 8;
                        let i = sx >> 8;
                        let j = (i + 1).min(width - 1);
                        let fx = (sx & 255) as u32;
                        (i, j, fx)
                    })
                    .collect()
            }
        });
        for y in 0..h {
            let sy = (2 * y + 1) * height * 128 / h - 128;
            let top = row(sy >> 8);
            let bottom = row(((sy >> 8) + 1).min(height - 1));
            let fy = (sy & 255) as u32;
            let inv_fy = 256 - fy;
            let out_row = &mut pixels[y * w..(y + 1) * w];
            for (dst, &(i, j, fx)) in out_row.iter_mut().zip(x_weights.iter()) {
                let inv_fx = 256 - fx;
                let ti = top[i];
                let tj = top[j];
                let bi = bottom[i];
                let bj = bottom[j];
                let channel = |c: usize| {
                    let a = ti[c] as u32 * inv_fx + tj[c] as u32 * fx;
                    let b = bi[c] as u32 * inv_fx + bj[c] as u32 * fx;
                    ((a * inv_fy + b * fy + 32768) >> 16) as u8
                };
                *dst = Color32::from_rgb(channel(2), channel(1), channel(0));
            }
        }
        X_WEIGHTS.with_borrow_mut(|slot| *slot = Some(((width, w), x_weights)));
    }
    ColorImage {
        size: [w, h],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_surface_failure_stops_device_recreation() {
        let mut reader = SurfaceReader::default();
        for _ in 0..3 {
            reader.schedule_retry();
            assert!(reader.retry_at.is_some());
        }
        reader.schedule_retry();
        assert!(reader.retry_at.is_none());
    }

    #[test]
    fn release_textures_clears_surface_state_and_retry_backoff() {
        let mut reader = SurfaceReader {
            key: Some(PreviewSurface {
                pid: 42,
                handle: 7,
                serial: 1,
            }),
            ..Default::default()
        };
        reader.schedule_retry();
        assert!(reader.retry_at.is_some());
        assert_eq!(reader.failures, 1);
        reader.release_textures();
        assert!(reader.key.is_none());
        assert!(reader.texture.is_none());
        assert!(reader.retry_at.is_none());
        assert_eq!(reader.failures, 0);
        assert!(!reader.is_open());
    }

    #[test]
    fn portrait_bgra_keeps_row_order_and_ignores_padding_when_scaled() {
        let rows = [
            [[0, 0, 255, 255], [0, 0, 255, 255], [255; 4]],
            [[0, 255, 0, 255], [0, 255, 0, 255], [255; 4]],
            [[255, 0, 0, 255], [255, 0, 0, 255], [255; 4]],
            [[255, 0, 0, 255], [255, 0, 0, 255], [255; 4]],
        ];
        let row = |y: usize| &rows[y][..2];
        let native = scale_bgra(2, 4, (2, 4), row);
        assert_eq!(native.pixels[0], Color32::RED);
        assert_eq!(native.pixels[7], Color32::BLUE);
        let scaled = scale_bgra(2, 4, (1, 2), row);
        assert_eq!(scaled.size, [1, 2]);
        assert_eq!(
            scaled.pixels,
            [Color32::from_rgb(128, 128, 0), Color32::BLUE]
        );
    }

    #[test]
    fn select_mip_level_picks_smallest_covering_mip_in_landscape_and_portrait() {
        // 1920x1080 full mip chain (11 levels: 1920x1080 -> 960x540 -> 480x270 -> 240x135 -> ...)
        assert_eq!(
            select_mip_level(1920, 1080, (1920, 1080), 11),
            (0, 1920, 1080)
        );
        assert_eq!(
            select_mip_level(1920, 1080, (1100, 620), 11),
            (0, 1920, 1080)
        );
        assert_eq!(select_mip_level(1920, 1080, (960, 540), 11), (1, 960, 540));
        assert_eq!(select_mip_level(1920, 1080, (640, 360), 11), (1, 960, 540));
        assert_eq!(select_mip_level(1920, 1080, (480, 270), 11), (2, 480, 270));
        assert_eq!(select_mip_level(1920, 1080, (320, 180), 11), (2, 480, 270));

        // 4K 3840x2160 -> 1100x620 stage picks mip 1 (1920x1080), 960x540 picks mip 2.
        assert_eq!(
            select_mip_level(3840, 2160, (1100, 620), 12),
            (1, 1920, 1080)
        );
        assert_eq!(select_mip_level(3840, 2160, (960, 540), 12), (2, 960, 540));

        // Portrait 1080x1920 (11 levels: 1080x1920 -> 540x960 -> 270x480 -> ...)
        assert_eq!(
            select_mip_level(1080, 1920, (1080, 1920), 11),
            (0, 1080, 1920)
        );
        assert_eq!(
            select_mip_level(1080, 1920, (600, 1067), 11),
            (0, 1080, 1920)
        );
        assert_eq!(select_mip_level(1080, 1920, (405, 720), 11), (1, 540, 960));
        assert_eq!(select_mip_level(1080, 1920, (360, 640), 11), (1, 540, 960));
        assert_eq!(select_mip_level(1080, 1920, (270, 480), 11), (2, 270, 480));

        // Fallback when mip chain is unavailable (mip_levels == 1)
        assert_eq!(select_mip_level(1920, 1080, (480, 270), 1), (0, 1920, 1080));
        assert_eq!(select_mip_level(1080, 1920, (270, 480), 1), (0, 1080, 1920));

        // Target larger than source clamps cleanly to mip 0
        assert_eq!(
            select_mip_level(1280, 720, (1920, 1080), 11),
            (0, 1280, 720)
        );
    }

    #[test]
    #[ignore = "real D3D11 shared-texture GPU readback benchmark"]
    fn bench_d3d11_shared_surface_blocking_vs_mip_ring() {
        use std::time::{Duration, Instant};
        use windows::Win32::Graphics::Dxgi::{DXGI_SHARED_RESOURCE_READ, IDXGIResource1};
        use windows::core::PCWSTR;

        // SAFETY: isolated test creates a private producer D3D11 device, shared NT-handle
        // texture, and reads it on a second device through SurfaceReader.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().expect("DXGI factory");
            let adapter = factory.EnumAdapters1(0).expect("primary DXGI adapter");
            let producer = Texture::create_device(&adapter).expect("producer D3D11 device");

            for (src_w, src_h, target_w, target_h, label) in [
                (1920u32, 1080u32, 960u32, 540u32, "landscape 1080p->960x540"),
                (1920u32, 1080u32, 640u32, 360u32, "landscape 1080p->640x360"),
                (1920u32, 1080u32, 480u32, 270u32, "landscape 1080p->480x270"),
                (
                    1080u32,
                    1920u32,
                    405u32,
                    720u32,
                    "portrait 1080x1920->405x720",
                ),
            ] {
                let shared_desc = D3D11_TEXTURE2D_DESC {
                    Width: src_w,
                    Height: src_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0
                        | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0)
                        as u32,
                };
                let mut shared_tex = None;
                producer
                    .device
                    .CreateTexture2D(&shared_desc, None, Some(&mut shared_tex))
                    .expect("create shared texture");
                let shared_tex = shared_tex.unwrap();
                let mut rtv = None;
                producer
                    .device
                    .CreateRenderTargetView(&shared_tex, None, Some(&mut rtv))
                    .expect("create RTV");
                let rtv = rtv.unwrap();

                // Paint a deterministic BGRA color (R=0.25, G=0.50, B=0.75, A=1.0).
                producer
                    .context
                    .ClearRenderTargetView(&rtv, &[0.25, 0.50, 0.75, 1.0]);
                producer.context.Flush();

                let dxgi_res: IDXGIResource1 = shared_tex.cast().expect("IDXGIResource1");
                // Call IDXGIResource1::CreateSharedHandle via its COM vtable slot so the
                // crate does not need the Win32_Security feature solely for this test.
                type CreateSharedHandleFn = unsafe extern "system" fn(
                    *mut core::ffi::c_void,
                    *const core::ffi::c_void,
                    u32,
                    PCWSTR,
                    *mut HANDLE,
                )
                    -> windows::core::HRESULT;
                let vtbl_words = core::mem::size_of::<
                    windows::Win32::Graphics::Dxgi::IDXGIResource1_Vtbl,
                >() / core::mem::size_of::<usize>();
                let raw_fn = *(Interface::vtable(&dxgi_res)
                    as *const windows::Win32::Graphics::Dxgi::IDXGIResource1_Vtbl)
                    .cast::<usize>()
                    .add(vtbl_words - 1);
                let create_shared_handle: CreateSharedHandleFn = core::mem::transmute(raw_fn);
                let mut raw_handle = HANDLE::default();
                create_shared_handle(
                    dxgi_res.as_raw(),
                    core::ptr::null(),
                    DXGI_SHARED_RESOURCE_READ.0,
                    PCWSTR::null(),
                    &mut raw_handle,
                )
                .ok()
                .expect("CreateSharedHandle");
                let nt_handle = Owned::new(raw_handle);

                let surface = PreviewSurface {
                    pid: std::process::id(),
                    handle: nt_handle.0 as usize,
                    serial: u64::from(src_w) * 10_000 + u64::from(target_w),
                };

                // 1) Baseline: full-size single staging texture + blocking Map(0)
                let mut baseline_reader = SurfaceReader::default();
                assert!(baseline_reader.ensure_open(Some(surface)));
                let baseline_tex = baseline_reader.texture.as_mut().unwrap();
                baseline_tex.mip_chain = None; // force full-size copy + blocking map
                let _ = baseline_tex
                    .read_blocking((target_w, target_h))
                    .expect("warmup baseline");

                let iters = 60usize;
                let mut baseline_us = Vec::with_capacity(iters);
                for i in 0..iters {
                    let g = ((i % 200) as f32) / 255.0;
                    producer
                        .context
                        .ClearRenderTargetView(&rtv, &[0.25, g, 0.75, 1.0]);
                    producer.context.Flush();
                    let t0 = Instant::now();
                    let img = baseline_tex
                        .read_blocking((target_w, target_h))
                        .expect("baseline frame");
                    baseline_us.push(t0.elapsed().as_micros() as u64);
                    assert_eq!(img.size, [target_w as usize, target_h as usize]);
                    crate::win_preview::recycle_frame_buffer(img.pixels);
                }

                // 2) New path: GPU mipmap downscale + non-blocking 3-slot staging ring
                let mut ring_reader = SurfaceReader::default();
                assert!(ring_reader.ensure_open(Some(surface)));
                let has_mips = ring_reader
                    .texture
                    .as_ref()
                    .is_some_and(|t| t.mip_chain.is_some());
                // Warm up pipeline with known bright color (R~76, G~128, B~191) so the first
                // pipelined ring slot carries the ring-phase color, not the baseline loop's last clear.
                producer
                    .context
                    .ClearRenderTargetView(&rtv, &[0.30, 0.50, 0.75, 1.0]);
                producer.context.Flush();
                for _ in 0..4 {
                    if let SurfaceRead::Frame(img) =
                        ring_reader.try_frame(Some(surface), (target_w, target_h))
                    {
                        crate::win_preview::recycle_frame_buffer(img.pixels);
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }

                let mut ring_us = Vec::with_capacity(iters);
                let mut frames_delivered = 0usize;
                let mut pending_count = 0usize;
                for i in 0..iters {
                    let r = (64 + (i % 128)) as f32 / 255.0;
                    producer
                        .context
                        .ClearRenderTargetView(&rtv, &[r, 0.50, 0.75, 1.0]);
                    producer.context.Flush();
                    // Simulate ~16ms frame cadence between ticks so async DMA finishes while idle
                    std::thread::sleep(Duration::from_millis(16));
                    let t0 = Instant::now();
                    match ring_reader.try_frame(Some(surface), (target_w, target_h)) {
                        SurfaceRead::Frame(img) => {
                            ring_us.push(t0.elapsed().as_micros() as u64);
                            assert_eq!(img.size, [target_w as usize, target_h as usize]);
                            // Confirm mip-downscaled pixel channels are real RGB (not black/swapped)
                            let px = img.pixels[img.pixels.len() / 2];
                            assert!(
                                px.b() > 170 && px.g() > 110 && px.r() >= 50,
                                "unexpected pixel {px:?} for {label} (mips={has_mips}) on iter {i}"
                            );
                            crate::win_preview::recycle_frame_buffer(img.pixels);
                            frames_delivered += 1;
                        }
                        SurfaceRead::Pending => {
                            ring_us.push(t0.elapsed().as_micros() as u64);
                            pending_count += 1;
                        }
                        SurfaceRead::Unavailable => {
                            panic!("unexpected Unavailable in D3D11 harness")
                        }
                    }
                }
                assert!(
                    frames_delivered >= iters / 2,
                    "expected steady frames, got {frames_delivered}/{iters}"
                );

                baseline_us.sort_unstable();
                ring_us.sort_unstable();
                let avg = |v: &[u64]| v.iter().sum::<u64>() as f64 / v.len().max(1) as f64;
                let p95 = |v: &[u64]| v[(v.len() * 95 / 100).min(v.len().saturating_sub(1))];
                println!(
                    "[{label}] mips={has_mips} | baseline_blocking avg={:.0}us p50={}us p95={}us max={}us | mip_ring_nonblocking avg={:.0}us p50={}us p95={}us max={}us (delivered={frames_delivered}/{iters}, pending={pending_count})",
                    avg(&baseline_us),
                    baseline_us[baseline_us.len() / 2],
                    p95(&baseline_us),
                    *baseline_us.last().unwrap(),
                    avg(&ring_us),
                    ring_us[ring_us.len() / 2],
                    p95(&ring_us),
                    *ring_us.last().unwrap(),
                );
            }
        }
    }
}
