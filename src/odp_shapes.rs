//! Everything that stands on the slides of OpenDocument presentations: shapes, pictures, tables,
//! and how they are filled.

use crate::colors::Color;
use crate::convert::{
    self, Body, Cell, Dash, Draw, Filling, Ink, Kind, Outline, Paragraph, Spread, Stroke, Thing,
};
use crate::images;
use crate::odp::{Chain, Page, Source, Text, color, find, length, letters, share, side};
use crate::odp_paths as paths;
use crate::scene::Frame;
use crate::style::Tip;
use crate::words::Anchor;
use crate::xml::{Element, is_true};

const GRAPHIC: &str = "style:graphic-properties";

/// The things on a slide or master.
pub fn read(e: &Element, page: &Page) -> Vec<Thing> {
    let mut texts = 0;
    e.elements().filter_map(|e| thing(e, page, &mut texts)).collect()
}

// ---- Looks ----

/// How something of this size is filled, if its styles say so.
pub fn filling(source: &Source, chain: &[&Element], group: &str, size: (f64, f64)) -> Option<Filling> {
    let get = |name: &str| find(chain, group, name);
    let named = |kind: &str, attribute: &str| source.named(kind, get(attribute)?);
    let alpha = get("draw:opacity").and_then(share).unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    let front = get("draw:fill-color").and_then(color).unwrap_or(USUAL_COLOR);
    let front = Color { a: alpha, ..front };
    let special = match get("draw:fill")? {
        "none" => return Some(Filling::None),
        "bitmap" => named("draw:fill-image", "draw:fill-image-name")
            .and_then(|e| source.picture(e.attr("xlink:href")?))
            .map(|index| Filling::Picture(index, spread(source, index, &get, size))),
        "hatch" => named("draw:hatch", "draw:fill-hatch-name").map(|hatch| {
            let is_solid = get("draw:fill-hatch-solid") == Some("true");
            let back = if is_solid { front } else { Color { a: 0.0, ..Color::WHITE } };
            let ink = hatch.attr("draw:color").and_then(color).unwrap_or(Color::BLACK);
            Filling::Pattern(pattern(hatch), Ink::Own(ink), Ink::Own(back))
        }),
        kind => {
            let colors = named("draw:gradient", "draw:fill-gradient-name").filter(|_| kind == "gradient");
            let opacity = named("draw:opacity", "draw:opacity-name");
            blend(colors, opacity, front)
        }
    };
    Some(special.unwrap_or(Filling::Solid(Ink::Own(front))))
}

/// The color of shapes that say nothing about it.
const USUAL_COLOR: Color = Color::rgb(0x72, 0x9F, 0xCF);

/// How a picture covers a shape of this size.
fn spread<'a>(source: &Source, index: usize, get: &dyn Fn(&str) -> Option<&'a str>, size: (f64, f64)) -> Spread {
    let kind = get("style:repeat").unwrap_or("repeat");
    let own = images::natural_size(&source.media.borrow()[index].bytes).unwrap_or(size);
    if kind == "stretch" || own.0 <= 0.0 || own.1 <= 0.0 {
        return Spread::Whole([0.0; 4]);
    }
    // Shares are those of the shape, and zero stands for the size of the picture.
    let side = |name: &str, whole: f64, own: f64| {
        let text = get(name).unwrap_or_default();
        let wanted = share(text).map(|share| share * whole).or_else(|| length(text));
        wanted.filter(|side| *side > 0.0).unwrap_or(own)
    };
    let (w, h) = (side("draw:fill-image-width", size.0, own.0), side("draw:fill-image-height", size.1, own.1));
    let (place, x, y) = match get("draw:fill-image-ref-point").unwrap_or("center") {
        "top-left" => ("tl", 0.0, 0.0),
        "top" => ("t", 0.5, 0.0),
        "top-right" => ("tr", 1.0, 0.0),
        "left" => ("l", 0.0, 0.5),
        "right" => ("r", 1.0, 0.5),
        "bottom-left" => ("bl", 0.0, 1.0),
        "bottom" => ("b", 0.5, 1.0),
        "bottom-right" => ("br", 1.0, 1.0),
        _ => ("ctr", 0.5, 0.5),
    };
    if kind == "repeat" {
        return Spread::Tiles((w / own.0, h / own.1), place);
    }
    let (free_x, free_y) = (1.0 - w / size.0.max(1.0), 1.0 - h / size.1.max(1.0));
    Spread::Whole([free_x * x, free_y * y, free_x * (1.0 - x), free_y * (1.0 - y)])
}

fn pattern(hatch: &Element) -> &'static str {
    let angle = degrees(hatch.attr("draw:rotation")).rem_euclid(180.0);
    let is_slanted = (22.5..67.5).contains(&angle) || (112.5..157.5).contains(&angle);
    match hatch.attr("draw:style") {
        Some("double" | "triple") if is_slanted => "openDmnd",
        Some("double" | "triple") => "smGrid",
        _ if !is_slanted && (67.5..112.5).contains(&angle) => "ltVert",
        _ if !is_slanted => "ltHorz",
        _ if angle < 90.0 => "ltUpDiag",
        _ => "ltDnDiag",
    }
}

/// Reads an angle, which older files count in tenths of degrees.
fn degrees(text: Option<&str>) -> f64 {
    let Some(text) = text else { return 0.0 };
    let number = |text: &str| text.trim().parse::<f64>().unwrap_or(0.0);
    match text.strip_suffix("deg") {
        Some(text) => number(text),
        None => text.strip_suffix("rad").map_or(number(text) / 10.0, |text| number(text).to_degrees()),
    }
}

/// Colors that go over into each other, or that fade away, or both.
fn blend(colors: Option<&Element>, opacity: Option<&Element>, front: Color) -> Option<Filling> {
    let e = colors.or(opacity)?;
    let ink = |e: &Element, name: &str, intensity: &str| {
        let own = e.attr(name).and_then(color).unwrap_or(Color::BLACK);
        let light = e.attr(intensity).and_then(share).unwrap_or(1.0) as f32;
        Color { a: front.a, ..Color::BLACK.mix(own, light.clamp(0.0, 1.0)) }
    };
    let inks = match colors {
        None => vec![(0.0, front)],
        Some(e) => {
            // Newer files can have more than two colors.
            let stop = |e: &Element| {
                let own = e.attr("loext:color-value").and_then(color)?;
                Some((e.number("svg:offset")?, Color { a: front.a, ..own }))
            };
            let stops = e.elements().filter(|e| e.local() == "gradient-stop");
            let stops: Vec<(f64, Color)> = stops.filter_map(stop).collect();
            if stops.len() > 1 {
                stops
            } else {
                vec![
                    (0.0, ink(e, "draw:start-color", "draw:start-intensity")),
                    (1.0, ink(e, "draw:end-color", "draw:end-intensity")),
                ]
            }
        }
    };
    // Before the border there is only the first color.
    let border = |e: &Element| e.attr("draw:border").and_then(share).unwrap_or(0.0).clamp(0.0, 0.99);
    let shift = colors.map_or(0.0, border);
    let inks: Vec<(f64, Color)> =
        inks.into_iter().map(|(at, ink)| (shift + at * (1.0 - shift), ink)).collect();
    let stops: Vec<(f64, Color)> = match opacity {
        None => inks,
        Some(e) => {
            let shift = border(e);
            let end = |name: &str| e.attr(name).and_then(share).unwrap_or(1.0).clamp(0.0, 1.0);
            let (start, end) = (end("draw:start"), end("draw:end"));
            let alpha = |at: f64| start + (end - start) * ((at - shift) / (1.0 - shift)).clamp(0.0, 1.0);
            let mut places: Vec<f64> = inks.iter().map(|stop| stop.0).chain([0.0, shift, 1.0]).collect();
            places.sort_by(f64::total_cmp);
            places.dedup();
            places.into_iter().map(|at| (at, Color { a: alpha(at) as f32, ..color_at(&inks, at) })).collect()
        }
    };
    let stops: Vec<(f64, Ink)> = stops.into_iter().map(|(at, color)| (at, Ink::Own(color))).collect();
    let angle = 90.0 - degrees(e.attr("draw:angle"));
    Some(match e.attr("draw:style").unwrap_or("linear") {
        "linear" => Filling::Gradient(stops, Some(angle)),
        "axial" => {
            // From the middle to both sides.
            let there = stops.iter().rev().map(|(at, ink)| (0.5 - at / 2.0, *ink));
            let back = stops.iter().map(|(at, ink)| (0.5 + at / 2.0, *ink));
            Filling::Gradient(there.chain(back).collect(), Some(angle))
        }
        // From the outside to the middle.
        _ => Filling::Gradient(stops.into_iter().map(|(at, ink)| (1.0 - at, ink)).collect(), None),
    })
}

/// The color at a place between others.
fn color_at(stops: &[(f64, Color)], at: f64) -> Color {
    let after = stops.iter().position(|stop| stop.0 >= at).unwrap_or(stops.len() - 1);
    let (a, b) = (stops[after.saturating_sub(1)], stops[after]);
    let share = if b.0 > a.0 { ((at - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
    a.1.mix(b.1, share as f32)
}

/// The line around something, if its styles say so.
fn stroke(source: &Source, chain: &[&Element]) -> Option<Option<Stroke>> {
    let get = |name: &str| find(chain, GRAPHIC, name);
    let kind = get("draw:stroke")?;
    if kind == "none" {
        return Some(None);
    }
    let alpha = get("svg:stroke-opacity").and_then(share).unwrap_or(1.0) as f32;
    let ink = get("svg:stroke-color").and_then(color).unwrap_or(Color::BLACK);
    // Lines without a width are as thin as possible.
    let width = get("svg:stroke-width").and_then(length).filter(|w| *w > 0.0).unwrap_or(0.5);
    let dash = get("draw:stroke-dash").filter(|_| kind == "dash");
    let dash = dash.and_then(|name| source.named("draw:stroke-dash", name));
    let tip = |name: &str| get(name).map_or(Tip::None, tip);
    Some(Some(Stroke {
        width,
        ink: Ink::Own(Color { a: alpha, ..ink }),
        dash: match dash {
            Some(dash) => dashes(dash, width),
            None => Dash::Usual(if kind == "dash" { "dash" } else { "solid" }),
        },
        start: tip("draw:marker-start"),
        end: tip("draw:marker-end"),
    }))
}

/// The ends of lines only have names.
fn tip(name: &str) -> Tip {
    let name = name.to_lowercase();
    let has = |part: &str| name.contains(part);
    match () {
        _ if name.is_empty() => Tip::None,
        _ if has("circle") || has("oval") => Tip::Oval,
        _ if has("diamond") || has("square") => Tip::Diamond,
        _ if has("concave") || has("stealth") => Tip::Stealth,
        _ if has("line") || has("open") => Tip::Arrow,
        _ => Tip::Triangle,
    }
}

/// Two kinds of dashes can follow each other, each several times.
fn dashes(e: &Element, width: f64) -> Dash {
    let size = |name: &str| {
        let text = e.attr(name)?;
        share(text).or_else(|| Some(length(text)? / width.max(0.1)))
    };
    let gap = size("draw:distance").unwrap_or(1.0);
    let mut parts = Vec::new();
    for name in ["draw:dots1", "draw:dots2"] {
        let count = e.number(name).unwrap_or(0.0).clamp(0.0, 20.0) as usize;
        let length = size(&format!("{name}-length")).unwrap_or(1.0);
        parts.extend(std::iter::repeat_n((length, gap), count));
    }
    if parts.is_empty() { Dash::Usual("solid") } else { Dash::Own(parts) }
}

fn shadow(chain: &[&Element]) -> Option<(Ink, (f64, f64), f64)> {
    let get = |name: &str| find(chain, GRAPHIC, name);
    if get("draw:shadow") != Some("visible") {
        return None;
    }
    let alpha = get("draw:shadow-opacity").and_then(share).unwrap_or(1.0) as f32;
    let ink = get("draw:shadow-color").and_then(color).unwrap_or(Color::rgb(128, 128, 128));
    let way = |name: &str| get(name).and_then(length).unwrap_or(8.5);
    let blur = get("loext:shadow-blur").or(get("draw:shadow-blur")).and_then(length).unwrap_or(0.0);
    let offset = (way("draw:shadow-offset-x"), way("draw:shadow-offset-y"));
    Some((Ink::Own(Color { a: alpha, ..ink }), offset, blur))
}

// ---- Things ----

/// The styles of one thing.
struct Look<'a> {
    /// All that count for it.
    all: Chain<'a>,
    /// Those that its master does not have.
    own: Chain<'a>,
}

fn look<'a>(e: &Element, page: &Page<'a>, is_placeholder: bool) -> Look<'a> {
    let source = page.source;
    let mut all = match e.attr("presentation:style-name") {
        Some(name) => source.chain("presentation", name),
        None => source.chain("graphic", e.attr("draw:style-name").unwrap_or_default()),
    };
    let start = format!("{}-", page.master);
    let is_shared = |style: &&Element| style.attr("style:name").is_some_and(|name| name.starts_with(&start));
    let count = all.iter().position(is_shared).filter(|_| is_placeholder && !page.is_master);
    let own = count.map(|count| all[..count].to_vec());
    all.extend(source.usual("graphic"));
    Look { own: own.unwrap_or_else(|| all.clone()), all }
}

/// Which placeholder a frame is.
fn placeholder(e: &Element, page: &Page, texts: &mut usize) -> Option<(&'static str, usize)> {
    Some(match e.attr("presentation:class")? {
        "title" => ("title", 0),
        "subtitle" => ("subTitle", 1),
        "outline" if page.is_master => ("body", 1),
        "outline" => {
            *texts += 1;
            // The numbers 10 to 12 belong to the footers.
            ("body", if *texts < 10 { *texts } else { *texts + 10 })
        }
        "date-time" => ("dt", 10),
        "footer" => ("ftr", 11),
        "page-number" => ("sldNum", 12),
        _ => return None,
    })
}

fn thing(e: &Element, page: &Page, texts: &mut usize) -> Option<Thing> {
    let class = e.attr("presentation:class");
    // PowerPoint puts its layouts into masters. The text in places for pictures and other things
    // only says what to do there.
    let is_prompt = page.is_master && e.child("draw:text-box").is_some() && matches!(
        class,
        Some("graphic" | "object" | "chart" | "table" | "orgchart")
    );
    let is_unseen = matches!(e.attr("draw:display"), Some("none" | "printer"))
        || matches!(class, Some("notes" | "page" | "handout" | "header"));
    if is_unseen || is_prompt {
        return None;
    }
    let child_text = |name: &str| e.child(name).map(Element::text).unwrap_or_default();
    let description = [child_text("svg:desc"), child_text("svg:title")];
    let mut thing = Thing {
        name: e.attr("draw:name").unwrap_or_default().to_owned(),
        description: description.into_iter().find(|text| !text.is_empty()).unwrap_or_default(),
        frame: paths::frame(e),
        ..Thing::default()
    };
    let filled = |thing: &mut Thing, outline: Outline| {
        thing.outline = outline;
        dress(thing, e, e, page, None);
    };
    match e.name.as_str() {
        // A link around a shape.
        "draw:a" => return e.elements().find_map(|e| self::thing(e, page, texts)),
        "draw:g" => {
            let things: Vec<Thing> = e.elements().filter_map(|e| self::thing(e, page, texts)).collect();
            let space = around(&things)?;
            let [x, y, w, h] = space;
            thing.frame = Frame { x, y, w, h, ..Frame::default() };
            thing.kind = Kind::Group(space, things);
        }
        "draw:frame" => return in_frame(e, thing, page, texts),
        "draw:custom-shape" => {
            let has_text = !e.text().trim().is_empty();
            let geometry = e.child("draw:enhanced-geometry");
            let mut frame = thing.frame;
            let outline = geometry.map(|geometry| paths::custom(geometry, &mut frame, has_text));
            thing.frame = frame;
            filled(&mut thing, outline.unwrap_or(Ok(("rect", Vec::new()))));
            let kind = geometry.and_then(|g| g.attr("draw:type")).unwrap_or_default();
            let is_lettering = kind.starts_with("fontwork") || kind.starts_with("mso-spt1") && {
                matches!(kind[7..].parse(), Ok(136..=175))
            };
            if is_lettering {
                lettering(&mut thing);
            }
        }
        "draw:rect" | "draw:caption" => {
            let radius = side(e, "draw:corner-radius").or_else(|| side(e, "svg:rx")).unwrap_or(0.0);
            let least = thing.frame.w.min(thing.frame.h).max(1.0);
            let round = (radius / least).clamp(0.0, 0.5) * 100_000.0;
            filled(&mut thing, Ok(match radius > 0.0 {
                true => ("roundRect", vec![("adj", round)]),
                false => ("rect", Vec::new()),
            }));
        }
        "draw:ellipse" | "draw:circle" => {
            let kind = match e.attr("draw:kind") {
                Some("section") => "pie",
                Some("cut") => "chord",
                Some("arc") => "arc",
                _ => "ellipse",
            };
            // These go against the clock.
            let angle = |name: &str| (360.0 - e.number(name).unwrap_or(0.0)).rem_euclid(360.0) * 60_000.0;
            let values = match kind {
                "ellipse" => Vec::new(),
                _ => vec![("adj1", angle("draw:end-angle")), ("adj2", angle("draw:start-angle"))],
            };
            filled(&mut thing, Ok((kind, values)));
        }
        "draw:regular-polygon" => {
            let sharpness = e.attr("draw:sharpness").and_then(share);
            let sharpness = sharpness.filter(|_| e.attr("draw:concave") == Some("true"));
            let corners = e.number("draw:corners").unwrap_or(5.0) as usize;
            let outline = paths::polygon(corners, sharpness, &thing.frame);
            filled(&mut thing, Err(outline));
        }
        "draw:polyline" | "draw:polygon" | "draw:path" => {
            let steps = match e.attr("svg:d") {
                Some(path) => paths::svg(path),
                None => {
                    let points = paths::points(e.attr("draw:points")?);
                    paths::lines(&points, e.name == "draw:polygon")
                }
            };
            let space = paths::view_box(e).unwrap_or_else(|| paths::bounds(&steps));
            let outline = paths::fit(steps, space, &thing.frame);
            filled(&mut thing, Err(outline));
        }
        "draw:line" | "draw:connector" | "draw:measure" => {
            line(e, &mut thing);
            let look = look(e, page, false);
            thing.line = Some(stroke(page.source, &look.all).unwrap_or_else(|| Some(usual_stroke())));
            thing.shadow = shadow(&look.all);
        }
        _ => return None,
    }
    Some(thing)
}

/// Files that say nothing about a line mean this one.
fn usual_stroke() -> Stroke {
    Stroke { width: 0.5, ink: Ink::Own(Color::BLACK), dash: Dash::Usual("solid"), start: Tip::None, end: Tip::None }
}

/// The box around several things: left, top, width and height.
fn around(things: &[Thing]) -> Option<[f64; 4]> {
    let mut sides = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for thing in things {
        let (x, y) = thing.frame.center();
        let (sin, cos) = thing.frame.turn.to_radians().sin_cos();
        let (w, h) = (thing.frame.w / 2.0, thing.frame.h / 2.0);
        let (w, h) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
        sides = [sides[0].min(x - w), sides[1].min(y - h), sides[2].max(x + w), sides[3].max(y + h)];
    }
    (!things.is_empty()).then(|| [sides[0], sides[1], sides[2] - sides[0], sides[3] - sides[1]])
}

fn line(e: &Element, thing: &mut Thing) {
    thing.kind = Kind::Line;
    thing.outline = Ok(("line", Vec::new()));
    let side = |name: &str| side(e, name).unwrap_or(0.0);
    let (mut from, mut to) = ((side("svg:x1"), side("svg:y1")), (side("svg:x2"), side("svg:y2")));
    if let Some(text) = e.attr("draw:transform") {
        let (turn, way) = paths::transform(text);
        let (sin, cos) = turn.to_radians().sin_cos();
        let moved = |(x, y): (f64, f64)| (x * cos - y * sin + way.0, x * sin + y * cos + way.1);
        (from, to) = (moved(from), moved(to));
    }
    thing.frame = Frame {
        x: from.0.min(to.0),
        y: from.1.min(to.1),
        w: (to.0 - from.0).abs(),
        h: (to.1 - from.1).abs(),
        flip_h: to.0 < from.0,
        flip_v: to.1 < from.1,
        ..Frame::default()
    };
    // Connectors know the way they take, in hundredths of a millimeter.
    let steps = e.attr("svg:d").map(paths::svg).unwrap_or_default();
    let is_straight = steps.len() < 3 && !steps.iter().any(|step| matches!(step, Draw::Curve(_)));
    if let Some(Draw::Move(x, y)) = steps.first().copied()
        && !is_straight
    {
        let unit = 72.0 / 2540.0;
        let space = paths::bounds(&steps);
        thing.frame = Frame {
            x: from.0 + (space[0] - x) * unit,
            y: from.1 + (space[1] - y) * unit,
            w: space[2] * unit,
            h: space[3] * unit,
            ..Frame::default()
        };
        thing.outline = Err(paths::fit(steps, space, &thing.frame));
    }
}

/// Gives a shape its filling, line, shadow and text. The text is in `inner`.
fn dress(thing: &mut Thing, e: &Element, inner: &Element, page: &Page, holder: Option<(&'static str, usize)>) {
    let source = page.source;
    let look = look(e, page, holder.is_some());
    let is_inherited = holder.is_some() && !page.is_master;
    let is_frame = e.name == "draw:frame";
    let fill = filling(source, &look.own, GRAPHIC, (thing.frame.w, thing.frame.h));
    let line = stroke(source, &look.own);
    (thing.fill, thing.line) = if is_inherited {
        (fill, line)
    } else if is_frame {
        (fill.or(Some(Filling::None)), line.or(Some(None)))
    } else {
        let usual = Filling::Solid(Ink::Own(USUAL_COLOR));
        (fill.or(Some(usual)), line.or(Some(Some(usual_stroke()))))
    };
    if thing.outline.as_ref().is_err_and(|drawn| !drawn.is_filled()) || matches!(thing.outline, Ok(("arc", _))) {
        thing.fill = Some(Filling::None);
    }
    thing.shadow = shadow(&look.own);
    thing.placeholder = holder;

    let is_dark = match thing.fill.as_ref() {
        Some(fill) if *fill != Filling::None => is_dark(fill),
        _ => page.is_dark,
    };
    let usual_ink = Ink::Own(if is_dark { Color::WHITE } else { Color::BLACK });
    let has_auto_ink = letters(source, &look.all, usual_ink).ink.is_none_or(|ink| ink == usual_ink);
    let paragraph_style = source.chain("paragraph", e.attr("draw:text-style-name").unwrap_or_default());
    let shape: Chain = paragraph_style.into_iter().chain(look.own.iter().copied()).collect();
    let text = Text {
        page,
        shape: &shape,
        is_outline: holder.is_some_and(|holder| holder.0 == "body"),
        auto_ink: usual_ink,
        // Placeholders take the ink of their master, unless this slide has another background.
        usual_ink: (!is_inherited || has_auto_ink && is_dark != page.is_master_dark).then_some(usual_ink),
    };
    let is_empty = e.attr("presentation:placeholder").is_some_and(is_true) && !page.is_master;
    let mut paragraphs = if is_empty { Vec::new() } else { text.read(inner) };
    if let [only] = &paragraphs[..]
        && only.runs.is_empty()
        && holder.is_some()
    {
        paragraphs.clear();
    }
    let mut body = body(&look.own, is_inherited);
    let get = |name: &str| find(&look.own, GRAPHIC, name);
    if is_frame {
        body.grows = get("draw:auto-grow-height").map_or(!is_inherited, is_true) && !body.shrinks;
        body.wraps = get("draw:auto-grow-width").map(|grows| !is_true(grows)).or(body.wraps);
    }
    if e.name == "draw:custom-shape" {
        body.wraps = get("fo:wrap-option").map(|wrap| wrap != "no-wrap").or(Some(true));
        body.is_centered = body.wraps == Some(false)
            && get("draw:textarea-horizontal-align").is_none_or(|align| matches!(align, "center" | "justify"));
        let turn = e.child("draw:enhanced-geometry").and_then(|g| g.number("draw:text-rotate-angle"));
        match turn.unwrap_or(0.0).rem_euclid(360.0) as i32 {
            // Against the clock.
            45..=135 => body.direction = Some("vert270"),
            225..=315 => body.direction = Some("vert"),
            _ => {}
        }
    }
    body.paragraphs = paragraphs;
    thing.body = Some(body);
}

/// Whether automatic letters are white on something, by the rules of LibreOffice.
pub fn is_dark(filling: &Filling) -> bool {
    let is_dark = |ink: &Ink| {
        let Ink::Own(Color { r, g, b, a }) = *ink else { return false };
        let light = (r as u32 * 76 + g as u32 * 151 + b as u32 * 29) / 256;
        light <= 156 && a > 0.4 && (r, g, b) != (USUAL_COLOR.r, USUAL_COLOR.g, USUAL_COLOR.b)
    };
    match filling {
        Filling::Solid(ink) => is_dark(ink),
        Filling::Gradient(stops, _) => stops.iter().all(|stop| is_dark(&stop.1)),
        _ => false,
    }
}

/// How the text stands in its shape, without the text.
pub fn body(chain: &[&Element], is_inherited: bool) -> Body {
    let get = |name: &str| find(chain, GRAPHIC, name);
    let inset = |name: &str, usual: f64| {
        let own = get(name).or(get("fo:padding")).and_then(length);
        own.or((!is_inherited).then_some(usual))
    };
    // Newer names come first, as they are more exact.
    let mode = ["loext:writing-mode", "style:writing-mode"].iter().find_map(|name| {
        find(chain, "style:paragraph-properties", name).or(get(name))
    });
    Body {
        // A quarter and an eighth of a centimeter.
        insets: [
            inset("fo:padding-left", 7.087),
            inset("fo:padding-top", 3.543),
            inset("fo:padding-right", 7.087),
            inset("fo:padding-bottom", 3.543),
        ],
        anchor: match get("draw:textarea-vertical-align") {
            Some("middle") => Some(Anchor::Middle),
            Some("bottom") => Some(Anchor::Bottom),
            Some(_) => Some(Anchor::Top),
            None => (!is_inherited).then_some(Anchor::Top),
        },
        shrinks: get("draw:fit-to-size").is_some_and(|fit| fit != "false")
            || get("style:shrink-to-fit").is_some_and(is_true),
        direction: match mode {
            Some("tb-rl" | "tb") => Some("eaVert"),
            Some("tb-rl90") => Some("vert"),
            Some("bt-lr") => Some("vert270"),
            _ => None,
        },
        ..Body::default()
    }
}

/// Text in the form of its shape becomes lines of about its size.
fn lettering(thing: &mut Thing) {
    let paragraphs = thing.body.take().map(|body| body.paragraphs).unwrap_or_default();
    let line = |p: &Paragraph| p.runs.iter().map(|run| run.text.as_str()).collect::<String>();
    let lines: Vec<String> = paragraphs.iter().map(line).collect();
    let letters = paragraphs.iter().flat_map(|p| &p.runs).next().map(|run| run.letters.clone());
    convert::lettering(thing, &lines, letters.unwrap_or_default());
}

// ---- Frames ----

fn in_frame(e: &Element, mut thing: Thing, page: &Page, texts: &mut usize) -> Option<Thing> {
    let source = page.source;
    let is_empty = e.attr("presentation:placeholder").is_some_and(is_true);
    if let Some(text) = e.child("draw:text-box") {
        let holder = placeholder(e, page, texts);
        if e.attr("svg:height").is_none() {
            thing.frame.h = side(text, "fo:min-height").unwrap_or(thing.frame.h);
        }
        dress(&mut thing, e, text, page, holder);
        thing.is_text_box = holder.is_none();
        let has_words =
            thing.body.as_ref().is_some_and(|body| body.paragraphs.iter().any(|p| !p.runs.is_empty()));
        let is_plain = thing.fill == Some(Filling::None) && thing.line == Some(None);
        // An empty box that nobody can see is not worth keeping.
        return (holder.is_some() || has_words || !is_plain).then_some(thing);
    }
    if is_empty {
        return None;
    }
    if let Some(table) = e.child("table:table") {
        thing.kind = read_table(table, page)?;
        if let Kind::Table(columns, rows) = &thing.kind {
            thing.frame.w = columns.iter().sum();
            thing.frame.h = rows.iter().map(|row| row.0).sum();
        }
        return Some(thing);
    }
    // There can be several versions of a picture.
    let images = e.all("draw:image").filter_map(|image| image.attr("xlink:href"));
    let index = images.filter_map(|address| source.picture(address)).next();
    let look = look(e, page, false);
    let Some(index) = index else {
        // Something that cannot be shown keeps its place.
        let has_content = e.elements().any(|e| {
            matches!(e.name.as_str(), "draw:object" | "draw:object-ole" | "draw:image" | "draw:plugin")
        });
        let gray = Ink::Own(Color::rgb(160, 160, 160));
        thing.fill = Some(Filling::None);
        thing.line = Some(Some(Stroke { ink: gray, dash: Dash::Usual("dash"), ..usual_stroke() }));
        return has_content.then_some(thing);
    };
    let crop = find(&look.all, GRAPHIC, "fo:clip").and_then(|clip| {
        let media = source.media.borrow();
        crop(clip, images::natural_size(&media[index].bytes)?)
    });
    thing.kind = Kind::Picture(index, crop.unwrap_or_default());
    let is_mirrored = |way: &str| {
        find(&look.all, GRAPHIC, "style:mirror").is_some_and(|mirror| mirror.contains(way))
    };
    (thing.frame.flip_h, thing.frame.flip_v) = (is_mirrored("horizontal"), is_mirrored("vertical"));
    thing.fill = filling(source, &look.all, GRAPHIC, (thing.frame.w, thing.frame.h));
    thing.line = stroke(source, &look.all);
    thing.opacity = find(&look.all, GRAPHIC, "draw:image-opacity").and_then(share).unwrap_or(1.0);
    thing.shadow = shadow(&look.all);
    Some(thing)
}

/// Reads `rect(top, right, bottom, left)`, which are cut away from a picture of this size.
fn crop(clip: &str, (width, height): (f64, f64)) -> Option<[f64; 4]> {
    let sides = clip.trim().strip_prefix("rect(")?.strip_suffix(')')?;
    let sides = sides.split([',', ' ']).filter(|side| !side.is_empty());
    let sides: Vec<f64> = sides.map(|side| length(side).unwrap_or(0.0)).collect();
    let [top, right, bottom, left] = sides.try_into().ok()?;
    Some([left / width, top / height, right / width, bottom / height])
}

// ---- Tables ----

fn read_table(table: &Element, page: &Page) -> Option<Kind> {
    let source = page.source;
    let repeated = |e: &Element, name: &str| e.number(name).unwrap_or(1.0).clamp(1.0, 500.0) as usize;
    // Columns and rows can be in groups, such as those for headings.
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    fn collect<'a>(e: &'a Element, columns: &mut Vec<&'a Element>, rows: &mut Vec<&'a Element>) {
        for child in e.elements() {
            match child.name.as_str() {
                "table:table-column" => columns.push(child),
                "table:table-row" => rows.push(child),
                name if name.starts_with("table:table-") => collect(child, columns, rows),
                _ => {}
            }
        }
    }
    collect(table, &mut columns, &mut rows);
    let size = |family: &str, e: &Element, names: &[&str]| {
        let chain = source.chain(family, e.attr("table:style-name").unwrap_or_default());
        let group = format!("style:{family}-properties");
        names.iter().find_map(|name| find(&chain, &group, name).and_then(length))
    };
    let widths: Vec<f64> = columns
        .iter()
        .flat_map(|e| {
            let width = size("table-column", e, &["style:column-width"]).unwrap_or(72.0);
            std::iter::repeat_n(width, repeated(e, "table:number-columns-repeated"))
        })
        .take(500)
        .collect();
    let usual_styles: Vec<Option<&str>> = columns
        .iter()
        .flat_map(|e| {
            let name = e.attr("table:default-cell-style-name");
            std::iter::repeat_n(name, repeated(e, "table:number-columns-repeated"))
        })
        .collect();

    let template = table.attr("table:template-name").and_then(|name| source.named("table:table-template", name));
    let count = rows.len();
    let mut found = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        let height = size("table-row", row, &["style:row-height", "style:min-row-height"]).unwrap_or(20.0);
        let mut cells = Vec::new();
        for e in row.elements() {
            let is_covered = e.name == "table:covered-table-cell";
            if !is_covered && e.name != "table:table-cell" {
                continue;
            }
            for _ in 0..repeated(e, "table:number-columns-repeated") {
                let x = cells.len();
                let own = e.attr("table:style-name").or(row.attr("table:default-cell-style-name"));
                let own = own.or(usual_styles.get(x).copied().flatten());
                let mut chain = source.chain("table-cell", own.unwrap_or_default());
                for part in template.into_iter().flat_map(|t| parts(table, t, (x, y), (widths.len(), count))) {
                    chain.extend(source.chain("table-cell", part));
                }
                let span = (
                    repeated(e, "table:number-columns-spanned"),
                    repeated(e, "table:number-rows-spanned"),
                );
                cells.push(cell(e, &chain, span, is_covered, page));
            }
        }
        cells.truncate(widths.len());
        while cells.len() < widths.len() {
            cells.push(cell(&Element::default(), &[], (1, 1), false, page));
        }
        found.push((height, cells));
    }
    (!found.is_empty() && !widths.is_empty()).then_some(Kind::Table(widths, found))
}

/// The styles that a template has for the cell at a place, the most special one first.
fn parts<'a>(table: &Element, template: &'a Element, at: (usize, usize), size: (usize, usize)) -> Vec<&'a str> {
    let uses = |name: &str| table.attr(&format!("table:use-{name}-styles")).is_some_and(is_true);
    let (first_row, first_column) = (uses("first-row"), uses("first-column"));
    let is_odd = |index: usize, is_shifted: bool| (index + is_shifted as usize).is_multiple_of(2);
    let wanted = [
        ("first-row", first_row && at.1 == 0),
        ("last-row", uses("last-row") && at.1 + 1 == size.1),
        ("first-column", first_column && at.0 == 0),
        ("last-column", uses("last-column") && at.0 + 1 == size.0),
        ("odd-rows", uses("banding-rows") && !is_odd(at.1, first_row)),
        ("even-rows", uses("banding-rows") && is_odd(at.1, first_row)),
        ("odd-columns", uses("banding-columns") && !is_odd(at.0, first_column)),
        ("even-columns", uses("banding-columns") && is_odd(at.0, first_column)),
        ("body", true),
    ];
    let style = |(name, _): (&str, bool)| {
        let part = template.child(&format!("table:{name}"))?;
        part.attr("table:style-name").or(part.attr("text:style-name"))
    };
    wanted.into_iter().filter(|part| part.1).filter_map(style).collect()
}

fn cell(e: &Element, chain: &[&Element], span: (usize, usize), is_covered: bool, page: &Page) -> Cell {
    // Programs do not agree on where these are.
    const GROUPS: [&str; 3] = ["style:table-cell-properties", GRAPHIC, "style:paragraph-properties"];
    let get = |name: &str| GROUPS.iter().find_map(|group| find(chain, group, name));
    let size = (100.0, 30.0);
    let fill = filling(page.source, chain, GRAPHIC, size);
    let fill = fill.or_else(|| filling(page.source, chain, GROUPS[0], size));
    let plain = get("fo:background-color").or(get("draw:fill-color")).and_then(color);
    let fill = fill.or(plain.map(|color| Filling::Solid(Ink::Own(color))));
    let fill = fill.unwrap_or(Filling::None);
    let border = |side: &str| {
        // A width, a kind and a color.
        let text = get(&format!("fo:border-{side}")).or(get("fo:border"))?;
        let mut stroke = usual_stroke();
        for word in text.split_whitespace() {
            match word {
                "none" | "hidden" => return None,
                "dashed" => stroke.dash = Dash::Usual("dash"),
                "dotted" => stroke.dash = Dash::Usual("sysDot"),
                _ => {
                    stroke.width = length(word).unwrap_or(stroke.width);
                    stroke.ink = color(word).map_or(stroke.ink, Ink::Own);
                }
            }
        }
        Some(stroke)
    };
    let is_dark = if fill == Filling::None { page.is_dark } else { is_dark(&fill) };
    let ink = Ink::Own(if is_dark { Color::WHITE } else { Color::BLACK });
    let text = Text { page, shape: chain, is_outline: false, auto_ink: ink, usual_ink: Some(ink) };
    let anchor = match get("draw:textarea-vertical-align").or(get("style:vertical-align")) {
        Some("middle") => Anchor::Middle,
        Some("bottom") => Anchor::Bottom,
        _ => Anchor::Top,
    };
    let inset = |side: &str, usual: f64| {
        get(&format!("fo:padding-{side}")).or(get("fo:padding")).and_then(length).or(Some(usual))
    };
    let body = Body {
        insets: [inset("left", 7.087), inset("top", 3.543), inset("right", 7.087), inset("bottom", 3.543)],
        anchor: Some(anchor),
        paragraphs: text.read(e),
        ..Body::default()
    };
    Cell {
        span,
        is_covered,
        fill,
        lines: [border("left"), border("right"), border("top"), border("bottom")],
        body,
    }
}
