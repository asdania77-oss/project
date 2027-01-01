#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod app;
mod obs_icons;
mod obs_model;
mod obs_widgets;
mod sisi_server;
mod source_render;
mod win_preview;

use crate::app::{APP_WINDOW_TITLE, StudioLiteApp, resolve_project_root, run_headless_self_check};
use crate::win_preview::{
    attach_parent_console_if_needed, enable_per_monitor_dpi_awareness,
    focus_existing_window_titled, load_app_brand_icon,
};
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;
use studio_core::bridge_client::SingleInstanceLock;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    enable_per_monitor_dpi_awareness();
    let project_root = resolve_project_root();
    if std::env::args().any(|a| a == "--self-check") {
        attach_parent_console_if_needed();
        if let Err(err) = run_headless_self_check(&project_root) {
            eprintln!("SELF_CHECK_FAILED: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let brand_icon = load_app_brand_icon(&project_root);
    let auto_shot = std::env::var("TTL_AUTO_SCREENSHOT_PATH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let _instance_lock = if auto_shot.is_none() {
        let Some(lock) = SingleInstanceLock::try_acquire(&project_root) else {
            let _ = focus_existing_window_titled(APP_WINDOW_TITLE);
            return Ok(());
        };
        Some(lock)
    } else {
        None
    };
    studio_core::diagnostic_log::init(&project_root);
    // Sisi live-event server: bundled in this exe (so the installer setup
    // ships it automatically), auto-starts with the app on 127.0.0.1:8767
    // and pushes chat/events to sisi instantly. It also serves overlay
    // plug-ins/frames from the user-data extensions folder on the same
    // port. See docs/SISI-SERVER.md.
    sisi_server::start(studio_core::session_import::resolve_userdata_dir(
        &project_root,
    ));
    let auto_open_modal = if auto_shot.is_some() {
        std::env::var("TTL_AUTO_OPEN_MODAL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    } else {
        None
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1220.0, 760.0])
        .with_min_inner_size([940.0, 600.0])
        .with_title(APP_WINDOW_TITLE);
    if let Some(icon) = &brand_icon {
        viewport = viewport.with_icon(Arc::new(egui::IconData {
            rgba: icon.rgba.clone(),
            width: icon.width,
            height: icon.height,
        }));
    }
    if auto_shot.is_some() {
        viewport = viewport.with_active(false);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        APP_WINDOW_TITLE,
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(StudioLiteApp::new(
                cc,
                project_root,
                brand_icon,
                auto_shot,
                auto_open_modal,
            )))
        }),
    )
    .inspect_err(|_| studio_core::diagnostic_log::error("app/window", "failed"))?;
    Ok(())
}
