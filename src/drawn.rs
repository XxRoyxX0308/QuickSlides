//! Shapes made of points, and pictures of shapes, for programs that would draw something else.

use crate::canva_text;
use crate::canvas::{Area, Canvas, Letters, Paint};
use crate::colors::{Color, Palette};
use crate::deck::Deck;
use crate::edit::{self, LINE_ORDER, SHAPE_ORDER};
use crate::images;
use crate::package;
use crate::raster;
use crate::render;
use crate::scene::{self, Body, Frame, Shape};
use crate::shapes::{ANGLE, EMU, Geometry, Outline, Tone};
use crate::style::{Effects, Fill, Gradient, GradientForm, Line, Picture};
use crate::text::TextLayout;
use crate::typing::solid_fill;
use crate::xml::{Element, build};
use skrifa::GlyphId;
use std::sync::Arc;
use tiny_skia::{FillRule, Path, PathBuilder, PathSegment, Point, Rect, Stroke, Transform};

/// Pixels per point in pictures of shapes. This is more than most screens have.
const SHARP: f64 = 3.0;

/// No shape is taken apart into as many parts as this.
const MANY: usize = 40;

/// What a path of a shape is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Area,
    Line,
    Both,
}

/// Collects the forms of letters, and leaves out everything else.
#[derive(Default)]
struct Forms(PathBuilder);

impl Canvas for Forms {
    fn fill(&mut self, path: &Path, _: &Paint, _: FillRule, at: Transform) {
        path.clone().transform(at).into_iter().for_each(|path| self.0.push_path(&path));
    }

    fn letters(&mut self, letters: &Letters, at: Transform) {
        let Some(font) = raster::open_font(letters.font) else { return };
        let scale = letters.size / raster::OUTLINE_SIZE;
        for glyph in &letters.glyphs {
            let form = raster::outline(letters.font, &font, GlyphId::new(glyph.id), letters.coords);
            let place = at.pre_translate(glyph.x, glyph.y).pre_scale(scale, scale);
            let form = form.and_then(|form| Path::clone(&form).transform(place));
            form.into_iter().for_each(|form| self.0.push_path(&form));
        }
    }

    fn stroke(&mut self, _: &Path, _: &Paint, _: &Stroke, _: Transform) {}
    fn image(&mut self, _: &Arc<images::Image>, _: Area, _: Transform) {}
    fn clip(&mut self, _: &Path, _: FillRule, _: Transform) {}
    fn unclip(&mut self) {}
}

/// The form of the sign in front of a paragraph.
pub fn sign(layout: &TextLayout, paragraph: usize) -> Option<Path> {
    let mut forms = Forms::default();
    layout.draw_sign(paragraph, &mut forms);
    forms.0.finish()
}

/// The area that some paths need together.
pub fn bounds<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Option<Rect> {
    paths.into_iter().map(Path::bounds).reduce(|a, b| {
        let [left, top] = [a.left().min(b.left()), a.top().min(b.top())];
        let [right, bottom] = [a.right().max(b.right()), a.bottom().max(b.bottom())];
        Rect::from_ltrb(left, top, right, bottom).unwrap_or(a)
    })
}

/// Writes paths as `a:custGeom`, for a frame with these bounds.
pub fn outline(parts: &[(&Path, Part)], bounds: Rect) -> Element {
    let size = |points: f32| (f64::from(points) * EMU).round() as i64;
    let point =
        |p: Point| Element::new("a:pt").with("x", size(p.x - bounds.left())).with("y", size(p.y - bounds.top()));
    let mut paths = Element::new("a:pathLst");
    for (path, part) in parts {
        let mut e = Element::new("a:path").with("w", size(bounds.width())).with("h", size(bounds.height()));
        match part {
            Part::Area => e.set("stroke", 0),
            Part::Line => e.set("fill", "none"),
            Part::Both => {}
        }
        let mut last = Point::zero();
        for step in path.segments() {
            let (name, points) = match step {
                PathSegment::MoveTo(a) => ("a:moveTo", vec![a]),
                PathSegment::LineTo(a) => ("a:lnTo", vec![a]),
                // Every program knows the longer way to say the same.
                PathSegment::QuadTo(a, b) => {
                    let near = |end: Point| Point::from((end.x + (a.x - end.x) / 1.5, end.y + (a.y - end.y) / 1.5));
                    ("a:cubicBezTo", vec![near(last), near(b), b])
                }
                PathSegment::CubicTo(a, b, c) => ("a:cubicBezTo", vec![a, b, c]),
                PathSegment::Close => ("a:close", Vec::new()),
            };
            last = points.last().copied().unwrap_or(last);
            e.push(points.into_iter().fold(Element::new(name), |step, p| step.add(point(p))));
        }
        paths.push(e);
    }
    let mut geometry = Element::new("a:custGeom");
    ["a:avLst", "a:gdLst", "a:ahLst", "a:cxnLst"].into_iter().for_each(|name| geometry.push(Element::new(name)));
    let area = Element::new("a:rect").with("l", 0).with("t", 0).with("r", "r").with("b", "b");
    geometry.add(area).add(paths)
}

/// Where a part of a shape is, which can also reach beyond its frame. It stays turned around the middle
/// of the shape.
pub fn part_of(old: Frame, bounds: Rect) -> Frame {
    let aside = f64::from(bounds.left() + bounds.right()) / 2.0 - old.w / 2.0;
    let down = f64::from(bounds.top() + bounds.bottom()) / 2.0 - old.h / 2.0;
    let (aside, down) = (if old.flip_h { -aside } else { aside }, if old.flip_v { -down } else { down });
    let (sin, cos) = old.turn.to_radians().sin_cos();
    let (w, h) = (f64::from(bounds.width()), f64::from(bounds.height()));
    let (x, y) = old.center();
    Frame { x: x + aside * cos - down * sin - w / 2.0, y: y + aside * sin + down * cos - h / 2.0, w, h, ..old }
}

/// A line and its tips as areas.
fn areas_of(path: &Path, line: &Line) -> Vec<Path> {
    let filled = |path: &Path, stroke: &tiny_skia::Stroke| {
        let dashed = stroke.dash.as_ref().and_then(|dash| path.dash(dash, SHARP as f32));
        dashed.as_ref().unwrap_or(path).stroke(stroke, SHARP as f32)
    };
    let stroke = render::stroke_of(line);
    let (own, tips) = render::with_tips(path, line);
    let tips = tips.into_iter().filter_map(|(tip, width)| match width {
        Some(width) => filled(&tip, &render::stroke_of_tip(width)),
        None => Some(tip),
    });
    filled(&own, &stroke).into_iter().chain(tips).collect()
}

/// A shape that is an area of one color.
pub fn area(shape: &Shape, path: &Path, color: Color) -> Option<Element> {
    let bounds = path.bounds();
    let mut node = build(
        r#"<p:sp><p:nvSpPr><p:cNvPr/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm/></p:spPr></p:sp>"#,
    );
    let about = node.at_mut(&["p:nvSpPr", "p:cNvPr"])?;
    about.set("id", shape.id);
    about.set("name", &shape.name);
    let look = node.child_mut("p:spPr")?;
    edit::write_frame(look.child_mut("a:xfrm")?, &shape.unit.write(part_of(shape.frame, bounds)));
    look.push(outline(&[(path, Part::Area)], bounds));
    look.push(solid_fill(color));
    look.push(build(r#"<a:ln><a:noFill/></a:ln>"#));
    Some(node)
}

/// The lines of a shape as areas, each in a shape of its own.
pub fn lines<'a>(shape: &'a Shape, line: &'a Line) -> impl Iterator<Item = Element> + 'a {
    let outlines = shape.geometry.outlines.iter().filter(|o| o.has_line);
    outlines.flat_map(|o| areas_of(&o.path, line)).filter_map(|path| area(shape, &path, line.fill.color()?))
}

fn is_open(outline: &Outline) -> bool {
    outline.tone == Tone::Empty
}

/// Whether a shape has parts that Canva would mix up: some without a line, and some that are only a
/// line or that have another color. Lines around forms from the file are always thin there.
pub fn has_parts(node: &Element, shape: &Shape) -> bool {
    let is_custom = node.at(&["p:spPr", "a:custGeom"]).is_some();
    let (has_fill, has_line) = (shape.fill != Fill::None, shape.line.is_some());
    let is_other = |o: &Outline| match o.tone {
        Tone::Normal => has_line && !o.has_line,
        Tone::Empty => has_line,
        _ => has_fill,
    };
    // Large drawings are better off as they are.
    let is_free = matches!(shape.geometry.outlines.len(), 1..MANY);
    is_free && (is_custom && has_line || shape.geometry.outlines.iter().any(is_other))
}

/// Whether a part of a shape is beyond its frame, such as the tip of a speech bubble.
pub fn is_beyond(shape: &Shape) -> bool {
    let (w, h) = (shape.frame.w as f32, shape.frame.h as f32);
    bounds(shape.geometry.outlines.iter().map(|o| &o.path))
        .is_some_and(|b| b.left() < -0.5 || b.top() < -0.5 || b.right() > w + 0.5 || b.bottom() > h + 0.5)
}

/// The same shape with each of its parts in a frame that is large enough, and in its own color.
pub fn whole(node: &Element, shape: &Shape) -> Vec<Element> {
    let mut all = Vec::new();
    for outline in shape.geometry.outlines.iter().filter(|o| !is_open(o) && shape.fill != Fill::None) {
        let bounds = outline.path.bounds();
        let mut node = node.clone();
        node.remove("p:txBody");
        let Some(look) = node.child_mut("p:spPr") else { continue };
        look.remove_any(&["a:prstGeom", "a:custGeom"]);
        look.put(self::outline(&[(&outline.path, Part::Area)], bounds), &SHAPE_ORDER);
        look.remove("a:ln");
        look.put(build(r#"<a:ln><a:noFill/></a:ln>"#), &SHAPE_ORDER);
        if let Some(color) = shape.fill.color().filter(|_| outline.tone != Tone::Normal) {
            put_fill(look, solid_fill(render::toned(color, outline.tone)));
        }
        let frame = shape.unit.write(part_of(shape.frame, bounds));
        edit::write_frame(look.need("a:xfrm", &SHAPE_ORDER), &frame);
        all.push(node);
    }
    all.extend(shape.line.iter().flat_map(|line| lines(shape, line)));
    all
}

/// A picture of a shape as if it was not turned, as a new file. Returns the id by which the part knows
/// it.
fn photograph(deck: &mut Deck, part: &str, shape: &Shape) -> Option<String> {
    let (w, h) = (shape.frame.w, shape.frame.h);
    let mut scale = SHARP.min(4096.0 / w.max(h).max(1.0));
    let picture = match (&shape.body, &shape.fill) {
        (Body::Picture(picture, _), _) => Some(picture),
        (_, Fill::Picture(picture)) => Some(&**picture),
        _ => None,
    };
    if let Some(picture) = picture.filter(|picture| picture.tile.is_none()) {
        // No picture gets sharper than it is.
        let file = deck.package.bytes(&picture.part)?;
        let image = images::open(&file, &Effects::default())?;
        if image.timing.is_some() {
            return None;
        }
        let ([left, _, right, _], [from, _, to, _]) = (picture.crop, picture.inset);
        let own = f64::from(image.width) * (1.0 - left - right) / (w * (1.0 - from - to)).max(1.0);
        let is_drawing = images::kind(&file).is_none();
        scale = if is_drawing { scale } else { scale.min(own.max(1.0)) };
    }
    let frame = Frame { w, h, ..Frame::default() };
    let pixels = render::shape_alone(&deck.package, &Shape { frame, ..shape.clone() }, scale as f32);
    let (bytes, ending, kind) = images::encode(&pixels, picture.is_some())?;
    let name = deck.add_media(&bytes, ending, kind);
    Some(deck.package.relate(part, "image", &name))
}

fn blip_fill(name: &str, id: &str) -> Element {
    build(&format!(r#"<{name}><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></{name}>"#))
}

/// The same thing as a picture.
pub fn as_picture(deck: &mut Deck, part: &str, shape: &Shape) -> Option<Element> {
    let id = photograph(deck, part, shape)?;
    let mut node = build(
        r#"<p:pic><p:nvPicPr><p:cNvPr/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:spPr><a:xfrm/><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#,
    );
    let about = node.at_mut(&["p:nvPicPr", "p:cNvPr"])?;
    about.set("id", shape.id);
    about.set("name", &shape.name);
    edit::write_frame(node.at_mut(&["p:spPr", "a:xfrm"])?, &shape.unit.write(shape.frame));
    node.put(blip_fill("p:blipFill", &id), &["p:nvPicPr", "p:blipFill", "p:spPr"]);
    Some(node)
}

/// Whether other programs show a picture as it is here. Some only know the usual kinds of files, and
/// do not stretch pictures.
fn is_simple(deck: &Deck, picture: &Picture, (w, h): (f64, f64)) -> bool {
    let is_known = matches!(package::extension(&picture.part).as_str(), "png" | "jpg" | "jpeg" | "jpe" | "gif");
    let Effects { opacity, is_gray, .. } = picture.effects;
    let has_effects = picture.effects != Effects { opacity, is_gray, ..Effects::default() } || is_gray;
    let has_edges = picture.inset != [0.0; 4] || picture.crop.iter().any(|side| *side < 0.0);
    if !is_known || has_effects || has_edges || picture.tile.is_some() {
        return false;
    }
    let [left, top, right, bottom] = picture.crop;
    let size = deck.package.bytes(&picture.part).and_then(|file| images::natural_size(&file));
    size.is_none_or(|(width, height)| {
        let own = width * (1.0 - left - right) / (height * (1.0 - top - bottom)).max(0.01);
        (own / (w / h.max(0.01)) - 1.0).abs() < 0.01
    })
}

/// Gives a picture, or a shape that is filled with one, a new file that needs no changes.
pub fn with_simple_picture(deck: &mut Deck, part: &str, node: &Element, shape: &Shape) -> Option<Element> {
    let size = (shape.frame.w, shape.frame.h);
    let is_picture = match (&shape.body, &shape.fill) {
        (Body::Picture(picture, None), _) if node.name != "p:pic" || !is_simple(deck, picture, size) => true,
        (Body::Shape, Fill::Picture(picture)) if !is_simple(deck, picture, size) => false,
        _ => return None,
    };
    if is_picture && node.name != "p:pic" {
        return as_picture(deck, part, shape);
    }
    let mut node = node.clone();
    let id = photograph(deck, part, &filled_area(shape))?;
    if is_picture {
        node.put(blip_fill("p:blipFill", &id), &["p:nvPicPr", "p:blipFill", "p:spPr"]);
    } else {
        put_fill(node.child_mut("p:spPr")?, blip_fill("a:blipFill", &id));
    }
    Some(node)
}

/// Only what fills a shape, up to the edges of its frame.
fn filled_area(shape: &Shape) -> Shape {
    let geometry: Geometry = crate::shapes::preset("rect", &[], shape.frame.w, shape.frame.h);
    Shape { geometry, line: None, shadow: None, words: None, ..shape.clone() }
}

const FILLS: [&str; 6] = ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill"];

fn put_fill(look: &mut Element, fill: Element) {
    look.remove_any(&FILLS);
    look.put(fill, &SHAPE_ORDER);
}

/// A shape that is seen only by the shadow of a picture, which lies on top of it.
pub fn shadow_of(deck: &Deck, node: &Element, shape: &Shape) -> Option<Element> {
    let Body::Picture(picture, _) = &shape.body else { return None };
    shape.shadow.as_ref()?;
    let look = node.child("p:spPr")?;
    let shadow = look.child("a:effectLst")?;
    // The shadow of a picture with holes has holes, too.
    let image = images::open(&deck.package.bytes(&picture.part)?, &Effects::default())?;
    if image.pixels().pixels().iter().any(|pixel| pixel.alpha() < 255) || image.timing.is_some() {
        return None;
    }
    let form = &shape.geometry.outlines.first()?.path;
    let mut under = area(shape, form, Color::WHITE)?;
    under.child_mut("p:spPr")?.push(shadow.clone());
    Some(under)
}

/// The list of the colors, if there are two. PowerPoint blends them in its own way.
fn two_colors(look: &Element) -> Option<&Element> {
    look.at(&["a:gradFill", "a:gsLst"]).filter(|stops| stops.elements().count() == 2)
}

/// Whether a picture is turned gray. Videos get a version of their own.
fn is_gray(node: &Element) -> bool {
    node.find("grayscl").is_some() && node.find("videoFile").is_none()
}

/// Whether the fill or the line of a shape is something that only PowerPoint knows.
pub fn is_special(node: &Element) -> bool {
    let Some(look) = node.child("p:spPr") else { return false };
    let line = look.child("a:ln");
    is_gray(node)
        || look.child("a:pattFill").or(look.child("a:grpFill")).or(two_colors(look)).is_some()
        || line.is_some_and(|line| line.child("a:gradFill").or(line.child("a:pattFill")).is_some())
}

/// The same shape without such things: patterns become pictures, lines get one color, and the colors
/// between two others are written down.
pub fn without_special(deck: &mut Deck, part: &str, node: &Element, shape: &Shape) -> Option<Element> {
    if !is_special(node) {
        return None;
    }
    if is_gray(node) {
        return with_simple_picture(deck, part, node, shape);
    }
    let mut new = node.clone();
    let look = new.child_mut("p:spPr")?;
    let fill = match &shape.fill {
        Fill::Pattern { .. } => {
            let id = photograph(deck, part, &filled_area(shape));
            id.map(|id| blip_fill("a:blipFill", &id))
        }
        fill if look.child("a:grpFill").is_some() => fill.color().map(solid_fill),
        Fill::Gradient(gradient) if two_colors(look).is_some() && gradient.stops.len() > 2 => {
            let old = look.child("a:gradFill")?;
            let kept = old.elements().filter(|e| e.name != "a:gsLst").cloned();
            let attributes = Element { children: Vec::new(), ..old.clone() };
            Some(kept.fold(attributes.add(color_stops(gradient)), Element::add))
        }
        _ => None,
    };
    if let Some(fill) = fill {
        put_fill(look, fill);
    }
    if let (Some(e), Some(color)) = (look.child_mut("a:ln"), shape.line.as_ref().and_then(|line| line.fill.color()))
        && e.child("a:gradFill").or(e.child("a:pattFill")).is_some()
    {
        e.remove_any(&FILLS);
        e.put(solid_fill(color), &["a:solidFill", "a:prstDash", "a:custDash", "a:round", "a:bevel", "a:miter", "a:headEnd", "a:tailEnd"]);
    }
    (new != *node).then_some(new)
}

/// The same shape, but colors that others work out in another way are written down as they are, and so
/// is the look that comes from the style of the design.
pub fn spelled(node: &Element, shape: &Shape, palette: &Palette) -> Element {
    let mut new = node.clone();
    new.walk_mut(&mut |e| {
        let is_usual = |change: &Element| {
            matches!(change.local(), "lumMod" | "lumOff" | "alpha") || change.local().ends_with("Off") && change.attr("val") == Some("0")
        };
        if e.name == "a:schemeClr"
            && !e.elements().all(is_usual)
            && let Some(color) = palette.color(e)
            && let Some(plain) = solid_fill(color).elements().next()
        {
            *e = plain.clone();
        }
    });
    let has_style = new.child("p:style").is_some() || scene::placeholder(&new).is_some() && !canva_text::is_bare(shape);
    let Some(look) = new.child_mut("p:spPr").filter(|_| has_style) else { return new };
    if !look.elements().any(|e| FILLS.contains(&e.name.as_str())) {
        let fill = match &shape.fill {
            Fill::None => Some(Element::new("a:noFill")),
            Fill::Solid(color) => Some(solid_fill(*color)),
            Fill::Gradient(gradient) => Some(gradient_fill(gradient)),
            _ => None,
        };
        fill.into_iter().for_each(|fill| look.put(fill, &SHAPE_ORDER));
    }
    let line = look.need("a:ln", &SHAPE_ORDER);
    let is_vague = line.attr("w").is_none() || !line.elements().any(|e| FILLS.contains(&e.name.as_str()));
    if is_vague {
        line.remove_any(&FILLS);
        let color = shape.line.as_ref().and_then(|own| Some((own.width, own.fill.color()?)));
        if let Some((width, _)) = color {
            line.set("w", (width * EMU).round() as i64);
        }
        line.put(color.map_or_else(|| Element::new("a:noFill"), |(_, color)| solid_fill(color)), &LINE_ORDER);
    }
    new
}

/// A placeholder as a usual shape. Its place, its form and pictures in it can come from its layout.
pub fn without_layout(deck: &mut Deck, part: &str, node: &Element, shape: &Shape) -> Option<Element> {
    let mut new = node.clone();
    new.at_mut(&["p:nvSpPr", "p:nvPr"])?.remove("p:ph");
    let look = new.child_mut("p:spPr")?;
    edit::write_frame(look.need("a:xfrm", &SHAPE_ORDER), &shape.unit.write(shape.frame));
    if look.child("a:prstGeom").or(look.child("a:custGeom")).is_none() {
        let paths = |geometry: &Geometry| geometry.outlines.iter().map(|o| o.path.clone()).collect::<Vec<Path>>();
        let own = paths(&shape.geometry);
        let is_usual = own == paths(&filled_area(shape).geometry);
        let whole = Rect::from_xywh(0.0, 0.0, shape.frame.w as f32, shape.frame.h as f32).filter(|_| !is_usual);
        let form = whole.map(|whole| outline(&own.iter().map(|path| (path, Part::Both)).collect::<Vec<_>>(), whole));
        look.put(form.unwrap_or_else(|| build(r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#)), &SHAPE_ORDER);
    }
    if !look.elements().any(|e| FILLS.contains(&e.name.as_str())) {
        let id = photograph(deck, part, &filled_area(shape))?;
        put_fill(look, blip_fill("a:blipFill", &id));
    }
    Some(new)
}

fn color_stops(gradient: &Gradient) -> Element {
    gradient.stops.iter().fold(Element::new("a:gsLst"), |stops, (place, color)| {
        let color = solid_fill(*color).elements().next().cloned();
        let stop = Element::new("a:gs").with("pos", (place * 100_000.0).round() as i64);
        stops.add(color.into_iter().fold(stop, Element::add))
    })
}

fn gradient_fill(gradient: &Gradient) -> Element {
    let form = match gradient.form {
        GradientForm::Line { angle, is_scaled } => {
            Element::new("a:lin").with("ang", (angle.rem_euclid(360.0) * ANGLE).round() as i64).with("scaled", i32::from(is_scaled))
        }
        GradientForm::Round(_) | GradientForm::Circle(_) => Element::new("a:path").with("path", "circle"),
    };
    Element::new("a:gradFill").with("rotWithShape", 1).add(color_stops(gradient)).add(form)
}

/// A shape with colors that go around its middle gets a picture of them, as others know only some of
/// the forms.
pub fn without_circle(deck: &mut Deck, part: &str, node: &Element, shape: &Shape) -> Option<Element> {
    let Fill::Gradient(Gradient { form: GradientForm::Round(_) | GradientForm::Circle(_), .. }) = shape.fill else { return None };
    let id = photograph(deck, part, &filled_area(shape))?;
    let mut new = node.clone();
    put_fill(new.child_mut("p:spPr")?, blip_fill("a:blipFill", &id));
    Some(new)
}
