use super::*;

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shortcut {
    Remove,
    Nudge { dx: i32, dy: i32, fast: bool },
    Duplicate,
    Undo,
    Redo,
    RenameScene,
    SwitchScene(usize),
    PreviousScene,
    NextScene,
    StudioTransition,
    Fill,
    ToggleVisible,
    ToggleLock,
    Escape,
}

#[cfg(test)]
pub(super) fn map_shortcut(key: egui::Key, mods: egui::Modifiers) -> Option<Shortcut> {
    use egui::Key;
    let ctrl = mods.command || mods.ctrl;
    if mods.alt {
        return None;
    }
    if ctrl {
        return match key {
            Key::Z if mods.shift => Some(Shortcut::Redo),
            Key::Z => Some(Shortcut::Undo),
            Key::Y => Some(Shortcut::Redo),
            Key::D if !mods.shift => Some(Shortcut::Duplicate),
            _ => None,
        };
    }
    let fast = mods.shift;
    match key {
        Key::Delete => Some(Shortcut::Remove),
        Key::ArrowLeft => Some(Shortcut::Nudge {
            dx: -1,
            dy: 0,
            fast,
        }),
        Key::ArrowRight => Some(Shortcut::Nudge { dx: 1, dy: 0, fast }),
        Key::ArrowUp => Some(Shortcut::Nudge {
            dx: 0,
            dy: -1,
            fast,
        }),
        Key::ArrowDown => Some(Shortcut::Nudge { dx: 0, dy: 1, fast }),
        Key::Escape => Some(Shortcut::Escape),
        _ if mods.shift => None,
        Key::Space => Some(Shortcut::StudioTransition),
        Key::F2 => Some(Shortcut::RenameScene),
        Key::F => Some(Shortcut::Fill),
        Key::H => Some(Shortcut::ToggleVisible),
        Key::L => Some(Shortcut::ToggleLock),
        Key::A => Some(Shortcut::PreviousScene),
        Key::S => Some(Shortcut::NextScene),
        Key::Num1 => Some(Shortcut::SwitchScene(0)),
        Key::Num2 => Some(Shortcut::SwitchScene(1)),
        Key::Num3 => Some(Shortcut::SwitchScene(2)),
        Key::Num4 => Some(Shortcut::SwitchScene(3)),
        Key::Num5 => Some(Shortcut::SwitchScene(4)),
        Key::Num6 => Some(Shortcut::SwitchScene(5)),
        Key::Num7 => Some(Shortcut::SwitchScene(6)),
        Key::Num8 => Some(Shortcut::SwitchScene(7)),
        Key::Num9 => Some(Shortcut::SwitchScene(8)),
        _ => None,
    }
}

fn scene_navigation_offset(
    key: egui::Key,
    shift: bool,
    repeat: bool,
    widget_focused: bool,
) -> Option<isize> {
    if shift || repeat || widget_focused {
        return None;
    }
    match key {
        egui::Key::A => Some(-1),
        egui::Key::S => Some(1),
        _ => None,
    }
}

impl StudioLiteApp {
    // While focused, use the normal editor shortcuts so typing and rebinding work.
    // Electron registers only the explicit LIVE chord when a game has focus.
    pub(super) fn sync_highlight_key(&mut self, background: bool) {
        if !self.is_live || self.active_room_id.is_empty() {
            self.highlight_key = None;
            return;
        }
        let wanted =
            if background && self.capturing_hotkey.is_none() && self.live_stop_flag.is_some() {
                self.profile
                    .hotkeys
                    .get(HotkeyAction::Highlight)
                    .filter(|b| {
                        b.ctrl
                            || b.alt
                            || b.key
                                .strip_prefix('F')
                                .is_some_and(|n| n.parse::<u8>().is_ok())
                    })
            } else {
                None
            };
        if self.highlight_key.as_ref() == wanted {
            return;
        }
        let Some(client) = self.bridge.clone() else {
            return;
        };
        self.highlight_key = wanted.cloned();
        self.highlight_seq += 1;
        let seq = self.highlight_seq;
        let room = self.active_room_id.clone();
        let key = wanted.map(HotkeyBinding::display_label);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let reply = client.call(
                "webcast.highlightKey",
                json!({"roomId":room,"key":key,"seq":seq}),
                Duration::from_secs(4),
            );
            if key.is_some() && !reply.is_ok_and(|v| v["registered"] == true) {
                let _ = tx.send(WorkerMsg::HighlightResult {
                    room,
                    result: "conflict".into(),
                });
            }
        });
    }

    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if let Some(target_action) = self.capturing_hotkey {
            let captured: Option<Option<HotkeyBinding>> = ctx.input(|i| {
                for ev in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } = ev
                    {
                        if *key == egui::Key::Escape {
                            return Some(None);
                        }
                        if let Some(token) = egui_key_to_token(*key) {
                            let ctrl = modifiers.command || modifiers.ctrl;
                            return Some(Some(HotkeyBinding::new(
                                token,
                                ctrl,
                                modifiers.alt,
                                modifiers.shift,
                            )));
                        }
                    }
                }
                None
            });
            if let Some(result) = captured {
                if let Some(binding) = result {
                    self.profile.hotkeys.set(target_action, Some(binding));
                    self.save_profile();
                }
                self.capturing_hotkey = None;
            }
            return;
        }

        if text_input_focused(ctx) || ctx.memory(|m| m.any_popup_open()) {
            return;
        }
        // A keyboard-focused button keeps arrow keys for focus movement.
        let widget_focused = ctx.memory(|m| m.focused().is_some());
        let key_events: Vec<(egui::Key, egui::Modifiers, bool)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| match ev {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers, *repeat)),
                    _ => None,
                })
                .collect()
        });
        if key_events.is_empty() {
            return;
        }
        let modal_open = self.any_modal_open();
        let pointer_busy = ctx.input(|i| i.pointer.any_down());

        for (key, mods, repeat) in key_events {
            if key == egui::Key::Escape {
                if self.scene_rename_idx.is_some() {
                    continue;
                }
                if !self.close_top_modal() {
                    self.selected_layer_id = None;
                }
                continue;
            }
            if modal_open || pointer_busy {
                continue;
            }

            let ctrl = mods.command || mods.ctrl;
            let alt = mods.alt;
            let shift = mods.shift;

            if !ctrl
                && !alt
                && (repeat || widget_focused)
                && matches!(key, egui::Key::A | egui::Key::S)
            {
                continue;
            }

            if key == egui::Key::Space
                && !ctrl
                && !alt
                && !shift
                && !widget_focused
                && self.studio_mode
            {
                // Same scene in Preview and Program still needs the
                // transition when Preview edits are dirty: that is how
                // added overlay/window sources reach Program.
                if self.profile.active_scene_idx != self.program_scene_idx_safe()
                    || self.scene_dirty
                {
                    self.execute_studio_transition();
                }
                continue;
            }

            // 1. Check user-customizable OBS hotkeys first
            if let Some(token) = egui_key_to_token(key)
                && let Some(action) = self.profile.hotkeys.match_action(token, ctrl, alt, shift)
            {
                if repeat
                    && matches!(
                        action,
                        HotkeyAction::Highlight
                            | HotkeyAction::NextScene
                            | HotkeyAction::PreviousScene
                    )
                {
                    continue;
                }
                self.execute_hotkey_action(action);
                continue;
            }

            // 2. Fixed secondary shortcuts (Ctrl+Shift+Z Redo, Arrows nudge, 1-9 Scene switch)
            if ctrl && !alt && shift && key == egui::Key::Z {
                self.redo();
                continue;
            }
            if !ctrl && !alt {
                if let Some(offset) = scene_navigation_offset(key, shift, repeat, widget_focused) {
                    self.switch_scene_relative(offset);
                    continue;
                }
                match key {
                    egui::Key::ArrowLeft if !widget_focused => self.nudge_selected(-1, 0, shift),
                    egui::Key::ArrowRight if !widget_focused => self.nudge_selected(1, 0, shift),
                    egui::Key::ArrowUp if !widget_focused => self.nudge_selected(0, -1, shift),
                    egui::Key::ArrowDown if !widget_focused => self.nudge_selected(0, 1, shift),
                    egui::Key::Num1 if !shift => self.switch_scene(0),
                    egui::Key::Num2 if !shift => self.switch_scene(1),
                    egui::Key::Num3 if !shift => self.switch_scene(2),
                    egui::Key::Num4 if !shift => self.switch_scene(3),
                    egui::Key::Num5 if !shift => self.switch_scene(4),
                    egui::Key::Num6 if !shift => self.switch_scene(5),
                    egui::Key::Num7 if !shift => self.switch_scene(6),
                    egui::Key::Num8 if !shift => self.switch_scene(7),
                    egui::Key::Num9 if !shift => self.switch_scene(8),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn execute_hotkey_action(&mut self, action: HotkeyAction) {
        let selected = self
            .selected_layer_id
            .clone()
            .filter(|id| self.active_scene().layers.iter().any(|l| &l.id == id));

        match action {
            HotkeyAction::ToggleStream => {
                if self.is_live {
                    self.pending_confirm = Some(ConfirmAction::EndLive);
                } else {
                    let engine_ready = self.bridge.as_ref().is_some_and(|b| b.is_connected());
                    let prog_layers = self.available_layers(self.program_scene_idx_safe());
                    match go_live_blocker(
                        engine_ready,
                        self.busy_label.is_some(),
                        self.logged_in,
                        &prog_layers,
                    ) {
                        Some(reason) => self.error_banner = Some(reason.into()),
                        None => self.start_live_broadcast(),
                    }
                }
            }
            HotkeyAction::Highlight => {
                if !self.is_live || self.live_stop_flag.is_none() || self.active_room_id.is_empty()
                {
                    self.host_notices
                        .show_message("Start a TikTok LIVE to mark a highlight.");
                    return;
                }
                let Some(client) = self.bridge.clone() else {
                    return;
                };
                let room = self.active_room_id.clone();
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let reply = client.call(
                        "webcast.highlight",
                        json!({"roomId":room}),
                        Duration::from_secs(12),
                    );
                    let result = reply
                        .as_ref()
                        .ok()
                        .and_then(|v| v["result"].as_str())
                        .unwrap_or("unknown")
                        .to_owned();
                    let _ = tx.send(WorkerMsg::HighlightResult { room, result });
                });
            }
            HotkeyAction::ToggleRecord => {
                if self.is_recording {
                    self.stop_recording();
                } else if self.mediasdk_ready && self.busy_label.is_none() {
                    self.start_recording();
                }
            }
            HotkeyAction::ToggleStudioMode => {
                self.studio_mode = !self.studio_mode;
                self.program_scene_idx = self.profile.active_scene_idx;
                if !self.studio_mode {
                    self.mark_scene_dirty();
                }
            }
            HotkeyAction::StudioTransition => {
                if self.studio_mode {
                    self.execute_studio_transition();
                }
            }
            HotkeyAction::ToggleEcoMode => {
                self.profile.eco_mode = !self.profile.eco_mode;
                self.save_profile();
            }
            HotkeyAction::TogglePreview => {
                self.profile.preview_enabled = !self.profile.preview_enabled;
                self.save_profile();
                if let Some(client) = self.bridge.clone() {
                    let en = self.profile.preview_enabled;
                    thread::spawn(move || {
                        let _ = client.call(
                            "mediasdk.setPreviewEnabled",
                            json!({ "enabled": en }),
                            Duration::from_secs(5),
                        );
                    });
                }
            }
            HotkeyAction::ToggleMuteMic => {
                if let Some(ch) = self
                    .profile
                    .audio_channels
                    .iter_mut()
                    .find(|c| c.kind == AudioChannelKind::Mic)
                {
                    ch.muted = !ch.muted;
                    let cloned = ch.clone();
                    self.push_single_audio_channel(&cloned);
                    self.save_profile();
                }
            }
            HotkeyAction::ToggleMuteDesktop => {
                if let Some(ch) = self
                    .profile
                    .audio_channels
                    .iter_mut()
                    .find(|c| c.kind == AudioChannelKind::Speaker)
                {
                    ch.muted = !ch.muted;
                    let cloned = ch.clone();
                    self.push_single_audio_channel(&cloned);
                    self.save_profile();
                }
            }
            HotkeyAction::FillSource => {
                if let Some(id) = selected {
                    self.apply_layer_action(&id, LayerAction::Fill);
                }
            }
            HotkeyAction::ToggleSourceVisible => {
                if let Some(id) = selected {
                    self.apply_layer_action(&id, LayerAction::ToggleVisible);
                }
            }
            HotkeyAction::ToggleSourceLock => {
                if let Some(id) = selected {
                    self.apply_layer_action(&id, LayerAction::ToggleLock);
                }
            }
            HotkeyAction::DuplicateSource => {
                if let Some(id) = selected {
                    self.apply_layer_action(&id, LayerAction::Duplicate);
                }
            }
            HotkeyAction::RemoveSource => {
                if let Some(id) = selected {
                    self.apply_layer_action(&id, LayerAction::Remove);
                }
            }
            HotkeyAction::RenameScene => {
                if self.profile.hidden_docks[0] {
                    self.profile.hidden_docks[0] = false;
                    self.save_profile();
                }
                self.begin_scene_rename(self.profile.active_scene_idx);
            }
            HotkeyAction::NextScene => self.switch_scene_relative(1),
            HotkeyAction::PreviousScene => self.switch_scene_relative(-1),
            HotkeyAction::Undo => self.undo(),
            HotkeyAction::Redo => self.redo(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_handle_prefixes_at_sign_without_duplicating() {
        assert_eq!(format_account_handle("creator_id", "100"), "@creator_id");
        assert_eq!(format_account_handle("@creator_id", "100"), "@creator_id");
        assert_eq!(format_account_handle("", "998877"), "@998877");
        assert_eq!(format_account_handle("", ""), "Account");
    }

    #[test]
    fn shortcut_map_covers_canvas_keys_and_respects_modifiers() {
        use egui::{Key, Modifiers};
        let none = Modifiers::NONE;
        let shift = Modifiers::SHIFT;
        let ctrl = Modifiers::CTRL;
        assert_eq!(map_shortcut(Key::Delete, none), Some(Shortcut::Remove));
        assert_eq!(
            map_shortcut(Key::ArrowLeft, none),
            Some(Shortcut::Nudge {
                dx: -1,
                dy: 0,
                fast: false
            })
        );
        assert_eq!(
            map_shortcut(Key::ArrowDown, shift),
            Some(Shortcut::Nudge {
                dx: 0,
                dy: 1,
                fast: true
            })
        );
        assert_eq!(map_shortcut(Key::D, ctrl), Some(Shortcut::Duplicate));
        assert_eq!(map_shortcut(Key::Z, ctrl), Some(Shortcut::Undo));
        assert_eq!(map_shortcut(Key::Y, ctrl), Some(Shortcut::Redo));
        assert_eq!(
            map_shortcut(Key::Z, Modifiers::CTRL | Modifiers::SHIFT),
            Some(Shortcut::Redo)
        );
        assert_eq!(map_shortcut(Key::F2, none), Some(Shortcut::RenameScene));
        assert_eq!(
            map_shortcut(Key::Num1, none),
            Some(Shortcut::SwitchScene(0))
        );
        assert_eq!(
            map_shortcut(Key::Num9, none),
            Some(Shortcut::SwitchScene(8))
        );
        assert_eq!(map_shortcut(Key::F, none), Some(Shortcut::Fill));
        assert_eq!(map_shortcut(Key::H, none), Some(Shortcut::ToggleVisible));
        assert_eq!(map_shortcut(Key::L, none), Some(Shortcut::ToggleLock));
        assert_eq!(map_shortcut(Key::A, none), Some(Shortcut::PreviousScene));
        assert_eq!(map_shortcut(Key::S, none), Some(Shortcut::NextScene));
        assert_eq!(
            map_shortcut(Key::Space, none),
            Some(Shortcut::StudioTransition)
        );
        assert_eq!(map_shortcut(Key::Escape, none), Some(Shortcut::Escape));
        assert_eq!(map_shortcut(Key::F, shift), None);
        assert_eq!(map_shortcut(Key::F, ctrl), None);
        assert_eq!(map_shortcut(Key::H, shift), None);
        assert_eq!(map_shortcut(Key::D, none), None);
        assert_eq!(map_shortcut(Key::H, ctrl), None);
        assert_eq!(map_shortcut(Key::Delete, Modifiers::ALT), None);
    }

    #[test]
    fn scene_navigation_ignores_key_repeat_and_focused_widgets() {
        use egui::Key;
        assert_eq!(
            scene_navigation_offset(Key::A, false, false, false),
            Some(-1)
        );
        assert_eq!(
            scene_navigation_offset(Key::S, false, false, false),
            Some(1)
        );
        assert_eq!(scene_navigation_offset(Key::A, false, true, false), None);
        assert_eq!(scene_navigation_offset(Key::S, false, false, true), None);
        assert_eq!(scene_navigation_offset(Key::S, true, false, false), None);
    }
}
