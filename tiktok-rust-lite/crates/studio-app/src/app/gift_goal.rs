//! Gift Goal (Target Hadiah) + Top 3 gifters (Top 3 Pemberi Hadiah).
//!
//! Counting rules, mirroring `LiveFeedState::ingest_im_events` so a combo
//! streak is never double-counted:
//! - A non-combo gift adds its full `diamonds` value once.
//! - A combo gift event carries the streak's *cumulative* diamonds, so only
//!   the delta since the previous event of the same streak
//!   (sender + gift + group) is added. `repeatEnd` closes the streak.
//! - The same per-event delta feeds both the goal total and the per-viewer
//!   totals behind the Top 3 ranking, so the two always agree.
//!
//! The goal target and collected total live in
//! `profile.live_feed_settings` (persisted); this state only holds the
//! session-scoped bits: active streaks, per-viewer totals (reset per
//! room/account, like the guest queue) and overlay sync throttling.

use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Scene text-source name recognised as the auto-updating Gift Goal overlay.
pub(in crate::app) const GIFT_GOAL_OVERLAY_NAME: &str = "Gift Goal (Target Hadiah)";
/// Scene text-source name recognised as the auto-updating Top 3 overlay.
pub(in crate::app) const TOP_GIFTERS_OVERLAY_NAME: &str = "Top 3 Pemberi Hadiah";

/// Minimum gap between overlay text re-renders. Combo streaks can emit many
/// events per second; re-rendering the overlay PNG for each one would fight
/// the performance work. A whole-percent change always syncs immediately.
pub(in crate::app) const OVERLAY_SYNC_MIN_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Default)]
pub(in crate::app) struct GifterTotal {
    pub username: String,
    pub display_id: String,
    pub diamonds: u64,
}

#[derive(Debug)]
pub(in crate::app) struct GiftGoalState {
    pub panel_open: bool,
    /// Active combo streaks: (user_id, gift_id, group_id) -> cumulative
    /// diamonds already counted for that streak.
    streaks: HashMap<(String, String, String), u64>,
    /// Per-viewer session totals keyed by user_id (username fallback).
    gifters: HashMap<String, GifterTotal>,
    last_overlay_sync: Option<Instant>,
    last_overlay_percent: Option<u64>,
}

impl Default for GiftGoalState {
    fn default() -> Self {
        Self {
            panel_open: true,
            streaks: HashMap::new(),
            gifters: HashMap::new(),
            last_overlay_sync: None,
            last_overlay_percent: None,
        }
    }
}

/// Indonesian thousands separator: 1234567 -> "1.234.567".
pub(in crate::app) fn format_coins(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Whole percent of target reached, capped at 100 for display. The collected
/// total itself keeps counting past the target.
pub(in crate::app) fn goal_percent(collected: u64, target: u64) -> u64 {
    if target == 0 {
        return 100;
    }
    ((collected as u128 * 100) / target as u128).min(100) as u64
}

pub(in crate::app) fn goal_overlay_text(collected: u64, target: u64) -> String {
    format!(
        "Target Hadiah: {}/{} koin ({}%)",
        format_coins(collected),
        format_coins(target),
        goal_percent(collected, target)
    )
}

impl GiftGoalState {
    /// New room / account switch: Top 3 and streaks start over. The goal
    /// collected total is NOT reset here (it persists in the profile until
    /// the host presses Reset), so a goal can span reconnects.
    pub(in crate::app) fn reset_session(&mut self) {
        self.streaks.clear();
        self.gifters.clear();
    }

    /// Scan one bridge `im.events` payload, adding gift deltas to
    /// `collected` and to the per-viewer totals. Returns diamonds added.
    pub(in crate::app) fn ingest_im_events(
        &mut self,
        data: &Value,
        collected: &mut u64,
    ) -> u64 {
        let Some(events) = data["events"].as_array() else {
            return 0;
        };
        let mut added = 0u64;
        for ev in events {
            if ev["kind"].as_str() != Some("gift") {
                continue;
            }
            let diamonds = ev["diamonds"].as_u64().unwrap_or(0);
            if diamonds == 0 {
                continue;
            }
            let user_id = ev["userId"].as_str().unwrap_or("").trim().to_string();
            let username = ev["username"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Viewer")
                .trim()
                .to_string();
            let display_id = ev["displayId"].as_str().unwrap_or("").trim().to_string();
            let is_combo = ev["isCombo"].as_bool().unwrap_or(false);
            let repeat_end = ev["repeatEnd"].as_bool().unwrap_or(false);

            let delta = if is_combo {
                let key = (
                    user_id.clone(),
                    ev["giftId"].as_str().unwrap_or("").to_string(),
                    ev["groupId"].as_str().unwrap_or("").to_string(),
                );
                let already = self.streaks.get(&key).copied().unwrap_or(0);
                let delta = diamonds.saturating_sub(already);
                if repeat_end {
                    self.streaks.remove(&key);
                } else {
                    self.streaks.insert(key, already.max(diamonds));
                }
                delta
            } else {
                diamonds
            };
            if delta == 0 {
                continue;
            }
            added = added.saturating_add(delta);
            *collected = collected.saturating_add(delta);

            let gifter_key = if user_id.is_empty() {
                format!("name:{username}")
            } else {
                user_id
            };
            let entry = self.gifters.entry(gifter_key).or_default();
            entry.username = username;
            if !display_id.is_empty() {
                entry.display_id = display_id;
            }
            entry.diamonds = entry.diamonds.saturating_add(delta);
        }
        added
    }

    /// Top gifters this session, highest first (name breaks ties so the
    /// order is stable between frames).
    pub(in crate::app) fn top_gifters(&self, limit: usize) -> Vec<GifterTotal> {
        let mut all: Vec<GifterTotal> = self
            .gifters
            .values()
            .filter(|g| g.diamonds > 0)
            .cloned()
            .collect();
        all.sort_by(|a, b| {
            b.diamonds
                .cmp(&a.diamonds)
                .then_with(|| a.username.cmp(&b.username))
        });
        all.truncate(limit);
        all
    }

    pub(in crate::app) fn top_gifters_overlay_text(&self) -> String {
        let top = self.top_gifters(3);
        if top.is_empty() {
            return "Top 3 Pemberi Hadiah\nBelum ada hadiah".to_string();
        }
        let mut lines = vec!["Top 3 Pemberi Hadiah".to_string()];
        for (i, g) in top.iter().enumerate() {
            lines.push(format!(
                "{}. {} - {} koin",
                i + 1,
                g.username,
                format_coins(g.diamonds)
            ));
        }
        lines.join("\n")
    }

    /// Whether the scene overlays should re-render now: forced by the host,
    /// a whole-percent change, or the throttle interval having passed.
    pub(in crate::app) fn overlay_sync_due(&mut self, percent: u64, force: bool) -> bool {
        let percent_changed = self.last_overlay_percent != Some(percent);
        let interval_passed = self
            .last_overlay_sync
            .is_none_or(|at| at.elapsed() >= OVERLAY_SYNC_MIN_INTERVAL);
        if force || percent_changed || interval_passed {
            self.last_overlay_sync = Some(Instant::now());
            self.last_overlay_percent = Some(percent);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gift(user: &str, name: &str, diamonds: u64, combo: bool, end: bool) -> Value {
        json!({"kind": "gift", "userId": user, "username": name, "giftId": "5655",
               "giftName": "Rose", "groupId": "g1", "count": 1,
               "diamonds": diamonds, "isCombo": combo, "repeatEnd": end})
    }

    #[test]
    fn combo_streak_counts_delta_once() {
        let mut s = GiftGoalState::default();
        let mut collected = 0u64;
        // Streak grows 1 -> 5 -> 15 cumulative, then ends: total must be 15.
        let data = json!({"events": [
            gift("1", "Nadia", 1, true, false),
            gift("1", "Nadia", 5, true, false),
            gift("1", "Nadia", 15, true, true),
            gift("2", "Budi", 100, false, true),
            {"kind": "chat", "userId": "3", "username": "Sari", "text": "halo"}
        ]});
        assert_eq!(s.ingest_im_events(&data, &mut collected), 115);
        assert_eq!(collected, 115);
        let top = s.top_gifters(3);
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].username, "Budi");
        assert_eq!(top[0].diamonds, 100);
        assert_eq!(top[1].diamonds, 15);
    }

    #[test]
    fn new_streak_after_repeat_end_counts_again() {
        let mut s = GiftGoalState::default();
        let mut collected = 0u64;
        let data = json!({"events": [
            gift("1", "Nadia", 10, true, true),
            gift("1", "Nadia", 3, true, true)
        ]});
        assert_eq!(s.ingest_im_events(&data, &mut collected), 13);
        assert_eq!(s.top_gifters(3)[0].diamonds, 13);
    }

    #[test]
    fn percent_caps_at_100_and_text_formats() {
        assert_eq!(goal_percent(350, 1000), 35);
        assert_eq!(goal_percent(1500, 1000), 100);
        assert_eq!(goal_percent(0, 1000), 0);
        assert_eq!(
            goal_overlay_text(350, 1000),
            "Target Hadiah: 350/1.000 koin (35%)"
        );
        assert_eq!(format_coins(1234567), "1.234.567");
    }

    #[test]
    fn top3_text_and_session_reset() {
        let mut s = GiftGoalState::default();
        let mut collected = 0u64;
        assert!(s.top_gifters_overlay_text().contains("Belum ada hadiah"));
        let data = json!({"events": [
            gift("1", "Nadia", 50, false, true),
            gift("2", "Budi", 200, false, true),
            gift("3", "Sari", 75, false, true),
            gift("4", "Dika", 10, false, true)
        ]});
        s.ingest_im_events(&data, &mut collected);
        let text = s.top_gifters_overlay_text();
        assert!(text.contains("1. Budi - 200 koin"));
        assert!(text.contains("2. Sari - 75 koin"));
        assert!(text.contains("3. Nadia - 50 koin"));
        assert!(!text.contains("Dika"));
        s.reset_session();
        assert!(s.top_gifters(3).is_empty());
        assert_eq!(collected, 335);
    }
}
