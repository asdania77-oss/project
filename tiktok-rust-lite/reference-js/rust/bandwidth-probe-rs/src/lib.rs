//! JS bindings for `src/bandwidth_probe.js`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use wasm_bindgen::prelude::*;

pub mod port;

/// `classifyBandwidthLevel`.
fn classify_bandwidth_level_inner(upload_bps: f64) -> Result<f64, String> {
    let out = port::classify_bandwidth_level(upload_bps)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "classifyBandwidthLevel")]
pub fn classify_bandwidth_level(upload_bps: f64) -> Result<f64, JsError> {
    classify_bandwidth_level_inner(upload_bps).map_err(|e| JsError::new(&e))
}

/// `computeDualReservationFactor`.
fn compute_dual_reservation_factor_inner(upload_bps: f64) -> Result<f64, String> {
    let out = port::compute_dual_reservation_factor(upload_bps)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "computeDualReservationFactor")]
pub fn compute_dual_reservation_factor(upload_bps: f64) -> Result<f64, JsError> {
    compute_dual_reservation_factor_inner(upload_bps).map_err(|e| JsError::new(&e))
}

/// `recommendStreamProfileJson`.
fn recommend_stream_profile_json_inner(
    upload_bps: f64,
    is_dual_canvas: bool,
    is_portrait: bool,
) -> Result<String, String> {
    let out = port::recommend_stream_profile_json(upload_bps, is_dual_canvas, is_portrait)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "recommendStreamProfileJson")]
pub fn recommend_stream_profile_json(
    upload_bps: f64,
    is_dual_canvas: bool,
    is_portrait: bool,
) -> Result<String, JsError> {
    recommend_stream_profile_json_inner(upload_bps, is_dual_canvas, is_portrait)
        .map_err(|e| JsError::new(&e))
}
