//! Natural filename sorting, `ComicInfo.xml` parsing, and manga chapter/volume recognition.

use std::cmp::Ordering;
use std::sync::OnceLock;

use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use regex::Regex;

use crate::error::{MangaError, Result};
use crate::model::ComicInfo;

/// Compares two strings using natural numeric ordering (e.g. `"page_2.jpg" < "page_10.jpg"`).
///
/// - Contiguous ASCII digit runs are compared by their numeric value (ignoring leading zeros),
///   with fewer leading zeros ordering first on numeric equality.
/// - Non-digit segments are compared ASCII case-insensitively, falling back to exact byte order
///   for deterministic total ordering.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut i = 0usize;
    let mut j = 0usize;
    let mut tiebreak = Ordering::Equal;

    while i < ab.len() && j < bb.len() {
        let a_digit = ab[i].is_ascii_digit();
        let b_digit = bb[j].is_ascii_digit();

        if a_digit && b_digit {
            let a_start = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let b_start = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }

            let a_run = &ab[a_start..i];
            let b_run = &bb[b_start..j];

            let a_trim = trim_leading_zeros(a_run);
            let b_trim = trim_leading_zeros(b_run);

            match a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
            {
                Ordering::Equal => {
                    if tiebreak == Ordering::Equal {
                        tiebreak = a_run.len().cmp(&b_run.len());
                    }
                }
                non_eq => return non_eq,
            }
        } else {
            let ca = ab[i].to_ascii_lowercase();
            let cb = bb[j].to_ascii_lowercase();
            match ca.cmp(&cb) {
                Ordering::Equal => {
                    if tiebreak == Ordering::Equal {
                        tiebreak = ab[i].cmp(&bb[j]);
                    }
                    i += 1;
                    j += 1;
                }
                non_eq => return non_eq,
            }
        }
    }

    ab.len()
        .saturating_sub(i)
        .cmp(&bb.len().saturating_sub(j))
        .then(tiebreak)
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first_non_zero = digits
        .iter()
        .position(|&b| b != b'0')
        .unwrap_or(digits.len());
    &digits[first_non_zero..]
}

/// Parses a `ComicInfo.xml` document from raw bytes (handling optional UTF-8 BOM).
pub fn parse_comic_info_bytes(bytes: &[u8]) -> Result<ComicInfo> {
    let text = String::from_utf8_lossy(bytes);
    parse_comic_info(&text)
}

/// Parses a `ComicInfo.xml` document into a [`ComicInfo`] metadata struct.
pub fn parse_comic_info(xml: &str) -> Result<ComicInfo> {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(xml);

    let mut info = ComicInfo::default();
    let mut current_tag: Option<String> = None;
    let mut text_buf = String::new();
    let mut in_root = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if name == "comicinfo" {
                    in_root = true;
                } else if in_root {
                    current_tag = Some(name);
                    text_buf.clear();
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if let Some(tag) = current_tag.take() {
                    let value = text_buf.trim();
                    if !value.is_empty() {
                        apply_comic_info_field(&mut info, &tag, value);
                    }
                    text_buf.clear();
                }
                if name == "comicinfo" {
                    in_root = false;
                }
            }
            Ok(Event::Text(e)) => {
                if current_tag.is_some() {
                    text_buf.push_str(&e.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if current_tag.is_some() {
                    if let Ok(Some(ch)) = e.resolve_char_ref() {
                        text_buf.push(ch);
                    } else if let Some(resolved) = quick_xml::escape::resolve_xml_entity(e.as_ref())
                    {
                        text_buf.push_str(resolved);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if current_tag.is_some() {
                    text_buf.push_str(e.as_ref());
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(MangaError::Xml(err.to_string())),
            _ => {}
        }
    }

    Ok(info)
}

fn apply_comic_info_field(info: &mut ComicInfo, tag: &str, value: &str) {
    match tag {
        "title" => info.title = Some(value.to_string()),
        "series" => info.series = Some(value.to_string()),
        "number" => info.number = Some(value.to_string()),
        "volume" => {
            if let Ok(v) = value.parse::<i32>() {
                info.volume = Some(v);
            }
        }
        "summary" => info.summary = Some(value.to_string()),
        "writer" => info.writer = Some(value.to_string()),
        "penciller" => info.penciller = Some(value.to_string()),
        "genre" => {
            for part in value.split(',') {
                let g = part.trim();
                if !g.is_empty()
                    && !info
                        .genres
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(g))
                {
                    info.genres.push(g.to_string());
                }
            }
        }
        "web" => {
            info.web = Some(value.to_string());
            extract_tracker_ids(value, &mut info.anilist_id, &mut info.mal_id);
        }
        "notes" => {
            extract_tracker_ids(value, &mut info.anilist_id, &mut info.mal_id);
        }
        "manga" => info.manga_direction = Some(value.to_string()),
        "pagecount" => {
            if let Ok(c) = value.parse::<u32>() {
                info.page_count = Some(c);
            }
        }
        _ => {}
    }
}

/// Extracts AniList and MyAnimeList manga IDs from URLs or notes text.
pub fn extract_tracker_ids(text: &str, anilist_id: &mut Option<i32>, mal_id: &mut Option<i32>) {
    static ANILIST_RE: OnceLock<Regex> = OnceLock::new();
    static MAL_RE: OnceLock<Regex> = OnceLock::new();

    if anilist_id.is_none() {
        let re = ANILIST_RE
            .get_or_init(|| Regex::new(r"(?i)anilist\.co/manga/(\d+)").expect("valid regex"));
        if let Some(cap) = re.captures(text)
            && let Ok(id) = cap[1].parse::<i32>()
        {
            *anilist_id = Some(id);
        }
    }

    if mal_id.is_none() {
        let re = MAL_RE
            .get_or_init(|| Regex::new(r"(?i)myanimelist\.net/manga/(\d+)").expect("valid regex"));
        if let Some(cap) = re.captures(text)
            && let Ok(id) = cap[1].parse::<i32>()
        {
            *mal_id = Some(id);
        }
    }
}

/// Structured result of parsing a manga chapter/volume filename or folder name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedChapterName {
    pub series: Option<String>,
    pub volume: Option<i32>,
    pub chapter: Option<f32>,
    pub title: Option<String>,
    pub scanlator: Option<String>,
    pub is_oneshot: bool,
}

/// Parses chapter number, volume number, scanlation group, and series/chapter title from a filename.
///
/// Supports common naming patterns such as:
/// - `[ScanGroup] Berserk v01 c012.5.cbz`
/// - `One Piece - Ch. 42 [TCB Scans].cbz`
/// - `Chapter 05 - The Battle.cb7`
/// - `Vol. 2 Ch. 14.5`
/// - `012.5.cbz`
pub fn parse_chapter_filename(raw_name: &str) -> ParsedChapterName {
    let mut out = ParsedChapterName::default();

    // Take just the filename portion if a path was passed.
    let base = raw_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw_name)
        .trim();

    let stem = strip_archive_extension(base);

    // Extract bracketed tags like `[ScanGroup]` or `[Digital]`.
    static BRACKET_RE: OnceLock<Regex> = OnceLock::new();
    let bracket_re = BRACKET_RE.get_or_init(|| Regex::new(r"\[([^\[\]]+)\]").expect("valid regex"));

    let mut bracket_groups: Vec<String> = Vec::new();
    for cap in bracket_re.captures_iter(stem) {
        let g = cap[1].trim();
        if !g.is_empty() {
            bracket_groups.push(g.to_string());
        }
    }

    // Pick the best scanlator candidate from bracketed groups, skipping generic release tags.
    out.scanlator = bracket_groups
        .iter()
        .find(|g| !is_generic_release_tag(g))
        .cloned()
        .or_else(|| bracket_groups.first().cloned());

    // Remove bracketed tags and normalize underscores for pattern matching.
    let without_brackets = bracket_re.replace_all(stem, " ");
    let cleaned = collapse_whitespace(&without_brackets.replace('_', " "));

    // Check oneshot markers.
    static ONESHOT_RE: OnceLock<Regex> = OnceLock::new();
    let oneshot_re =
        ONESHOT_RE.get_or_init(|| Regex::new(r"(?i)\bone[\s-]?shot\b").expect("valid regex"));
    out.is_oneshot = oneshot_re.is_match(&cleaned);

    // Match volume: `Vol. 01`, `Volume 2`, `v01`, `V2`.
    static VOL_RE: OnceLock<Regex> = OnceLock::new();
    let vol_re = VOL_RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-])(?:vol(?:ume)?\.?\s*|v)(\d{1,4})(?:\b|$)")
            .expect("valid regex")
    });

    let mut first_marker_pos: Option<usize> = None;
    let mut last_marker_end: Option<usize> = None;

    if let Some(cap) = vol_re.captures(&cleaned) {
        if let Ok(v) = cap[1].parse::<i32>() {
            out.volume = Some(v);
        }
        if let Some(m) = cap.get(0) {
            first_marker_pos = Some(first_marker_pos.map_or(m.start(), |p| p.min(m.start())));
            last_marker_end = Some(last_marker_end.map_or(m.end(), |p| p.max(m.end())));
        }
    }

    // Match chapter: `Ch. 42`, `Chapter 05`, `c012.5`, `#12.5`, `Ep. 3`.
    static CH_RE: OnceLock<Regex> = OnceLock::new();
    let ch_re = CH_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s._\-])(?:ch(?:apter|ap)?\.?\s*|c|ep(?:isode)?\.?\s*|#)(\d+(?:\.\d+)?)(?:\b|$)",
        )
        .expect("valid regex")
    });

    if let Some(cap) = ch_re.captures(&cleaned) {
        if let Ok(c) = cap[1].parse::<f32>() {
            out.chapter = Some(c);
        }
        if let Some(m) = cap.get(0) {
            first_marker_pos = Some(first_marker_pos.map_or(m.start(), |p| p.min(m.start())));
            last_marker_end = Some(last_marker_end.map_or(m.end(), |p| p.max(m.end())));
        }
    } else if out.volume.is_none() {
        // Fallback: bare number like `012.5` or `Series - 042`.
        static BARE_NUM_RE: OnceLock<Regex> = OnceLock::new();
        let bare_re = BARE_NUM_RE
            .get_or_init(|| Regex::new(r"(?:^|[\s\-])(\d+(?:\.\d+)?)$").expect("valid regex"));
        if let Some(cap) = bare_re.captures(&cleaned)
            && let Ok(c) = cap[1].parse::<f32>()
        {
            out.chapter = Some(c);
            if let Some(m) = cap.get(0) {
                first_marker_pos = Some(m.start());
                last_marker_end = Some(m.end());
            }
        }
    }

    // Extract series prefix before the first vol/ch marker.
    if let Some(start) = first_marker_pos {
        let prefix = trim_separators(&cleaned[..start]);
        if !prefix.is_empty() {
            out.series = Some(prefix.to_string());
        }
    } else if !cleaned.is_empty() {
        out.series = Some(cleaned.clone());
    }

    // Extract optional chapter title after the last vol/ch marker.
    if let Some(end) = last_marker_end {
        let suffix = trim_separators(&cleaned[end..]);
        if !suffix.is_empty() && !suffix.chars().all(|c| c == '(' || c == ')') {
            out.title = Some(suffix.to_string());
        }
    }

    out
}

fn strip_archive_extension(name: &str) -> &str {
    const EXTS: &[&str] = &[".cbz", ".zip", ".cb7", ".7z", ".cbr", ".rar", ".pdf"];
    let lower = name.to_ascii_lowercase();
    for ext in EXTS {
        if lower.ends_with(ext) {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

fn is_generic_release_tag(tag: &str) -> bool {
    let lower = tag.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "digital"
            | "web"
            | "raw"
            | "eng"
            | "en"
            | "jp"
            | "jpn"
            | "hq"
            | "lq"
            | "colored"
            | "official"
            | "ongoing"
            | "completed"
    ) {
        return true;
    }
    // Pure year like `2024` or resolution like `1080p`.
    if lower.len() == 4 && lower.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    lower.ends_with('p') && lower[..lower.len() - 1].bytes().all(|b| b.is_ascii_digit())
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trim_separators(s: &str) -> &str {
    s.trim()
        .trim_matches(|c: char| matches!(c, '-' | '–' | '—' | ':' | '.' | '_'))
        .trim()
}
