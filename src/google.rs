//! Google Slides reads files in its own way. This writes them so that they look the same there.
//!
//! It loses some things that it has written itself: the space above the first paragraph, the whole
//! pixels of its lines, and the color of links. So its own files say these things in another way.
//!
//! In files from QuickSlides and Canva, text can have fonts that Google Slides does not know, and
//! lines of a fixed height, which it makes too high. Such shapes get a second version. PowerPoint
//! takes the first one, and Google Slides the one for programs that do not know everything.

use crate::colors::Color;
use crate::deck::Deck;
use crate::edit::{self, Target};
use crate::images;
use crate::media::{self, Media};
use crate::package::Package;
use crate::render;
use crate::scene::{Body, Frame, Scene, Shape, Unit};
use crate::shapes::EMU;
use crate::style::{Fill, Line, Tip};
use crate::text::{
    CANVA_FONT, GOOGLE_BASELINE, SANS_WIDTHS, SERIF_WIDTHS, TextLayout, google_line, google_space, has_letter,
    is_chinese, is_traditional, line_height, width,
};
use crate::typing::{PARAGRAPH_ORDER, RUN_ORDER};
use crate::words::{Align, Anchor, Direction, Fit, Gap, Maker, Paragraph, Piece, Style, Words, piece_text};
use crate::xml::{Element, Node};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;
use tiny_skia::{Path, PathSegment, Point, Rect};

/// Makes a presentation ready to be written.
pub fn prepare(deck: &mut Deck) {
    let is_own = made_by_quickslides(&deck.package);
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        add_covers(deck, slide, &scene);
        embed_videos(deck, slide);
        if scene.maker == Maker::Google {
            keep_places(deck, slide, &scene);
        } else if is_own || scene.maker == Maker::Canva {
            add_versions(deck, slide, &scene);
            add_video_links(deck, slide, &scene);
            add_tips(deck, slide, &scene.shapes);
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
        if first.local() == "pic" {
            let is_video = |e: &Element| e.find("videoFile").is_some();
            return second.local() == "pic" && is_video(first) && !is_video(second);
        }
        let is_drawn = |e: &Element| e.child("p:spPr").is_some_and(|e| e.child("a:custGeom").is_some());
        let has_tips = |e: &Element| e.find("headEnd").or_else(|| e.find("tailEnd")).is_some();
        if has_tips(first) && !is_drawn(first) && is_drawn(second) {
            return !has_tips(second);
        }
        // The versions that PowerPoint makes have a picture instead of the text.
        let text = all_text(first);
        !text.trim().is_empty() && text.replace(' ', "") == all_text(second).replace(' ', "")
    }
    fn first_version(e: &Element) -> Option<&Element> {
        let first = e.child("mc:Choice").filter(|c| c.attr("Requires") == Some("a14"))?;
        // PowerPoint itself writes two versions of things with formulas, and these stay.
        let is_own = first.attr("xmlns:a14").is_some() && first.find("m").is_none();
        first.elements().next().filter(|_| is_own && e.name == "mc:AlternateContent")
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

pub fn made_by_quickslides(package: &Package) -> bool {
    let about = package.related("", "extended-properties");
    let program = about.as_ref().and_then(|part| package.xml(part)?.child("Application"));
    program.is_some_and(|program| program.text() == "QuickSlides")
}

/// All texts on a slide that are not part of its design.
pub fn texts(shapes: &[Shape]) -> Vec<(Target, &Words)> {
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
    // Nobody can see where a text of only spaces is, but in a table it keeps a row as high as it is.
    found.retain(|(target, words)| !words.is_empty() && (target.cell.is_some() || !words.text().trim().is_empty()));
    found
}

// ---- Videos ----

/// Puts the pictures of videos on YouTube into a file that has only an empty area for them.
fn add_covers(deck: &mut Deck, slide: usize, scene: &Scene) {
    for (shape, media) in scene.media().into_iter().filter(|(shape, _)| !shape.is_fixed) {
        let (Body::Picture(picture, _), Some(name)) = (&shape.body, media.youtube()) else { continue };
        if !media::has_no_cover(&deck.package, &picture.part) {
            continue;
        }
        if let Some(cover) = media::cover(name).and_then(|file| images::import(file.to_vec())) {
            deck.replace_picture(slide, shape.id, &cover);
        }
    }
}

/// Gives videos on YouTube the address that PowerPoint needs to play them. Canva takes files with it,
/// too.
fn embed_videos(deck: &mut Deck, slide: usize) {
    let part = deck.part(slide).to_owned();
    for rel in deck.package.rels(&part).into_iter().filter(|rel| rel.is_outside && rel.kind == "video") {
        let media = Media::Web(rel.target);
        if let (Some(name), Media::Web(address)) = (media.youtube(), &media)
            && !address.contains("/embed/")
        {
            let address = format!("https://www.youtube.com/embed/{name}");
            deck.package.readdress(&part, &rel.id, &address);
        }
    }
}

/// Google Slides makes a plain picture of a video. A link on this picture leads to the video.
fn add_video_links(deck: &mut Deck, slide: usize, scene: &Scene) {
    for (shape, media) in scene.media().into_iter().filter(|(shape, media)| !shape.is_fixed && media.plays()) {
        let Media::Web(address) = media else { continue };
        let part = deck.part(slide).to_owned();
        let page = media.youtube().map(|name| format!("https://www.youtube.com/watch?v={name}"));
        let link = deck.package.relate_outside(&part, "hyperlink", page.as_ref().unwrap_or(address));
        let Some(node) = edit::shape_mut(deck.root_mut(slide), shape.id).filter(|e| e.name == "p:pic") else { continue };
        let mut second = node.clone();
        let Some(about) = second.child_mut("p:nvPicPr") else { continue };
        about.child_mut("p:nvPr").into_iter().for_each(|e| e.remove_any(&["a:videoFile", "p:extLst"]));
        let link = Element::new("a:hlinkClick").with("r:id", link);
        about.child_mut("p:cNvPr").into_iter().for_each(|e| e.put(link.clone(), &["a:hlinkClick", "a:extLst"]));
        put_versions(node, second);
    }
}

/// Lets PowerPoint and QuickSlides see what is there, and Google Slides something else.
fn put_versions(node: &mut Element, second: Element) {
    let first = std::mem::take(node);
    *node = versions()
        .add(
            Element::new("mc:Choice")
                .with("xmlns:a14", "http://schemas.microsoft.com/office/drawing/2010/main")
                .with("Requires", "a14")
                .add(first),
        )
        .add(Element::new("mc:Fallback").add(second));
}

/// Holds versions of a shape. A program takes the first one that it says it can read.
pub fn versions() -> Element {
    let name = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    Element::new("mc:AlternateContent").with("xmlns:mc", name)
}

/// The version of a video that is only a picture.
pub fn plain_picture(e: &Element) -> Option<&Element> {
    let first = e.child("mc:Choice").and_then(|e| e.elements().next())?;
    first.find("videoFile").filter(|_| first.name == "p:pic")?;
    e.child("mc:Fallback")?.elements().next().filter(|e| e.name == "p:pic")
}

// ---- Lines ----

/// The tips of lines have other sizes in Google Slides. So it gets a shape that looks like the line.
fn add_tips(deck: &mut Deck, slide: usize, shapes: &[Shape]) {
    for shape in shapes.iter().filter(|shape| !shape.is_fixed && !shape.is_substitute) {
        add_tips(deck, slide, shape.children());
        let (Body::Line, Some(line), Some(outline)) = (&shape.body, &shape.line, shape.geometry.outlines.first())
        else {
            continue;
        };
        if line.start.tip == Tip::None && line.end.tip == Tip::None {
            continue;
        }
        let Some(node) = edit::shape_mut(deck.root_mut(slide), shape.id) else { continue };
        if let Some(second) = drawn_line(node, shape, line, &outline.path) {
            put_versions(node, second);
        }
    }
}

fn drawn_line(node: &Element, shape: &Shape, line: &Line, path: &Path) -> Option<Element> {
    let about = node.elements().next()?.child("p:cNvPr")?.clone();
    let mut style = node.child("p:spPr")?.child("a:ln")?.clone();
    style.remove_any(&["a:headEnd", "a:tailEnd"]);
    style.set("w", (line.width * EMU).round() as i64);
    let (own, tips) = render::with_tips(path, line);
    let bounds = tips.iter().map(|(tip, _)| tip.bounds());
    let bounds = bounds.fold(own.bounds(), |all, tip| {
        let [left, top] = [all.left().min(tip.left()), all.top().min(tip.top())];
        let [right, bottom] = [all.right().max(tip.right()), all.bottom().max(tip.bottom())];
        Rect::from_ltrb(left, top, right, bottom).unwrap_or(all)
    });
    let size = |points: f32| (f64::from(points) * EMU).round() as i64;
    let mut paths = Element::new("a:pathLst");
    let parts = std::iter::once((&own, true)).chain(tips.iter().map(|(tip, width)| (tip, width.is_some())));
    for (part, is_line) in parts {
        let mut e = Element::new("a:path").with("w", size(bounds.width())).with("h", size(bounds.height()));
        if is_line { e.set("fill", "none") } else { e.set("stroke", 0) }
        let point = |p: Point| {
            Element::new("a:pt").with("x", size(p.x - bounds.left())).with("y", size(p.y - bounds.top()))
        };
        for step in part.segments() {
            let (name, points) = match step {
                PathSegment::MoveTo(a) => ("a:moveTo", vec![a]),
                PathSegment::LineTo(a) => ("a:lnTo", vec![a]),
                PathSegment::QuadTo(a, b) => ("a:quadBezTo", vec![a, b]),
                PathSegment::CubicTo(a, b, c) => ("a:cubicBezTo", vec![a, b, c]),
                PathSegment::Close => ("a:close", Vec::new()),
            };
            e.push(points.into_iter().fold(Element::new(name), |step, p| step.add(point(p))));
        }
        paths.push(e);
    }
    let mut geometry = Element::new("a:custGeom");
    ["a:avLst", "a:gdLst", "a:ahLst", "a:cxnLst"].into_iter().for_each(|name| geometry.push(Element::new(name)));
    let area = Element::new("a:rect").with("l", 0).with("t", 0).with("r", "r").with("b", "b");
    // How far the middle of what is drawn is from the middle of the line.
    let old = shape.frame;
    let aside = f64::from(bounds.left() + bounds.right()) / 2.0 - old.w / 2.0;
    let down = f64::from(bounds.top() + bounds.bottom()) / 2.0 - old.h / 2.0;
    let (aside, down) = (if old.flip_h { -aside } else { aside }, if old.flip_v { -down } else { down });
    let (sin, cos) = old.turn.to_radians().sin_cos();
    let (w, h) = (f64::from(bounds.width()), f64::from(bounds.height()));
    let (x, y) = old.center();
    let (x, y) = (x + aside * cos - down * sin - w / 2.0, y + aside * sin + down * cos - h / 2.0);
    let mut place = Element::new("a:xfrm");
    edit::write_frame(&mut place, &shape.unit.write(Frame { x, y, w, h, ..old }));
    let mut look = Element::new("p:spPr").add(place).add(geometry.add(area).add(paths));
    if let Some(fill) = style.child("a:solidFill") {
        look.push(fill.clone());
    }
    let about = Element::new("p:nvSpPr").add(about).add(Element::new("p:cNvSpPr")).add(Element::new("p:nvPr"));
    Some(Element::new("p:sp").add(about).add(look.add(style)))
}

// ---- Files from Google Slides ----

/// The first letters decide about the space around a paragraph.
pub fn first_style(paragraph: &Paragraph) -> &Style {
    let first = paragraph.pieces.iter().find(|piece| !piece.text.is_empty());
    first.map_or(&paragraph.end, |piece| &piece.style)
}

pub fn largest(paragraph: &Paragraph) -> f64 {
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

pub fn set_gap(paragraph: &mut Element, name: &str, gap: Gap) {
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

pub fn set_inset(body: &mut Element, name: &str, points: f64) {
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

// ---- Files from QuickSlides and Canva ----

/// Fonts that Google Slides does not have, those that it has and that look like them, and what
/// says how wide these are.
const SIMILAR: [(&str, &str, Option<&str>); 6] = [
    // The same font under its new name.
    ("Source Sans Pro", "Source Sans 3", None),
    ("Selawik", "Noto Sans", Some(SANS_WIDTHS)),
    ("Canva Sans", "Noto Sans", Some(SANS_WIDTHS)),
    // The same font again, which is a bit different here.
    ("Noto Sans", "Noto Sans", Some(SANS_WIDTHS)),
    ("Noto Serif", "Merriweather", Some(SERIF_WIDTHS)),
    ("Shippori Mincho", "Merriweather", Some(SERIF_WIDTHS)),
];

/// How names of fonts for Chinese begin that Google Slides does not have, and similar ones for
/// traditional and simplified Chinese.
const CHINESE: [(&str, &str, &str); 6] = [
    ("\u{82AB}\u{837D}", "Iansui", "Iansui"),
    ("\u{601D}\u{6E90}\u{5B8B}", "PMingLiU", "SimSun"),
    ("Source Han Serif", "PMingLiU", "SimSun"),
    ("Noto Serif", "PMingLiU", "SimSun"),
    ("Shippori Mincho", "PMingLiU", "SimSun"),
    ("", "Noto Sans TC", "Noto Sans SC"),
];

const WEIGHTS: [&str; 12] = [
    "thin", "extralight", "light", "semilight", "regular", "medium", "semibold", "bold", "extrabold",
    "black", "heavy", "italic",
];

/// The name of a font without its weight.
pub fn family_of(name: &str) -> &str {
    let is_weight = |word: &str| WEIGHTS.iter().any(|known| known.eq_ignore_ascii_case(word));
    match name.rsplit_once(' ') {
        Some((family, last)) if is_weight(last) => family_of(family),
        _ => name,
    }
}

/// Whether Google Slides has a font. The list was made by giving it many names.
fn is_known(name: &str) -> bool {
    static KNOWN: OnceLock<HashSet<String>> = OnceLock::new();
    let all = || include_str!("../assets/google-fonts.txt").lines().map(str::to_lowercase).collect();
    // The letters of these are signs, which no other font has.
    let is_sign = |name: &str| ["Wingdings", "Webdings", "Symbol"].iter().any(|sign| name.starts_with(sign));
    KNOWN.get_or_init(all).contains(&name.to_lowercase()) || is_sign(name)
}

/// What to use in another program instead of a font.
pub struct Other {
    pub name: String,
    /// A font here that is as wide.
    pub widths: Option<String>,
    /// The weight is not in the name.
    pub is_bold: bool,
}

/// Another font for one that Google Slides does not have. It would take Arial for all of them.
fn other_font(name: &str) -> Option<Other> {
    let family = family_of(name);
    let weight = name[family.len()..].replace("Semibold", "SemiBold");
    if let Some((_, similar, widths)) = SIMILAR.iter().find(|(own, ..)| own.eq_ignore_ascii_case(family)) {
        let widths = widths.map(|widths| format!("{widths}{weight}"));
        return Some(Other { name: format!("{similar}{weight}"), widths, is_bold: false });
    }
    if is_known(name) || is_known(family) {
        return None;
    }
    let weight = weight.to_lowercase();
    let is_bold = ["bold", "black", "heavy"].iter().any(|word| weight.contains(word));
    let widths = if is_bold { "Arial Bold" } else { "Arial" };
    Some(Other { name: "Arial".to_owned(), widths: Some(widths.to_owned()), is_bold })
}

/// A style with another font, if there is one.
pub fn with_font(style: &Style, font: Option<&str>) -> Style {
    let Some(font) = font else { return style.clone() };
    let (font, bold) = match font.strip_suffix(" Bold") {
        Some(font) => (font, true),
        None => (font, style.bold),
    };
    Style { latin: Some(font.to_owned()), asian: None, symbol: None, bold, ..style.clone() }
}

/// By how much the letters of a text have to move apart to be as wide together in Google Slides, which
/// has kerning and maybe another font.
fn space_for(text: &str, style: &Style, look: &Look, font: Option<&str>) -> f64 {
    let there = width(text, &with_font(style, font), true);
    (width(text, style, look.kerning) - there) / text.chars().count().max(1) as f64
}

fn has_other_font(paragraph: &Paragraph) -> bool {
    let mut pieces = paragraph.pieces.iter().filter(|piece| !piece.text.trim().is_empty());
    pieces.any(|piece| piece.style.latin.as_deref().and_then(other_font).is_some())
}

fn needs_version(shape: &Shape, target: Target, words: &Words) -> bool {
    let is_fixed = |p: &Paragraph| matches!(p.line, Gap::Points(_)) && !p.text().trim().is_empty();
    if words.maker == Maker::Canva || words.paragraphs.iter().any(|p| is_fixed(p) || has_other_font(p)) {
        return true;
    }
    let layout = target.cell.is_none().then(|| render::lay_out(words, shape.text_area));
    let ends = |index| layout.as_ref().map_or(Vec::new(), |layout| line_ends(words, layout, index, 0.0));
    (0..words.paragraphs.len()).any(|index| ends(index).iter().any(|end| end.space.is_some()))
}

/// What makes a line end in Google Slides where it ends here.
pub struct End {
    at: usize,
    /// How much closer together the letters have to be to fit into the line for sure.
    less: f64,
    /// How wide the space at the end has to be to keep the next word out of the line. Nobody sees
    /// spaces there.
    space: Option<f64>,
    /// Whether the line has to end here for sure, for programs with other rules.
    pub is_kept: bool,
}

/// The lines of a paragraph in a box that is a bit wider there than here.
fn line_ends(words: &Words, layout: &TextLayout, index: usize, more: f64) -> Vec<End> {
    let paragraph = &words.paragraphs[index];
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, .. } if size < 1.0);
    if words.direction != Direction::Across || paragraph.is_rtl || is_shrunk {
        return Vec::new();
    }
    let text = paragraph.text();
    let mut start = 0;
    let mut ends = Vec::new();
    for (at, free) in layout.ends(index) {
        let (line, free) = (&text[start..at], free + more);
        let own = line.trim_end_matches([' ', '\n']);
        let count = own.chars().count().max(1) as f64;
        // The numbers in the file are rounded, and those of Google Slides, too.
        let less = ((count * 0.01 + 0.05 - free) / count).clamp(0.0, 0.1);
        let has_next = !line.ends_with('\n') && !text[at..].trim_matches(' ').is_empty();
        let space = has_next.then(|| end_space(paragraph, &text, at, free, layout.kerning)).flatten();
        ends.push(End { at, less, space, is_kept: false });
        start = at;
    }
    ends
}

/// The same, without anything that keeps them as they are.
pub fn plain_ends(layout: &TextLayout, index: usize) -> Vec<End> {
    layout.ends(index).into_iter().map(|(at, _)| End { at, less: 0.0, space: None, is_kept: false }).collect()
}

fn end_space(paragraph: &Paragraph, text: &str, at: usize, free: f64, kerning: bool) -> Option<f64> {
    let last = text[..at].chars().next_back()?;
    let rest = &text[at..];
    let first = rest.chars().next()?;
    // What Google Slides keeps together at the start of the next line.
    let next = if is_chinese(first) {
        &rest[..first.len_utf8()]
    } else {
        rest.split(|letter| letter == ' ' || letter == '\n' || is_chinese(letter)).next()?
    };
    let mut end = 0;
    let style = paragraph.pieces.iter().find(|piece| {
        end += piece.text.len();
        at < end
    });
    let style = &style?.style;
    let can_break = last == ' ' || is_chinese(last) || is_chinese(first);
    let is_inside = last.is_alphanumeric() && first.is_alphanumeric() || style.link.is_some();
    let needed = width(next, style, kerning) * 0.97 - 1.0 + if last == ' ' { style.size * 0.25 } else { 0.0 };
    if can_break { needed < free } else { !is_inside }.then(|| free.max(0.0))
}

fn add_versions(deck: &mut Deck, slide: usize, scene: &Scene) {
    let mut places: Vec<(Target, &Words)> = texts(&scene.shapes);
    places.retain(|(target, words)| {
        scene.shape(target.shape).is_some_and(|shape| needs_version(shape, *target, words))
    });
    let mut ids: Vec<u32> = places.iter().map(|(target, _)| target.shape).collect();
    ids.dedup();
    for id in ids {
        let Some(shape) = scene.shape(id) else { continue };
        let Some(node) = edit::shape_mut(deck.root_mut(slide), id) else { continue };
        let mut second = node.clone();
        for (target, words) in places.iter().filter(|(target, _)| target.shape == id) {
            let more = if target.cell.is_none() { move_lines(&mut second, shape, words) } else { 0.0 };
            let layout = target.cell.is_none().then(|| render::lay_out(words, shape.text_area));
            let Some(body) = edit::text_body_mut(&mut second, target.cell) else { continue };
            let paragraphs = words.paragraphs.iter().zip(sizes(words)).enumerate();
            for (e, (index, (paragraph, size))) in body.elements_mut().filter(|e| e.name == "a:p").zip(paragraphs) {
                let look = Look {
                    other_font,
                    space: None,
                    is_canva: words.maker == Maker::Canva,
                    kerning: layout.as_ref().map_or(words.maker != Maker::Canva, |layout| layout.kerning),
                    spaces: layout.as_ref().map_or(&[], |layout| layout.spaces(index)),
                    ends: layout.as_ref().map_or(Vec::new(), |layout| line_ends(words, layout, index, more)),
                };
                use_known_fonts(e, paragraph, &look);
                if is_free(paragraph) {
                    let order = ["a:pPr", "a:br", "a:r", "a:fld", "a:endParaRPr"];
                    e.need("a:endParaRPr", &order).set("sz", (size * 100.0).round() as i64);
                }
                if let (Gap::Points(points), Some(_)) = (paragraph.line, target.cell) {
                    set_gap(e, "a:lnSpc", Gap::Share(points / line_height(size)));
                }
            }
        }
        put_versions(node, second);
    }
}

/// What a paragraph looks like here, apart from its styles, and what another program does with it.
pub struct Look<'a> {
    pub other_font: fn(&str) -> Option<Other>,
    /// The space between all letters, as a share of their size. Without it each part gets its own.
    pub space: Option<f64>,
    pub is_canva: bool,
    pub kerning: bool,
    /// See [`TextLayout::spaces`].
    pub spaces: &'a [(Range<usize>, f32)],
    pub ends: Vec<End>,
}

/// Letters next to each other that look the same in Google Slides.
struct Part {
    text: String,
    line: usize,
    /// Whether this is the space at the end of a line, which nobody sees.
    is_end: bool,
    /// Whether it is not in the text.
    is_new: bool,
    /// Whether the line ends behind it, but not the text.
    is_last: bool,
    /// The font for Chinese letters, if it is not the one of the text.
    chinese: Option<&'static str>,
    /// The space after each letter, if it is not the usual one.
    space: Option<f64>,
}

impl Part {
    fn new(text: String) -> Part {
        Part { text, line: 0, is_end: false, is_new: false, is_last: false, chinese: None, space: None }
    }
}

const TEXT_ORDER: [&str; 3] = ["a:rPr", "a:pPr", "a:t"];

pub fn use_known_fonts(e: &mut Element, paragraph: &Paragraph, look: &Look) {
    let text = paragraph.text();
    let (mut pieces, mut end) = (paragraph.pieces.iter(), 0);
    let mut nodes = Vec::new();
    for mut node in std::mem::take(&mut e.children) {
        let piece = match &mut node {
            Node::Element(e) if e.name == "a:endParaRPr" => {
                set_font(e, &paragraph.end, &Part::new(String::new()), look);
                None
            }
            Node::Element(e) => piece_text(e, 1).and_then(|_| pieces.next()),
            Node::Text(_) => None,
        };
        let (Node::Element(run), Some(piece)) = (&mut node, piece) else {
            nodes.push(node);
            continue;
        };
        let start = end;
        end += piece.text.len();
        if run.local() == "r" && !piece.text.is_empty() && !piece.text.contains('\n') {
            for part in parts(paragraph, &text, start..end, &piece.style, look) {
                let mut run = run.clone();
                run.need("a:t", &TEXT_ORDER).set_text(&part.text);
                let place = run.need("a:rPr", &TEXT_ORDER);
                set_font(place, &piece.style, &part, look);
                let end = look.ends.get(part.line);
                if part.is_end && end.is_some_and(|end| end.space.is_some()) {
                    hide(place, &part);
                }
                let line_break = Element::new("a:br").add(place.clone());
                nodes.push(Node::Element(run));
                if part.is_last && end.is_some_and(|end| end.is_kept) {
                    nodes.push(Node::Element(line_break));
                }
            }
            continue;
        }
        if matches!(run.local(), "r" | "fld" | "br") {
            let part = Part::new(piece.text.clone());
            set_font(run.need("a:rPr", &TEXT_ORDER), &piece.style, &part, look);
        }
        nodes.push(node);
    }
    e.children = nodes;
}

/// Takes a piece of text from Canva apart. Google Slides has the same font for Chinese, but uses it
/// only where the text says so. It also does not know that Canva draws some letters closer together
/// or further apart, and that the space after the last letter of a line does not count there.
fn parts(paragraph: &Paragraph, text: &str, range: Range<usize>, style: &Style, look: &Look) -> Vec<Part> {
    let font = style.latin.as_deref().unwrap_or_default();
    let similar = CHINESE.iter().find(|(start, ..)| font.starts_with(start));
    let similar = similar.map(|(_, usual, simple)| if is_traditional(text) { *usual } else { *simple });
    let is_other = (look.other_font)(font).is_some();
    let similar = similar.filter(|_| is_other);
    let has_side = matches!(paragraph.align, Align::Center | Align::Right) && style.spacing != 0.0;
    // Another font can only be as wide in every line if each has its own space.
    let has_other = |piece: &Piece| piece.style.latin.as_deref().and_then(look.other_font).is_some();
    let is_exact = look.space.is_none() && (!look.kerning || paragraph.pieces.iter().any(has_other))
        || look.ends.iter().any(|end| end.is_kept);
    let mut parts: Vec<Part> = Vec::new();
    for (at, letter) in text[range.clone()].char_indices() {
        let (at, after) = (range.start + at, range.start + at + letter.len_utf8());
        let line = look.ends.iter().position(|end| at < end.at).unwrap_or(0);
        let end = look.ends.get(line);
        // Behind it are only spaces that nobody sees.
        let is_last = text[after..end.map_or(text.len(), |end| end.at)].trim_matches([' ', '\n']).is_empty();
        let is_end = letter == ' ' && is_last && line + 1 < look.ends.len();
        let less = end.map_or(0.0, |end| end.less);
        let space = match look.spaces.iter().find(|(place, _)| place.contains(&at)) {
            // The file has hundredths of a point. A full line must not become longer.
            Some((_, space)) => Some(((f64::from(*space) - less) * 100.0 + 0.001).floor() / 100.0),
            None if look.space.is_some() => None,
            None if has_side && is_last => Some(0.0),
            None => (less > 0.0).then_some(style.spacing - less),
        };
        let chinese = match letter {
            ' '..='~' => None,
            _ if look.is_canva && !has_letter(font, letter) && has_letter(CANVA_FONT, letter) => Some(CANVA_FONT),
            _ => similar.filter(|_| is_chinese(letter)),
        };
        let part = Part { line, is_end, chinese, space, ..Part::new(letter.to_string()) };
        match parts.last_mut() {
            Some(last)
                if last.chinese == chinese
                    && last.space == space
                    && last.is_end == is_end
                    && (last.line == line || !is_exact) =>
            {
                last.text.push(letter);
            }
            _ => parts.push(part),
        }
        if let Some(space) = end.filter(|end| after == end.at).and_then(|end| end.space) {
            // Only the last of several spaces can be the one that ends the line.
            if let Some(last) = parts.last_mut().filter(|_| is_end) {
                last.text.pop();
                parts.retain(|part| !part.text.is_empty());
            }
            let space = Some(space);
            parts.push(Part { line, is_end: true, is_new: !is_end, space, ..Part::new(" ".to_owned()) });
        }
        if line + 1 < look.ends.len() && end.is_some_and(|end| after == end.at) {
            parts.last_mut().into_iter().for_each(|part| part.is_last = true);
        }
    }
    parts
}

/// Leaves only the size of a space at the end of a line. One that is not in the text is tiny.
fn hide(place: &mut Element, part: &Part) {
    place.remove_any(&["a:highlight", "a:hlinkClick", "a:hlinkMouseOver"]);
    ["u", "strike"].into_iter().for_each(|name| place.unset(name));
    if part.is_new {
        place.set("sz", 100);
    }
}

fn set_font(place: &mut Element, style: &Style, part: &Part, look: &Look) {
    let old = style.latin.as_deref();
    let other = match part.chinese {
        Some(name) => Some(Other { name: name.to_owned(), widths: None, is_bold: false }),
        None => old.and_then(look.other_font),
    };
    let mut spacing = part.space.unwrap_or(style.spacing);
    let widths = other.as_ref().and_then(|other| other.widths.as_deref());
    if let Some(space) = look.space.filter(|_| !part.text.is_empty()) {
        spacing = space * style.size;
    } else if !part.text.is_empty() && part.chinese.is_none() && (widths.is_some() || !look.kerning) {
        spacing += space_for(&part.text, style, look, widths);
    }
    if let Some(other) = other {
        if other.is_bold {
            place.set("b", 1);
        } else if style.bold && other.name.ends_with(" Black") {
            // Bold would be less than black.
            place.set("b", 0);
        }
        for name in ["a:latin", "a:ea", "a:sym"] {
            let is_same = place.child(name).is_some_and(|e| e.attr("typeface") == old);
            if name == "a:latin" || is_same || part.chinese.is_some() && name == "a:ea" {
                place.put(Element::new(name).with("typeface", &other.name), &RUN_ORDER);
            }
        }
    }
    // The file has hundredths of a point.
    if (spacing - style.spacing).abs() > 0.005 {
        place.set("spc", (spacing * 100.0).round() as i64);
    }
}

/// An empty line of a fixed height. Nothing in it can be seen, so any size of letters will do.
fn is_free(paragraph: &Paragraph) -> bool {
    paragraph.text().is_empty() && matches!(paragraph.line, Gap::Points(_))
}

/// The size of the letters of each paragraph. Empty lines get the one of the text above them.
fn sizes(words: &Words) -> Vec<f64> {
    let first = words.paragraphs.iter().find(|p| !is_free(p)).map(largest);
    let mut above = first;
    let size = |paragraph: &Paragraph| {
        if !is_free(paragraph) {
            above = Some(largest(paragraph));
        }
        above.unwrap_or_else(|| largest(paragraph))
    };
    words.paragraphs.iter().map(size).collect()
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

/// How much wider a box can be if its lines still end where they do. In a box that is just as wide
/// as here, a full line could break earlier in Google Slides. The second value is as above.
pub fn spare_width(shape: &Shape, words: &Words, layout: &TextLayout) -> Option<(f64, f64)> {
    let align = words.paragraphs.first()?.align;
    let is_other = |p: &Paragraph| p.align != align || p.align == Align::Justify || p.is_rtl;
    let is_full = (0..words.paragraphs.len()).any(|index| layout.ends(index).iter().any(|(_, free)| *free < 3.0));
    if !words.wraps || !is_full || words.paragraphs.iter().any(is_other) {
        return None;
    }
    let breaks = layout.breaks();
    let is_same = |more: &f64| {
        let [left, top, right, bottom] = shape.text_area;
        render::lay_out(words, [left, top, right + more, bottom]).breaks() == breaks
    };
    let more = [16.0, 8.0, 4.0, 2.0, 1.0, 0.5].into_iter().find(is_same)?;
    Some((more / 2.0, match align {
        Align::Center => 0.0,
        Align::Right => -1.0,
        _ => 1.0,
    }))
}

/// Changes the space around the lines so that they are in Google Slides where they are here. Returns
/// how much wider the box is then.
fn move_lines(e: &mut Element, shape: &Shape, words: &Words) -> f64 {
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, spacing } if size < 1.0 || spacing < 1.0);
    if words.direction != Direction::Across || words.columns > 1 || is_shrunk {
        return 0.0;
    }
    let layout = render::lay_out(words, shape.text_area);
    let mut all: Vec<Lines> = Vec::new();
    for (index, (paragraph, size)) in words.paragraphs.iter().zip(sizes(words)).enumerate() {
        let own: Vec<(f64, f64)> = layout.baselines(index).collect();
        let (Some(&(first, height)), Some(&(last, _))) = (own.first(), own.last()) else { return 0.0 };
        let step = match paragraph.line {
            Gap::Share(_) if own.len() > 1 => (last - first) / (own.len() - 1) as f64,
            _ => height,
        };
        let share = step / line_height(size);
        let baseline = GOOGLE_BASELINE as f64 * size * share.min(1.0);
        all.push(Lines { first, last, step, share, baseline });
    }
    // Empty lines are right below what is above them. Those at the top go by the text that follows.
    let free: Vec<bool> = words.paragraphs.iter().map(is_free).collect();
    let start = free.iter().take_while(|free| **free).count();
    for index in (start + 1..all.len()).filter(|index| free[*index]) {
        let above = &all[index - 1];
        let first = above.last - above.baseline + above.step + all[index].baseline;
        (all[index].first, all[index].last) = (first, first);
    }
    for index in (0..start.min(all.len() - 1)).rev() {
        let below = &all[index + 1];
        let first = below.first - below.baseline - all[index].step + all[index].baseline;
        (all[index].first, all[index].last) = (first, first);
    }
    let (Some(first), Some(last)) = (all.first(), all.last()) else { return 0.0 };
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
    let Some(body) = edit::text_body_mut(e, None) else { return 0.0 };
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
        return 0.0;
    }
    let more = missing_width(shape, words, &layout).or_else(|| spare_width(shape, words, &layout));
    let (more, side) = more.unwrap_or_default();
    if down.abs() > 0.05 || more > 0.0 {
        let right = more / 2.0 * side;
        let (sin, cos) = old.turn.to_radians().sin_cos();
        let (x, y) = (old.x - more / 2.0 + cos * right - sin * down, old.y + sin * right + cos * down);
        let frame = Frame { x, y, w: old.w + more, ..old };
        if let Some(properties) = e.elements_mut().find(|p| p.local() == "spPr") {
            edit::write_frame(properties.need("a:xfrm", &edit::SHAPE_ORDER), &frame);
        }
    }
    more
}
