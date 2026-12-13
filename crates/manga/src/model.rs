//! Core data models and pure spread-layout logic for Patchouli's native manga engine.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Supported manga content source kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Local,
    Suwayomi,
    Opds,
    Komga,
    MangaDex,
    MangaKatana,
    Atsumaru,
    MangaFire,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Suwayomi => "suwayomi",
            Self::Opds => "opds",
            Self::Komga => "komga",
            Self::MangaDex => "mangadex",
            Self::MangaKatana => "mangakatana",
            Self::Atsumaru => "atsumaru",
            Self::MangaFire => "mangafire",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Local => "Local Folder",
            Self::Suwayomi => "Suwayomi / Tachidesk",
            Self::Opds => "OPDS Catalog",
            Self::Komga => "Komga",
            Self::MangaDex => "MangaDex",
            Self::MangaKatana => "MangaKatana",
            Self::Atsumaru => "Atsumaru",
            Self::MangaFire => "MangaFire",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SourceKind {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "local" => Ok(Self::Local),
            "suwayomi" | "tachidesk" => Ok(Self::Suwayomi),
            "opds" => Ok(Self::Opds),
            "komga" => Ok(Self::Komga),
            "mangadex" => Ok(Self::MangaDex),
            "mangakatana" => Ok(Self::MangaKatana),
            "atsumaru" => Ok(Self::Atsumaru),
            "mangafire" => Ok(Self::MangaFire),
            other => Err(format!("unknown manga source kind: {other}")),
        }
    }
}

/// Authentication configuration for remote manga sources.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthConfig {
    #[default]
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer {
        token: String,
    },
    ApiKey {
        #[serde(default = "default_api_key_header")]
        header: String,
        key: String,
    },
}

fn default_api_key_header() -> String {
    "X-API-Key".to_string()
}

fn default_true() -> bool {
    true
}

/// Serializable configuration describing a local or remote manga source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceConfig {
    pub id: String,
    pub kind: SourceKind,
    pub name: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub root_path: Option<PathBuf>,
    #[serde(default)]
    pub auth: AuthConfig,
    /// Optional preferred translation language (e.g. `"en"` for MangaDex).
    #[serde(default)]
    pub language: Option<String>,
    /// Optional default Suwayomi extension source ID for `MangaSource::search`.
    #[serde(default)]
    pub extension_source_id: Option<String>,
    /// Request compressed data-saver images when supported (e.g. MangaDex).
    #[serde(default)]
    pub data_saver: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl SourceConfig {
    pub fn local(
        id: impl Into<String>,
        name: impl Into<String>,
        root_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: SourceKind::Local,
            name: name.into(),
            base_url: None,
            root_path: Some(root_path.into()),
            auth: AuthConfig::None,
            language: None,
            extension_source_id: None,
            data_saver: false,
            enabled: true,
        }
    }

    pub fn suwayomi(
        id: impl Into<String>,
        name: impl Into<String>,
        base_url: impl Into<String>,
        auth: AuthConfig,
    ) -> Self {
        Self {
            id: id.into(),
            kind: SourceKind::Suwayomi,
            name: name.into(),
            base_url: Some(base_url.into()),
            root_path: None,
            auth,
            language: None,
            extension_source_id: None,
            data_saver: false,
            enabled: true,
        }
    }

    pub fn opds(
        id: impl Into<String>,
        name: impl Into<String>,
        base_url: impl Into<String>,
        auth: AuthConfig,
    ) -> Self {
        Self {
            id: id.into(),
            kind: SourceKind::Opds,
            name: name.into(),
            base_url: Some(base_url.into()),
            root_path: None,
            auth,
            language: None,
            extension_source_id: None,
            data_saver: false,
            enabled: true,
        }
    }

    pub fn komga(
        id: impl Into<String>,
        name: impl Into<String>,
        base_url: impl Into<String>,
        auth: AuthConfig,
    ) -> Self {
        Self {
            id: id.into(),
            kind: SourceKind::Komga,
            name: name.into(),
            base_url: Some(base_url.into()),
            root_path: None,
            auth,
            language: None,
            extension_source_id: None,
            data_saver: false,
            enabled: true,
        }
    }

    /// A website source with no settings of its own (MangaKatana, Atsumaru).
    pub fn web(id: impl Into<String>, name: impl Into<String>, kind: SourceKind) -> Self {
        Self {
            id: id.into(),
            kind,
            name: name.into(),
            base_url: None,
            root_path: None,
            auth: AuthConfig::None,
            language: None,
            extension_source_id: None,
            data_saver: false,
            enabled: true,
        }
    }

    pub fn mangadex(
        id: impl Into<String>,
        name: impl Into<String>,
        language: impl Into<String>,
        data_saver: bool,
    ) -> Self {
        Self {
            id: id.into(),
            kind: SourceKind::MangaDex,
            name: name.into(),
            base_url: Some("https://api.mangadex.org".to_string()),
            root_path: None,
            auth: AuthConfig::None,
            language: Some(language.into()),
            extension_source_id: None,
            data_saver,
            enabled: true,
        }
    }
}

/// Capabilities advertised by a [`crate::source::MangaSource`] implementation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCapabilities {
    pub can_search: bool,
    pub can_browse_library: bool,
    pub can_sync_progress: bool,
    pub can_list_extensions: bool,
    pub supports_page_streaming: bool,
}

/// Metadata parsed from an archive's or folder's `ComicInfo.xml` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComicInfo {
    pub title: Option<String>,
    pub series: Option<String>,
    pub number: Option<String>,
    pub volume: Option<i32>,
    pub summary: Option<String>,
    pub writer: Option<String>,
    pub penciller: Option<String>,
    pub genres: Vec<String>,
    pub web: Option<String>,
    pub anilist_id: Option<i32>,
    pub mal_id: Option<i32>,
    pub manga_direction: Option<String>,
    pub page_count: Option<u32>,
}

/// Lightweight summary of a manga series for grid/list views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesSummary {
    pub id: String,
    pub source_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub cover_path: Option<PathBuf>,
    pub unread_count: Option<u32>,
    pub in_library: bool,
}

/// Detailed metadata for a manga series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeriesDetail {
    pub summary: SeriesSummary,
    pub alt_titles: Vec<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub artists: Vec<String>,
    pub genres: Vec<String>,
    pub status: Option<String>,
    pub web_url: Option<String>,
    pub anilist_id: Option<i32>,
    pub mal_id: Option<i32>,
    pub comic_info: Option<ComicInfo>,
}

/// Metadata and reading progress for a single chapter or book.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChapterInfo {
    pub id: String,
    pub series_id: String,
    pub title: String,
    pub chapter_number: Option<f32>,
    pub volume_number: Option<i32>,
    pub scanlator: Option<String>,
    /// Unix timestamp in seconds, if known.
    pub uploaded_at: Option<i64>,
    pub read: bool,
    pub last_page_read: u32,
    pub page_count: Option<u32>,
}

/// Pixel dimensions of a page image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageDim {
    pub width: u32,
    pub height: u32,
}

impl PageDim {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Returns `true` when the page is wider than it is tall (a landscape double-spread).
    pub const fn is_landscape(self) -> bool {
        self.width > self.height
    }

    pub fn aspect_ratio(self) -> f32 {
        if self.height == 0 {
            0.0
        } else {
            self.width as f32 / self.height as f32
        }
    }
}

/// Descriptor for a single page inside a chapter (before fetching bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageDescriptor {
    pub index: usize,
    pub name: String,
    pub url: Option<String>,
    pub mime_type: Option<String>,
    pub dimensions: Option<PageDim>,
}

/// Raw encoded image bytes for a single page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageData {
    pub index: usize,
    pub bytes: Vec<u8>,
    pub mime_type: Option<String>,
}

/// Reader page layout mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingMode {
    #[default]
    Single,
    DoubleRtl,
    DoubleLtr,
    LongStrip,
}

impl ReadingMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::DoubleRtl => "double_rtl",
            Self::DoubleLtr => "double_ltr",
            Self::LongStrip => "long_strip",
        }
    }

    pub const fn is_double(self) -> bool {
        matches!(self, Self::DoubleRtl | Self::DoubleLtr)
    }

    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::DoubleRtl)
    }
}

impl fmt::Display for ReadingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReadingMode {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "single" => Ok(Self::Single),
            "double_rtl" | "doublertl" | "rtl" => Ok(Self::DoubleRtl),
            "double_ltr" | "doubleltr" | "ltr" => Ok(Self::DoubleLtr),
            "long_strip" | "longstrip" | "webtoon" => Ok(Self::LongStrip),
            other => Err(format!("unknown reading mode: {other}")),
        }
    }
}

/// Viewport image scaling mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    Width,
    Height,
    #[default]
    Both,
    Original,
}

impl FitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Width => "width",
            Self::Height => "height",
            Self::Both => "both",
            Self::Original => "original",
        }
    }
}

impl fmt::Display for FitMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FitMode {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "width" | "fit_width" => Ok(Self::Width),
            "height" | "fit_height" => Ok(Self::Height),
            "both" | "screen" | "fit_screen" | "contain" => Ok(Self::Both),
            "original" | "1:1" => Ok(Self::Original),
            other => Err(format!("unknown fit mode: {other}")),
        }
    }
}

/// A visual page spread containing one or two page indices placed in visual left/right slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Spread {
    pub left: Option<usize>,
    pub right: Option<usize>,
}

impl Spread {
    /// Returns `true` if this spread displays only a single page.
    pub const fn is_single(self) -> bool {
        self.left.is_none() || self.right.is_none()
    }

    /// Returns `true` if the given page index is displayed in this spread.
    pub const fn contains(self, page: usize) -> bool {
        matches!(self.left, Some(p) if p == page) || matches!(self.right, Some(p) if p == page)
    }

    /// Returns the lowest (earliest-reading) page index present in this spread.
    pub fn primary_page(self) -> Option<usize> {
        match (self.left, self.right) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

/// Computes visual spreads for a chapter from page dimensions, reading mode, and cover offset.
///
/// Rules:
/// - `Single` and `LongStrip`: every page `i` yields `Spread { left: Some(i), right: None }`.
/// - `DoubleLtr`: pairs `(i, i + 1)` as `Spread { left: Some(i), right: Some(i + 1) }`.
///   Solo pages (cover offset, landscape wide pages where `w > h`, unpaired page before a wide
///   page, or trailing odd page) yield `Spread { left: Some(i), right: None }`.
/// - `DoubleRtl`: pairs `(i, i + 1)` in manga right-to-left order as
///   `Spread { left: Some(i + 1), right: Some(i) }`.
///   Landscape wide pages (`w > h`) occupy a full spread solo as `Spread { left: Some(i), right: None }`.
///   Non-wide solo pages (cover offset, page before a wide page, or trailing odd page) are placed
///   in the right-hand slot `Spread { left: None, right: Some(i) }`.
pub fn compute_spreads(
    dims: &[PageDim],
    mode: ReadingMode,
    offset_first_page: bool,
) -> Vec<Spread> {
    if dims.is_empty() {
        return Vec::new();
    }

    match mode {
        ReadingMode::Single | ReadingMode::LongStrip => (0..dims.len())
            .map(|i| Spread {
                left: Some(i),
                right: None,
            })
            .collect(),
        ReadingMode::DoubleLtr | ReadingMode::DoubleRtl => {
            let rtl = mode == ReadingMode::DoubleRtl;
            let mut spreads = Vec::with_capacity(dims.len().div_ceil(2) + 1);
            let mut i = 0;

            if offset_first_page {
                if dims[0].is_landscape() || !rtl {
                    spreads.push(Spread {
                        left: Some(0),
                        right: None,
                    });
                } else {
                    spreads.push(Spread {
                        left: None,
                        right: Some(0),
                    });
                }
                i = 1;
            }

            while i < dims.len() {
                // Landscape wide page always stands alone.
                if dims[i].is_landscape() {
                    spreads.push(Spread {
                        left: Some(i),
                        right: None,
                    });
                    i += 1;
                    continue;
                }

                // Pair with next page if available and not itself a landscape wide page.
                if i + 1 < dims.len() && !dims[i + 1].is_landscape() {
                    if rtl {
                        spreads.push(Spread {
                            left: Some(i + 1),
                            right: Some(i),
                        });
                    } else {
                        spreads.push(Spread {
                            left: Some(i),
                            right: Some(i + 1),
                        });
                    }
                    i += 2;
                } else {
                    if rtl {
                        spreads.push(Spread {
                            left: None,
                            right: Some(i),
                        });
                    } else {
                        spreads.push(Spread {
                            left: Some(i),
                            right: None,
                        });
                    }
                    i += 1;
                }
            }

            spreads
        }
    }
}

/// Finds the spread index containing `page`, if any.
pub fn spread_index_for_page(spreads: &[Spread], page: usize) -> Option<usize> {
    spreads.iter().position(|s| s.contains(page))
}
