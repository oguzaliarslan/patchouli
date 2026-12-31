//! Poster disk cache (Taiga v1's `data/db/image`) and the local data figures
//! Taiga shows in its statistics.
//!
//! The first request for a poster downloads it with the shared HTTP client
//! (so the proxy setting applies) into `<data>/images/`; later requests,
//! offline ones too, are served from disk.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use reqwest::header;
use serde::Serialize;

use crate::AppState;
use crate::error::CommandResult;

/// Folder in the data directory.
const IMAGES_DIR: &str = "images";
/// Larger responses aren't posters.
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Wider images are scaled down: some sites only have originals of 5000 pixels.
const MAX_WIDTH: u32 = 600;

pub fn images_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(IMAGES_DIR)
}

/// FNV-1a: a stable file name for a URL, the same in every build.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

const EXTENSIONS: [&str; 4] = ["jpg", "png", "webp", "gif"];

/// Where a URL is cached: its hash plus the URL's own extension.
fn cache_path(dir: &Path, url: &str) -> PathBuf {
    let extension = url
        .split(['?', '#'])
        .next()
        .and_then(|path| path.rsplit_once('.'))
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .filter(|ext| ext == "jpeg" || EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or_else(|| "jpg".into());
    dir.join(format!("{:016x}.{extension}", fnv1a(url)))
}

/// The image, scaled down to [`MAX_WIDTH`] if it's wider.
fn shrink(bytes: Vec<u8>) -> Result<Vec<u8>, image::ImageError> {
    let reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let (width, height) = reader.into_dimensions()?;
    if width <= MAX_WIDTH {
        return Ok(bytes);
    }
    let small = image::load_from_memory(&bytes)?
        .thumbnail(MAX_WIDTH, height)
        .into_rgb8();
    let mut out = Cursor::new(Vec::new());
    small.write_to(&mut out, image::ImageFormat::Jpeg)?;
    Ok(out.into_inner())
}

async fn download(url: &str, path: &Path) -> Result<Vec<u8>, String> {
    let response = patchouli_sync::http::client()
        .get(url)
        // Some sites only serve images to their own pages.
        .header(header::REFERER, url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    let is_image = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("image/"));
    if !is_image {
        return Err("not an image".into());
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("image too large".into());
    }
    // Written beside the target and renamed, so a half-written file is never served.
    let data = bytes.to_vec();
    let path = path.to_path_buf();
    crate::host::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let data = shrink(data).map_err(|e| e.to_string())?;
        let dir = path.parent().ok_or("no folder")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut file, &data).map_err(|e| e.to_string())?;
        file.persist(&path).map_err(|e| e.to_string())?;
        Ok(data)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A poster's bytes: from disk, or downloaded and saved first. `None` if it
/// can't be fetched.
pub async fn load(state_dir: PathBuf, url: String) -> Option<Vec<u8>> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let file = cache_path(&images_dir(&state_dir), &url);
    if let Ok(bytes) = tokio::fs::read(&file).await {
        return Some(bytes);
    }
    match download(&url, &file).await {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            log::debug!("poster {url}: {e}");
            None
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCount {
    pub count: usize,
    pub bytes: u64,
}

/// Files under `dir` (and its subfolders if `recursive`) with an extension in `extensions`.
fn count_files(dir: &Path, extensions: &[&str], recursive: bool) -> FileCount {
    let mut total = FileCount::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return total;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        if meta.is_dir() {
            if recursive {
                let sub = count_files(&path, extensions, true);
                total.count += sub.count;
                total.bytes += sub.bytes;
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
        {
            total.count += 1;
            total.bytes += meta.len();
        }
    }
    total
}

/// Taiga v1's "Local data" statistics.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalData {
    pub posters: FileCount,
    pub posters_folder: String,
    pub torrents: FileCount,
    pub torrents_folder: String,
}

pub async fn local_data_get(state: &AppState) -> CommandResult<LocalData> {
    let posters_dir = images_dir(&state.data_dir);
    let torrents_dir = crate::torrents::file_folder(&state.data_dir, &state.settings.get());
    let (posters, torrents) = crate::host::spawn_blocking({
        let (p, t) = (posters_dir.clone(), torrents_dir.clone());
        move || {
            let images: Vec<&str> = EXTENSIONS.into_iter().chain(["jpeg"]).collect();
            (
                count_files(&p, &images, false),
                count_files(&t, &["torrent"], true),
            )
        }
    })
    .await
    .map_err(|e| crate::error::CommandError::new(e.to_string()))?;
    Ok(LocalData {
        posters,
        posters_folder: posters_dir.display().to_string(),
        torrents,
        torrents_folder: torrents_dir.display().to_string(),
    })
}

/// Deletes the cached posters; they're downloaded again when shown.
pub async fn posters_clear(state: &AppState) -> CommandResult<usize> {
    let dir = images_dir(&state.data_dir);
    crate::host::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    })
    .await
    .map_err(|e| crate::error::CommandError::new(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wide_images_are_scaled_down() {
        let png = |width, height| {
            let mut out = Cursor::new(Vec::new());
            image::RgbImage::new(width, height)
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let small = png(400, 600);
        assert_eq!(shrink(small.clone()).unwrap(), small);
        let shrunk = image::load_from_memory(&shrink(png(2400, 3600)).unwrap()).unwrap();
        assert_eq!((shrunk.width(), shrunk.height()), (600, 900));
        assert!(shrink(b"not an image".to_vec()).is_err());
    }

    #[test]
    fn cache_names_are_stable() {
        let dir = Path::new("images");
        assert_eq!(
            cache_path(dir, "https://cdn.myanimelist.net/images/anime/1/2.jpg?s=x"),
            dir.join(format!(
                "{:016x}.jpg",
                fnv1a("https://cdn.myanimelist.net/images/anime/1/2.jpg?s=x")
            ))
        );
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert!(
            cache_path(dir, "https://x/y.webp")
                .ends_with(format!("{:016x}.webp", fnv1a("https://x/y.webp")))
        );
        assert!(
            cache_path(dir, "https://x/no-extension")
                .to_string_lossy()
                .ends_with(".jpg")
        );
    }

    #[test]
    fn counts_files_by_extension() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.torrent"), b"12").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("b.TORRENT"), b"345").unwrap();
        std::fs::write(dir.path().join("c.txt"), b"x").unwrap();
        assert_eq!(
            count_files(dir.path(), &["torrent"], true),
            FileCount { count: 2, bytes: 5 }
        );
        assert_eq!(
            count_files(dir.path(), &["torrent"], false),
            FileCount { count: 1, bytes: 2 }
        );
        assert_eq!(
            count_files(&dir.path().join("missing"), &["torrent"], true),
            FileCount::default()
        );
    }
}
