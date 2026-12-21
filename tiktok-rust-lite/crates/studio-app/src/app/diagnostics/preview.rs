use super::*;

const CAP: usize = 120;
const SECOND: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(in crate::app) struct PreviewTrace {
    start: Option<Instant>,
    bucket: Option<Instant>,
    last: Option<Instant>,
    changes: u32,
    gaps: Vec<u32>,
    long_gaps: u32,
    reconnects: u32,
    rows: VecDeque<String>,
    summary: String,
}

impl PreviewTrace {
    pub(in crate::app) fn reconnect(&mut self) {
        if self.start.is_some() {
            self.reconnects = self.reconnects.saturating_add(1);
        }
    }

    fn changed(&mut self, now: Instant) {
        if let Some(last) = self.last {
            let ms = now.saturating_duration_since(last).as_secs_f64() * 1000.;
            if self.gaps.len() < 256 {
                self.gaps.push(ms.round() as u32);
            }
            self.long_gaps += u32::from(ms > 100.);
        }
        self.last = Some(now);
        self.changes += 1;
    }

    fn add_row(&mut self, row: String) {
        if self.rows.len() == CAP {
            self.rows.pop_front();
        }
        self.rows.push_back(row);
    }

    fn report(&self) -> String {
        let mut text = String::from(
            "Preview diagnostics | UI handoffs of changed images only. Static scenes can show zero.\nSource FPS, phone delay and audio drift unavailable. Readback age includes scheduling time. RAM sampled every 5 s. - = unavailable.\nsec window_ms canvas_fps cast buffer_target_ms updates_per_sec gap_p95_ms gaps_over_100ms replaced_jobs gpu_pending stale_copies max_readback_ms reconnect_clicks pressure editor_private_MiB tree_private_MiB free_MiB\n",
        );
        for line in &self.rows {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    pub(super) fn controls(&mut self, ui: &mut egui::Ui, metrics: &PreviewMetrics) {
        ui.horizontal_wrapped(|ui| {
            let running = self.start.is_some();
            if ui
                .button(if running {
                    "Stop preview test"
                } else {
                    "Start preview test"
                })
                .clicked()
            {
                if running {
                    self.start = None;
                    metrics.enabled.store(false, Ordering::Relaxed);
                } else {
                    let now = Instant::now();
                    *self = Self {
                        start: Some(now),
                        bucket: Some(now),
                        ..Default::default()
                    };
                    for n in [
                        &metrics.gpu_pending,
                        &metrics.stale,
                        &metrics.replaced,
                        &metrics.readback_us,
                    ] {
                        n.store(0, Ordering::Relaxed);
                    }
                    metrics.enabled.store(true, Ordering::Relaxed);
                }
            }
            if ui
                .add_enabled(
                    !self.rows.is_empty(),
                    egui::Button::new("Copy preview report"),
                )
                .clicked()
            {
                ui.ctx().copy_text(self.report());
            }
            ui.label(&self.summary);
        });
        ui.small("Last 120 samples. Counts changed UI frames only. Static images can show zero. Phone-to-screen delay requires an external test.");
    }
}

impl StudioLiteApp {
    pub(in crate::app) fn sample_preview(&mut self, changed: bool) {
        let Some(start) = self.diagnostics.trace.start else {
            return;
        };
        let now = Instant::now();
        let trace = &mut self.diagnostics.trace;
        if changed {
            trace.changed(now);
        }
        let dt = now.saturating_duration_since(trace.bucket.unwrap_or(start));
        if dt < SECOND {
            return;
        }
        let cast = self
            .profile
            .scenes
            .get(self.program_scene_idx_safe())
            .and_then(|scene| {
                scene
                    .layers
                    .iter()
                    .find(|l| l.visible && l.kind == LayerKind::MobileCast)
            })
            .map(|l| {
                let p = l.payload["protocol"].as_u64().unwrap_or(1);
                let protocol = match p {
                    0 => "Android-WiFi",
                    1 => "iOS-WiFi",
                    2 => "Android-USB",
                    3 => "iOS-USB",
                    _ => "unknown",
                };
                format!("{protocol} -")
            })
            .unwrap_or_else(|| "- -".into());
        let trace = &mut self.diagnostics.trace;
        let m = &self.preview_worker.metrics;
        let pending = m.gpu_pending.swap(0, Ordering::Relaxed);
        let stale = m.stale.swap(0, Ordering::Relaxed);
        let replaced = m.replaced.swap(0, Ordering::Relaxed);
        let age = m.readback_us.swap(0, Ordering::Relaxed);
        let age = if age == 0 {
            "-".into()
        } else {
            format!("{:.1}", age as f64 / 1000.)
        };
        let monitor = self.preview_worker.monitor.as_ref();
        let ram = monitor
            .and_then(|guard| guard.sample_mib())
            .map(|(e, t, f)| format!("{e} {t} {f}"))
            .unwrap_or_else(|| "- - -".into());
        let pressure = monitor
            .map(|guard| format!("{:?}", guard.pressure()))
            .unwrap_or_else(|| "-".into());
        trace.gaps.sort_unstable();
        let p95 = trace
            .gaps
            .get((trace.gaps.len() * 95).div_ceil(100).saturating_sub(1))
            .map(u32::to_string)
            .unwrap_or_else(|| "-".into());
        let rate = f64::from(trace.changes) / dt.as_secs_f64();
        trace.summary = format!("{rate:.1} updates/s   p95 {p95} ms   RAM {pressure}");
        trace.add_row(format!("{:.1} {} {} {cast} {rate:.1} {p95} {} {replaced} {pending} {stale} {age} {} {pressure} {ram}",
            now.duration_since(start).as_secs_f64(),dt.as_millis(),self.profile.fps,trace.long_gaps,trace.reconnects));
        trace.bucket = Some(now);
        trace.gaps.clear();
        trace.long_gaps = 0;
        trace.reconnects = 0;
        trace.changes = 0;
    }
}

#[test]
fn preview_report_is_bounded_and_counts_only_observed_gaps() {
    let mut trace = PreviewTrace::default();
    let now = Instant::now();
    trace.changed(now);
    trace.changed(now + Duration::from_millis(20));
    trace.changed(now + Duration::from_millis(160));
    assert_eq!(trace.long_gaps, 1);
    assert_eq!(trace.gaps, [20, 140]);
    for i in 0..300 {
        trace.add_row(i.to_string());
    }
    assert_eq!(trace.rows.len(), CAP);
    assert_eq!(trace.rows.front().unwrap(), "180");
    assert!(trace.report().ends_with("299\n"));
}
