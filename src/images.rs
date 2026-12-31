//! Pictures: opening them, changing their colors, and keeping the ones in use.

use crate::film::{self, Timing};
use crate::metafile;
use crate::style::Effects;
use crate::svg;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use std::io::Cursor;
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{IntSize, Pixmap};

/// Larger pictures are scaled down, as no screen shows more.
pub const MAX_SIDE: u32 = 4096;
/// How much memory pictures may take before the oldest are dropped.
const MAX_BYTES: usize = 700 << 20;

pub struct Image {
    /// The size in the file, in pixels.
    pub width: u32,
    pub height: u32,
    /// The size of the picture in points, if nobody stretches it.
    pub natural: (f64, f64),
    /// Full size first, and then each half as large as the one before.
    sizes: OnceLock<Vec<Pixmap>>,
    first: Pixmap,
    /// The file itself, if it can be shown without any changes.
    pub jpeg: Option<Arc<[u8]>>,
    /// For pictures that move.
    pub timing: Option<Arc<Timing>>,
}

impl Image {
    fn new(file: &Arc<[u8]>, pixels: DynamicImage, is_jpeg: bool) -> Option<Image> {
        let (width, height) = (pixels.width(), pixels.height());
        let pixels = if pixels.width().max(pixels.height()) > MAX_SIDE {
            pixels.resize(MAX_SIDE, MAX_SIDE, imageops::FilterType::Triangle)
        } else {
            pixels
        };
        let first = premultiplied(pixels.into_rgba8())?;
        let natural = natural_size(file).unwrap_or((width as f64 * 0.75, height as f64 * 0.75));
        let jpeg = is_jpeg.then(|| file.clone());
        Some(Image { width, height, natural, sizes: OnceLock::new(), first, jpeg, timing: None })
    }

    /// Wraps something that was drawn just now.
    pub fn from_pixels(first: Pixmap) -> Image {
        let (width, height) = (first.width(), first.height());
        let natural = (width as f64 * 0.75, height as f64 * 0.75);
        Image { width, height, natural, sizes: OnceLock::new(), first, jpeg: None, timing: None }
    }

    pub fn pixels(&self) -> &Pixmap {
        &self.first
    }

    /// Whether it is nothing but one color.
    pub fn is_plain(&self) -> bool {
        let pixels = self.first.data().as_chunks::<4>().0;
        let is_same = |pixel: &[u8; 4]| pixel.iter().zip(pixels[0]).all(|(a, b)| a.abs_diff(b) < 4);
        pixels.iter().all(is_same)
    }

    /// A version that is not much larger than needed, so that small pictures look smooth.
    pub fn at_scale(&self, width: f32) -> &Pixmap {
        if width >= self.first.width() as f32 * 0.75 {
            return &self.first;
        }
        let sizes = self.sizes.get_or_init(|| {
            let mut sizes: Vec<Pixmap> = Vec::new();
            while let Some(half) = halve(sizes.last().unwrap_or(&self.first)) {
                sizes.push(half);
            }
            sizes
        });
        sizes.iter().rev().find(|s| s.width() as f32 >= width).unwrap_or(&self.first)
    }

    fn bytes(&self) -> usize {
        self.first.data().len() * 4 / 3
    }
}

fn premultiplied(image: RgbaImage) -> Option<Pixmap> {
    let size = IntSize::from_wh(image.width(), image.height())?;
    let mut data = image.into_raw();
    for [r, g, b, a] in data.as_chunks_mut().0 {
        if *a < 255 {
            let part = |c: u8| ((c as u32 * *a as u32 + 127) / 255) as u8;
            (*r, *g, *b) = (part(*r), part(*g), part(*b));
        }
    }
    Pixmap::from_vec(data, size)
}

fn halve(from: &Pixmap) -> Option<Pixmap> {
    let (width, height) = (from.width() as usize, from.height() as usize);
    if width < 16 || height < 16 {
        return None;
    }
    let (w, h) = (width.div_ceil(2), height.div_ceil(2));
    let mut half = Pixmap::new(w as u32, h as u32)?;
    let data = from.data();
    for (y, row) in half.data_mut().chunks_exact_mut(w * 4).enumerate() {
        let rows = [y * 2, (y * 2 + 1).min(height - 1)].map(|y| &data[y * width * 4..][..width * 4]);
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let columns = [x * 2, (x * 2 + 1).min(width - 1)];
            for (c, value) in pixel.iter_mut().enumerate() {
                let sum: u32 =
                    rows.iter().flat_map(|r| columns.map(|x| r[x * 4 + c] as u32)).sum();
                *value = ((sum + 2) / 4) as u8;
            }
        }
    }
    Some(half)
}

struct Entry {
    /// Holding on to the file means that its address stays its own.
    file: Arc<[u8]>,
    effects: Effects,
    image: Option<Arc<Image>>,
}

/// Opens a picture, or finds it among those opened before.
pub fn open(file: &Arc<[u8]>, effects: &Effects) -> Option<Arc<Image>> {
    static OPEN: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let matches = |entry: &Entry| Arc::ptr_eq(&entry.file, file) && entry.effects == *effects;
    {
        let mut open = OPEN.lock().unwrap();
        if let Some(index) = open.iter().position(matches) {
            // The last one is the one used most recently.
            let entry = open.remove(index);
            let image = entry.image.clone();
            open.push(entry);
            return image;
        }
    }
    let image = decode(file, effects).map(Arc::new);
    let mut open = OPEN.lock().unwrap();
    open.retain(|entry| !matches(entry));
    open.push(Entry { file: file.clone(), effects: *effects, image: image.clone() });
    let mut total = 0;
    let keep = open.iter().rev().take_while(|entry| {
        total += entry.image.as_ref().map_or(0, |image| image.bytes());
        total < MAX_BYTES
    });
    let keep = keep.count().max(1);
    let too_many = open.len() - keep;
    open.drain(..too_many);
    image
}

/// The same at a time in milliseconds, for pictures that move.
pub fn open_at(file: &Arc<[u8]>, effects: &Effects, time: u32) -> Option<Arc<Image>> {
    let first = open(file, effects)?;
    let index = first.timing.as_ref().map_or(0, |timing| timing.at(time).0);
    if index == 0 {
        return Some(first);
    }
    let Some(frame) = film::frame(file, index) else { return Some(first) };
    let image = changed(file, frame.into(), false, effects)?;
    Some(Arc::new(Image { timing: first.timing.clone(), ..image }))
}

fn decode(file: &Arc<[u8]>, effects: &Effects) -> Option<Image> {
    let (pixels, is_jpeg) = match read(file) {
        Some(read) => read,
        None => (metafile::draw(file).or_else(|| svg::draw(file))?, false),
    };
    let image = changed(file, pixels, is_jpeg, effects)?;
    Some(Image { timing: Timing::read(file).map(Arc::new), ..image })
}

fn changed(file: &Arc<[u8]>, pixels: DynamicImage, is_jpeg: bool, effects: &Effects) -> Option<Image> {
    if *effects == Effects::default() {
        return Image::new(file, pixels, is_jpeg);
    }
    let mut rgba = pixels.into_rgba8();
    apply(&mut rgba, effects);
    Image::new(file, rgba.into(), false)
}

/// The second value is true for a JPEG that needs no turning.
fn read(file: &[u8]) -> Option<(DynamicImage, bool)> {
    let reader = ImageReader::new(Cursor::new(file)).with_guessed_format().ok()?;
    let format = reader.format()?;
    let decoder = reader.into_decoder().ok()?;
    let is_plain = matches!(decoder.color_type(), image::ColorType::Rgb8 | image::ColorType::L8);
    let image = DynamicImage::from_decoder(decoder).ok()?;
    Some((image, format == image::ImageFormat::Jpeg && is_plain))
}

fn apply(image: &mut RgbaImage, effects: &Effects) {
    let contrast = if effects.contrast >= 0.0 {
        1.0 / (1.0 - effects.contrast).max(0.01)
    } else {
        1.0 + effects.contrast
    };
    for pixel in image.pixels_mut() {
        let [mut r, mut g, mut b, mut a] = pixel.0;
        if let Some((from, to)) = effects.replace {
            let is_near = |a: u8, b: u8| a.abs_diff(b) <= 2;
            if is_near(r, from.r) && is_near(g, from.g) && is_near(b, from.b) {
                (r, g, b) = (to.r, to.g, to.b);
                a = (a as f32 * to.a) as u8;
            }
        }
        if effects.is_gray || effects.duotone.is_some() {
            let gray = r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114;
            (r, g, b) = (gray as u8, gray as u8, gray as u8);
            if let Some((dark, light)) = effects.duotone {
                let mixed = dark.mix(light, gray / 255.0);
                (r, g, b) = (mixed.r, mixed.g, mixed.b);
            }
        }
        if effects.brightness != 0.0 || effects.contrast != 0.0 {
            let change = |c: u8| {
                let value = (c as f32 / 255.0 - 0.5) * contrast + 0.5 + effects.brightness;
                (value.clamp(0.0, 1.0) * 255.0) as u8
            };
            (r, g, b) = (change(r), change(g), change(b));
        }
        a = (a as f32 * effects.opacity.clamp(0.0, 1.0)).round() as u8;
        pixel.0 = [r, g, b, a];
    }
}

/// The size in points that a picture says it has.
pub fn natural_size(file: &[u8]) -> Option<(f64, f64)> {
    if let Some(size) = metafile::size(file).or_else(|| svg::size(file)) {
        return Some(size);
    }
    let reader = ImageReader::new(Cursor::new(file)).with_guessed_format().ok()?;
    let format = reader.format()?;
    let (width, height) = reader.into_dimensions().ok()?;
    let per_inch = density(file, format).filter(|density| *density > 1.0).unwrap_or(96.0);
    Some((width as f64 * 72.0 / per_inch, height as f64 * 72.0 / per_inch))
}

/// Pixels per inch.
fn density(file: &[u8], format: image::ImageFormat) -> Option<f64> {
    match format {
        image::ImageFormat::Png => {
            let start = &file[..file.len().min(8192)];
            let at = start.windows(4).position(|name| name == b"pHYs")? + 4;
            let per_meter = u32::from_be_bytes(*file.get(at..)?.first_chunk()?);
            (file.get(at + 8) == Some(&1)).then_some(per_meter as f64 * 0.0254)
        }
        image::ImageFormat::Jpeg if file.get(6..10) == Some(b"JFIF") => {
            let number = u16::from_be_bytes(*file.get(14..)?.first_chunk()?) as f64;
            match file[13] {
                1 => Some(number),
                2 => Some(number * 2.54),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The ending and the type of a picture that can be put on a slide as it is.
pub fn kind(file: &[u8]) -> Option<(&'static str, &'static str)> {
    use image::ImageFormat::*;
    Some(match image::guess_format(file).ok()? {
        Png => ("png", "image/png"),
        Jpeg => ("jpeg", "image/jpeg"),
        Gif => ("gif", "image/gif"),
        Bmp => ("bmp", "image/bmp"),
        Tiff => ("tiff", "image/tiff"),
        _ => return None,
    })
}

/// Writes something that was drawn as a file. Photos become much smaller files as JPEG. Returns the
/// file, its ending and its type.
pub fn encode(pixels: &Pixmap, is_photo: bool) -> Option<(Vec<u8>, &'static str, &'static str)> {
    let data = pixels.data().as_chunks::<4>().0;
    if !is_photo || data.iter().any(|pixel| pixel[3] < 255) {
        return Some((pixels.encode_png().ok()?, "png", "image/png"));
    }
    let rgb: Vec<u8> = data.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let image = image::RgbImage::from_raw(pixels.width(), pixels.height(), rgb)?;
    let mut bytes = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
    image.write_with_encoder(encoder).ok()?;
    Some((bytes, "jpeg", "image/jpeg"))
}

/// A picture from outside, ready for a slide: the file, its ending and type, and its size.
pub struct Import {
    pub bytes: Vec<u8>,
    pub ending: &'static str,
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Turns photos upright and changes formats that PowerPoint does not know into PNG.
pub fn import(file: Vec<u8>) -> Option<Import> {
    let reader = ImageReader::new(Cursor::new(&file)).with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let (width, height) = decoder.dimensions();
    let is_upright = turn == image::metadata::Orientation::NoTransforms;
    if let (Some((ending, content_type)), true) = (kind(&file), is_upright) {
        // Makes sure that the rest of the file can be read as well.
        DynamicImage::from_decoder(decoder).ok()?;
        return Some(Import { bytes: file, ending, content_type, width, height });
    }
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(turn);
    let is_photo = image::guess_format(&file).ok() == Some(image::ImageFormat::Jpeg);
    let mut bytes = Vec::new();
    let (ending, content_type) = if is_photo {
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
        image.to_rgb8().write_with_encoder(encoder).ok()?;
        ("jpeg", "image/jpeg")
    } else {
        image.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).ok()?;
        ("png", "image/png")
    };
    Some(Import { bytes, ending, content_type, width: image.width(), height: image.height() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::Color;

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba(color));
        let mut bytes = Vec::new();
        image.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    #[test]
    fn small_versions_are_made_when_needed() {
        let file: Arc<[u8]> = png(400, 200, [200, 100, 50, 255]).into();
        let image = open(&file, &Effects::default()).unwrap();
        assert_eq!(image.at_scale(390.0).width(), 400);
        assert_eq!(image.at_scale(150.0).width(), 200);
        assert_eq!(image.at_scale(20.0).width(), 25);
        assert_eq!(&image.at_scale(20.0).data()[..4], [200, 100, 50, 255]);
        assert!(Arc::ptr_eq(&image, &open(&file, &Effects::default()).unwrap()));
    }

    #[test]
    fn effects_change_colors() {
        let file: Arc<[u8]> = png(20, 20, [255, 255, 255, 255]).into();
        let first = |effects: Effects| open(&file, &effects).unwrap().pixels().data()[..4].to_vec();
        let red = Color::rgb(255, 0, 0);
        assert_eq!(first(Effects { opacity: 0.5, ..Effects::default() }), [128, 128, 128, 128]);
        let duotone = Some((Color::BLACK, red));
        assert_eq!(first(Effects { duotone, ..Effects::default() }), [255, 0, 0, 255]);
        let replace = Some((Color::WHITE, Color { a: 0.0, ..Color::WHITE }));
        assert_eq!(first(Effects { replace, ..Effects::default() }), [0, 0, 0, 0]);
    }
}
