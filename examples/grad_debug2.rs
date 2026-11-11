use tiny_skia::*;

fn main() {
    std::env::set_var("TINY_SKIA_DEBUG_GRADIENT", "1");
    let mut pixmap = Pixmap::new(500, 500).unwrap();

    // Same setup as gradient_many_stops:
    // gradient axis (50,50)→(450,465), 199 sub-functions cycling
    let n_subs = 199;
    let mut stops: Vec<GradientStop> = Vec::new();
    // Generate 2048 stops by evaluating the stitching function
    for i in 0..=2047 {
        let t = i as f32 / 2047.0;
        let seg = ((t * n_subs as f32) as usize).min(n_subs - 1);
        let frac = t * n_subs as f32 - seg as f32;
        let (c0, c1): ([f64; 3], [f64; 3]) = match seg % 5 {
            0 => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            1 => ([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            2 => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            3 => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            _ => ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        };
        let r = (c0[0] + (c1[0] - c0[0]) * frac as f64) as f32;
        let g = (c0[1] + (c1[1] - c0[1]) * frac as f64) as f32;
        let b = (c0[2] + (c1[2] - c0[2]) * frac as f64) as f32;
        stops.push(GradientStop::new(
            t,
            Color::from_rgba(r, g, b, 1.0).unwrap(),
        ));
    }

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
    // Same transform as pdfium for this page: Y-flip
    let transform = Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 500.0);
    pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);

    // Sample along the gradient axis
    println!("Sampling at y=250 (device), gradient axis Y-up (50,50)→(450,465):");
    for x in [50, 100, 150, 200, 250, 300, 350, 400, 450] {
        // In device space with Y-flip, gradient start (50,50) maps to (50,450)
        // gradient end (450,465) maps to (450,35)
        let y_dev = 500 - 50; // near start
        if let Some(pixel) = pixmap.pixel(x, 250) {
            // t along axis: project (x, 250) → gradient coords
            let dx = 450.0 - 50.0;
            let dy = 465.0 - 50.0;
            let len2 = dx * dx + dy * dy;
            // device (x,250) → pre-flip (x, 500-250) = (x, 250) in PDF space
            let px = x as f64;
            let py = (500.0 - 250.0) as f64;
            let t = ((px - 50.0) * dx + (py - 50.0) * dy) / len2;
            println!(
                "x={} t={:.4}: r={} g={} b={}",
                x,
                t,
                pixel.red(),
                pixel.green(),
                pixel.blue()
            );
        }
    }
}
