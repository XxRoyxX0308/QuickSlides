//! The outlines of OpenDocument shapes: names that have to be translated, lists of points, paths
//! as in SVG, and paths whose numbers are calculated by formulas.

use crate::convert::{Draw, Drawn, Named, Outline, Part};
use crate::odp::{length, side};
use crate::ppt_shapes;
use crate::scene::Frame;
use crate::shapes;
use crate::xml::Element;
use std::cell::RefCell;
use std::collections::HashMap;

type Point = (f64, f64);

/// The part of a circle that a curve needs to look round.
const ROUND: f64 = 0.552_284_75;

/// Splits text into numbers, even if there is no space between them.
fn numbers(text: &str) -> Vec<f64> {
    let mut words = vec![String::new()];
    for c in text.chars() {
        let last = words.last().map_or("", String::as_str);
        let is_after_e = last.ends_with(['e', 'E']);
        let is_next = matches!(c, '-' | '+') && !is_after_e || c == '.' && last.contains(['.', 'e', 'E']);
        let is_part = c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E');
        if is_next || !is_part {
            words.push(String::new());
        }
        if is_part && let Some(last) = words.last_mut() {
            last.push(c);
        }
    }
    words.iter().filter_map(|word| word.parse().ok()).collect()
}

/// Left, top, width and height of the space that a path is drawn in.
pub fn view_box(e: &Element) -> Option<[f64; 4]> {
    numbers(e.attr("svg:viewBox")?).try_into().ok()
}

/// Reads `draw:points`.
pub fn points(list: &str) -> Vec<Point> {
    numbers(list).as_chunks::<2>().0.iter().map(|p| (p[0], p[1])).collect()
}

/// Lines from point to point.
pub fn lines(points: &[Point], is_closed: bool) -> Vec<Draw> {
    let mut steps: Vec<Draw> = points.iter().map(|(x, y)| Draw::Line(*x, *y)).collect();
    if let Some(first) = points.first() {
        steps[0] = Draw::Move(first.0, first.1);
    }
    steps.extend(is_closed.then_some(Draw::Close));
    steps
}

/// Puts a path from its own space into a frame.
pub fn fit(steps: Vec<Draw>, space: [f64; 4], frame: &Frame) -> Drawn {
    let [left, top, width, height] = space;
    let scale = |size: f64, own: f64| if own.abs() > 1e-9 { size / own } else { 1.0 };
    let (sx, sy) = (scale(frame.w, width), scale(frame.h, height));
    let point = |(x, y): Point| ((x - left) * sx, (y - top) * sy);
    let steps: Vec<Draw> = steps.into_iter().map(|step| moved(step, &point)).collect();
    let is_filled = steps.contains(&Draw::Close);
    let parts = vec![Part { steps, is_filled, has_line: true }];
    Drawn { width: frame.w, height: frame.h, parts }
}

fn moved(step: Draw, point: &dyn Fn(Point) -> Point) -> Draw {
    match step {
        Draw::Move(x, y) => {
            let (x, y) = point((x, y));
            Draw::Move(x, y)
        }
        Draw::Line(x, y) => {
            let (x, y) = point((x, y));
            Draw::Line(x, y)
        }
        Draw::Curve(points) => Draw::Curve(points.map(point)),
        Draw::Close => Draw::Close,
    }
}

/// The smallest box around a path: left, top, width and height.
pub fn bounds(steps: &[Draw]) -> [f64; 4] {
    let mut sides = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut add = |(x, y): Point| {
        sides = [sides[0].min(x), sides[1].min(y), sides[2].max(x), sides[3].max(y)];
    };
    for step in steps {
        match step {
            Draw::Move(x, y) | Draw::Line(x, y) => add((*x, *y)),
            Draw::Curve(points) => points.iter().for_each(|p| add(*p)),
            Draw::Close => {}
        }
    }
    if sides[0] > sides[2] { [0.0; 4] } else { [sides[0], sides[1], sides[2] - sides[0], sides[3] - sides[1]] }
}

/// Reads a path as in SVG.
pub fn svg(path: &str) -> Vec<Draw> {
    let mut steps = Vec::new();
    let (mut now, mut start): (Point, Point) = Default::default();
    // The point that the next smooth curve mirrors.
    let mut handle: Option<Point> = None;
    let is_command = |c: char| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E');
    let mut rest = path;
    while let Some(at) = rest.find(is_command) {
        let command = rest.as_bytes()[at] as char;
        rest = &rest[at + 1..];
        let end = rest.find(is_command).unwrap_or(rest.len());
        let numbers = numbers(&rest[..end]);
        rest = &rest[end..];
        let kind = command.to_ascii_uppercase();
        let count = match kind {
            'Z' => {
                steps.push(Draw::Close);
                (now, handle) = (start, None);
                continue;
            }
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => continue,
        };
        for (index, v) in numbers.chunks_exact(count).enumerate() {
            let base = if command.is_ascii_lowercase() { now } else { (0.0, 0.0) };
            let point = |at: usize| (base.0 + v[at], base.1 + v[at + 1]);
            let mirrored = handle.map_or(now, |h| (2.0 * now.0 - h.0, 2.0 * now.1 - h.1));
            let next = match kind {
                'M' if index == 0 => {
                    start = point(0);
                    steps.push(Draw::Move(start.0, start.1));
                    now = start;
                    continue;
                }
                'H' => (base.0 + v[0], now.1),
                'V' => (now.0, base.1 + v[0]),
                'C' | 'S' => {
                    let (a, b, end) =
                        if kind == 'C' { (point(0), point(2), point(4)) } else { (mirrored, point(0), point(2)) };
                    steps.push(Draw::Curve([a, b, end]));
                    (now, handle) = (end, Some(b));
                    continue;
                }
                'Q' | 'T' => {
                    let (middle, end) =
                        if kind == 'Q' { (point(0), point(2)) } else { (mirrored, point(0)) };
                    steps.push(simple_curve(now, middle, end));
                    (now, handle) = (end, Some(middle));
                    continue;
                }
                'A' => point(5),
                _ => point(0),
            };
            steps.push(Draw::Line(next.0, next.1));
            (now, handle) = (next, None);
        }
    }
    steps
}

/// A curve with only one handle.
fn simple_curve(from: Point, middle: Point, to: Point) -> Draw {
    let part = |a: Point| (a.0 + (middle.0 - a.0) * 2.0 / 3.0, a.1 + (middle.1 - a.1) * 2.0 / 3.0);
    Draw::Curve([part(from), part(to), to])
}

/// A part of an ellipse. Angles are in degrees, and go clockwise from the right.
fn arc(center: Point, radius: Point, from: f64, sweep: f64) -> Vec<Draw> {
    let count = (sweep.abs() / 90.0).ceil().clamp(1.0, 16.0);
    let step = (sweep / count).to_radians();
    let handle = 4.0 / 3.0 * (step / 4.0).tan();
    let curve = |index: usize| {
        let a = from.to_radians() + step * index as f64;
        let b = a + step;
        let point = |x: f64, y: f64| (center.0 + radius.0 * x, center.1 + radius.1 * y);
        Draw::Curve([
            point(a.cos() - handle * a.sin(), a.sin() + handle * a.cos()),
            point(b.cos() + handle * b.sin(), b.sin() - handle * b.cos()),
            point(b.cos(), b.sin()),
        ])
    };
    (0..count as usize).map(curve).collect()
}

/// A figure with equal sides, or a star.
pub fn polygon(corners: usize, sharpness: Option<f64>, frame: &Frame) -> Drawn {
    let corners = corners.clamp(3, 200);
    let count = if sharpness.is_some() { corners * 2 } else { corners };
    let point = |index: usize| {
        let angle = (index as f64 / count as f64 * 360.0 - 90.0).to_radians();
        let size = sharpness.filter(|_| index % 2 == 1).map_or(1.0, |sharpness| 1.0 - sharpness);
        (0.5 + angle.cos() * 0.5 * size, 0.5 + angle.sin() * 0.5 * size)
    };
    let points: Vec<Point> = (0..count).map(point).collect();
    fit(lines(&points, true), [0.0, 0.0, 1.0, 1.0], frame)
}

// ---- Shapes with formulas ----

/// The outline of `draw:custom-shape`. The frame can be flipped to fit it.
pub fn custom(geometry: &Element, frame: &mut Frame, has_text: bool) -> Outline {
    let is_on = |name: &str| geometry.attr(name) == Some("true");
    frame.flip_h = is_on("draw:mirror-horizontal");
    frame.flip_v = is_on("draw:mirror-vertical");
    if frame.flip_h != frame.flip_v {
        // The turn is mirrored as well.
        frame.turn = -frame.turn;
    }
    let kind = geometry.attr("draw:type").unwrap_or_default();
    let modifiers = numbers(geometry.attr("draw:modifiers").unwrap_or_default());

    let mut own = *frame;
    let named = preset(kind, &modifiers, &mut own);
    // Text is never upside down here.
    if let Some(named) = &named
        && !(own.flip_v && has_text && !is_even(named.0))
    {
        *frame = own;
        frame.flip_v &= !(has_text && is_even(named.0));
        return Ok(named.clone());
    }
    let Some(mut drawn) = drawn(geometry, &modifiers, frame) else {
        *frame = own;
        return Ok(named.unwrap_or(("rect", Vec::new())));
    };
    if frame.flip_v && has_text {
        frame.flip_v = false;
        let height = drawn.height;
        for step in drawn.parts.iter_mut().flat_map(|part| &mut part.steps) {
            *step = moved(*step, &|(x, y)| (x, height - y));
        }
    }
    Err(drawn)
}

/// Whether an outline looks the same upside down.
fn is_even(name: &str) -> bool {
    const NAMES: [&str; 12] = [
        "rect", "roundRect", "ellipse", "diamond", "octagon", "plus", "donut", "rightArrow",
        "leftArrow", "leftRightArrow", "flowChartProcess", "flowChartConnector",
    ];
    NAMES.contains(&name)
}

/// The name of an outline that PowerPoint knows as well.
fn preset(kind: &str, modifiers: &[f64], frame: &mut Frame) -> Option<Named> {
    if let Some(name) = kind.strip_prefix("ooxml-") {
        let name = shapes::known(name)?;
        // These come from PowerPoint itself, with the same values.
        let names = shapes::value_names(name).map(|value| value.0);
        return Some((name, names.zip(modifiers.iter().copied()).collect()));
    }
    let number = match kind.strip_prefix("mso-spt") {
        Some(number) => number.parse().ok()?,
        None => NUMBERS.iter().find(|(name, _)| *name == kind)?.1,
    };
    // The numbers of drawn outlines and lettering.
    if matches!(number, 0 | 75 | 100 | 136..=175) {
        return None;
    }
    let adjust = |index: u16| {
        let value = modifiers.get(index as usize - 1)?;
        // Angles were counted in smaller parts.
        let is_angle = number == 19 || number == 95 && index == 1;
        Some(if is_angle { value * 65_536.0 } else { *value })
    };
    let (name, values) = ppt_shapes::outline(number as usize, &adjust, frame);
    // Without a translation for its values, the drawn outline is closer.
    (!values.is_empty() || modifiers.is_empty()).then_some((name, values))
}

/// The names of LibreOffice, and the old numbers of PowerPoint.
const NUMBERS: [(&str, u16); 90] = [
    ("rectangle", 1), ("round-rectangle", 2), ("ellipse", 3), ("diamond", 4),
    ("isosceles-triangle", 5), ("right-triangle", 6), ("parallelogram", 7), ("trapezoid", 8),
    ("hexagon", 9), ("octagon", 10), ("cross", 11), ("star5", 12), ("right-arrow", 13),
    ("pentagon-right", 15), ("cube", 16), ("can", 22), ("ring", 23), ("line-callout-1", 41),
    ("line-callout-2", 42), ("chevron", 55), ("pentagon", 56), ("forbidden", 57), ("star8", 58),
    ("rectangular-callout", 61), ("round-rectangular-callout", 62), ("round-callout", 63),
    ("paper", 65), ("left-arrow", 66), ("down-arrow", 67), ("up-arrow", 68),
    ("left-right-arrow", 69), ("up-down-arrow", 70), ("bang", 72), ("lightning", 73),
    ("heart", 74), ("quad-arrow", 76), ("left-arrow-callout", 77), ("right-arrow-callout", 78),
    ("up-arrow-callout", 79), ("down-arrow-callout", 80), ("left-right-arrow-callout", 81),
    ("up-down-arrow-callout", 82), ("quad-arrow-callout", 83), ("quad-bevel", 84),
    ("left-bracket", 85), ("right-bracket", 86), ("left-brace", 87), ("right-brace", 88),
    ("star24", 92), ("striped-right-arrow", 93), ("notched-right-arrow", 94), ("block-arc", 95),
    ("smiley", 96), ("vertical-scroll", 97), ("horizontal-scroll", 98), ("circular-arrow", 99),
    ("cloud-callout", 106), ("flowchart-process", 109), ("flowchart-decision", 110),
    ("flowchart-data", 111), ("flowchart-predefined-process", 112),
    ("flowchart-internal-storage", 113), ("flowchart-document", 114),
    ("flowchart-multidocument", 115), ("flowchart-terminator", 116),
    ("flowchart-preparation", 117), ("flowchart-manual-input", 118),
    ("flowchart-manual-operation", 119), ("flowchart-connector", 120), ("flowchart-card", 121),
    ("flowchart-punched-tape", 122), ("flowchart-summing-junction", 123), ("flowchart-or", 124),
    ("flowchart-collate", 125), ("flowchart-sort", 126), ("flowchart-extract", 127),
    ("flowchart-merge", 128), ("flowchart-stored-data", 130), ("flowchart-sequential-access", 131),
    ("flowchart-magnetic-disk", 132), ("flowchart-direct-access-storage", 133),
    ("flowchart-display", 134), ("flowchart-delay", 135), ("flowchart-alternate-process", 176),
    ("flowchart-off-page-connector", 177), ("sun", 183), ("moon", 184), ("bracket-pair", 185),
    ("brace-pair", 186), ("star4", 187),
];

/// Everything that formulas can refer to.
struct Formulas<'a> {
    equations: HashMap<&'a str, &'a str>,
    known: RefCell<HashMap<&'a str, f64>>,
    modifiers: &'a [f64],
    names: [(&'static str, f64); 13],
}

fn drawn(geometry: &Element, modifiers: &[f64], frame: &Frame) -> Option<Drawn> {
    let space = view_box(geometry).unwrap_or([0.0, 0.0, 21_600.0, 21_600.0]);
    let [left, top, width, height] = space;
    // In hundredths of a millimeter.
    let real = |points: f64| points / 72.0 * 2540.0;
    let equations = geometry.all("draw:equation");
    let formulas = Formulas {
        equations: equations.filter_map(|e| Some((e.attr("draw:name")?, e.attr("draw:formula")?))).collect(),
        known: RefCell::default(),
        modifiers,
        names: [
            ("left", left),
            ("top", top),
            ("right", left + width),
            ("bottom", top + height),
            ("width", width),
            ("height", height),
            ("logwidth", real(frame.w)),
            ("logheight", real(frame.h)),
            ("xstretch", 0.0),
            ("ystretch", 0.0),
            ("pi", std::f64::consts::PI),
            ("hasstroke", 1.0),
            ("hasfill", 1.0),
        ],
    };
    let parts = formulas.path(geometry.attr("draw:enhanced-path")?);
    // Files from PowerPoint have a space for every part. The first one has to do.
    let own = ["drawooo:sub-view-size", "loext:sub-view-size"].iter().find_map(|name| geometry.attr(name));
    let space = match own.map(numbers).as_deref() {
        Some([w, h, ..]) if *w > 0.0 && *h > 0.0 => [0.0, 0.0, *w, *h],
        // Without a size, it is the one of the shape.
        _ if width <= 0.0 || height <= 0.0 => [0.0, 0.0, real(frame.w), real(frame.h)],
        _ => space,
    };
    let fitted = |part: Part| Part { steps: fit(part.steps, space, frame).parts.remove(0).steps, ..part };
    let parts: Vec<Part> = parts.into_iter().map(fitted).collect();
    (!parts.is_empty()).then_some(Drawn { width: frame.w, height: frame.h, parts })
}

impl<'a> Formulas<'a> {
    fn value(&self, text: &str) -> f64 {
        let mut reader = Reader { formulas: self, rest: text };
        let value = reader.sum(0);
        if value.is_finite() { value } else { 0.0 }
    }

    fn equation(&self, name: &str) -> f64 {
        let Some((name, formula)) = self.equations.get_key_value(name) else { return 0.0 };
        if let Some(value) = self.known.borrow().get(name) {
            return *value;
        }
        // Whoever refers to itself gets zero.
        self.known.borrow_mut().insert(name, 0.0);
        let value = self.value(formula);
        self.known.borrow_mut().insert(name, value);
        value
    }

    fn path(&self, text: &str) -> Vec<Part> {
        let mut commands: Vec<(char, Vec<f64>)> = Vec::new();
        for mut word in text.split(|c: char| c.is_whitespace() || c == ',') {
            while let Some(command) = word.chars().next().filter(char::is_ascii_uppercase) {
                commands.push((command, Vec::new()));
                word = &word[1..];
            }
            if let Some(last) = commands.last_mut().filter(|_| !word.is_empty()) {
                last.1.push(self.value(word));
            }
        }
        let empty = Part { steps: Vec::new(), is_filled: true, has_line: true };
        let mut parts = vec![empty.clone()];
        let mut now: Point = (0.0, 0.0);
        for (command, values) in &commands {
            let part = parts.last_mut().expect("there is always one");
            let count = match command {
                'M' | 'L' | 'X' | 'Y' => 2,
                'Q' | 'G' => 4,
                'C' | 'T' | 'U' => 6,
                'A' | 'B' | 'V' | 'W' => 8,
                'Z' => {
                    part.steps.push(Draw::Close);
                    continue;
                }
                'F' => {
                    part.is_filled = false;
                    continue;
                }
                'S' => {
                    part.has_line = false;
                    continue;
                }
                'N' => {
                    parts.push(empty.clone());
                    continue;
                }
                _ => continue,
            };
            for (index, v) in values.chunks_exact(count).enumerate() {
                let point = |at: usize| (v[at], v[at + 1]);
                let curve = match command {
                    'M' if index == 0 => vec![Draw::Move(v[0], v[1])],
                    'M' | 'L' => vec![Draw::Line(v[0], v[1])],
                    'C' => vec![Draw::Curve([point(0), point(2), point(4)])],
                    'Q' => vec![simple_curve(now, point(0), point(2))],
                    // Quarters of an ellipse that begin along one axis.
                    'X' | 'Y' => {
                        let (dx, dy) = ((v[0] - now.0) * ROUND, (v[1] - now.1) * ROUND);
                        let is_flat = (*command == 'X') == (index % 2 == 0);
                        let (a, b) = if is_flat {
                            ((now.0 + dx, now.1), (v[0], v[1] - dy))
                        } else {
                            ((now.0, now.1 + dy), (v[0] - dx, v[1]))
                        };
                        vec![Draw::Curve([a, b, point(0)])]
                    }
                    'G' => {
                        let (sin, cos) = v[2].to_radians().sin_cos();
                        let center = (now.0 - v[0] * cos, now.1 - v[1] * sin);
                        arc(center, (v[0], v[1]), v[2], v[3])
                    }
                    'T' | 'U' => {
                        let sweep = (v[5] - v[4]).rem_euclid(360.0);
                        let sweep = if sweep == 0.0 { 360.0 } else { sweep };
                        let (sin, cos) = v[4].to_radians().sin_cos();
                        let first = (v[0] + v[2] * cos, v[1] + v[3] * sin);
                        let is_new = *command == 'U';
                        let first = if is_new { Draw::Move(first.0, first.1) } else { Draw::Line(first.0, first.1) };
                        let rest = arc(point(0), point(2), v[4], sweep);
                        std::iter::once(first).chain(rest).collect()
                    }
                    // In a box, from the direction of one point to the one of another.
                    _ => {
                        let center = ((v[0] + v[2]) / 2.0, (v[1] + v[3]) / 2.0);
                        let radius = ((v[2] - v[0]).abs() / 2.0, (v[3] - v[1]).abs() / 2.0);
                        let angle = |p: Point| {
                            let y = (p.1 - center.1) / radius.1.max(1e-9);
                            y.atan2((p.0 - center.0) / radius.0.max(1e-9)).to_degrees()
                        };
                        let (from, to) = (angle(point(4)), angle(point(6)));
                        let is_clockwise = matches!(command, 'V' | 'W');
                        let sweep = if is_clockwise {
                            (to - from).rem_euclid(360.0)
                        } else {
                            -(from - to).rem_euclid(360.0)
                        };
                        let (sin, cos) = from.to_radians().sin_cos();
                        let (x, y) = (center.0 + radius.0 * cos, center.1 + radius.1 * sin);
                        let is_new = matches!(command, 'B' | 'V');
                        let first = if is_new { Draw::Move(x, y) } else { Draw::Line(x, y) };
                        std::iter::once(first).chain(arc(center, radius, from, sweep)).collect()
                    }
                };
                now = match curve.last() {
                    Some(Draw::Move(x, y) | Draw::Line(x, y)) => (*x, *y),
                    Some(Draw::Curve(points)) => points[2],
                    _ => now,
                };
                part.steps.extend(curve);
            }
        }
        parts.retain(|part| !part.steps.is_empty());
        parts
    }
}

/// Calculates one formula.
struct Reader<'a, 'b> {
    formulas: &'a Formulas<'b>,
    rest: &'a str,
}

impl Reader<'_, '_> {
    fn takes(&mut self, sign: char) -> bool {
        self.rest = self.rest.trim_start();
        let rest = self.rest.strip_prefix(sign);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn word(&mut self, is_part: fn(char) -> bool) -> &str {
        let end = self.rest.find(|c| !is_part(c)).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        word
    }

    fn sum(&mut self, depth: usize) -> f64 {
        let mut value = self.product(depth);
        loop {
            if self.takes('+') {
                value += self.product(depth);
            } else if self.takes('-') {
                value -= self.product(depth);
            } else {
                return value;
            }
        }
    }

    fn product(&mut self, depth: usize) -> f64 {
        let mut value = self.single(depth);
        loop {
            if self.takes('*') {
                value *= self.single(depth);
            } else if self.takes('/') {
                let by = self.single(depth);
                value = if by == 0.0 { 0.0 } else { value / by };
            } else {
                return value;
            }
        }
    }

    fn single(&mut self, depth: usize) -> f64 {
        if depth > 60 {
            self.rest = "";
            return 0.0;
        }
        if self.takes('-') {
            return -self.single(depth + 1);
        }
        if self.takes('+') {
            return self.single(depth + 1);
        }
        if self.takes('(') {
            let value = self.sum(depth + 1);
            self.takes(')');
            return value;
        }
        let formulas = self.formulas;
        if self.takes('$') {
            let index: usize = self.word(|c| c.is_ascii_digit()).parse().unwrap_or(usize::MAX);
            return formulas.modifiers.get(index).copied().unwrap_or(0.0);
        }
        if self.takes('?') {
            let name = self.word(|c| !c.is_whitespace() && !"+-*/(),".contains(c)).to_owned();
            return formulas.equation(&name);
        }
        if self.rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return self.word(|c| c.is_ascii_digit() || c == '.').parse().unwrap_or(0.0);
        }
        let name = self.word(|c| c.is_ascii_alphanumeric()).to_owned();
        if name.is_empty() {
            self.rest = "";
            return 0.0;
        }
        if !self.takes('(') {
            return formulas.names.iter().find(|n| n.0 == name).map_or(0.0, |n| n.1);
        }
        let mut values = [self.sum(depth + 1), 0.0, 0.0];
        for value in &mut values[1..] {
            if self.takes(',') {
                *value = self.sum(depth + 1);
            }
        }
        self.takes(')');
        let [a, b, c] = values;
        match name.as_str() {
            "abs" => a.abs(),
            "sqrt" => a.max(0.0).sqrt(),
            "sin" => a.sin(),
            "cos" => a.cos(),
            "tan" => a.tan(),
            "atan" => a.atan(),
            "atan2" => a.atan2(b),
            "min" => a.min(b),
            "max" => a.max(b),
            "if" if a > 0.0 => b,
            "if" => c,
            _ => 0.0,
        }
    }
}

/// Reads `draw:transform`, which first turns and then moves. Gives the angle in degrees
/// clockwise, and the way.
pub fn transform(text: &str) -> (f64, Point) {
    let (mut turn, mut way) = (0.0, (0.0, 0.0));
    for part in text.split(')') {
        let Some((name, values)) = part.split_once('(') else { continue };
        let words = || values.split([' ', ',']).filter(|word| !word.is_empty());
        match name.trim() {
            "rotate" => {
                let angle: f64 = words().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
                let (sin, cos) = angle.sin_cos();
                way = (way.0 * cos + way.1 * sin, way.1 * cos - way.0 * sin);
                turn -= angle.to_degrees();
            }
            "translate" => {
                let mut sides = words().map(|v| length(v).unwrap_or(0.0));
                way.0 += sides.next().unwrap_or(0.0);
                way.1 += sides.next().unwrap_or(0.0);
            }
            _ => {}
        }
    }
    (turn, way)
}

/// The place of a shape on its slide.
pub fn frame(e: &Element) -> Frame {
    let side = |name: &str| side(e, name).unwrap_or(0.0);
    let (w, h) = (side("svg:width").abs(), side("svg:height").abs());
    let mut frame = Frame { x: side("svg:x"), y: side("svg:y"), w, h, ..Frame::default() };
    if let Some(text) = e.attr("draw:transform") {
        let (turn, way) = transform(text);
        // The middle of the shape goes around the corner of the slide.
        let (sin, cos) = turn.to_radians().sin_cos();
        let (x, y) = frame.center();
        let (x, y) = (x * cos - y * sin + way.0, x * sin + y * cos + way.1);
        (frame.x, frame.y) = (x - w / 2.0, y - h / 2.0);
        // PowerPoint writes angles with few digits, and a quarter would not be a whole one.
        let whole = turn.round();
        frame.turn = if (turn - whole).abs() < 0.01 { whole } else { turn }.rem_euclid(360.0);
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    #[test]
    fn paths_are_read_in_all_their_forms() {
        assert_eq!(numbers("1-2.5.5e1,3"), [1.0, -2.5, 5.0, 3.0]);
        let steps = svg("M10 10h20v-5l-5 5z m1 1 2 2");
        let wanted = [
            Draw::Move(10.0, 10.0),
            Draw::Line(30.0, 10.0),
            Draw::Line(30.0, 5.0),
            Draw::Line(25.0, 10.0),
            Draw::Close,
            Draw::Move(11.0, 11.0),
            Draw::Line(13.0, 13.0),
        ];
        assert_eq!(steps, wanted);
        // The handle of a smooth curve is the mirrored one before.
        let steps = svg("M0 0c0 10 10 10 10 0s10-10 10 0");
        assert_eq!(steps[2], Draw::Curve([(10.0, -10.0), (20.0, -10.0), (20.0, 0.0)]));
    }

    #[test]
    fn formulas_are_calculated() {
        let geometry = xml::build(
            r#"<draw:enhanced-geometry xmlns:draw="urn:x" svg:viewBox="0 0 100 100" draw:type="non-primitive"
                draw:enhanced-path="M ?a 0 L right ?b 0 $0 Z N"><draw:equation draw:name="a" draw:formula="if(1-2,5,min(20, 30)+-2*3)"/>
                <draw:equation draw:name="b" draw:formula="?a+(width/ 2)"/></draw:enhanced-geometry>"#,
        );
        let mut frame = Frame { w: 200.0, h: 100.0, ..Frame::default() };
        let modifiers = Element { attrs: geometry.attrs.clone(), ..geometry.clone() }.with("draw:modifiers", "40");
        let Err(drawn) = custom(&modifiers, &mut frame, false) else { panic!("this has no name") };
        let wanted =
            [Draw::Move(28.0, 0.0), Draw::Line(200.0, 64.0), Draw::Line(0.0, 40.0), Draw::Close];
        assert_eq!(drawn.parts.len(), 1);
        assert_eq!(drawn.parts[0].steps, wanted);
        assert!(drawn.is_filled());
    }

    #[test]
    fn turned_shapes_are_found() {
        let shape = |transform: &str| {
            let e = Element::new("draw:rect").with("svg:width", "20pt").with("svg:height", "10pt");
            frame(&e.with("draw:transform", transform))
        };
        // A quarter to the left around the upper left corner of the slide.
        let turned = shape("rotate (1.5707963267949) translate (30pt 50pt)");
        assert!((turned.turn - 270.0).abs() < 1e-6);
        let (x, y) = turned.center();
        assert!((x - 35.0).abs() < 1e-6 && (y - 40.0).abs() < 1e-6, "{x} {y}");
        assert_eq!(shape("rotate(-1.5708) translate(1in 1in)").turn, 90.0);
        assert!((shape("rotate(-0.5)").turn - 0.5_f64.to_degrees()).abs() < 1e-9);
    }
}
