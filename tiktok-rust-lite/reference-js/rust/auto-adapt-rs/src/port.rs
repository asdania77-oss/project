//! The Rust port of `src/auto_adapt.js`.
//! Provenance: TikTok LIVE Studio 1.41.2 (`8504.a255e9e0.js` diagnosis_config_v2 & Starship auto-adapt).

#![forbid(unsafe_code)]

use serde_json::{Value, json};

const CPU_USAGE_LIMIT: f64 = 0.90;
const MEMORY_USAGE_LIMIT: f64 = 0.85;
const GPU_3D_USAGE_LIMIT: f64 = 0.85;
const RENDER_NO_STUTTER_LIMIT: f64 = 0.90;
const ENCODE_NO_STUTTER_LIMIT: f64 = 0.90;
const PUSH_NO_STUTTER_LIMIT: f64 = 0.90;

fn js_math_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

fn js_trunc(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return if x == 0.0 { 0.0 } else { x };
    }
    x.trunc()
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

fn js_truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

fn finite_field_or(obj: &serde_json::Map<String, Value>, key: &str, default: f64) -> f64 {
    obj.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn gear_ladder(short_side: f64, fps: f64) -> i32 {
    if short_side >= 1080.0 && fps > 30.0 {
        3
    } else if short_side >= 1080.0 {
        2
    } else if short_side >= 720.0 && fps > 30.0 {
        1
    } else if short_side >= 720.0 {
        0
    } else {
        -1
    }
}

struct GearSpec {
    short_side: i64,
    long_side: i64,
    fps: i64,
    bitrate_kbps: i64,
}

fn gear_spec(gear_index: i32) -> GearSpec {
    if gear_index >= 3 {
        GearSpec {
            short_side: 1080,
            long_side: 1920,
            fps: 60,
            bitrate_kbps: 6000,
        }
    } else if gear_index == 2 {
        GearSpec {
            short_side: 1080,
            long_side: 1920,
            fps: 30,
            bitrate_kbps: 4500,
        }
    } else if gear_index == 1 {
        GearSpec {
            short_side: 720,
            long_side: 1280,
            fps: 60,
            bitrate_kbps: 4000,
        }
    } else if gear_index == 0 {
        GearSpec {
            short_side: 720,
            long_side: 1280,
            fps: 30,
            bitrate_kbps: 2500,
        }
    } else {
        GearSpec {
            short_side: 480,
            long_side: 854,
            fps: 30,
            bitrate_kbps: 1200,
        }
    }
}

/// Port of `computeClientTimeDiffMs` (`src/auto_adapt.js:21`).
pub fn compute_client_time_diff_ms(
    req_start_ms: f64,
    resp_end_ms: f64,
    server_now_ms: f64,
) -> Result<f64, String> {
    if !req_start_ms.is_finite() || !resp_end_ms.is_finite() || !server_now_ms.is_finite() {
        return Ok(0.0);
    }
    let midpoint = req_start_ms + (resp_end_ms - req_start_ms) / 2.0;
    Ok(js_math_round(server_now_ms - midpoint))
}

/// Port of `evaluateAutoAdaptJson` (`src/auto_adapt.js:51`).
pub fn evaluate_auto_adapt_json(metrics_json: String) -> Result<String, String> {
    let parsed: Value = match serde_json::from_str(&metrics_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    let Some(m) = parsed.as_object() else {
        return Ok(String::new());
    };

    let cpu = finite_field_or(m, "cpuUsage", 0.0);
    let mem = finite_field_or(m, "memoryUsage", 0.0);
    let gpu = finite_field_or(m, "gpu3dUsage", 0.0);
    let render_ok = finite_field_or(m, "renderNoStutterRatio", 1.0);
    let encode_ok = finite_field_or(m, "encodeNoStutterRatio", 1.0);
    let push_ok = finite_field_or(m, "pushNoStutterRatio", 1.0);

    let is_portrait = js_truthy(m.get("isPortrait"));
    let raw_w = js_trunc(finite_field_or(m, "currentWidth", 0.0));
    let raw_h = js_trunc(finite_field_or(m, "currentHeight", 1080.0));
    let short_side = if raw_w > 0.0 { raw_w.min(raw_h) } else { raw_h };
    let current_fps = js_trunc(finite_field_or(m, "currentFps", 60.0));
    let raw_br = finite_field_or(m, "currentBitrateKbps", 0.0);
    let current_bitrate = if raw_br > 0.0 {
        js_math_round(raw_br)
    } else {
        6000.0
    };

    let perf_overload = cpu >= CPU_USAGE_LIMIT
        || mem >= MEMORY_USAGE_LIMIT
        || gpu >= GPU_3D_USAGE_LIMIT
        || render_ok < RENDER_NO_STUTTER_LIMIT
        || encode_ok < ENCODE_NO_STUTTER_LIMIT;
    let net_overload = push_ok < PUSH_NO_STUTTER_LIMIT;

    let cur_gear = gear_ladder(short_side, current_fps);

    if !perf_overload && !net_overload {
        let min_br = js_math_round((current_bitrate / 2.0).max(500.0));
        let cur_spec = gear_spec(cur_gear);
        let (w, h) = if is_portrait {
            (cur_spec.short_side, cur_spec.long_side)
        } else {
            (cur_spec.long_side, cur_spec.short_side)
        };
        let abr_str = serde_json::to_string(&json!({
            "up": js_num_value(current_bitrate),
            "down": js_num_value(min_br),
        }))
        .map_err(|e| format!("Error: {e}"))?;

        let out = json!({
            "action": "hold",
            "reason": "none",
            "width": w,
            "height": h,
            "fps": js_num_value(current_fps),
            "bitrateKbps": js_num_value(current_bitrate),
            "minBitrateKbps": js_num_value(min_br),
            "abrStrategy": abr_str,
        });
        return serde_json::to_string(&out).map_err(|e| format!("Error: {e}"));
    }

    let next_gear = if cur_gear >= 3 {
        0
    } else {
        (cur_gear - 1).max(-1)
    };
    let next_spec = gear_spec(next_gear);
    let (next_width, next_height) = if is_portrait {
        (next_spec.short_side, next_spec.long_side)
    } else {
        (next_spec.long_side, next_spec.short_side)
    };
    let min_bitrate_kbps = ((next_spec.bitrate_kbps as f64) / 2.0).max(500.0).round() as i64;
    let reason = if perf_overload { "perf" } else { "net" };

    let abr_str = serde_json::to_string(&json!({
        "up": next_spec.bitrate_kbps,
        "down": min_bitrate_kbps,
    }))
    .map_err(|e| format!("Error: {e}"))?;

    let out = json!({
        "action": "downgrade",
        "reason": reason,
        "width": next_width,
        "height": next_height,
        "fps": next_spec.fps,
        "bitrateKbps": next_spec.bitrate_kbps,
        "minBitrateKbps": min_bitrate_kbps,
        "abrStrategy": abr_str,
    });
    serde_json::to_string(&out).map_err(|e| format!("Error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtt_midpoint_clock_diff() {
        assert_eq!(
            compute_client_time_diff_ms(1000.0, 1200.0, 1500.0),
            Ok(400.0)
        );
        assert_eq!(
            compute_client_time_diff_ms(f64::NAN, 1200.0, 1500.0),
            Ok(0.0)
        );
    }

    #[test]
    fn cpu_overload_downgrades_1080p60_to_720p30() {
        let res = evaluate_auto_adapt_json(
            r#"{"cpuUsage":0.95,"currentHeight":1080,"currentFps":60,"currentBitrateKbps":6000}"#
                .to_string(),
        )
        .expect("ok");
        assert!(res.contains("\"action\":\"downgrade\""));
        assert!(res.contains("\"reason\":\"perf\""));
        assert!(res.contains("\"height\":720"));
    }

    #[test]
    fn non_object_json_returns_empty_string() {
        assert_eq!(
            evaluate_auto_adapt_json("null".to_string()),
            Ok(String::new())
        );
        assert_eq!(
            evaluate_auto_adapt_json("bad".to_string()),
            Ok(String::new())
        );
    }
}
