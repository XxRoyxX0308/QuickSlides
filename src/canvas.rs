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
    /// For fonts with adjustable weight.
    pub coords: &'a [i16],
    pub size: f32,
    pub color: Color,
    /// The font has no bold or slanted version, so it is made up.
    pub fake_bold: bool,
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
