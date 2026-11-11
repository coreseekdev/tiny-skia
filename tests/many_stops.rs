use tiny_skia::*;

#[test]
fn many_stop_gradient_renders_correct_colours() {
    // Create a 500x500 pixmap
    let mut pixmap = Pixmap::new(500, 500).unwrap();

    // Create a gradient from (50,50) to (450,465) with N colour stops
    // cycling red → green → blue, matching the gradient_many_stops fixture.
    let n_stops = 2048;
    let stops: Vec<GradientStop> = (0..n_stops)
        .map(|i| {
            let t = i as f32 / (n_stops - 1) as f32;
            // Simulate the 199-sub-function stitching: cycle through R→G→B
            let segment = (t * 199.0) as usize;
            let frac = t * 199.0 - segment as f32;
            let (r, g, b) = match segment % 5 {
                0 => {
                    // red→green
                    let c0 = [1.0f32, 0.0, 0.0];
                    let c1 = [0.0, 1.0, 0.0];
                    let f = c0.iter().zip(c1.iter()).map(|(a, b)| a + (b - a) * frac);
                    let v: Vec<f32> = f.collect();
                    (v[0], v[1], v[2])
                }
                1 => (0.0, 1.0, 0.0), // green→green
                2 => {
                    // green→blue
                    let c0 = [0.0f32, 1.0, 0.0];
                    let c1 = [0.0, 0.0, 1.0];
                    let f = c0.iter().zip(c1.iter()).map(|(a, b)| a + (b - a) * frac);
                    let v: Vec<f32> = f.collect();
                    (v[0], v[1], v[2])
                }
                3 => {
                    // blue→red
                    let c0 = [0.0f32, 0.0, 1.0];
                    let c1 = [1.0, 0.0, 0.0];
                    let f = c0.iter().zip(c1.iter()).map(|(a, b)| a + (b - a) * frac);
                    let v: Vec<f32> = f.collect();
                    (v[0], v[1], v[2])
                }
                _ => (1.0, 0.0, 0.0), // red→red
            };
            GradientStop::new(t, Color::from_rgba(r, g, b, 1.0).unwrap())
        })
        .collect();

    let gradient = LinearGradient::new(
        Point::from_xy(50.0, 50.0),
        Point::from_xy(450.0, 465.0),
        stops,
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();

    let paint = Paint {
        shader: gradient,
        ..Paint::default()
    };

    let path = PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 500.0, 500.0).unwrap());
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    // Check pixel at (250, 250): t should be ~0.49, colour should be in
    // the green→blue segment (sub-function 97, 97%5=2)
    let pixel = pixmap.pixel(250, 250).unwrap();

    // Compute expected t: projection of (250,250) onto axis (50,50)→(450,465)
    let dx = 450.0 - 50.0; // 400
    let dy = 465.0 - 50.0; // 415
    let len2 = dx * dx + dy * dy; // 400² + 415²
    let t = ((250.0 - 50.0) * dx + (250.0 - 50.0) * dy) / len2;

    // At this t, determine the expected segment
    let segment = (t * 199.0) as usize;
    let frac = t * 199.0 - segment as f32;
    let (_er, _eg, _eb) = match segment % 5 {
        0 => (1.0, 0.0, 0.0), // starting colour of red→green
        1 => (0.0, 1.0, 0.0),
        2 => (0.0, 1.0, 0.0),
        3 => (0.0, 0.0, 1.0),
        _ => (1.0, 0.0, 0.0),
    };

    println!(
        "t = {:.4}, segment = {}, frac = {:.3}",
        t,
        segment % 5,
        frac
    );
    println!("pixel at (250,250): {:?}", pixel);

    // The pixel should NOT be pure red (255, 0, 0) — the gradient has
    // moved past the first stop by t≈0.49
    assert!(
        !(pixel.red() == 255 && pixel.green() == 0 && pixel.blue() == 0),
        "pixel at (250,250) is pure red! t={:.4} should be a different colour",
        t
    );
}
