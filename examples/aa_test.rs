use tiny_skia::*;

fn main() {
    let mut pixmap = Pixmap::new(100, 100).unwrap();
    pixmap.fill(Color::WHITE);

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::BLACK);

    let path = PathBuilder::from_rect(Rect::from_xywh(10.3, 10.7, 50.6, 59.4).unwrap());
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);

    pixmap.save_png("/tmp/tinyskia-aa-test.png").unwrap();
    println!("Saved /tmp/tinyskia-aa-test.png (100x100)");
}
