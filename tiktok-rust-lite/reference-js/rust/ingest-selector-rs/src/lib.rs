//! JS bindings for `src/ingest_selector.js`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use wasm_bindgen::prelude::*;

pub mod port;
pub mod utf16;

/// `buildHttpDnsRequestJson`.
fn build_http_dns_request_json_inner(
    hostname: String,
    semicolon_ips: String,
) -> Result<String, String> {
    let out = port::build_http_dns_request_json(hostname, semicolon_ips)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "buildHttpDnsRequestJson")]
pub fn build_http_dns_request_json(
    hostname: String,
    semicolon_ips: String,
) -> Result<String, JsError> {
    build_http_dns_request_json_inner(hostname, semicolon_ips).map_err(|e| JsError::new(&e))
}

/// `classifyPushUrlJson`.
fn classify_push_url_json_inner(
    raw_url: String,
    net_mode: f64,
    now_ms: f64,
    cdn_ips_semicolon: String,
) -> Result<String, String> {
    let out = port::classify_push_url_json(raw_url, net_mode, now_ms, cdn_ips_semicolon)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "classifyPushUrlJson")]
pub fn classify_push_url_json(
    raw_url: String,
    net_mode: f64,
    now_ms: f64,
    cdn_ips_semicolon: String,
) -> Result<String, JsError> {
    classify_push_url_json_inner(raw_url, net_mode, now_ms, cdn_ips_semicolon)
        .map_err(|e| JsError::new(&e))
}

/// `buildSeiPayloadJson`.
fn build_sei_payload_json_inner(
    uid: String,
    room_id: String,
    now_ms: f64,
) -> Result<String, String> {
    let out = port::build_sei_payload_json(uid, room_id, now_ms)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "buildSeiPayloadJson")]
pub fn build_sei_payload_json(
    uid: String,
    room_id: String,
    now_ms: f64,
) -> Result<String, JsError> {
    build_sei_payload_json_inner(uid, room_id, now_ms).map_err(|e| JsError::new(&e))
}

/// `buildStartStreamConfigJson`.
fn build_start_stream_config_json_inner(input_json: String) -> Result<String, String> {
    let out = port::build_start_stream_config_json(input_json)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "buildStartStreamConfigJson")]
pub fn build_start_stream_config_json(input_json: String) -> Result<String, JsError> {
    build_start_stream_config_json_inner(input_json).map_err(|e| JsError::new(&e))
}
