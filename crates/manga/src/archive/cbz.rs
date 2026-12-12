//! Pure-Rust random-access ZIP/CBZ reader (`CbzArchive`).

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use zip::ZipArchive;

use crate::archive::{
    ArchiveFormat, PageArchive, guess_image_mime, is_comic_info_name, is_supported_image_name,
};
use crate::error::{MangaError, Result};
use crate::model::{ComicInfo, PageDescriptor};
use crate::recognize::{natural_cmp, parse_comic_info_bytes};

/// Random-access CBZ/ZIP manga archive backed by the pure-Rust `zip` crate.
pub struct CbzArchive {
    archive: Mutex<ZipArchive<File>>,
    pages: Vec<ZipPageEntry>,
    comic_info_index: Option<usize>,
}

#[derive(Debug, Clone)]
struct ZipPageEntry {
    name: String,
    zip_index: usize,
}

impl CbzArchive {
    /// Opens a ZIP or CBZ file and indexes all image entries in natural order.
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mut archive = ZipArchive::new(file).map_err(|e| {
            MangaError::Archive(format!("failed to open zip {}: {e}", path.display()))
        })?;

        let mut pages = Vec::new();
        let mut comic_info_index = None;

        for idx in 0..archive.len() {
            let entry = archive
                .by_index_raw(idx)
                .map_err(|e| MangaError::Archive(format!("failed to read zip entry {idx}: {e}")))?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            if is_comic_info_name(&name) && comic_info_index.is_none() {
                comic_info_index = Some(idx);
            } else if is_supported_image_name(&name) {
                pages.push(ZipPageEntry {
                    name,
                    zip_index: idx,
                });
            }
        }

        pages.sort_by(|a, b| natural_cmp(&a.name, &b.name));

        Ok(Self {
            archive: Mutex::new(archive),
            pages,
            comic_info_index,
        })
    }
}

impl PageArchive for CbzArchive {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_descriptors(&self) -> Vec<PageDescriptor> {
        self.pages
            .iter()
            .enumerate()
            .map(|(index, entry)| PageDescriptor {
                index,
                name: entry.name.clone(),
                url: None,
                mime_type: guess_image_mime(&entry.name),
                dimensions: None,
            })
            .collect()
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>> {
        let entry = self.pages.get(index).ok_or(MangaError::PageOutOfRange {
            index,
            len: self.pages.len(),
        })?;
        let mut guard = self
            .archive
            .lock()
            .map_err(|_| MangaError::Archive("zip archive mutex poisoned".to_string()))?;
        let mut zip_file = guard.by_index(entry.zip_index).map_err(|e| {
            MangaError::Archive(format!("failed to extract zip entry {}: {e}", entry.name))
        })?;
        let mut buf = Vec::with_capacity(zip_file.size() as usize);
        zip_file.read_to_end(&mut buf)?;
        Ok(buf)
    }

    fn comic_info(&self) -> Result<Option<ComicInfo>> {
        let Some(idx) = self.comic_info_index else {
            return Ok(None);
        };
        let mut guard = self
            .archive
            .lock()
            .map_err(|_| MangaError::Archive("zip archive mutex poisoned".to_string()))?;
        let mut zip_file = guard
            .by_index(idx)
            .map_err(|e| MangaError::Archive(format!("failed to extract ComicInfo.xml: {e}")))?;
        let mut buf = Vec::with_capacity(zip_file.size() as usize);
        zip_file.read_to_end(&mut buf)?;
        Ok(Some(parse_comic_info_bytes(&buf)?))
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Zip
    }
}
