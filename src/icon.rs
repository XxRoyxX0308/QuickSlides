//! The icon of the program: a slide in its white mount, on the red of the grease pencil.

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

/// Draws the icon and returns its pixels as red, green, blue and alpha.
pub fn draw(size: u32) -> Vec<u8> {
    let mut pixels = Pixmap::new(size.max(1), size.max(1)).expect("the size is not zero");
    let scale = Transform::from_scale(size as f32 / 64.0, size as f32 / 64.0);
    let mut fill = |path: Path, [r, g, b]: [u8; 3], at: Transform| {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(r, g, b, 255);
        pixels.fill_path(&path, &paint, FillRule::Winding, at, None);
    };
    fill(rounded(0.0, 0.0, 64.0, 64.0, 13.0), [0xC2, 0x33, 0x22], scale);
    let turned = scale.pre_rotate_at(-7.0, 32.0, 32.0);
    fill(rounded(9.0, 12.0, 46.0, 41.0, 4.5), [0xFC, 0xFC, 0xFB], turned);
    fill(rounded(15.0, 18.0, 34.0, 23.0, 1.5), [0x1E, 0x2B, 0x3A], turned);
    // A title and a few bars, large enough for the smallest size.
    fill(rounded(19.0, 22.0, 14.0, 3.6, 1.0), [0xFC, 0xFC, 0xFB], turned);
    for (x, height) in [(19.0, 6.0), (28.5, 9.5), (38.0, 15.0)] {
        fill(rounded(x, 41.0 - height, 7.0, height, 0.8), [0xFF, 0xC8, 0x4A], turned);
    }
    pixels.pixels().iter().flat_map(|p| {
        let p = p.demultiply();
        [p.red(), p.green(), p.blue(), p.alpha()]
    }).collect()
}

fn rounded(x: f32, y: f32, w: f32, h: f32, corner: f32) -> Path {
    // How far the handles of a curve reach to make a quarter of a circle.
    let c = corner * 0.448;
    let (right, bottom) = (x + w, y + h);
    let mut path = PathBuilder::new();
    path.move_to(x + corner, y);
    path.line_to(right - corner, y);
    path.cubic_to(right - c, y, right, y + c, right, y + corner);
    path.line_to(right, bottom - corner);
    path.cubic_to(right, bottom - c, right - c, bottom, right - corner, bottom);
    path.line_to(x + corner, bottom);
    path.cubic_to(x + c, bottom, x, bottom - c, x, bottom - corner);
    path.line_to(x, y + corner);
    path.cubic_to(x, y + c, x + c, y, x + corner, y);
    path.close();
    path.finish().expect("the outline is not empty")
}
