//! Pure-Rust native manga reading framework for Patchouli.
//!
//! Provides local archive readers (plain folders, CBZ/ZIP, CB7/7z, CBR magic-byte/runtime fallback),
//! `ComicInfo.xml` & filename recognition, RGBA decoding with 4096px vertical webtoon slicing,
//! sliding-window page caching, and unified async `MangaSource` clients for local libraries,
//! Suwayomi/Tachidesk, OPDS 1.2 (with PSE), Komga, and MangaDex v5.

pub mod archive;
pub mod error;
pub mod model;
pub mod pipeline;
pub mod recognize;
pub mod source;

pub use archive::{
    ArchiveFormat, Cb7Archive, CbrArchive, CbzArchive, FolderArchive, PageArchive, detect_format,
    open_archive,
};
pub use error::{MangaError, Result};
pub use model::{
    AuthConfig, ChapterInfo, ComicInfo, FitMode, PageData, PageDescriptor, PageDim, ReadingMode,
    SeriesDetail, SeriesSummary, SourceCapabilities, SourceConfig, SourceKind, Spread,
    compute_spreads, spread_index_for_page,
};
pub use pipeline::{
    DEFAULT_CACHE_BUDGET_BYTES, DEFAULT_DECODE_CONCURRENCY, DEFAULT_PREFETCH_AHEAD,
    DEFAULT_PREFETCH_BEHIND, DecodePool, DecodedPage, MAX_TEXTURE_DIM, PageTile, PageWindowCache,
    PrefetchPlanner, decode_and_slice, decode_to_tiles, probe_dimensions, slice_rgba_vertically,
    slices_to_tiles,
};
pub use recognize::{
    ParsedChapterName, extract_tracker_ids, natural_cmp, parse_chapter_filename, parse_comic_info,
    parse_comic_info_bytes,
};
pub use source::{
    KomgaSource, LocalSource, MangaDexSource, MangaSource, OpdsSource, SuwayomiExtensionSource,
    SuwayomiSource, create_source,
};
