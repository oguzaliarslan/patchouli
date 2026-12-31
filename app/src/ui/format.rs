//! Labels, dates, scores and the list-entry rules shared by the pages.

use std::collections::HashMap;

use patchouli_core::anime::{Anime, Status as AiringStatus, Titles, Type as AnimeType};
use patchouli_core::date::FuzzyDate;
use patchouli_core::list::{ListEntry, ListStatus};
use patchouli_core::manga::{Manga, MangaType};
use patchouli_core::service::ServiceId;
use patchouli_core::{MediaId, MediaKind};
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

/// [`status_label`] in the words for the kind.
pub fn status_name(kind: MediaKind, status: ListStatus) -> &'static str {
    match (kind, status) {
        (MediaKind::Manga, ListStatus::Watching) => "Reading",
        (MediaKind::Manga, ListStatus::PlanToWatch) => "Plan to read",
        _ => status_label(status),
    }
}

pub fn manga_type_label(kind: MangaType) -> &'static str {
    match kind {
        MangaType::Unknown => "Unknown",
        MangaType::Manga => "Manga",
        MangaType::LightNovel => "Light novel",
        MangaType::OneShot => "One shot",
        MangaType::Doujinshi => "Doujinshi",
        MangaType::Manhwa => "Manhwa",
        MangaType::Manhua => "Manhua",
        MangaType::Oel => "OEL",
    }
}

pub fn item_type(item: &ListItem) -> &'static str {
    match (&item.anime, &item.manga) {
        (Some(anime), _) => type_label(anime.r#type),
        (_, Some(manga)) => manga_type_label(manga.r#type),
        _ => "Unknown",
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
    if entry.repeating && entry.status == ListStatus::Completed {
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

/// A custom title, then the chosen language, then whichever is known.
pub fn preferred_title(
    titles: Option<&Titles>,
    settings: &Settings,
    display_title: Option<&str>,
    id: i32,
) -> String {
    display_title
        .filter(|t| !t.is_empty())
        .or_else(|| titles.map(|t| t.preferred(settings.app_title_language)))
        .filter(|t| !t.is_empty())
        .map_or_else(|| format!("#{id}"), str::to_owned)
}

pub fn anime_title(anime: &Anime, settings: &Settings) -> String {
    preferred_title(Some(&anime.titles), settings, None, anime.id)
}

pub fn item_title(item: &ListItem, settings: &Settings) -> String {
    preferred_title(
        item.titles(),
        settings,
        item.display_title.as_deref(),
        item.entry.media.id,
    )
}

/// Adult content.
pub fn is_nsfw(anime: &Anime) -> bool {
    crate::sync::is_adult(anime.age_rating, &anime.genres)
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

/// How many episodes or chapters, and volumes, there are. 0 when unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub progress: i32,
    pub volumes: i32,
}

impl Totals {
    pub fn of_anime(anime: &Anime) -> Self {
        Self {
            progress: anime.episode_count.max(0),
            volumes: 0,
        }
    }

    pub fn of_manga(manga: &Manga) -> Self {
        Self {
            progress: manga.chapters.max(0),
            volumes: manga.volumes.max(0),
        }
    }

    pub fn of(item: &ListItem) -> Self {
        match (&item.anime, &item.manga) {
            (Some(anime), _) => Self::of_anime(anime),
            (_, Some(manga)) => Self::of_manga(manga),
            _ => Self::default(),
        }
    }

    pub fn get(self, unit: Unit) -> i32 {
        match unit {
            Unit::Progress => self.progress,
            Unit::Volumes => self.volumes,
        }
    }
}

/// What a step counts: episodes or chapters, or volumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Progress,
    Volumes,
}

impl Unit {
    pub fn read(self, entry: &ListEntry) -> i32 {
        match self {
            Self::Progress => entry.progress,
            Self::Volumes => entry.volumes,
        }
    }

    pub fn set(self, entry: &mut ListEntry, value: i32) {
        match self {
            Self::Progress => entry.progress = value,
            Self::Volumes => entry.volumes = value,
        }
    }
}

pub fn progress_ratio(item: &ListItem) -> f32 {
    let total = Totals::of(item).progress;
    if total <= 0 {
        return if item.entry.progress > 0 { 0.8 } else { 0.0 };
    }
    (item.entry.progress as f32 / total as f32).min(1.0)
}

/// `3/12`, with the volumes for manga.
pub fn progress_text(entry: &ListEntry, totals: Totals) -> String {
    let mut out = episodes_text(entry.progress, totals.progress);
    if entry.media.kind == MediaKind::Manga && (entry.volumes > 0 || totals.volumes > 0) {
        out.push_str(&format!(
            " · Vol. {}",
            episodes_text(entry.volumes, totals.volumes)
        ));
    }
    out
}

pub fn episodes_text(watched: i32, total: i32) -> String {
    if total > 0 {
        format!("{watched}/{total}")
    } else {
        format!("{watched}/?")
    }
}

// --- Entries ---------------------------------------------------------------

/// A new list entry.
pub fn new_entry(media: MediaId, status: ListStatus) -> ListEntry {
    ListEntry {
        media,
        status,
        ..ListEntry::default()
    }
}

/// One more episode, chapter or volume, or `None` at the last.
pub fn stepped(entry: &ListEntry, totals: Totals, unit: Unit) -> Option<ListEntry> {
    let next = unit.read(entry) + 1;
    let total = totals.get(unit);
    (total <= 0 || next <= total).then(|| with_progress(entry, totals, unit, next))
}

/// Sets the episode, chapter or volume and fills in the start date,
/// completion, status and repeat count that go with it.
pub fn with_progress(entry: &ListEntry, totals: Totals, unit: Unit, value: i32) -> ListEntry {
    let mut updated = entry.clone();
    unit.set(&mut updated, value);
    if value == 1 && updated.date_started.is_empty() {
        updated.date_started = today();
    }
    let total = totals.get(unit);
    if total > 0 && value == total {
        if updated.date_completed.is_empty() {
            updated.date_completed = today();
        }
        if updated.repeating {
            updated.repeating = false;
            updated.repeats += 1;
        }
        updated.status = ListStatus::Completed;
        // The last volume has the last chapter in it.
        if totals.progress > 0 {
            updated.progress = totals.progress;
        }
    } else if !updated.repeating {
        updated.status = ListStatus::Watching;
    }
    updated
}

/// Changing the status to Completed also completes the progress and date.
pub fn with_status(entry: &ListEntry, status: ListStatus, totals: Totals) -> ListEntry {
    let mut updated = entry.clone();
    updated.status = status;
    if status == ListStatus::Completed {
        for unit in [Unit::Progress, Unit::Volumes] {
            if totals.get(unit) > 0 {
                unit.set(&mut updated, totals.get(unit));
            }
        }
        if updated.date_completed.is_empty() {
            updated.date_completed = today();
        }
        updated.repeating = false;
    }
    updated
}

/// The next unwatched episode, or episode 1 once completed.
pub fn next_episode(total: i32, entry: Option<&ListEntry>) -> i32 {
    let next = entry.map_or(0, |e| e.progress) + 1;
    if total > 0 && next > total { 1 } else { next }
}

pub fn page_url(service: ServiceId, media: MediaId) -> Option<String> {
    match media.kind {
        MediaKind::Anime => patchouli_sync::anime_page_url(service, media.id),
        MediaKind::Manga => patchouli_sync::manga_page_url(service, media.id),
    }
    .ok()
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
        .get(&item.entry.media.id)
        .filter(|e| !e.is_empty() && item.entry.media.kind == MediaKind::Anime)
    else {
        return Availability::default();
    };
    let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
    let in_range: Vec<i32> = episodes
        .iter()
        .copied()
        .filter(|&e| total <= 0 || e <= total)
        .collect();
    let next = item.entry.progress + 1;
    let finished = item.entry.status == ListStatus::Completed && !item.entry.repeating;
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

    fn manga(status: ListStatus, progress: i32, volumes: i32) -> ListEntry {
        ListEntry {
            media: MediaId::manga(7),
            status,
            progress,
            volumes,
            ..ListEntry::default()
        }
    }

    const TOTALS: Totals = Totals {
        progress: 10,
        volumes: 2,
    };

    #[test]
    fn the_first_step_starts_and_the_last_completes() {
        let planned = new_entry(MediaId::anime(1), ListStatus::PlanToWatch);
        let first = stepped(&planned, TOTALS, Unit::Progress).unwrap();
        assert_eq!((first.progress, first.status), (1, ListStatus::Watching));
        assert!(!first.date_started.is_empty() && first.date_completed.is_empty());

        let last = with_progress(&first, TOTALS, Unit::Progress, 10);
        assert_eq!(last.status, ListStatus::Completed);
        assert!(!last.date_completed.is_empty());
        assert!(stepped(&last, TOTALS, Unit::Progress).is_none());
    }

    #[test]
    fn the_last_volume_completes_the_chapters() {
        let next = stepped(&manga(ListStatus::Watching, 6, 1), TOTALS, Unit::Volumes).unwrap();
        assert_eq!((next.progress, next.volumes), (10, 2));
        assert_eq!(next.status, ListStatus::Completed);
    }

    #[test]
    fn unknown_totals_never_complete() {
        let reading = manga(ListStatus::Watching, 41, 3);
        for unit in [Unit::Progress, Unit::Volumes] {
            let next = stepped(&reading, Totals::default(), unit).unwrap();
            assert_eq!(unit.read(&next), unit.read(&reading) + 1);
            assert_eq!(next.status, ListStatus::Watching);
        }
    }

    #[test]
    fn finishing_a_repeat_counts_it() {
        let mut entry = manga(ListStatus::Completed, 9, 0);
        entry.repeating = true;
        assert_eq!(list_status(&entry), ListStatus::Watching);
        let next = stepped(&entry, TOTALS, Unit::Progress).unwrap();
        assert_eq!((next.repeating, next.repeats), (false, 1));
        assert_eq!(next.status, ListStatus::Completed);
    }

    #[test]
    fn completing_fills_the_totals() {
        let reading = manga(ListStatus::Watching, 3, 0);
        let done = with_status(&reading, ListStatus::Completed, TOTALS);
        assert_eq!((done.progress, done.volumes), (10, 2));
        let held = with_status(&reading, ListStatus::OnHold, TOTALS);
        assert_eq!((held.progress, held.status), (3, ListStatus::OnHold));
    }

    #[test]
    fn progress_shows_volumes_for_manga_only() {
        let reading = manga(ListStatus::Watching, 3, 1);
        assert_eq!(progress_text(&reading, TOTALS), "3/10 · Vol. 1/2");
        let watching = new_entry(MediaId::anime(1), ListStatus::Watching);
        assert_eq!(progress_text(&watching, Totals::default()), "0/?");
    }

    #[test]
    fn titles_fall_back() {
        let titles = Titles {
            romaji: "Shingeki no Kyojin".into(),
            ..Titles::default()
        };
        let settings = Settings::default();
        assert_eq!(
            preferred_title(Some(&titles), &settings, None, 7),
            "Shingeki no Kyojin"
        );
        assert_eq!(
            preferred_title(Some(&titles), &settings, Some("AoT"), 7),
            "AoT"
        );
        assert_eq!(preferred_title(None, &settings, None, 7), "#7");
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
