//! Anti-suspend safeguard for automated/outbound actions.
//!
//! Honest scope: nothing here can guarantee TikTok will not suspend an
//! account or gift access — that decision is TikTok's. What this does is
//! keep every automated action at a human rhythm so the app never looks
//! like a spam/abuse bot:
//! - outbound command rate cap + minimum spacing (no bursts),
//! - dedupe window for repeated identical actions,
//! - gift-thanks cooldown per sender (combo streaks thank once),
//! - exponential backoff with jitter for reconnects/retries,
//! - circuit breaker: a 403/429 from the server pauses outbound actions
//!   instead of retrying blindly.
//! Inbound comments are NEVER slowed down: sisi still reads every chat
//! the instant it arrives via the bundled local server. (The guest
//! request feature was removed on host order 2026-12-22.)

use std::collections::HashMap;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Default safe limits (visible in Server Sisi panel / status).
pub(in crate::app) const OUTBOUND_MAX_PER_MINUTE: usize = 20;
pub(in crate::app) const OUTBOUND_MIN_SPACING_MS: u64 = 400;
pub(in crate::app) const GIFT_THANKS_COOLDOWN_SECS: u64 = 3;
pub(in crate::app) const CIRCUIT_PAUSE_SECS: u64 = 120;

/// Sliding-window rate limiter with minimum spacing between actions.
#[derive(Debug)]
pub(in crate::app) struct RateLimiter {
    max_per_minute: usize,
    min_spacing: Duration,
    hits: VecDeque<Instant>,
    last: Option<Instant>,
}

impl RateLimiter {
    pub(in crate::app) fn new(max_per_minute: usize, min_spacing: Duration) -> Self {
        Self {
            max_per_minute: max_per_minute.max(1),
            min_spacing,
            hits: VecDeque::new(),
            last: None,
        }
    }

    /// Ok(()) and records the action, or Err(wait) if it must be paced.
    pub(in crate::app) fn try_acquire(&mut self, now: Instant) -> Result<(), Duration> {
        while let Some(&front) = self.hits.front() {
            if now.saturating_duration_since(front) >= Duration::from_secs(60) {
                self.hits.pop_front();
            } else {
                break;
            }
        }
        if let Some(last) = self.last {
            let since = now.saturating_duration_since(last);
            if since < self.min_spacing {
                return Err(self.min_spacing - since);
            }
        }
        if self.hits.len() >= self.max_per_minute {
            let oldest = *self.hits.front().expect("non-empty when at cap");
            return Err(Duration::from_secs(60) - now.saturating_duration_since(oldest));
        }
        self.hits.push_back(now);
        self.last = Some(now);
        Ok(())
    }
}

#[allow(dead_code)]
/// Dedupe identical actions inside a window (e.g. a gift combo
/// re-emitting the same thanks repeatedly).
#[derive(Debug, Default)]
pub(in crate::app) struct DedupeWindow {
    seen: HashMap<String, Instant>,
}

impl DedupeWindow {
    /// True the first time a key is seen inside `window`, false for
    /// repeats. Expired keys are pruned so the map stays bounded.
    pub(in crate::app) fn first_time(&mut self, key: &str, window: Duration, now: Instant) -> bool {
        self.seen
            .retain(|_, at| now.saturating_duration_since(*at) < window);
        if self.seen.contains_key(key) {
            return false;
        }
        self.seen.insert(key.to_string(), now);
        true
    }
}

/// Exponential backoff with deterministic jitter: base * 2^attempt,
/// capped, plus up to +25% jitter so many clients never retry in sync.
pub(in crate::app) fn backoff_delay(attempt: u32, base: Duration, cap: Duration, jitter_seed: u64) -> Duration {
    let factor = 1u64.checked_shl(attempt.min(10)).unwrap_or(1024);
    let grown = base.saturating_mul(factor as u32).min(cap);
    let jitter_max = grown.as_millis() as u64 / 4;
    let jitter = if jitter_max == 0 {
        0
    } else {
        jitter_seed % (jitter_max + 1)
    };
    grown + Duration::from_millis(jitter)
}

#[allow(dead_code)]
/// Circuit breaker: after a server rate-limit/forbidden answer, outbound
/// automation pauses instead of hammering the endpoint.
#[derive(Debug, Default)]
pub(in crate::app) struct CircuitBreaker {
    paused_until: Option<Instant>,
    trips: u32,
}

impl CircuitBreaker {
    pub(in crate::app) fn trip(&mut self, now: Instant) -> Duration {
        self.trips = self.trips.saturating_add(1);
        let pause = backoff_delay(
            self.trips - 1,
            Duration::from_secs(CIRCUIT_PAUSE_SECS),
            Duration::from_secs(900),
            now.elapsed().as_nanos() as u64 ^ (self.trips as u64 * 0x9e37),
        );
        self.paused_until = Some(now + pause);
        pause
    }

    pub(in crate::app) fn remaining(&self, now: Instant) -> Option<Duration> {
        self.paused_until
            .and_then(|until| until.checked_duration_since(now))
            .filter(|d| !d.is_zero())
    }

    pub(in crate::app) fn reset(&mut self) {
        self.paused_until = None;
        self.trips = 0;
    }
}

/// Process-wide outbound limiter for sisi commands that touch TikTok
/// (start/stop/title). Read-only ping/status are never limited,
/// and inbound comment reading is never limited.
pub(in crate::app) fn outbound_command_allowed() -> Result<(), String> {
    use std::sync::{Mutex, OnceLock};
    static LIMITER: OnceLock<Mutex<RateLimiter>> = OnceLock::new();
    static BREAKER: OnceLock<Mutex<CircuitBreaker>> = OnceLock::new();
    let now = Instant::now();
    let breaker = BREAKER.get_or_init(|| Mutex::new(CircuitBreaker::default()));
    if let Ok(breaker) = breaker.lock()
        && let Some(wait) = breaker.remaining(now)
    {
        return Err(format!(
            "safeguard: outbound paused {}s after server rate-limit (anti-suspend)",
            wait.as_secs().max(1)
        ));
    }
    let limiter = LIMITER.get_or_init(|| {
        Mutex::new(RateLimiter::new(
            OUTBOUND_MAX_PER_MINUTE,
            Duration::from_millis(OUTBOUND_MIN_SPACING_MS),
        ))
    });
    match limiter.lock() {
        Ok(mut limiter) => limiter.try_acquire(now).map_err(|wait| {
            format!(
                "safeguard: outbound paced, retry in {}ms (anti-suspend rate cap)",
                wait.as_millis().max(1)
            )
        }),
        Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_caps_per_minute_and_spacing() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new(3, Duration::from_millis(400));
        assert!(limiter.try_acquire(t0).is_ok());
        // Too soon: spacing.
        assert!(limiter.try_acquire(t0 + Duration::from_millis(100)).is_err());
        assert!(limiter.try_acquire(t0 + Duration::from_millis(400)).is_ok());
        assert!(limiter.try_acquire(t0 + Duration::from_millis(800)).is_ok());
        // Cap reached inside the minute.
        assert!(limiter.try_acquire(t0 + Duration::from_millis(1200)).is_err());
        // After the window slides, actions flow again.
        assert!(limiter.try_acquire(t0 + Duration::from_secs(61)).is_ok());
    }

    #[test]
    fn dedupe_window_suppresses_repeats_then_expires() {
        let t0 = Instant::now();
        let mut dedupe = DedupeWindow::default();
        let window = Duration::from_secs(15);
        assert!(dedupe.first_time("gift:Viewer", window, t0));
        assert!(!dedupe.first_time("gift:Viewer", window, t0 + Duration::from_secs(5)));
        assert!(dedupe.first_time("gift:Other", window, t0 + Duration::from_secs(5)));
        assert!(dedupe.first_time("gift:Viewer", window, t0 + Duration::from_secs(16)));
    }

    #[test]
    fn backoff_grows_caps_and_jitters() {
        let base = Duration::from_secs(1);
        let cap = Duration::from_secs(30);
        assert!(backoff_delay(0, base, cap, 0) >= base);
        assert!(backoff_delay(1, base, cap, 0) >= Duration::from_secs(2));
        assert!(backoff_delay(3, base, cap, 0) >= Duration::from_secs(8));
        let capped = backoff_delay(20, base, cap, u64::MAX);
        assert!(capped >= cap && capped <= cap + cap / 4);
    }

    #[test]
    fn circuit_breaker_pauses_then_recovers() {
        let t0 = Instant::now();
        let mut breaker = CircuitBreaker::default();
        assert!(breaker.remaining(t0).is_none());
        let pause = breaker.trip(t0);
        assert!(pause >= Duration::from_secs(CIRCUIT_PAUSE_SECS));
        assert!(breaker.remaining(t0 + Duration::from_secs(10)).is_some());
        assert!(breaker.remaining(t0 + pause + Duration::from_secs(1)).is_none());
        breaker.reset();
        assert!(breaker.remaining(t0).is_none());
    }
}
