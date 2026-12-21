//! The Rust port of `src/ingest_selector.js`.
//! Provenance: TikTok LIVE Studio 1.41.2 (`main-bundle.js` ls_rtmp & `8504.a255e9e0.js` oe/oi/s_).

#![forbid(unsafe_code)]

use serde_json::{Map, Value, json};

const STREAM_TYPE_LIVE_RTMP: i64 = 1;
const STREAM_TYPE_LIVE_BYTE_RTMP: i64 = 6;
const STREAM_TYPE_LIVE_BYTE_RTMPQ: i64 = 7;
const STREAM_TYPE_LIVE_BYTE_RTMPS: i64 = 8;
const STREAM_TYPE_ANCHOR_NET: i64 = 12;
const ABR_STRATEGY_COMMON: i64 = 1;
const AUDIO_TRACK_0: i64 = 0;
const TIKTOK_STUDIO_PC_AID: i64 = 8311;

struct ProtoCfg {
    disable: bool,
    retry_times: i64,
    retry_interval: i64,
}

fn push_proto_cfg(scheme: &str) -> Option<ProtoCfg> {
    match scheme {
        "rtmp" => Some(ProtoCfg {
            disable: false,
            retry_times: 5,
            retry_interval: 5,
        }),
        "rtmps" => Some(ProtoCfg {
            disable: true,
            retry_times: 1,
            retry_interval: 5,
        }),
        "rtmpq" => Some(ProtoCfg {
            disable: false,
            retry_times: 1,
            retry_interval: 5,
        }),
        _ => None,
    }
}

fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

fn js_math_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return if x == 0.0 { 0.0 } else { x };
    }
    let f = x.floor();
    if x - f >= 0.5 { f + 1.0 } else { f }
}

fn expand_ryu_scientific_to_fixed(mant: &str, exp: i32) -> String {
    let (sign, digits_dot) = match mant.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mant),
    };
    let (int_part, frac_part) = match digits_dot.split_once('.') {
        Some((i, f)) => (i, if f == "0" { "" } else { f }),
        None => (digits_dot, ""),
    };
    let all_digits = format!("{int_part}{frac_part}");
    let dec_pos = (int_part.len() as i32) + exp;
    if dec_pos <= 0 {
        let zeros = "0".repeat((-dec_pos) as usize);
        let trimmed = all_digits.trim_end_matches('0');
        format!("{sign}0.{zeros}{trimmed}")
    } else if (dec_pos as usize) >= all_digits.len() {
        let zeros = "0".repeat((dec_pos as usize) - all_digits.len());
        format!("{sign}{all_digits}{zeros}")
    } else {
        let split = dec_pos as usize;
        format!("{sign}{}.{}", &all_digits[..split], &all_digits[split..])
    }
}

fn js_int_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x == f64::INFINITY {
        return "Infinity".to_string(); // recorded-literal: ECMA-262 Number::toString
    }
    if x == f64::NEG_INFINITY {
        return "-Infinity".to_string(); // recorded-literal: ECMA-262 Number::toString
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let abs = x.abs();
    if abs < 1e21
        && x.fract() == 0.0
        && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(&x)
    {
        return (x as i64).to_string();
    }
    let s = serde_json::to_string(&x).unwrap_or_else(|_| x.to_string());
    if let Some((mant, exp_str)) = s.split_once('e') {
        let clean_mant = mant.strip_suffix(".0").unwrap_or(mant);
        if (1e-6..1e21).contains(&abs)
            && let Ok(exp_num) = exp_str.parse::<i32>()
        {
            return expand_ryu_scientific_to_fixed(clean_mant, exp_num);
        }
        if !exp_str.starts_with('-') && !exp_str.starts_with('+') {
            return format!("{clean_mant}e+{exp_str}");
        }
        return format!("{clean_mant}e{exp_str}");
    }
    s.strip_suffix(".0").unwrap_or(&s).to_string()
}

fn js_value_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Bool(true)) => "true".to_string(),
        Some(Value::Number(n)) => {
            if let Some(f) = n.as_f64() {
                if f == 0.0 {
                    String::new()
                } else {
                    js_int_to_string(f)
                }
            } else {
                n.to_string()
            }
        }
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                _ => js_value_to_string(Some(item)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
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

/// Port of `buildHttpDnsRequestJson` (`src/ingest_selector.js:28`).
pub fn build_http_dns_request_json(
    hostname: String,
    semicolon_ips: String,
) -> Result<String, String> {
    let host = js_trim(&hostname);
    let mut unique_ips: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for part in semicolon_ips.split(';') {
        let ip = js_trim(part);
        if !ip.is_empty() && !seen.iter().any(|x| x == ip) {
            seen.push(ip.to_string());
            unique_ips.push(Value::String(ip.to_string()));
        }
    }

    let mut ips_map = Map::new();
    if !host.is_empty() {
        ips_map.insert(host.to_string(), Value::Array(unique_ips));
    }

    let domain_names = if host.is_empty() {
        Vec::new()
    } else {
        vec![Value::String(host.to_string())]
    };

    let body = json!({
        "HTTPDNSRequest": {
            "Enabled": true,
            "DomainNames": domain_names,
            "IsNeedIPV6": true
        },
        "SelectNodeRequest": {
            "Enabled": true,
            "IsNeedIPV6": true,
            "IPs": Value::Object(ips_map)
        },
        "GetDomainInfosRequest": {
            "Enabled": true
        },
        "RecommendSettingsRequest": {
            "Enabled": true,
            "BusinessInfo": {
                "ProjectKeys": ["mediasdk"]
            }
        }
    });

    serde_json::to_string(&body).map_err(|e| format!("Error: {e}"))
}

fn extract_scheme(raw_url: &str) -> String {
    let Some(idx) = raw_url.find("://") else {
        return String::new();
    };
    if idx == 0 {
        return String::new();
    }
    raw_url[..idx].to_lowercase()
}

fn replace_or_append_pri_param(raw_url: &str, pri_value: &str) -> String {
    let (before_hash, hash_part) = match raw_url.find('#') {
        Some(h) => (&raw_url[..h], &raw_url[h..]),
        None => (raw_url, ""),
    };
    let Some(q_idx) = before_hash.find('?') else {
        return format!("{before_hash}?pri={pri_value}{hash_part}");
    };
    let base = &before_hash[..q_idx];
    let query = &before_hash[q_idx + 1..];
    let mut kept: Vec<&str> = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let key = match pair.find('=') {
            Some(eq) => &pair[..eq],
            None => pair,
        };
        if key != "pri" {
            kept.push(pair);
        }
    }
    let pri_entry = format!("pri={pri_value}");
    kept.push(&pri_entry);
    format!("{base}?{}{hash_part}", kept.join("&"))
}

/// Port of `classifyPushUrlJson` (`src/ingest_selector.js:104`).
pub fn classify_push_url_json(
    raw_url: String,
    net_mode: f64,
    now_ms: f64,
    cdn_ips_semicolon: String,
) -> Result<String, String> {
    let trimmed = js_trim(&raw_url);
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let scheme = extract_scheme(trimmed);
    if scheme != "rtmp" && scheme != "rtmps" && scheme != "rtmpq" {
        return Ok(String::new());
    }
    let Some(proto_cfg) = push_proto_cfg(&scheme) else {
        return Ok(String::new());
    };
    if proto_cfg.disable {
        return Ok(String::new());
    }

    let mut final_url = trimmed.to_string();
    let stream_type = if scheme == "rtmp" {
        let pri = js_int_to_string(now_ms.trunc());
        final_url = replace_or_append_pri_param(trimmed, &pri);
        STREAM_TYPE_LIVE_RTMP
    } else if scheme == "rtmps" {
        if net_mode == 1.0 {
            STREAM_TYPE_ANCHOR_NET
        } else {
            STREAM_TYPE_LIVE_BYTE_RTMPS
        }
    } else if scheme == "rtmpq" {
        STREAM_TYPE_LIVE_BYTE_RTMPQ
    } else {
        STREAM_TYPE_LIVE_BYTE_RTMP
    };

    let parts: Vec<&str> = final_url.split('/').collect();
    if parts.len() < 4 {
        return Ok(String::new());
    }
    let base_url = parts[..parts.len() - 1].join("/");
    let stream_key = parts[parts.len() - 1];

    let out = json!({
        "fullUrl": final_url,
        "url": base_url,
        "key": stream_key,
        "reconnectCount": proto_cfg.retry_times,
        "reconnectTime": proto_cfg.retry_interval,
        "type": stream_type,
        "cdnIps": cdn_ips_semicolon,
    });
    serde_json::to_string(&out).map_err(|e| format!("Error: {e}"))
}

/// Port of `buildSeiPayloadJson` (`src/ingest_selector.js:153`).
pub fn build_sei_payload_json(uid: String, room_id: String, now_ms: f64) -> Result<String, String> {
    let ts_sec = js_math_round(now_ms / 1000.0);
    let out = json!({
        "uid": uid,
        "roomId": room_id,
        "aid": TIKTOK_STUDIO_PC_AID,
        "timestamp": js_int_to_string(ts_sec),
    });
    serde_json::to_string(&out).map_err(|e| format!("Error: {e}"))
}

/// Port of `buildStartStreamConfigJson` (`src/ingest_selector.js:168`).
pub fn build_start_stream_config_json(input_json: String) -> Result<String, String> {
    let parsed: Value = match serde_json::from_str(&input_json) {
        Ok(v) => v,
        Err(_) => return Ok(String::new()),
    };
    let Some(inp) = parsed.as_object() else {
        return Ok(String::new());
    };
    if !js_truthy(inp.get("streamId")) {
        return Ok(String::new());
    }

    let stream_id = js_value_to_string(inp.get("streamId"));
    let room_id = js_value_to_string(inp.get("roomId"));
    let uid = js_value_to_string(inp.get("uid"));
    let now_ms = inp
        .get("nowMs")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let net_mode = inp
        .get("netMode")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map_or(0.0, f64::trunc);
    let cdn_ips = js_value_to_string(inp.get("cdnIps"));

    let primary_url = js_value_to_string(inp.get("primaryPushUrl"));
    let fallback_url = js_value_to_string(inp.get("fallbackRtmpUrl"));

    let primary_raw = classify_push_url_json(primary_url, net_mode, now_ms, cdn_ips.clone())?;
    let fallback_raw = classify_push_url_json(fallback_url, 0.0, now_ms, cdn_ips)?;

    let primary_obj: Option<Map<String, Value>> = if primary_raw.is_empty() {
        None
    } else {
        serde_json::from_str(&primary_raw).ok()
    };
    let fallback_obj: Option<Map<String, Value>> = if fallback_raw.is_empty() {
        None
    } else {
        serde_json::from_str(&fallback_raw).ok()
    };

    let Some(chosen_primary) = primary_obj.as_ref().or(fallback_obj.as_ref()) else {
        return Ok(String::new());
    };

    let mut url_params: Map<String, Value> = Map::new();
    if let Some(Value::String(param_str)) = inp.get("rtmpPushUrlParams")
        && !param_str.is_empty()
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(param_str)
    {
        url_params = map;
    }

    let vpaas_config = match url_params.get("quic") {
        Some(q) if js_truthy(Some(q)) => serde_json::to_string(q).unwrap_or_else(|_| "{}".into()),
        _ => "{}".to_string(),
    };
    let plain_text = build_sei_payload_json(uid, room_id.clone(), now_ms)?;

    let bitrate_kbps = inp
        .get("bitrateKbps")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(8000_i64, |v| js_math_round(v) as i64);
    let min_bitrate_kbps = js_math_round(((bitrate_kbps as f64) / 2.0).max(500.0)) as i64;
    let audio_bitrate_kbps = inp
        .get("audioBitrateKbps")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(160_i64, |v| js_math_round(v) as i64);
    let audio_codec_raw = js_value_to_string(inp.get("audioCodecName"));
    let audio_codec_name = if audio_codec_raw.is_empty() {
        "aac".to_string()
    } else {
        audio_codec_raw
    };
    let width = inp
        .get("width")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map_or(1920_i64, |v| v.trunc() as i64);
    let height = inp
        .get("height")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map_or(1080_i64, |v| v.trunc() as i64);
    let is_portrait = height > width;
    let topic_type = if js_truthy(inp.get("isGameTopic")) {
        1_i64
    } else {
        0_i64
    };

    let mut stream_info = Map::new();
    for k in [
        "fullUrl",
        "url",
        "key",
        "reconnectCount",
        "reconnectTime",
        "type",
        "cdnIps",
    ] {
        if let Some(val) = chosen_primary.get(k) {
            stream_info.insert(k.to_string(), val.clone());
        }
    }
    stream_info.insert("cipher".into(), Value::String(room_id));
    stream_info.insert("plainText".into(), Value::String(plain_text.clone()));
    stream_info.insert("delay".into(), Value::from(0));
    stream_info.insert("vpaasConfig".into(), Value::String(vpaas_config.clone()));

    if let Some(Value::Object(push_base)) = url_params.get("PushBase")
        && js_truthy(push_base.get("support_low_latency"))
        && js_truthy(push_base.get("rtp_token_map"))
        && let Some(rtp_map) = push_base.get("rtp_token_map")
        && let Ok(s) = serde_json::to_string(rtp_map)
    {
        stream_info.insert("rtpTokenMap".into(), Value::String(s));
    }

    let chosen_type = chosen_primary
        .get("type")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let is_primary_plain_rtmp = chosen_type == STREAM_TYPE_LIVE_RTMP;

    let fallback_stream_info = if is_primary_plain_rtmp {
        Value::Null
    } else if let Some(fb) = fallback_obj.as_ref() {
        let mut fb_map = Map::new();
        for k in [
            "fullUrl",
            "url",
            "key",
            "reconnectCount",
            "reconnectTime",
            "type",
            "cdnIps",
        ] {
            if let Some(val) = fb.get(k) {
                fb_map.insert(k.to_string(), val.clone());
            }
        }
        fb_map.insert("cipher".into(), Value::String(stream_id.clone()));
        fb_map.insert("plainText".into(), Value::String(plain_text));
        fb_map.insert("delay".into(), Value::from(0));
        fb_map.insert("vpaasConfig".into(), Value::String(vpaas_config));
        Value::Object(fb_map)
    } else {
        Value::Null
    };

    let out = json!({
        "streamId": stream_id,
        "streamInfo": Value::Object(stream_info),
        "topicType": topic_type,
        "videoModelId": 0,
        "videoCodec": {
            "bitrate": bitrate_kbps
        },
        "audioCodec": {
            "codecName": audio_codec_name,
            "bitrate": audio_bitrate_kbps
        },
        "strategy": {
            "strategy": ABR_STRATEGY_COMMON,
            "minBitrate": min_bitrate_kbps
        },
        "audioTrack": AUDIO_TRACK_0,
        "fallbackStreamInfo": fallback_stream_info,
        "flvMetadataOrientation": if is_portrait { "vertical" } else { "horizontal" }
    });

    serde_json::to_string(&out).map_err(|e| format!("Error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtmpq_uses_stream_type_7() {
        let res = classify_push_url_json(
            "rtmpq://quic.tiktokcdn.com/live/s1".into(),
            0.0,
            1700000000000.0,
            "1.1.1.1".into(),
        )
        .expect("ok");
        assert!(res.contains("\"type\":7"));
    }

    #[test]
    fn rtmp_replaces_existing_pri_preserving_token() {
        let res = classify_push_url_json(
            "rtmp://push.tiktokv.com/live/s1?token=abc&pri=111".into(),
            0.0,
            1700000099000.0,
            String::new(),
        )
        .expect("ok");
        assert!(res.contains("token=abc&pri=1700000099000"));
        assert!(!res.contains("pri=111"));
    }

    #[test]
    fn sei_carries_aid_8311() {
        let sei = build_sei_payload_json("u1".into(), "r1".into(), 1700000005000.0).expect("ok");
        assert_eq!(
            sei,
            r#"{"uid":"u1","roomId":"r1","aid":8311,"timestamp":"1700000005"}"#
        );
    }
}
