use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyAction {
    ToggleStream,
    ToggleRecord,
    Highlight,
    ToggleStudioMode,
    StudioTransition,
    ToggleEcoMode,
    TogglePreview,
    ToggleMuteMic,
    ToggleMuteDesktop,
    FillSource,
    ToggleSourceVisible,
    ToggleSourceLock,
    DuplicateSource,
    RemoveSource,
    RenameScene,
    NextScene,
    PreviousScene,
    Undo,
    Redo,
}

impl HotkeyAction {
    pub const ALL: [Self; 19] = [
        Self::ToggleStream,
        Self::ToggleRecord,
        Self::Highlight,
        Self::ToggleStudioMode,
        Self::StudioTransition,
        Self::ToggleEcoMode,
        Self::TogglePreview,
        Self::ToggleMuteMic,
        Self::ToggleMuteDesktop,
        Self::FillSource,
        Self::ToggleSourceVisible,
        Self::ToggleSourceLock,
        Self::DuplicateSource,
        Self::RemoveSource,
        Self::RenameScene,
        Self::NextScene,
        Self::PreviousScene,
        Self::Undo,
        Self::Redo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleStream => "Start / Stop Streaming",
            Self::Highlight => "Mark LIVE Highlight",
            Self::ToggleRecord => "Start / Stop Recording",
            Self::ToggleStudioMode => "Toggle Studio Mode",
            Self::StudioTransition => "Transition Scene",
            Self::ToggleEcoMode => "Toggle Eco Mode",
            Self::TogglePreview => "Toggle Preview",
            Self::ToggleMuteMic => "Mute / Unmute Mic",
            Self::ToggleMuteDesktop => "Mute / Unmute Desktop Audio",
            Self::FillSource => "Fill Source to Canvas",
            Self::ToggleSourceVisible => "Show / Hide Source",
            Self::ToggleSourceLock => "Lock / Unlock Source",
            Self::DuplicateSource => "Duplicate Source",
            Self::RemoveSource => "Remove Source",
            Self::RenameScene => "Rename Scene",
            Self::NextScene => "Next Scene",
            Self::PreviousScene => "Previous Scene",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
}

impl HotkeyBinding {
    pub fn new(key: impl Into<String>, ctrl: bool, alt: bool, shift: bool) -> Self {
        Self {
            key: key.into(),
            ctrl,
            alt,
            shift,
        }
    }

    pub fn display_label(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(self.key.as_str());
        parts.join("+")
    }

    pub fn matches(&self, key_token: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        self.ctrl == ctrl
            && self.alt == alt
            && self.shift == shift
            && self.key.eq_ignore_ascii_case(key_token)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyMap {
    #[serde(default)]
    pub toggle_stream: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_record: Option<HotkeyBinding>,
    #[serde(default = "default_highlight")]
    pub highlight: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_studio_mode: Option<HotkeyBinding>,
    #[serde(default)]
    pub studio_transition: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_eco_mode: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_preview: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_mute_mic: Option<HotkeyBinding>,
    #[serde(default)]
    pub toggle_mute_desktop: Option<HotkeyBinding>,
    #[serde(default = "default_hk_fill")]
    pub fill_source: Option<HotkeyBinding>,
    #[serde(default = "default_hk_visible")]
    pub toggle_source_visible: Option<HotkeyBinding>,
    #[serde(default = "default_hk_lock")]
    pub toggle_source_lock: Option<HotkeyBinding>,
    #[serde(default = "default_hk_duplicate")]
    pub duplicate_source: Option<HotkeyBinding>,
    #[serde(default = "default_hk_remove")]
    pub remove_source: Option<HotkeyBinding>,
    #[serde(default = "default_hk_rename_scene")]
    pub rename_scene: Option<HotkeyBinding>,
    #[serde(default = "default_hk_next_scene")]
    pub next_scene: Option<HotkeyBinding>,
    #[serde(default = "default_hk_previous_scene")]
    pub previous_scene: Option<HotkeyBinding>,
    #[serde(default = "default_hk_undo")]
    pub undo: Option<HotkeyBinding>,
    #[serde(default = "default_hk_redo")]
    pub redo: Option<HotkeyBinding>,
}

fn default_highlight() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("H", true, false, false))
}

fn default_hk_fill() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("F", false, false, false))
}
fn default_hk_visible() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("H", false, false, false))
}
fn default_hk_lock() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("L", false, false, false))
}
fn default_hk_duplicate() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("D", true, false, false))
}
fn default_hk_remove() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("Delete", false, false, false))
}
fn default_hk_rename_scene() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("F2", false, false, false))
}
fn default_hk_next_scene() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("PageDown", false, false, false))
}
fn default_hk_previous_scene() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("PageUp", false, false, false))
}
fn default_hk_undo() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("Z", true, false, false))
}
fn default_hk_redo() -> Option<HotkeyBinding> {
    Some(HotkeyBinding::new("Y", true, false, false))
}

impl Default for HotkeyMap {
    fn default() -> Self {
        Self {
            toggle_stream: None,
            toggle_record: None,
            highlight: default_highlight(),
            toggle_studio_mode: None,
            studio_transition: None,
            toggle_eco_mode: None,
            toggle_preview: None,
            toggle_mute_mic: None,
            toggle_mute_desktop: None,
            fill_source: default_hk_fill(),
            toggle_source_visible: default_hk_visible(),
            toggle_source_lock: default_hk_lock(),
            duplicate_source: default_hk_duplicate(),
            remove_source: default_hk_remove(),
            rename_scene: default_hk_rename_scene(),
            next_scene: default_hk_next_scene(),
            previous_scene: default_hk_previous_scene(),
            undo: default_hk_undo(),
            redo: default_hk_redo(),
        }
    }
}

impl HotkeyMap {
    pub fn get(&self, action: HotkeyAction) -> Option<&HotkeyBinding> {
        match action {
            HotkeyAction::ToggleStream => self.toggle_stream.as_ref(),
            HotkeyAction::Highlight => self.highlight.as_ref().filter(|b| {
                // Preserve an older profile's existing Ctrl+H assignment.
                !HotkeyAction::ALL.into_iter().any(|a| {
                    a != HotkeyAction::Highlight
                        && self
                            .get(a)
                            .is_some_and(|other| other.matches(&b.key, b.ctrl, b.alt, b.shift))
                })
            }),
            HotkeyAction::ToggleRecord => self.toggle_record.as_ref(),
            HotkeyAction::ToggleStudioMode => self.toggle_studio_mode.as_ref(),
            HotkeyAction::StudioTransition => self.studio_transition.as_ref(),
            HotkeyAction::ToggleEcoMode => self.toggle_eco_mode.as_ref(),
            HotkeyAction::TogglePreview => self.toggle_preview.as_ref(),
            HotkeyAction::ToggleMuteMic => self.toggle_mute_mic.as_ref(),
            HotkeyAction::ToggleMuteDesktop => self.toggle_mute_desktop.as_ref(),
            HotkeyAction::FillSource => self.fill_source.as_ref(),
            HotkeyAction::ToggleSourceVisible => self.toggle_source_visible.as_ref(),
            HotkeyAction::ToggleSourceLock => self.toggle_source_lock.as_ref(),
            HotkeyAction::DuplicateSource => self.duplicate_source.as_ref(),
            HotkeyAction::RemoveSource => self.remove_source.as_ref(),
            HotkeyAction::RenameScene => self.rename_scene.as_ref(),
            HotkeyAction::NextScene => self.next_scene.as_ref(),
            HotkeyAction::PreviousScene => self.previous_scene.as_ref(),
            HotkeyAction::Undo => self.undo.as_ref(),
            HotkeyAction::Redo => self.redo.as_ref(),
        }
    }

    pub fn set(&mut self, action: HotkeyAction, binding: Option<HotkeyBinding>) {
        // Avoid duplicate conflicts: unbind any other action using the same chord
        if let Some(ref b) = binding {
            for other in HotkeyAction::ALL {
                if other != action
                    && self
                        .get(other)
                        .is_some_and(|cur| cur.matches(&b.key, b.ctrl, b.alt, b.shift))
                {
                    *self.slot_mut(other) = None;
                }
            }
        }
        *self.slot_mut(action) = binding;
    }

    fn slot_mut(&mut self, action: HotkeyAction) -> &mut Option<HotkeyBinding> {
        match action {
            HotkeyAction::ToggleStream => &mut self.toggle_stream,
            HotkeyAction::Highlight => &mut self.highlight,
            HotkeyAction::ToggleRecord => &mut self.toggle_record,
            HotkeyAction::ToggleStudioMode => &mut self.toggle_studio_mode,
            HotkeyAction::StudioTransition => &mut self.studio_transition,
            HotkeyAction::ToggleEcoMode => &mut self.toggle_eco_mode,
            HotkeyAction::TogglePreview => &mut self.toggle_preview,
            HotkeyAction::ToggleMuteMic => &mut self.toggle_mute_mic,
            HotkeyAction::ToggleMuteDesktop => &mut self.toggle_mute_desktop,
            HotkeyAction::FillSource => &mut self.fill_source,
            HotkeyAction::ToggleSourceVisible => &mut self.toggle_source_visible,
            HotkeyAction::ToggleSourceLock => &mut self.toggle_source_lock,
            HotkeyAction::DuplicateSource => &mut self.duplicate_source,
            HotkeyAction::RemoveSource => &mut self.remove_source,
            HotkeyAction::RenameScene => &mut self.rename_scene,
            HotkeyAction::NextScene => &mut self.next_scene,
            HotkeyAction::PreviousScene => &mut self.previous_scene,
            HotkeyAction::Undo => &mut self.undo,
            HotkeyAction::Redo => &mut self.redo,
        }
    }

    pub fn match_action(
        &self,
        key_token: &str,
        ctrl: bool,
        alt: bool,
        shift: bool,
    ) -> Option<HotkeyAction> {
        HotkeyAction::ALL.into_iter().find(|&action| {
            self.get(action)
                .is_some_and(|b| b.matches(key_token, ctrl, alt, shift))
        })
    }
}

pub fn egui_key_to_token(key: eframe::egui::Key) -> Option<&'static str> {
    use eframe::egui::Key;
    match key {
        Key::A => Some("A"),
        Key::B => Some("B"),
        Key::C => Some("C"),
        Key::D => Some("D"),
        Key::E => Some("E"),
        Key::F => Some("F"),
        Key::G => Some("G"),
        Key::H => Some("H"),
        Key::I => Some("I"),
        Key::J => Some("J"),
        Key::K => Some("K"),
        Key::L => Some("L"),
        Key::M => Some("M"),
        Key::N => Some("N"),
        Key::O => Some("O"),
        Key::P => Some("P"),
        Key::Q => Some("Q"),
        Key::R => Some("R"),
        Key::S => Some("S"),
        Key::T => Some("T"),
        Key::U => Some("U"),
        Key::V => Some("V"),
        Key::W => Some("W"),
        Key::X => Some("X"),
        Key::Y => Some("Y"),
        Key::Z => Some("Z"),
        Key::Num0 => Some("0"),
        Key::Num1 => Some("1"),
        Key::Num2 => Some("2"),
        Key::Num3 => Some("3"),
        Key::Num4 => Some("4"),
        Key::Num5 => Some("5"),
        Key::Num6 => Some("6"),
        Key::Num7 => Some("7"),
        Key::Num8 => Some("8"),
        Key::Num9 => Some("9"),
        Key::F1 => Some("F1"),
        Key::F2 => Some("F2"),
        Key::F3 => Some("F3"),
        Key::F4 => Some("F4"),
        Key::F5 => Some("F5"),
        Key::F6 => Some("F6"),
        Key::F7 => Some("F7"),
        Key::F8 => Some("F8"),
        Key::F9 => Some("F9"),
        Key::F10 => Some("F10"),
        Key::F11 => Some("F11"),
        Key::F12 => Some("F12"),
        Key::Delete => Some("Delete"),
        Key::Backspace => Some("Backspace"),
        Key::Space => Some("Space"),
        Key::Insert => Some("Insert"),
        Key::Home => Some("Home"),
        Key::End => Some("End"),
        Key::PageUp => Some("PageUp"),
        Key::PageDown => Some("PageDown"),
        Key::Minus => Some("-"),
        Key::Equals => Some("="),
        Key::OpenBracket => Some("["),
        Key::CloseBracket => Some("]"),
        Key::Backslash => Some("\\"),
        Key::Semicolon => Some(";"),
        Key::Quote => Some("'"),
        Key::Comma => Some(","),
        Key::Period => Some("."),
        Key::Slash => Some("/"),
        Key::Backtick => Some("`"),
        _ => None,
    }
}

#[test]
fn live_highlight_rebind_and_old_profiles() {
    let mut hk: HotkeyMap = serde_json::from_str("{}").unwrap();
    assert_eq!(
        hk.match_action("H", true, false, false),
        Some(HotkeyAction::Highlight)
    );
    assert_eq!(
        hk.match_action("H", false, false, false),
        Some(HotkeyAction::ToggleSourceVisible)
    );
    hk.set(
        HotkeyAction::Highlight,
        Some(HotkeyBinding::new("F8", false, false, false)),
    );
    let mut hk: HotkeyMap = serde_json::from_value(serde_json::to_value(hk).unwrap()).unwrap();
    assert_eq!(
        hk.match_action("F8", false, false, false),
        Some(HotkeyAction::Highlight)
    );
    hk.set(HotkeyAction::Highlight, None);
    assert!(
        serde_json::from_value::<HotkeyMap>(serde_json::to_value(hk).unwrap())
            .unwrap()
            .highlight
            .is_none()
    );
    let old: HotkeyMap =
        serde_json::from_str(r#"{"toggle_record":{"key":"H","ctrl":true}}"#).unwrap();
    assert_eq!(
        old.match_action("H", true, false, false),
        Some(HotkeyAction::ToggleRecord)
    );
    assert!(old.get(HotkeyAction::Highlight).is_none());
}

#[test]
fn next_previous_scene_hotkey_defaults_and_rebind() {
    let mut hk: HotkeyMap = serde_json::from_str("{}").unwrap();
    assert_eq!(
        hk.match_action("PageDown", false, false, false),
        Some(HotkeyAction::NextScene)
    );
    assert_eq!(
        hk.match_action("PageUp", false, false, false),
        Some(HotkeyAction::PreviousScene)
    );
    hk.set(
        HotkeyAction::NextScene,
        Some(HotkeyBinding::new("N", true, false, false)),
    );
    let hk: HotkeyMap = serde_json::from_value(serde_json::to_value(hk).unwrap()).unwrap();
    assert_eq!(
        hk.match_action("N", true, false, false),
        Some(HotkeyAction::NextScene)
    );
    assert_eq!(hk.match_action("PageDown", false, false, false), None);
}
