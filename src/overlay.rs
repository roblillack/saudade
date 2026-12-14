//! Overlay windows (see [`WindowConfig::with_overlay`](crate::WindowConfig::with_overlay)):
//! what the backends that have to be told which part of a see-through window
//! takes the pointer — Wayland and X11 — work that out from.
//!
//! Windows and macOS need none of this: a fully transparent pixel of a
//! layered window, or of a non-opaque `NSWindow`, is no part of it for the
//! mouse to begin with.

use crate::geometry::Rect;

/// The part of a premultiplied `0xAARRGGBB` buffer of `w` × `h` device pixels
/// that has anything painted on it — every pixel whose alpha isn't zero — as
/// rectangles in surface units, at `raster` device pixels to one: an overlay's
/// input region, so that a click on what it leaves see-through goes through.
///
/// Rows are cut into runs of painted pixels, and a run of rows with the same
/// runs merges into one band of rectangles, so a handful of cards on an empty
/// display comes to a handful of rectangles, plus a few for any rounded
/// corners. Each one is widened out to whole surface units, so that nothing
/// painted is ever left out of it.
pub(crate) fn painted_region(pixels: &[u32], w: usize, h: usize, raster: f32) -> Vec<Rect> {
    let raster = raster.max(0.01);
    let mut rects = Vec::new();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    // The runs of the band being gathered, and the row it started on.
    let mut band: Vec<(usize, usize)> = Vec::new();
    let mut band_top = 0;
    let close = |band: &[(usize, usize)], top: usize, bottom: usize, rects: &mut Vec<Rect>| {
        let y0 = (top as f32 / raster).floor() as i32;
        let y1 = (bottom as f32 / raster).ceil() as i32;
        for &(x0, x1) in band {
            let sx0 = (x0 as f32 / raster).floor() as i32;
            let sx1 = (x1 as f32 / raster).ceil() as i32;
            rects.push(Rect::new(sx0, y0, sx1 - sx0, y1 - y0));
        }
    };
    for y in 0..=h {
        runs.clear();
        if y < h {
            let row = &pixels[y * w..(y + 1) * w];
            let mut x = 0;
            while x < w {
                if row[x] >> 24 == 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < w && row[x] >> 24 != 0 {
                    x += 1;
                }
                runs.push((start, x));
            }
        }
        if runs != band {
            close(&band, band_top, y, &mut rects);
            std::mem::swap(&mut band, &mut runs);
            band_top = y;
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: u32 = 0xff00_0000;

    fn buffer(w: usize, h: usize, painted: &[Rect]) -> Vec<u32> {
        let mut px = vec![0; w * h];
        for r in painted {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    px[y as usize * w + x as usize] = INK;
                }
            }
        }
        px
    }

    #[test]
    fn nothing_painted_is_no_region_at_all() {
        assert!(painted_region(&buffer(8, 8, &[]), 8, 8, 1.0).is_empty());
    }

    #[test]
    fn rectangles_come_back_as_painted() {
        let painted = [Rect::new(1, 1, 3, 2), Rect::new(5, 4, 2, 3)];
        let px = buffer(10, 10, &painted);
        assert_eq!(painted_region(&px, 10, 10, 1.0), painted.to_vec());
    }

    #[test]
    fn side_by_side_cards_share_a_band() {
        let painted = [Rect::new(0, 2, 2, 3), Rect::new(4, 2, 3, 3)];
        let px = buffer(8, 8, &painted);
        assert_eq!(painted_region(&px, 8, 8, 1.0), painted.to_vec());
    }

    #[test]
    fn a_faint_pixel_counts_as_painted() {
        let mut px = vec![0; 4 * 4];
        px[2 * 4 + 1] = 0x0100_0000;
        assert_eq!(painted_region(&px, 4, 4, 1.0), vec![Rect::new(1, 2, 1, 1)]);
    }

    #[test]
    fn surface_units_are_widened_to_cover_every_painted_pixel() {
        // At two device pixels to a unit, a card from 3 to 7 (exclusive) spans
        // units 1 to 4: 1.5 rounds down, 3.5 up.
        let px = buffer(10, 10, &[Rect::new(3, 3, 4, 4)]);
        assert_eq!(
            painted_region(&px, 10, 10, 2.0),
            vec![Rect::new(1, 1, 3, 3)]
        );
    }
}
