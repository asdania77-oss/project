use super::*;

const MAX: usize = 12;

#[derive(Clone, Default)]
pub(super) struct Accounts {
    active: usize,
    names: Vec<String>,
}

impl Accounts {
    pub(super) fn load(root: &Path) -> Self {
        let active = studio_core::session_import::active_slot(root);
        let names = (0..MAX)
            .map(|id| std::fs::read_to_string(label_file(root, id)).unwrap_or_default())
            .collect();
        Self { active, names }
    }

    pub(super) fn remember(&mut self, root: &Path, nickname: &str, uid: &str) {
        let label = if uid.is_empty() {
            nickname.to_owned()
        } else {
            format!("{nickname} · {uid}")
        };
        if self.names[self.active] != label {
            self.names[self.active].clone_from(&label);
            let _ = std::fs::create_dir_all(root.join("accounts"));
            let _ = std::fs::write(label_file(root, self.active), label);
        }
    }
}

fn label_file(root: &Path, n: usize) -> PathBuf {
    root.join("accounts").join(format!("label-{n}.txt"))
}

fn select(root: &Path, n: usize) -> std::io::Result<()> {
    if n >= MAX {
        return Err(std::io::Error::other("Unknown profile"));
    }
    let dir = root.join("accounts");
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("next-{}.tmp", std::process::id()));
    std::fs::write(&tmp, n.to_string())?;
    std::fs::rename(tmp, dir.join("active"))
}

impl StudioLiteApp {
    pub(super) fn account_switcher(&mut self, ui: &mut egui::Ui) {
        let ready = !self.is_live
            && !self.is_recording
            && self.busy_label.is_none()
            && !self.engine_download_inflight
            && !self.mobile_cast_inflight
            && !self.hub.camera_busy
            && !self.qr_poll_inflight.load(Ordering::SeqCst)
            && !self.game_tags_inflight.load(Ordering::SeqCst)
            && !self.boost_cards_inflight.load(Ordering::SeqCst)
            && !self.boost_consume_inflight.load(Ordering::SeqCst)
            && !self.sync_inflight.load(Ordering::SeqCst);
        let accounts = &self.hub.accounts;
        let label = |i: usize| {
            if accounts.names[i].is_empty() {
                format!("Account {}", i + 1)
            } else {
                accounts.names[i].clone()
            }
        };
        let mut pick = None;
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("login_slots")
                    .selected_text(label(accounts.active))
                    .width(218.0)
                    .show_ui(ui, |ui| {
                        for i in 0..MAX {
                            if i != 0 && i != accounts.active && accounts.names[i].is_empty() {
                                continue;
                            }
                            if ui
                                .selectable_label(i == accounts.active, label(i))
                                .clicked()
                            {
                                pick = Some(i);
                            }
                        }
                    });
                let free = (1..MAX).find(|&i| i != accounts.active && accounts.names[i].is_empty());
                if ui
                    .add_enabled(free.is_some(), egui::Button::new("+ Add account"))
                    .clicked()
                {
                    pick = free;
                }
            });
        });
        ui.small(if ready {
            "Switch without signing out. Scenes are shared across accounts."
        } else {
            "Finish streaming and wait for setup to switch."
        });
        ui.add_space(8.0);
        if let Some(i) = pick.filter(|&n| n != accounts.active && ready) {
            let root = self.userdata_dir();
            if let Err(e) = select(&root, i) {
                self.error_banner = Some(format!("Could not switch accounts: {e}"));
                return;
            }
            if self.logged_in {
                self.hub.accounts.remember(&root, &self.nickname, &self.uid);
            }
            self.hub.accounts.active = i;
            self.clear_account_cache();
            self.logged_in = false;
            self.live_report = live_report::LiveReportTracker::new();
            self.profile.last_nickname.clear();
            self.profile.last_uid.clear();
            self.save_profile();
            self.error_banner = None;
            self.preview_surface = None;
            self.restart_bridge_for_mobile_cast();
            self.busy_label = Some("Switching TikTok account…".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_session_stays_in_place_and_switches_persist() {
        let root = std::env::temp_dir().join(next_unique_id("ttl_test_accounts"));
        assert_eq!(Accounts::load(&root).active, 0);
        select(&root, 1).unwrap();
        let mut a = Accounts::load(&root);
        a.remember(&root, "Tester", "42");
        assert_eq!(a.active, 1);
        assert!(select(&root, MAX).is_err());
        select(&root, 0).unwrap();
        let b = Accounts::load(&root);
        assert_eq!(b.active, 0);
        assert_eq!(b.names[1], "Tester · 42");
        std::fs::remove_dir_all(root).unwrap();
    }
}
