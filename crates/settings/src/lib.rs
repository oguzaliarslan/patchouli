//! Application settings.
//!
//! [`Settings`] mirrors Taiga v2's `settings.json`: a flat JSON object with
//! dotted keys (`"track.update.delay": 120`) and the same defaults, so Taiga's
//! file can be read as-is.
//!
//! [`SettingsStore`] loads and saves the file and reports which keys changed.

mod store;

pub use store::{Error, Listener, SettingsStore};

use patchouli_core::feed::Filter;
use patchouli_core::{ServiceId, TitleLanguage};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// File name Taiga uses for its settings.
pub const FILE_NAME: &str = "settings.json";

/// Bounds Taiga enforces on the update delay, in seconds.
pub const UPDATE_DELAY_MIN: u32 = 10;
pub const UPDATE_DELAY_MAX: u32 = 3600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

/// What to do when an automatic feed check selects new items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentNewAction {
    #[default]
    Notify,
    Download,
}

/// Taiga v1's default feed (`rss/torrent/source/address`).
pub const DEFAULT_TORRENT_SOURCE: &str = "https://www.tokyotosho.info/rss.php?filter=1,11&zwnj=0";
/// Taiga v1's default search (`%title%` is replaced).
pub const DEFAULT_TORRENT_SEARCH: &str = "https://nyaa.si/?page=rss&c=1_2&f=0&q=%title%";

/// All settings, keyed as in Taiga's `taiga/settings.hpp`. Torrent settings
/// (`torrents.*`) are from Taiga v1, which v2 doesn't have yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(rename = "app.closeToTray")]
    pub app_close_to_tray: bool,
    /// Tell the user what was recognised and which episodes have aired.
    #[serde(rename = "app.notifications")]
    pub app_notifications: bool,
    /// Registered to start when the user signs in to Windows.
    #[serde(rename = "app.startWithWindows")]
    pub app_start_with_windows: bool,
    #[serde(rename = "app.colorScheme")]
    pub app_color_scheme: ColorScheme,
    #[serde(rename = "app.hideNsfw")]
    pub app_hide_nsfw: bool,
    /// System-wide shortcut: next episode of what's playing watched. Empty is off.
    #[serde(rename = "app.hotkeys.increment")]
    pub hotkey_increment: String,
    /// System-wide shortcut: pause or resume player detection.
    #[serde(rename = "app.hotkeys.toggleDetection")]
    pub hotkey_toggle_detection: String,
    #[serde(rename = "app.titleLanguage")]
    pub app_title_language: TitleLanguage,

    #[serde(rename = "library.folders")]
    pub library_folders: Vec<String>,

    /// App version that last wrote the file.
    #[serde(rename = "meta.version")]
    pub meta_version: String,

    #[serde(rename = "sync.enabled")]
    pub sync_enabled: bool,
    /// Copy list changes to the other service too.
    #[serde(rename = "sync.mirror.enabled")]
    pub sync_mirror: bool,
    #[serde(rename = "sync.service")]
    pub sync_service: ServiceId,

    /// Player names that are not detected.
    #[serde(rename = "track.detection.disabledPlayers")]
    pub disabled_players: Vec<String>,
    #[serde(rename = "track.detection.enabled")]
    pub detection_enabled: bool,
    #[serde(rename = "track.detection.streaming.enabled")]
    pub streaming_detection_enabled: bool,

    /// Seconds an episode plays before it counts as watched, between
    /// [`UPDATE_DELAY_MIN`] and [`UPDATE_DELAY_MAX`]. Players that report their
    /// position are judged by that instead.
    #[serde(rename = "track.update.delay")]
    pub update_delay_secs: u32,
    /// The password of VLC's web interface, which reports the position.
    #[serde(rename = "track.position.vlcPassword")]
    pub position_vlc_password: String,

    #[serde(rename = "torrents.source")]
    pub torrent_source: String,
    #[serde(rename = "torrents.searchUrl")]
    pub torrent_search_url: String,
    #[serde(rename = "torrents.autoCheck.enabled")]
    pub torrent_auto_check: bool,
    #[serde(rename = "torrents.autoCheck.action")]
    pub torrent_new_action: TorrentNewAction,
    /// The BitTorrent client; the default program if empty.
    #[serde(rename = "torrents.app.path")]
    pub torrent_app_path: String,
    /// Tell the client to save into a folder named after the anime in here,
    /// unless the anime has its own folder. Empty leaves it to the client.
    #[serde(rename = "torrents.download.folder")]
    pub torrent_download_folder: String,
    #[serde(rename = "torrents.filters")]
    pub torrent_filters: Vec<Filter>,

    /// What the pages remember (`ui.*`). Other unknown keys are dropped.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    /// Taiga's defaults.
    fn default() -> Self {
        Self {
            app_close_to_tray: true,
            app_notifications: true,
            app_start_with_windows: false,
            app_color_scheme: ColorScheme::System,
            app_hide_nsfw: true,
            hotkey_increment: "Ctrl+Alt+Shift+Up".into(),
            hotkey_toggle_detection: "Ctrl+Alt+Shift+P".into(),
            app_title_language: TitleLanguage::Romaji,
            library_folders: Vec::new(),
            meta_version: String::new(),
            sync_enabled: true,
            sync_mirror: false,
            sync_service: ServiceId::AniList,
            disabled_players: Vec::new(),
            detection_enabled: true,
            streaming_detection_enabled: false,
            update_delay_secs: 120,
            position_vlc_password: String::new(),
            torrent_source: DEFAULT_TORRENT_SOURCE.into(),
            torrent_search_url: DEFAULT_TORRENT_SEARCH.into(),
            // Taiga checks by default; off here until the user sets a feed up.
            torrent_auto_check: false,
            torrent_new_action: TorrentNewAction::Notify,
            torrent_app_path: String::new(),
            torrent_download_folder: String::new(),
            torrent_filters: patchouli_core::feed::default_filters(),
            extra: Map::new(),
        }
    }
}

impl Settings {
    /// Clamps values to the ranges Taiga allows and drops unused keys.
    pub fn normalize(&mut self) {
        self.update_delay_secs = self
            .update_delay_secs
            .clamp(UPDATE_DELAY_MIN, UPDATE_DELAY_MAX);
        self.extra.retain(|key, _| key.starts_with("ui."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_taiga_settings_file() {
        let json = r#"{
            "app.style": "fusion",
            "app.titleLanguage": "english",
            "library.folders": ["D:/Anime"],
            "sync.service": "myanimelist",
            "track.update.delay": 90,
            "ui.page": "list"
        }"#;
        let mut settings: Settings = serde_json::from_str(json).unwrap();
        settings.normalize();
        assert_eq!(settings.app_title_language, TitleLanguage::English);
        assert_eq!(settings.library_folders, ["D:/Anime"]);
        assert_eq!(settings.sync_service, ServiceId::MyAnimeList);
        assert_eq!(settings.update_delay_secs, 90);
        // Unspecified keys take the defaults.
        assert!(settings.app_close_to_tray);

        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["ui.page"], "list");
        assert_eq!(saved["app.colorScheme"], "system");
        // Unused keys are dropped.
        assert_eq!(saved.get("app.style"), None);
    }

    #[test]
    fn normalize_clamps_update_delay() {
        let mut settings = Settings {
            update_delay_secs: 1,
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(settings.update_delay_secs, UPDATE_DELAY_MIN);
        settings.update_delay_secs = 99_999;
        settings.normalize();
        assert_eq!(settings.update_delay_secs, UPDATE_DELAY_MAX);
    }
}
