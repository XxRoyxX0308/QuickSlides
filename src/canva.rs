//! Canva reads files in its own way, too. This writes a version of all texts so that they look the
//! same there. The rules come from files that were imported there and compared.
//!
//! Canva makes a page as large as its own ones, but not the edges of text boxes. The middle of the
//! first line is where it would be in a line of the usual height, and only lists are moved in from
//! the left. It has no kerning, one space between all letters of a paragraph, and breaks lines like a
//! browser. Of several versions of a shape it takes the first one, whatever it is for. So one that no
//! program knows is only for Canva.

use crate::deck::Deck;
use crate::edit;
use crate::google::{self, End, Look, Other};
use crate::render;
use crate::scene::{Frame, Scene, Shape, Unit};
use crate::style::Fill;
use crate::text::{SANS_WIDTHS, TextLayout, canva_baseline, reach_of, width};
use crate::words::{Align, Bullet, Direction, Fit, Gap, Maker, Paragraph, Piece, Style, Words};
use crate::xml::{Element, Node, build};

/// A version for Canva of a shape on a slide.
pub struct Version {
    slide: usize,
    shape: u32,
    node: Element,
}

const NAME: &str = "canva";

/// Makes versions of all texts. This has to come before anything else is changed.
pub fn versions(deck: &Deck) -> Vec<Version> {
    let is_own = google::made_by_quickslides(&deck.package);
    let mut versions = Vec::new();
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        if !is_own && scene.maker == Maker::PowerPoint {
            break;
        }
        let scale = page_scale(&scene);
        let mut root = deck.root(slide).clone();
        for (target, words) in google::texts(&scene.shapes) {
            let node = edit::shape_mut(&mut root, target.shape).filter(|_| target.cell.is_none());
            let (Some(node), Some(shape)) = (node, scene.shape(target.shape)) else { continue };
            if let Some(node) = version(node.clone(), shape, words, scale) {
                versions.push(Version { slide, shape: target.shape, node });
            }
        }
    }
    versions
}

/// Puts the versions into the file, and the pictures of videos on the internet, which Canva does not
/// take.
pub fn add(deck: &mut Deck, versions: Vec<Version>) {
    for Version { slide, shape, node } in versions {
        if let Some(place) = edit::place_mut(deck.root_mut(slide), shape) {
            put_first(place, node);
        }
    }
    fn add_pictures(tree: &mut Element) {
        for e in tree.elements_mut() {
            if e.local() == "grpSp" {
                add_pictures(e);
            } else if let Some(picture) = google::plain_picture(e).cloned() {
                put_first(e, picture);
            }
        }
    }
    for slide in 0..deck.len() {
        let path = ["p:cSld", "p:spTree"];
        let has_any = |e: &Element| e.elements().any(|e| google::plain_picture(e).is_some());
        if deck.root(slide).at(&path).is_some_and(has_any) {
            deck.root_mut(slide).at_mut(&path).into_iter().for_each(add_pictures);
        }
    }
}

fn put_first(place: &mut Element, node: Element) {
    let choice = Element::new("mc:Choice")
        .with(&format!("xmlns:{NAME}"), "urn:quickslides:canva")
        .with("Requires", NAME)
        .add(node);
    if place.name != "mc:AlternateContent" {
        let old = std::mem::take(place);
        *place = google::versions().add(Element::new("mc:Fallback").add(old));
    }
    place.children.insert(0, Node::Element(choice));
}

/// Leaves out all versions for Canva.
pub fn take_back(deck: &mut Deck) {
    fn is_own(e: &Element) -> bool {
        e.name == "mc:Choice" && e.attr("Requires") == Some(NAME)
    }
    fn has_any(tree: &Element) -> bool {
        tree.elements().any(|e| e.elements().any(is_own) || e.local() == "grpSp" && has_any(e))
    }
    fn clean(tree: &mut Element) {
        for e in tree.elements_mut() {
            if e.local() == "grpSp" {
                clean(e);
            }
            if e.name != "mc:AlternateContent" || !e.elements().any(is_own) {
                continue;
            }
            e.children.retain(|node| !matches!(node, Node::Element(e) if is_own(e)));
            if e.child("mc:Choice").is_none() {
                let only = e.child("mc:Fallback").and_then(|e| e.elements().next()).cloned();
                *e = only.unwrap_or_default();
            }
        }
    }
    for slide in 0..deck.len() {
        let path = ["p:cSld", "p:spTree"];
        if deck.root(slide).at(&path).is_some_and(has_any) {
            deck.root_mut(slide).at_mut(&path).into_iter().for_each(clean);
        }
    }
}

/// How much larger a page is in Canva, which has its own sizes for the usual shapes of slides.
fn page_scale(scene: &Scene) -> f64 {
    let pixels = scene.width / PIXEL;
    let shape = scene.width / scene.height;
    let is = |other: f64| (shape - other).abs() < 0.005;
    if is(16.0 / 9.0) {
        1920.0 / pixels
    } else if is(4.0 / 3.0) {
        1024.0 / pixels
    } else if is(8.5 / 11.0) && (pixels - 816.0).abs() < 1.0 {
        // The page stays as it is, but everything on it grows a bit.
        1.003268
    } else {
        1.0
    }
}

/// In points.
const PIXEL: f64 = 0.75;

/// The room between a bullet and its text, as a share of the size of the letters.
const BULLET: f64 = 0.95;

fn version(mut node: Element, shape: &Shape, words: &Words, scale: f64) -> Option<Element> {
    let body = edit::text_body_mut(&mut node, None)?;
    // The edges stay as they are when the page grows.
    let edges = ["lIns", "tIns", "rIns", "bIns"];
    body.child_mut("a:bodyPr").into_iter().for_each(|e| edges.iter().for_each(|name| e.unset(name)));
    for (name, inset) in edges.into_iter().zip(words.insets) {
        google::set_inset(body, name, inset * scale);
    }
    let layout = render::lay_out(words, shape.text_area);
    let spaces: Vec<f64> = (0..words.paragraphs.len()).map(|index| space_between(words, &layout, index)).collect();
    let (here, there) = (layout.breaks(), breaks_there(words, &spaces, shape));
    for (index, (e, paragraph)) in body.elements_mut().filter(|e| e.name == "a:p").zip(&words.paragraphs).enumerate() {
        let mut ends = google::plain_ends(&layout, index);
        let is_other = there.get(index) != here.get(index) && paragraph.align != Align::Justify;
        ends.iter_mut().for_each(|end| end.is_kept = is_other);
        set_style(e, paragraph, spaces[index], ends);
    }
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, spacing } if size < 1.0 || spacing < 1.0);
    if words.direction != Direction::Across || words.columns > 1 || is_shrunk || shape.unit != Unit::default() {
        return Some(node);
    }
    // Text in a shape that can be seen would move, so there it becomes a box of its own.
    if let Some((mut text, place)) = text_alone(&node, shape) {
        set_places(&mut text, &place, words, &layout, scale);
        return Some(grouped(node, text, shape));
    }
    set_places(&mut node, shape, words, &layout, scale);
    Some(node)
}

fn is_bare(shape: &Shape) -> bool {
    shape.fill == Fill::None && shape.line.is_none()
}

/// The text of a shape in a box that nobody sees.
fn text_alone(node: &Element, shape: &Shape) -> Option<(Element, Shape)> {
    let is_whole = shape.text_area == [0.0, 0.0, shape.frame.w, shape.frame.h];
    let (old, [left, top, right, bottom]) = (shape.frame, shape.text_area);
    let is_flipped = old.flip_h || old.flip_v;
    let is_turned = old.turn != 0.0 && !is_whole;
    // What a layout says about a shape belongs to the shape and to its text.
    let is_place = node.find("ph").is_some();
    if is_bare(shape) || node.name != "p:sp" || shape.text_turn != 0.0 || is_flipped || is_turned || is_place {
        return None;
    }
    let (w, h) = (right - left, bottom - top);
    let frame = Frame { x: old.x + left, y: old.y + top, w, h, ..old };
    let place = Shape { fill: Fill::None, line: None, frame, text_area: [0.0, 0.0, w, h], ..shape.clone() };
    let mut text = node.clone();
    let mut properties = build(
        r#"<p:spPr><a:xfrm/><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr>"#,
    );
    edit::write_frame(properties.child_mut("a:xfrm")?, &frame);
    *text.child_mut("p:spPr")? = properties;
    for part in text.child_mut("p:style").into_iter().flat_map(Element::elements_mut) {
        if part.name != "a:fontRef" {
            part.set("idx", 0);
        }
    }
    text.at_mut(&["p:nvSpPr", "p:cNvSpPr"])?.set("txBox", 1);
    Some((text, place))
}

/// A shape without its text, and the text on top of it.
fn grouped(mut node: Element, mut text: Element, shape: &Shape) -> Element {
    node.remove("p:txBody");
    let mut group = build(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm/></p:grpSpPr></p:grpSp>"#,
    );
    let name = node.find("cNvPr").and_then(|e| e.attr("name")).unwrap_or_default().to_owned();
    // No slide has this many shapes, so these numbers are free.
    let number = |count: u32| i64::from(shape.id) + i64::from(count) * 1_000_000;
    if let Some(about) = group.at_mut(&["p:nvGrpSpPr", "p:cNvPr"]) {
        about.set("id", number(1));
        about.set("name", &name);
    }
    if let Some(about) = text.at_mut(&["p:nvSpPr", "p:cNvPr"]) {
        about.set("id", number(2));
    }
    if let Some(place) = group.at_mut(&["p:grpSpPr", "a:xfrm"]) {
        edit::write_frame(place, &Frame { turn: 0.0, ..shape.frame });
        for (inside, outside) in [("a:chOff", "a:off"), ("a:chExt", "a:ext")] {
            let same = place.child(outside).cloned().unwrap_or_default();
            place.push(Element { name: inside.to_owned(), ..same });
        }
    }
    group.add(node).add(text)
}

/// Fonts that Canva does not have, and those that it has and that look like them.
fn other_font(name: &str) -> Option<Other> {
    let family = google::family_of(name);
    let weight = name[family.len()..].to_lowercase();
    let is_bold = ["bold", "black", "heavy"].iter().any(|word| weight.contains(word));
    let bold = if is_bold { " Bold" } else { "" };
    let (name, widths) = match family {
        "Selawik" => ("Noto Sans", SANS_WIDTHS),
        "Source Sans Pro" if weight.contains("black") => ("Source Sans Pro", "Source Sans Pro"),
        _ => return None,
    };
    Some(Other { name: format!("{name}{bold}"), widths: Some(format!("{widths}{bold}")), is_bold })
}

/// A style as it is there, but for the space between letters.
fn style_there(style: &Style) -> Style {
    let other = style.latin.as_deref().and_then(other_font).and_then(|other| other.widths);
    Style { spacing: 0.0, ..google::with_font(style, other.as_deref()) }
}

/// The space between the letters of a paragraph that makes its lines as wide there as they are here,
/// as a share of the size of the letters.
fn space_between(words: &Words, layout: &TextLayout, index: usize) -> f64 {
    let paragraph = &words.paragraphs[index];
    let text = paragraph.text();
    let ends = layout.ends(index);
    let (mut more, mut sizes, mut most) = (0.0, 0.0, f64::INFINITY);
    let mut start = 0;
    for &(end, free) in &ends {
        let seen = start + text[start..end].trim_end_matches([' ', '\n']).len();
        let (mut own, mut own_sizes) = (0.0, 0.0);
        let mut at = 0;
        for Piece { text: piece, style } in &paragraph.pieces {
            let range = start.max(at)..seen.min(at + piece.len());
            at += piece.len();
            if range.is_empty() || piece.contains(['\t', '\n']) {
                continue;
            }
            let part = &text[range.clone()];
            // There is no space behind the last letter.
            let count = part.chars().count() - usize::from(range.end == seen);
            let less = if range.end == seen { style.spacing } else { 0.0 };
            own += width(part, style, layout.kerning) - less - width(part, &style_there(style), false);
            own_sizes += count as f64 * style.size;
        }
        if own_sizes > 0.0 {
            // No line may become too long for its box.
            most = most.min((own + free.max(0.0)) / own_sizes);
            (more, sizes) = (more + own, sizes + own_sizes);
        }
        start = end;
    }
    if sizes > 0.0 {
        return (more / sizes).min(most);
    }
    let letters = |piece: &Piece| piece.text.chars().count() as f64;
    let sum = |value: fn(&Style) -> f64| paragraph.pieces.iter().map(|p| letters(p) * value(&p.style)).sum::<f64>();
    sum(|style| style.spacing) / sum(|style| style.size).max(1.0)
}

/// Where the lines would end there.
fn breaks_there(words: &Words, spaces: &[f64], shape: &Shape) -> Vec<Vec<usize>> {
    let mut there = Words { maker: Maker::Canva, ..words.clone() };
    for (paragraph, space) in there.paragraphs.iter_mut().zip(spaces) {
        for Piece { style, .. } in &mut paragraph.pieces {
            *style = Style { spacing: space * style.size, ..style_there(style) };
        }
    }
    // The height of the box could make it look like one with kerning.
    let [left, top, right, bottom] = shape.text_area;
    let is_across = words.direction == Direction::Across;
    render::lay_out(&there, [left, top, right, if is_across { bottom + 1e4 } else { bottom }]).breaks()
}

fn set_style(e: &mut Element, paragraph: &Paragraph, space: f64, ends: Vec<End>) {
    let look = Look { other_font, space: Some(space), is_canva: false, kerning: false, spaces: &[], ends };
    google::use_known_fonts(e, paragraph, &look);
    if matches!(paragraph.align, Align::Center | Align::Right) {
        drop_spaces(e);
    }
    for run in e.elements_mut() {
        let Some(style) = run.child_mut("a:rPr") else { continue };
        // It draws a line under every link that does not say something else.
        if style.child("a:hlinkClick").is_some() && style.attr("u").is_none() {
            style.set("u", "none");
        }
        // Next to a weight in the name, `b` leads to another weight.
        let name = style.child("a:latin").and_then(|e| e.attr("typeface")).unwrap_or_default();
        let weight = name[google::family_of(name).len()..].to_lowercase();
        if ["thin", "light", "medium", "semi", "extra", "ultra", "black", "heavy"].iter().any(|w| weight.contains(w)) {
            style.unset("b");
        }
    }
}

/// Leaves out the spaces at the end of lines, which would move the text aside there.
fn drop_spaces(paragraph: &mut Element) {
    let is_end = |node: Option<&Node>| !matches!(node, Some(Node::Element(e)) if matches!(e.local(), "r" | "fld"));
    for index in (0..paragraph.children.len()).rev() {
        if !is_end(paragraph.children.get(index + 1)) {
            continue;
        }
        let Node::Element(run) = &mut paragraph.children[index] else { continue };
        // A line below or across spaces can be seen.
        let has_bar = |style: &Element, name: &str| style.attr(name).is_some_and(|kind| !kind.starts_with("no"));
        if run.child("a:rPr").is_some_and(|style| has_bar(style, "u") || has_bar(style, "strike")) {
            continue;
        }
        let Some(text) = run.child_mut("a:t") else { continue };
        let short = text.text().trim_end_matches(' ').to_owned();
        text.set_text(&short);
        if short.is_empty() {
            paragraph.children.remove(index);
        }
    }
}

/// A paragraph in Canva, in its pixels.
struct Lines {
    /// The baseline of the first line, from the top of the area for the text.
    first: f64,
    count: usize,
    /// The height of a line.
    height: f64,
    /// The size of its letters.
    size: f64,
    /// From the top of a line to its baseline.
    baseline: f64,
}

/// Puts the lines where they are here.
fn set_places(node: &mut Element, shape: &Shape, words: &Words, layout: &TextLayout, scale: f64) {
    let pixel = PIXEL / scale;
    let mut all: Vec<Lines> = Vec::new();
    for (index, paragraph) in words.paragraphs.iter().enumerate() {
        let own: Vec<(f64, f64)> = layout.baselines(index).collect();
        let (Some(&(first, height)), Some(&(last, _))) = (own.first(), own.last()) else { return };
        let size = google::largest(paragraph) / pixel;
        let height = if own.len() > 1 { (last - first) / (own.len() - 1) as f64 } else { height };
        let height = (height / pixel).round();
        let style = google::first_style(paragraph);
        // The font that Canva uses counts.
        let reach = reach_of(&style_there(style));
        let baseline = canva_baseline((height * PIXEL) as f32, (size * PIXEL) as f32, reach) as f64 / PIXEL;
        all.push(Lines { first: first / pixel, count: own.len(), height, size, baseline });
    }
    let Some(start) = all.first() else { return };
    let top = start.first - start.baseline - (start.size * 1.2 - start.height) / 2.0;
    let side = Side::new(words, &all, scale);

    // Nobody can see where a box without fill and line is, so it can move and grow.
    let is_whole = shape.text_area == [0.0, 0.0, shape.frame.w, shape.frame.h] && shape.text_turn == 0.0;
    let can_move = is_bare(shape) && is_whole && !shape.frame.flip_h && !shape.frame.flip_v;
    if can_move {
        let aside = last_space(words);
        let mut grown = [(-side.start).max(0.0) * pixel + aside, (-top).max(0.0) * pixel, -aside, 0.0];
        if let Some((more, side)) = google::spare_width(shape, words, layout) {
            grown[0] += more * (1.0 - side) / 2.0;
            grown[2] += more * (1.0 + side) / 2.0;
        }
        let frame = grow(shape.frame, grown);
        if grown != [0.0; 4]
            && let Some(properties) = node.elements_mut().find(|p| p.local() == "spPr")
        {
            edit::write_frame(properties.need("a:xfrm", &edit::SHAPE_ORDER), &frame);
        }
    }
    let Some(body) = edit::text_body_mut(node, None) else { return };
    // Lines that do not fill their box are easier to place from the top.
    google::set_inset(body, "tIns", top.max(0.0) * PIXEL);
    google::set_inset(body, "bIns", 0.0);
    google::set_inset(body, "lIns", side.start.max(0.0) * PIXEL);
    body.child_mut("a:bodyPr").into_iter().for_each(|e| e.set("anchor", "t"));

    let mut above: Option<f64> = None;
    for (index, (e, paragraph)) in body.elements_mut().filter(|e| e.name == "a:p").zip(&words.paragraphs).enumerate() {
        let lines = &all[index];
        // The place comes from where the line above ends.
        let first = above.map_or(lines.first, |above| lines.first.max(above + lines.baseline));
        let before = above.map_or(0.0, |above| (first - above - lines.baseline).round());
        google::set_gap(e, "a:lnSpc", match paragraph.line {
            Gap::Share(_) => Gap::Share(((lines.height + 0.01) / (lines.size * 1.2) * 1e5).ceil() / 1e5),
            Gap::Points(_) => Gap::Points(((lines.height + 0.01) * pixel * 100.0).ceil() / 100.0),
        });
        google::set_gap(e, "a:spcBef", Gap::Points(before * pixel));
        google::set_gap(e, "a:spcAft", Gap::Points(0.0));
        if let Some(start) = side.lists[index] {
            let room = lines.size * BULLET * scale;
            let start = (start - side.start.max(0.0)).max(0.0);
            let style = e.child_mut("a:pPr").into_iter();
            style.for_each(|style| {
                style.set("marL", ((start + room) * pixel * crate::shapes::EMU).round() as i64);
                style.set("indent", (-room * pixel * crate::shapes::EMU).round() as i64);
            });
        }
        let first = above.map_or(first, |above| above + before + lines.baseline);
        above = Some(first - lines.baseline + lines.count as f64 * lines.height);
    }
}

/// How far the space behind the last letter moves the lines to the left. It does not do so in Canva.
fn last_space(words: &Words) -> f64 {
    let seen = words.paragraphs.iter().filter(|p| !p.text().trim().is_empty());
    let mut all = seen.map(|p| {
        let share = match p.align {
            Align::Center => 0.5,
            Align::Right => 1.0,
            _ => 0.0,
        };
        let last = p.pieces.iter().rev().find(|piece| !piece.text.trim().is_empty());
        last.map_or(0.0, |piece| piece.style.spacing * share)
    });
    let first = all.next().unwrap_or(0.0);
    let is_same = words.maker != Maker::Canva && all.all(|other| (other - first).abs() < 0.05);
    if is_same { first } else { 0.0 }
}

/// Where the text begins at the left, in pixels.
struct Side {
    start: f64,
    /// Where the bullets of lists begin.
    lists: Vec<Option<f64>>,
}

impl Side {
    fn new(words: &Words, all: &[Lines], scale: f64) -> Side {
        let pixel = PIXEL / scale;
        let is_list = |p: &Paragraph| p.bullet != Bullet::None && !p.text().trim().is_empty() && !p.is_rtl;
        let lists: Vec<Option<f64>> = words
            .paragraphs
            .iter()
            .map(|p| {
                let is_it = is_list(p) && matches!(p.align, Align::Left | Align::Justify);
                let room = google::largest(p) * BULLET * scale;
                is_it.then_some((words.insets[0] + p.left - room) / pixel)
            })
            .collect();
        let others = words.paragraphs.iter().zip(all).filter(|(p, _)| !is_list(p) && !p.text().trim().is_empty());
        // The first line can begin elsewhere here, but not there.
        let begin = |(p, lines): (&Paragraph, &Lines)| if lines.count > 1 { p.left } else { p.left + p.indent };
        let others = others.map(|it| (words.insets[0] + begin(it)) / pixel).reduce(f64::min);
        let start = others.or_else(|| lists.iter().flatten().copied().reduce(f64::min));
        Side { start: start.unwrap_or(words.insets[0] / pixel), lists }
    }
}

/// Makes a frame larger at its left, top, right and bottom. It stays turned around its middle.
fn grow(old: Frame, [left, top, right, bottom]: [f64; 4]) -> Frame {
    let (w, h) = (old.w + left + right, old.h + top + bottom);
    let (aside, down) = ((right - left) / 2.0, (bottom - top) / 2.0);
    let (sin, cos) = old.turn.to_radians().sin_cos();
    let (x, y) = old.center();
    Frame { x: x + aside * cos - down * sin - w / 2.0, y: y + aside * sin + down * cos - h / 2.0, w, h, ..old }
}
