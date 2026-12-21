use super::*;
mod preview;
use std::fmt::{self, Write};

const HISTORY: usize = 20;

// An unavailable counter is not a measured zero. MediaSDK also sends 64-bit counts as strings.
struct Counter(Option<u64>);

fn counter(value: &Value) -> Counter {
    Counter(match value {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|v| *v >= 0.0).map(|v| v.round() as u64)),
        _ => None,
    })
}

impl fmt::Display for Counter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(n) => fmt::Display::fmt(&n, f),
            None => f.pad("-"),
        }
    }
}

// Keep only numeric measurements and fixed labels, never SDK payloads or error text.
pub(super) struct Sample {
    elapsed: u64,
    output: (i32, i32, i32, i32),
    encoder: &'static str,
    status: &'static str,
    fps: Counter,
    video: Counter,
    send: Counter,
    packets: Counter,
    drops: Counter,
    delay: Counter,
    cpu: Counter,
    gpu: Counter,
    ready: Counter,
    missing: Counter,
    unknown: Counter,
}

impl Sample {
    pub(super) fn new(
        elapsed: u64,
        output: (i32, i32, i32, i32),
        stats: &Value,
        action: &StreamSyncAction,
    ) -> Self {
        let rtmp = &stats["rtmp"];
        let screen = &stats["screenChecks"];
        let encoder = match stats["videoEncoder"].as_str().unwrap_or("") {
            "H264_NVENC" | "H264_NVENC_EX" => "H264 NVENC",
            "HEVC_NVENC" | "HEVC_NVENC_EX" => "HEVC NVENC",
            "H264_QSV" | "H264_QSV_EX" => "H264 QSV",
            "HEVC_QSV" | "HEVC_QSV_EX" => "HEVC QSV",
            "H264_AMF" | "H264_AMF_EX" => "H264 AMF",
            "HEVC_AMF" | "HEVC_AMF_EX" => "HEVC AMF",
            "ByteVC0" | "H264_SW" => "H264 software",
            "ByteVC1" | "H265_SW" => "HEVC software",
            "H264_HW" => "H264 hardware",
            "H265_HW" => "HEVC hardware",
            _ => "unknown encoder",
        };
        let status = match action {
            StreamSyncAction::ResyncStream { .. } => "resync",
            StreamSyncAction::GiveUpDisconnect(_) => "dropped",
            _ if stats.is_null() => "poll failed",
            _ if stats["ready"] == false => "not ready",
            _ if stats["isStreaming"] == false => "offline",
            _ if stats["lastStreamError"]
                .as_str()
                .is_some_and(|s| !s.is_empty()) =>
            {
                "SDK error"
            }
            StreamSyncAction::SetAbrOffset(_) => "ABR",
            _ => "-",
        };
        Self {
            elapsed,
            output,
            encoder,
            status,
            fps: counter(&rtmp["videoEncFps"]),
            video: counter(&rtmp["videoSendBitrate"]),
            send: counter(&rtmp["sendBitrate"]),
            packets: counter(&rtmp["totalVideoPackets"]),
            drops: counter(&rtmp["totalDrops"]),
            delay: counter(&rtmp["packageDelayMs"]),
            cpu: counter(&stats["perf"]["cpuRate"]),
            gpu: counter(&stats["perf"]["gpuRate"]),
            ready: counter(&screen["ready"]),
            missing: counter(&screen["missing"]),
            unknown: counter(&screen["unknown"]),
        }
    }

    fn log_line(&self) -> String {
        let (w, h, fps, kbps) = self.output;
        format!(
            "t={}s {} {}x{}@{} target={}kbps fps={} video={} packets={} drops={} delay_ms={} cpu={} gpu={} event={}",
            self.elapsed,
            self.encoder,
            w,
            h,
            fps,
            kbps,
            self.fps,
            self.video,
            self.packets,
            self.drops,
            self.delay,
            self.cpu,
            self.gpu,
            self.status
        )
    }

    pub(super) fn log_live(&self) {
        studio_core::diagnostic_log::live_sample(&self.log_line());
    }

    pub(in crate::app) fn encoder_name(&self) -> &'static str {
        self.encoder
    }
}

pub(super) struct LiveDiagnostics {
    pub(super) trace: preview::PreviewTrace,
    pub(super) open: bool,
    samples: VecDeque<Sample>,
    report: String,
    copied_at: Option<Instant>,
}

impl LiveDiagnostics {
    pub(super) fn new(open: bool) -> Self {
        Self {
            open,
            trace: Default::default(),
            samples: VecDeque::new(),
            report: String::new(),
            copied_at: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.samples.clear();
        self.report.clear();
        self.copied_at = None;
    }

    pub(super) fn push(&mut self, sample: Sample) {
        if self.samples.len() == HISTORY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        self.report.clear();
    }

    fn prepare_report(&mut self) {
        if self.samples.is_empty() || !self.report.is_empty() {
            return;
        }
        let text = &mut self.report;
        text.push_str(concat!(
            "TikTok Rust Lite ",
            env!("CARGO_PKG_VERSION"),
            " | LIVE Diagnostics\n",
            "Video / Send: kbps | Packets: video total | Drops: total | -: unavailable\n",
            "Screen: ready/missing/unknown (previous game/window/display check)\n",
            "    Sec  FPS  Video   Send   Packets  Drops  Delay ms  CPU% GPU%   Screen  Event\n"
        ));
        let mut previous = None;
        for s in &self.samples {
            let config = (s.output, s.encoder);
            if previous != Some(config) {
                let (w, h, fps, kbps) = s.output;
                writeln!(
                    text,
                    "Target: {w}x{h} @ {fps} FPS, {kbps} kbps | {}",
                    s.encoder
                )
                .unwrap();
                previous = Some(config);
            }
            writeln!(
                text,
                "{:>7} {:>4} {:>6} {:>6} {:>9} {:>6} {:>9} {:>5} {:>4}    {}/{}/{}   {}",
                s.elapsed,
                s.fps,
                s.video,
                s.send,
                s.packets,
                s.drops,
                s.delay,
                s.cpu,
                s.gpu,
                s.ready,
                s.missing,
                s.unknown,
                s.status,
            )
            .unwrap();
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, live: bool, metrics: &PreviewMetrics) {
        if !self.open {
            return;
        }
        self.prepare_report();
        let available = !self.report.is_empty();
        show_studio_modal(
            ctx,
            "live_diagnostics",
            "LIVE Diagnostics",
            Some(ObsIcon::Monitor),
            690.0,
            &mut self.open,
            |ui, width| {
                let title = match (live, available) {
                    (true, true) => "Current broadcast",
                    (false, true) => "Last broadcast",
                    (true, false) => "Waiting for the first LIVE sample...",
                    (false, false) => "No LIVE samples yet",
                };
                self.trace.controls(ui, metrics);
                ui.separator();
                ui.label(RichText::new(title).strong().color(TEXT_PRIMARY));
                ui.label("If viewers see flicker or a black screen, copy the report as soon as it happens.");
                egui::Frame::NONE
                    .fill(BG_INPUT)
                    .inner_margin(10)
                    .corner_radius(5)
                    .show(ui, |ui| {
                        ui.set_width(width - 20.0);
                        if available {
                            egui::ScrollArea::both()
                                .auto_shrink([false, false])
                                .max_height(190.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&self.report).monospace().size(11.5)).extend());
                                });
                        } else {
                            ui.label(RichText::new("During LIVE, TikTok Rust Lite keeps the last 20 samples in memory, including screen checks, encoder FPS, outgoing video and network delay.").color(TEXT_SECONDARY));
                            ui.label("The report stays available after LIVE until the next broadcast or app exit.");
                        }
                    });
                ui.label(RichText::new("No images, account details, source names or raw logs. Nothing is uploaded.").color(TEXT_SECONDARY));
                modal_footer_sep(ui, width);
                ui.horizontal(|ui| {
                    if modal_primary_button(ui, "Copy report", available).clicked() {
                        ctx.copy_text(self.report.clone());
                        self.copied_at = Some(Instant::now());
                        ctx.request_repaint_after(Duration::from_secs(2));
                    }
                    if self
                        .copied_at
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
                    {
                        ui.label("Copied to clipboard");
                    }
                });
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: (i32, i32, i32, i32) = (1920, 1080, 60, 6000);

    #[test]
    fn report_distinguishes_audio_only_from_unknown_and_omits_private_fields() {
        let mut diagnostics = LiveDiagnostics::new(true);
        let stats = json!({
            "videoEncoder": "H264_NVENC_EX private-name",
            "roomId": "private-room", "lastStreamError": "rtmp://private-url",
            "rtmp": {"sendBitrate": 160, "videoSendBitrate": 0, "totalVideoPackets": "0",
                     "totalDrops": "private-text", "videoEncFps": 0},
            "screenChecks": {"ready": 0, "missing": 1, "unknown": 0, "id": "private-window"}
        });
        let sample = Sample::new(3, OUTPUT, &stats, &StreamSyncAction::None);
        assert!(!sample.log_line().contains("private"));
        assert!(sample.log_line().contains("fps=0 video=0"));
        diagnostics.push(sample);
        diagnostics.push(Sample::new(
            9,
            OUTPUT,
            &Value::Null,
            &StreamSyncAction::None,
        ));
        diagnostics.prepare_report();
        let report = diagnostics
            .report
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!report.contains("private"));
        assert!(report.contains("3 0 0 160 0 - - - - 0/1/0 SDK error"));
        assert!(report.contains("9 - - - - - - - - -/-/- poll failed"));
    }

    #[test]
    fn report_follows_output_changes_and_never_reuses_an_old_broadcast() {
        let mut diagnostics = LiveDiagnostics::new(true);
        let stats = json!({"videoEncoder": "H264_NVENC_EX", "rtmp": {"videoEncFps": 59.9}});
        diagnostics.push(Sample::new(
            3,
            OUTPUT,
            &stats,
            &StreamSyncAction::GiveUpDisconnect("private".into()),
        ));
        diagnostics.prepare_report();
        assert!(diagnostics.report.contains("dropped"));
        assert!(!diagnostics.report.contains("private"));
        for i in 1..=HISTORY {
            let output = if i == HISTORY {
                (1280, 720, 30, 3000)
            } else {
                OUTPUT
            };
            diagnostics.push(Sample::new(
                i as u64 * 3 + 3,
                output,
                &stats,
                &StreamSyncAction::None,
            ));
        }
        diagnostics.prepare_report();
        assert!(!diagnostics.report.contains("dropped"));
        assert!(
            diagnostics
                .report
                .contains("1920x1080 @ 60 FPS, 6000 kbps | H264 NVENC")
        );
        assert!(diagnostics.report.contains("1280x720 @ 30 FPS, 3000 kbps"));
        diagnostics.reset();
        diagnostics.prepare_report();
        assert!(diagnostics.report.is_empty());
    }
}
