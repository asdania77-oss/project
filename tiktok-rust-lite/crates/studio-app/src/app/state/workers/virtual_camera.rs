//! Optional producer for OBS Virtual Camera on Windows. See docs/PROVENANCE.md.
//! Only read the confirmed Program surface. Never publish local preview or desktop fallback.
use super::{PreviewSurface, surface::SurfaceReader};
use eframe::egui::ColorImage;
use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const INTERVAL: u64 = 400_000; // DirectShow 100 ns units, 25 FPS
const NAME: &str = "OBSVirtualCamVideo";
const HEADER: usize = 96;
const FRAME_HEADER: usize = 32;
type Handle = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: Handle,
        attrs: Handle,
        protect: u32,
        hi: u32,
        lo: u32,
        name: *const u16,
    ) -> Handle;
    fn GetLastError() -> u32;
    fn MapViewOfFile(file: Handle, access: u32, hi: u32, lo: u32, bytes: usize) -> Handle;
    fn UnmapViewOfFile(base: Handle) -> i32;
    fn CloseHandle(file: Handle) -> i32;
}

struct Queue {
    file: Handle,
    ptr: *mut u8,
    stride: usize,
    bytes: usize,
    count: u32,
}

impl Queue {
    fn open(name: &str, w: usize, h: usize) -> Result<Self, String> {
        let bytes = w * h * 3 / 2;
        let stride = (bytes + FRAME_HEADER).next_multiple_of(32);
        let size = HEADER + 3 * stride;
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: pagefile-backed mapping with a terminated name, fixed small frame sizes
        // and default security. Reject collisions before mapping or writing anything.
        unsafe {
            let file = CreateFileMappingW(
                (-1isize) as Handle,
                std::ptr::null_mut(),
                4,
                0,
                size as u32,
                wide.as_ptr(),
            );
            let error = GetLastError();
            if file.is_null() {
                return Err(format!(
                    "Virtual Camera mapping unavailable (Windows {error})."
                ));
            }
            if error == 183 {
                CloseHandle(file);
                return Err("OBS Virtual Camera is busy. Stop the other producer and close camera clients first.".into());
            }
            let ptr = MapViewOfFile(file, 2, 0, 0, size).cast::<u8>();
            if ptr.is_null() {
                CloseHandle(file);
                return Err("Cannot map the OBS camera queue.".into());
            }
            let q = Self {
                file,
                ptr,
                stride,
                bytes,
                count: 0,
            };
            // OBS shared-memory-queue: the header is zero-initialized by Windows.
            for i in 0..3 {
                ptr.add(12 + i * 4)
                    .cast::<u32>()
                    .write((HEADER + i * stride) as u32);
            }
            ptr.add(28).cast::<u32>().write(w as u32);
            ptr.add(32).cast::<u32>().write(h as u32);
            ptr.add(40).cast::<u64>().write(INTERVAL);
            q.publish(8, 1);
            Ok(q)
        }
    }
    fn publish(&self, offset: usize, value: u32) {
        debug_assert!(matches!(offset, 0 | 4 | 8));
        // SAFETY: these three 4-byte aligned header words are inside the live mapping.
        unsafe {
            AtomicU32::from_ptr(self.ptr.add(offset).cast()).store(value, Ordering::Release);
        }
    }
    fn write(&mut self, data: &[u8], time_ns: u64) {
        assert_eq!(data.len(), self.bytes);
        self.count = self.count.wrapping_add(1);
        self.publish(0, self.count);
        let offset = HEADER + (self.count as usize % 3) * self.stride;
        // SAFETY: slot index and length come from our own constants, never from a reader.
        // The frame is copied from private storage before publishing the ready index.
        unsafe {
            self.ptr.add(offset).cast::<u64>().write(time_ns);
            self.ptr
                .add(offset + FRAME_HEADER)
                .copy_from_nonoverlapping(data.as_ptr(), self.bytes);
        }
        self.publish(4, self.count);
        self.publish(8, 2);
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.publish(8, 3);
        // SAFETY: Queue owns exactly one mapped view and one kernel handle.
        unsafe {
            UnmapViewOfFile(self.ptr.cast());
            CloseHandle(self.file);
        }
    }
}

fn nv12(img: &ColorImage, out: &mut [u8]) {
    let [w, h] = img.size;
    let (y, uv) = out.split_at_mut(w * h);
    for row in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let i = row * w + x;
            let (mut r, mut g, mut b) = (0, 0, 0);
            for j in [i, i + 1, i + w, i + w + 1] {
                let p = img.pixels[j];
                let (a, c, d) = (p.r() as i32, p.g() as i32, p.b() as i32);
                y[j] = (16 + ((47 * a + 157 * c + 16 * d + 128) >> 8)).min(235) as u8;
                r += a;
                g += c;
                b += d;
            }
            let k = row / 2 * w + x;
            uv[k] = (128 + ((-26 * r - 87 * g + 113 * b + 512) >> 10)).clamp(16, 240) as u8;
            uv[k + 1] = (128 + ((112 * r - 102 * g - 10 * b + 512) >> 10)).clamp(16, 240) as u8;
        }
    }
}

pub(in crate::app) struct VirtualCamera {
    target: Arc<Mutex<Option<PreviewSurface>>>,
    job: Option<thread::JoinHandle<Result<(), String>>>,
}

impl VirtualCamera {
    pub(in crate::app) fn start(surface: PreviewSurface, portrait: bool) -> Result<Self, String> {
        let target = Arc::new(Mutex::new(Some(surface)));
        let input = target.clone();
        let job = thread::Builder::new()
            .name("ttl-obs-camera".into())
            .spawn(move || {
                let (w, h) = if portrait { (360, 640) } else { (640, 360) };
                let mut queue = Queue::open(NAME, w, h)?;
                let mut reader = SurfaceReader::default();
                let mut data = vec![0; w * h * 3 / 2];
                let start = Instant::now();
                loop {
                    let tick = Instant::now();
                    let Some(current) = *input.lock().unwrap_or_else(|e| e.into_inner()) else {
                        return Ok(());
                    };
                    let img = reader
                        .frame(Some(current), (w as u32, h as u32))
                        .ok_or("Virtual Camera stopped. The Program texture is unavailable.")?;
                    if img.size != [w, h] {
                        return Err("Virtual Camera requires at least 640×360 or 360×640.".into());
                    }
                    nv12(&img, &mut data);
                    crate::win_preview::recycle_frame_buffer(img.pixels);
                    if *input.lock().unwrap_or_else(|e| e.into_inner()) == Some(current) {
                        queue.write(&data, start.elapsed().as_nanos() as u64);
                    }
                    thread::park_timeout(
                        Duration::from_nanos(INTERVAL * 100).saturating_sub(tick.elapsed()),
                    );
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            target,
            job: Some(job),
        })
    }
    pub(in crate::app) fn update(&mut self, surface: Option<PreviewSurface>) -> Result<(), String> {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Virtual Camera worker stopped unexpectedly.".into()))
                .and(Err("Virtual Camera stopped.".into()));
        }
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = surface;
        surface
            .map(|_| ())
            .ok_or_else(|| "Virtual Camera stopped because Program disconnected.".into())
    }
}
impl Drop for VirtualCamera {
    fn drop(&mut self) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(job) = self.job.take() {
            job.thread().unpark();
            // Wait for the worker thread to release the shared-memory queue before returning,
            // preventing ERROR_ALREADY_EXISTS on rapid Off -> On toggles.
            let _ = job.join();
        }
    }
}

#[test]
fn camera_queue_refuses_a_second_writer_and_publishes_nv12() {
    use eframe::egui::Color32;
    let name = format!("StudioLiteQueueTest{}", std::process::id());
    let mut q = Queue::open(&name, 2, 2).unwrap();
    assert!(Queue::open(&name, 2, 2).is_err());
    let mut bytes = [0; 6];
    for (color, y) in [(Color32::BLACK, 16), (Color32::WHITE, 235)] {
        nv12(&ColorImage::new([2, 2], color), &mut bytes);
        assert_eq!(bytes, [y, y, y, y, 128, 128]);
        q.write(&bytes, 1);
    }
    // SAFETY: the isolated mapping is still owned by this test. No other writer exists.
    unsafe {
        assert_eq!(q.ptr.add(8).cast::<u32>().read(), 2);
        assert_eq!(q.ptr.add(4).cast::<u32>().read(), 2);
        assert_eq!(q.ptr.add(HEADER + 2 * q.stride + FRAME_HEADER).read(), 235);
    }
    drop(q);
    assert!(Queue::open(&name, 2, 2).is_ok());
}
