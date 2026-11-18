// Analytic exact-coverage scan converter for glyph fills.
//
// Mirrors the coverage math of pdfium's FreeType rasteriser (ftgrays):
// per scanline, the winding integral of every pixel column is computed
// exactly from the (sub-pixel) edge geometry — no supersampling, no
// 16-level quantisation.  Edges are flattened line segments in 1/64
// subpixel units; the winding-weighted overlap of each edge with each
// pixel column integrates directly into that pixel's alpha.
//
// The output interface matches `path_aa`: per row, an alpha array plus
// its RLE encoding, fed to `Blitter::blit_anti_h`.

use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU16;
use crate::alpha_runs::AlphaRun;
use crate::blitter::Blitter;
use crate::{FillRule, Path};
use crate::geom::ScreenIntRect;
use tiny_skia_path::PathSegment;

const SUBPIX: f64 = 64.0;
const FLATNESS: f64 = 0.2;

#[derive(Clone, Copy)]
struct Seg {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

fn seg_flat(x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> bool {
    let chord = ((x2 - x0) * (x2 - x0) + (y2 - y0) * (y2 - y0)).sqrt();
    if chord < 1e-6 {
        return true;
    }
    ((x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)).abs() / chord <= FLATNESS
}

fn flatten_path(path: &Path, scale: f64, tx: f64, ty: f64) -> Vec<Seg> {
    let mut segs: Vec<Seg> = Vec::new();
    let mut last = (0.0f64, 0.0f64);
    let mut first = (0.0f64, 0.0f64);
    let mut have_first = false;

    fn push_quad(
        segs: &mut Vec<Seg>,
        depth: u32,
        x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64,
    ) {
        if depth == 0 || seg_flat(x0, y0, x1, y1, x2, y2) {
            segs.push(Seg { x0, y0, x1: x2, y1: y2 });
            return;
        }
        let (xm, ym) = ((x0 + 2.0 * x1 + x2) / 4.0, (y0 + 2.0 * y1 + y2) / 4.0);
        push_quad(segs, depth - 1, x0, y0, xm, ym, (x1 + x2) / 2.0, (y1 + y2) / 2.0);
        push_quad(segs, depth - 1, (x1 + x2) / 2.0, (y1 + y2) / 2.0, x2, y2, x2, y2);
    }

    fn push_cubic(
        segs: &mut Vec<Seg>,
        depth: u32,
        x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64,
    ) {
        if depth == 0 || (seg_flat(x0, y0, x3, y3, x2, y2) && seg_flat(x0, y0, x2, y2, x1, y1)) {
            segs.push(Seg { x0, y0, x1: x3, y1: y3 });
            return;
        }
        let (xa, ya) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (xb, yb) = ((x1 + 2.0 * x2 + x3) / 4.0, (y1 + 2.0 * y2 + y3) / 4.0);
        let (xc, yc) = ((x2 + x3) / 2.0, (y2 + y3) / 2.0);
        let (xm, ym) = ((xa + xb) / 2.0, (ya + yb) / 2.0);
        let (xn, yn) = ((xb + xc) / 2.0, (yb + yc) / 2.0);
        let (xe, ye) = ((xm + xn) / 2.0, (ym + yn) / 2.0);
        push_cubic(segs, depth - 1, x0, y0, xa, ya, xm, ym, xe, ye);
        push_cubic(segs, depth - 1, xe, ye, xn, yn, xc, yc, x3, y3);
    }

    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                last = (
                    (tx + (f64::from(p.x)) * scale),
                    (ty + (f64::from(p.y)) * scale),
                );
                first = last;
                have_first = true;
            }
            PathSegment::LineTo(p) => {
                let (x, y) = (
                    tx + f64::from(p.x) * scale,
                    ty + f64::from(p.y) * scale,
                );
                segs.push(Seg {
                    x0: last.0 * SUBPIX,
                    y0: last.1 * SUBPIX,
                    x1: x * SUBPIX,
                    y1: y * SUBPIX,
                });
                last = (x, y);
            }
            PathSegment::QuadTo(c, p) => {
                let (x0, y0) = (last.0 * SUBPIX, last.1 * SUBPIX);
                let (x1, y1) = (
                    (tx + f64::from(c.x) * scale) * SUBPIX,
                    (ty + f64::from(c.y) * scale) * SUBPIX,
                );
                let (x2, y2) = (
                    (tx + f64::from(p.x) * scale) * SUBPIX,
                    (ty + f64::from(p.y) * scale) * SUBPIX,
                );
                push_quad(&mut segs, 16, x0, y0, x1, y1, x2, y2);
                last = (x2, y2);
            }
            PathSegment::CubicTo(c0, c1, to) => {
                let (x0, y0) = (last.0 * SUBPIX, last.1 * SUBPIX);
                let (x1, y1) = (
                    (tx + f64::from(c0.x) * scale) * SUBPIX,
                    (ty + f64::from(c0.y) * scale) * SUBPIX,
                );
                let (x2, y2) = (
                    (tx + f64::from(c1.x) * scale) * SUBPIX,
                    (ty + f64::from(c1.y) * scale) * SUBPIX,
                );
                let (x3, y3) = (
                    (tx + f64::from(to.x) * scale) * SUBPIX,
                    (ty + f64::from(to.y) * scale) * SUBPIX,
                );
                push_cubic(&mut segs, 16, x0, y0, x1, y1, x2, y2, x3, y3);
                last = (x3, y3);
            }
            PathSegment::Close => {
                if have_first {
                    segs.push(Seg {
                        x0: last.0 * SUBPIX,
                        y0: last.1 * SUBPIX,
                        x1: first.0 * SUBPIX,
                        y1: first.1 * SUBPIX,
                    });
                    last = first;
                }
            }
        }
    }

    segs
}

/// Exact-coverage anti-aliased fill of a device-space path.
///
/// `transform` maps the path to the device pixel grid; `clip` bounds the
/// drawing.  Every pixel's alpha is the winding-weighted covered fraction,
/// computed exactly from the 1/64-subpixel geometry (the winding integral
/// per pixel column over the pixel row — no supersampling).
pub fn fill_path(
    path: &Path,
    fill_rule: FillRule,
    transform: tiny_skia_path::Transform,
    clip: &ScreenIntRect,
    blitter: &mut dyn Blitter,
) {
    // Flatten in DEVICE pixels (the transform maps user → device, y-down
    // as rendered), then scale to 1/64 subpixel units.
    let device = match path.clone().transform(transform) {
        Some(p) => p,
        None => return,
    };
    let scale = SUBPIX;

    let mut segs = flatten_path(&device, scale, 0.0, 0.0);
    segs.retain(|s| s.y0 != s.y1);
    if segs.is_empty() {
        return;
    }

    let left = f64::from(clip.left()) * SUBPIX;
    let right = f64::from(clip.right()) * SUBPIX;
    let top = clip.top();
    let bottom = clip.bottom();
    let width = clip.width() as usize;

    let mut coverage = vec![0.0f64; width + 2];
    let mut alpha = vec![0u8; width + 1];
    let mut runs: Vec<AlphaRun> = vec![None; width + 1];

    let mut row = top;
    while row < bottom {
        let row_y0 = f64::from(row) * SUBPIX;
        let row_y1 = f64::from(row + 1) * SUBPIX;

        for cell in coverage[..width].iter_mut() {
            *cell = 0.0;
        }

        // Collect the row-clipped segments with their x endpoints.
        let mut pieces: Vec<(f64, f64, i32)> = Vec::new();
        for seg in &segs {
            let y0 = row_y0.max(seg.y0.min(seg.y1));
            let y1 = row_y1.min(seg.y0.max(seg.y1));
            if y1 <= y0 {
                continue;
            }
            let t0 = (y0 - seg.y0) / (seg.y1 - seg.y0);
            let t1 = (y1 - seg.y0) / (seg.y1 - seg.y0);
            let xa = seg.x0 + (seg.x1 - seg.x0) * t0;
            let xb = seg.x0 + (seg.x1 - seg.x0) * t1;
            let dir: i32 = if seg.y1 > seg.y0 { 1 } else { -1 };
            let (x_lo, x_hi) = if xa <= xb { (xa, xb) } else { (xb, xa) };
            if x_hi <= left || x_lo >= right {
                continue; // fully outside the clip's x-range
            }
            pieces.push((xa, xb, dir));
            let _ = (x_lo, x_hi);
        }

        // Sweep the pieces left-to-right by their boundary events,
        // integrating the winding-weighted covered width per pixel column.
        let mut events: Vec<(f64, i32)> = Vec::with_capacity(pieces.len() * 2);
        for &(x_start, x_end, dir) in &pieces {
            let (x_a, x_b) = if x_start <= x_end {
                (x_start, x_end)
            } else {
                (x_end, x_start)
            };
            events.push((x_a, dir));
            events.push((x_b, -dir));
        }
        events.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut winding = 0i32;
        let mut x_cursor = left;
        for &(x_event, dir) in &events {
            // The interval [x_cursor, x_event) carries the current winding.
            let xa = x_cursor.max(left);
            let xb = x_event.min(right);
            if xb > xa && winding != 0 {
                let w = f64::from(winding);
                let mut col = ((xa - left) / SUBPIX).floor() as usize;
                let col_end_px = ((xb - left) / SUBPIX).ceil() as usize;
                let mut cursor = xa;
                while col < col_end_px && col < width {
                    let col_lo = left + f64::from(col as u32) * SUBPIX;
                    let col_hi = col_lo + SUBPIX;
                    let seg_end = xb.min(col_hi);
                    if seg_end > cursor {
                        coverage[col] += w * (seg_end - cursor);
                        cursor = seg_end;
                    }
                    if cursor >= xb {
                        break;
                    }
                    col += 1;
                    cursor = col_lo;
                }
            }
            winding += dir;
            if x_event > x_cursor {
                x_cursor = x_event;
            }
        }

        // Alpha per column: the winding-weighted covered width (1/64
        // units) → 0..255.
        let even_odd = fill_rule == FillRule::EvenOdd;
        let mut any = false;
        for col in 0..width {
            let cover = coverage[col];
            let alpha_value = if even_odd {
                // Even-odd: the integral alternates sign with the winding
                // parity; take the magnitude of the covered fraction.
                let parity = if cover < 0.0 { -1.0 } else { 1.0 };
                (cover.abs() * parity * 255.0 / SUBPIX).round()
            } else {
                (cover.abs() * 255.0 / SUBPIX).round()
            };
            alpha[col] = alpha_value.min(255.0) as u8;
            any |= alpha[col] != 0;
        }

        if any {
            // RLE-encode the alpha row and blit it.
            runs[..=width].iter_mut().for_each(|r| *r = None);
            let mut idx = 0usize;
            let mut pos = 0usize;
            while pos < width {
                let value = alpha[pos];
                let mut run_len = 1usize;
                while pos + run_len < width && alpha[pos + run_len] == value {
                    run_len += 1;
                }
                runs[idx] = NonZeroU16::new(run_len.min(65535) as u16);
                idx += run_len;
                pos += run_len;
            }
            let mut aa: Vec<u8> = alpha[..width].to_vec();
            aa.push(0);
            blitter.blit_anti_h(f64::from(clip.left()) as u32, row, &mut aa, &mut runs[..=width]);
        }

        row += 1;
    }
}
