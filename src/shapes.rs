//! The outlines of shapes: the 187 that PowerPoint knows by name, and those drawn by hand.
//! Both are described by small formulas, so one reader does for all of them.

use crate::xml::{self, Element};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::OnceLock;
use tiny_skia::{Path, PathBuilder};

/// Files measure lengths in this fraction of a point.
pub const EMU: f64 = 12_700.0;
/// Files measure angles in this fraction of a degree.
pub const ANGLE: f64 = 60_000.0;

/// How the color of a part differs from the rest, for shapes that look solid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
    Empty,
    #[default]
    Normal,
    Lighter,
    LessLight,
    Darker,
    LessDark,
}

#[derive(Clone, Debug)]
pub struct Outline {
    /// In points, from the top left corner of the shape.
    pub path: Path,
    pub tone: Tone,
    pub has_line: bool,
}

/// A place to drag for changing the form of a shape, such as how round its corners are.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    pub x: f64,
    pub y: f64,
    /// The values that dragging changes, with their limits.
    pub guides: Vec<(String, f64, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct Geometry {
    pub outlines: Vec<Outline>,
    /// Where text goes: left, top, right and bottom in points.
    pub text: [f64; 4],
    pub knobs: Vec<Knob>,
}

type Values = Vec<(String, f64)>;

fn presets() -> &'static HashMap<String, Element> {
    static PRESETS: OnceLock<HashMap<String, Element>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        let all = xml::build(include_str!("../assets/shapes.xml"));
        all.elements().map(|e| (e.name.clone(), e.clone())).collect()
    })
}

pub fn is_known(name: &str) -> bool {
    presets().contains_key(name)
}

/// The same name, as it is kept here.
pub fn known(name: &str) -> Option<&'static str> {
    presets().get_key_value(name).map(|(name, _)| name.as_str())
}

/// The shape with this name, or a rectangle. Width and height are in points.
pub fn preset(name: &str, adjust: &[(String, f64)], width: f64, height: f64) -> Geometry {
    let presets = presets();
    let shape = presets.get(name).unwrap_or_else(|| &presets["rect"]);
    read(shape, adjust, width, height)
}

/// Reads `a:custGeom`.
pub fn custom(shape: &Element, width: f64, height: f64) -> Geometry {
    read(shape, &[], width, height)
}

/// The values that belong to a shape unless they are changed.
pub fn usual_values(name: &str) -> Values {
    value_names(name).map(|(name, value)| (name.to_owned(), value)).collect()
}

/// The names of these values, and what they usually are.
pub fn value_names(name: &str) -> impl Iterator<Item = (&'static str, f64)> {
    let list = presets().get(name).and_then(|shape| find(shape, "avLst"));
    let guides = list.into_iter().flat_map(Element::elements);
    guides.filter_map(|e| Some((e.attr("name")?, constant(e)?)))
}

/// Reads the values in `a:avLst`.
pub fn values(list: &Element) -> Values {
    list.elements()
        .filter_map(|e| Some((e.attr("name")?.to_owned(), constant(e)?)))
        .collect()
}

fn constant(guide: &Element) -> Option<f64> {
    guide.attr("fmla")?.trim().strip_prefix("val")?.trim().parse().ok()
}

/// Finds the values that bring a knob closest to a point, when it is dragged there.
pub fn drag_knob(
    name: &str,
    adjust: &[(String, f64)],
    size: (f64, f64),
    knob: usize,
    target: (f64, f64),
) -> Values {
    let mut values = usual_values(name);
    for (name, value) in adjust {
        if let Some(own) = values.iter_mut().find(|(n, _)| n == name) {
            own.1 = *value;
        }
    }
    let guides = preset(name, &values, size.0, size.1).knobs.get(knob).map(|k| k.guides.clone());
    let Some(guides) = guides else { return values };
    let distance = |values: &Values| {
        let knobs = preset(name, values, size.0, size.1).knobs;
        knobs.get(knob).map_or(f64::MAX, |k| (k.x - target.0).hypot(k.y - target.1))
    };
    // Twice around, as one value can limit the other.
    for (guide, low, high) in guides.iter().chain(&guides) {
        let Some(index) = values.iter().position(|(name, _)| name == guide) else { continue };
        let (mut low, mut high) = (low.max(-400_000.0), high.min(21_600_000.0));
        if low <= -400_000.0 && high >= 21_600_000.0 {
            high = 400_000.0;
        }
        for _ in 0..9 {
            let step = (high - low) / 12.0;
            let mut best = (f64::MAX, low);
            for i in 0..=12 {
                values[index].1 = low + step * i as f64;
                let distance = distance(&values);
                if distance < best.0 {
                    best = (distance, values[index].1);
                }
            }
            values[index].1 = best.1.round();
            (low, high) = ((best.1 - step).max(low), (best.1 + step).min(high));
        }
    }
    values
}

fn find<'a>(parent: &'a Element, name: &str) -> Option<&'a Element> {
    parent.elements().find(|e| e.local() == name)
}

struct Guides<'a> {
    values: HashMap<&'a str, f64>,
}

impl<'a> Guides<'a> {
    fn new(w: f64, h: f64) -> Guides<'a> {
        let short = w.min(h);
        let turn = 360.0 * ANGLE;
        let mut values = HashMap::from([
            ("l", 0.0),
            ("t", 0.0),
            ("r", w),
            ("b", h),
            ("w", w),
            ("h", h),
            ("hc", w / 2.0),
            ("vc", h / 2.0),
            ("ss", short),
            ("ls", w.max(h)),
            ("cd2", turn / 2.0),
            ("cd4", turn / 4.0),
            ("cd8", turn / 8.0),
            ("3cd4", turn * 0.75),
            ("3cd8", turn * 0.375),
            ("5cd8", turn * 0.625),
            ("7cd8", turn * 0.875),
        ]);
        let parts = |name: &'static [(&'static str, f64)], length: f64| {
            name.iter().map(move |&(name, part)| (name, length / part))
        };
        const W: &[(&str, f64)] = &[
            ("wd2", 2.0), ("wd3", 3.0), ("wd4", 4.0), ("wd5", 5.0), ("wd6", 6.0), ("wd8", 8.0),
            ("wd10", 10.0), ("wd12", 12.0), ("wd16", 16.0), ("wd32", 32.0),
        ];
        const H: &[(&str, f64)] = &[
            ("hd2", 2.0), ("hd3", 3.0), ("hd4", 4.0), ("hd5", 5.0), ("hd6", 6.0), ("hd8", 8.0),
            ("hd10", 10.0), ("hd12", 12.0), ("hd16", 16.0), ("hd32", 32.0),
        ];
        const S: &[(&str, f64)] = &[
            ("ssd2", 2.0), ("ssd4", 4.0), ("ssd6", 6.0), ("ssd8", 8.0), ("ssd16", 16.0),
            ("ssd32", 32.0),
        ];
        values.extend(parts(W, w).chain(parts(H, h)).chain(parts(S, short)));
        Guides { values }
    }

    /// A number, or the name of a value.
    fn get(&self, word: &str) -> f64 {
        match self.values.get(word) {
            Some(value) => *value,
            None => word.parse().unwrap_or(0.0),
        }
    }

    fn attr(&self, e: &Element, name: &str) -> f64 {
        e.attr(name).map_or(0.0, |word| self.get(word.trim()))
    }

    fn formula(&self, formula: &str) -> f64 {
        let mut words = formula.split_whitespace();
        let kind = words.next().unwrap_or_default();
        let mut next = || words.next().map_or(0.0, |word| self.get(word));
        let (x, y, z) = (next(), next(), next());
        let radians = |angle: f64| angle / ANGLE * PI / 180.0;
        let degrees = |angle: f64| angle * 180.0 / PI * ANGLE;
        let value = match kind {
            "val" => x,
            "*/" => x * y / z,
            "+-" => x + y - z,
            "+/" => (x + y) / z,
            "?:" => if x > 0.0 { y } else { z },
            "abs" => x.abs(),
            "min" => x.min(y),
            "max" => x.max(y),
            "pin" => if y < x { x } else if y > z { z } else { y },
            "mod" => (x * x + y * y + z * z).sqrt(),
            "sqrt" => x.max(0.0).sqrt(),
            "sin" => x * radians(y).sin(),
            "cos" => x * radians(y).cos(),
            "tan" => x * radians(y).tan(),
            "at2" => degrees(y.atan2(x)),
            "cat2" => x * z.atan2(y).cos(),
            "sat2" => x * z.atan2(y).sin(),
            _ => 0.0,
        };
        if value.is_finite() { value } else { 0.0 }
    }
}

fn read(shape: &Element, adjust: &[(String, f64)], width: f64, height: f64) -> Geometry {
    let (w, h) = ((width * EMU).max(0.0), (height * EMU).max(0.0));
    let mut guides = Guides::new(w, h);
    for list in ["avLst", "gdLst"] {
        for guide in find(shape, list).into_iter().flat_map(Element::elements) {
            let Some(name) = guide.attr("name") else { continue };
            let changed = adjust.iter().find(|(n, _)| list == "avLst" && n == name);
            let value = match changed {
                Some((_, value)) => *value,
                None => guides.formula(guide.attr("fmla").unwrap_or_default()),
            };
            guides.values.insert(name, value);
        }
    }

    let text = match find(shape, "rect") {
        Some(rect) => ["l", "t", "r", "b"].map(|side| guides.attr(rect, side) / EMU),
        None => [0.0, 0.0, width, height],
    };
    let knobs = find(shape, "ahLst").into_iter().flat_map(Element::elements);
    let knobs = knobs.filter_map(|e| read_knob(e, &guides)).collect();
    let paths = find(shape, "pathLst").into_iter().flat_map(Element::elements);
    let outlines = paths.filter_map(|path| read_path(path, &guides, w, h)).collect();
    Geometry { outlines, text, knobs }
}

fn read_knob(e: &Element, guides: &Guides) -> Option<Knob> {
    let pos = find(e, "pos")?;
    let mut changes = Vec::new();
    for (guide, low, high) in [
        ("gdRefX", "minX", "maxX"),
        ("gdRefY", "minY", "maxY"),
        ("gdRefAng", "minAng", "maxAng"),
        ("gdRefR", "minR", "maxR"),
    ] {
        if let Some(name) = e.attr(guide) {
            changes.push((name.to_owned(), guides.attr(e, low), guides.attr(e, high)));
        }
    }
    let (x, y) = (guides.attr(pos, "x") / EMU, guides.attr(pos, "y") / EMU);
    Some(Knob { x, y, guides: changes })
}

fn read_path(path: &Element, guides: &Guides, w: f64, h: f64) -> Option<Outline> {
    // A path can have a coordinate system of its own.
    let scale = |own: &str, real: f64| match path.number(own) {
        Some(size) if size > 0.0 => real / size / EMU,
        _ => 1.0 / EMU,
    };
    let (sx, sy) = (scale("w", w), scale("h", h));
    let mut pen = Pen { builder: PathBuilder::new(), sx, sy, at: (0.0, 0.0), start: (0.0, 0.0) };
    for step in path.elements() {
        let mut points = step
            .elements()
            .filter(|e| e.local() == "pt")
            .map(|pt| (guides.attr(pt, "x"), guides.attr(pt, "y")));
        let mut point = || points.next().unwrap_or_default();
        match step.local() {
            "moveTo" => pen.move_to(point()),
            "lnTo" => pen.line_to(point()),
            "quadBezTo" => {
                let (a, b) = (point(), point());
                pen.quad_to(a, b);
            }
            "cubicBezTo" => {
                let (a, b, c) = (point(), point(), point());
                pen.cubic_to(a, b, c);
            }
            "arcTo" => {
                let [rx, ry, start, sweep] =
                    ["wR", "hR", "stAng", "swAng"].map(|name| guides.attr(step, name));
                pen.arc_to(rx, ry, start / ANGLE, sweep / ANGLE);
            }
            "close" => pen.close(),
            _ => {}
        }
    }
    let tone = match path.attr("fill") {
        Some("none") => Tone::Empty,
        Some("lighten") => Tone::Lighter,
        Some("lightenLess") => Tone::LessLight,
        Some("darken") => Tone::Darker,
        Some("darkenLess") => Tone::LessDark,
        _ => Tone::Normal,
    };
    let has_line = path.flag("stroke").unwrap_or(true);
    Some(Outline { path: pen.builder.finish()?, tone, has_line })
}

struct Pen {
    builder: PathBuilder,
    sx: f64,
    sy: f64,
    at: (f64, f64),
    start: (f64, f64),
}

impl Pen {
    fn place(&self, (x, y): (f64, f64)) -> (f32, f32) {
        // Far-off points only come from broken files, and would slow drawing down.
        let place = |v: f64| if v.is_finite() { v.clamp(-1e6, 1e6) as f32 } else { 0.0 };
        (place(x * self.sx), place(y * self.sy))
    }

    fn move_to(&mut self, to: (f64, f64)) {
        let (x, y) = self.place(to);
        self.builder.move_to(x, y);
        (self.at, self.start) = (to, to);
    }

    fn line_to(&mut self, to: (f64, f64)) {
        let (x, y) = self.place(to);
        self.builder.line_to(x, y);
        self.at = to;
    }

    fn quad_to(&mut self, a: (f64, f64), to: (f64, f64)) {
        let ((ax, ay), (x, y)) = (self.place(a), self.place(to));
        self.builder.quad_to(ax, ay, x, y);
        self.at = to;
    }

    fn cubic_to(&mut self, a: (f64, f64), b: (f64, f64), to: (f64, f64)) {
        let ((ax, ay), (bx, by), (x, y)) = (self.place(a), self.place(b), self.place(to));
        self.builder.cubic_to(ax, ay, bx, by, x, y);
        self.at = to;
    }

    /// Part of an ellipse that begins where the pen is. Angles are in degrees.
    fn arc_to(&mut self, rx: f64, ry: f64, start: f64, sweep: f64) {
        if rx == 0.0 && ry == 0.0 || !(rx + ry + start + sweep).is_finite() {
            return;
        }
        // On an ellipse, the angle to a point is not the angle it is calculated with.
        let real = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            (sin * rx).atan2(cos * ry)
        };
        let sweep = sweep.clamp(-360.0, 360.0);
        let from = real(start);
        // Both ends are known now, but not how often to go around in between.
        let part = real(start + sweep) - from;
        let turns = ((sweep.to_radians() - part) / (2.0 * PI)).round();
        let to = from + part + turns * 2.0 * PI;
        let center = (self.at.0 - rx * from.cos(), self.at.1 - ry * from.sin());
        let steps = ((to - from).abs() / (PI / 2.0)).ceil().max(1.0);
        let step = (to - from) / steps;
        let reach = 4.0 / 3.0 * (step / 4.0).tan();
        let mut angle = from;
        for _ in 0..steps as usize {
            let next = angle + step;
            let on = |angle: f64, side: f64| {
                let (sin, cos) = angle.sin_cos();
                (center.0 + rx * (cos - side * sin), center.1 + ry * (sin + side * cos))
            };
            self.cubic_to(on(angle, reach), on(next, -reach), on(next, 0.0));
            angle = next;
        }
    }

    fn close(&mut self) {
        self.builder.close();
        self.at = self.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_stays_near_its_frame() {
        assert_eq!(presets().len(), 187);
        for name in presets().keys() {
            for (w, h) in [(100.0, 100.0), (300.0, 40.0), (20.0, 250.0)] {
                let shape = preset(name, &[], w, h);
                assert!(!shape.outlines.is_empty(), "{name} is empty");
                for outline in &shape.outlines {
                    let b = outline.path.bounds();
                    let room = 1.1 * w.max(h) as f32;
                    assert!(b.left() > -room && b.right() < w as f32 + room, "{name} {b:?}");
                    assert!(b.top() > -room && b.bottom() < h as f32 + room, "{name} {b:?}");
                }
            }
        }
    }

    #[test]
    fn an_ellipse_fills_its_frame() {
        let b = preset("ellipse", &[], 200.0, 100.0).outlines[0].path.compute_tight_bounds().unwrap();
        for (edge, wanted) in [(b.left(), 0.0), (b.top(), 0.0), (b.right(), 200.0), (b.bottom(), 100.0)] {
            assert!((edge - wanted).abs() < 0.1, "{b:?}");
        }
    }

    #[test]
    fn arcs_go_around_once() {
        // Going around twice would leave the inside empty.
        for name in ["ellipse", "roundRect", "can", "pie", "blockArc", "teardrop"] {
            let shape = preset(name, &[], 200.0, 100.0);
            let mut pixels = tiny_skia::Pixmap::new(200, 100).unwrap();
            let rule = tiny_skia::FillRule::EvenOdd;
            for outline in &shape.outlines {
                let paint = tiny_skia::Paint::default();
                pixels.fill_path(&outline.path, &paint, rule, tiny_skia::Transform::identity(), None);
            }
            let full = pixels.pixels().iter().filter(|p| p.alpha() > 128).count();
            assert!(full > 4_000, "{name}: {full}");
        }
    }

    #[test]
    fn dragging_a_knob_changes_the_shape() {
        let size = (200.0, 100.0);
        let knobs = preset("roundRect", &[], size.0, size.1).knobs;
        assert!((knobs[0].x - 16.667).abs() < 0.01, "{knobs:?}");
        let values = drag_knob("roundRect", &[], size, 0, (40.0, 0.0));
        assert_eq!(values.len(), 1);
        assert!((values[0].1 - 40_000.0).abs() < 50.0, "{values:?}");
        // Two values at once.
        let values = drag_knob("rightArrow", &[], size, 1, (120.0, 0.0));
        assert!((values[1].1 - 80_000.0).abs() < 50.0, "{values:?}");
        // The tail of a speech bubble goes wherever it is dragged.
        let values = drag_knob("wedgeRectCallout", &[], size, 0, (300.0, 150.0));
        let knob = &preset("wedgeRectCallout", &values, size.0, size.1).knobs[0];
        assert!((knob.x - 300.0).abs() < 0.5 && (knob.y - 150.0).abs() < 0.5, "{knob:?}");
    }
}
