//! CBR/RAR archive reader with magic-byte redirection and runtime `7z`/`unrar` fallback.
//!
//! Pure-Rust builds intentionally avoid statically linking C++ `libunrar`.
//! Many `.cbr` files in the wild are actually ZIP archives — `CbrArchive::open` inspects
//! magic bytes first and transparently delegates ZIP/7z payloads to [`CbzArchive`]/[`Cb7Archive`].
//! For genuine RAR4/RAR5 files, it invokes a runtime `7z` or `unrar` executable if available
//! on `PATH` (or standard Windows install locations), returning a clear error otherwise.

use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::archive::{
    ArchiveFormat, Cb7Archive, CbzArchive, FolderArchive, PageArchive, detect_format,
};
use crate::error::{MangaError, Result};
use crate::model::{ComicInfo, PageDescriptor, PageDim};

/// CBR/RAR manga archive reader.
pub struct CbrArchive {
    inner: CbrInner,
}

enum CbrInner {
    Zip(CbzArchive),
    SevenZip(Cb7Archive),
    ExtractedRar {
        _temp_dir: TempDir,
        folder: FolderArchive,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtractorKind {
    SevenZip,
    Unrar,
}

impl CbrArchive {
    /// Opens a `.cbr` / `.rar` file.
    ///
    /// - If magic bytes indicate ZIP, opens directly via [`CbzArchive`].
    /// - If magic bytes indicate 7z, opens directly via [`Cb7Archive`].
    /// - If magic bytes indicate RAR, extracts via runtime `7z`/`unrar` into a temporary directory.
    pub fn open(path: &Path) -> Result<Self> {
        match detect_format(path)? {
            ArchiveFormat::Zip => Ok(Self {
                inner: CbrInner::Zip(CbzArchive::open(path)?),
            }),
            ArchiveFormat::SevenZip => Ok(Self {
                inner: CbrInner::SevenZip(Cb7Archive::open(path)?),
            }),
            ArchiveFormat::Rar => {
                let (kind, exe) = find_rar_extractor().ok_or_else(|| {
                    MangaError::ExternalExtractorMissing(format!(
                        "cannot open RAR/CBR archive '{}': neither `7z` (7-Zip) nor `unrar` was found on PATH",
                        path.display()
                    ))
                })?;

                let temp_dir = TempDir::new()?;
                extract_rar_with_tool(kind, &exe, path, temp_dir.path())?;
                let folder = FolderArchive::open_recursive(temp_dir.path())?;
                Ok(Self {
                    inner: CbrInner::ExtractedRar {
                        _temp_dir: temp_dir,
                        folder,
                    },
                })
            }
            ArchiveFormat::Folder => Err(MangaError::UnsupportedFormat(format!(
                "expected CBR/RAR file, found directory: {}",
                path.display()
            ))),
            ArchiveFormat::Unknown => Err(MangaError::UnsupportedFormat(format!(
                "unrecognized CBR/RAR file signature: {}",
                path.display()
            ))),
        }
    }
}

impl PageArchive for CbrArchive {
    fn page_count(&self) -> usize {
        match &self.inner {
            CbrInner::Zip(z) => z.page_count(),
            CbrInner::SevenZip(s) => s.page_count(),
            CbrInner::ExtractedRar { folder, .. } => folder.page_count(),
        }
    }

    fn page_descriptors(&self) -> Vec<PageDescriptor> {
        match &self.inner {
            CbrInner::Zip(z) => z.page_descriptors(),
            CbrInner::SevenZip(s) => s.page_descriptors(),
            CbrInner::ExtractedRar { folder, .. } => folder.page_descriptors(),
        }
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>> {
        match &self.inner {
            CbrInner::Zip(z) => z.read_page(index),
            CbrInner::SevenZip(s) => s.read_page(index),
            CbrInner::ExtractedRar { folder, .. } => folder.read_page(index),
        }
    }

    fn read_page_dimensions(&self, index: usize) -> Result<Option<PageDim>> {
        match &self.inner {
            CbrInner::Zip(z) => z.read_page_dimensions(index),
            CbrInner::SevenZip(s) => s.read_page_dimensions(index),
            CbrInner::ExtractedRar { folder, .. } => folder.read_page_dimensions(index),
        }
    }

    fn comic_info(&self) -> Result<Option<ComicInfo>> {
        match &self.inner {
            CbrInner::Zip(z) => z.comic_info(),
            CbrInner::SevenZip(s) => s.comic_info(),
            CbrInner::ExtractedRar { folder, .. } => folder.comic_info(),
        }
    }

    fn format(&self) -> ArchiveFormat {
        match &self.inner {
            CbrInner::Zip(_) => ArchiveFormat::Zip,
            CbrInner::SevenZip(_) => ArchiveFormat::SevenZip,
            CbrInner::ExtractedRar { .. } => ArchiveFormat::Rar,
        }
    }
}

fn find_rar_extractor() -> Option<(ExtractorKind, PathBuf)> {
    let candidates: &[(ExtractorKind, &str)] = if cfg!(windows) {
        &[
            (ExtractorKind::SevenZip, "7z.exe"),
            (ExtractorKind::Unrar, "unrar.exe"),
            (ExtractorKind::Unrar, "UnRAR.exe"),
        ]
    } else {
        &[
            (ExtractorKind::SevenZip, "7z"),
            (ExtractorKind::Unrar, "unrar"),
        ]
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for &(kind, name) in candidates {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some((kind, candidate));
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let standard_paths = [
            (ExtractorKind::SevenZip, r"C:\Program Files\7-Zip\7z.exe"),
            (
                ExtractorKind::SevenZip,
                r"C:\Program Files (x86)\7-Zip\7z.exe",
            ),
            (ExtractorKind::Unrar, r"C:\Program Files\WinRAR\UnRAR.exe"),
            (
                ExtractorKind::Unrar,
                r"C:\Program Files (x86)\WinRAR\UnRAR.exe",
            ),
        ];
        for (kind, p) in standard_paths {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                return Some((kind, pb));
            }
        }
    }

    None
}

fn extract_rar_with_tool(
    kind: ExtractorKind,
    exe: &Path,
    archive_path: &Path,
    dest_dir: &Path,
) -> Result<()> {
    let mut cmd = Command::new(exe);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    match kind {
        ExtractorKind::SevenZip => {
            cmd.arg("x")
                .arg("-y")
                .arg(format!("-o{}", dest_dir.display()))
                .arg(archive_path);
        }
        ExtractorKind::Unrar => {
            cmd.arg("x")
                .arg("-y")
                .arg("-inul")
                .arg(archive_path)
                .arg(dest_dir);
        }
    }

    let output = cmd.output().map_err(|e| {
        MangaError::Archive(format!(
            "failed to spawn RAR extractor '{}': {e}",
            exe.display()
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(MangaError::Archive(format!(
            "RAR extractor '{}' exited with {}: {} {}",
            exe.display(),
            output.status,
            stderr.trim(),
            stdout.trim()
        )));
    }

    Ok(())
}
