//! Archive abstraction and magic-byte format detection for local manga chapters.

pub mod cb7;
pub mod cbr;
pub mod cbz;
pub mod folder;

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{MangaError, Result};
use crate::model::{ComicInfo, PageDescriptor, PageDim};
use crate::pipeline::probe_dimensions;

pub use cb7::Cb7Archive;
pub use cbr::CbrArchive;
pub use cbz::CbzArchive;
pub use folder::FolderArchive;

/// Detected underlying format of a local chapter archive or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArchiveFormat {
    Folder,
    Zip,
    SevenZip,
    Rar,
    Unknown,
}

/// Unified random-access interface over a manga chapter stored on disk.
pub trait PageArchive: Send + Sync {
    /// Total number of image pages in this archive.
    fn page_count(&self) -> usize;

    /// Ordered page descriptors (natural filename order).
    fn page_descriptors(&self) -> Vec<PageDescriptor>;

    /// Reads the raw encoded image bytes for page `index`.
    fn read_page(&self, index: usize) -> Result<Vec<u8>>;

    /// Reads header dimensions for page `index` without full pixel decoding when possible.
    fn read_page_dimensions(&self, index: usize) -> Result<Option<PageDim>> {
        let bytes = self.read_page(index)?;
        Ok(probe_dimensions(&bytes))
    }

    /// Reads and parses `ComicInfo.xml` if present inside the archive or folder.
    fn comic_info(&self) -> Result<Option<ComicInfo>>;

    /// Underlying format of this archive.
    fn format(&self) -> ArchiveFormat;
}

/// Detects the actual archive format using filesystem metadata and file magic bytes.
///
/// Inspecting magic bytes handles misnamed archives (such as ZIP files given a `.cbr` extension).
pub fn detect_format(path: &Path) -> Result<ArchiveFormat> {
    if !path.exists() {
        return Err(MangaError::NotFound(format!(
            "archive path does not exist: {}",
            path.display()
        )));
    }
    if path.is_dir() {
        return Ok(ArchiveFormat::Folder);
    }

    let mut file = File::open(path)?;
    let mut header = [0u8; 8];
    let n = file.read(&mut header)?;
    let sig = &header[..n];

    Ok(detect_format_from_magic(sig, path))
}

/// Detects archive format from initial magic bytes, falling back to file extension if unrecognized.
pub fn detect_format_from_magic(sig: &[u8], path: &Path) -> ArchiveFormat {
    // ZIP: PK\x03\x04 (local file header), PK\x05\x06 (empty archive), PK\x07\x08 (spanned)
    if sig.len() >= 4
        && sig[0] == 0x50
        && sig[1] == 0x4B
        && matches!((sig[2], sig[3]), (0x03, 0x04) | (0x05, 0x06) | (0x07, 0x08))
    {
        return ArchiveFormat::Zip;
    }

    // 7z: 37 7A BC AF 27 1C
    if sig.len() >= 6 && sig[..6] == [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
        return ArchiveFormat::SevenZip;
    }

    // RAR4: 52 61 72 21 1A 07 00
    // RAR5: 52 61 72 21 1A 07 01 00
    if sig.len() >= 7
        && sig[..6] == [0x52, 0x61, 0x72, 0x21, 0x1A, 0x07]
        && (sig[6] == 0x00 || (sig.len() >= 8 && sig[6] == 0x01 && sig[7] == 0x00))
    {
        return ArchiveFormat::Rar;
    }

    // Extension fallback for unusual/empty files.
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("cbz" | "zip") => ArchiveFormat::Zip,
        Some("cb7" | "7z") => ArchiveFormat::SevenZip,
        Some("cbr" | "rar") => ArchiveFormat::Rar,
        _ => ArchiveFormat::Unknown,
    }
}

/// Opens any supported local manga chapter (directory, CBZ/ZIP, CB7/7z, or CBR/RAR).
pub fn open_archive(path: &Path) -> Result<Box<dyn PageArchive>> {
    match detect_format(path)? {
        ArchiveFormat::Folder => Ok(Box::new(FolderArchive::open(path)?)),
        ArchiveFormat::Zip => Ok(Box::new(CbzArchive::open(path)?)),
        ArchiveFormat::SevenZip => Ok(Box::new(Cb7Archive::open(path)?)),
        ArchiveFormat::Rar => Ok(Box::new(CbrArchive::open(path)?)),
        ArchiveFormat::Unknown => Err(MangaError::UnsupportedFormat(format!(
            "unrecognized manga archive format: {}",
            path.display()
        ))),
    }
}

/// Returns `true` if `name` refers to a supported raster image file and is not OS junk.
pub fn is_supported_image_name(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    if normalized
        .split('/')
        .any(|seg| seg.eq_ignore_ascii_case("__MACOSX") || seg.starts_with("._"))
    {
        return false;
    }

    let file_name = normalized.rsplit('/').next().unwrap_or(&normalized);
    if file_name.is_empty() || file_name.starts_with('.') {
        return false;
    }

    let ext = match file_name.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => return false,
    };

    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp")
}

/// Returns `true` if `name` refers to a `ComicInfo.xml` metadata file.
pub fn is_comic_info_name(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    if normalized
        .split('/')
        .any(|seg| seg.eq_ignore_ascii_case("__MACOSX") || seg.starts_with("._"))
    {
        return false;
    }
    normalized
        .rsplit('/')
        .next()
        .is_some_and(|f| f.eq_ignore_ascii_case("ComicInfo.xml"))
}

/// Returns `true` if `path` has a recognized manga archive file extension.
pub fn is_supported_archive_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "cbz" | "zip" | "cb7" | "7z" | "cbr" | "rar"
            )
        })
}

/// Guesses an image MIME type from a filename extension.
pub fn guess_image_mime(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return None,
    };
    Some(mime.to_string())
}
