use tiny_skia::*;

fn line_path(points: &[(f32, f32)]) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for p in &points[1..] {
        pb.line_to(p.0, p.1);
    }
    pb.finish().unwrap()
}

fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y0);
    pb.line_to(x1, y1);
    pb.line_to(x0, y1);
    pb.close();
    pb.finish().unwrap()
}

fn paint() -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;
    paint
}

fn alpha_at(pixmap: &Pixmap, x: u32, y: u32) -> u8 {
    let idx = (y * pixmap.width() + x) as usize * BYTES_PER_PIXEL as usize;
    pixmap.data()[idx + 3]
}

fn stroke(path: &Path, width: f32, w: u32, h: u32) -> Pixmap {
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    let mut pixmap = Pixmap::new(w, h).unwrap();
    pixmap
        .as_mut()
        .stroke_path_exact_aa(path, &paint(), &stroke, Transform::identity(), None);
    pixmap
}

// Exact area of the unit square [x, x+1] x [y, y+1] covered by the convex
// polygon poly, by Sutherland-Hodgman clipping.  An independent analytic
// reference for the rasteriser's per-pixel coverage.
fn square_polygon_area(poly: &[(f64, f64)], x: f64, y: f64) -> f64 {
    let mut pts = poly.to_vec();
    let edges: [(f64, f64, f64); 4] = [
        (1.0, 0.0, -x),       // x >= x0
        (-1.0, 0.0, x + 1.0), // x <= x0 + 1
        (0.0, 1.0, -y),       // y >= y0
        (0.0, -1.0, y + 1.0), // y <= y0 + 1
    ];
    for (a, b, c) in edges {
        let inside = |p: (f64, f64)| a * p.0 + b * p.1 + c >= 0.0;
        let mut out = Vec::new();
        for i in 0..pts.len() {
            let cur = pts[i];
            let prev = pts[(i + pts.len() - 1) % pts.len()];
            if inside(cur) {
                if !inside(prev) {
                    out.push(intersect(prev, cur, a, b, c));
                }
                out.push(cur);
            } else if inside(prev) {
                out.push(intersect(prev, cur, a, b, c));
            }
        }
        pts = out;
        if pts.is_empty() {
            break;
        }
    }
    let mut area = 0.0;
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        area += p.0 * q.1 - q.0 * p.1;
    }
    (area * 0.5).abs()
}

fn intersect(p: (f64, f64), q: (f64, f64), a: f64, b: f64, c: f64) -> (f64, f64) {
    let dp = a * p.0 + b * p.1 + c;
    let dq = a * q.0 + b * q.1 + c;
    let t = dp / (dp - dq);
    (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t)
}

// Butt-capped band of a straight segment, widened by half the stroke width.
fn band(x0: f64, y0: f64, x1: f64, y1: f64, width: f64) -> Vec<(f64, f64)> {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt();
    let (nx, ny) = (-dy / len * width * 0.5, dx / len * width * 0.5);
    vec![
        (x0 + nx, y0 + ny),
        (x1 + nx, y1 + ny),
        (x1 - nx, y1 - ny),
        (x0 - nx, y0 - ny),
    ]
}

fn assert_area(alpha: u8, expected: f64) {
    let got = f64::from(alpha) / 255.0;
    assert!(
        (got - expected).abs() <= 1.0 / 255.0 + 1e-9,
        "alpha {alpha} -> {got}, expected area {expected}"
    );
}

#[test]
fn fractional_horizontal_2px_stroke() {
    // Band 19.3 .. 21.3; row 19 is 0.7 covered, row 21 is 0.3 covered.
    let path = line_path(&[(10.0, 20.3), (70.0, 20.3)]);
    let pixmap = stroke(&path, 2.0, 80, 40);

    assert_eq!(alpha_at(&pixmap, 40, 20), 255);
    assert_eq!(alpha_at(&pixmap, 40, 18), 0);
    assert_eq!(alpha_at(&pixmap, 40, 22), 0);

    // Row coverage: 0.7 at y=19, 1.0 at y=20, 0.3 at y=21.  The 8-bit alpha
    // must land within one level of the analytic area (half-way values like
    // 0.3*255 = 76.5 may round either way).
    for y in 19..=21u32 {
        let row_top = y as f64;
        let covered = (row_top + 1.0).min(21.3) - row_top.max(19.3);
        assert_area(alpha_at(&pixmap, 40, y), covered.clamp(0.0, 1.0));
    }
}

#[test]
fn fractional_diagonal_2px_stroke_matches_exact_area() {
    let (x0, y0, x1, y1) = (8.0f64, 10.0f64, 60.0f64, 40.0f64);
    let width = 2.0f64;
    let path = line_path(&[(x0 as f32, y0 as f32), (x1 as f32, y1 as f32)]);
    let pixmap = stroke(&path, width as f32, 72, 52);
    let poly = band(x0, y0, x1, y1, width);

    // Check every pixel of a window across the band against the exact polygon
    // area; the fractional ones are the interesting ones.
    let mut checked = 0;
    for y in 14..36u32 {
        for x in 20..40u32 {
            let expected = square_polygon_area(&poly, x as f64, y as f64);
            let got = alpha_at(&pixmap, x, y);
            assert!(
                (f64::from(got) / 255.0 - expected).abs() <= 1.5 / 255.0,
                "pixel ({x},{y}) alpha {got} vs area {expected}"
            );
            if expected > 0.02 && expected < 0.98 {
                checked += 1;
            }
        }
    }
    assert!(checked >= 30, "only {checked} fractional pixels sampled");
}

#[test]
fn stroke_center_is_opaque() {
    let path = line_path(&[(10.0, 20.3), (70.0, 20.3)]);
    let pixmap = stroke(&path, 2.0, 80, 40);
    for x in 20..60 {
        assert_eq!(alpha_at(&pixmap, x, 20), 255, "center row x={x}");
    }
}

#[test]
fn clip_mask_matches_fill_for_same_rectangle() {
    let path = rect_path(10.3, 10.7, 60.9, 70.1);

    let mut pixmap = Pixmap::new(80, 80).unwrap();
    pixmap.as_mut().fill_path_exact_aa(
        &path,
        &paint(),
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let mut mask = Mask::new(80, 80).unwrap();
    mask.fill_path_exact_aa(&path, FillRule::Winding, true, Transform::identity());

    let mut compared = 0;
    for y in 0..80usize {
        for x in 0..80usize {
            let fill = alpha_at(&pixmap, x as u32, y as u32);
            let clip = mask.data()[y * 80 + x];
            assert_eq!(fill, clip, "pixel ({x},{y})");
            if fill != 0 && fill != 255 {
                compared += 1;
            }
        }
    }
    assert!(compared > 50, "only {compared} fractional edge pixels");
}

#[test]
fn degenerate_strokes_paint_nothing() {
    let path = line_path(&[(5.0, 15.0), (25.0, 15.0)]);

    let mut pixmap = Pixmap::new(30, 30).unwrap();

    // An all-zero dash array cannot produce segments: nothing is painted.
    if let Some(dash) = StrokeDash::new(vec![0.0, 0.0], 0.0) {
        let stroke = Stroke {
            width: 2.0,
            dash: Some(dash),
            ..Stroke::default()
        };
        pixmap
            .as_mut()
            .stroke_path_exact_aa(&path, &paint(), &stroke, Transform::identity(), None);
        assert!(
            pixmap.data().iter().all(|b| *b == 0),
            "zero dash pattern painted"
        );
    }

    // A transform that collapses the geometry: the outline has no area and
    // the path cannot be transformed, so nothing may be painted.
    let stroke = Stroke {
        width: 2.0,
        ..Stroke::default()
    };
    let mut pixmap = Pixmap::new(30, 30).unwrap();
    pixmap.as_mut().stroke_path_exact_aa(
        &path,
        &paint(),
        &stroke,
        Transform::from_scale(0.0, 0.0),
        None,
    );
    assert!(pixmap.data().iter().all(|b| *b == 0));

    // Negated width is rejected up front.
    let negative = Stroke {
        width: -2.0,
        ..Stroke::default()
    };
    pixmap
        .as_mut()
        .stroke_path_exact_aa(&path, &paint(), &negative, Transform::identity(), None);
    assert!(pixmap.data().iter().all(|b| *b == 0));
}

#[test]
fn dashed_stroke_has_gaps_and_no_crash() {
    let path = line_path(&[(5.0, 15.3), (75.0, 15.3)]);
    let stroke = Stroke {
        width: 2.0,
        dash: StrokeDash::new(vec![8.0, 6.0], 0.0),
        ..Stroke::default()
    };
    let mut pixmap = Pixmap::new(80, 30).unwrap();
    pixmap
        .as_mut()
        .stroke_path_exact_aa(&path, &paint(), &stroke, Transform::identity(), None);

    // A dash covers the start and the gap leaves it empty.
    assert_eq!(alpha_at(&pixmap, 7, 15), 255);
    assert_eq!(alpha_at(&pixmap, 17, 15), 0);

    let painted = (0..30u32)
        .flat_map(|y| (0..80u32).map(move |x| (x, y)))
        .filter(|(x, y)| alpha_at(&pixmap, *x, *y) != 0)
        .count();
    assert!(painted > 0, "dashed stroke painted nothing");
    for x in 0..80u32 {
        for y in 0..30u32 {
            if alpha_at(&pixmap, x, y) != 0 {
                assert!((14..=16).contains(&y), "paint at ({x},{y}) outside band");
            }
        }
    }
}

#[test]
fn transform_is_applied_like_the_fill() {
    // A non-identity transform is applied to the path and the paint exactly
    // as fill_path_exact_aa does it: stroking the transformed path with an
    // identity transform must produce the same image.
    let path = line_path(&[(4.0, 6.0), (20.0, 9.0)]);
    let stroke = Stroke {
        width: 2.0,
        ..Stroke::default()
    };
    let transform = Transform::from_translate(10.3, 7.7).post_scale(1.7, 0.9);

    let mut direct = Pixmap::new(60, 40).unwrap();
    direct
        .as_mut()
        .stroke_path_exact_aa(&path, &paint(), &stroke, transform, None);

    // The outline is built in user space and then mapped by the CTM (that is
    // what pdfium does), so the reference is the transformed outline filled
    // with an identity transform.
    let res_scale = PathStroker::compute_resolution_scale(&transform);
    let outline = PathStroker::new().stroke(&path, &stroke, res_scale).unwrap();
    let device = outline.transform(transform).unwrap();
    let mut expected = Pixmap::new(60, 40).unwrap();
    expected.as_mut().fill_path_exact_aa(
        &device,
        &paint(),
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    assert_eq!(direct.data(), expected.data());
    assert!(direct.data().chunks(4).any(|px| px[3] != 0));
}

#[test]
fn hairline_stroke_unchanged_by_exact_entry_point() {
    let path = line_path(&[(5.0, 15.3), (75.0, 15.3)]);
    let stroke = Stroke {
        width: 0.4,
        ..Stroke::default()
    };
    let mut normal = Pixmap::new(80, 30).unwrap();
    normal
        .as_mut()
        .stroke_path(&path, &paint(), &stroke, Transform::identity(), None);
    let mut exact = Pixmap::new(80, 30).unwrap();
    exact
        .as_mut()
        .stroke_path_exact_aa(&path, &paint(), &stroke, Transform::identity(), None);
    assert_eq!(normal.data(), exact.data());
    assert!(exact.data().chunks(4).any(|px| px[3] != 0));
}
