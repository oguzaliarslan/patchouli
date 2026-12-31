//! Decodes page images to RGBA, cutting tall ones into slices a GPU can draw.

use image::imageops::FilterType;
use tokio::sync::Semaphore;

use crate::error::{MangaError, Result};

/// The largest texture every graphics card can draw.
pub const MAX_TEXTURE_DIM: u32 = 4096;

/// Pages decoded at once.
const CONCURRENCY: usize = 4;

/// A decoded page, or one vertical slice of a tall page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedPage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes `bytes` into slices at most `max_dim` pixels wide and high.
pub fn decode_and_slice(bytes: &[u8], max_dim: u32) -> Result<Vec<DecodedPage>> {
    let mut image = image::load_from_memory(bytes).map_err(|e| MangaError::Image(e.to_string()))?;
    if image.width() > max_dim {
        let height = (u64::from(image.height()) * u64::from(max_dim) / u64::from(image.width()))
            .max(1) as u32;
        image = image.resize_exact(max_dim, height, FilterType::Triangle);
    }
    let rgba = image.to_rgba8();
    let width = rgba.width();
    let slice_bytes = width as usize * 4 * max_dim as usize;
    if slice_bytes == 0 {
        return Ok(Vec::new());
    }
    Ok(rgba
        .into_raw()
        .chunks(slice_bytes)
        .map(|slice| DecodedPage {
            width,
            height: (slice.len() / (width as usize * 4)) as u32,
            rgba: slice.to_vec(),
        })
        .collect())
}

/// Decodes on worker threads, a few pages at a time.
#[derive(Debug)]
pub struct DecodePool(Semaphore);

impl Default for DecodePool {
    fn default() -> Self {
        Self(Semaphore::new(CONCURRENCY))
    }
}

impl DecodePool {
    pub async fn decode(&self, bytes: Vec<u8>) -> Result<Vec<DecodedPage>> {
        let failed = |e: String| MangaError::Image(e);
        let _permit = self.0.acquire().await.map_err(|e| failed(e.to_string()))?;
        tokio::task::spawn_blocking(move || decode_and_slice(&bytes, MAX_TEXTURE_DIM))
            .await
            .map_err(|e| failed(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn png(width: u32, height: u32, color: impl Fn(u32) -> [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_fn(width, height, |_, y| Rgba(color(y)));
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn slices_tall_pages() {
        let bytes = png(16, 10_000, |y| [(y / 4096) as u8, 0, 0, 255]);
        let slices = decode_and_slice(&bytes, MAX_TEXTURE_DIM).unwrap();
        let heights: Vec<u32> = slices.iter().map(|s| s.height).collect();
        assert_eq!(heights, [4096, 4096, 1808]);
        for (i, slice) in slices.iter().enumerate() {
            assert_eq!(slice.width, 16);
            assert_eq!(slice.rgba[..4], [i as u8, 0, 0, 255]);
        }
    }

    #[test]
    fn shrinks_wide_pages() {
        let slices = decode_and_slice(&png(200, 100, |_| [9; 4]), 50).unwrap();
        assert_eq!(slices.len(), 1);
        assert_eq!((slices[0].width, slices[0].height), (50, 25));
    }

    #[test]
    fn rejects_broken_images() {
        assert!(decode_and_slice(b"not an image", 50).is_err());
    }
}
