//! Pure-Rust 7z/CB7 reader (`Cb7Archive`) with lazy temp-directory extraction for random access.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sevenz_rust2::{ArchiveReader, Password};
use tempfile::TempDir;

use crate::archive::{
    ArchiveFormat, FolderArchive, PageArchive, guess_image_mime, is_comic_info_name,
    is_supported_image_name,
};
use crate::error::{MangaError, Result};
use crate::model::{ComicInfo, PageDescriptor, PageDim};
use crate::recognize::natural_cmp;

struct ExtractedCb7 {
    _temp_dir: TempDir,
    folder: FolderArchive,
}

/// Pure-Rust CB7/7z manga archive backed by `sevenz-rust2`.
///
/// Solid 7z archives do not allow O(1) random seeks, so `Cb7Archive` indexes entry names
/// up front without decompressing and extracts once lazily into a managed temporary directory
/// on the first page or metadata read. The temporary directory is cleaned up on drop.
pub struct Cb7Archive {
    path: PathBuf,
    page_names: Vec<String>,
    has_comic_info: bool,
    extracted: Mutex<Option<ExtractedCb7>>,
}

impl Cb7Archive {
    /// Opens a 7z/CB7 file and reads its entry table without decompressing payloads.
    pub fn open(path: &Path) -> Result<Self> {
        let reader = ArchiveReader::open(path, Password::empty()).map_err(|e| {
            MangaError::Archive(format!("failed to open 7z archive {}: {e}", path.display()))
        })?;

        let mut page_names = Vec::new();
        let mut has_comic_info = false;

        for entry in &reader.archive().files {
            if entry.is_directory() {
                continue;
            }
            let name = entry.name().replace('\\', "/");
            if is_comic_info_name(&name) {
                has_comic_info = true;
            } else if is_supported_image_name(&name) {
                page_names.push(name);
            }
        }

        page_names.sort_by(|a, b| natural_cmp(a, b));

        Ok(Self {
            path: path.to_path_buf(),
            page_names,
            has_comic_info,
            extracted: Mutex::new(None),
        })
    }

    fn with_extracted<T>(&self, f: impl FnOnce(&FolderArchive) -> Result<T>) -> Result<T> {
        let mut guard = self
            .extracted
            .lock()
            .map_err(|_| MangaError::Archive("cb7 extraction mutex poisoned".to_string()))?;

        if guard.is_none() {
            let temp_dir = TempDir::new()?;
            sevenz_rust2::decompress_file(&self.path, temp_dir.path()).map_err(|e| {
                MangaError::Archive(format!(
                    "failed to decompress 7z archive {}: {e}",
                    self.path.display()
                ))
            })?;
            let folder = FolderArchive::open_recursive(temp_dir.path())?;
            *guard = Some(ExtractedCb7 {
                _temp_dir: temp_dir,
                folder,
            });
        }

        let state = guard.as_ref().expect("initialized above");
        f(&state.folder)
    }
}

impl PageArchive for Cb7Archive {
    fn page_count(&self) -> usize {
        self.page_names.len()
    }

    fn page_descriptors(&self) -> Vec<PageDescriptor> {
        self.page_names
            .iter()
            .enumerate()
            .map(|(index, name)| PageDescriptor {
                index,
                name: name.clone(),
                url: None,
                mime_type: guess_image_mime(name),
                dimensions: None,
            })
            .collect()
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>> {
        if index >= self.page_names.len() {
            return Err(MangaError::PageOutOfRange {
                index,
                len: self.page_names.len(),
            });
        }
        self.with_extracted(|folder| folder.read_page(index))
    }

    fn read_page_dimensions(&self, index: usize) -> Result<Option<PageDim>> {
        if index >= self.page_names.len() {
            return Err(MangaError::PageOutOfRange {
                index,
                len: self.page_names.len(),
            });
        }
        self.with_extracted(|folder| folder.read_page_dimensions(index))
    }

    fn comic_info(&self) -> Result<Option<ComicInfo>> {
        if !self.has_comic_info {
            return Ok(None);
        }
        self.with_extracted(|folder| folder.comic_info())
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::SevenZip
    }
}
