//! Plain image directory chapter reader (`FolderArchive`).

use std::fs;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::archive::{
    ArchiveFormat, PageArchive, guess_image_mime, is_comic_info_name, is_supported_image_name,
};
use crate::error::{MangaError, Result};
use crate::model::{ComicInfo, PageDescriptor, PageDim};
use crate::recognize::{natural_cmp, parse_comic_info_bytes};

/// Reads manga pages directly from an unpacked directory of images.
#[derive(Debug)]
pub struct FolderArchive {
    root: PathBuf,
    pages: Vec<FolderPage>,
    comic_info_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct FolderPage {
    rel_name: String,
    path: PathBuf,
}

impl FolderArchive {
    /// Opens a directory as a manga chapter.
    ///
    /// First checks direct child image files; if none exist, scans nested subdirectories
    /// (useful for extracted archives that wrap pages inside a single subfolder).
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_dir() {
            return Err(MangaError::Archive(format!(
                "expected directory for FolderArchive: {}",
                path.display()
            )));
        }

        let mut pages = Vec::new();
        let mut comic_info_path = None;

        // First check immediate entries in the directory.
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let entry_path = entry.path();
            if !entry_path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_comic_info_name(&name) && comic_info_path.is_none() {
                comic_info_path = Some(entry_path);
            } else if is_supported_image_name(&name) {
                pages.push(FolderPage {
                    rel_name: name,
                    path: entry_path,
                });
            }
        }

        // If no direct images were found, fall back to recursive scan (e.g. extracted archive subfolder).
        if pages.is_empty() {
            for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
                if !entry.file_type().is_file() {
                    continue;
                }
                let entry_path = entry.path();
                let rel = entry_path
                    .strip_prefix(path)
                    .unwrap_or(entry_path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if is_comic_info_name(&rel) && comic_info_path.is_none() {
                    comic_info_path = Some(entry_path.to_path_buf());
                } else if is_supported_image_name(&rel) {
                    pages.push(FolderPage {
                        rel_name: rel,
                        path: entry_path.to_path_buf(),
                    });
                }
            }
        }

        pages.sort_by(|a, b| natural_cmp(&a.rel_name, &b.rel_name));

        Ok(Self {
            root: path.to_path_buf(),
            pages,
            comic_info_path,
        })
    }

    /// Opens a directory recursively, collecting all supported images beneath `path`.
    pub fn open_recursive(path: &Path) -> Result<Self> {
        if !path.is_dir() {
            return Err(MangaError::Archive(format!(
                "expected directory for FolderArchive: {}",
                path.display()
            )));
        }

        let mut pages = Vec::new();
        let mut comic_info_path = None;

        for entry in WalkDir::new(path).into_iter().filter_map(|e| e.ok()) {
            if !entry.file_type().is_file() {
                continue;
            }
            let entry_path = entry.path();
            let rel = entry_path
                .strip_prefix(path)
                .unwrap_or(entry_path)
                .to_string_lossy()
                .replace('\\', "/");
            if is_comic_info_name(&rel) && comic_info_path.is_none() {
                comic_info_path = Some(entry_path.to_path_buf());
            } else if is_supported_image_name(&rel) {
                pages.push(FolderPage {
                    rel_name: rel,
                    path: entry_path.to_path_buf(),
                });
            }
        }

        pages.sort_by(|a, b| natural_cmp(&a.rel_name, &b.rel_name));

        Ok(Self {
            root: path.to_path_buf(),
            pages,
            comic_info_path,
        })
    }

    pub fn root_path(&self) -> &Path {
        &self.root
    }

    pub fn page_path(&self, index: usize) -> Option<&Path> {
        self.pages.get(index).map(|p| p.path.as_path())
    }
}

impl PageArchive for FolderArchive {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_descriptors(&self) -> Vec<PageDescriptor> {
        self.pages
            .iter()
            .enumerate()
            .map(|(index, p)| PageDescriptor {
                index,
                name: p.rel_name.clone(),
                url: None,
                mime_type: guess_image_mime(&p.rel_name),
                dimensions: None,
            })
            .collect()
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>> {
        let page = self.pages.get(index).ok_or(MangaError::PageOutOfRange {
            index,
            len: self.pages.len(),
        })?;
        Ok(fs::read(&page.path)?)
    }

    fn read_page_dimensions(&self, index: usize) -> Result<Option<PageDim>> {
        let page = self.pages.get(index).ok_or(MangaError::PageOutOfRange {
            index,
            len: self.pages.len(),
        })?;
        match imagesize::size(&page.path) {
            Ok(dim) => Ok(Some(PageDim::new(dim.width as u32, dim.height as u32))),
            Err(_) => Ok(None),
        }
    }

    fn comic_info(&self) -> Result<Option<ComicInfo>> {
        let Some(path) = &self.comic_info_path else {
            return Ok(None);
        };
        let bytes = fs::read(path)?;
        Ok(Some(parse_comic_info_bytes(&bytes)?))
    }

    fn format(&self) -> ArchiveFormat {
        ArchiveFormat::Folder
    }
}
