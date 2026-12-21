//! Content safeguard against "reproduced content" LIVE restrictions.
//!
//! On 2026-12-22 the host got: "Gifting suspended and LIVE visibility
//! restricted ... for 10 minutes due to reproduced content, such as
//! pre-recorded or copied content." That is TikTok's content detection,
//! not the outbound-action pacing in `safeguard.rs` — no rate limiter can
//! stop it. The legitimate defence is a live that visibly IS live:
//! a moving host/avatar, real-time interaction with comments and gifts,
//! and no looping pre-recorded scene left running unattended.
//!
//! This module only *warns the host* (panel + event to the sisi server)
//! when the program frame looks static or looped for too long, and
//! evaluates an honest pre-LIVE checklist. It never fakes liveness, never
//! animates anything to fool detection, and cannot guarantee TikTok will
//! not restrict the account — that decision is TikTok's.

use eframe::egui::ColorImage;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Default thresholds (adjustable in the panel, seconds).
pub(in crate::app) const DEFAULT_STATIC_WARN_SECS: u64 = 30;
pub(in crate::app) const DEFAULT_STATIC_CRITICAL_SECS: u64 = 90;
/// Scene text layer showing only genuine interaction data.
pub(in crate::app) const INTERACTION_OVERLAY_NAME: &str = "Interaksi Live (asli)";

/// Cheap sampled hash of the composed program frame. The bottom band is
/// excluded so the honest interaction overlay (placed low by default,
/// updating with real comments) cannot mask a static host/scene above it.
/// Sampling a 32x28 grid keeps this negligible next to the full-frame
/// fingerprint the preview worker already computes.
pub(in crate::app) fn frame_guard_hash(img: &ColorImage) -> u64 {
    let [w, h] = img.size;
    if w == 0 || h == 0 || img.pixels.len() < w * h {
        return 0;
    }
    let usable_h = ((h as f32) * 0.85) as usize;
    let usable_h = usable_h.max(1).min(h);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ ((w as u64) << 32) ^ (h as u64);
    for gy in 0..28usize {
        let y = (gy * usable_h / 28).min(usable_h - 1);
        for gx in 0..32usize {
            let x = (gx * w / 32).min(w - 1);
            let px = img.pixels[y * w + x];
            // Quantise to 4 bits/channel so encoder/compression shimmer on
            // a truly static scene does not look like motion.
            let q = ((px.r() >> 4) as u64)
                | (((px.g() >> 4) as u64) << 4)
                | (((px.b() >> 4) as u64) << 8);
            hash ^= q.wrapping_add(0x9e37_79b9_7f4a_7c15);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Latest program-frame hash recorded by the preview worker.
fn latest_cell() -> &'static Mutex<Option<(u64, Instant)>> {
    static LATEST: OnceLock<Mutex<Option<(u64, Instant)>>> = OnceLock::new();
    LATEST.get_or_init(|| Mutex::new(None))
}

pub(in crate::app) fn record_frame_hash(hash: u64) {
    if hash != 0
        && let Ok(mut slot) = latest_cell().lock()
    {
        *slot = Some((hash, Instant::now()));
    }
}

pub(in crate::app) fn latest_frame_hash() -> Option<(u64, Instant)> {
    latest_cell().lock().ok().and_then(|slot| *slot)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum GuardStatus {
    /// No frame sampled yet (preview paused / engine not ready).
    Unknown,
    /// Frame changed recently.
    Moving,
    /// Same frame for `secs` (level: 1 = warn, 2 = critical).
    Static { secs: u64, level: u8 },
    /// Hash sequence repeats with this period (seconds), 3+ cycles.
    Looping { period_secs: u64 },
}

impl GuardStatus {
    pub(in crate::app) fn label(self) -> String {
        match self {
            Self::Unknown => "belum terdeteksi (preview belum jalan)".into(),
            Self::Moving => "bergerak".into(),
            Self::Static { secs, level } => {
                if level >= 2 {
                    format!("STATIS {secs} detik — risiko reproduced content tinggi")
                } else {
                    format!("statis {secs} detik — mulai bergerak/respons komen")
                }
            }
            Self::Looping { period_secs } => {
                format!("terlihat LOOP ~{period_secs} detik — ganti scene/bergerak")
            }
        }
    }
    pub(in crate::app) fn is_warning(self) -> bool {
        matches!(self, Self::Static { .. } | Self::Looping { .. })
    }
}

/// 1 Hz static/loop monitor over sampled frame hashes.
#[derive(Debug, Default)]
pub(in crate::app) struct StaticFrameMonitor {
    last_hash: Option<u64>,
    static_since: Option<Instant>,
    samples: VecDeque<u64>,
    last_sample_at: Option<Instant>,
    warned_level: u8,
    loop_warned: bool,
    status: Option<GuardStatus>,
}

impl StaticFrameMonitor {
    pub(in crate::app) fn status(&self) -> GuardStatus {
        self.status.unwrap_or(GuardStatus::Unknown)
    }

    /// Observe the latest hash. Returns Some(warning) exactly once per
    /// escalation (warn -> critical, or loop first seen) so the host/sisi
    /// event is not spammed every second.
    pub(in crate::app) fn observe(
        &mut self,
        hash: u64,
        now: Instant,
        warn_secs: u64,
        critical_secs: u64,
    ) -> Option<GuardStatus> {
        if hash == 0 {
            return None;
        }
        let changed = self.last_hash != Some(hash);
        if changed {
            self.last_hash = Some(hash);
            self.static_since = Some(now);
            self.warned_level = 0;
        }
        // One sample per second for loop detection.
        if self
            .last_sample_at
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(1))
        {
            self.last_sample_at = Some(now);
            self.samples.push_back(hash);
            while self.samples.len() > 180 {
                self.samples.pop_front();
            }
        }
        let static_secs = self
            .static_since
            .map(|at| now.saturating_duration_since(at).as_secs())
            .unwrap_or(0);
        let warn = warn_secs.max(5);
        let critical = critical_secs.max(warn + 5);
        let status = if static_secs >= warn {
            GuardStatus::Static {
                secs: static_secs,
                level: if static_secs >= critical { 2 } else { 1 },
            }
        } else if let Some(period) = detect_loop(&self.samples) {
            GuardStatus::Looping {
                period_secs: period,
            }
        } else {
            GuardStatus::Moving
        };
        self.status = Some(status);
        match status {
            GuardStatus::Static { level, .. } if level > self.warned_level => {
                self.warned_level = level;
                Some(status)
            }
            GuardStatus::Looping { .. } if !self.loop_warned => {
                self.loop_warned = true;
                Some(status)
            }
            GuardStatus::Moving => {
                self.loop_warned = false;
                None
            }
            _ => None,
        }
    }
}

/// Exact hash-pattern repetition: last 3 cycles of period p (2..=20
/// samples at 1 Hz) identical and not all the same hash (that is static,
/// handled separately).
fn detect_loop(samples: &VecDeque<u64>) -> Option<u64> {
    let v: Vec<u64> = samples.iter().copied().collect();
    for period in 2..=20usize {
        if v.len() < period * 3 {
            continue;
        }
        let tail = &v[v.len() - period * 3..];
        let cycle = &tail[..period];
        if cycle.iter().all(|h| *h == cycle[0]) {
            continue;
        }
        if tail.chunks(period).all(|chunk| chunk == cycle) {
            return Some(period as u64);
        }
    }
    None
}

/// Honest pre-LIVE checklist inputs, gathered from real app state.
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::app) struct ChecklistInputs {
    pub frame_moving: bool,
    pub frame_known: bool,
    pub mic_active: bool,
    pub visible_media_loop: bool,
    pub visible_avatar_or_camera: bool,
    pub gift_goal_target_coins: u64,
    pub interaction_overlay_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct ChecklistItem {
    pub ok: bool,
    pub text: String,
}

pub(in crate::app) fn evaluate_checklist(input: ChecklistInputs) -> Vec<ChecklistItem> {
    vec![
        ChecklistItem {
            ok: input.frame_known && input.frame_moving,
            text: if !input.frame_known {
                "Gerakan scene belum terdeteksi — buka preview, pastikan avatar/kamera bergerak"
                    .into()
            } else if input.frame_moving {
                "Scene/avatar bergerak (tidak statis)".into()
            } else {
                "Scene STATIS — bergerak, ganti scene, atau respons komen sebelum live".into()
            },
        },
        ChecklistItem {
            ok: input.visible_avatar_or_camera,
            text: if input.visible_avatar_or_camera {
                "Avatar/kamera tampil di scene".into()
            } else {
                "Tidak ada avatar/kamera tampil — live tanpa host terlihat rawan dianggap rekaman"
                    .into()
            },
        },
        ChecklistItem {
            ok: input.mic_active,
            text: if input.mic_active {
                "Mic aktif (suara host live)".into()
            } else {
                "Mic mati/tidak ada — suara live host membantu membuktikan siaran langsung".into()
            },
        },
        ChecklistItem {
            ok: !input.visible_media_loop,
            text: if input.visible_media_loop {
                "Ada source Media dengan Loop tampil — matikan loop/ganti, ini pemicu reproduced content".into()
            } else {
                "Tidak ada video rekaman loop tampil".into()
            },
        },
        ChecklistItem {
            ok: input.gift_goal_target_coins <= 10_000,
            text: if input.gift_goal_target_coins <= 10_000 {
                format!(
                    "Target gift goal wajar ({} koin)",
                    input.gift_goal_target_coins
                )
            } else {
                format!(
                    "Target gift goal sangat besar ({} koin) — turunkan agar wajar",
                    input.gift_goal_target_coins
                )
            },
        },
        ChecklistItem {
            ok: input.interaction_overlay_present,
            text: if input.interaction_overlay_present {
                "Overlay interaksi asli tampil (komen/gift terbaru sungguhan)".into()
            } else {
                "Overlay interaksi asli belum ada — tambahkan dari panel ini (opsional, data sungguhan)".into()
            },
        },
    ]
}

/// Parse a restriction duration like "for 10 minutes" / "selama 10 menit"
/// / "2 hours" / "1 jam" from a TikTok notice body.
pub(in crate::app) fn parse_restriction_minutes(body: &str) -> Option<u64> {
    let lower = body.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    for pair in words.windows(2) {
        let Ok(n) = pair[0]
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<u64>()
        else {
            continue;
        };
        let unit = pair[1].trim_matches(|c: char| !c.is_ascii_alphabetic());
        match unit {
            "minute" | "minutes" | "menit" => return Some(n),
            "hour" | "hours" | "jam" => return Some(n.saturating_mul(60)),
            "day" | "days" | "hari" => return Some(n.saturating_mul(60 * 24)),
            _ => {}
        }
    }
    None
}

pub(in crate::app) fn is_reproduced_content_notice(title: &str, body: &str) -> bool {
    let text = format!("{title} {body}").to_ascii_lowercase();
    text.contains("reproduced content")
        || text.contains("pre-recorded")
        || text.contains("prerecorded")
        || text.contains("copied content")
        || text.contains("konten reproduksi")
        || text.contains("rekaman ulang")
}

/// Genuine interaction overlay text: real elapsed live minutes plus the
/// newest real comment/gift. Updates only when that data changes (per
/// minute / per interaction), never a fake animation.
pub(in crate::app) fn interaction_overlay_text(
    live_elapsed_secs: Option<u64>,
    latest: Option<(&str, &str)>,
) -> String {
    let clock = match live_elapsed_secs {
        Some(secs) => format!("LIVE {} mnt", secs / 60),
        None => "Siap LIVE".to_string(),
    };
    match latest {
        Some((who, what)) if !who.is_empty() && !what.is_empty() => {
            let what: String = what.chars().take(60).collect();
            format!("{clock} • {who}: {what}")
        }
        _ => format!("{clock} • sapa sisi di komen ya"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn guard_hash_ignores_bottom_overlay_band_but_sees_host_motion() {
        let mut a = ColorImage::new([64, 64], Color32::from_rgb(200, 100, 50));
        let b = a.clone();
        assert_eq!(frame_guard_hash(&a), frame_guard_hash(&b));
        // Change only in the bottom band (interaction overlay area).
        for y in 58..64 {
            for x in 0..64 {
                a.pixels[y * 64 + x] = Color32::WHITE;
            }
        }
        assert_eq!(frame_guard_hash(&a), frame_guard_hash(&b));
        // Change in the host area is seen.
        for y in 8..20 {
            for x in 8..20 {
                a.pixels[y * 64 + x] = Color32::WHITE;
            }
        }
        assert_ne!(frame_guard_hash(&a), frame_guard_hash(&b));
    }

    #[test]
    fn static_monitor_warns_once_per_escalation_and_recovers() {
        let t0 = Instant::now();
        let mut mon = StaticFrameMonitor::default();
        assert_eq!(mon.observe(7, t0, 30, 90), None);
        assert_eq!(mon.status(), GuardStatus::Moving);
        assert_eq!(mon.observe(7, t0 + Duration::from_secs(29), 30, 90), None);
        let warn = mon.observe(7, t0 + Duration::from_secs(31), 30, 90);
        assert!(matches!(warn, Some(GuardStatus::Static { level: 1, .. })));
        // No repeat spam at the same level.
        assert_eq!(mon.observe(7, t0 + Duration::from_secs(40), 30, 90), None);
        let crit = mon.observe(7, t0 + Duration::from_secs(95), 30, 90);
        assert!(matches!(crit, Some(GuardStatus::Static { level: 2, .. })));
        // Motion recovers and re-arms.
        assert_eq!(mon.observe(8, t0 + Duration::from_secs(96), 30, 90), None);
        assert_eq!(mon.status(), GuardStatus::Moving);
        assert!(mon
            .observe(8, t0 + Duration::from_secs(130), 30, 90)
            .is_some());
    }

    #[test]
    fn loop_detection_finds_repeating_hash_cycle_not_motion() {
        let t0 = Instant::now();
        let mut mon = StaticFrameMonitor::default();
        let cycle = [11u64, 22, 33, 44];
        let mut warned = None;
        for i in 0..16u64 {
            warned = mon
                .observe(cycle[(i % 4) as usize], t0 + Duration::from_secs(i), 30, 90)
                .or(warned);
        }
        assert_eq!(warned, Some(GuardStatus::Looping { period_secs: 4 }));
        // Irregular motion is not a loop.
        let mut mon2 = StaticFrameMonitor::default();
        for i in 0..30u64 {
            let h = i.wrapping_mul(0x9e37_79b9) ^ (i << 7);
            assert_eq!(
                mon2.observe(h, t0 + Duration::from_secs(i), 30, 90),
                None
            );
        }
        assert_eq!(mon2.status(), GuardStatus::Moving);
    }

    #[test]
    fn checklist_flags_static_loop_media_and_dead_mic() {
        let bad = evaluate_checklist(ChecklistInputs {
            frame_moving: false,
            frame_known: true,
            mic_active: false,
            visible_media_loop: true,
            visible_avatar_or_camera: false,
            gift_goal_target_coins: 50_000,
            interaction_overlay_present: false,
        });
        assert!(bad.iter().all(|item| !item.ok));
        let good = evaluate_checklist(ChecklistInputs {
            frame_moving: true,
            frame_known: true,
            mic_active: true,
            visible_media_loop: false,
            visible_avatar_or_camera: true,
            gift_goal_target_coins: 100,
            interaction_overlay_present: true,
        });
        assert!(good.iter().all(|item| item.ok));
    }

    #[test]
    fn restriction_duration_and_reproduced_detection_parse_notice() {
        let body = "Gifts are suspended and your LIVE is restricted in \
                    recommendations and search results for 10 minutes due \
                    to reproduced content, such as pre-recorded or copied content.";
        assert_eq!(parse_restriction_minutes(body), Some(10));
        assert!(is_reproduced_content_notice(
            "Gifting suspended and LIVE visibility restricted",
            body
        ));
        assert_eq!(parse_restriction_minutes("dibatasi selama 2 jam"), Some(120));
        assert_eq!(parse_restriction_minutes("no duration here"), None);
        assert!(!is_reproduced_content_notice("Network tip", "Low bandwidth"));
    }

    #[test]
    fn interaction_overlay_uses_only_real_data() {
        assert_eq!(
            interaction_overlay_text(Some(754), Some(("Scooby", "hallo sisi"))),
            "LIVE 12 mnt • Scooby: hallo sisi"
        );
        assert_eq!(
            interaction_overlay_text(None, None),
            "Siap LIVE • sapa sisi di komen ya"
        );
    }
}
