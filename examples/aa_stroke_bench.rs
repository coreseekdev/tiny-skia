//! Rough A/B benchmark for stroking: 4x4 super-sampled outline fill versus the
//! analytic exact-coverage rasteriser, plus the clip-mask path.
//!
//! Run with: cargo run --release --example aa_stroke_bench

use std::time::Instant;
use tiny_skia::*;

fn zigzag(cx: f32, cy: f32, r: f32) -> Path {
    let mut pb = PathBuilder::new();
    let n = 7;
    for i in 0..=n {
        let ang = i as f32 * std::f32::consts::PI / n as f32;
        let rad = if i % 2 == 0 { r } else { r * 0.55 };
        let x = cx + rad * ang.cos();
        let y = cy + rad * ang.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.finish().unwrap()
}

fn bench_stroke(
    label: &str,
    paths: &[Path],
    stroke: &Stroke,
    pixmap: &mut Pixmap,
    paint: &Paint,
    exact: bool,
) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let t = Instant::now();
        for p in paths {
            if exact {
                pixmap
                    .as_mut()
                    .stroke_path_exact_aa(p, paint, stroke, Transform::identity(), None);
            } else {
                pixmap
                    .as_mut()
                    .stroke_path(p, paint, stroke, Transform::identity(), None);
            }
        }
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("  {label:<10} {best:8.2} ms (best of 5)");
    best
}

fn bench_mask(label: &str, paths: &[Path], mask: &mut Mask, exact: bool) -> f64 {
    let mut best = f64::INFINITY;
    for _ in 0..5 {
        let t = Instant::now();
        for p in paths {
            if exact {
                mask.fill_path_exact_aa(p, FillRule::Winding, true, Transform::identity());
            } else {
                mask.fill_path(p, FillRule::Winding, true, Transform::identity());
            }
        }
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("  {label:<10} {best:8.2} ms (best of 5)");
    best
}

fn main() {
    let w = 512u32;
    let h = 512u32;

    let mut paint = Paint::default();
    paint.set_color_rgba8(20, 90, 200, 255);
    paint.anti_alias = true;

    let paths: Vec<Path> = (0..1000)
        .map(|i| {
            let x = 20.0 + (i % 20) as f32 * 24.0 + ((i * 7) % 11) as f32 * 0.37;
            let y = 20.0 + (i / 20) as f32 * 9.0 + ((i * 5) % 13) as f32 * 0.41;
            zigzag(x, y, 6.0 + ((i * 3) % 9) as f32 * 0.6)
        })
        .collect();

    let stroke = Stroke {
        width: 2.0,
        ..Stroke::default()
    };

    let mut pixmap = Pixmap::new(w, h).unwrap();
    println!("1000 stroked zigzags, width 2 (512x512):");
    let a = bench_stroke("path_aa", &paths, &stroke, &mut pixmap, &paint, false);
    let b = bench_stroke("exact_aa", &paths, &stroke, &mut pixmap, &paint, true);
    println!("  ratio exact/path = {:.2}x", b / a);

    let mut mask = Mask::new(w, h).unwrap();
    println!("1000 clip-mask fills (512x512):");
    let a = bench_mask("path_aa", &paths, &mut mask, false);
    let b = bench_mask("exact_aa", &paths, &mut mask, true);
    println!("  ratio exact/path = {:.2}x", b / a);
}
