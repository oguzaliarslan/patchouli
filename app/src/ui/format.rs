//! Labels, dates, scores and the list-entry rules shared by the pages.

use std::collections::HashMap;

use patchouli_core::anime::{AgeRating, Anime, Status as AiringStatus, Type as AnimeType};
use patchouli_core::date::FuzzyDate;
use patchouli_core::list::{ListEntry, ListStatus};
use patchouli_core::service::ServiceId;
use patchouli_settings::Settings;

use crate::manga::LibraryChapter;
use crate::sync::ListItem;

pub const LIST_STATUSES: [ListStatus; 5] = [
    ListStatus::Watching,
    ListStatus::Completed,
    ListStatus::OnHold,
    ListStatus::Dropped,
    ListStatus::PlanToWatch,
];

pub fn status_label(status: ListStatus) -> &'static str {
    match status {
        ListStatus::NotInList => "Not in list",
        ListStatus::Watching => "Watching",
        ListStatus::Completed => "Completed",
        ListStatus::OnHold => "On hold",
        ListStatus::Dropped => "Dropped",
        ListStatus::PlanToWatch => "Plan to watch",
    }
}

pub fn type_label(kind: AnimeType) -> &'static str {
    match kind {
        AnimeType::Unknown => "Unknown",
        AnimeType::Tv => "TV",
        AnimeType::Ova => "OVA",
        AnimeType::Movie => "Movie",
        AnimeType::Special => "Special",
        AnimeType::Ona => "ONA",
        AnimeType::Music => "Music",
    }
}

pub fn airing_label(status: AiringStatus) -> &'static str {
    match status {
        AiringStatus::Unknown => "Unknown",
        AiringStatus::FinishedAiring => "Finished airing",
        AiringStatus::Airing => "Airing",
        AiringStatus::NotYetAired => "Not yet aired",
    }
}

/// The list tab an entry belongs in. A rewatch in progress counts as
/// watching: MyAnimeList keeps it as Completed with `is_rewatching` set.
pub fn list_status(entry: &ListEntry) -> ListStatus {
    if entry.rewatching && entry.status == ListStatus::Completed {
        ListStatus::Watching
    } else {
        entry.status
    }
}

pub fn in_list(entry: Option<&ListEntry>) -> bool {
    entry.is_some_and(|e| e.status != ListStatus::NotInList && !e.pending_delete)
}

pub const SEASON_NAMES: [&str; 4] = ["winter", "spring", "summer", "fall"];

pub fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A custom title, then the chosen language, then romaji.
pub fn preferred_title(
    anime: Option<&Anime>,
    settings: &Settings,
    display_title: Option<&str>,
    fallback_id: i32,
) -> String {
    if let Some(title) = display_title.filter(|t| !t.is_empty()) {
        return title.to_owned();
    }
    let Some(anime) = anime else {
        return if fallback_id != 0 {
            format!("#{fallback_id}")
        } else {
            "Unknown".into()
        };
    };
    anime_title(anime, settings)
}

pub fn anime_title(anime: &Anime, settings: &Settings) -> String {
    use patchouli_core::anime::TitleLanguage;
    let t = &anime.titles;
    match settings.app_title_language {
        TitleLanguage::English if !t.english.is_empty() => return t.english.clone(),
        TitleLanguage::Native if !t.japanese.is_empty() => return t.japanese.clone(),
        _ => {}
    }
    if !t.romaji.is_empty() {
        t.romaji.clone()
    } else if !t.english.is_empty() {
        t.english.clone()
    } else {
        format!("#{}", anime.id)
    }
}

pub fn item_title(item: &ListItem, settings: &Settings) -> String {
    preferred_title(
        item.anime.as_ref(),
        settings,
        item.display_title.as_deref(),
        item.entry.anime_id,
    )
}

/// Adult content.
pub fn is_nsfw(anime: Option<&Anime>) -> bool {
    let Some(anime) = anime else { return false };
    anime.age_rating == AgeRating::R18
        || (anime.age_rating == AgeRating::Unknown && anime.genres.iter().any(|g| g == "Hentai"))
}

/// `Vol. 2 Ch. 12 · Title`. Sites often repeat the number in the title.
pub fn chapter_label(chapter: &LibraryChapter) -> String {
    let mut title = chapter.title.trim();
    let mut parts = Vec::new();
    if let Some(volume) = chapter.volume_num {
        parts.push(format!("Vol. {volume}"));
    }
    if let Some(number) = chapter.chapter_num {
        parts.push(format!("Ch. {number}"));
        if let Some(rest) = title.strip_prefix(&format!("Chapter {number}"))
            && !rest.starts_with(|c: char| c == '.' || c.is_ascii_digit())
        {
            title = rest.trim_start_matches([':', '-', ' ']);
        }
    }
    match (parts.is_empty(), title.is_empty()) {
        (true, true) => "Chapter".into(),
        (true, false) => title.into(),
        (false, true) => parts.join(" "),
        (false, false) => format!("{} · {title}", parts.join(" ")),
    }
}

// --- Dates -----------------------------------------------------------------

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub fn month_name(month: u32) -> &'static str {
    MONTHS[(month.clamp(1, 12) - 1) as usize]
}

pub fn today() -> FuzzyDate {
    use chrono::Datelike;
    let now = chrono::Local::now();
    FuzzyDate {
        year: now.year() as u16,
        month: now.month() as u8,
        day: now.day() as u8,
    }
}

/// `2024-04-07` → "Apr 7, 2024"; partial dates show what's known.
pub fn format_date(date: &FuzzyDate) -> String {
    if date.year == 0 {
        return "—".into();
    }
    if date.month == 0 {
        return date.year.to_string();
    }
    let month = month_name(u32::from(date.month));
    if date.day == 0 {
        return format!("{month} {}", date.year);
    }
    format!("{month} {}, {}", date.day, date.year)
}

/// How a date is edited: `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
pub fn date_input_text(date: &FuzzyDate) -> String {
    if date.year == 0 {
        String::new()
    } else if date.month == 0 {
        date.year.to_string()
    } else if date.day == 0 {
        format!("{}-{:02}", date.year, date.month)
    } else {
        format!("{}-{:02}-{:02}", date.year, date.month, date.day)
    }
}

/// Parses what [`date_input_text`] produces. Empty is the empty date.
pub fn parse_date_input(text: &str) -> Option<FuzzyDate> {
    let text = text.trim();
    if text.is_empty() {
        return Some(FuzzyDate::default());
    }
    let mut parts = text.split('-');
    let year = parts.next()?;
    if year.len() != 4 || !year.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number = |p: Option<&str>| -> Option<u8> {
        match p {
            None => Some(0),
            Some(p) if (1..=2).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()) => {
                p.parse().ok()
            }
            Some(_) => None,
        }
    };
    let month = number(parts.next())?;
    let day = number(parts.next())?;
    if parts.next().is_some() || month > 12 || day > 31 || (month == 0 && day != 0) {
        return None;
    }
    Some(FuzzyDate {
        year: year.parse().ok()?,
        month,
        day,
    })
}

/// The season a start date falls in; December belongs to the next year's winter.
pub fn season_of(date: &FuzzyDate) -> Option<(&'static str, u16)> {
    if date.year == 0 || date.month == 0 {
        return None;
    }
    let index = usize::from(date.month % 12) / 3;
    let year = if date.month == 12 {
        date.year + 1
    } else {
        date.year
    };
    Some((SEASON_NAMES[index], year))
}

pub fn format_season(date: &FuzzyDate) -> String {
    season_of(date).map_or_else(
        || "—".into(),
        |(name, year)| format!("{} {year}", capitalize(name)),
    )
}

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn local(seconds: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp(seconds, 0).map(|d| d.with_timezone(&chrono::Local))
}

/// "Nov 22, 2026, 9:30 PM".
pub fn format_time(seconds: i64) -> String {
    if seconds == 0 {
        return "—".into();
    }
    local(seconds).map_or_else(
        || "—".into(),
        |d| d.format("%b %-d, %Y, %-I:%M %p").to_string(),
    )
}

pub fn format_day(seconds: i64) -> String {
    local(seconds).map_or_else(|| "—".into(), |d| d.format("%b %-d, %Y").to_string())
}

pub fn format_clock(seconds: i64) -> String {
    local(seconds).map_or_else(String::new, |d| d.format("%-I:%M %p").to_string())
}

pub fn relative_time(seconds: i64) -> String {
    if seconds == 0 {
        return "—".into();
    }
    let minutes = ((now_secs() - seconds) as f64 / 60.0).round() as i64;
    if minutes < 1 {
        return "just now".into();
    }
    if minutes < 60 {
        return format!("{minutes} min ago");
    }
    let hours = (minutes as f64 / 60.0).round() as i64;
    if hours < 24 {
        return format!("{hours} h ago");
    }
    let days = (hours as f64 / 24.0).round() as i64;
    if days < 30 {
        return format!("{days} d ago");
    }
    format_day(seconds)
}

pub fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

// --- Scores ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreOption {
    pub value: i32,
    pub label: String,
}

impl std::fmt::Display for ScoreOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// Choices for a score on a 0–100 scale, in the account's format.
pub fn score_options(format: Option<&str>) -> Vec<ScoreOption> {
    let option = |value: i32, label: String| ScoreOption { value, label };
    let dash = || "—".to_string();
    match format {
        Some("POINT_100") => std::iter::once(0)
            .chain((10..=100).step_by(5))
            .map(|v| option(v, if v == 0 { dash() } else { v.to_string() }))
            .collect(),
        Some("POINT_10_DECIMAL") => std::iter::once(0)
            .chain((10..=100).step_by(5))
            .map(|v| {
                let label = match v {
                    0 => dash(),
                    100 => "10".into(),
                    v => format!("{:.1}", f64::from(v) / 10.0),
                };
                option(v, label)
            })
            .collect(),
        Some("POINT_5") => [0, 10, 30, 50, 70, 90]
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let label = if v == 0 {
                    dash()
                } else {
                    format!("{}{}", "★".repeat(i), "☆".repeat(5 - i))
                };
                option(v, label)
            })
            .collect(),
        Some("POINT_3") => vec![
            option(0, dash()),
            option(35, ":(".into()),
            option(60, ":|".into()),
            option(85, ":)".into()),
        ],
        _ => (0..=100)
            .step_by(10)
            .map(|v| option(v, if v == 0 { dash() } else { (v / 10).to_string() }))
            .collect(),
    }
}

pub fn format_score(value: i32, format: Option<&str>) -> String {
    if value == 0 {
        return "—".into();
    }
    match format {
        Some("POINT_100") => value.to_string(),
        Some("POINT_10_DECIMAL") => format!("{:.1}", f64::from(value) / 10.0),
        Some("POINT_5") => {
            let stars = match value {
                ..30 => 1,
                30..50 => 2,
                50..70 => 3,
                70..90 => 4,
                _ => 5,
            };
            format!("{}{}", "★".repeat(stars), "☆".repeat(5 - stars))
        }
        Some("POINT_3") => match value {
            ..36 => ":(",
            36..61 => ":|",
            _ => ":)",
        }
        .into(),
        _ => ((value + 5) / 10).clamp(1, 10).to_string(),
    }
}

/// The closest choice to `value`, so odd scores still select something.
pub fn nearest_option(options: &[ScoreOption], value: i32) -> Option<ScoreOption> {
    options
        .iter()
        .min_by_key(|o| ((o.value - value).abs(), std::cmp::Reverse(o.value)))
        .cloned()
}

// --- Text ------------------------------------------------------------------

/// AniList descriptions contain HTML; keep the text with line breaks.
pub fn plain_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = &rest[start..];
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        if tag.starts_with("br") || tag == "/p" {
            out.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    out.push_str(rest);
    let decoded = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…");
    let mut text = decoded.replace("\r\n", "\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_owned()
}

pub fn progress_ratio(item: &ListItem) -> f32 {
    let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
    if total <= 0 {
        return if item.entry.watched_episodes > 0 {
            0.8
        } else {
            0.0
        };
    }
    (item.entry.watched_episodes as f32 / total as f32).min(1.0)
}

pub fn episodes_text(watched: i32, total: i32) -> String {
    if total > 0 {
        format!("{watched}/{total}")
    } else {
        format!("{watched}/?")
    }
}

// --- Entries ---------------------------------------------------------------

/// A new list entry for an anime that isn't in the list.
pub fn new_entry(anime_id: i32, status: ListStatus) -> ListEntry {
    ListEntry {
        anime_id,
        status,
        ..ListEntry::default()
    }
}

/// Sets the episode and fills in the start date, completion, status and
/// rewatch count that go with it.
pub fn with_episode_watched(
    anime: Option<&Anime>,
    entry: Option<&ListEntry>,
    anime_id: i32,
    episode: i32,
) -> ListEntry {
    let mut updated = match entry {
        Some(e) if in_list(Some(e)) => e.clone(),
        _ => new_entry(anime_id, ListStatus::Watching),
    };
    let total = anime.map_or(0, |a| a.episode_count);
    let is_final = total > 0 && episode == total;
    updated.watched_episodes = episode;
    if episode == 1 && updated.date_started.is_empty() {
        updated.date_started = today();
    }
    if is_final && updated.date_completed.is_empty() {
        updated.date_completed = today();
    }
    if updated.rewatching && is_final {
        updated.rewatching = false;
        updated.rewatched_times += 1;
    }
    if is_final {
        updated.status = ListStatus::Completed;
    } else if !updated.rewatching {
        updated.status = ListStatus::Watching;
    }
    updated
}

/// Changing the status to Completed also completes the episodes and date.
pub fn with_status(entry: &ListEntry, status: ListStatus, total: i32) -> ListEntry {
    let mut updated = entry.clone();
    updated.status = status;
    if status == ListStatus::Completed {
        if total > 0 {
            updated.watched_episodes = total;
        }
        if updated.date_completed.is_empty() {
            updated.date_completed = today();
        }
        updated.rewatching = false;
    }
    updated
}

/// The next unwatched episode, or episode 1 once completed.
pub fn next_episode(anime: Option<&Anime>, entry: Option<&ListEntry>) -> i32 {
    let next = entry.map_or(0, |e| e.watched_episodes) + 1;
    let total = anime.map_or(0, |a| a.episode_count);
    if total > 0 && next > total { 1 } else { next }
}

pub fn page_url(service: ServiceId, id: i32) -> Option<String> {
    match service {
        ServiceId::AniList => Some(format!("https://anilist.co/anime/{id}")),
        ServiceId::MyAnimeList => Some(format!("https://myanimelist.net/anime/{id}/")),
        _ => None,
    }
}

// --- Airing ----------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct NextAiring {
    pub episode: i32,
    /// Unix seconds. In the past until the service reports the next one.
    pub time: i64,
}

pub fn next_airing(anime: Option<&Anime>) -> Option<NextAiring> {
    let anime = anime?;
    (anime.next_episode_time != 0).then(|| NextAiring {
        episode: anime.last_aired_episode + 1,
        time: anime.next_episode_time,
    })
}

/// Entries worth showing airing times for.
pub fn follows_airing(entry: &ListEntry) -> bool {
    matches!(
        list_status(entry),
        ListStatus::Watching | ListStatus::PlanToWatch | ListStatus::OnHold
    )
}

/// "35 min", "5h 20m", "2d 4h", or "aired".
pub fn countdown(time: i64, now: i64) -> String {
    let minutes = (time - now + 59).div_euclid(60);
    if minutes <= 0 {
        return "aired".into();
    }
    if minutes < 60 {
        return format!("{minutes} min");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours}h {}m", minutes % 60);
    }
    format!("{}d {}h", hours / 24, hours % 24)
}

pub fn airing_badge(next: NextAiring, now: i64) -> String {
    let left = countdown(next.time, now);
    if left == "aired" {
        format!("Ep {} aired", next.episode)
    } else {
        format!("Ep {} in {left}", next.episode)
    }
}

// --- Library ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct Availability {
    /// The next episode to watch, if it's in the library.
    pub next: Option<i32>,
    /// The highest episode in the library (within the episode count).
    pub max: i32,
}

/// What the library has for a list entry (Taiga v1's "available episodes").
pub fn availability(item: &ListItem, available: &HashMap<i32, Vec<i32>>) -> Availability {
    let Some(episodes) = available
        .get(&item.entry.anime_id)
        .filter(|e| !e.is_empty())
    else {
        return Availability::default();
    };
    let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
    let in_range: Vec<i32> = episodes
        .iter()
        .copied()
        .filter(|&e| total <= 0 || e <= total)
        .collect();
    let next = item.entry.watched_episodes + 1;
    let finished = item.entry.status == ListStatus::Completed && !item.entry.rewatching;
    Availability {
        next: (!finished && in_range.contains(&next)).then_some(next),
        max: in_range.iter().copied().max().unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_input_round_trips() {
        for text in ["", "2024", "2024-04", "2024-04-07"] {
            assert_eq!(date_input_text(&parse_date_input(text).unwrap()), text);
        }
        assert_eq!(parse_date_input("2024-4-7").unwrap().day, 7);
        assert!(parse_date_input("2024-13").is_none());
        assert!(parse_date_input("24").is_none());
        assert!(parse_date_input("2024-00-05").is_none());
    }

    #[test]
    fn scores() {
        assert_eq!(format_score(85, Some("POINT_10_DECIMAL")), "8.5");
        assert_eq!(format_score(84, None), "8");
        assert_eq!(format_score(85, None), "9");
        assert_eq!(format_score(87, None), "9");
        assert_eq!(format_score(4, None), "1");
        assert_eq!(format_score(60, Some("POINT_3")), ":|");
        assert_eq!(score_options(Some("POINT_5")).len(), 6);
        assert_eq!(nearest_option(&score_options(None), 85).unwrap().value, 90);
        assert_eq!(nearest_option(&score_options(None), 87).unwrap().value, 90);
    }

    #[test]
    fn countdowns() {
        assert_eq!(countdown(100, 200), "aired");
        assert_eq!(countdown(35 * 60, 0), "35 min");
        assert_eq!(countdown(5 * 3600 + 20 * 60, 0), "5h 20m");
        assert_eq!(countdown(52 * 3600, 0), "2d 4h");
    }

    #[test]
    fn strips_html() {
        assert_eq!(
            plain_text("A<br>B &amp; <i>C</i><br><br><br>D"),
            "A\nB & C\n\nD"
        );
    }

    #[test]
    fn watching_the_last_episode_completes() {
        let anime = Anime {
            id: 1,
            episode_count: 12,
            ..Anime::default()
        };
        let entry = with_episode_watched(Some(&anime), None, 1, 12);
        assert_eq!(entry.status, ListStatus::Completed);
        assert!(!entry.date_completed.is_empty());
    }

    #[test]
    fn labels_chapters() {
        let label = |volume_num, chapter_num, title: &str| {
            chapter_label(&LibraryChapter {
                volume_num,
                chapter_num,
                title: title.into(),
                ..LibraryChapter::default()
            })
        };
        assert_eq!(label(None, Some(12.0), ""), "Ch. 12");
        assert_eq!(
            label(Some(3), Some(12.5), "The Hunt"),
            "Vol. 3 Ch. 12.5 · The Hunt"
        );
        assert_eq!(label(None, Some(1.0), "Chapter 1"), "Ch. 1");
        assert_eq!(
            label(None, Some(0.0), "Chapter 0: Prologue"),
            "Ch. 0 · Prologue"
        );
        assert_eq!(label(None, Some(1.0), "Chapter 10"), "Ch. 1 · Chapter 10");
        assert_eq!(label(None, None, "Oneshot"), "Oneshot");
        assert_eq!(label(None, None, ""), "Chapter");
    }
}
