//! Draws into pixels.

use crate::canvas::{Area, Canvas, Letters, Paint};
use crate::colors::Color;
use crate::film::Timing;
use crate::images::Image;
use parley::FontData;
use skrifa::color::{Brush, ColorPainter, CompositeMode};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LinearGradient, Mask, Path, PathBuilder,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

pub struct Raster {
    pub pixels: Pixmap,
    clips: Vec<Mask>,
    /// The bounds of the clips, or `None` for one that leaves nothing.
    bounds: Vec<Option<Rect>>,
    /// Where something moves.
    pub moving: Vec<Moving>,
}

/// A place with a picture that moves, in pixels.
#[derive(Clone, Debug)]
pub struct Moving {
    pub place: Rect,
    pub timing: Arc<Timing>,
}

impl Raster {
    pub fn new(width: u32, height: u32) -> Raster {
        let pixels = Pixmap::new(width.max(1), height.max(1)).expect("the size is not zero");
        Raster { pixels, clips: Vec::new(), bounds: Vec::new(), moving: Vec::new() }
    }

    /// The part of an area that can be seen.
    fn seen(&self, area: Rect) -> Option<Rect> {
        let all = Rect::from_xywh(0.0, 0.0, self.pixels.width() as f32, self.pixels.height() as f32)?;
        let area = area.intersect(&all)?;
        self.bounds.last().map_or(Some(area), |clip| area.intersect(&(*clip)?))
    }

    fn note_moving(&mut self, timing: &Arc<Timing>, area: Area, at: Transform) {
        let place = area.path().and_then(|path| path.transform(at));
        let Some(mut place) = place.and_then(|path| self.seen(path.bounds())) else { return };
        // Tiles of the same picture are one place.
        self.moving.retain(|known| {
            let is_one = Arc::ptr_eq(&known.timing, timing) && known.place.intersect(&place).is_some();
            if is_one {
                place = place.join(&known.place).unwrap_or(place);
            }
            !is_one
        });
        self.moving.push(Moving { place, timing: timing.clone() });
    }
}

fn color(color: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(color.r, color.g, color.b, (color.a * 255.0).round() as u8)
}

fn shader(paint: &Paint) -> Shader<'static> {
    let gradient_stops = |stops: &[(f32, Color)]| {
        stops.iter().map(|(place, c)| GradientStop::new(*place, color(*c))).collect::<Vec<_>>()
    };
    let last = |stops: &[(f32, Color)]| {
        Shader::SolidColor(stops.last().map_or(tiny_skia::Color::TRANSPARENT, |s| color(s.1)))
    };
    match paint {
        Paint::Solid(c) => Shader::SolidColor(color(*c)),
        Paint::Linear { from, to, stops } => LinearGradient::new(
            Point::from_xy(from.0, from.1),
            Point::from_xy(to.0, to.1),
            gradient_stops(stops),
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap_or_else(|| last(stops)),
        Paint::Radial { center, radius, stops } => RadialGradient::new(
            Point::zero(),
            0.0,
            Point::zero(),
            1.0,
            gradient_stops(stops),
            SpreadMode::Pad,
            Transform::from_translate(center.0, center.1)
                .pre_scale(radius.0.max(0.01), radius.1.max(0.01)),
        )
        .unwrap_or_else(|| last(stops)),
    }
}

fn paint(paint: &Paint) -> tiny_skia::Paint<'static> {
    tiny_skia::Paint { shader: shader(paint), anti_alias: true, ..tiny_skia::Paint::default() }
}

impl Canvas for Raster {
    fn fill(&mut self, path: &Path, with: &Paint, rule: FillRule, at: Transform) {
        self.pixels.fill_path(path, &paint(with), rule, at, self.clips.last());
    }

    fn stroke(&mut self, path: &Path, with: &Paint, stroke: &Stroke, at: Transform) {
        self.pixels.stroke_path(path, &paint(with), stroke, at, self.clips.last());
    }

    fn image(&mut self, image: &Arc<Image>, area: Area, at: Transform) {
        if let Some(timing) = &image.timing {
            self.note_moving(timing, area, at);
        }
        let (sx, _) = at.get_scale();
        let pixels = image.at_scale(area.w.abs() * sx);
        let (w, h) = (pixels.width() as f32, pixels.height() as f32);
        let at = at.pre_translate(area.x, area.y).pre_scale(area.w / w, area.h / h);
        let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        self.pixels.draw_pixmap(0, 0, pixels.as_ref(), &paint, at, self.clips.last());
    }

    fn letters(&mut self, letters: &Letters, at: Transform) {
        let Some(font) = open_font(letters.font) else { return };
        let ink = paint(&Paint::Solid(letters.color));
        let colors = font.color_glyphs();
        let has_colors = font.table_data(skrifa::Tag::new(b"COLR")).is_some();
        for glyph in &letters.glyphs {
            let mut place = at.pre_translate(glyph.x, glyph.y);
            if glyph.is_upright {
                // Around the middle of the letter, which is above the baseline.
                let (x, y) = (glyph.advance / 2.0, -letters.size * 0.38);
                place = place.pre_rotate_at(-90.0, x, y);
            }
            let place = place.pre_concat(Transform::from_row(1.0, 0.0, letters.slant, 1.0, 0.0, 0.0));
            let id = GlyphId::new(glyph.id);
            if has_colors && let Some(color_glyph) = colors.get(id) {
                let location = LocationRef::default();
                let mut painter = Colored {
                    raster: self,
                    font: &font,
                    ink: letters.color,
                    size: letters.size,
                    transforms: vec![place],
                    shapes: Vec::new(),
                };
                let _ = color_glyph.paint(location, &mut painter);
                continue;
            }
            let Some(outline) = outline(letters.font, &font, id, letters.coords) else { continue };
            let scale = letters.size / OUTLINE_SIZE;
            let place = place.pre_scale(scale, scale);
            let clip = self.clips.last();
            if letters.hollow.is_none() {
                self.pixels.fill_path(&outline, &ink, FillRule::Winding, place, clip);
            }
            let bold = letters.fake_bold.then_some(OUTLINE_SIZE / 35.0);
            if let Some(width) = letters.hollow.map(|width| width / scale).or(bold) {
                let stroke = Stroke { width, ..Stroke::default() };
                self.pixels.stroke_path(&outline, &ink, &stroke, place, clip);
            }
        }
    }

    fn clip(&mut self, path: &Path, rule: FillRule, at: Transform) {
        let mask = match self.clips.last() {
            Some(mask) => {
                let mut mask = mask.clone();
                mask.intersect_path(path, rule, true, at);
                mask
            }
            None => {
                let size = (self.pixels.width(), self.pixels.height());
                let mut mask = Mask::new(size.0, size.1).expect("the size is not zero");
                mask.fill_path(path, rule, true, at);
                mask
            }
        };
        self.clips.push(mask);
        let bounds = path.clone().transform(at).and_then(|path| self.seen(path.bounds()));
        self.bounds.push(bounds);
    }

    fn unclip(&mut self) {
        self.clips.pop();
        self.bounds.pop();
    }
}

pub fn open_font(font: &FontData) -> Option<FontRef<'_>> {
    FontRef::from_index(font.data.data(), font.index).ok()
}

/// Outlines are kept at this size and scaled when drawing.
pub const OUTLINE_SIZE: f32 = 1000.0;

type OutlineKey = (u64, u32, u32, Vec<i16>);

/// The form of a letter at [`OUTLINE_SIZE`], with its baseline at 0.
pub fn outline(data: &FontData, font: &FontRef, glyph: GlyphId, coords: &[i16]) -> Option<Arc<Path>> {
    thread_local! {
        static OUTLINES: RefCell<HashMap<OutlineKey, Option<Arc<Path>>>> = RefCell::default();
    }
    let key = (data.data.id(), data.index, glyph.to_u32(), coords.to_vec());
    OUTLINES.with_borrow_mut(|outlines| {
        if outlines.len() > 20_000 {
            outlines.clear();
        }
        let draw = || {
            let assembled = with_assembler(data, font, |assembler| draw_assembled(font, glyph, assembler?));
            assembled.or_else(|| draw_outline(font, glyph, OUTLINE_SIZE, coords)).map(Arc::new)
        };
        outlines.entry(key).or_insert_with(draw).clone()
    })
}

/// Some older fonts, such as the one for Kai that comes with Windows, only have loose strokes. A small
/// program in the font puts them into their places. This starts it, for fonts that need it.
pub fn assembler(font: &FontRef) -> Option<HintingInstance> {
    let outlines = font.outline_glyphs();
    if !outlines.require_interpreter() {
        return None;
    }
    let options = HintingOptions { engine: Engine::Interpreter, target: Target::Mono };
    HintingInstance::new(&outlines, Size::new(OUTLINE_SIZE), LocationRef::default(), options).ok()
}

/// The same, but only once for each font.
pub fn with_assembler<T>(data: &FontData, font: &FontRef, work: impl FnOnce(Option<&HintingInstance>) -> T) -> T {
    thread_local! {
        static KNOWN: RefCell<HashMap<(u64, u32), Option<HintingInstance>>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        work(known.entry((data.data.id(), data.index)).or_insert_with(|| assembler(font)).as_ref())
    })
}

/// The form of a letter at [`OUTLINE_SIZE`], with all strokes in their places.
pub fn draw_assembled(font: &FontRef, glyph: GlyphId, assembler: &HintingInstance) -> Option<Path> {
    let mut pen = GlyphPen(PathBuilder::new());
    font.outline_glyphs().get(glyph)?.draw(DrawSettings::hinted(assembler, false), &mut pen).ok()?;
    pen.0.finish()
}

/// The form of a letter as it is in the font.
pub fn draw_outline(font: &FontRef, glyph: GlyphId, size: f32, coords: &[i16]) -> Option<Path> {
    let coords: Vec<NormalizedCoord> = coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
    let mut pen = GlyphPen(PathBuilder::new());
    let settings = DrawSettings::unhinted(Size::new(size), LocationRef::new(&coords));
    font.outline_glyphs().get(glyph)?.draw(settings, &mut pen).ok()?;
    pen.0.finish()
}

/// Fonts count upwards, but pixels count downwards.
struct GlyphPen(PathBuilder);

impl OutlinePen for GlyphPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, -cy, x, -y);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.cubic_to(ax, -ay, bx, -by, x, -y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// Draws letters that have colors of their own, such as emoji.
struct Colored<'a> {
    raster: &'a mut Raster,
    font: &'a FontRef<'a>,
    ink: Color,
    size: f32,
    transforms: Vec<Transform>,
    shapes: Vec<Option<(Path, Transform)>>,
}

impl Colored<'_> {
    fn color(&self, index: u16, alpha: f32) -> Color {
        let palettes = self.font.color_palettes();
        let palette = palettes.get(0);
        // This number means the color of the text.
        let entry = (index != 0xFFFF).then(|| palette?.colors().get(index as usize).copied()).flatten();
        let color = entry.map_or(self.ink, |c| Color {
            r: c.red,
            g: c.green,
            b: c.blue,
            a: c.alpha as f32 / 255.0,
        });
        Color { a: color.a * alpha * if index == 0xFFFF { 1.0 } else { self.ink.a }, ..color }
    }

    fn stops(&self, stops: &[skrifa::color::ColorStop]) -> Vec<(f32, Color)> {
        let mut stops: Vec<(f32, Color)> =
            stops.iter().map(|s| (s.offset, self.color(s.palette_index, s.alpha))).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        stops
    }
}

impl ColorPainter for Colored<'_> {
    fn push_transform(&mut self, t: skrifa::color::Transform) {
        // Distances are in units of the font, and the vertical axis is the other way around.
        let last = *self.transforms.last().expect("there is always one");
        let scale = self.unit();
        let t = Transform::from_row(t.xx, -t.yx, -t.xy, t.yy, t.dx * scale, -t.dy * scale);
        self.transforms.push(last.pre_concat(t));
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph: GlyphId) {
        let at = *self.transforms.last().expect("there is always one");
        self.shapes.push(draw_outline(self.font, glyph, self.size, &[]).map(|path| (path, at)));
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        let at = *self.transforms.last().expect("there is always one");
        let scale = self.unit();
        let area = Area {
            x: b.x_min * scale,
            y: -b.y_max * scale,
            w: (b.x_max - b.x_min) * scale,
            h: (b.y_max - b.y_min) * scale,
        };
        self.shapes.push(area.path().map(|path| (path, at)));
    }

    fn pop_clip(&mut self) {
        self.shapes.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let Some(Some((path, shape_at))) = self.shapes.last() else { return };
        let scale = self.unit();
        let point = |p: skrifa::raw::types::Point<f32>| (p.x * scale, -p.y * scale);
        let paint = match brush {
            Brush::Solid { palette_index, alpha } => Paint::Solid(self.color(palette_index, alpha)),
            Brush::LinearGradient { p0, p1, color_stops, .. } => {
                Paint::Linear { from: point(p0), to: point(p1), stops: self.stops(color_stops) }
            }
            Brush::RadialGradient { c1, r1, color_stops, .. } => {
                let radius = r1 * scale;
                let stops = self.stops(color_stops);
                Paint::Radial { center: point(c1), radius: (radius, radius), stops }
            }
            Brush::SweepGradient { color_stops, .. } => match self.stops(color_stops).first() {
                Some(stop) => Paint::Solid(stop.1),
                None => return,
            },
        };
        // The colors can have been moved since the shape was chosen, so look at it from there.
        let now = *self.transforms.last().expect("there is always one");
        let seen = now.invert().and_then(|back| path.clone().transform(back.pre_concat(*shape_at)));
        let (path, at) = seen.map_or((path.clone(), *shape_at), |path| (path, now));
        self.raster.fill(&path, &paint, FillRule::Winding, at);
    }

    fn push_layer(&mut self, _mode: CompositeMode) {}

    fn pop_layer(&mut self) {}
}

impl Colored<'_> {
    /// The size of one unit of the font.
    fn unit(&self) -> f32 {
        let units = self.font.metrics(Size::unscaled(), LocationRef::default()).units_per_em;
        self.size / units.max(1) as f32
    }
}

/// Makes the soft shadow of a shape as a picture: the pixels, and their place around the shape.
pub fn shadow(path: &Path, tint: Color, blur: f32, stroke: Option<f32>) -> Option<(Pixmap, Area)> {
    let bounds = path.bounds();
    let room = blur + stroke.unwrap_or(0.0) + 1.0;
    let (w, h) = (bounds.width() + room * 2.0, bounds.height() + room * 2.0);
    // Soft things need few pixels.
    let scale = (6.0 / blur.max(1.0)).clamp(0.1, 2.0).min(600.0 / w.max(h));
    let mut raster = Raster::new((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let at = Transform::from_scale(scale, scale)
        .pre_translate(room - bounds.left(), room - bounds.top());
    match stroke {
        Some(width) => {
            let stroke = Stroke { width, line_cap: LineCap::Round, ..Stroke::default() };
            raster.stroke(path, &Paint::Solid(tint), &stroke, at);
        }
        None => raster.fill(path, &Paint::Solid(tint), FillRule::EvenOdd, at),
    }
    let mut pixels = raster.pixels;
    // Three simple blurs in a row look like one good one.
    let radius = (blur * scale / 3.0).round() as usize;
    for _ in 0..3 {
        soften(&mut pixels, radius);
    }
    let area = Area {
        x: bounds.left() - room,
        y: bounds.top() - room,
        w: pixels.width() as f32 / scale,
        h: pixels.height() as f32 / scale,
    };
    Some((pixels, area))
}

fn soften(pixels: &mut Pixmap, radius: usize) {
    if radius == 0 {
        return;
    }
    let (width, height) = (pixels.width() as usize, pixels.height() as usize);
    let data = pixels.data_mut();
    let mut line = Vec::new();
    let mut run = |start: usize, step: usize, count: usize| {
        for channel in 0..4 {
            let at = |i: usize| start + i * step + channel;
            line.clear();
            line.extend((0..count).map(|i| data[at(i)] as u32));
            let mut sum: u32 = line.iter().take(radius).sum();
            for i in 0..count {
                sum += line.get(i + radius).copied().unwrap_or(0);
                if let Some(gone) = i.checked_sub(radius + 1) {
                    sum -= line[gone];
                }
                data[at(i)] = (sum / (radius as u32 * 2 + 1)) as u8;
            }
        }
    };
    for y in 0..height {
        run(y * width * 4, 4, width);
    }
    for x in 0..width {
        run(x * 4, width * 4, height);
    }
}
