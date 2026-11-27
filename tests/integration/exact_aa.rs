use tiny_skia::*;

fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y0);
    pb.line_to(x1, y1);
    pb.line_to(x0, y1);
    pb.close();
    pb.finish().unwrap()
}

fn alpha_at(pixmap: &Pixmap, x: u32, y: u32) -> u8 {
    let idx = (y * pixmap.width() + x) as usize * BYTES_PER_PIXEL as usize;
    pixmap.data()[idx + 3]
}

fn draw(path: &Path, rule: FillRule, w: u32, h: u32) -> Pixmap {
    let mut paint = Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;

    let mut pixmap = Pixmap::new(w, h).unwrap();
    pixmap.as_mut().fill_path_exact_aa(path, &paint, rule, Transform::identity(), None);
    pixmap
}

#[test]
fn fractional_rect_through_pixmap() {
    let pixmap = draw(&rect_path(10.3, 10.7, 60.9, 70.1), FillRule::Winding, 80, 80);

    assert_eq!(alpha_at(&pixmap, 30, 30), 255);

    let near = |a: u8, expected: f64| {
        let got = f64::from(a) / 255.0;
        assert!((got - expected).abs() <= 1.0 / 255.0 + 1e-9, "alpha {a} vs {expected}");
    };
    near(alpha_at(&pixmap, 10, 30), 0.7);
    near(alpha_at(&pixmap, 30, 10), 0.3);
    near(alpha_at(&pixmap, 30, 70), 0.1);
    near(alpha_at(&pixmap, 60, 30), 0.9);

    assert_eq!(alpha_at(&pixmap, 9, 30), 0);
    assert_eq!(alpha_at(&pixmap, 61, 30), 0);
}

#[test]
fn even_odd_hole_through_pixmap() {
    let mut pb = PathBuilder::new();
    pb.push_rect(Rect::from_ltrb(5.0, 5.0, 25.0, 25.0).unwrap());
    pb.push_rect(Rect::from_ltrb(15.0, 15.0, 35.0, 35.0).unwrap());
    let path = pb.finish().unwrap();

    let nonzero = draw(&path, FillRule::Winding, 45, 45);
    let even_odd = draw(&path, FillRule::EvenOdd, 45, 45);

    assert_eq!(alpha_at(&nonzero, 20, 20), 255);
    assert_eq!(alpha_at(&even_odd, 20, 20), 0);
    assert_eq!(alpha_at(&nonzero, 7, 7), 255);
    assert_eq!(alpha_at(&even_odd, 7, 7), 255);
}
