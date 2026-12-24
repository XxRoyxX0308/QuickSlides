//! Draws assets/icon.ico again. Run this after changing `src/icon.rs`:
//!
//!     cargo run --example icon

use std::io::Cursor;

fn main() -> std::io::Result<()> {
    let sizes = [16, 24, 32, 48, 64, 128, 256];
    let pictures = sizes.map(|size| {
        let pixels = quickslides::icon::draw(size);
        let image = image::RgbaImage::from_raw(size, size, pixels).expect("the size fits");
        let mut png = Vec::new();
        image.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).expect("a PNG can be made");
        (size, png)
    });
    // An icon file is a list of sizes and places, followed by the pictures.
    let mut file = vec![0, 0, 1, 0, pictures.len() as u8, 0];
    let mut place = 6 + 16 * pictures.len() as u32;
    for (size, png) in &pictures {
        // 0 stands for 256.
        file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        file.extend((png.len() as u32).to_le_bytes());
        file.extend(place.to_le_bytes());
        place += png.len() as u32;
    }
    file.extend(pictures.into_iter().flat_map(|(_, png)| png));
    std::fs::write("assets/icon.ico", file)
}
