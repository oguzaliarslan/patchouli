//! Image probing, RGBA decoding with 4096px vertical tiling, and sliding-window page caching.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use image::imageops::FilterType;
use tokio::sync::Semaphore;

use crate::error::{MangaError, Result};
use crate::model::PageDim;

/// Maximum GPU texture dimension guaranteed safe across `wgpu` adapters (webtoon slice height).
pub const MAX_TEXTURE_DIM: u32 = 4096;

/// Default Tier-1 decoded RGBA memory budget (256 MiB).
pub const DEFAULT_CACHE_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// Default number of pages kept warm behind the current page (`N - 2`).
pub const DEFAULT_PREFETCH_BEHIND: usize = 2;

/// Default number of pages prefetched ahead of the current page (`N + 4`).
pub const DEFAULT_PREFETCH_AHEAD: usize = 4;

/// Default concurrency limit for blocking image decode tasks.
pub const DEFAULT_DECODE_CONCURRENCY: usize = 4;

/// A decoded RGBA8 image buffer (either a full page or a vertical slice <= `MAX_TEXTURE_DIM`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedPage {
    /// Size of the raw RGBA8 pixel buffer in bytes.
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// A positioned vertical tile belonging to a decoded page (for seamless webtoon rendering).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTile {
    pub tile_index: usize,
    pub y_offset: u32,
    pub page: DecodedPage,
}

impl PageTile {
    pub fn width(&self) -> u32 {
        self.page.width
    }

    pub fn height(&self) -> u32 {
        self.page.height
    }

    pub fn byte_len(&self) -> usize {
        self.page.byte_len()
    }
}

/// Probes image pixel dimensions from encoded header bytes without decoding pixel data.
pub fn probe_dimensions(bytes: &[u8]) -> Option<PageDim> {
    let dim = imagesize::blob_size(bytes).ok()?;
    let width = u32::try_from(dim.width).ok()?;
    let height = u32::try_from(dim.height).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(PageDim::new(width, height))
}

/// Decodes encoded image bytes to RGBA8 and splits tall images into vertical slices of at most
/// `max_dim` pixels in height (default [`MAX_TEXTURE_DIM`] = 4096) so `wgpu` never panics.
///
/// If an image's width exceeds `max_dim`, it is proportionally downscaled to `max_dim` width
/// before vertical slicing.
pub fn decode_and_slice(bytes: &[u8], max_dim: u32) -> Result<Vec<DecodedPage>> {
    if max_dim == 0 {
        return Err(MangaError::InvalidConfig(
            "max_dim must be greater than 0".to_string(),
        ));
    }

    let mut dyn_img = image::load_from_memory(bytes)
        .map_err(|e| MangaError::Image(format!("failed to decode image: {e}")))?;

    if dyn_img.width() > max_dim {
        let new_h = ((dyn_img.height() as u64 * max_dim as u64) / dyn_img.width() as u64)
            .max(1) as u32;
        dyn_img = dyn_img.resize_exact(max_dim, new_h, FilterType::Triangle);
    }

    let rgba_img = dyn_img.to_rgba8();
    let (width, height) = rgba_img.dimensions();
    let raw = rgba_img.into_raw();

    Ok(slice_rgba_vertically(width, height, raw, max_dim))
}

/// Decodes encoded image bytes directly into positioned [`PageTile`] strips.
pub fn decode_to_tiles(bytes: &[u8], max_dim: u32) -> Result<Vec<PageTile>> {
    let slices = decode_and_slice(bytes, max_dim)?;
    Ok(slices_to_tiles(slices))
}

/// Converts sequential vertical [`DecodedPage`] slices into positioned [`PageTile`] values.
pub fn slices_to_tiles(slices: Vec<DecodedPage>) -> Vec<PageTile> {
    let mut y_offset = 0u32;
    slices
        .into_iter()
        .enumerate()
        .map(|(tile_index, page)| {
            let tile = PageTile {
                tile_index,
                y_offset,
                page,
            };
            y_offset = y_offset.saturating_add(tile.page.height);
            tile
        })
        .collect()
}

/// Splits a raw RGBA8 buffer vertically into slices with `height <= max_dim`.
pub fn slice_rgba_vertically(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    max_dim: u32,
) -> Vec<DecodedPage> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    if height <= max_dim {
        return vec![DecodedPage {
            width,
            height,
            rgba,
        }];
    }

    let row_bytes = (width as usize) * 4;
    let slice_count = height.div_ceil(max_dim) as usize;
    let mut slices = Vec::with_capacity(slice_count);

    let mut y = 0u32;
    while y < height {
        let slice_h = (height - y).min(max_dim);
        let start = (y as usize) * row_bytes;
        let end = ((y + slice_h) as usize) * row_bytes;
        slices.push(DecodedPage {
            width,
            height: slice_h,
            rgba: rgba[start..end].to_vec(),
        });
        y += slice_h;
    }

    slices
}

/// Computes the sliding prefetch window (`N - behind ..= N + ahead`) and prioritized load order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrefetchPlanner {
    pub behind: usize,
    pub ahead: usize,
}

impl Default for PrefetchPlanner {
    fn default() -> Self {
        Self {
            behind: DEFAULT_PREFETCH_BEHIND,
            ahead: DEFAULT_PREFETCH_AHEAD,
        }
    }
}

impl PrefetchPlanner {
    pub const fn new(behind: usize, ahead: usize) -> Self {
        Self { behind, ahead }
    }

    /// Inclusive page index window around `current`, clamped to `0..total_pages`.
    pub fn window(&self, current: usize, total_pages: usize) -> Option<RangeInclusive<usize>> {
        if total_pages == 0 {
            return None;
        }
        let clamped_current = current.min(total_pages - 1);
        let start = clamped_current.saturating_sub(self.behind);
        let end = clamped_current.saturating_add(self.ahead).min(total_pages - 1);
        Some(start..=end)
    }

    /// Returns page indices inside the active window ordered by reading priority:
    /// `current`, then ahead (`current + 1 ..= current + ahead`), then behind (`current - 1` down).
    pub fn ordered_targets(&self, current: usize, total_pages: usize) -> Vec<usize> {
        let Some(range) = self.window(current, total_pages) else {
            return Vec::new();
        };
        let clamped_current = current.min(total_pages - 1);
        let mut targets = Vec::with_capacity(*range.end() - *range.start() + 1);
        targets.push(clamped_current);

        for p in (clamped_current + 1)..=*range.end() {
            targets.push(p);
        }
        for p in (*range.start()..clamped_current).rev() {
            targets.push(p);
        }

        targets
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    slices: Vec<DecodedPage>,
    byte_len: usize,
    last_access: u64,
}

/// Sliding-window Tier-1 RGBA page cache enforcing both window bounds (`N-2..=N+4`) and a
/// deterministic RGBA byte budget (default 256 MiB).
#[derive(Debug)]
pub struct PageWindowCache {
    entries: BTreeMap<usize, CacheEntry>,
    used_bytes: usize,
    budget_bytes: usize,
    planner: PrefetchPlanner,
    current_page: usize,
    total_pages: usize,
    access_clock: u64,
}

impl Default for PageWindowCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_BUDGET_BYTES)
    }
}

impl PageWindowCache {
    /// Creates a cache with the given RGBA byte budget and default `N-2..=N+4` window.
    pub fn new(budget_bytes: usize) -> Self {
        Self::with_window(budget_bytes, PrefetchPlanner::default())
    }

    /// Creates a cache with a custom RGBA byte budget and sliding window planner.
    pub fn with_window(budget_bytes: usize, planner: PrefetchPlanner) -> Self {
        Self {
            entries: BTreeMap::new(),
            used_bytes: 0,
            budget_bytes,
            planner,
            current_page: 0,
            total_pages: 0,
            access_clock: 0,
        }
    }

    pub fn planner(&self) -> PrefetchPlanner {
        self.planner
    }

    pub fn current_page(&self) -> usize {
        self.current_page
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, page: usize) -> bool {
        self.entries.contains_key(&page)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }

    /// Updates the reader's current page and deterministically evicts any cached pages outside
    /// the active sliding window (`N - behind ..= N + ahead`). Returns the evicted page indices.
    pub fn set_current_page(&mut self, page: usize, total_pages: usize) -> Vec<usize> {
        self.current_page = page;
        self.total_pages = total_pages;

        let Some(window) = self.planner.window(page, total_pages) else {
            let evicted: Vec<usize> = self.entries.keys().copied().collect();
            self.clear();
            return evicted;
        };

        let out_of_window: Vec<usize> = self
            .entries
            .keys()
            .copied()
            .filter(|p| !window.contains(p))
            .collect();

        for p in &out_of_window {
            self.remove_entry(*p);
        }

        out_of_window
    }

    /// Returns the pages inside the active sliding window that are not currently cached,
    /// ordered by prefetch priority.
    pub fn missing_in_window(&self, current: usize, total_pages: usize) -> Vec<usize> {
        self.planner
            .ordered_targets(current, total_pages)
            .into_iter()
            .filter(|p| !self.entries.contains_key(p))
            .collect()
    }

    /// Looks up cached slices for `page`, refreshing its recency timestamp.
    pub fn get(&mut self, page: usize) -> Option<&[DecodedPage]> {
        self.access_clock = self.access_clock.wrapping_add(1);
        let clock = self.access_clock;
        let entry = self.entries.get_mut(&page)?;
        entry.last_access = clock;
        Some(&entry.slices)
    }

    /// Peeks at cached slices without mutating recency state.
    pub fn peek(&self, page: usize) -> Option<&[DecodedPage]> {
        self.entries.get(&page).map(|e| e.slices.as_slice())
    }

    /// Inserts decoded slices for `page`, enforcing the RGBA byte budget via deterministic eviction.
    ///
    /// Eviction order when `used_bytes > budget_bytes`:
    /// 1. Pages outside the active window first, farthest from `current_page`.
    /// 2. Pages inside the active window farthest from `current_page` (preferring pages behind
    ///    `current_page` before pages ahead of `current_page`), never evicting `page` itself
    ///    while other candidates remain.
    ///
    /// Returns the list of evicted page indices in eviction order.
    pub fn insert(&mut self, page: usize, slices: Vec<DecodedPage>) -> Vec<usize> {
        self.remove_entry(page);

        let byte_len: usize = slices.iter().map(DecodedPage::byte_len).sum();
        self.access_clock = self.access_clock.wrapping_add(1);

        self.entries.insert(
            page,
            CacheEntry {
                slices,
                byte_len,
                last_access: self.access_clock,
            },
        );
        self.used_bytes = self.used_bytes.saturating_add(byte_len);

        let mut evicted = Vec::new();
        while self.used_bytes > self.budget_bytes && self.entries.len() > 1 {
            let Some(victim) = self.pick_eviction_victim(page) else {
                break;
            };
            self.remove_entry(victim);
            evicted.push(victim);
        }

        evicted
    }

    fn remove_entry(&mut self, page: usize) {
        if let Some(removed) = self.entries.remove(&page) {
            self.used_bytes = self.used_bytes.saturating_sub(removed.byte_len);
        }
    }

    fn pick_eviction_victim(&self, protected_page: usize) -> Option<usize> {
        let active_window = if self.total_pages > 0 {
            self.planner.window(self.current_page, self.total_pages)
        } else {
            Some(
                self.current_page.saturating_sub(self.planner.behind)
                    ..=self.current_page.saturating_add(self.planner.ahead),
            )
        };

        self.entries
            .iter()
            .filter(|&(&idx, _)| idx != protected_page)
            .max_by_key(|&(&idx, entry)| {
                let outside_window = active_window
                    .as_ref()
                    .is_some_and(|w| !w.contains(&idx));
                let distance = idx.abs_diff(self.current_page);
                let is_behind = idx < self.current_page;
                // Higher key = evicted sooner:
                // 1. outside_window (true > false)
                // 2. larger distance from current_page
                // 3. behind current_page (true > false)
                // 4. older last_access (u64::MAX - last_access)
                // 5. smaller page index (usize::MAX - idx)
                (
                    outside_window,
                    distance,
                    is_behind,
                    u64::MAX - entry.last_access,
                    usize::MAX - idx,
                )
            })
            .map(|(&idx, _)| idx)
    }
}

/// Concurrency-bounded async decoder running `decode_and_slice` on Tokio's blocking pool.
#[derive(Debug, Clone)]
pub struct DecodePool {
    semaphore: Arc<Semaphore>,
    max_dim: u32,
}

impl Default for DecodePool {
    fn default() -> Self {
        Self::new(DEFAULT_DECODE_CONCURRENCY, MAX_TEXTURE_DIM)
    }
}

impl DecodePool {
    pub fn new(concurrency: usize, max_dim: u32) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(concurrency.max(1))),
            max_dim,
        }
    }

    /// Decodes and slices `bytes` on a blocking worker thread while bounding peak concurrency.
    pub async fn decode(&self, bytes: Vec<u8>) -> Result<Vec<DecodedPage>> {
        let _permit = self
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| MangaError::Image("decode semaphore closed".to_string()))?;
        let max_dim = self.max_dim;
        tokio::task::spawn_blocking(move || decode_and_slice(&bytes, max_dim))
            .await
            .map_err(|e| MangaError::Image(format!("decode worker join error: {e}")))?
    }
}
