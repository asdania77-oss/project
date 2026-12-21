//! JS bindings for `src/auto_adapt.js`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use wasm_bindgen::prelude::*;

pub mod port;

/// `computeClientTimeDiffMs`.
fn compute_client_time_diff_ms_inner(
    req_start_ms: f64,
    resp_end_ms: f64,
    server_now_ms: f64,
) -> Result<f64, String> {
    let out = port::compute_client_time_diff_ms(req_start_ms, resp_end_ms, server_now_ms)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "computeClientTimeDiffMs")]
pub fn compute_client_time_diff_ms(
    req_start_ms: f64,
    resp_end_ms: f64,
    server_now_ms: f64,
) -> Result<f64, JsError> {
    compute_client_time_diff_ms_inner(req_start_ms, resp_end_ms, server_now_ms)
        .map_err(|e| JsError::new(&e))
}

/// `evaluateAutoAdaptJson`.
fn evaluate_auto_adapt_json_inner(metrics_json: String) -> Result<String, String> {
    let out = port::evaluate_auto_adapt_json(metrics_json)?;
    Ok(out)
}

#[wasm_bindgen(js_name = "evaluateAutoAdaptJson")]
pub fn evaluate_auto_adapt_json(metrics_json: String) -> Result<String, JsError> {
    evaluate_auto_adapt_json_inner(metrics_json).map_err(|e| JsError::new(&e))
}
