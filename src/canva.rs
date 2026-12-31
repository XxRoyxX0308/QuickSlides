//! Canva reads files in its own way, too. This writes a version of all texts so that they look the
//! same there. The rules come from files that were imported there and compared.
//!
//! Canva makes a page as large as its own ones, but not the edges of text boxes. The middle of the
//! first line is where it would be in a line of the usual height, and only lists are moved in from
//! the left. It has no kerning, one space between all letters of a paragraph, and breaks lines like a
//! browser. Of several versions of a shape it takes the first one, whatever it is for. So one that no
//! program knows is only for Canva.

use crate::canva_table::{PlainTable, plain_table};
use crate::canva_text;
use crate::deck::Deck;
use crate::colors::Palette;
use crate::drawn;
use crate::edit;
use crate::google;
use crate::scene::{self, Body, Frame, Scene, Shape};
use crate::table::Table;
use crate::words::Maker;
use crate::xml::{Element, Node, build};
use std::collections::BTreeSet;

/// A version for Canva of a shape on a slide or in its design.
pub struct Version {
    part: String,
    shape: u32,
    node: Element,
}

/// Where shapes come from.
struct Page<'a> {
    part: &'a str,
    /// See [`page_scale`].
    scale: f64,
    /// Canva knows its own lines and pictures, and only has to be told about texts.
    is_own: bool,
    palette: Palette,
}

const NAME: &str = "canva";

/// Makes versions of everything that Canva would show in another way. This has to come before anything
/// else is changed.
pub fn versions(deck: &mut Deck) -> Vec<Version> {
    let mut versions = Vec::new();
    let mut designs = BTreeSet::new();
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        let part = deck.part(slide).to_owned();
        let layout = deck.package.related(&part, "slideLayout");
        let master = layout.as_ref().and_then(|layout| deck.package.related(layout, "slideMaster"));
        designs.extend([layout, master].into_iter().flatten());
        find(deck, &page(&part, &scene), &scene.shapes, &mut versions);
    }
    for part in designs {
        let scene = deck.layout_scene(&part);
        // Nobody sees the placeholders of a design.
        let shapes: Vec<Shape> = scene.shapes.iter().filter(|shape| shape.placeholder.is_none()).cloned().collect();
        find(deck, &page(&part, &scene), &shapes, &mut versions);
    }
    versions
}

fn page<'a>(part: &'a str, scene: &Scene) -> Page<'a> {
    Page { part, scale: page_scale(scene), is_own: scene.maker == Maker::Canva, palette: scene.palette.clone() }
}

fn find(deck: &mut Deck, page: &Page, shapes: &[Shape], versions: &mut Vec<Version>) {
    for shape in shapes.iter().filter(|shape| !shape.is_fixed) {
        let Some(root) = deck.package.xml_mut(page.part) else { return };
        let node = if shape.is_substitute {
            // Canva would take the version that only the newest programs can read.
            let place = edit::place_mut(root, shape.id).and_then(|place| place.child("mc:Fallback"));
            let older = place.and_then(|older| older.elements().next()).cloned();
            older.map(|older| match &shape.body {
                Body::Table(table) => table_version(deck, page, &older, shape, table).unwrap_or(older),
                _ => older,
            })
        } else {
            let node = edit::shape_mut(root, shape.id).cloned();
            if node.as_ref().is_some_and(|node| node.name == "p:grpSp") {
                find(deck, page, shape.children(), versions);
                continue;
            }
            node.and_then(|node| version(deck, page, &node, shape))
        };
        versions.extend(node.map(|node| Version { part: page.part.to_owned(), shape: shape.id, node }));
    }
}

/// How Canva has to get a shape, if not as it is.
fn version(deck: &mut Deck, page: &Page, node: &Element, shape: &Shape) -> Option<Element> {
    let part = page.part;
    match &shape.body {
        Body::Shape => text_version(deck, page, node, shape),
        _ if page.is_own => None,
        // It would draw a straight line from corner to corner, half as wide.
        Body::Line => bundle(shape, drawn::lines(shape, shape.line.as_ref()?).collect(), Vec::new()),
        // It would draw a chart of its own.
        Body::Chart(_) => drawn::as_picture(deck, part, shape),
        Body::Group(shapes) => diagram(deck, page, node, shape, shapes),
        Body::Table(table) => table_version(deck, page, node, shape, table),
        Body::Picture(_, None) => {
            let simple = drawn::with_simple_picture(deck, part, node, shape);
            // It does not draw shadows of pictures.
            let Some(shadow) = drawn::shadow_of(deck, node, shape) else { return simple };
            let mut picture = simple.unwrap_or_else(|| node.clone());
            picture.child_mut("p:spPr").into_iter().for_each(|look| look.remove("a:effectLst"));
            bundle(shape, vec![shadow, picture], Vec::new())
        }
        _ => None,
    }
}

/// The same for a table, on which some things have to lie.
fn table_version(deck: &mut Deck, page: &Page, node: &Element, shape: &Shape, table: &Table) -> Option<Element> {
    let PlainTable { node, pictures, texts } = plain_table(node, shape, table, page.scale)?;
    let pictures: Vec<Element> = pictures.iter().filter_map(|cell| drawn::as_picture(deck, page.part, cell)).collect();
    bundle(shape, [node].into_iter().chain(pictures).collect(), texts)
}

/// The same for a usual shape, whose text often needs boxes of its own.
fn text_version(deck: &mut Deck, page: &Page, node: &Element, shape: &Shape) -> Option<Element> {
    let (mut look, mut forms) = (None, None);
    let mut seen = node.clone();
    if !page.is_own {
        let spelled = drawn::spelled(node, shape, &page.palette);
        let simple = drawn::without_circle(deck, page.part, &spelled, shape).unwrap_or(spelled);
        let simple = drawn::without_special(deck, page.part, &simple, shape).unwrap_or(simple);
        let simple = drawn::with_simple_picture(deck, page.part, &simple, shape).unwrap_or(simple);
        // It cuts off what is beyond the frame, and gives all parts of a shape the same look.
        let can_be_seen = !canva_text::is_bare(shape);
        let is_apart = can_be_seen && (drawn::is_beyond(shape) || drawn::has_parts(node, shape));
        // A placeholder would get its text and its look from the layout again.
        let alone = scene::placeholder(node).filter(|_| can_be_seen);
        seen = alone.and_then(|_| drawn::without_layout(deck, page.part, &simple, shape)).unwrap_or_else(|| simple.clone());
        forms = is_apart.then(|| drawn::whole(&seen, shape));
        look = Some(simple).filter(|simple| simple != node);
    }
    let Some(words) = shape.words.as_ref().filter(|words| !words.text().trim().is_empty()) else {
        return forms.map_or(look, |forms| bundle(shape, forms, Vec::new()));
    };
    let node = look.as_ref().unwrap_or(node);
    let boxes = match canva_text::boxes(node, shape, words, page.scale) {
        Ok(boxes) => boxes,
        Err(node) => return Some(node),
    };
    let seen = forms.unwrap_or_else(|| {
        seen.remove("p:txBody");
        if canva_text::is_bare(shape) { Vec::new() } else { vec![seen] }
    });
    bundle(shape, seen, boxes)
}

/// A diagram as a group of usual shapes. Its drawing is a part of its own, which others do not read.
fn diagram(deck: &mut Deck, page: &Page, node: &Element, shape: &Shape, shapes: &[Shape]) -> Option<Element> {
    let part = page.part;
    let ids = node.at(&["a:graphic", "a:graphicData"])?.elements().find(|e| e.local() == "relIds")?;
    let drawing = scene::diagram_drawing(&deck.package, &deck.package.rels(part), ids)?;
    let tree = deck.package.xml(&drawing)?.elements().find(|e| e.local() == "spTree")?;
    let nodes: Vec<Element> = tree.elements().filter(|e| e.local() == "sp").cloned().collect();
    if nodes.len() != shapes.len() {
        return drawn::as_picture(deck, part, shape);
    }
    let rels = deck.package.rels(&drawing);
    let known: BTreeSet<String> = deck.package.rels(part).into_iter().map(|rel| rel.id).collect();
    let mut all = Vec::new();
    for (index, (mut node, inner)) in nodes.into_iter().zip(shapes).enumerate() {
        node.walk_mut(&mut |e| {
            if let Some(name) = e.name.strip_prefix("dsp:") {
                e.name = format!("p:{name}");
            }
            // What the drawing refers to is known to the slide by other names.
            for (_, id) in e.attrs.iter_mut().filter(|(name, _)| name.starts_with("r:")) {
                if let Some(rel) = rels.iter().find(|rel| rel.id == *id) {
                    *id = match rel.is_outside {
                        true => deck.package.relate_outside(part, &rel.kind, &rel.target),
                        false => deck.package.relate(part, &rel.kind, &rel.target),
                    };
                }
            }
        });
        node.unset("modelId");
        node.remove("p:txXfrm");
        // Far from the numbers of all other shapes.
        let id = 900_000_000 + shape.id % 1000 * 1000 + index as u32;
        let about = node.need("p:nvSpPr", &["p:nvSpPr", "p:spPr"]);
        about.put(Element::new("p:nvPr"), &["p:cNvPr", "p:cNvSpPr", "p:nvPr"]);
        about.child_mut("p:cNvPr").into_iter().for_each(|about| about.set("id", id));
        let inner = Shape { id, is_fixed: false, ..inner.clone() };
        all.push(version(deck, page, &node, &inner).unwrap_or(node));
    }
    // Some pictures have become other ones.
    let mut used = BTreeSet::new();
    for node in &all {
        node.walk(&mut |e| used.extend(e.attrs.iter().filter(|(name, _)| name.starts_with("r:")).map(|(_, id)| id.clone())));
    }
    for rel in deck.package.rels(part).into_iter().filter(|rel| !known.contains(&rel.id) && !used.contains(&rel.id)) {
        deck.package.remove_rel(part, &rel.id);
    }
    let inside = Frame { x: 0.0, y: 0.0, ..shape.frame };
    Some(group(shape, shape.id, inside, all))
}

/// A group in the place of a shape. What is in it has places within another frame.
fn group(shape: &Shape, id: u32, inside: Frame, shapes: Vec<Element>) -> Element {
    let mut group = build(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm/></p:grpSpPr></p:grpSp>"#,
    );
    if let Some(about) = group.at_mut(&["p:nvGrpSpPr", "p:cNvPr"]) {
        about.set("id", id);
        about.set("name", &shape.name);
    }
    if let Some(place) = group.at_mut(&["p:grpSpPr", "a:xfrm"]) {
        let plain = |frame: Frame| Frame { turn: 0.0, flip_h: false, flip_v: false, ..frame };
        edit::write_frame(place, &plain(inside));
        let inside: Vec<Element> = place.elements().cloned().collect();
        edit::write_frame(place, &shape.unit.write(plain(shape.frame)));
        for (name, e) in ["a:chOff", "a:chExt"].into_iter().zip(inside) {
            place.push(Element { name: name.to_owned(), ..e });
        }
    }
    shapes.into_iter().for_each(|node| group.push(node));
    group
}

/// A group of what can be seen of a shape and the boxes with its text. One thing alone needs no group.
pub fn bundle(shape: &Shape, seen: Vec<Element>, boxes: Vec<Element>) -> Option<Element> {
    let count = boxes.len();
    let mut all: Vec<Element> = seen.into_iter().chain(boxes).collect();
    if all.len() < 2 {
        return all.pop();
    }
    // No slide has this many shapes, so these numbers are free. The first shape keeps its own.
    let number = |count: usize| shape.id + count as u32 * 1_000_000;
    let first_box = all.len() - count;
    for (index, node) in all.iter_mut().enumerate() {
        let number = match index {
            _ if index >= first_box => number(2 + index - first_box),
            0 => continue,
            _ => number(2 + count + index),
        };
        let about = node.elements_mut().next().and_then(|about| about.child_mut("p:cNvPr"));
        about.into_iter().for_each(|about| about.set("id", number));
    }
    Some(group(shape, number(1), shape.unit.write(shape.frame), all))
}

/// Puts the versions into the file, and the pictures of videos on the internet, which Canva does not
/// take.
pub fn add(deck: &mut Deck, versions: Vec<Version>) {
    for Version { part, shape, node } in versions {
        if let Some(place) = deck.package.xml_mut(&part).and_then(|root| edit::place_mut(root, shape)) {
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
    let path = ["p:cSld", "p:spTree"];
    let is_page = |name: &&str| {
        ["ppt/slides/", "ppt/slideLayouts/", "ppt/slideMasters/"].iter().any(|start| name.starts_with(start))
    };
    let has_version = |name: &str| deck.package.xml(name).and_then(|root| root.at(&path)).is_some_and(has_any);
    let names: Vec<String> =
        deck.package.names().filter(is_page).filter(|name| has_version(name)).map(str::to_owned).collect();
    for name in &names {
        deck.package.trim(name, |root| root.at_mut(&path).into_iter().for_each(clean));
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
pub const PIXEL: f64 = 0.75;
