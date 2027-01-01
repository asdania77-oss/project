use super::*;

mod audio_mixer;
mod live_feed;
pub(in crate::app) use live_feed::FeedCssEditor;
mod panels;
mod soundboard;
pub(crate) use panels::{default_dock_state, load_dock_workspace};
mod widgets;

pub(crate) use widgets::configure_studio_theme;
use widgets::paint_telemetry_pill;
pub(in crate::app) use widgets::{
    dock_button, layer_menu_items, modal_footer_sep, modal_primary_button, modal_secondary_button,
    paint_count_pill, paint_keyboard_focus_ring, paint_status_pill, seed_modal_sizes,
    show_studio_modal, take_modal_sizes_if_dirty, text_input_focused,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StudioDockTab {
    Preview,
    Scenes,
    Sources,
    AudioMixer,
    SceneTransitions,
    Controls,
    LiveFeed,
    Soundboard,
    Plugins,
}

impl StudioDockTab {
    pub(crate) const ALL: [Self; 9] = [
        Self::Preview,
        Self::Scenes,
        Self::Sources,
        Self::AudioMixer,
        Self::SceneTransitions,
        Self::Controls,
        Self::LiveFeed,
        Self::Soundboard,
        Self::Plugins,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Preview => "Preview",
            Self::Scenes => "Scenes",
            Self::Sources => "Sources",
            Self::AudioMixer => "Audio Mixer",
            Self::SceneTransitions => "Scene Transitions",
            Self::Controls => "Controls",
            Self::LiveFeed => "Live Feed",
            Self::Soundboard => "Soundboard",
            Self::Plugins => "Plugins",
        }
    }

    fn is_open(self, profile: &crate::obs_model::ObsProfile) -> bool {
        match self {
            Self::Preview => profile.show_preview_panel,
            Self::Scenes => !profile.hidden_docks[0],
            Self::Sources => !profile.hidden_docks[1],
            Self::AudioMixer => !profile.hidden_docks[2],
            Self::SceneTransitions => !profile.hidden_docks[3],
            Self::Controls => !profile.hidden_docks[4],
            Self::LiveFeed => profile.show_live_feed,
            Self::Soundboard => profile.show_soundboard,
            Self::Plugins => profile.show_plugins,
        }
    }

    fn set_open(self, profile: &mut crate::obs_model::ObsProfile, open: bool) {
        match self {
            Self::Preview => profile.show_preview_panel = open,
            Self::Scenes => profile.hidden_docks[0] = !open,
            Self::Sources => profile.hidden_docks[1] = !open,
            Self::AudioMixer => profile.hidden_docks[2] = !open,
            Self::SceneTransitions => profile.hidden_docks[3] = !open,
            Self::Controls => profile.hidden_docks[4] = !open,
            Self::LiveFeed => profile.show_live_feed = open,
            Self::Soundboard => profile.show_soundboard = open,
            Self::Plugins => profile.show_plugins = open,
        }
    }
}
