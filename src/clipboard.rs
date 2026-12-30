//! What other programs have copied: text, pictures, and files from the Explorer.

use eframe::egui::{Color32, ColorImage, Event, Key};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum Copied {
    Text(String),
    Picture(ColorImage),
    Files(Vec<PathBuf>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Cut,
    Copy,
    Paste,
}

/// Whether a key asks for the clipboard.
pub fn wish(event: &Event) -> Option<Wish> {
    let Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
    match key {
        Key::X if modifiers.command_only() => Some(Wish::Cut),
        Key::C if modifiers.command_only() => Some(Wish::Copy),
        Key::V if modifiers.command_only() => Some(Wish::Paste),
        Key::Cut => Some(Wish::Cut),
        Key::Copy => Some(Wish::Copy),
        Key::Paste => Some(Wish::Paste),
        Key::Delete if modifiers.shift => Some(Wish::Cut),
        Key::Insert if modifiers.ctrl => Some(Wish::Copy),
        Key::Insert if modifiers.shift => Some(Wish::Paste),
        _ => None,
    }
}

/// Looks for whatever was copied last.
pub fn read() -> Option<Copied> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if let Some(files) = clipboard.get().file_list().ok().filter(|files| !files.is_empty()) {
        return Some(Copied::Files(files));
    }
    let text = clipboard.get_text().unwrap_or_default();
    // Some programs put a blank next to a picture.
    if text.trim().is_empty()
        && let Ok(picture) = clipboard.get_image()
    {
        return Some(Copied::Picture(visible([picture.width, picture.height], &picture.bytes)));
    }
    (!text.is_empty()).then_some(Copied::Text(text))
}

/// Many programs leave the opacity at zero when they copy a picture that has none.
fn visible(size: [usize; 2], pixels: &[u8]) -> ColorImage {
    if pixels.iter().skip(3).step_by(4).any(|a| *a > 0) {
        return ColorImage::from_rgba_unmultiplied(size, pixels);
    }
    let pixels = pixels.as_chunks().0.iter().map(|[r, g, b, _]| Color32::from_rgb(*r, *g, *b));
    ColorImage::new(size, pixels.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_without_opacity_can_be_seen() {
        let picture = visible([2, 1], &[10, 20, 30, 0, 40, 50, 60, 0]);
        assert_eq!(picture.pixels(), [Color32::from_rgb(10, 20, 30), Color32::from_rgb(40, 50, 60)]);
        // Where only a part can be seen through, this is on purpose.
        let picture = visible([2, 1], &[10, 20, 30, 0, 40, 50, 60, 255]);
        assert_eq!(picture.pixels()[0], Color32::TRANSPARENT);
    }
}
