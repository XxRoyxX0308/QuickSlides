//! Writes slides into a PDF. Text stays text, so it can be searched and copied.

use crate::canvas::{Area, Canvas, Glyph, Letters, Paint};
use crate::colors::Color;
use crate::deck::Deck;
use crate::flat;
use crate::images::Image;
use crate::raster;
use crate::render;
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::geom::{self, Size};
use krilla::metadata::Metadata;
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::{self, Fill, SpreadMethod, Stop};
use krilla::surface::Surface;
use krilla::text::{Font, GlyphId, KrillaGlyph, Tag};
use krilla::{Data, Document};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{FillRule, LineCap, LineJoin, Path, PathSegment, Point, Stroke, Transform};

/// Things that several slides use, so that the file has them only once.
#[derive(Default)]
struct Shared {
    fonts: HashMap<(u64, u32, Vec<i16>), Option<Font>>,
    images: HashMap<usize, (Arc<Image>, Option<krilla::image::Image>)>,
}

/// Makes a page of each slide in the list. `report` gets the number of finished pages, and stops
/// the work by returning false.
pub fn write(
    deck: &Deck,
    slides: &[usize],
    title: &str,
    mut report: impl FnMut(usize) -> bool,
) -> Result<Option<Vec<u8>>, String> {
    let mut document = Document::new();
    document.set_metadata(Metadata::new().title(title.to_owned()));
    let mut shared = Shared::default();
    let size = (deck.size.0 as f32, deck.size.1 as f32);
    for (done, &slide) in slides.iter().enumerate() {
        if !report(done) {
            return Ok(None);
        }
        let scene = deck.scene(slide);
        let settings = PageSettings::from_wh(size.0, size.1).ok_or("the slides have no size")?;
        let mut page = document.start_page_with(settings);
        let mut surface = page.surface();
        let mut canvas = PdfCanvas { surface: &mut surface, shared: &mut shared, links: Vec::new() };
        render::draw(&deck.package, &scene, &mut canvas, Transform::identity());
        let links = canvas.links;
        surface.finish();
        for (rect, address) in links {
            let target = Target::Action(Action::Link(LinkAction::new(address)));
            page.add_annotation(Annotation::new_link(LinkAnnotation::new(rect, target), None));
        }
        page.finish();
    }
    document.finish().map(Some).map_err(|error| format!("{error:?}"))
}

struct PdfCanvas<'a, 'b> {
    surface: &'a mut Surface<'b>,
    shared: &'a mut Shared,
    links: Vec<(geom::Rect, String)>,
}

fn transform(t: Transform) -> geom::Transform {
    geom::Transform::from_row(t.sx, t.ky, t.kx, t.sy, t.tx, t.ty)
}

fn path(path: &Path) -> Option<geom::Path> {
    let mut builder = geom::PathBuilder::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => builder.move_to(p.x, p.y),
            PathSegment::LineTo(p) => builder.line_to(p.x, p.y),
            PathSegment::QuadTo(a, p) => builder.quad_to(a.x, a.y, p.x, p.y),
            PathSegment::CubicTo(a, b, p) => builder.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
            PathSegment::Close => builder.close(),
        }
    }
    builder.finish()
}

fn share(value: f32) -> NormalizedF32 {
    NormalizedF32::new(value.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

fn rgb(color: Color) -> rgb::Color {
    rgb::Color::new(color.r, color.g, color.b)
}

fn stops(stops: &[(f32, Color)]) -> Vec<Stop> {
    stops
        .iter()
        .map(|(place, color)| Stop {
            offset: share(*place),
            color: rgb(*color).into(),
            opacity: share(color.a),
        })
        .collect()
}

/// The paint and its opacity.
fn paint(paint: &Paint) -> (paint::Paint, NormalizedF32) {
    match paint {
        Paint::Solid(color) => (rgb(*color).into(), share(color.a)),
        Paint::Linear { from, to, stops: colors } => {
            let gradient = paint::LinearGradient {
                x1: from.0,
                y1: from.1,
                x2: to.0,
                y2: to.1,
                transform: geom::Transform::identity(),
                spread_method: SpreadMethod::Pad,
                stops: stops(colors),
                anti_alias: false,
            };
            (gradient.into(), NormalizedF32::ONE)
        }
        Paint::Radial { center, radius, stops: colors } => {
            let gradient = paint::RadialGradient {
                fx: 0.0,
                fy: 0.0,
                fr: 0.0,
                cx: 0.0,
                cy: 0.0,
                cr: 1.0,
                transform: geom::Transform::from_row(
                    radius.0.max(0.01),
                    0.0,
                    0.0,
                    radius.1.max(0.01),
                    center.0,
                    center.1,
                ),
                spread_method: SpreadMethod::Pad,
                stops: stops(colors),
                anti_alias: false,
            };
            (gradient.into(), NormalizedF32::ONE)
        }
    }
}

fn rule(rule: FillRule) -> paint::FillRule {
    match rule {
        FillRule::Winding => paint::FillRule::NonZero,
        FillRule::EvenOdd => paint::FillRule::EvenOdd,
    }
}

impl PdfCanvas<'_, '_> {
    fn within(&mut self, at: Transform, draw: impl FnOnce(&mut Self)) {
        self.surface.push_transform(&transform(at));
        draw(self);
        self.surface.pop();
    }

    fn set_fill(&mut self, with: &Paint, fill_rule: FillRule) {
        let (paint, opacity) = paint(with);
        self.surface.set_stroke(None);
        self.surface.set_fill(Some(Fill { paint, opacity, rule: rule(fill_rule) }));
    }

    fn font(&mut self, letters: &Letters) -> Option<Font> {
        let key = (letters.font.data.id(), letters.font.index, letters.coords.to_vec());
        let axes: Vec<(Tag, f32)> =
            letters.axes.iter().map(|(name, value)| (Tag::new(name), *value)).collect();
        let open = || {
            if let Some(whole) = flat::assemble(letters.font) {
                return Font::new(whole.into(), 0);
            }
            let (data, _) = letters.font.data.clone().into_raw_parts();
            Font::new_variable(data.into(), letters.font.index, &axes)
        };
        self.shared.fonts.entry(key).or_insert_with(open).clone()
    }

    /// Draws letters as shapes, for fonts that cannot be put into a PDF.
    fn outlines(&mut self, letters: &Letters, at: Transform) {
        let Some(font) = raster::open_font(letters.font) else { return };
        for glyph in &letters.glyphs {
            let id = skrifa::GlyphId::new(glyph.id);
            if let Some(shape) = raster::outline(letters.font, &font, id, letters.coords) {
                let scale = letters.size / raster::OUTLINE_SIZE;
                let place = at.pre_concat(Transform::from_row(1.0, 0.0, letters.slant, 1.0, glyph.x, glyph.y));
                self.fill(&shape, &Paint::Solid(letters.color), FillRule::Winding, place.pre_scale(scale, scale));
            }
        }
    }

    fn run(&mut self, font: Font, letters: &Letters, glyphs: &[&Glyph], at: Transform) {
        let Some(first) = glyphs.first() else { return };
        let size = letters.size.max(0.01);
        let run: Vec<KrillaGlyph> = glyphs
            .iter()
            .enumerate()
            .map(|(index, glyph)| {
                let advance = glyphs.get(index + 1).map_or(glyph.advance, |next| next.x - glyph.x);
                KrillaGlyph::new(
                    GlyphId::new(glyph.id),
                    advance / size,
                    0.0,
                    (first.y - glyph.y) / size,
                    0.0,
                    glyph.range.clone(),
                    None,
                )
            })
            .collect();
        let slanted = Transform::from_row(1.0, 0.0, letters.slant, 1.0, first.x, first.y);
        self.within(at.pre_concat(slanted), |canvas| {
            canvas.set_fill(&Paint::Solid(letters.color), FillRule::Winding);
            if letters.hollow.is_some() {
                canvas.surface.set_fill(None);
            }
            if let Some(width) = letters.hollow.or(letters.fake_bold.then_some(size / 35.0)) {
                canvas.surface.set_stroke(Some(paint::Stroke {
                    paint: rgb(letters.color).into(),
                    width,
                    opacity: share(letters.color.a),
                    ..Default::default()
                }));
            }
            let start = geom::Point::from_xy(0.0, 0.0);
            canvas.surface.draw_glyphs(start, &run, font, letters.text, size, false);
            canvas.surface.set_stroke(None);
        });
    }
}

impl Canvas for PdfCanvas<'_, '_> {
    fn fill(&mut self, shape: &Path, with: &Paint, fill_rule: FillRule, at: Transform) {
        let Some(shape) = path(shape) else { return };
        self.within(at, |canvas| {
            canvas.set_fill(with, fill_rule);
            canvas.surface.draw_path(&shape);
        });
    }

    fn stroke(&mut self, shape: &Path, with: &Paint, stroke: &Stroke, at: Transform) {
        // Dashes are cut here, so that both kinds of canvas have them at the same places.
        let dashed = stroke.dash.as_ref().and_then(|dash| shape.dash(dash, 1.0));
        let Some(shape) = path(dashed.as_ref().unwrap_or(shape)) else { return };
        let (paint, opacity) = paint(with);
        self.within(at, |canvas| {
            canvas.surface.set_fill(None);
            canvas.surface.set_stroke(Some(paint::Stroke {
                paint,
                width: stroke.width,
                miter_limit: stroke.miter_limit,
                line_cap: match stroke.line_cap {
                    LineCap::Butt => paint::LineCap::Butt,
                    LineCap::Round => paint::LineCap::Round,
                    LineCap::Square => paint::LineCap::Square,
                },
                line_join: match stroke.line_join {
                    LineJoin::Round => paint::LineJoin::Round,
                    LineJoin::Bevel => paint::LineJoin::Bevel,
                    _ => paint::LineJoin::Miter,
                },
                opacity,
                dash: None,
            }));
            canvas.surface.draw_path(&shape);
            canvas.surface.set_stroke(None);
        });
    }

    fn image(&mut self, image: &Arc<Image>, area: Area, at: Transform) {
        let key = Arc::as_ptr(image) as usize;
        let make = || {
            // Photos go in as they are, without losing quality.
            let photo = image.jpeg.clone().and_then(|jpeg| {
                let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(jpeg);
                krilla::image::Image::from_jpeg(Data::from(data), true).ok()
            });
            let pixels = || {
                let pixels = image.pixels();
                let data = pixels.clone().take_demultiplied();
                Some(krilla::image::Image::from_rgba8(data, pixels.width(), pixels.height()))
            };
            // Holding on to the picture means that its address stays its own.
            (image.clone(), photo.or_else(pixels))
        };
        let own = self.shared.images.entry(key).or_insert_with(make).1.clone();
        let (Some(own), Some(size)) = (own, Size::from_wh(area.w.abs(), area.h.abs())) else { return };
        self.within(at.pre_translate(area.x, area.y), |canvas| canvas.surface.draw_image(own, size));
    }

    fn letters(&mut self, letters: &Letters, at: Transform) {
        let Some(font) = self.font(letters) else { return self.outlines(letters, at) };
        let (upright, lying): (Vec<&Glyph>, Vec<&Glyph>) =
            letters.glyphs.iter().partition(|glyph| glyph.is_upright);
        // Letters on the same line follow each other, but turned ones stand alone.
        self.run(font.clone(), letters, &lying, at);
        for glyph in upright {
            let (x, y) = (glyph.x + glyph.advance / 2.0, glyph.y - letters.size * 0.38);
            self.run(font.clone(), letters, &[glyph], at.pre_rotate_at(-90.0, x, y));
        }
    }

    fn clip(&mut self, shape: &Path, fill_rule: FillRule, at: Transform) {
        // The place of a clip must not move what is drawn inside it.
        let shape = shape.clone().transform(at).and_then(|shape| path(&shape));
        let nothing = || {
            let mut builder = geom::PathBuilder::new();
            builder.push_rect(geom::Rect::from_xywh(-10.0, -10.0, 0.1, 0.1)?);
            builder.finish()
        };
        if let Some(shape) = shape.or_else(nothing) {
            self.surface.push_clip_path(&shape, &rule(fill_rule));
        }
    }

    fn unclip(&mut self) {
        self.surface.pop();
    }

    fn link(&mut self, area: Area, address: &str, at: Transform) {
        let corners = [(0.0, 0.0), (area.w, 0.0), (0.0, area.h), (area.w, area.h)];
        let mut points = corners.map(|(x, y)| Point::from_xy(area.x + x, area.y + y));
        at.map_points(&mut points);
        let low = |pick: fn(&Point) -> f32| points.iter().map(pick).fold(f32::MAX, f32::min);
        let high = |pick: fn(&Point) -> f32| points.iter().map(pick).fold(f32::MIN, f32::max);
        let rect = geom::Rect::from_ltrb(low(|p| p.x), low(|p| p.y), high(|p| p.x), high(|p| p.y));
        self.links.extend(rect.map(|rect| (rect, address.to_owned())));
    }
}
