//! Pictures that are made of lines and areas, such as the icons of PowerPoint. They become pixels.

use image::{DynamicImage, RgbaImage};
use resvg::usvg::{FontdbResolver, ImageHrefResolver, Options, Resolvers, Tree};
use std::sync::LazyLock;
use tiny_skia::{Pixmap, Transform};

/// The longer side in pixels. This is enough for most screens.
const SIDE: f32 = 2048.0;

fn is_svg(file: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&file[..file.len().min(4096)]);
    start.trim_start_matches(['\u{FEFF}', ' ', '\r', '\n', '\t']).starts_with('<') && start.contains("<svg")
}

fn open(file: &[u8]) -> Option<Tree> {
    // It only looks for fonts once there is text.
    static FONTS: LazyLock<FontdbResolver> = LazyLock::new(FontdbResolver::system);
    let resolvers = Resolvers {
        // A file from somewhere else has no business with the pictures on this computer.
        image_href: ImageHrefResolver { resolve_string: Box::new(|_, _, _| None), ..Default::default() },
        font: &*FONTS,
    };
    is_svg(file).then(|| Tree::from_data(file, &Options::default(), &resolvers).ok()).flatten()
}

/// The size in points.
pub fn size(file: &[u8]) -> Option<(f64, f64)> {
    let size = open(file)?.size();
    Some((f64::from(size.width()) * 0.75, f64::from(size.height()) * 0.75))
}

pub fn draw(file: &[u8]) -> Option<DynamicImage> {
    let tree = open(file)?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = SIDE / width.max(height);
    let pixels = |length: f32| (length * scale).round().max(1.0);
    let mut picture = Pixmap::new(pixels(width) as u32, pixels(height) as u32)?;
    let at = Transform::from_scale(pixels(width) / width, pixels(height) / height);
    resvg::render(&tree, at, &mut picture.as_mut());
    let (width, height) = (picture.width(), picture.height());
    Some(RgbaImage::from_raw(width, height, picture.take_demultiplied())?.into())
}
