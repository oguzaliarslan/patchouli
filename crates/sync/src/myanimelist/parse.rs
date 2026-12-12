use patchouli_core::anime::{AgeRating, Status, Titles, Type};
use patchouli_core::manga::{UNKNOWN_CHAPTER_COUNT, UNKNOWN_VOLUME_COUNT};
use patchouli_core::{
    Anime, FuzzyDate, ListEntry, ListStatus, Manga, MangaListEntry, MangaStatus, MangaType,
};
use serde_json::Value;

fn int32(value: &Value) -> i32 {
    value.as_i64().unwrap_or_default() as i32
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// `YYYY-MM-DD`, `YYYY-MM` or `YYYY`.
fn fuzzy_date(value: &Value) -> FuzzyDate {
    let text = value.as_str().unwrap_or_default();
    match text.len() {
        4 => FuzzyDate::parse(&format!("{text}-00-00")),
        7 => FuzzyDate::parse(&format!("{text}-00")),
        _ => FuzzyDate::parse(text),
    }
}

fn age_rating(value: &str) -> AgeRating {
    match value.to_ascii_lowercase().as_str() {
        "g" => AgeRating::G,
        "pg" => AgeRating::Pg,
        "pg_13" => AgeRating::Pg13,
        "r" | "r+" => AgeRating::R17,
        "rx" => AgeRating::R18,
        _ => AgeRating::Unknown,
    }
}

fn status(value: &str) -> Status {
    match value {
        "currently_airing" => Status::Airing,
        "finished_airing" => Status::FinishedAiring,
        "not_yet_aired" => Status::NotYetAired,
        _ => Status::Unknown,
    }
}

fn media_type(value: &str) -> Type {
    match value.to_ascii_lowercase().as_str() {
        "tv" => Type::Tv,
        "ova" => Type::Ova,
        "movie" => Type::Movie,
        "special" | "tv_special" | "cm" | "pv" => Type::Special,
        "ona" => Type::Ona,
        "music" => Type::Music,
        _ => Type::Unknown,
    }
}

fn list_status(value: &str) -> ListStatus {
    match value {
        "watching" => ListStatus::Watching,
        "completed" => ListStatus::Completed,
        "on_hold" => ListStatus::OnHold,
        "dropped" => ListStatus::Dropped,
        "plan_to_watch" => ListStatus::PlanToWatch,
        _ => ListStatus::NotInList,
    }
}

fn manga_status(value: &str) -> MangaStatus {
    match value {
        "finished" => MangaStatus::Finished,
        "currently_publishing" => MangaStatus::Publishing,
        "not_yet_published" => MangaStatus::NotYetPublished,
        "on_hiatus" => MangaStatus::Hiatus,
        "discontinued" => MangaStatus::Cancelled,
        _ => MangaStatus::Unknown,
    }
}

fn manga_type(value: &str) -> MangaType {
    match value.to_ascii_lowercase().as_str() {
        "manga" => MangaType::Manga,
        "light_novel" | "novel" => MangaType::LightNovel,
        "one_shot" => MangaType::OneShot,
        "doujinshi" => MangaType::Doujinshi,
        "manhwa" => MangaType::Manhwa,
        "manhua" => MangaType::Manhua,
        "oel" => MangaType::Oel,
        _ => MangaType::Unknown,
    }
}

fn manga_list_status(value: &str) -> ListStatus {
    match value {
        "reading" => ListStatus::Watching,
        "completed" => ListStatus::Completed,
        "on_hold" => ListStatus::OnHold,
        "dropped" => ListStatus::Dropped,
        "plan_to_read" => ListStatus::PlanToWatch,
        _ => ListStatus::NotInList,
    }
}

fn optional_positive_count(value: &Value, unknown: i32) -> i32 {
    value
        .as_i64()
        .map(|v| v as i32)
        .filter(|&v| v > 0)
        .unwrap_or(unknown)
}

/// ISO 8601 date-time (e.g. `2024-11-15T12:34:56+00:00`) to Unix seconds.
fn timestamp(value: &str) -> i64 {
    fn number(s: &str, range: std::ops::Range<usize>) -> Option<i64> {
        s.get(range)?.parse().ok()
    }
    (|| {
        let (y, m, d) = (
            number(value, 0..4)?,
            number(value, 5..7)?,
            number(value, 8..10)?,
        );
        let (h, min, s) = (
            number(value, 11..13)?,
            number(value, 14..16)?,
            number(value, 17..19)?,
        );
        // Offset: `Z`, `+HH:MM` or `-HH:MM` after the seconds (and any fraction).
        let rest = &value[19..];
        let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
        let offset = match rest.chars().next() {
            Some(sign @ ('+' | '-')) => {
                let minutes = number(rest, 1..3)? * 60 + number(rest, 4..6)?;
                if sign == '+' { minutes } else { -minutes }
            }
            _ => 0,
        };
        Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 + s - offset * 60)
    })()
    .unwrap_or_default()
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Japan has no daylight saving time.
const JST_OFFSET: i64 = 9 * 3600;
const DAY: i64 = 86_400;
const WEEK: i64 = 7 * DAY;

/// The next airing after `now` from the weekly `broadcast` slot (Japan time),
/// and that episode's number, counted in weeks from the start date (0 if the
/// start date isn't exact). `None` without a slot, or once the last episode
/// has aired.
fn next_broadcast(json: &Value, start: FuzzyDate, status: Status, now: i64) -> Option<(i64, i32)> {
    if !matches!(status, Status::Airing | Status::NotYetAired) {
        return None;
    }
    let broadcast = &json["broadcast"];
    // Monday is 0.
    let weekday: i64 = match broadcast["day_of_the_week"].as_str()? {
        "monday" => 0,
        "tuesday" => 1,
        "wednesday" => 2,
        "thursday" => 3,
        "friday" => 4,
        "saturday" => 5,
        "sunday" => 6,
        _ => return None,
    };
    let time = broadcast["start_time"].as_str().unwrap_or("00:00");
    let (h, m) = time.split_once(':')?;
    let seconds = h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60;
    // The first slot on or after `day` (days since 1970-01-01, a Thursday).
    let slot = |day: i64| {
        let day = day + (weekday - (day + 3).rem_euclid(7)).rem_euclid(7);
        day * DAY + seconds - JST_OFFSET
    };
    let mut next = slot((now + JST_OFFSET).div_euclid(DAY));
    if next <= now {
        next += WEEK;
    }
    let first = (start.year > 0 && start.month > 0 && start.day > 0).then(|| {
        slot(days_from_civil(
            i64::from(start.year),
            i64::from(start.month),
            i64::from(start.day),
        ))
    });
    let episode = match first {
        Some(first) if first > now => return (status == Status::NotYetAired).then_some((first, 1)),
        Some(first) => ((next - first) / WEEK + 1) as i32,
        None if status == Status::NotYetAired => return None,
        None => 0,
    };
    let total = int32(&json["num_episodes"]);
    if total > 0 && episode > total {
        return None;
    }
    Some((next, episode))
}

/// Parses an anime `node`. `None` if it has no ID.
pub fn parse_anime(json: &Value) -> Option<Anime> {
    parse_anime_at(json, crate::now())
}

/// [`parse_anime`], working out the next airing from `now`.
fn parse_anime_at(json: &Value, now: i64) -> Option<Anime> {
    let id = int32(&json["id"]);
    if id == 0 {
        return None;
    }
    let alternative = &json["alternative_titles"];
    let names = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["name"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let status = status(json["status"].as_str().unwrap_or_default());
    let date_started = fuzzy_date(&json["start_date"]);
    let (next_episode_time, next_episode) =
        next_broadcast(json, date_started, status, now).unwrap_or_default();
    Some(Anime {
        id,
        last_modified: now,
        episode_count: int32(&json["num_episodes"]),
        // Seconds to minutes.
        episode_length: int32(&json["average_episode_duration"]) / 60,
        age_rating: age_rating(json["rating"].as_str().unwrap_or_default()),
        status,
        r#type: media_type(json["media_type"].as_str().unwrap_or_default()),
        date_started,
        date_finished: fuzzy_date(&json["end_date"]),
        score: json["mean"].as_f64().unwrap_or_default() as f32,
        popularity_rank: int32(&json["popularity"]),
        image_url: string(&json["main_picture"]["large"]),
        synopsis: string(&json["synopsis"]),
        titles: Titles {
            romaji: string(&json["title"]),
            english: string(&alternative["en"]),
            japanese: string(&alternative["ja"]),
            synonyms: alternative["synonyms"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        },
        genres: names(&json["genres"]),
        studios: names(&json["studios"]),
        last_aired_episode: (next_episode - 1).max(0),
        next_episode_time,
        ..Anime::default()
    })
}

/// Parses a `list_status` object. MyAnimeList entries have no ID of their own.
pub fn parse_list_entry(json: &Value, anime_id: i32) -> Option<ListEntry> {
    if anime_id == 0 || !json.is_object() {
        return None;
    }
    Some(ListEntry {
        id: 0,
        anime_id,
        watched_episodes: int32(&json["num_episodes_watched"]),
        // 0–10 to 0–100.
        score: int32(&json["score"]) * (patchouli_core::list::SCORE_MAX / 10),
        status: list_status(json["status"].as_str().unwrap_or_default()),
        is_private: false,
        rewatched_times: int32(&json["num_times_rewatched"]),
        rewatching: json["is_rewatching"].as_bool().unwrap_or_default(),
        rewatching_ep: 0,
        date_started: fuzzy_date(&json["start_date"]),
        date_completed: fuzzy_date(&json["finish_date"]),
        last_updated: timestamp(json["updated_at"].as_str().unwrap_or_default()),
        notes: string(&json["comments"]),
        pending_delete: false,
    })
}

/// Parses a manga `node`. `None` if it has no ID.
pub fn parse_manga(json: &Value) -> Option<Manga> {
    let id = int32(&json["id"]);
    if id == 0 {
        return None;
    }
    let alternative = &json["alternative_titles"];
    let genres = json["genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["name"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let mut authors = Vec::new();
    for entry in json["authors"].as_array().into_iter().flatten() {
        let first = entry["node"]["first_name"]
            .as_str()
            .unwrap_or_default()
            .trim();
        let last = entry["node"]["last_name"]
            .as_str()
            .unwrap_or_default()
            .trim();
        let full = match (first.is_empty(), last.is_empty()) {
            (false, false) => format!("{first} {last}"),
            (false, true) => first.to_owned(),
            (true, false) => last.to_owned(),
            (true, true) => continue,
        };
        if !authors.contains(&full) {
            authors.push(full);
        }
    }
    let age_rating = match json["nsfw"].as_str().unwrap_or_default() {
        "black" => AgeRating::R18,
        _ => AgeRating::Unknown,
    };
    Some(Manga {
        id,
        titles: Titles {
            romaji: string(&json["title"]),
            english: string(&alternative["en"]),
            japanese: string(&alternative["ja"]),
            synonyms: alternative["synonyms"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        },
        chapters: optional_positive_count(&json["num_chapters"], UNKNOWN_CHAPTER_COUNT),
        volumes: optional_positive_count(&json["num_volumes"], UNKNOWN_VOLUME_COUNT),
        status: manga_status(json["status"].as_str().unwrap_or_default()),
        r#type: manga_type(json["media_type"].as_str().unwrap_or_default()),
        date_started: fuzzy_date(&json["start_date"]),
        date_finished: fuzzy_date(&json["end_date"]),
        score: json["mean"].as_f64().unwrap_or_default() as f32,
        popularity_rank: int32(&json["popularity"]),
        image_url: string(&json["main_picture"]["large"]),
        synopsis: string(&json["synopsis"]),
        genres,
        tags: Vec::new(),
        authors,
        age_rating,
        last_modified: crate::now(),
    })
}

/// Parses a manga `list_status` object. MyAnimeList entries have no ID of their own.
pub fn parse_manga_list_entry(json: &Value, manga_id: i32) -> Option<MangaListEntry> {
    if manga_id == 0 || !json.is_object() {
        return None;
    }
    Some(MangaListEntry {
        id: 0,
        manga_id,
        read_chapters: int32(&json["num_chapters_read"]),
        read_volumes: int32(&json["num_volumes_read"]),
        status: manga_list_status(json["status"].as_str().unwrap_or_default()),
        score: int32(&json["score"]) * (patchouli_core::list::SCORE_MAX / 10),
        rereading: json["is_rereading"].as_bool().unwrap_or_default(),
        reread_times: int32(&json["num_times_reread"]),
        date_started: fuzzy_date(&json["start_date"]),
        date_completed: fuzzy_date(&json["finish_date"]),
        notes: string(&json["comments"]),
        is_private: false,
        last_updated: timestamp(json["updated_at"].as_str().unwrap_or_default()),
        pending_delete: false,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_anime() {
        let json = json!({
            "id": 21,
            "title": "One Piece",
            "main_picture": { "medium": "m.jpg", "large": "l.jpg" },
            "alternative_titles": { "synonyms": ["OP"], "en": "One Piece", "ja": "ONE PIECE" },
            "start_date": "1999-10",
            "end_date": "",
            "synopsis": "Pirates.",
            "mean": 8.72,
            "popularity": 20,
            "num_episodes": 0,
            "media_type": "tv",
            "status": "currently_airing",
            "genres": [{ "id": 1, "name": "Action" }],
            "average_episode_duration": 1440,
            "rating": "pg_13",
            "studios": [{ "id": 18, "name": "Toei Animation" }]
        });
        let anime = parse_anime(&json).unwrap();
        assert_eq!(anime.titles.romaji, "One Piece");
        assert_eq!(anime.titles.japanese, "ONE PIECE");
        assert_eq!(anime.titles.synonyms, ["OP"]);
        assert_eq!(anime.date_started, FuzzyDate::new(1999, 10, 0));
        assert!(anime.date_finished.is_empty());
        assert_eq!(anime.episode_length, 24);
        assert_eq!(anime.age_rating, AgeRating::Pg13);
        assert_eq!(anime.status, Status::Airing);
        assert_eq!(anime.genres, ["Action"]);
        assert_eq!(anime.studios, ["Toei Animation"]);
        assert_eq!(anime.image_url, "l.jpg");
    }

    #[test]
    fn works_out_next_broadcast() {
        // Saturday 2024-11-16 00:00 UTC is 09:00 in Japan.
        let now = timestamp("2024-11-16T00:00:00Z");
        let mut json = json!({
            "id": 52991,
            "status": "currently_airing",
            "start_date": "2024-10-05",
            "num_episodes": 12,
            "broadcast": { "day_of_the_week": "saturday", "start_time": "23:00" }
        });
        let anime = parse_anime_at(&json, now).unwrap();
        // Saturday 23:00 in Japan, the seventh Saturday from Oct 5.
        assert_eq!(
            anime.next_episode_time,
            timestamp("2024-11-16T23:00:00+09:00")
        );
        assert_eq!(anime.last_aired_episode, 6);

        // Just after the slot, the next one is a week later.
        let later = timestamp("2024-11-16T23:01:00+09:00");
        let anime = parse_anime_at(&json, later).unwrap();
        assert_eq!(
            anime.next_episode_time,
            timestamp("2024-11-23T23:00:00+09:00")
        );
        assert_eq!(anime.last_aired_episode, 7);

        // Past the last episode.
        json["num_episodes"] = 6.into();
        assert_eq!(parse_anime_at(&json, now).unwrap().next_episode_time, 0);

        // Not yet aired: the first slot is episode 1.
        json["status"] = "not_yet_aired".into();
        json["start_date"] = "2025-01-04".into();
        let anime = parse_anime_at(&json, now).unwrap();
        assert_eq!(
            anime.next_episode_time,
            timestamp("2025-01-04T23:00:00+09:00")
        );
        assert_eq!(anime.last_aired_episode, 0);

        // Finished, or no slot.
        json["status"] = "finished_airing".into();
        assert_eq!(parse_anime_at(&json, now).unwrap().next_episode_time, 0);
        json["status"] = "currently_airing".into();
        json["broadcast"] = Value::Null;
        assert_eq!(parse_anime_at(&json, now).unwrap().next_episode_time, 0);
    }

    #[test]
    fn parses_list_status() {
        let json = json!({
            "status": "completed",
            "score": 8,
            "num_episodes_watched": 12,
            "is_rewatching": false,
            "updated_at": "2024-11-15T12:00:00+09:00",
            "start_date": "2024",
            "finish_date": "2024-03-31",
            "num_times_rewatched": 1,
            "comments": "good"
        });
        let entry = parse_list_entry(&json, 21).unwrap();
        assert_eq!(entry.anime_id, 21);
        assert_eq!(entry.status, ListStatus::Completed);
        assert_eq!(entry.score, 80);
        assert_eq!(entry.watched_episodes, 12);
        assert_eq!(entry.date_started, FuzzyDate::new(2024, 0, 0));
        assert_eq!(entry.date_completed, FuzzyDate::new(2024, 3, 31));
        assert_eq!(entry.notes, "good");
        // 2024-11-15T03:00:00Z
        assert_eq!(entry.last_updated, 1_731_639_600);
    }

    #[test]
    fn timestamps() {
        assert_eq!(timestamp("1970-01-01T00:00:00Z"), 0);
        assert_eq!(timestamp("2024-11-15T03:00:00.123Z"), 1_731_639_600);
        assert_eq!(timestamp("2024-11-15T00:00:00-03:00"), 1_731_639_600);
        assert_eq!(timestamp("garbage"), 0);
    }

    #[test]
    fn parses_manga_and_list_status() {
        let json = json!({
            "id": 1,
            "title": "Monster",
            "main_picture": { "medium": "m.jpg", "large": "l.jpg" },
            "alternative_titles": { "synonyms": ["MONSTER"], "en": "Monster", "ja": "モンスター" },
            "start_date": "1994-12-05",
            "end_date": "2001-12-20",
            "synopsis": "Dr. Tenma.",
            "mean": 9.15,
            "popularity": 28,
            "num_chapters": 162,
            "num_volumes": 18,
            "media_type": "manga",
            "status": "finished",
            "nsfw": "white",
            "genres": [{ "id": 8, "name": "Drama" }, { "id": 7, "name": "Mystery" }],
            "authors": [
                { "node": { "id": 1867, "first_name": "Naoki", "last_name": "Urasawa" }, "role": "Story & Art" }
            ]
        });
        let manga = parse_manga(&json).unwrap();
        assert_eq!(manga.id, 1);
        assert_eq!(manga.titles.romaji, "Monster");
        assert_eq!(manga.titles.japanese, "モンスター");
        assert_eq!(manga.chapters, 162);
        assert_eq!(manga.volumes, 18);
        assert_eq!(manga.status, MangaStatus::Finished);
        assert_eq!(manga.r#type, MangaType::Manga);
        assert_eq!(manga.authors, ["Naoki Urasawa"]);
        assert_eq!(manga.genres, ["Drama", "Mystery"]);
        assert!((manga.score - 9.15).abs() < 1e-5);

        let ongoing = parse_manga(&json!({
            "id": 2,
            "title": "Berserk",
            "num_chapters": 0,
            "num_volumes": 0,
            "media_type": "manga",
            "status": "currently_publishing",
            "nsfw": "black"
        }))
        .unwrap();
        assert_eq!(ongoing.chapters, UNKNOWN_CHAPTER_COUNT);
        assert_eq!(ongoing.volumes, UNKNOWN_VOLUME_COUNT);
        assert_eq!(ongoing.status, MangaStatus::Publishing);
        assert_eq!(ongoing.age_rating, AgeRating::R18);

        let entry_json = json!({
            "status": "reading",
            "score": 9,
            "num_chapters_read": 50,
            "num_volumes_read": 6,
            "is_rereading": true,
            "num_times_reread": 1,
            "start_date": "2024-02-01",
            "finish_date": "",
            "updated_at": "2024-11-15T03:00:00Z",
            "comments": "thrilling"
        });
        let entry = parse_manga_list_entry(&entry_json, 1).unwrap();
        assert_eq!(entry.manga_id, 1);
        assert_eq!(entry.status, ListStatus::Watching);
        assert_eq!(entry.score, 90);
        assert_eq!(entry.read_chapters, 50);
        assert_eq!(entry.read_volumes, 6);
        assert!(entry.rereading);
        assert_eq!(entry.reread_times, 1);
        assert_eq!(entry.notes, "thrilling");
        assert_eq!(entry.last_updated, 1_731_639_600);
    }
}
