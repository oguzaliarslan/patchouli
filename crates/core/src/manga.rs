use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::anime::{AgeRating, TitleLanguage, Titles, UNKNOWN_ID};
use crate::{FuzzyDate, ListStatus};

pub const UNKNOWN_CHAPTER_COUNT: i32 = -1;
pub const UNKNOWN_VOLUME_COUNT: i32 = -1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum MangaStatus {
    #[default]
    Unknown = 0,
    Finished = 1,
    Publishing = 2,
    NotYetPublished = 3,
    Hiatus = 4,
    Cancelled = 5,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum MangaType {
    #[default]
    Unknown = 0,
    Manga = 1,
    LightNovel = 2,
    OneShot = 3,
    Doujinshi = 4,
    Manhwa = 5,
    Manhua = 6,
    Oel = 7,
}

int_enum!(MangaStatus {
    Unknown,
    Finished,
    Publishing,
    NotYetPublished,
    Hiatus,
    Cancelled
});

int_enum!(MangaType {
    Unknown,
    Manga,
    LightNovel,
    OneShot,
    Doujinshi,
    Manhwa,
    Manhua,
    Oel
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manga {
    pub id: i32,
    pub titles: Titles,
    /// Total chapters (`-1` when unknown).
    pub chapters: i32,
    /// Total volumes (`-1` when unknown).
    pub volumes: i32,
    pub status: MangaStatus,
    pub r#type: MangaType,
    pub date_started: FuzzyDate,
    pub date_finished: FuzzyDate,
    pub score: f32,
    pub popularity_rank: i32,
    pub image_url: String,
    pub synopsis: String,
    pub genres: Vec<String>,
    pub tags: Vec<String>,
    pub authors: Vec<String>,
    pub age_rating: AgeRating,
    pub last_modified: i64,
}

impl Default for Manga {
    fn default() -> Self {
        Self {
            id: UNKNOWN_ID,
            titles: Titles::default(),
            chapters: UNKNOWN_CHAPTER_COUNT,
            volumes: UNKNOWN_VOLUME_COUNT,
            status: MangaStatus::default(),
            r#type: MangaType::default(),
            date_started: FuzzyDate::default(),
            date_finished: FuzzyDate::default(),
            score: 0.0,
            popularity_rank: 0,
            image_url: String::new(),
            synopsis: String::new(),
            genres: Vec::new(),
            tags: Vec::new(),
            authors: Vec::new(),
            age_rating: AgeRating::default(),
            last_modified: 0,
        }
    }
}

impl Manga {
    /// Preferred display title for `language`, falling back to romaji, english, or japanese.
    pub fn preferred_title(&self, language: TitleLanguage) -> &str {
        let candidates = match language {
            TitleLanguage::Romaji => [
                &self.titles.romaji,
                &self.titles.english,
                &self.titles.japanese,
            ],
            TitleLanguage::English => [
                &self.titles.english,
                &self.titles.romaji,
                &self.titles.japanese,
            ],
            TitleLanguage::Native => [
                &self.titles.japanese,
                &self.titles.romaji,
                &self.titles.english,
            ],
        };
        candidates
            .into_iter()
            .map(String::as_str)
            .find(|s| !s.is_empty())
            .unwrap_or("")
    }
}

bitflags! {
    /// Fields of a manga list entry that changed locally and must be sent to the service.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct MangaFields: u32 {
        const CHAPTER        = 1 << 0;
        const VOLUME         = 1 << 1;
        const SCORE          = 1 << 2;
        const STATUS         = 1 << 3;
        const REREADING      = 1 << 4;
        const REREAD_TIMES   = 1 << 5;
        const DATE_STARTED   = 1 << 6;
        const DATE_COMPLETED = 1 << 7;
        const NOTES          = 1 << 8;
        const PRIVATE        = 1 << 9;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaListEntry {
    pub id: i64,
    pub manga_id: i32,
    pub read_chapters: i32,
    pub read_volumes: i32,
    pub status: ListStatus,
    /// 0–100
    pub score: i32,
    pub rereading: bool,
    pub reread_times: i32,
    pub date_started: FuzzyDate,
    pub date_completed: FuzzyDate,
    pub notes: String,
    pub is_private: bool,
    pub last_updated: i64,
    pub pending_delete: bool,
}

/// A read manga chapter (`manga_history` table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaHistoryItem {
    /// Row id, assigned by the database.
    pub id: i64,
    pub manga_id: i32,
    pub chapter: i32,
    pub volume: i32,
    /// Seconds since the Unix epoch.
    pub time: i64,
}

/// A manga list entry change waiting to be sent to the sync service (`manga_queue` table).
///
/// There is at most one item per manga. Further changes are merged into `dirty`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaQueueItem {
    pub manga_id: i32,
    pub dirty: MangaFields,
    /// Seconds since the Unix epoch.
    pub time: i64,
    pub retry_count: i32,
    pub last_error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_discriminants_round_trip() {
        for (raw, status) in [
            (0, MangaStatus::Unknown),
            (1, MangaStatus::Finished),
            (2, MangaStatus::Publishing),
            (3, MangaStatus::NotYetPublished),
            (4, MangaStatus::Hiatus),
            (5, MangaStatus::Cancelled),
        ] {
            assert_eq!(status as i32, raw);
            assert_eq!(MangaStatus::from_i32(raw), Some(status));
        }
        assert_eq!(MangaStatus::from_i32(99), None);

        for (raw, kind) in [
            (0, MangaType::Unknown),
            (1, MangaType::Manga),
            (2, MangaType::LightNovel),
            (3, MangaType::OneShot),
            (4, MangaType::Doujinshi),
            (5, MangaType::Manhwa),
            (6, MangaType::Manhua),
            (7, MangaType::Oel),
        ] {
            assert_eq!(kind as i32, raw);
            assert_eq!(MangaType::from_i32(raw), Some(kind));
        }
        assert_eq!(MangaType::from_i32(-1), None);
    }

    #[test]
    fn default_manga_uses_unknown_counts() {
        let m = Manga::default();
        assert_eq!(m.id, 0);
        assert_eq!(m.chapters, UNKNOWN_CHAPTER_COUNT);
        assert_eq!(m.volumes, UNKNOWN_VOLUME_COUNT);
        assert_eq!(m.status, MangaStatus::Unknown);
        assert_eq!(m.r#type, MangaType::Unknown);
    }

    #[test]
    fn manga_fields_bits_are_distinct() {
        let all = [
            MangaFields::CHAPTER,
            MangaFields::VOLUME,
            MangaFields::SCORE,
            MangaFields::STATUS,
            MangaFields::REREADING,
            MangaFields::REREAD_TIMES,
            MangaFields::DATE_STARTED,
            MangaFields::DATE_COMPLETED,
            MangaFields::NOTES,
            MangaFields::PRIVATE,
        ];
        let mut combined = MangaFields::empty();
        for flag in all {
            assert!(!combined.intersects(flag));
            combined |= flag;
        }
        assert_eq!(combined, MangaFields::all());
    }

    #[test]
    fn preferred_title_falls_back() {
        let m = Manga {
            titles: Titles {
                romaji: "Berserk".into(),
                english: String::new(),
                japanese: "ベルセルク".into(),
                synonyms: vec![],
            },
            ..Manga::default()
        };
        assert_eq!(m.preferred_title(TitleLanguage::English), "Berserk");
        assert_eq!(m.preferred_title(TitleLanguage::Native), "ベルセルク");
    }
}
