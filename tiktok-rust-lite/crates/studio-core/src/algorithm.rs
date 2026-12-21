use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamProfile {
    pub level: u8,
    pub reservation_factor: f64,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub bitrate_kbps: i32,
    pub min_bitrate_kbps: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartStreamInput {
    pub stream_id: String,
    pub room_id: String,
    pub uid: String,
    pub now_ms: i64,
    pub primary_push_url: String,
    pub fallback_rtmp_url: String,
    pub rtmp_push_url_params: String,
    pub bitrate_kbps: i32,
    pub audio_bitrate_kbps: i32,
    #[serde(default = "default_audio_codec_name")]
    pub audio_codec_name: String,
    pub width: i32,
    pub height: i32,
    pub is_game_topic: bool,
    pub net_mode: i32,
    pub cdn_ips: String,
}

fn default_audio_codec_name() -> String {
    "FDK_AAC".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHealthMetrics {
    pub cpu_usage: f64,
    pub memory_usage: f64,
    pub gpu3d_usage: f64,
    pub render_no_stutter_ratio: f64,
    pub encode_no_stutter_ratio: f64,
    pub push_no_stutter_ratio: f64,
    pub current_width: i32,
    pub current_height: i32,
    pub current_fps: i32,
    pub current_bitrate_kbps: i32,
    pub is_portrait: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoAdaptDecision {
    pub action: String,
    pub reason: String,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub bitrate_kbps: i32,
    pub min_bitrate_kbps: i32,
    pub abr_strategy: String,
}

fn extract_hostname(raw_url: &str) -> Option<String> {
    let (_, after_scheme) = raw_url.trim().split_once("://")?;
    let host_port = after_scheme.split(['/', '?', '#']).next()?;
    let host = host_port.split(':').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

pub fn recommend_profile(upload_bps: f64, is_portrait: bool) -> Result<StreamProfile, String> {
    let raw =
        bandwidth_probe_rs::port::recommend_stream_profile_json(upload_bps, false, is_portrait)?;
    serde_json::from_str(&raw)
        .map_err(|e| format!("Failed to parse recommended stream profile: {e}"))
}

pub fn build_http_dns_request(
    push_url: &str,
    local_ips: &[String],
) -> Result<(String, String), String> {
    let host = extract_hostname(push_url)
        .ok_or_else(|| format!("Push URL does not contain a valid hostname: {push_url}"))?;
    let joined_ips = local_ips.join(";");
    let payload = ingest_selector_rs::port::build_http_dns_request_json(host.clone(), joined_ips)?;
    Ok((host, payload))
}

pub fn build_start_stream_config(input: &StartStreamInput) -> Result<Value, String> {
    let mut normalized = input.clone();
    if normalized.audio_codec_name.trim().is_empty() {
        normalized.audio_codec_name = default_audio_codec_name();
    }
    let input_json = serde_json::to_string(&normalized)
        .map_err(|e| format!("Failed to serialize stream parameters: {e}"))?;
    let raw = ingest_selector_rs::port::build_start_stream_config_json(input_json)?;
    if raw.is_empty() {
        return Err(
            "StartStream configuration rejected: push URL or streamId is empty or unsupported"
                .into(),
        );
    }
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse StartStream payload: {e}"))
}

pub fn compute_clock_offset_ms(
    req_start_ms: i64,
    resp_end_ms: i64,
    server_now_ms: i64,
) -> Result<i64, String> {
    let diff = auto_adapt_rs::port::compute_client_time_diff_ms(
        req_start_ms as f64,
        resp_end_ms as f64,
        server_now_ms as f64,
    )?;
    Ok(diff as i64)
}

pub fn evaluate_auto_adapt(metrics: &LiveHealthMetrics) -> Result<AutoAdaptDecision, String> {
    let metrics_json = serde_json::to_string(metrics)
        .map_err(|e| format!("Failed to serialize live performance metrics: {e}"))?;
    let raw = auto_adapt_rs::port::evaluate_auto_adapt_json(metrics_json)?;
    if raw.is_empty() {
        return Err("Auto-adapt evaluation returned an empty response".into());
    }
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse auto-adapt decision: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_core_calls_gated_rust_anything_crates_end_to_end() {
        let prof = recommend_profile(8_000_000.0, false).expect("profile");
        assert_eq!(prof.level, 3);
        assert_eq!(prof.width, 1920);
        assert_eq!(prof.height, 1080);

        let (host, dns_json) = build_http_dns_request(
            "rtmpq://push-quic.tiktokcdn.com/live/s1?token=1",
            &["1.1.1.1".to_string(), "1.1.1.1".to_string()],
        )
        .expect("httpdns");
        assert_eq!(host, "push-quic.tiktokcdn.com");
        assert!(dns_json.contains("\"ProjectKeys\":[\"mediasdk\"]"));

        let cfg = build_start_stream_config(&StartStreamInput {
            stream_id: "s100".into(),
            room_id: "r200".into(),
            uid: "u300".into(),
            now_ms: 1_700_000_000_000,
            primary_push_url: "rtmpq://push-quic.tiktokcdn.com/live/s1".into(),
            fallback_rtmp_url: "rtmp://push-rtmp.tiktokcdn.com/live/s1?pri=123".into(),
            rtmp_push_url_params: r#"{"quic":{"bbr":1}}"#.into(),
            bitrate_kbps: prof.bitrate_kbps,
            audio_bitrate_kbps: 160,
            audio_codec_name: "FDK_AAC".into(),
            width: prof.width,
            height: prof.height,
            is_game_topic: true,
            net_mode: 0,
            cdn_ips: "203.0.113.9".into(),
        })
        .expect("start_stream_config");
        assert_eq!(cfg["streamInfo"]["type"], 7);
        assert_eq!(cfg["audioCodec"]["codecName"], "FDK_AAC");
        assert!(
            cfg["streamInfo"]["plainText"]
                .as_str()
                .unwrap()
                .contains("\"aid\":8311")
        );

        let diff = compute_clock_offset_ms(1000, 1200, 1500).expect("clock");
        assert_eq!(diff, 400);

        let adapt = evaluate_auto_adapt(&LiveHealthMetrics {
            cpu_usage: 0.94,
            memory_usage: 0.50,
            gpu3d_usage: 0.50,
            render_no_stutter_ratio: 0.99,
            encode_no_stutter_ratio: 0.99,
            push_no_stutter_ratio: 0.99,
            current_width: 1920,
            current_height: 1080,
            current_fps: 60,
            current_bitrate_kbps: 6000,
            is_portrait: false,
        })
        .expect("adapt");
        assert_eq!(adapt.action, "downgrade");
        assert_eq!(adapt.reason, "perf");
        assert_eq!(adapt.height, 720);
    }
}
