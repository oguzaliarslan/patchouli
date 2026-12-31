use serde::{Deserialize, Serialize};

use crate::FuzzyDate;
use crate::anime::{AgeRating, Titles, UNKNOWN_ID};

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
}
