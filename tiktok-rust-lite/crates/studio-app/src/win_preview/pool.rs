//! Recycle preview buffers without retaining more than four frames.
use eframe::egui::Color32;
use std::sync::Mutex;

const MAX_POOLED: usize = 4;
// Retain at most one full HD frame or several smaller preview copies.
const MAX_PIXELS: usize = 8 * 1024 * 1024 / size_of::<Color32>();
struct FramePool(Vec<Vec<Color32>>);
static POOL: Mutex<FramePool> = Mutex::new(FramePool(Vec::new()));

impl FramePool {
    fn take(&mut self, len: usize) -> Vec<Color32> {
        // Discard oversized allocations after a switch to a smaller preview.
        self.0.retain(|b| b.capacity() / 2 <= len);
        if let Some(i) = self
            .0
            .iter()
            .position(|b| b.capacity() >= len && b.capacity() / 2 <= len)
        {
            self.0.swap_remove(i)
        } else {
            Vec::with_capacity(len)
        }
    }

    fn recycle(&mut self, mut buffer: Vec<Color32>) {
        if buffer.capacity() == 0 || buffer.capacity() > MAX_PIXELS {
            return;
        }
        while self.0.len() >= MAX_POOLED
            || self.0.iter().map(Vec::capacity).sum::<usize>() > MAX_PIXELS - buffer.capacity()
        {
            self.0.remove(0);
        }
        buffer.clear();
        self.0.push(buffer);
    }
}

pub fn take_frame_buffer(len: usize) -> Vec<Color32> {
    POOL.lock()
        .map_or_else(|_| Vec::with_capacity(len), |mut pool| pool.take(len))
}

pub fn recycle_frame_buffer(buffer: Vec<Color32>) {
    if let Ok(mut pool) = POOL.lock() {
        pool.recycle(buffer);
    }
}

pub fn clear_frame_buffers() {
    if let Ok(mut pool) = POOL.lock() {
        pool.0.clear();
    }
}

#[test]
fn a_returned_buffer_is_reused_without_allocating() {
    let mut pool = FramePool(Vec::new());
    let first = vec![Color32::RED; 64];
    let address = first.as_ptr();
    pool.recycle(first);
    let second = pool.take(64);
    assert!(second.is_empty());
    assert_eq!(second.as_ptr(), address);
    assert!(pool.0.is_empty());
}

#[test]
fn pool_limits_bytes_even_when_frame_count_is_small() {
    let mut pool = FramePool(Vec::new());
    pool.recycle(Vec::with_capacity(MAX_PIXELS / 2 + 1));
    pool.recycle(Vec::with_capacity(MAX_PIXELS / 2 + 1));
    assert_eq!(pool.0.len(), 1);
    pool.recycle(Vec::with_capacity(MAX_PIXELS + 1));
    assert_eq!(pool.0.len(), 1);
    assert!(pool.0[0].capacity() <= MAX_PIXELS);
}

#[test]
fn pool_bounds_retained_frames_and_skips_oversized_buffers() {
    let mut pool = FramePool(Vec::new());
    for _ in 0..MAX_POOLED + 2 {
        pool.recycle(Vec::with_capacity(256));
    }
    assert_eq!(pool.0.len(), MAX_POOLED);
    let _small = pool.take(16);
    assert!(pool.0.is_empty());
}

#[test]
fn repeated_layout_changes_preserve_the_pool_budget() {
    let mut pool = FramePool(Vec::new());
    for i in 0..10_000 {
        let len = [960 * 540, 396 * 704, 1920 * 1080, 270 * 480][i % 4];
        let frame = pool.take(len);
        assert!(frame.capacity() >= len);
        pool.recycle(frame);
        assert!(pool.0.len() <= MAX_POOLED);
        assert!(pool.0.iter().map(Vec::capacity).sum::<usize>() <= MAX_PIXELS);
    }
}
