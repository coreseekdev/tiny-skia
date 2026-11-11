use tiny_skia::*;

fn main() {
    std::env::set_var("TINY_SKIA_DEBUG_GRADIENT", "1");
    let mut pixmap = Pixmap::new(100, 100).unwrap();

    // Simple gradient: start=(0,50) end=(100,50), 2 stops red→blue
    // At pixel (0,50), t should be 0.0 (red)
    // At pixel (99,50), t should be ~1.0 (blue)
    let stops = vec![
        GradientStop::new(0.0, Color::from_rgba(1.0, 0.0, 0.0, 1.0).unwrap()),
        GradientStop::new(1.0, Color::from_rgba(0.0, 0.0, 1.0, 1.0).unwrap()),
    ];
    let gradient = LinearGradient::new(
        Point::from_xy(0.0, 50.0),
        Point::from_xy(100.0, 50.0),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    let paint = Paint {
        shader: gradient,
        ..Paint::default()
    };
    let path = PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 100.0, 100.0).unwrap());
    // Fill with a Y-flip transform
    let transform = Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 100.0);
    pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);

    // Print the pixels
    for x in [0, 25, 50, 75, 99] {
        if let Some(pixel) = pixmap.pixel(x, 50) {
            println!(
                "pixel({},50): r={} g={} b={}",
                x,
                pixel.red(),
                pixel.green(),
                pixel.blue()
            );
        }
    }
}
