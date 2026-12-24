//! Drawings in the old Windows formats EMF and WMF. Windows can draw them itself.

use image::{DynamicImage, RgbaImage};

/// The start of a WMF file, which says how large it is.
pub fn placeable((width, height): (f64, f64)) -> [u8; 22] {
    // As fine as the numbers allow.
    let inch = (1440.0_f64).min(30_000.0 * 72.0 / width.max(height).max(1.0)).max(1.0) as u16;
    let side = |points: f64| (points / 72.0 * inch as f64).round().clamp(1.0, 32_767.0) as u16;
    let words = [0xCDD7, 0x9AC6, 0, 0, 0, side(width), side(height), inch, 0, 0];
    let sum = words.iter().fold(0, |sum, word| sum ^ word);
    let mut head = [0; 22];
    for (place, word) in head.as_chunks_mut::<2>().0.iter_mut().zip(words.into_iter().chain([sum])) {
        *place = word.to_le_bytes();
    }
    head
}

/// A WMF file without a size gets the one of its window.
pub fn with_size(file: &[u8]) -> Option<Vec<u8>> {
    if file.get(..4)? != [1, 0, 9, 0] {
        return None;
    }
    let number = |at: usize| Some(u16::from_le_bytes(*file.get(at..)?.first_chunk()?) as i16 as f64);
    let mut at = 18;
    loop {
        let words = u32::from_le_bytes(*file.get(at..)?.first_chunk()?) as usize;
        let is_window = file.get(at + 4..at + 6)? == [0x0C, 0x02];
        if is_window {
            let size = (number(at + 8)?.abs().max(1.0) * 0.75, number(at + 6)?.abs().max(1.0) * 0.75);
            return Some([&placeable(size)[..], file].concat());
        }
        at = at.checked_add(words.max(3).checked_mul(2)?)?;
    }
}

/// The size of such a drawing in points, if it says so.
pub fn size(file: &[u8]) -> Option<(f64, f64)> {
    let short = |at: usize| Some(i16::from_le_bytes(*file.get(at..)?.first_chunk()?) as f64);
    let long = |at: usize| Some(i32::from_le_bytes(*file.get(at..)?.first_chunk()?) as f64);
    if file.get(40..44) == Some(b" EMF") {
        let unit = 72.0 / 2540.0;
        return Some(((long(32)? - long(24)?).abs() * unit, (long(36)? - long(28)?).abs() * unit));
    }
    if file.get(..4) != Some(&[0xD7, 0xCD, 0xC6, 0x9A]) {
        return None;
    }
    let unit = 72.0 / short(14)?.max(1.0);
    Some(((short(10)? - short(6)?).abs() * unit, (short(12)? - short(8)?).abs() * unit))
}

#[cfg(not(windows))]
pub fn draw(_file: &[u8]) -> Option<DynamicImage> {
    None
}

/// Draws the file twice, on white and on black. Where both look the same there is ink, and the
/// rest is see-through.
#[cfg(windows)]
pub fn draw(file: &[u8]) -> Option<DynamicImage> {
    let unpacked = unpack(file);
    let file = unpacked.as_deref().unwrap_or(file);
    let drawing = Drawing::open(file)?;
    let (width, height) = drawing.size;
    let on_white = drawing.on(0xFF)?;
    let on_black = drawing.on(0x00)?;
    let mut image = RgbaImage::new(width, height);
    let pixels = on_white.as_chunks::<4>().0.iter().zip(on_black.as_chunks::<4>().0);
    for (pixel, (white, black)) in image.pixels_mut().zip(pixels) {
        let lost = (0..3).map(|c| white[c].saturating_sub(black[c])).max().unwrap_or(0);
        let alpha = 255 - lost;
        let color = |c: usize| match alpha {
            0 => 0,
            _ => (black[c] as u32 * 255 / alpha as u32).min(255) as u8,
        };
        // Windows puts blue first.
        pixel.0 = [color(2), color(1), color(0), alpha];
    }
    Some(DynamicImage::ImageRgba8(image))
}

/// These files are often compressed with gzip.
#[cfg(windows)]
fn unpack(file: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let is_packed = file.starts_with(&[0x1F, 0x8B]);
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(file).take(1 << 28).read_to_end(&mut out).ok()?;
    is_packed.then_some(out)
}

// The `windows` crate leaves this one out.
#[cfg(windows)]
#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetWinMetaFileBits(
        length: u32,
        data: *const u8,
        screen: windows::Win32::Graphics::Gdi::HDC,
        picture: *const windows::Win32::System::DataExchange::METAFILEPICT,
    ) -> windows::Win32::Graphics::Gdi::HENHMETAFILE;
}

/// Tells Windows that there are four bytes for each pixel: blue, green, red and an unused one.
#[cfg(windows)]
pub fn pixel_format(width: i32, height: i32) -> windows::Win32::Graphics::Gdi::BITMAPINFO {
    use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER};
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        // Negative means that the first row is at the top.
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    BITMAPINFO { bmiHeader: header, ..Default::default() }
}

#[cfg(windows)]
struct Drawing {
    handle: windows::Win32::Graphics::Gdi::HENHMETAFILE,
    size: (u32, u32),
}

#[cfg(windows)]
impl Drawing {
    fn open(file: &[u8]) -> Option<Drawing> {
        use windows::Win32::Graphics::Gdi::*;
        use windows::Win32::System::DataExchange::METAFILEPICT;
        let is_emf = file.get(40..44) == Some(b" EMF");
        // SAFETY: Windows checks the bytes, and only reads as many as the slice has.
        let (handle, wanted) = unsafe {
            if is_emf {
                (SetEnhMetaFileBits(file), None)
            } else {
                // Most of these files begin with 22 bytes about their size.
                let has_size = file.get(..4) == Some(&[0xD7, 0xCD, 0xC6, 0x9A]);
                let field = |at: usize| Some(i16::from_le_bytes(*file.get(at..)?.first_chunk()?) as i32);
                let size = has_size.then(|| {
                    let unit = field(14)?.max(1);
                    let part = |a: i32, b: i32| ((b - a).abs() * 2540 / unit).max(1);
                    Some((part(field(6)?, field(10)?), part(field(8)?, field(12)?)))
                });
                let size = size.flatten();
                let data = if has_size { file.get(22..)? } else { file };
                if data.len() < 18 {
                    return None;
                }
                let picture = size.map(|(width, height)| METAFILEPICT {
                    mm: 8,
                    xExt: width,
                    yExt: height,
                    ..Default::default()
                });
                let picture = picture.as_ref().map_or(std::ptr::null(), |p| p as *const METAFILEPICT);
                (SetWinMetaFileBits(data.len() as u32, data.as_ptr(), HDC::default(), picture), size)
            }
        };
        if handle.is_invalid() {
            return None;
        }
        let mut header = ENHMETAHEADER::default();
        let bytes = size_of::<ENHMETAHEADER>() as u32;
        // SAFETY: the handle is valid, and the size belongs to the header.
        unsafe { GetEnhMetaFileHeader(handle, bytes, Some(&mut header)) };
        // In hundredths of a millimeter.
        let frame = header.rclFrame;
        let own = (frame.right - frame.left, frame.bottom - frame.top);
        let (width, height) = wanted.unwrap_or(own);
        let (width, height) = (width.max(1) as f64, height.max(1) as f64);
        // Sharp enough for a large screen, whatever size it was made for.
        let scale = 1600.0 / width.max(height);
        let side = |length: f64| ((length * scale).round() as u32).max(1);
        Some(Drawing { handle, size: (side(width), side(height)) })
    }

    /// Blue, green, red and an unused byte for each pixel.
    fn on(&self, paper: u8) -> Option<Vec<u8>> {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::*;
        let (width, height) = (self.size.0 as i32, self.size.1 as i32);
        let info = pixel_format(width, height);
        // SAFETY: everything made here is also removed here, and the pixels are only used while
        // the bitmap exists and with the size it was made with.
        unsafe {
            let screen = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let mut result = None;
            if let Ok(bitmap) = bitmap {
                let before = SelectObject(screen, bitmap.into());
                let length = width as usize * height as usize * 4;
                let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), length);
                pixels.fill(paper);
                let area = RECT { left: 0, top: 0, right: width, bottom: height };
                let _ = PlayEnhMetaFile(screen, self.handle, &area);
                let _ = GdiFlush();
                result = Some(pixels.to_vec());
                SelectObject(screen, before);
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(screen);
            result
        }
    }
}

#[cfg(windows)]
impl Drop for Drawing {
    fn drop(&mut self) {
        // SAFETY: the handle was made by this struct, and nobody else has it.
        let _ = unsafe { windows::Win32::Graphics::Gdi::DeleteEnhMetaFile(Some(self.handle)) };
    }
}
