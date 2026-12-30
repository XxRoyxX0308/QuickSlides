//! Google Slides reads files in its own way. This writes them so that they look the same there.
//!
//! It loses some things that it has written itself: the space above the first paragraph, the whole
//! pixels of its lines, and the color of links. So its own files say these things in another way.
//!
//! In files that QuickSlides has made, text can have fonts that Google Slides does not know, and
//! lines of a fixed height, which it makes too high. Such shapes get a second version. PowerPoint
//! takes the first one, and Google Slides the one for programs that do not know everything.

use crate::colors::Color;
use crate::deck::Deck;
use crate::edit::{self, Target};
use crate::package::Package;
use crate::render;
use crate::scene::{Body, Frame, Scene, Shape, Unit};
use crate::shapes::EMU;
use crate::style::Fill;
use crate::text::{GOOGLE_BASELINE, TextLayout, google_line, google_space, line_height};
use crate::typing::{PARAGRAPH_ORDER, RUN_ORDER};
use crate::words::{Align, Anchor, Direction, Fit, Gap, Maker, Paragraph, Style, Words, piece_text};
use crate::xml::{Element, Node};

/// Makes a presentation ready to be written.
pub fn prepare(deck: &mut Deck) {
    let is_own = made_by_quickslides(&deck.package);
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        if scene.maker == Maker::Google {
            keep_places(deck, slide, &scene);
        } else if is_own {
            add_versions(deck, slide, &scene);
        } else {
            continue;
        }
        keep_link_color(deck, slide, &scene);
    }
}

/// Goes back to the first version of all shapes that have been given a second one.
pub fn take_back(deck: &mut Deck) {
    fn is_second(e: &Element) -> bool {
        let versions = [first_version(e), e.child("mc:Fallback").and_then(|f| f.elements().next())];
        let [Some(first), Some(second)] = versions else { return false };
        // The versions that PowerPoint makes have a picture instead of the text.
        let text = all_text(first);
        !text.is_empty() && text == all_text(second)
    }
    fn first_version(e: &Element) -> Option<&Element> {
        let first = e.child("mc:Choice").filter(|c| c.attr("Requires") == Some("a14"))?;
        first.elements().next().filter(|_| e.name == "mc:AlternateContent")
    }
    fn has_any(tree: &Element) -> bool {
        tree.elements().any(|e| is_second(e) || e.local() == "grpSp" && has_any(e))
    }
    fn replace(tree: &mut Element) {
        for node in &mut tree.children {
            let Node::Element(e) = node else { continue };
            if is_second(e) {
                *e = first_version(e).cloned().unwrap_or_default();
            } else if e.local() == "grpSp" {
                replace(e);
            }
        }
    }
    for slide in 0..deck.len() {
        let path = ["p:cSld", "p:spTree"];
        if deck.root(slide).at(&path).is_some_and(has_any) {
            deck.root_mut(slide).at_mut(&path).into_iter().for_each(replace);
        }
    }
}

fn all_text(e: &Element) -> String {
    let mut text = String::new();
    e.walk(&mut |e| {
        if e.name == "a:t" {
            text.push_str(&e.text());
        }
    });
    text
}

fn made_by_quickslides(package: &Package) -> bool {
    let about = package.related("", "extended-properties");
    let program = about.as_ref().and_then(|part| package.xml(part)?.child("Application"));
    program.is_some_and(|program| program.text() == "QuickSlides")
}

/// All texts on a slide that are not part of its design.
fn texts(shapes: &[Shape]) -> Vec<(Target, &Words)> {
    let mut found = Vec::new();
    for shape in shapes.iter().filter(|shape| !shape.is_fixed && !shape.is_substitute) {
        let words = shape.words.iter().map(|words| (Target { shape: shape.id, cell: None }, words));
        found.extend(words);
        if let Body::Table(table) = &shape.body {
            for (row, cells) in table.rows.iter().enumerate() {
                let cells = cells.cells.iter().enumerate();
                found.extend(cells.map(|(column, cell)| {
                    (Target { shape: shape.id, cell: Some((row, column)) }, &cell.words)
                }));
            }
        }
        found.extend(texts(shape.children()));
    }
    found.retain(|(_, words)| !words.is_empty());
    found
}

// ---- Files from Google Slides ----

/// The first letters decide about the space around a paragraph.
fn first_style(paragraph: &Paragraph) -> &Style {
    let first = paragraph.pieces.iter().find(|piece| !piece.text.is_empty());
    first.map_or(&paragraph.end, |piece| &piece.style)
}

fn largest(paragraph: &Paragraph) -> f64 {
    let sizes = paragraph.pieces.iter().filter(|piece| !piece.text.is_empty()).map(|p| p.style.size);
    let largest = sizes.fold(0.0, f64::max);
    if largest > 0.0 { largest } else { paragraph.end.size }
}

/// Writes lines and gaps as high as they are, and the space at the edge of the text as a part of
/// the edge.
fn keep_places(deck: &mut Deck, slide: usize, scene: &Scene) {
    for (target, words) in texts(&scene.shapes) {
        if matches!(words.fit, Fit::Shrink { size, .. } if size < 1.0) {
            continue;
        }
        let last = words.paragraphs.len() - 1;
        // Nothing comes after a line that is alone.
        let shape = scene.shape(target.shape).filter(|_| last == 0 && target.cell.is_none());
        let is_one_line =
            shape.is_some_and(|shape| render::lay_out(words, shape.text_area).baselines(0).count() == 1);
        let mut gaps = Vec::new();
        let mut edges = [0.0, 0.0];
        for (index, paragraph) in words.paragraphs.iter().enumerate() {
            let size = first_style(paragraph).size;
            let mut new = [Gap::Points(0.0); 3];
            new[0] = match paragraph.line {
                Gap::Share(share) if !is_one_line => {
                    let size = largest(paragraph);
                    Gap::Share(google_line(size, share) / line_height(size))
                }
                line => line,
            };
            let (before, after) = (google_space(paragraph.before, size), google_space(paragraph.after, size));
            let has_edge = target.cell.is_none() && words.direction == Direction::Across;
            if index == 0 && has_edge {
                edges[0] = before;
            } else {
                new[1] = Gap::Points(before);
            }
            // Below the last line there is only something to keep if the text does not begin at the top.
            if index == last && has_edge && words.anchor != Anchor::Top {
                edges[1] = after;
            } else {
                new[2] = Gap::Points(after);
            }
            gaps.push(new);
        }
        let old = words.paragraphs.iter().map(|p| [p.line, p.before, p.after]);
        let is_same = |(old, new): (Gap, Gap)| match (old, new) {
            (Gap::Share(a), Gap::Share(b)) | (Gap::Points(a), Gap::Points(b)) => (a - b).abs() < 0.000_01,
            _ => false,
        };
        let changes: Vec<[Option<Gap>; 3]> = old
            .zip(&gaps)
            .map(|(old, new)| [0, 1, 2].map(|i| Some(new[i]).filter(|gap| !is_same((old[i], *gap)))))
            .collect();
        if edges == [0.0, 0.0] && changes.iter().flatten().all(Option::is_none) {
            continue;
        }
        let Some(body) = edit::shape_mut(deck.root_mut(slide), target.shape)
            .and_then(|shape| edit::text_body_mut(shape, target.cell)) else { continue };
        for (paragraph, changes) in body.elements_mut().filter(|e| e.name == "a:p").zip(changes) {
            for (name, gap) in ["a:lnSpc", "a:spcBef", "a:spcAft"].into_iter().zip(changes) {
                if let Some(gap) = gap {
                    set_gap(paragraph, name, gap);
                }
            }
        }
        for (name, space, inset) in [("tIns", edges[0], words.insets[1]), ("bIns", edges[1], words.insets[3])] {
            if space > 0.0 {
                set_inset(body, name, inset + space);
            }
        }
    }
}

fn set_gap(paragraph: &mut Element, name: &str, gap: Gap) {
    if paragraph.child("a:pPr").is_none() {
        paragraph.children.insert(0, Node::Element(Element::new("a:pPr")));
    }
    let (kind, value) = match gap {
        Gap::Share(share) => ("a:spcPct", share * 100_000.0),
        Gap::Points(points) => ("a:spcPts", points * 100.0),
    };
    let gap = Element::new(name).add(Element::new(kind).with("val", value.round() as i64));
    paragraph.child_mut("a:pPr").into_iter().for_each(|style| style.put(gap.clone(), &PARAGRAPH_ORDER));
}

fn set_inset(body: &mut Element, name: &str, points: f64) {
    let order = ["a:bodyPr", "a:lstStyle", "a:p"];
    body.need("a:bodyPr", &order).set(name, (points * EMU).round() as i64);
}

/// Google Slides shows all links in the color that the design has for them. A slide can say that
/// another color of the design has this role.
fn keep_link_color(deck: &mut Deck, slide: usize, scene: &Scene) {
    const SLOTS: [&str; 10] =
        ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"];
    let mut colors: Vec<Color> = Vec::new();
    for (_, words) in texts(&scene.shapes) {
        let pieces = words.paragraphs.iter().flat_map(|p| &p.pieces);
        colors.extend(pieces.filter(|p| p.style.link.is_some()).map(|p| p.style.color));
    }
    let Some(&color) = colors.first() else { return };
    let palette = &scene.palette;
    if colors.iter().any(|other| *other != color) || palette.named("hlink") == Some(color) {
        return;
    }
    let Some(slot) = SLOTS.into_iter().find(|slot| palette.named(slot) == Some(color)) else { return };
    let mut map = Element::new("a:overrideClrMapping");
    let roles = ["bg1", "tx1", "bg2", "tx2"].into_iter().chain(SLOTS.into_iter().skip(4));
    for role in roles {
        map.set(role, palette.role(role));
    }
    map.set("hlink", slot);
    map.set("folHlink", slot);
    let place = deck.root_mut(slide).need("p:clrMapOvr", &["p:cSld", "p:clrMapOvr", "p:transition", "p:timing"]);
    place.children = vec![Node::Element(map)];
}

// ---- Files from QuickSlides ----

/// A font of Google Fonts that looks like one that Google Slides does not have.
fn known_font(name: &str) -> Option<(String, bool)> {
    let begins = |family: &str| {
        let rest = name.get(family.len()..)?;
        (name[..family.len()].eq_ignore_ascii_case(family) && (rest.is_empty() || rest.starts_with(' '))).then_some(rest)
    };
    if let Some(weight) = begins("Source Sans Pro") {
        // The same font under its new name.
        return Some((format!("Source Sans 3{weight}"), false));
    }
    let weight = begins("Selawik")?;
    Some((format!("Open Sans{}", weight.replace("Semibold", "SemiBold")), true))
}

/// The letters of Open Sans are wider than those of Selawik. This says by how much they have to
/// move together, as a share of their size.
fn tighter(text: &str) -> f64 {
    let share = |c: char| match c {
        _ if c.is_lowercase() => -0.033,
        _ if c.is_uppercase() => -0.015,
        '0'..='9' => -0.02,
        _ => 0.01,
    };
    text.chars().map(share).sum::<f64>() / text.chars().count().max(1) as f64
}

fn needs_version(words: &Words) -> bool {
    let has_font = |style: &Style| style.latin.as_deref().and_then(known_font).is_some();
    words.paragraphs.iter().any(|paragraph| {
        let mut pieces = paragraph.pieces.iter().filter(|piece| !piece.text.trim().is_empty());
        pieces.any(|piece| has_font(&piece.style) || matches!(paragraph.line, Gap::Points(_)))
    })
}

fn add_versions(deck: &mut Deck, slide: usize, scene: &Scene) {
    let mut places: Vec<(Target, &Words)> = texts(&scene.shapes);
    places.retain(|(_, words)| needs_version(words));
    let mut ids: Vec<u32> = places.iter().map(|(target, _)| target.shape).collect();
    ids.dedup();
    for id in ids {
        let Some(shape) = scene.shape(id) else { continue };
        let Some(node) = edit::shape_mut(deck.root_mut(slide), id) else { continue };
        let mut second = node.clone();
        for (target, words) in places.iter().filter(|(target, _)| target.shape == id) {
            if target.cell.is_none() {
                move_lines(&mut second, shape, words);
            }
            let Some(body) = edit::text_body_mut(&mut second, target.cell) else { continue };
            for (e, paragraph) in body.elements_mut().filter(|e| e.name == "a:p").zip(&words.paragraphs) {
                use_known_fonts(e, paragraph);
                if let (Gap::Points(points), Some(_)) = (paragraph.line, target.cell) {
                    set_gap(e, "a:lnSpc", Gap::Share(points / line_height(largest(paragraph))));
                }
            }
        }
        let first = std::mem::take(node);
        *node = Element::new("mc:AlternateContent")
            .with("xmlns:mc", "http://schemas.openxmlformats.org/markup-compatibility/2006")
            .add(
                Element::new("mc:Choice")
                    .with("xmlns:a14", "http://schemas.microsoft.com/office/drawing/2010/main")
                    .with("Requires", "a14")
                    .add(first),
            )
            .add(Element::new("mc:Fallback").add(second));
    }
}

fn use_known_fonts(e: &mut Element, paragraph: &Paragraph) {
    let mut pieces = paragraph.pieces.iter();
    for e in e.elements_mut() {
        let (place, style, text) = if e.name == "a:endParaRPr" {
            (e, &paragraph.end, "")
        } else {
            if piece_text(e, 1).is_none() {
                continue;
            }
            let Some(piece) = pieces.next() else { return };
            if !matches!(e.local(), "r" | "fld" | "br") {
                continue;
            }
            (e.need("a:rPr", &["a:rPr", "a:pPr", "a:t"]), &piece.style, piece.text.as_str())
        };
        let Some((font, is_wider)) = style.latin.as_deref().and_then(known_font) else { continue };
        // Bold would be less than black.
        if style.bold && font.ends_with(" Black") {
            place.set("b", 0);
        }
        if is_wider && !text.is_empty() {
            let spacing = style.spacing + tighter(text) * style.size;
            place.set("spc", (spacing * 100.0).round() as i64);
        }
        place.put(Element::new("a:latin").with("typeface", font), &RUN_ORDER);
    }
}

/// The lines of a paragraph, in points from the top of the area for the text.
struct Lines {
    first: f64,
    last: f64,
    /// From one line to the next.
    step: f64,
    /// Which share of the usual height this is in Google Slides.
    share: f64,
    /// From the top of a line to its baseline in Google Slides.
    baseline: f64,
}

/// How much more room than here a line can need. In the PDF files that Google Slides makes, letters
/// take about 5% more than on its page.
const SPARE: f64 = 1.08;

/// By how much a box is too narrow to be sure that no line breaks in Google Slides, if none does
/// here. The second value is the side to which it can grow, or 0 for both.
fn missing_width(shape: &Shape, words: &Words, layout: &TextLayout) -> Option<(f64, f64)> {
    let breaks = |paragraph: &Paragraph| paragraph.text().matches('\n').count();
    let mut paragraphs = words.paragraphs.iter().enumerate();
    if !words.wraps || !paragraphs.all(|(i, p)| layout.baselines(i).count() == breaks(p) + 1 && !p.is_rtl) {
        return None;
    }
    let align = words.paragraphs.first()?.align;
    if words.paragraphs.iter().any(|p| p.align != align) {
        return None;
    }
    let room = shape.text_area[2] - shape.text_area[0] - words.insets[0] - words.insets[2];
    let missing = Some(layout.width * SPARE - room).filter(|missing| *missing > 0.0)?;
    Some((missing, match align {
        Align::Center => 0.0,
        Align::Right => -1.0,
        _ => 1.0,
    }))
}

/// Changes the space around the lines so that they are in Google Slides where they are here.
fn move_lines(e: &mut Element, shape: &Shape, words: &Words) {
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, spacing } if size < 1.0 || spacing < 1.0);
    if words.direction != Direction::Across || words.columns > 1 || is_shrunk {
        return;
    }
    let layout = render::lay_out(words, shape.text_area);
    let mut all: Vec<Lines> = Vec::new();
    for (index, paragraph) in words.paragraphs.iter().enumerate() {
        let own: Vec<(f64, f64)> = layout.baselines(index).collect();
        let (Some(&(first, height)), Some(&(last, _))) = (own.first(), own.last()) else { return };
        let step = match paragraph.line {
            Gap::Share(_) if own.len() > 1 => (last - first) / (own.len() - 1) as f64,
            _ => height,
        };
        let size = largest(paragraph);
        let share = step / line_height(size);
        let baseline = GOOGLE_BASELINE as f64 * size * share.min(1.0);
        all.push(Lines { first, last, step, share, baseline });
    }
    let (Some(first), Some(last)) = (all.first(), all.last()) else { return };
    // How much is above and below the baselines at the ends. A higher last line has no space below it.
    let above = first.baseline;
    let below = last.step / last.share.max(1.0) - last.baseline;
    let room = shape.text_area[3] - shape.text_area[1];
    let (top, bottom) = (first.first - above, room - last.last - below);
    let [_, old_top, _, old_bottom] = words.insets;
    // How far the whole box moves, where there is no other way.
    let mut down = 0.0;
    let insets = match words.anchor {
        Anchor::Top => {
            down = top.min(0.0);
            [top.max(0.0), old_bottom]
        }
        Anchor::Bottom => {
            down = -bottom.min(0.0);
            [old_top, bottom.max(0.0)]
        }
        // The text is in the middle of what the edges leave.
        Anchor::Middle => {
            let least = old_top.min(old_bottom);
            [least + (top - bottom).max(0.0), least + (bottom - top).max(0.0)]
        }
    };
    let Some(body) = edit::text_body_mut(e, None) else { return };
    set_inset(body, "tIns", insets[0]);
    set_inset(body, "bIns", insets[1]);
    let mut above: Option<&Lines> = None;
    for (paragraph, lines) in body.elements_mut().filter(|e| e.name == "a:p").zip(&all) {
        let before = above.map_or(0.0, |a| lines.first - lines.baseline - a.last - a.step + a.baseline);
        set_gap(paragraph, "a:lnSpc", Gap::Share(lines.share));
        set_gap(paragraph, "a:spcBef", Gap::Points(before.max(0.0)));
        set_gap(paragraph, "a:spcAft", Gap::Points(0.0));
        above = Some(lines);
    }
    // Nobody can see where a box without fill and line is, so it can move and grow.
    let old = shape.frame;
    let is_bare = shape.fill == Fill::None && shape.line.is_none();
    if !is_bare || shape.unit != Unit::default() || old.flip_h || old.flip_v || shape.text_turn != 0.0 {
        return;
    }
    let (more, side) = missing_width(shape, words, &layout).unwrap_or_default();
    if down.abs() > 0.05 || more > 0.0 {
        let right = more / 2.0 * side;
        let (sin, cos) = old.turn.to_radians().sin_cos();
        let (x, y) = (old.x - more / 2.0 + cos * right - sin * down, old.y + sin * right + cos * down);
        let frame = Frame { x, y, w: old.w + more, ..old };
        if let Some(properties) = e.elements_mut().find(|p| p.local() == "spPr") {
            edit::write_frame(properties.need("a:xfrm", &edit::SHAPE_ORDER), &frame);
        }
    }
}
