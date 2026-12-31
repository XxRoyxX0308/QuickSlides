//! What slides are drawn on. There are two kinds: pixels for the screen and for pictures, and
//! pages of a PDF. Both get the same calls, so they show the same.

use crate::colors::Color;
use crate::images::Image;
use parley::FontData;
use std::ops::Range;
use std::sync::Arc;
use tiny_skia::{FillRule, Path, Stroke, Transform};

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    Linear { from: (f32, f32), to: (f32, f32), stops: Vec<(f32, Color)> },
    /// An ellipse, with the center at its first color.
    Radial { center: (f32, f32), radius: (f32, f32), stops: Vec<(f32, Color)> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn path(&self) -> Option<Path> {
        let rect = tiny_skia::Rect::from_xywh(self.x, self.y, self.w, self.h)?;
        Some(tiny_skia::PathBuilder::from_rect(rect))
    }
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub id: u32,
    /// On the baseline, from the start of the paragraph.
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    /// The letters it stands for.
    pub range: Range<usize>,
    /// Turned back to the left, for upright letters in text that runs down.
    pub is_upright: bool,
}

/// Letters that share a font, a size and a color.
pub struct Letters<'a> {
    pub font: &'a FontData,
    /// For fonts with adjustable weight: the place on each of their axes, and the same as names
    /// of axes and values.
    pub coords: &'a [i16],
    pub axes: &'a [([u8; 4], f32)],
    pub size: f32,
    pub color: Color,
    /// The font has no bold or slanted version, so it is made up.
    pub fake_bold: bool,
    /// Only the outlines are drawn, this wide.
    pub hollow: Option<f32>,
    pub slant: f32,
    pub glyphs: Vec<Glyph>,
    pub text: &'a str,
}

pub trait Canvas {
    fn fill(&mut self, path: &Path, paint: &Paint, rule: FillRule, at: Transform);
    fn stroke(&mut self, path: &Path, paint: &Paint, stroke: &Stroke, at: Transform);
    fn image(&mut self, image: &Arc<Image>, area: Area, at: Transform);
    fn letters(&mut self, letters: &Letters, at: Transform);
    /// Everything until [`Self::unclip`] is only drawn inside this path.
    fn clip(&mut self, path: &Path, rule: FillRule, at: Transform);
    fn unclip(&mut self);
    /// A place that leads to an address on the internet.
    fn link(&mut self, _area: Area, _address: &str, _at: Transform) {}
}

/// Takes note of where links are, and draws nothing.
#[derive(Clone, Debug, Default)]
pub struct Links {
    /// From the back to the front.
    pub places: Vec<LinkPlace>,
}

/// Linked letters that stand next to each other.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkPlace {
    area: Area,
    at: Transform,
    pub address: String,
}

impl Links {
    /// The link at a point of the slide.
    pub fn at(&self, x: f32, y: f32) -> Option<&LinkPlace> {
        self.places.iter().rev().find(|place| place.contains(x, y))
    }
}

impl LinkPlace {
    fn contains(&self, x: f32, y: f32) -> bool {
        let Some(back) = self.at.invert() else { return false };
        let mut point = tiny_skia::Point::from_xy(x, y);
        back.map_point(&mut point);
        let Area { x, y, w, h } = self.area;
        (x..=x + w).contains(&point.x) && (y..=y + h).contains(&point.y)
    }

    /// Its corners on the slide.
    pub fn corners(&self) -> [(f32, f32); 4] {
        let Area { x, y, w, h } = self.area;
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| {
            let mut point = tiny_skia::Point::from_xy(x, y);
            self.at.map_point(&mut point);
            (point.x, point.y)
        })
    }

    /// Whether a browser or mail program can open it. Anything else could be a program in a file
    /// from somebody else.
    pub fn is_safe(&self) -> bool {
        let start = self.address.to_ascii_lowercase();
        ["https://", "http://", "mailto:"].iter().any(|kind| start.starts_with(kind))
    }

    /// The address with its letters instead of the codes for them, as browsers show it.
    pub fn readable(&self) -> String {
        let mut bytes = Vec::new();
        let mut rest = self.address.as_bytes();
        while let [first, more @ ..] = rest {
            let code = more.get(..2).filter(|_| *first == b'%');
            let code = code.and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 16).ok());
            // Signs such as spaces and slashes keep their codes, as they would say something else.
            let letter = code.filter(|code| !code.is_ascii());
            bytes.push(letter.unwrap_or(*first));
            rest = if letter.is_some() { &more[2..] } else { more };
        }
        let text = String::from_utf8(bytes).ok();
        let is_text = |text: &String| text.chars().all(|c| c.is_ascii() || c.is_alphanumeric());
        text.filter(is_text).unwrap_or_else(|| self.address.clone())
    }
}

impl Canvas for Links {
    fn fill(&mut self, _: &Path, _: &Paint, _: FillRule, _: Transform) {}
    fn stroke(&mut self, _: &Path, _: &Paint, _: &Stroke, _: Transform) {}
    fn image(&mut self, _: &Arc<Image>, _: Area, _: Transform) {}
    fn letters(&mut self, _: &Letters, _: Transform) {}
    fn clip(&mut self, _: &Path, _: FillRule, _: Transform) {}
    fn unclip(&mut self) {}

    fn link(&mut self, area: Area, address: &str, at: Transform) {
        self.places.push(LinkPlace { area, at, address: address.to_owned() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_can_be_read() {
        let link = |address: &str| {
            let area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
            LinkPlace { area, at: Transform::identity(), address: address.to_owned() }
        };
        let wiki = link("https://zh.wikipedia.org/wiki/%E9%87%91%E9%96%80?a=%20%2F");
        assert_eq!(wiki.readable(), "https://zh.wikipedia.org/wiki/\u{91D1}\u{9580}?a=%20%2F");
        // Broken codes and signs that turn text around stay as they are.
        for address in ["https://a.b/%E9%87", "https://a.b/%E2%80%AEx", "https://a.b/100%", "x%+1%zz"] {
            assert_eq!(link(address).readable(), address);
        }
        assert!(wiki.is_safe() && link("MAILTO:a@b.c").is_safe());
        assert!(!link("file:///c:/program.exe").is_safe() && !link("program.exe").is_safe());
    }
}
