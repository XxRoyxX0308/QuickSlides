//! Saves slides as a PDF or as pictures. Hidden slides are left out, like in a presentation.

use crate::deck::Deck;
use crate::job::{Failure, Shared, other};
use crate::{media, pdf, render};
use rayon::prelude::*;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Wide enough for the screens that most people have.
const PICTURE_WIDTH: u32 = 1920;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Png,
    Jpeg,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Pdf, Format::Png, Format::Jpeg];

    pub fn name(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Png => "PNG",
            Format::Jpeg => "JPG",
        }
    }
}

/// Writes to a second file first, so that a crash halfway never damages the one that is there.
pub fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temp = path.with_file_name(name);
    let written = std::fs::File::create(&temp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&temp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    done
}

/// Slides that are shown.
pub fn visible(deck: &Deck) -> Vec<usize> {
    let shown: Vec<usize> = (0..deck.len()).filter(|&slide| !deck.is_hidden(slide)).collect();
    if shown.is_empty() { (0..deck.len()).collect() } else { shown }
}

pub fn to_pdf(deck: &Deck, path: &Path, shared: &Shared) -> Result<PathBuf, Failure> {
    media::load_covers(deck);
    let slides = visible(deck);
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let bytes = pdf::write(deck, &slides, &title, |done| {
        shared.report(done as f64 / slides.len().max(1) as f64);
        !shared.is_cancelled()
    });
    let bytes = bytes.map_err(other)?.ok_or(Failure::Cancelled)?;
    save(path, &bytes).map_err(other)?;
    Ok(path.to_owned())
}

/// Makes a new folder with a picture of each slide, and returns it.
pub fn to_pictures(
    deck: &Deck,
    format: Format,
    folder: &Path,
    name: &str,
    shared: &Shared,
) -> Result<PathBuf, Failure> {
    media::load_covers(deck);
    let folder = free_folder(folder, name);
    std::fs::create_dir_all(&folder).map_err(other)?;
    let slides = visible(deck);
    let digits = deck.len().to_string().len().max(2);
    let done = AtomicUsize::new(0);
    let result = slides.par_iter().try_for_each(|&slide| {
        if shared.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        let pixels = render::picture(&deck.package, &deck.scene(slide), PICTURE_WIDTH);
        let bytes = encode(&pixels, format).map_err(other)?;
        let ending = if format == Format::Jpeg { "jpg" } else { "png" };
        let file = folder.join(format!("{name}-{:0digits$}.{ending}", slide + 1));
        std::fs::write(file, bytes).map_err(other)?;
        shared.report((done.fetch_add(1, Relaxed) + 1) as f64 / slides.len() as f64);
        Ok(())
    });
    if let Err(failure) = result {
        // The folder is new, so everything in it was made here.
        let _ = std::fs::remove_dir_all(&folder);
        return Err(failure);
    }
    Ok(folder)
}

fn encode(pixels: &tiny_skia::Pixmap, format: Format) -> Result<Vec<u8>, String> {
    let (width, height) = (pixels.width(), pixels.height());
    // Slides are never see-through, so the pixels can be used as they are.
    let rgb: Vec<u8> = pixels.data().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let image = image::RgbImage::from_raw(width, height, rgb).ok_or("the picture has no size")?;
    let mut bytes = Vec::new();
    let result = match format {
        Format::Jpeg => {
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
            image.write_with_encoder(encoder)
        }
        _ => image.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png),
    };
    result.map(|()| bytes).map_err(|error| error.to_string())
}

/// `name`, or `name (2)` if that is taken.
fn free_folder(folder: &Path, name: &str) -> PathBuf {
    let first = folder.join(name);
    if !first.exists() {
        return first;
    }
    (2..).map(|n| folder.join(format!("{name} ({n})"))).find(|path| !path.exists()).unwrap()
}
