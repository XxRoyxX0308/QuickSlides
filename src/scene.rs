//! Reads a slide: what is on it, where, and how it looks. Everything is resolved here, so that
//! drawing needs nothing but the result.

use crate::chart::{self, Chart};
use crate::colors::{Color, Palette};
use crate::media::Media;
use crate::package::{Package, Rel};
use crate::shapes::{self, ANGLE, EMU, Geometry};
use crate::style::{Fill, Line, Look, Picture, Shadow};
use crate::table::{self, Table};
use crate::words::{Maker, Styles, Words, turn_of};
use crate::xml::Element;
use std::sync::Arc;

/// All sizes are in points.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub width: f64,
    pub height: f64,
    pub background: Fill,
    /// From the back to the front.
    pub shapes: Vec<Shape>,
    /// The colors of the design: background and text, a second pair, and six more.
    pub colors: Vec<Color>,
    /// All colors by their names in the file.
    pub palette: Palette,
    pub maker: Maker,
}

impl Scene {
    /// Finds a shape of the slide itself, also inside groups.
    pub fn shape(&self, id: u32) -> Option<&Shape> {
        self.path(id).last().copied()
    }

    /// Where a shape is on the slide, also if it is in a group.
    pub fn place(&self, id: u32) -> Option<Frame> {
        let path = self.path(id);
        let mut frames = path.iter().map(|shape| shape.frame);
        let first = frames.next()?;
        Some(frames.fold(first, |outer, inner| outer.outside(&inner)))
    }

    /// The groups around a shape from the outside in, and then the shape.
    pub fn path(&self, id: u32) -> Vec<&Shape> {
        fn search<'a>(shapes: &'a [Shape], id: u32, path: &mut Vec<&'a Shape>) -> bool {
            shapes.iter().any(|shape| {
                path.push(shape);
                let inside = || matches!(&shape.body, Body::Group(s) if !shape.is_fixed);
                let found = shape.id == id && !shape.is_fixed
                    || inside() && search(shape.children(), id, path);
                if !found {
                    path.pop();
                }
                found
            })
        }
        let mut path = Vec::new();
        search(&self.shapes, id, &mut path);
        path
    }

    /// The videos and sounds from the back to the front, also those in groups.
    pub fn media(&self) -> Vec<(&Shape, &Media)> {
        fn search<'a>(shapes: &'a [Shape], found: &mut Vec<(&'a Shape, &'a Media)>) {
            for shape in shapes {
                if let Body::Picture(_, Some(media)) = &shape.body {
                    found.push((shape, media));
                }
                search(shape.children(), found);
            }
        }
        let mut found = Vec::new();
        search(&self.shapes, &mut found);
        found
    }

    /// The video or sound at a point of the slide, if it can be played, and the id of its shape.
    pub fn media_at(&self, x: f64, y: f64) -> Option<(u32, &Media)> {
        let media = self.media().into_iter().rev().filter(|(shape, media)| !shape.is_fixed && media.plays());
        let mut places = media.map(|(shape, media)| (shape.id, media));
        places.find(|(id, _)| self.place(*id).is_some_and(|place| place.contains(x, y)))
    }
}

/// Where a shape is. It is turned around its middle, after being mirrored.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Clockwise, in degrees.
    pub turn: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Frame {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Where a shape inside a group is on the slide. This frame is the one of the group.
    pub fn outside(&self, inner: &Frame) -> Frame {
        let (cx, cy) = inner.center();
        let (mut dx, mut dy) = (cx - self.w / 2.0, cy - self.h / 2.0);
        dx = if self.flip_h { -dx } else { dx };
        dy = if self.flip_v { -dy } else { dy };
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (x, y) = self.center();
        let (x, y) = (x + dx * cos - dy * sin, y + dx * sin + dy * cos);
        let turn = if self.flip_h != self.flip_v { -inner.turn } else { inner.turn };
        Frame {
            x: x - inner.w / 2.0,
            y: y - inner.h / 2.0,
            turn: (turn + self.turn).rem_euclid(360.0),
            flip_h: inner.flip_h != self.flip_h,
            flip_v: inner.flip_v != self.flip_v,
            ..*inner
        }
    }

    /// The opposite of [`Self::outside`].
    pub fn inside(&self, outer: &Frame) -> Frame {
        let (x, y) = self.center();
        let (cx, cy) = outer.center();
        let (sin, cos) = (-self.turn).to_radians().sin_cos();
        let (dx, dy) = (cx - x, cy - y);
        let (mut dx, mut dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        dx = if self.flip_h { -dx } else { dx };
        dy = if self.flip_v { -dy } else { dy };
        let turn = outer.turn - self.turn;
        let turn = if self.flip_h != self.flip_v { -turn } else { turn };
        Frame {
            x: self.w / 2.0 + dx - outer.w / 2.0,
            y: self.h / 2.0 + dy - outer.h / 2.0,
            turn: turn.rem_euclid(360.0),
            flip_h: outer.flip_h != self.flip_h,
            flip_v: outer.flip_v != self.flip_v,
            ..*outer
        }
    }

    /// The four corners, from the top left one clockwise.
    pub fn corners(&self) -> [(f64, f64); 4] {
        let (x, y) = self.center();
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let (w, h) = (self.w / 2.0, self.h / 2.0);
        [(-w, -h), (w, -h), (w, h), (-w, h)]
            .map(|(dx, dy)| (x + dx * cos - dy * sin, y + dx * sin + dy * cos))
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        let (cx, cy) = self.center();
        let (sin, cos) = (-self.turn).to_radians().sin_cos();
        let (dx, dy) = (x - cx, y - cy);
        let (dx, dy) = (dx * cos - dy * sin, dx * sin + dy * cos);
        dx.abs() <= self.w / 2.0 && dy.abs() <= self.h / 2.0
    }

    /// The upright box around it: left, top, right and bottom.
    pub fn bounds(&self) -> [f64; 4] {
        let corners = self.corners();
        let low = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::MAX, f64::min);
        let high = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::MIN, f64::max);
        [low(|c| c.0), low(|c| c.1), high(|c| c.0), high(|c| c.1)]
    }

    /// From inside the shape, with the origin at its top left corner, to around it.
    pub fn transform(&self) -> tiny_skia::Transform {
        let (cx, cy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        let mut transform = self.upright();
        if self.flip_h || self.flip_v {
            let flip = |on| if on { -1.0 } else { 1.0 };
            transform = transform
                .pre_translate(cx, cy)
                .pre_scale(flip(self.flip_h), flip(self.flip_v))
                .pre_translate(-cx, -cy);
        }
        transform
    }

    /// The same without mirroring, as text stays readable.
    pub fn upright(&self) -> tiny_skia::Transform {
        let (cx, cy) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        tiny_skia::Transform::from_translate(self.x as f32, self.y as f32)
            .pre_rotate_at(self.turn as f32, cx, cy)
    }
}

/// How the numbers in a file become the points of a frame, for shapes inside groups.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub origin: (f64, f64),
    pub scale: (f64, f64),
}

impl Default for Unit {
    fn default() -> Unit {
        Unit { origin: (0.0, 0.0), scale: (1.0, 1.0) }
    }
}

impl Unit {
    /// Shapes on their side are stretched the other way.
    fn swaps(turn: f64) -> bool {
        (45.0..135.0).contains(&turn.rem_euclid(180.0))
    }

    fn stretch(&self, turn: f64) -> (f64, f64) {
        if Unit::swaps(turn) { (self.scale.1, self.scale.0) } else { self.scale }
    }

    pub fn read(&self, frame: Frame) -> Frame {
        let (cx, cy) = frame.center();
        let (sw, sh) = self.stretch(frame.turn);
        let (w, h) = (frame.w * sw, frame.h * sh);
        let x = (cx - self.origin.0) * self.scale.0 - w / 2.0;
        let y = (cy - self.origin.1) * self.scale.1 - h / 2.0;
        Frame { x, y, w, h, ..frame }
    }

    /// The opposite of [`Self::read`].
    pub fn write(&self, frame: Frame) -> Frame {
        let (cx, cy) = frame.center();
        let (sw, sh) = self.stretch(frame.turn);
        let (w, h) = (frame.w / sw, frame.h / sh);
        let x = cx / self.scale.0 + self.origin.0 - w / 2.0;
        let y = cy / self.scale.1 + self.origin.1 - h / 2.0;
        Frame { x, y, w, h, ..frame }
    }
}

#[derive(Clone, Debug)]
pub struct Shape {
    /// The number by which the file knows the shape.
    pub id: u32,
    pub name: String,
    /// Part of the layout or master, so it cannot be changed on the slide.
    pub is_fixed: bool,
    /// The file has a newer version of it, which QuickSlides cannot show.
    pub is_substitute: bool,
    pub frame: Frame,
    pub unit: Unit,
    pub body: Body,
    /// The name of the outline, if it has one.
    pub preset: Option<String>,
    pub adjust: Vec<(String, f64)>,
    pub geometry: Geometry,
    pub fill: Fill,
    pub line: Option<Line>,
    pub shadow: Option<Shadow>,
    pub words: Option<Words>,
    /// Where text goes: left, top, right and bottom, and how far it is turned.
    pub text_area: [f64; 4],
    pub text_turn: f64,
    /// What a placeholder is for, such as `title` or `body`.
    pub placeholder: Option<String>,
    /// Made for text alone, and not a shape that text was typed into.
    pub is_text_box: bool,
}

impl Shape {
    pub fn children(&self) -> &[Shape] {
        match &self.body {
            Body::Group(shapes) => shapes,
            _ => &[],
        }
    }

    /// A placeholder that nobody has put anything into. It is not shown in a presentation.
    pub fn is_empty_placeholder(&self) -> bool {
        self.placeholder.is_some()
            && matches!(self.body, Body::Shape)
            && self.words.as_ref().is_none_or(Words::is_empty)
    }

    /// A text box without any text, which cannot be seen.
    pub fn is_empty_text_box(&self) -> bool {
        self.is_text_box
            && (self.fill == Fill::None && self.line.is_none())
            && self.words.as_ref().is_none_or(Words::is_empty)
    }

    pub fn is_line(&self) -> bool {
        matches!(self.body, Body::Line)
    }

    /// Whether text can be typed into it.
    pub fn takes_text(&self) -> bool {
        matches!(self.body, Body::Shape) && !self.is_fixed && !self.is_substitute
    }
}

#[derive(Clone, Debug)]
pub enum Body {
    Shape,
    /// A line or connector, which has no inside.
    Line,
    /// Videos and sounds have a picture as well.
    Picture(Picture, Option<Media>),
    Table(Table),
    Chart(Arc<Chart>),
    Group(Vec<Shape>),
    /// Something that QuickSlides cannot show.
    Unknown,
}

/// The slide, its layout or its master.
struct Layer<'a> {
    root: &'a Element,
    look: Look<'a>,
}

struct Reader<'a> {
    package: &'a Package,
    /// The slide first, then what it is based on.
    layers: Vec<Layer<'a>>,
    presentation: Option<&'a Element>,
    table_styles: Option<&'a Element>,
    slide_number: usize,
    maker: Maker,
    is_from_powerpoint: bool,
}

/// Reads one slide, layout or master.
pub fn read(package: &Package, main: &str, slide: &str, number: usize, size: (f64, f64)) -> Scene {
    let mut scene = Scene { width: size.0, height: size.1, ..Scene::default() };
    let mut parts = vec![slide.to_owned()];
    for kind in ["slideLayout", "slideMaster"] {
        if let Some(part) = package.related(&parts[parts.len() - 1], kind) {
            parts.push(part);
        }
    }
    let theme = parts.last().and_then(|part| package.related(part, "theme"));
    let theme = theme.or_else(|| package.related(main, "theme"));
    let theme = theme.and_then(|part| package.xml(&part));

    let mut palette = Palette::new(theme);
    let mut layers: Vec<Layer> = Vec::new();
    for part in parts.iter().rev() {
        let Some(root) = package.xml(part) else { continue };
        let map = root.child("p:clrMap");
        let own = root.at(&["p:clrMapOvr", "a:overrideClrMapping"]);
        if let Some(map) = map.or(own) {
            palette.use_roles(map);
        }
        let rels = Arc::new(package.rels(part));
        layers.insert(0, Layer { root, look: Look { package, theme, palette: palette.clone(), rels, blends: false } });
    }
    if layers.is_empty() {
        return scene;
    }
    const DESIGN: [&str; 10] = [
        "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    ];
    scene.colors = DESIGN.iter().filter_map(|name| layers[0].look.palette.named(name)).collect();
    let table_styles = package.related(main, "tableStyles").and_then(|part| package.xml(&part));
    let maker = match layers.last() {
        Some(master) if is_from_google(package, master.root) => Maker::Google,
        _ if is_from_canva(package) => Maker::Canva,
        _ => Maker::PowerPoint,
    };
    layers.iter_mut().for_each(|layer| layer.look.blends = maker == Maker::PowerPoint);
    scene.palette = layers[0].look.palette.clone();
    scene.maker = maker;
    let reader = Reader {
        package,
        layers,
        presentation: package.xml(main),
        table_styles,
        slide_number: number,
        maker,
        is_from_powerpoint: maker == Maker::PowerPoint && made_by(package).is_some_and(|name| name.contains("PowerPoint")),
    };

    scene.background = reader.background();
    let shows = |layer: usize| {
        reader.layers[..layer].iter().all(|l| l.root.flag("showMasterSp").unwrap_or(true))
    };
    for layer in (0..reader.layers.len()).rev().filter(|&layer| shows(layer)) {
        if let Some(tree) = reader.layers[layer].root.at(&["p:cSld", "p:spTree"]) {
            let look = &reader.layers[layer].look;
            let mut shapes = reader.shapes(tree, layer, look, Unit::default());
            if layer > 0 {
                // Placeholders of a layout only say where things go on slides.
                shapes.retain(|shape| shape.placeholder.is_none());
            }
            scene.shapes.extend(shapes);
        }
    }
    scene
}

/// Google Slides names everything on a master after itself, and does not say which program has made
/// the file. Others do when they save it, and set text their own way.
fn is_from_google(package: &Package, master: &Element) -> bool {
    if package.related("", "extended-properties").is_some() {
        return false;
    }
    let shapes = master.at(&["p:cSld", "p:spTree"]).into_iter().flat_map(Element::elements);
    let mut names = shapes.filter_map(|shape| identity(shape)?.attr("name"));
    names.any(|name| name.starts_with("Google Shape;"))
}

/// The program that has written the file, by its own words.
pub fn made_by(package: &Package) -> Option<String> {
    let about = package.related("", "extended-properties")?;
    Some(package.xml(&about)?.child("Application")?.text())
}

/// Canva notes its name in the file. In older files there is only the name that a design has there.
/// Both stay when PowerPoint saves the file, but that also notes who has changed it.
pub fn is_from_canva(package: &Package) -> bool {
    let about = |kind: &str| package.related("", kind).and_then(|part| package.xml(&part));
    if about("core-properties").is_some_and(|notes| notes.find("lastModifiedBy").is_some()) {
        return false;
    }
    let is_name = |e: &Element| e.attr("name") == Some("Producer") && e.elements().any(|value| value.text() == "Canva");
    let is_design = |name: String| name.len() == 11 && name.starts_with("DA");
    about("custom-properties").is_some_and(|notes| notes.elements().any(is_name))
        || about("core-properties").and_then(|notes| notes.find("identifier")).is_some_and(|e| is_design(e.text()))
}

/// A child by its name without prefix, as drawings in other parts use other prefixes.
fn part<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    e.elements().find(|child| child.local() == name)
}

fn number(e: Option<&Element>, name: &str) -> f64 {
    e.and_then(|e| e.number(name)).unwrap_or(0.0)
}

/// Reads `a:xfrm` or `p:xfrm`.
pub fn read_frame(e: &Element) -> Frame {
    let (off, ext) = (e.child("a:off"), e.child("a:ext"));
    Frame {
        x: number(off, "x") / EMU,
        y: number(off, "y") / EMU,
        w: (number(ext, "cx") / EMU).max(0.0),
        h: (number(ext, "cy") / EMU).max(0.0),
        turn: (number(Some(e), "rot") / ANGLE).rem_euclid(360.0),
        flip_h: e.flag("flipH").unwrap_or(false),
        flip_v: e.flag("flipV").unwrap_or(false),
    }
}

/// The element with the id and name of a shape.
pub fn identity(shape: &Element) -> Option<&Element> {
    shape.elements().find(|e| e.local().starts_with("nv"))?.elements().find(|e| e.local() == "cNvPr")
}

/// The `p:ph` of a placeholder.
pub fn placeholder(shape: &Element) -> Option<&Element> {
    let about = shape.elements().find(|e| e.local().starts_with("nv"))?;
    about.elements().find(|e| e.local() == "nvPr")?.child("p:ph")
}

fn placeholder_type(ph: &Element) -> &str {
    ph.attr("type").unwrap_or("obj")
}

impl<'a> Reader<'a> {
    fn background(&self) -> Fill {
        for layer in &self.layers {
            let Some(bg) = layer.root.at(&["p:cSld", "p:bg"]) else { continue };
            if let Some(own) = bg.child("p:bgPr") {
                return layer.look.fill_in(own).unwrap_or_default();
            }
            if let Some(reference) = bg.child("p:bgRef") {
                return layer.look.fill_of_ref(reference);
            }
        }
        Fill::None
    }

    fn shapes(&self, tree: &'a Element, layer: usize, look: &Look<'a>, unit: Unit) -> Vec<Shape> {
        let mut shapes = Vec::new();
        for e in tree.elements() {
            if e.local() == "AlternateContent" {
                // The fallback is made for programs that do not know the newest features.
                let choice = part(e, "Fallback").filter(|f| f.elements().next().is_some());
                if let Some(inner) = choice.or_else(|| part(e, "Choice")) {
                    let mut inner = self.shapes(inner, layer, look, unit);
                    inner.iter_mut().for_each(|shape| shape.is_substitute = true);
                    shapes.extend(inner);
                }
                continue;
            }
            let is_shape = matches!(e.local(), "sp" | "cxnSp" | "pic" | "graphicFrame" | "grpSp");
            let is_hidden = identity(e).and_then(|i| i.flag("hidden")).unwrap_or(false);
            if is_shape && !is_hidden {
                shapes.push(self.shape(e, layer, look, unit));
            }
        }
        shapes
    }

    /// The placeholders of the layout and the master that a placeholder is based on.
    fn bases(&self, ph: &Element, layer: usize) -> Vec<&'a Element> {
        let mut bases = Vec::new();
        let mut kind = placeholder_type(ph).to_owned();
        let index = ph.attr("idx");
        for (depth, below) in self.layers.iter().enumerate().skip(layer + 1) {
            let Some(tree) = below.root.at(&["p:cSld", "p:spTree"]) else { continue };
            let candidates = || tree.elements().filter_map(|e| Some((e, placeholder(e)?)));
            let is_master = depth + 1 == self.layers.len();
            let general = match kind.as_str() {
                "title" | "ctrTitle" => "title",
                "dt" | "ftr" | "sldNum" => kind.as_str(),
                _ => "body",
            };
            let by_index = || {
                candidates().find(|(_, other)| index.is_some() && other.attr("idx") == index)
            };
            let by_kind = |kind: &str| candidates().find(|(_, o)| placeholder_type(o) == kind);
            let found = if is_master {
                by_kind(general)
            } else {
                by_index()
                    .or_else(|| by_kind(&kind))
                    .or_else(|| by_kind("ctrTitle").filter(|_| general == "title"))
                    .or_else(|| by_kind("title").filter(|_| general == "title"))
            };
            if let Some((e, other)) = found {
                bases.push(e);
                // `obj` is what a placeholder is called if the file does not say.
                if kind == "obj" {
                    kind = placeholder_type(other).to_owned();
                }
            }
        }
        bases
    }

    fn shape(&self, e: &'a Element, layer: usize, look: &Look<'a>, unit: Unit) -> Shape {
        let about = identity(e);
        let ph = placeholder(e);
        let bases = ph.map(|ph| self.bases(ph, layer)).unwrap_or_default();
        let layers: Vec<&Element> = std::iter::once(e).chain(bases.iter().copied()).collect();
        let properties: Vec<&Element> =
            layers.iter().filter_map(|e| part(e, "spPr").or_else(|| part(e, "grpSpPr"))).collect();
        let own_frame = part(e, "xfrm");
        let xfrm = own_frame.or_else(|| properties.iter().find_map(|p| p.child("a:xfrm")));
        let frame = unit.read(xfrm.map(read_frame).unwrap_or_default());

        let mut shape = Shape {
            id: about.and_then(|a| a.number("id")).unwrap_or(0.0) as u32,
            name: about.and_then(|a| a.attr("name")).unwrap_or_default().to_owned(),
            is_fixed: layer > 0,
            is_substitute: false,
            frame,
            unit,
            body: Body::Shape,
            preset: None,
            adjust: Vec::new(),
            geometry: Geometry::default(),
            fill: Fill::None,
            line: None,
            shadow: None,
            words: None,
            text_area: [0.0, 0.0, frame.w, frame.h],
            text_turn: 0.0,
            placeholder: ph.map(|ph| self.placeholder_kind(ph, &bases)),
            is_text_box: e
                .elements()
                .find_map(|about| about.child("p:cNvSpPr"))
                .is_some_and(|e| e.flag("txBox") == Some(true)),
        };
        match e.local() {
            "grpSp" => {
                shape.body = Body::Group(self.group(e, xfrm, layer, look, frame));
                return shape;
            }
            "graphicFrame" => {
                self.graphic(e, layer, look, &mut shape);
                return shape;
            }
            "cxnSp" => shape.body = Body::Line,
            "pic" => {
                let picture = part(e, "blipFill").and_then(|fill| look.picture(fill));
                let about = e.elements().next().and_then(|nv| part(nv, "nvPr"));
                let media = about.and_then(|about| self.media(about, look));
                shape.body = picture.map_or(Body::Unknown, |p| Body::Picture(p, media));
            }
            _ => {}
        }

        let geometry = |name| properties.iter().find_map(|p| p.child(name));
        if let Some(custom) = properties.first().and_then(|p| p.child("a:custGeom")) {
            shape.geometry = shapes::custom(custom, frame.w, frame.h);
        } else {
            let e = geometry("a:prstGeom");
            let name = e.and_then(|e| e.attr("prst")).unwrap_or("rect");
            shape.adjust = e.and_then(|e| e.child("a:avLst")).map(shapes::values).unwrap_or_default();
            shape.geometry = shapes::preset(name, &shape.adjust, frame.w, frame.h);
            shape.preset = Some(name.to_owned());
            if matches!(name, "line" | "lineInv") {
                shape.body = Body::Line;
            }
        }
        shape.text_area = shape.geometry.text;

        let style = part(e, "style");
        let reference = |name| style.and_then(|s| s.child(name));
        // A style on the shape itself counts more than the placeholders below it.
        let own = if style.is_some() { &properties[..properties.len().min(1)] } else { &properties[..] };
        let is_background = e.attr("useBgFill").is_some_and(crate::xml::is_true);
        shape.fill = own
            .iter()
            .take(if is_background { 1 } else { own.len() })
            .find_map(|p| match p.child("a:grpFill") {
                Some(_) => self.group_fill(e, layer, look),
                None => look.fill_in(p),
            })
            .or(is_background.then_some(Fill::Background))
            .or_else(|| reference("a:fillRef").map(|r| look.fill_of_ref(r)))
            .unwrap_or_default();
        let is_line = shape.is_line();
        let lines: Vec<&Element> = own.iter().filter_map(|p| p.child("a:ln")).collect();
        shape.line = look.line(&lines, reference("a:lnRef"));
        if let (Maker::Canva, Some(line)) = (self.maker, &mut shape.line) {
            // Canva draws lines this way, although the file cannot say so.
            line.is_inside = is_line || geometry("a:custGeom").is_some();
            line.width *= if is_line { unit.scale.0 } else { 1.0 };
        }
        if let (Maker::PowerPoint, Some(line)) = (self.maker, &mut shape.line)
            && lines.first().is_some_and(|own| own.child("a:miter").is_some())
        {
            line.outline_tips();
        }
        shape.shadow = look.shadow(own, reference("a:effectRef"));
        if is_line {
            shape.fill = Fill::None;
        }
        self.text(e, &layers, layer, look, &mut shape);
        shape
    }

    /// The video or sound behind a picture. Newer files say twice where it is.
    fn media(&self, about: &Element, look: &Look) -> Option<Media> {
        let is_media = |e: &&Element| matches!(e.local(), "videoFile" | "audioFile" | "wavAudioFile");
        let places = [about.find("media"), Some(about.elements().find(is_media)?)];
        let ids = places.into_iter().flatten().flat_map(|e| [e.attr("r:embed"), e.attr("r:link")]);
        let rels = ids.flatten().filter_map(|id| look.rel(id));
        let mut media = rels.filter_map(|rel| match rel.is_outside {
            true => rel.target.starts_with("http").then(|| Media::Web(rel.target.clone())),
            false => self.package.contains(&rel.target).then(|| Media::Part(rel.target.clone())),
        });
        Some(media.next().unwrap_or(Media::Unknown))
    }

    fn placeholder_kind(&self, ph: &Element, bases: &[&Element]) -> String {
        let kinds = std::iter::once(ph).chain(bases.iter().filter_map(|b| placeholder(b)));
        kinds.map(placeholder_type).find(|kind| *kind != "obj").unwrap_or("obj").to_owned()
    }

    fn text(&self, e: &'a Element, layers: &[&'a Element], layer: usize, look: &Look<'a>, shape: &mut Shape) {
        let Some(body) = part(e, "txBody") else { return };
        let bodies: Vec<&Element> = layers.iter().filter_map(|e| part(e, "txBody")).collect();
        let mut lists: Vec<&Element> = bodies.iter().filter_map(|b| b.child("a:lstStyle")).collect();
        let master = self.layers.last().and_then(|l| l.root.child("p:txStyles"));
        if let Some(kind) = &shape.placeholder {
            let name = match kind.as_str() {
                "title" | "ctrTitle" => "p:titleStyle",
                "dt" | "ftr" | "sldNum" => "p:otherStyle",
                _ => "p:bodyStyle",
            };
            lists.extend(master.and_then(|m| m.child(name)));
        }
        let has_color = part(e, "style").and_then(|s| s.child("a:fontRef")).is_some();
        let own_lists = if has_color { lists.len().min(1) } else { lists.len() };
        if shape.placeholder.is_none() {
            lists.extend(self.presentation.and_then(|p| p.child("p:defaultTextStyle")));
            lists.extend(master.and_then(|m| m.child("p:otherStyle")));
        }
        let font = part(e, "style").and_then(|s| s.child("a:fontRef"));
        let styles = Styles {
            look: look.clone(),
            lists,
            own_lists,
            color: font.and_then(|f| look.palette.color_in(f)),
            font: font.and_then(|f| match f.attr("idx")? {
                "major" => Some("+mj-lt"),
                "minor" => Some("+mn-lt"),
                _ => None,
            }),
            bold: None,
            italic: None,
            bodies: bodies.iter().filter_map(|b| b.child("a:bodyPr")).collect(),
            // Slides show their number, and layouts the text that stands for it.
            slide_number: if layer == 0 || shape.placeholder.is_none() { self.slide_number } else { 0 },
            maker: self.maker,
            has_design_links: self.is_from_powerpoint,
        };
        shape.text_turn = body.child("a:bodyPr").map_or(0.0, turn_of);
        shape.words = Some(styles.words(body));
        // Diagrams can have the text next to the shape.
        if let Some(area) = part(e, "txXfrm").map(read_frame) {
            // Its place is the one on the slide, also if the shape is turned.
            let (middle, own) = (area.center(), shape.frame.center());
            let (right, down) = (middle.0 - own.0, middle.1 - own.1);
            let (sin, cos) = shape.frame.turn.to_radians().sin_cos();
            let side = |is_flipped: bool| if is_flipped { -1.0 } else { 1.0 };
            let x = (shape.frame.w - area.w) / 2.0 + (right * cos + down * sin) * side(shape.frame.flip_h);
            let y = (shape.frame.h - area.h) / 2.0 + (down * cos - right * sin) * side(shape.frame.flip_v);
            shape.text_area = [x, y, x + area.w, y + area.h];
            shape.text_turn += area.turn;
        }
    }

    fn group(&self, e: &'a Element, xfrm: Option<&Element>, layer: usize, look: &Look<'a>, frame: Frame) -> Vec<Shape> {
        let (off, ext) = (xfrm.and_then(|x| x.child("a:chOff")), xfrm.and_then(|x| x.child("a:chExt")));
        let scale = |own: f64, inner: f64| if own > 0.0 && inner > 0.0 { own / inner } else { 1.0 };
        let unit = match ext {
            Some(_) => Unit {
                origin: (number(off, "x") / EMU, number(off, "y") / EMU),
                scale: (
                    scale(frame.w, number(ext, "cx") / EMU),
                    scale(frame.h, number(ext, "cy") / EMU),
                ),
            },
            None => Unit { origin: (frame.x, frame.y), scale: (1.0, 1.0) },
        };
        self.shapes(e, layer, look, unit)
    }

    /// Shapes in a group can share the fill of the group.
    fn group_fill(&self, shape: &Element, layer: usize, look: &Look<'a>) -> Option<Fill> {
        fn search<'e>(tree: &'e Element, shape: &Element, fills: &mut Vec<&'e Element>) -> bool {
            tree.elements().any(|e| {
                let own = part(e, "grpSpPr");
                fills.extend(own);
                let found = std::ptr::eq(e, shape) || search(e, shape, fills);
                if !found && own.is_some() {
                    fills.pop();
                }
                found
            })
        }
        let mut groups = Vec::new();
        let tree = self.layers[layer].root.at(&["p:cSld", "p:spTree"])?;
        search(tree, shape, &mut groups);
        groups.iter().rev().find_map(|g| look.fill_in(g))
    }

    /// Tables, charts, diagrams and things from other programs.
    fn graphic(&self, e: &'a Element, layer: usize, look: &Look<'a>, shape: &mut Shape) {
        shape.body = Body::Unknown;
        let Some(data) = e.at(&["a:graphic", "a:graphicData"]) else { return };
        if let Some(table) = data.child("a:tbl") {
            let master = self.layers.last().and_then(|l| l.root.child("p:txStyles"));
            let mut lists: Vec<&Element> = Vec::new();
            lists.extend(self.presentation.and_then(|p| p.child("p:defaultTextStyle")));
            lists.extend(master.and_then(|m| m.child("p:otherStyle")));
            let styles = Styles {
                look: look.clone(),
                lists,
                own_lists: 0,
                color: None,
                font: None,
                bold: None,
                italic: None,
                bodies: Vec::new(),
                slide_number: self.slide_number,
                maker: self.maker,
                has_design_links: self.is_from_powerpoint,
            };
            shape.body = Body::Table(table::read(table, &styles, self.table_styles));
        } else if let Some(chart) = data.elements().find(|e| e.name == "c:chart") {
            let rel = chart.attr("r:id").and_then(|id| look.rel(id));
            if let Some(chart) = rel.and_then(|rel| chart::read(&rel.target, look)) {
                shape.body = Body::Chart(Arc::new(chart));
            }
        } else if let Some(ids) = data.elements().find(|e| e.local() == "relIds") {
            if let Some(shapes) = self.diagram(ids, layer, look) {
                shape.body = Body::Group(shapes);
            }
        } else {
            // Things from other programs come with a picture of themselves.
            let fill = data.find("pic").and_then(|pic| look.picture(part(pic, "blipFill")?));
            if let Some(picture) = fill.or_else(|| self.old_picture(data, look)) {
                shape.geometry = shapes::preset("rect", &[], shape.frame.w, shape.frame.h);
                shape.body = Body::Picture(picture, None);
            }
        }
    }

    /// Files from 2007 keep the pictures of such things in a drawing of an older kind.
    fn old_picture(&self, data: &Element, look: &Look) -> Option<Picture> {
        let id = data.find("oleObj")?.attr("spid")?;
        let drawing = &look.rels.iter().find(|rel| rel.kind == "vmlDrawing")?.target;
        let mut picture = None;
        self.package.xml(drawing)?.walk(&mut |e| {
            if e.attr("id") == Some(id) || e.attr("o:spid") == Some(id) {
                picture = e.find("imagedata").and_then(|i| i.attr("o:relid")).or(picture);
            }
        });
        let part = self.package.rel(drawing, picture?)?.target;
        Some(Picture { part, ..Picture::default() })
    }

    /// PowerPoint saves a drawing of every diagram next to its data.
    fn diagram(&self, ids: &Element, layer: usize, look: &Look<'a>) -> Option<Vec<Shape>> {
        let drawing = &diagram_drawing(self.package, &look.rels, ids)?;
        let tree = part(self.package.xml(drawing)?, "spTree")?;
        let look = Look { rels: Arc::new(self.package.rels(drawing)), ..look.clone() };
        let mut shapes = self.shapes(tree, layer, &look, Unit::default());
        // These have no ids that the slide knows.
        shapes.iter_mut().for_each(|shape| shape.is_fixed = true);
        Some(shapes)
    }
}

/// The part with the drawing of a diagram, from the element that names its parts.
pub fn diagram_drawing(package: &Package, rels: &[Rel], ids: &Element) -> Option<String> {
    let rel = |id: &str| rels.iter().find(|rel| rel.id == id);
    let data = rel(ids.attr("r:dm")?)?;
    let saved = package.xml(&data.target)?.find("dataModelExt")?.attr("relId")?;
    Some(rel(saved)?.target.clone())
}
