use super::*;

#[derive(Clone)]
struct Notice {
    id: String,
    title: String,
    body: String,
    appeal_url: String,
    is_violation: bool,
}

fn is_regulated_goods_notice(notice: &Notice) -> bool {
    format!("{} {}", notice.title, notice.body)
        .to_ascii_lowercase()
        .contains("regulated goods")
}


/// Parse a restriction duration like "for 10 minutes" / "selama 10 menit"
/// from a TikTok notice body. Event-driven only (runs when a notice
/// arrives), never periodic.
fn parse_restriction_minutes(body: &str) -> Option<u64> {
    let lower = body.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    for pair in words.windows(2) {
        let Ok(n) = pair[0]
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<u64>()
        else {
            continue;
        };
        let unit = pair[1].trim_matches(|c: char| !c.is_ascii_alphabetic());
        match unit {
            "minute" | "minutes" | "menit" => return Some(n),
            "hour" | "hours" | "jam" => return Some(n.saturating_mul(60)),
            "day" | "days" | "hari" => return Some(n.saturating_mul(60 * 24)),
            _ => {}
        }
    }
    None
}

fn is_reproduced_content_notice(title: &str, body: &str) -> bool {
    let text = format!("{title} {body}").to_ascii_lowercase();
    text.contains("reproduced content")
        || text.contains("pre-recorded")
        || text.contains("prerecorded")
        || text.contains("copied content")
        || text.contains("konten reproduksi")
        || text.contains("rekaman ulang")
}

const VIOLATION_SUBSTRINGS: &[&str] = &[
    "violation",
    "suspended",
    "suspension",
    "restricted",
    "restriction",
    "terminated",
    "pelanggaran",
    "dibatasi",
    "dihentikan",
    "dibekukan",
];

fn contains_ascii_word_ignore_case(haystack: &str, word: &str) -> bool {
    let bytes = haystack.as_bytes();
    let target = word.as_bytes();
    if target.is_empty() || bytes.len() < target.len() {
        return false;
    }
    bytes
        .windows(target.len())
        .enumerate()
        .any(|(idx, window)| {
            let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
            let end = idx + target.len();
            let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            left_ok && right_ok && window.eq_ignore_ascii_case(target)
        })
}

fn detect_violation_notice(data: &Value, id: &str, title: &str, body: &str) -> bool {
    if data["isViolation"] == true || !id.is_empty() {
        return true;
    }
    for text in [title, body] {
        if text.is_empty() {
            continue;
        }
        let lower = text.to_lowercase();
        if VIOLATION_SUBSTRINGS.iter().any(|kw| lower.contains(kw)) {
            return true;
        }
        if contains_ascii_word_ignore_case(text, "ban")
            || contains_ascii_word_ignore_case(text, "banned")
        {
            return true;
        }
    }
    false
}

/// One recorded TikTok restriction/suspension notice, kept after the
/// dialog is dismissed so the Server Sisi panel can show what happened,
/// for how long, and what to do next.
#[derive(Clone)]
pub(super) struct RestrictionRecord {
    pub(super) title: String,
    pub(super) minutes: Option<u64>,
    pub(super) reproduced_content: bool,
    pub(super) received_at: Instant,
}

impl RestrictionRecord {
    pub(super) fn summary(&self) -> String {
        let duration = match self.minutes {
            Some(m) if m >= 60 && m % 60 == 0 => format!("{} jam", m / 60),
            Some(m) => format!("{m} menit"),
            None => "durasi tidak disebut".to_string(),
        };
        let ago = self.received_at.elapsed().as_secs() / 60;
        let cause = if self.reproduced_content {
            "penyebab: reproduced content (terlihat rekaman/salinan)"
        } else {
            "lihat detail notice TikTok"
        };
        format!(
            "Restriction terakhir ({ago} mnt lalu): {} — {duration}, {cause}.              Jangan ulangi pola yang sama; bila keliru, appeal lewat tombol Appeal              dengan konteks yang jujur.",
            self.title
        )
    }
}

#[derive(Default)]
pub(super) struct HostNotices {
    // A final ControlMessage may arrive in the same frame as LiveDropped.
    room: String,
    dialogs: VecDeque<Notice>,
    toast: Option<(String, Instant)>,
    pending_appeal: Option<(String, String)>,
    troubleshooting_open: bool,
    last_restriction: Option<RestrictionRecord>,
}

impl HostNotices {
    pub(super) fn begin_room(&mut self, room: &str) {
        self.room.clear();
        self.room.push_str(room);
        self.dialogs.clear();
        self.toast = None;
        self.troubleshooting_open = false;
        if room.is_empty() {
            self.pending_appeal = None;
        }
    }

    pub(super) fn receive(&mut self, data: &Value) {
        if self.room.is_empty() || data["roomId"].as_str() != Some(&self.room) {
            return;
        }
        let field = |key: &str| data[key].as_str().unwrap_or("").trim();
        let id = field("punishId");
        if data["retract"] == true {
            if !id.is_empty() {
                if self.dialogs.front().is_some_and(|notice| notice.id == id) {
                    self.troubleshooting_open = false;
                }
                self.dialogs.retain(|n| n.id != id);
            }
            return;
        }
        let (title, body, toast, appeal_url) = (
            field("title"),
            field("body"),
            field("toast"),
            field("appealUrl"),
        );
        if !title.is_empty() || !body.is_empty() {
            let is_violation = detect_violation_notice(data, id, title, body);
            if is_violation {
                let record = RestrictionRecord {
                    title: if title.is_empty() {
                        "TikTok LIVE restriction".into()
                    } else {
                        title.into()
                    },
                    minutes: parse_restriction_minutes(body),
                    reproduced_content: is_reproduced_content_notice(title, body),
                    received_at: Instant::now(),
                };
                crate::sisi_server::publish_event(json!({
                    "kind": "restriction",
                    "title": record.title,
                    "minutes": record.minutes,
                    "reproduced_content": record.reproduced_content,
                    "text": body,
                }));
                self.last_restriction = Some(record);
            }
            self.dialogs.push_back(Notice {
                id: id.into(),
                title: title.into(),
                body: body.into(),
                appeal_url: appeal_url.into(),
                is_violation,
            });
        }
        if !toast.is_empty() {
            self.toast = Some((toast.into(), Instant::now()));
        }
    }

    pub(super) fn last_restriction(&self) -> Option<&RestrictionRecord> {
        self.last_restriction.as_ref()
    }

    pub(super) fn take_appeal_request(&mut self) -> Option<(String, String)> {
        self.pending_appeal.take()
    }

    pub(super) fn is_open(&self) -> bool {
        !self.dialogs.is_empty()
    }

    pub(super) fn show_message(&mut self, message: &str) {
        self.toast = Some((message.to_owned(), Instant::now()));
    }

    pub(super) fn dismiss(&mut self) -> bool {
        self.troubleshooting_open = false;
        self.dialogs.pop_front().is_some()
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) {
        if let Some((toast, since)) = &self.toast {
            // TikTok LIVE Studio 1.41.2: creator-ui module 489235, ToastV3 default.
            let remaining = Duration::from_secs(3).saturating_sub(since.elapsed());
            if remaining.is_zero() {
                self.toast = None;
            } else {
                ctx.request_repaint_after(remaining);
                egui::Area::new(Id::new("host_notice_toast"))
                    .anchor(egui::Align2::CENTER_TOP, [0.0, 42.0])
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style())
                            .fill(BG_SURFACE)
                            .inner_margin(12)
                            .show(ui, |ui| {
                                ui.set_max_width(460.0);
                                ui.label(RichText::new("TikTok LIVE").strong());
                                ui.label(toast);
                            });
                    });
            }
        }
        let Some(notice) = self.dialogs.front().cloned() else {
            return;
        };
        let show_appeal = notice.is_violation || !notice.appeal_url.is_empty();
        let notice_id = notice.id.clone();
        let notice_appeal_url = notice.appeal_url.clone();
        let mut open = true;
        let mut dismiss = false;
        let mut appeal = false;
        let mut troubleshoot = false;
        show_studio_modal(
            ctx,
            "host_notice",
            "TikTok LIVE",
            Some(ObsIcon::AlertBox),
            460.0,
            &mut open,
            |ui, width| {
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        if !notice.title.is_empty() {
                            ui.label(
                                RichText::new(&notice.title)
                                    .strong()
                                    .size(16.0)
                                    .color(TEXT_PRIMARY),
                            );
                        }
                        if !notice.body.is_empty() {
                            ui.label(RichText::new(&notice.body).color(TEXT_PRIMARY));
                        }
                    });
                modal_footer_sep(ui, width);
                ui.horizontal(|ui| {
                    dismiss = modal_primary_button(ui, "OK", true).clicked();
                    if show_appeal && modal_secondary_button(ui, "Appeal...").clicked() {
                        appeal = true;
                    }
                    if notice.is_violation && modal_secondary_button(ui, "Troubleshoot").clicked() {
                        troubleshoot = true;
                    }
                });
            },
        );
        if troubleshoot {
            self.troubleshooting_open = true;
        }
        if appeal {
            self.pending_appeal = Some((notice_id.clone(), notice_appeal_url.clone()));
        }
        if !open || dismiss {
            self.dismiss();
        }
        if !self.troubleshooting_open || !self.is_open() {
            return;
        }

        let regulated_goods = is_regulated_goods_notice(&notice);
        let reproduced =
            is_reproduced_content_notice(&notice.title, &notice.body);
        let mut help_open = true;
        let mut close_help = false;
        let mut open_appeal = false;
        show_studio_modal(
            ctx,
            "host_notice_troubleshooting",
            "LIVE restriction help",
            Some(ObsIcon::AlertBox),
            520.0,
            &mut help_open,
            |ui, width| {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        if regulated_goods {
                            ui.label(
                                RichText::new("TikTok cited Regulated Goods and Services.")
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                "Before going LIVE again, review products, services, demonstrations, titles, overlays, links, and visible props. Stop presenting content that violates TikTok's current LIVE rules.",
                            );
                        } else if reproduced {
                            ui.label(
                                RichText::new("TikTok cited reproduced / pre-recorded content.")
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                "The LIVE looked like a recording or copied content. Before                                  going LIVE again: keep the host/avatar visibly moving with                                  varied natural idle motion, respond to comments in real                                  time, remove looping pre-recorded media from the scene, and                                  keep interacting with comments in real time.",
                            );
                        } else {
                            ui.label(
                                "Review the full notice in TikTok and identify the rule and any stated restriction period before starting another LIVE.",
                            );
                        }
                        ui.add_space(8.0);
                        ui.label("If you believe this action is mistaken, use TikTok's official appeal and provide accurate context or evidence.");
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "TikTok Rust Lite cannot remove or change a TikTok restriction. Only TikTok can review or lift it.",
                            )
                            .color(TEXT_SECONDARY),
                        );
                    });
                modal_footer_sep(ui, width);
                ui.horizontal(|ui| {
                    if show_appeal && modal_secondary_button(ui, "Open Appeal...").clicked() {
                        open_appeal = true;
                    }
                    close_help = modal_primary_button(ui, "Close", true).clicked();
                });
            },
        );
        if open_appeal {
            self.pending_appeal = Some((notice_id, notice_appeal_url));
            self.troubleshooting_open = false;
        } else if !help_open || close_help {
            self.troubleshooting_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_notice_is_room_scoped_and_only_retracts_the_matching_dialog() {
        let mut notices = HostNotices::default();
        let msg =
            json!({"roomId":"42", "punishId":"a", "title":"A", "body":"Body", "toast":"Short"});
        notices.begin_room("43");
        notices.receive(&msg);
        assert!(!notices.is_open() && notices.toast.is_none());
        notices.begin_room("42");
        notices.receive(&msg);
        notices.receive(&json!({"roomId":"42", "punishId":"b", "title":"B"}));
        assert_eq!(notices.dialogs.front().unwrap().title, "A");
        notices.receive(&json!({"roomId":"42", "punishId":"a", "retract":true}));
        assert_eq!(notices.toast.as_ref().unwrap().0, "Short");
        assert_eq!(notices.dialogs.front().unwrap().title, "B");
        assert!(notices.dismiss());
        assert!(!notices.is_open());
        notices.receive(&msg);
        notices.begin_room("44");
        assert!(!notices.is_open() && notices.toast.is_none());
    }

    #[test]
    fn violation_detection_and_appeal_request_cover_punish_id_url_and_en_id_keywords() {
        let mut notices = HostNotices::default();
        notices.begin_room("99");

        // Non-violation notice (including words containing "ban" like "bandwidth") stays plain.
        notices.receive(&json!({
            "roomId": "99",
            "title": "Network tip",
            "body": "Low bandwidth detected on your connection."
        }));
        let plain = notices.dialogs.front().expect("plain dialog");
        assert!(!plain.is_violation);
        assert!(plain.appeal_url.is_empty());
        notices.dismiss();

        // Explicit punishId + appealUrl
        notices.receive(&json!({
            "roomId": "99",
            "punishId": "7399123",
            "title": "Notice",
            "body": "Stream ended.",
            "appealUrl": " https://livecenter.tiktok.com/appeal?id=7399123 "
        }));
        let with_id = notices.dialogs.front().expect("punishId dialog");
        assert!(with_id.is_violation);
        assert_eq!(
            with_id.appeal_url,
            "https://livecenter.tiktok.com/appeal?id=7399123"
        );
        notices.dismiss();

        // English & Indonesian moderation keywords without punishId
        for (title, body) in [
            ("LIVE Suspended", "Community Guidelines violation"),
            ("Access Restricted", "Your LIVE was terminated"),
            ("Account Ban", "Temporary LIVE ban applied"),
            ("Akses LIVE Dibatasi", "Terdeteksi pelanggaran panduan"),
            ("Siaran Dihentikan", "Akun Anda dibatasi sementara"),
        ] {
            notices.receive(&json!({
                "roomId": "99",
                "title": title,
                "body": body,
            }));
            let d = notices.dialogs.back().expect("violation dialog");
            assert!(d.is_violation, "expected violation for {title} / {body}");
        }
        notices.begin_room("99");

        // Explicit boolean flag from bridge
        notices.receive(&json!({
            "roomId": "99",
            "title": "Moderation",
            "body": "Action taken",
            "isViolation": true,
            "punishId": "p_55",
            "appealUrl": "https://livecenter.tiktok.com/"
        }));
        assert_eq!(notices.take_appeal_request(), None);
        notices.troubleshooting_open = true;
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            notices.show(ctx);
        });
        assert!(notices.is_open());
        notices.pending_appeal = Some(("p_55".into(), "https://livecenter.tiktok.com/".into()));
        assert_eq!(
            notices.take_appeal_request(),
            Some(("p_55".into(), "https://livecenter.tiktok.com/".into()))
        );
        assert_eq!(notices.take_appeal_request(), None);
    }

    #[test]
    fn regulated_goods_reason_selects_compliance_guidance() {
        let notice = Notice {
            id: String::new(),
            title: "LIVE restricted for some audiences".into(),
            body: "Reason: Regulated Goods and Services".into(),
            appeal_url: String::new(),
            is_violation: true,
        };
        assert!(is_regulated_goods_notice(&notice));

        let generic = Notice {
            body: "Reason: Community Guidelines".into(),
            ..notice
        };
        assert!(!is_regulated_goods_notice(&generic));
    }
}
