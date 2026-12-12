//! Local filesystem manga library source (`LocalSource`).

use std::cmp::Ordering;
use std::fs;
use std::path::{Component, Path, PathBuf};

use async_trait::async_trait;
use walkdir::WalkDir;

use crate::archive::{
    guess_image_mime, is_comic_info_name, is_supported_archive_path, is_supported_image_name,
    open_archive,
};
use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, ComicInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary,
    SourceCapabilities, SourceConfig, SourceKind,
};
use crate::recognize::{natural_cmp, parse_chapter_filename, parse_comic_info_bytes};
use crate::source::MangaSource;

/// Scans local manga library directories supporting `<Root>/<Series>/<Chapter.cbz|cb7|cbr|folder>`
/// as well as standalone archives directly in `<Root>`.
#[derive(Debug, Clone)]
pub struct LocalSource {
    config: SourceConfig,
    root: PathBuf,
}

impl LocalSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let root = config
            .root_path
            .clone()
            .or_else(|| config.base_url.as_ref().map(PathBuf::from))
            .ok_or_else(|| {
                MangaError::InvalidConfig("local manga source requires root_path".to_string())
            })?;
        Ok(Self { config, root })
    }

    pub fn root_path(&self) -> &Path {
        &self.root
    }

    fn resolve_rel_path(&self, rel_id: &str) -> Result<PathBuf> {
        let rel = Path::new(rel_id);
        for comp in rel.components() {
            if matches!(
                comp,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            ) {
                return Err(MangaError::InvalidConfig(format!(
                    "disallowed path component in local manga id: '{rel_id}'"
                )));
            }
        }
        let joined = if rel_id.is_empty() || rel_id == "." {
            self.root.clone()
        } else {
            self.root.join(rel)
        };
        if !joined.exists() {
            return Err(MangaError::NotFound(format!(
                "local manga path not found: {}",
                joined.display()
            )));
        }
        Ok(joined)
    }

    fn scan_series_sync(&self) -> Result<Vec<SeriesSummary>> {
        if !self.root.exists() {
            return Ok(Vec::new());
        }

        let mut series = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with('.') || file_name.eq_ignore_ascii_case("__MACOSX") {
                continue;
            }

            if path.is_dir() {
                if !dir_has_manga_content(&path) {
                    continue;
                }
                let comic_info = read_dir_comic_info(&path);
                let title = comic_info
                    .as_ref()
                    .and_then(|c| c.series.clone().or_else(|| c.title.clone()))
                    .unwrap_or_else(|| file_name.clone());
                let cover_path = find_series_cover(&path);

                series.push(SeriesSummary {
                    id: file_name,
                    source_id: self.config.id.clone(),
                    title,
                    cover_url: None,
                    cover_path,
                    unread_count: None,
                    in_library: true,
                });
            } else if path.is_file() && is_supported_archive_path(&path) {
                let comic_info = open_archive(&path)
                    .ok()
                    .and_then(|a| a.comic_info().ok().flatten());
                let parsed = parse_chapter_filename(&file_name);
                let title = comic_info
                    .as_ref()
                    .and_then(|c| c.series.clone().or_else(|| c.title.clone()))
                    .or(parsed.series)
                    .unwrap_or_else(|| {
                        path.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });

                series.push(SeriesSummary {
                    id: file_name,
                    source_id: self.config.id.clone(),
                    title,
                    cover_url: None,
                    cover_path: None,
                    unread_count: None,
                    in_library: true,
                });
            }
        }

        series.sort_by(|a, b| natural_cmp(&a.title, &b.title));
        Ok(series)
    }

    fn series_detail_sync(&self, series_id: &str) -> Result<SeriesDetail> {
        let series_path = self.resolve_rel_path(series_id)?;
        let default_title = series_path
            .file_stem()
            .or_else(|| series_path.file_name())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();

        let cover_path = if series_path.is_dir() {
            find_series_cover(&series_path)
        } else {
            None
        };

        let mut comic_info = if series_path.is_dir() {
            read_dir_comic_info(&series_path)
        } else {
            open_archive(&series_path)
                .ok()
                .and_then(|a| a.comic_info().ok().flatten())
        };

        // Fall back to the first chapter's ComicInfo.xml when the series folder lacks one.
        if comic_info.is_none() && series_path.is_dir() {
            let chapters = self.list_chapters_sync(series_id)?;
            if let Some(first) = chapters.first()
                && let Ok(ch_path) = self.resolve_rel_path(&first.id)
                && let Ok(arch) = open_archive(&ch_path)
            {
                comic_info = arch.comic_info().ok().flatten();
            }
        }

        let title = comic_info
            .as_ref()
            .and_then(|c| c.series.clone().or_else(|| c.title.clone()))
            .unwrap_or(default_title);

        let authors = comic_info
            .as_ref()
            .and_then(|c| c.writer.as_ref())
            .map(|w| split_people(w))
            .unwrap_or_default();
        let artists = comic_info
            .as_ref()
            .and_then(|c| c.penciller.as_ref())
            .map(|p| split_people(p))
            .unwrap_or_default();
        let genres = comic_info
            .as_ref()
            .map(|c| c.genres.clone())
            .unwrap_or_default();

        Ok(SeriesDetail {
            summary: SeriesSummary {
                id: series_id.to_string(),
                source_id: self.config.id.clone(),
                title,
                cover_url: None,
                cover_path,
                unread_count: None,
                in_library: true,
            },
            alt_titles: Vec::new(),
            description: comic_info.as_ref().and_then(|c| c.summary.clone()),
            authors,
            artists,
            genres,
            status: None,
            web_url: comic_info.as_ref().and_then(|c| c.web.clone()),
            anilist_id: comic_info.as_ref().and_then(|c| c.anilist_id),
            mal_id: comic_info.as_ref().and_then(|c| c.mal_id),
            comic_info,
        })
    }

    fn list_chapters_sync(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let series_path = self.resolve_rel_path(series_id)?;
        let mut chapters = Vec::new();

        if series_path.is_file() {
            chapters.push(build_chapter_info(&self.root, series_id, &series_path)?);
            return Ok(chapters);
        }

        // Collect chapter archives and chapter directories inside the series directory.
        let mut child_archives = Vec::new();
        let mut child_dirs = Vec::new();
        let mut direct_page_images = 0usize;

        for entry in WalkDir::new(&series_path)
            .min_depth(1)
            .max_depth(2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy();
            if name.starts_with('.') || name.eq_ignore_ascii_case("__MACOSX") {
                continue;
            }

            if entry.file_type().is_file() {
                if is_supported_archive_path(p) {
                    child_archives.push(p.to_path_buf());
                } else if entry.depth() == 1
                    && is_supported_image_name(&name)
                    && !is_cover_image_name(&name)
                {
                    direct_page_images += 1;
                }
            } else if entry.file_type().is_dir() && dir_has_direct_images(p) {
                child_dirs.push(p.to_path_buf());
            }
        }

        for arch_path in child_archives {
            chapters.push(build_chapter_info(&self.root, series_id, &arch_path)?);
        }
        for dir_path in child_dirs {
            chapters.push(build_chapter_info(&self.root, series_id, &dir_path)?);
        }

        // If the series directory itself holds chapter images directly (and no sub-chapters),
        // expose the series directory as a single chapter.
        if chapters.is_empty() && direct_page_images > 0 {
            chapters.push(build_chapter_info(&self.root, series_id, &series_path)?);
        }

        chapters.sort_by(compare_chapters);
        Ok(chapters)
    }
}

#[async_trait]
impl MangaSource for LocalSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            can_search: true,
            can_browse_library: true,
            can_sync_progress: false,
            can_list_extensions: false,
            supports_page_streaming: true,
        }
    }

    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.scan_series_sync())
            .await
            .map_err(|e| MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!("scan task failed: {e}"),
            })?
    }

    async fn search(&self, query: &str, _page: u32) -> Result<Vec<SeriesSummary>> {
        let q = query.trim().to_ascii_lowercase();
        let all = self.list_library().await?;
        if q.is_empty() {
            return Ok(all);
        }
        Ok(all
            .into_iter()
            .filter(|s| s.title.to_ascii_lowercase().contains(&q))
            .collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let this = self.clone();
        let sid = series_id.to_string();
        tokio::task::spawn_blocking(move || this.series_detail_sync(&sid))
            .await
            .map_err(|e| MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!("series detail task failed: {e}"),
            })?
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let this = self.clone();
        let sid = series_id.to_string();
        tokio::task::spawn_blocking(move || this.list_chapters_sync(&sid))
            .await
            .map_err(|e| MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!("chapter list task failed: {e}"),
            })?
    }

    async fn list_pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let chapter_path = self.resolve_rel_path(chapter_id)?;
        let source_name = self.config.name.clone();
        tokio::task::spawn_blocking(move || {
            let archive = open_archive(&chapter_path)?;
            Ok(archive.page_descriptors())
        })
        .await
        .map_err(|e| MangaError::Source {
            source_name,
            message: format!("page list task failed: {e}"),
        })?
    }

    async fn fetch_page(
        &self,
        _series_id: &str,
        chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        let chapter_path = self.resolve_rel_path(chapter_id)?;
        let index = page.index;
        let mime_hint = page
            .mime_type
            .clone()
            .or_else(|| guess_image_mime(&page.name));
        let source_name = self.config.name.clone();
        tokio::task::spawn_blocking(move || {
            let archive = open_archive(&chapter_path)?;
            let bytes = archive.read_page(index)?;
            Ok(PageData {
                index,
                bytes,
                mime_type: mime_hint,
            })
        })
        .await
        .map_err(|e| MangaError::Source {
            source_name,
            message: format!("page read task failed: {e}"),
        })?
    }
}

fn build_chapter_info(root: &Path, series_id: &str, path: &Path) -> Result<ChapterInfo> {
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let raw_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let parsed = parse_chapter_filename(&raw_name);

    let (comic_info, page_count) = match open_archive(path) {
        Ok(arch) => {
            let count = u32::try_from(arch.page_count()).ok();
            let ci = arch.comic_info().ok().flatten();
            (ci, count)
        }
        Err(_) => (None, None),
    };

    let chapter_number = comic_info
        .as_ref()
        .and_then(|c| c.number.as_deref())
        .and_then(|n| n.parse::<f32>().ok())
        .or(parsed.chapter);
    let volume_number = comic_info.as_ref().and_then(|c| c.volume).or(parsed.volume);
    let title = comic_info
        .as_ref()
        .and_then(|c| c.title.clone())
        .or(parsed.title)
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });

    let uploaded_at = fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);

    Ok(ChapterInfo {
        id: rel,
        series_id: series_id.to_string(),
        title,
        chapter_number,
        volume_number,
        scanlator: parsed.scanlator,
        uploaded_at,
        read: false,
        last_page_read: 0,
        page_count,
    })
}

fn compare_chapters(a: &ChapterInfo, b: &ChapterInfo) -> Ordering {
    match (a.chapter_number, b.chapter_number) {
        (Some(ca), Some(cb)) => ca
            .partial_cmp(&cb)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.volume_number.cmp(&b.volume_number))
            .then_with(|| natural_cmp(&a.title, &b.title)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a
            .volume_number
            .cmp(&b.volume_number)
            .then_with(|| natural_cmp(&a.title, &b.title)),
    }
}

fn dir_has_manga_content(dir: &Path) -> bool {
    for entry in WalkDir::new(dir)
        .min_depth(1)
        .max_depth(3)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let name = entry.file_name().to_string_lossy();
        if is_supported_archive_path(p)
            || (is_supported_image_name(&name) && !is_cover_image_name(&name))
        {
            return true;
        }
    }
    false
}

fn dir_has_direct_images(dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.filter_map(|e| e.ok()) {
        if !entry.path().is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if is_supported_image_name(&name) && !is_cover_image_name(&name) {
            return true;
        }
    }
    false
}

fn is_cover_image_name(name: &str) -> bool {
    let stem = name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(name)
        .to_ascii_lowercase();
    matches!(stem.as_str(), "cover" | "folder" | "poster" | "thumb")
}

fn find_series_cover(dir: &Path) -> Option<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    for entry in rd.filter_map(|e| e.ok()) {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if is_supported_image_name(&name) && is_cover_image_name(&name) {
            return Some(p);
        }
    }
    None
}

fn read_dir_comic_info(dir: &Path) -> Option<ComicInfo> {
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    for entry in rd.filter_map(|e| e.ok()) {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if is_comic_info_name(&name) {
            let bytes = fs::read(&p).ok()?;
            return parse_comic_info_bytes(&bytes).ok();
        }
    }
    None
}

fn split_people(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}
