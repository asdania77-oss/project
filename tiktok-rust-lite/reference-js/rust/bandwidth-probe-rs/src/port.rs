//! The Rust port of `src/bandwidth_probe.js`.
//! Provenance: TikTok LIVE Studio 1.41.2 (`8504.a255e9e0.js` speedtest_bandwidth_level & reservation).

#![forbid(unsafe_code)]

use serde_json::{Value, json};

const LEVEL_1_MAX_BPS: f64 = 2_977_955.84;
const LEVEL_2_MAX_BPS: f64 = 5_599_395.84;

const DUAL_RESERVE_T1_BPS: f64 = 6_300_654.592;
const DUAL_RESERVE_T2_BPS: f64 = 14_002_429.952;
const DUAL_RESERVE_T3_BPS: f64 = 15_869_420.544;

fn js_math_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return if x == 0.0 { 0.0 } else { x };
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

fn js_num_value(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Null;
    }
    if x.fract() == 0.0 && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(&x) {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// Port of `classifyBandwidthLevel` (`src/bandwidth_probe.js:18`).
pub fn classify_bandwidth_level(upload_bps: f64) -> Result<f64, String> {
    if !upload_bps.is_finite() || upload_bps < LEVEL_1_MAX_BPS {
        return Ok(1.0);
    }
    if upload_bps < LEVEL_2_MAX_BPS {
        return Ok(2.0);
    }
    Ok(3.0)
}

/// Port of `computeDualReservationFactor` (`src/bandwidth_probe.js:33`).
pub fn compute_dual_reservation_factor(upload_bps: f64) -> Result<f64, String> {
    if !upload_bps.is_finite() || upload_bps < DUAL_RESERVE_T1_BPS {
        return Ok(0.0);
    }
    if upload_bps < DUAL_RESERVE_T2_BPS {
        return Ok(0.05);
    }
    if upload_bps < DUAL_RESERVE_T3_BPS {
        return Ok(0.15);
    }
    Ok(0.25)
}

/// Port of `recommendStreamProfileJson` (`src/bandwidth_probe.js:53`).
pub fn recommend_stream_profile_json(
    upload_bps: f64,
    is_dual_canvas: bool,
    is_portrait: bool,
) -> Result<String, String> {
    let safe_bps = if upload_bps.is_finite() && upload_bps > 0.0 {
        upload_bps
    } else {
        0.0
    };
    let level = classify_bandwidth_level(safe_bps)?;
    let reservation_factor = if is_dual_canvas {
        compute_dual_reservation_factor(safe_bps)?
    } else {
        0.0
    };
    let usable_bps = safe_bps * (1.0 - reservation_factor);
    let usable_kbps = usable_bps / 1000.0;

    let (short_side, long_side, fps, bitrate_kbps) = if level == 1.0 {
        let raw = js_math_round(usable_kbps * 0.75);
        let chosen = if raw > 0.0 { raw } else { 1500.0 };
        (720_i64, 1280_i64, 30_i64, chosen.clamp(800.0, 2500.0))
    } else if level == 2.0 {
        let raw = js_math_round(usable_kbps * 0.75);
        (720_i64, 1280_i64, 60_i64, raw.clamp(2500.0, 4500.0))
    } else {
        let raw = js_math_round(usable_kbps * 0.75);
        (1080_i64, 1920_i64, 60_i64, raw.clamp(4500.0, 8000.0))
    };

    let min_bitrate_kbps = js_math_round((bitrate_kbps / 2.0).max(500.0));
    let (width, height) = if is_portrait {
        (short_side, long_side)
    } else {
        (long_side, short_side)
    };

    let obj = json!({
        "level": js_num_value(level),
        "reservationFactor": js_num_value(reservation_factor),
        "width": width,
        "height": height,
        "fps": fps,
        "bitrateKbps": js_num_value(bitrate_kbps),
        "minBitrateKbps": js_num_value(min_bitrate_kbps),
    });

    serde_json::to_string(&obj).map_err(|e| format!("Error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_tier_boundaries_match_1_41_2() {
        assert_eq!(classify_bandwidth_level(f64::NAN), Ok(1.0));
        assert_eq!(classify_bandwidth_level(2_977_955.83), Ok(1.0));
        assert_eq!(classify_bandwidth_level(2_977_955.84), Ok(2.0));
        assert_eq!(classify_bandwidth_level(5_599_395.83), Ok(2.0));
        assert_eq!(classify_bandwidth_level(5_599_395.84), Ok(3.0));
    }

    #[test]
    fn dual_reservation_brackets_match_1_41_2() {
        assert_eq!(compute_dual_reservation_factor(5_000_000.0), Ok(0.0));
        assert_eq!(compute_dual_reservation_factor(7_000_000.0), Ok(0.05));
        assert_eq!(compute_dual_reservation_factor(15_000_000.0), Ok(0.15));
        assert_eq!(compute_dual_reservation_factor(17_000_000.0), Ok(0.25));
    }

    #[test]
    fn recommend_profile_swaps_portrait_dimensions() {
        let s = recommend_stream_profile_json(10_000_000.0, false, true).expect("json");
        assert!(s.contains("\"width\":1080"));
        assert!(s.contains("\"height\":1920"));
        assert!(s.contains("\"level\":3"));
    }
}
