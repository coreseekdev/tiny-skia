//! Rough A/B benchmark: 4x4 super-sampled `fill_path` (default) versus the
//! analytic exact-coverage rasteriser, over a batch of circles and a complex
//! star path.
//!
//! Run with: `cargo run --release --example aa_bench`

use std::time::Instant;
use tiny_skia::*;

fn star(cx: f32, cy: f32, r: f32) -> Path {
    let mut pb = PathBuilder::new();
    let n = 9;
    for i in 0..(2 * n) {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / n as f32;
        let rad = if i % 2 == 0 { r } else { r * 0.42 };
        let x = cx + rad * ang.cos();
        let y = cy + rad * ang.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    pb.finish().unwrap()
}

fn bench(label: &str, paths: &[Path], pixmap: &mut Pixmap, paint: &Paint, exact: bool) -> f64 {
    // Warm up caches / branch predictors.
    for p in paths.iter().take(8) {
        if exact {
            pixmap.as_mut().fill_path_exact_aa(p, paint, FillRule::Winding, Transform::identity(), None);
        } else {
            pixmap.fill_path(p, paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    let t = Instant::now();
    for p in paths {
        if exact {
            pixmap.as_mut().fill_path_exact_aa(p, paint, FillRule::Winding, Transform::identity(), None);
        } else {
            pixmap.fill_path(p, paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("  {label:<10} {ms:8.2} ms");
    ms
}

fn main() {
    let w = 512u32;
    let h = 512u32;

    let mut paint = Paint::default();
    paint.set_color_rgba8(20, 90, 200, 255);
    paint.anti_alias = true;

    let circles: Vec<Path> = (0..1000)
        .map(|i| {
            let x = 20.0 + (i % 40) as f32 * 12.0 + ((i * 7) % 11) as f32 * 0.37;
            let y = 20.0 + (i / 40) as f32 * 18.0 + ((i * 5) % 13) as f32 * 0.41;
            let r = 3.0 + ((i * 3) % 9) as f32 * 0.6;
            PathBuilder::from_circle(x, y, r).unwrap()
        })
        .collect();

    let stars: Vec<Path> = (0..1000)
        .map(|i| {
            let x = 20.0 + (i % 25) as f32 * 20.0 + ((i * 3) % 7) as f32 * 0.5;
            let y = 20.0 + (i / 25) as f32 * 12.0;
            star(x, y, 5.0 + (i % 13) as f32 * 0.4)
        })
        .collect();

    let mut pixmap = Pixmap::new(w, h).unwrap();

    println!("1000 circles (512x512):");
    let a = bench("path_aa", &circles, &mut pixmap, &paint, false);
    let b = bench("exact_aa", &circles, &mut pixmap, &paint, true);
    println!("  ratio exact/path = {:.2}x", b / a);

    println!("1000 stars (512x512):");
    let a = bench("path_aa", &stars, &mut pixmap, &paint, false);
    let b = bench("exact_aa", &stars, &mut pixmap, &paint, true);
    println!("  ratio exact/path = {:.2}x", b / a);
}
