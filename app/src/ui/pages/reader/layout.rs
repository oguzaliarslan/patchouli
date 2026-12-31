//! Pure layout maths for the reader: spreads, fit scaling and the
//! virtualized long strip. Kept free of widgets so it can be tested.

use std::ops::Range;

use crate::manga::{FitMode, ReadingMode};

/// A page's natural size in pixels: `(width, height)`.
pub type Dim = (f32, f32);

/// Width / height assumed for pages whose size isn't known yet.
pub const DEFAULT_ASPECT: f32 = 0.7;

/// Width assumed for pages whose size isn't known yet.
const DEFAULT_WIDTH: f32 = 800.0;

/// The widest a long strip gets when it isn't fitted to the window's width.
pub const STRIP_MAX_WIDTH: f32 = 900.0;

/// Fallback size for a page of unknown size, shaped like the pages already known.
pub fn estimate(dims: &[Option<Dim>]) -> Dim {
    let (sum, count) = dims
        .iter()
        .flatten()
        .filter(|(w, h)| *w > 0.0 && *h > 0.0)
        .fold((0.0, 0usize), |(sum, n), (w, h)| (sum + w / h, n + 1));
    let aspect = if count == 0 {
        DEFAULT_ASPECT
    } else {
        sum / count as f32
    };
    (DEFAULT_WIDTH, DEFAULT_WIDTH / aspect.max(0.01))
}

/// Every page's size, with unknown ones estimated.
pub fn resolve(dims: &[Option<Dim>]) -> Vec<Dim> {
    let fallback = estimate(dims);
    dims.iter()
        .map(|d| d.filter(|(w, h)| *w > 0.0 && *h > 0.0).unwrap_or(fallback))
        .collect()
}

/// Groups pages into what one screen shows, in reading order. Double modes
/// pair pages, keeping wide (double-spread) pages and, with `offset_cover`,
/// the cover on their own.
pub fn spreads(dims: &[Option<Dim>], mode: ReadingMode, offset_cover: bool) -> Vec<Vec<usize>> {
    let n = dims.len();
    if !mode.is_double() {
        return (0..n).map(|i| vec![i]).collect();
    }
    let wide = |i: usize| dims[i].is_some_and(|(w, h)| w > h);
    let mut out = Vec::new();
    let mut i = 0;
    if offset_cover && n > 0 {
        out.push(vec![0]);
        i = 1;
    }
    while i < n {
        if wide(i) || i + 1 >= n || wide(i + 1) {
            out.push(vec![i]);
            i += 1;
        } else {
            out.push(vec![i, i + 1]);
            i += 2;
        }
    }
    out
}

/// The spread holding `page`.
pub fn spread_of(spreads: &[Vec<usize>], page: usize) -> usize {
    spreads
        .iter()
        .position(|s| s.contains(&page))
        .unwrap_or_else(|| spreads.len().saturating_sub(1))
}

/// The height pages shown side by side get, so together they fit `view`.
pub fn spread_height(dims: &[Dim], fit: FitMode, view: (f32, f32)) -> f32 {
    let aspect: f32 = dims
        .iter()
        .map(|&(w, h)| w / h.max(1.0))
        .sum::<f32>()
        .max(0.01);
    let natural = dims.iter().map(|d| d.1).fold(0.0, f32::max);
    let (vw, vh) = view;
    let height = match fit {
        FitMode::Width => vw / aspect,
        FitMode::Height => vh,
        FitMode::Both => vh.min(vw / aspect),
        FitMode::Original => natural,
    };
    height.max(1.0)
}

/// How wide a page is drawn in the long strip.
pub fn strip_width(dim: Dim, fit: FitMode, view_width: f32) -> f32 {
    match fit {
        FitMode::Width => view_width,
        FitMode::Original => dim.0,
        FitMode::Height | FitMode::Both => view_width.min(STRIP_MAX_WIDTH),
    }
    .max(1.0)
}

/// Each page's drawn `(width, height)` in the long strip.
pub fn strip_sizes(dims: &[Dim], fit: FitMode, view_width: f32) -> Vec<Dim> {
    dims.iter()
        .map(|&d| {
            let w = strip_width(d, fit, view_width);
            (w, d.1 * w / d.0.max(1.0))
        })
        .collect()
}

/// Where page `page` starts in the long strip.
pub fn offset_of(sizes: &[Dim], page: usize) -> f32 {
    sizes.iter().take(page).map(|s| s.1).sum()
}

/// The page at height `y` of the long strip.
pub fn page_at(sizes: &[Dim], y: f32) -> usize {
    let mut top = 0.0;
    for (i, s) in sizes.iter().enumerate() {
        top += s.1;
        if y < top {
            return i;
        }
    }
    sizes.len().saturating_sub(1)
}

/// The page being read in the long strip: the one across the middle of the
/// view, or the last once the bottom is reached.
pub fn strip_current(sizes: &[Dim], y: f32, view_height: f32) -> usize {
    let total: f32 = sizes.iter().map(|s| s.1).sum();
    if y + view_height >= total - 2.0 {
        return sizes.len().saturating_sub(1);
    }
    page_at(sizes, y + view_height / 2.0)
}

/// The pages of the long strip worth building, with the space above and below.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub pages: Range<usize>,
    pub above: f32,
    pub below: f32,
}

/// The pages near the view (one screen of overscan above, two below).
pub fn strip_window(sizes: &[Dim], y: f32, view_height: f32) -> Window {
    let from = (y - view_height).max(0.0);
    let to = y + view_height * 2.0;
    let mut top = 0.0;
    let mut first = None;
    let mut end = 0;
    let mut above = 0.0;
    for (i, s) in sizes.iter().enumerate() {
        let bottom = top + s.1;
        if bottom > from && top < to {
            if first.is_none() {
                first = Some(i);
                above = top;
            }
            end = i + 1;
        }
        top = bottom;
    }
    let total = top;
    let Some(first) = first else {
        // Past the end: show the last page.
        let last = sizes.len().saturating_sub(1);
        let above = offset_of(sizes, last);
        return Window {
            pages: last..sizes.len(),
            above,
            below: 0.0,
        };
    };
    let shown: f32 = sizes[first..end].iter().map(|s| s.1).sum();
    Window {
        pages: first..end,
        above,
        below: (total - above - shown).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_mode_shows_one_page_each() {
        let dims = vec![None; 3];
        assert_eq!(
            spreads(&dims, ReadingMode::Single, true),
            vec![vec![0], vec![1], vec![2]]
        );
    }

    #[test]
    fn double_mode_pairs_with_cover_and_wide_pages() {
        let tall = Some((700.0, 1000.0));
        let wide = Some((1400.0, 1000.0));
        let dims = vec![tall, tall, tall, wide, tall, tall, tall];
        assert_eq!(
            spreads(&dims, ReadingMode::DoubleRtl, true),
            vec![vec![0], vec![1, 2], vec![3], vec![4, 5], vec![6]]
        );
        assert_eq!(
            spreads(&dims, ReadingMode::DoubleLtr, false),
            vec![vec![0, 1], vec![2], vec![3], vec![4, 5], vec![6]]
        );
        let s = spreads(&dims, ReadingMode::DoubleLtr, false);
        assert_eq!(spread_of(&s, 5), 3);
    }

    #[test]
    fn fit_modes_scale_spreads() {
        let page = [(1000.0, 2000.0)];
        assert_eq!(spread_height(&page, FitMode::Height, (800.0, 600.0)), 600.0);
        assert_eq!(spread_height(&page, FitMode::Width, (800.0, 600.0)), 1600.0);
        assert_eq!(spread_height(&page, FitMode::Both, (800.0, 600.0)), 600.0);
        assert_eq!(
            spread_height(&page, FitMode::Original, (800.0, 600.0)),
            2000.0
        );
        let pair = [(1000.0, 2000.0), (1000.0, 2000.0)];
        assert_eq!(spread_height(&pair, FitMode::Both, (800.0, 2000.0)), 800.0);
    }

    #[test]
    fn unknown_pages_take_the_known_shape() {
        let dims = vec![Some((400.0, 800.0)), None];
        assert_eq!(resolve(&dims)[1], (800.0, 1600.0));
    }

    #[test]
    fn strip_window_virtualizes() {
        let sizes = vec![(100.0, 1000.0); 20];
        let w = strip_window(&sizes, 5000.0, 1000.0);
        assert_eq!(w.pages, 4..7);
        assert_eq!(w.above, 4000.0);
        assert_eq!(w.below, 13000.0);
        assert_eq!(page_at(&sizes, 5500.0), 5);
        assert_eq!(strip_current(&sizes, 5000.0, 1000.0), 5);
        assert_eq!(strip_current(&sizes, 19000.0, 1000.0), 19);
        assert_eq!(offset_of(&sizes, 3), 3000.0);
        let past = strip_window(&sizes, 50_000.0, 1000.0);
        assert_eq!(past.pages, 19..20);
    }
}
