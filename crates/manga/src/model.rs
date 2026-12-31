//! What the sources return, how they are searched, and how pages are shown.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// The manga websites the app reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    MangaDex,
    Atsumaru,
    MangaKatana,
}

impl SourceKind {
    pub const ALL: [Self; 3] = [Self::MangaDex, Self::Atsumaru, Self::MangaKatana];

    /// How the source is stored in the database.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MangaDex => "mangadex",
            Self::Atsumaru => "atsumaru",
            Self::MangaKatana => "mangakatana",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::MangaDex => "MangaDex",
            Self::Atsumaru => "Atsumaru",
            Self::MangaKatana => "MangaKatana",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for SourceKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| format!("unknown manga source: {s}"))
    }
}

// --- Searching ---------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Trending,
    Popular,
    Updated,
    Newest,
    Rating,
    Chapters,
    Title,
}

impl fmt::Display for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Trending => "Trending",
            Self::Popular => "Most popular",
            Self::Updated => "Latest update",
            Self::Newest => "Newest",
            Self::Rating => "Top rated",
            Self::Chapters => "Most chapters",
            Self::Title => "Title",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ongoing,
    Completed,
    Hiatus,
    Cancelled,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ongoing => "Ongoing",
            Self::Completed => "Completed",
            Self::Hiatus => "Hiatus",
            Self::Cancelled => "Cancelled",
        }
    }
}

/// Where a comic is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Manga,
    Manhwa,
    Manhua,
}

impl Origin {
    pub const ALL: [Self; 3] = [Self::Manga, Self::Manhwa, Self::Manhua];
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Manga => "Manga (Japan)",
            Self::Manhwa => "Manhwa (Korea)",
            Self::Manhua => "Manhua (China)",
        }
    }
}

/// A genre as `(name, the site's ID)`.
pub type Genre = (&'static str, &'static str);

/// The filters a site has.
#[derive(Debug, Clone, Copy)]
pub struct FilterOptions {
    /// The first one is the default.
    pub sorts: &'static [Sort],
    pub statuses: &'static [Status],
    pub genres: &'static [Genre],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filters {
    pub sort: Option<Sort>,
    pub status: Option<Status>,
    pub origin: Option<Origin>,
    /// By the site's ID: `true` must have the genre, `false` must not.
    pub genres: BTreeMap<&'static str, bool>,
}

impl Filters {
    /// The IDs of the genres to include (`true`) or exclude (`false`).
    pub fn genre_ids(&self, include: bool) -> Vec<&'static str> {
        self.genres
            .iter()
            .filter(|(_, wanted)| **wanted == include)
            .map(|(id, _)| *id)
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Query {
    /// A title to look for. Matches come best first, so `filters.sort` is
    /// only used without one.
    pub text: String,
    pub filters: Filters,
    /// Include adult series.
    pub adult: bool,
    /// Counted from 0.
    pub page: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    pub series: Vec<Series>,
    /// Whether there is another page.
    pub more: bool,
}

// --- Series, chapters and pages ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub source: SourceKind,
    pub id: String,
    pub title: String,
    /// Empty when there is none.
    pub cover_url: String,
}

/// A series' IDs on the list services, where the site knows them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackerIds {
    pub anilist: Option<i32>,
    pub mal: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    pub number: Option<f32>,
    pub volume: Option<i32>,
    pub scanlator: String,
    /// 0 when unknown.
    pub page_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    /// Width and height, where the site tells.
    pub size: Option<(u32, u32)>,
}

// --- Reader preferences --------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

impl FromStr for ReadingMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [
            Self::Single,
            Self::DoubleRtl,
            Self::DoubleLtr,
            Self::LongStrip,
        ]
        .into_iter()
        .find(|m| m.as_str() == s)
        .ok_or_else(|| format!("unknown reading mode: {s}"))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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

impl FromStr for FitMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [Self::Width, Self::Height, Self::Both, Self::Original]
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| format!("unknown fit mode: {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_names_parse_back() {
        for kind in SourceKind::ALL {
            assert_eq!(kind.as_str().parse(), Ok(kind));
        }
        for mode in ["single", "double_rtl", "double_ltr", "long_strip"] {
            assert_eq!(mode.parse::<ReadingMode>().unwrap().as_str(), mode);
        }
        for fit in ["width", "height", "both", "original"] {
            assert_eq!(fit.parse::<FitMode>().unwrap().as_str(), fit);
        }
        assert!("mangafire".parse::<SourceKind>().is_err());
    }

    #[test]
    fn splits_included_and_excluded_genres() {
        let filters = Filters {
            genres: [("a", true), ("b", false), ("c", true)].into(),
            ..Filters::default()
        };
        assert_eq!(filters.genre_ids(true), ["a", "c"]);
        assert_eq!(filters.genre_ids(false), ["b"]);
    }
}
