//! Google Slides reads files in its own way. This writes them so that they look the same there.
//!
//! It loses some things that it has written itself: the space above the first paragraph, the whole
//! pixels of its lines, and the color of links. So its own files say these things in another way.
//!
//! In files from QuickSlides and Canva, text can have fonts that Google Slides does not know, and
//! lines of a fixed height, which it makes too high. Such shapes get a second version. PowerPoint
//! takes the first one, and Google Slides the one for programs that do not know everything.

use crate::canva;
use crate::canva_table::{as_box, clear_cell, special_cells};
use crate::colors::Color;
use crate::deck::Deck;
use crate::drawn::{self, Part as PathPart};
use crate::edit::{self, Target};
use crate::images;
use crate::media::{self, Media};
use crate::render::{self, TableGrid};
use crate::scene::{Body, Frame, Scene, Shape, Unit};
use crate::shapes::EMU;
use crate::style::{Fill, Line, Tip};
use crate::text::{
    CANVA_FONT, GOOGLE_BASELINE, SANS_WIDTHS, SERIF_WIDTHS, TextLayout, bullet_style, english_name, google_line, google_space,
    has_font, has_letter, is_chinese, is_traditional, line_height, shrunk, spare_font, width, width_in,
};
use crate::typing::{PARAGRAPH_ORDER, RUN_ORDER, solid_fill};
use crate::words::{Align, Anchor, Bullet, Direction, Fit, Gap, Maker, Paragraph, Piece, Style, Words, piece_text};
use crate::xml::{Element, Node};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;
use tiny_skia::Path;

/// Makes a presentation ready to be written.
pub fn prepare(deck: &mut Deck) {
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        add_covers(deck, slide, &scene);
        embed_videos(deck, slide);
        if scene.maker == Maker::Google {
            keep_places(deck, slide, &scene);
        } else {
            add_versions(deck, slide, &scene);
            add_video_links(deck, slide, &scene);
            add_tips(deck, slide, &scene.shapes);
        }
        if scene.maker != Maker::PowerPoint {
            keep_link_color(deck, slide, &scene);
        }
    }
}

/// Goes back to the first version of all shapes that have been given a second one.
pub fn take_back(deck: &mut Deck) {
    fn is_second(e: &Element) -> bool {
        let versions = [first_version(e), e.child("mc:Fallback").and_then(|f| f.elements().next())];
        let [Some(first), Some(second)] = versions else { return false };
        if drawn::is_special(first) && !drawn::is_special(second) && first.name == second.name {
            return true;
        }
        if first.local() == "graphicFrame" && second.local() == "grpSp" {
            return true;
        }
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
        tree.elements().any(|e| is_second(e) || e.elements().any(is_older) || e.local() == "grpSp" && has_any(e))
    }
    fn replace(tree: &mut Element) {
        for node in &mut tree.children {
            let Node::Element(e) = node else { continue };
            let older = e.elements().find(|e| is_older(e)).cloned();
            if is_second(e) {
                *e = first_version(e).cloned().unwrap_or_default();
            } else if let Some(older) = older {
                e.children.retain(|node| !matches!(node, Node::Element(e) if is_older(e)));
                e.child_mut("mc:Fallback").into_iter().for_each(|last| last.children.clone_from(&older.children));
            } else if e.local() == "grpSp" {
                replace(e);
            }
        }
    }
    for slide in 0..deck.len() {
        let path = ["p:cSld", "p:spTree"];
        if deck.root(slide).at(&path).is_some_and(has_any) {
            let part = deck.part(slide).to_owned();
            deck.package.trim(&part, |root| root.at_mut(&path).into_iter().for_each(replace));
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
    let tip = |(tip, width): &(Path, Option<f32>)| (tip.clone(), if width.is_some() { PathPart::Line } else { PathPart::Area });
    let parts: Vec<(Path, PathPart)> = std::iter::once((own, PathPart::Line)).chain(tips.iter().map(tip)).collect();
    let bounds = drawn::bounds(parts.iter().map(|(path, _)| path))?;
    let parts: Vec<(&Path, PathPart)> = parts.iter().map(|(path, part)| (path, *part)).collect();
    let mut place = Element::new("a:xfrm");
    edit::write_frame(&mut place, &shape.unit.write(drawn::part_of(shape.frame, bounds)));
    let mut look = Element::new("p:spPr").add(place).add(drawn::outline(&parts, bounds));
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
    let largest = |is_seen: fn(&str) -> bool| {
        let pieces = paragraph.pieces.iter().filter(|piece| is_seen(&piece.text));
        Some(pieces.map(|piece| piece.style.size).fold(0.0, f64::max)).filter(|size| *size > 0.0)
    };
    // Line breaks only count if there are no letters.
    let size = largest(|text| !text.trim_matches('\n').is_empty()).or_else(|| largest(|text| !text.is_empty()));
    size.unwrap_or(paragraph.end.size)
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

/// Bent text would be stretched to the size of its shape, so it becomes straight. The insets of turned
/// text turn with it there.
fn straighten(body: &mut Element, words: &Words) {
    body.child_mut("a:bodyPr").into_iter().for_each(|frame| frame.remove("a:prstTxWarp"));
    if words.direction != Direction::Across {
        for (name, inset) in ["lIns", "tIns", "rIns", "bIns"].into_iter().zip(words.insets_along()) {
            set_inset(body, name, inset);
        }
    }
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
const SIMILAR: [(&str, &str, Option<&str>); 11] = [
    // The same font under its new name.
    ("Source Sans Pro", "Source Sans 3", None),
    // It has only one weight there.
    ("Calibri Light", "Calibri Light", Some("Calibri")),
    // Chinese names of fonts that not every computer has.
    ("\u{9ED1}\u{4F53}", "SimHei", None),
    ("\u{6977}\u{4F53}", "KaiTi", None),
    ("\u{4EFF}\u{5B8B}", "FangSong", None),
    ("Segoe UI", "Noto Sans", Some(SANS_WIDTHS)),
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
pub fn is_known(name: &str) -> bool {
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
    let english = english_name(name).filter(|english| !english.eq_ignore_ascii_case(name));
    if let Some(english) = english {
        let known = || Other { name: english.clone(), widths: None, is_bold: false };
        return Some(other_font(&english).unwrap_or_else(known));
    }
    let family = family_of(name);
    let weight = name[family.len()..].replace("Semibold", "SemiBold");
    let similar = |name: &str| SIMILAR.iter().find(|(own, ..)| own.eq_ignore_ascii_case(name));
    let similar = similar(name).map(|found| (found, "")).or_else(|| Some((similar(family)?, weight.as_str())));
    if let Some(((_, similar, widths), weight)) = similar {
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

/// The font for a letter that the font of the text does not have. Google Slides does not look at the
/// one that a file names for Chinese, but it has the usual ones.
fn spare_font_there(maker: Maker, style: &Style, letter: char, text: &str) -> Option<String> {
    if maker == Maker::Canva {
        let font = style.latin.as_deref().unwrap_or_default();
        return (!has_letter(font, letter) && has_letter(CANVA_FONT, letter)).then(|| CANVA_FONT.to_owned());
    }
    let spare = spare_font(style, letter)?;
    let name = english_name(&spare).unwrap_or(spare);
    if is_known(&name) {
        return Some(name);
    }
    is_chinese(letter).then(|| similar_chinese(&name, text)).flatten().map(str::to_owned)
}

fn similar_chinese(font: &str, text: &str) -> Option<&'static str> {
    let (start, usual, simple) = CHINESE.iter().find(|(start, ..)| font.starts_with(start))?;
    if start.is_empty() && text.contains(|letter| matches!(letter, '\u{3041}'..='\u{30FA}')) {
        return Some("Noto Sans JP");
    }
    Some(if is_traditional(text) { *usual } else { *simple })
}

/// By how much the letters of a text have to move apart to be as wide together in Google Slides, which
/// has kerning and maybe another font.
fn space_for(text: &str, style: &Style, look: &Look, font: Option<&str>) -> f64 {
    let there = width(text, &with_font(style, font), true);
    (width_in(look.maker, text, style, look.kerning) - there) / text.chars().count().max(1) as f64
}

/// Writes the sizes that shrunk text has in PowerPoint, as others shrink it in their own way. Returns
/// the text as it is then, if it was shrunk.
pub fn unshrink(node: &mut Element, cell: Option<(usize, usize)>, words: &Words) -> Option<Words> {
    let words = shrunk(words)?;
    let body = edit::text_body_mut(node, cell)?;
    let frame = body.need("a:bodyPr", &["a:bodyPr", "a:lstStyle", "a:p"]);
    frame.remove_any(&["a:normAutofit", "a:spAutoFit", "a:noAutofit"]);
    frame.put(Element::new("a:noAutofit"), &["a:prstTxWarp", "a:noAutofit", "a:scene3d", "a:sp3d", "a:flatTx", "a:extLst"]);
    let write = |place: &mut Element, style: &Style| {
        place.set("sz", (style.size * 100.0).round() as i64);
        if style.spacing != 0.0 {
            place.set("spc", (style.spacing * 100.0).round() as i64);
        }
    };
    for (e, paragraph) in body.elements_mut().filter(|e| e.name == "a:p").zip(&words.paragraphs) {
        if let Gap::Share(_) = paragraph.line {
            set_gap(e, "a:lnSpc", paragraph.line);
        }
        if let (Gap::Points(points), Bullet::Sign(_) | Bullet::Number(..)) = (paragraph.bullet_size, &paragraph.bullet) {
            let size = Element::new("a:buSzPts").with("val", (points * 100.0).round() as i64);
            let style = e.need("a:pPr", &["a:pPr", "a:r"]);
            style.remove_any(&["a:buSzTx", "a:buSzPct"]);
            style.put(size, &PARAGRAPH_ORDER);
        }
        let mut pieces = paragraph.pieces.iter();
        for run in e.elements_mut() {
            if piece_text(run, 1).is_some()
                && let Some(piece) = pieces.next()
            {
                write(run.need("a:rPr", &TEXT_ORDER), &piece.style);
            }
        }
        let order = ["a:pPr", "a:br", "a:r", "a:fld", "a:endParaRPr"];
        write(e.need("a:endParaRPr", &order), &paragraph.end);
    }
    Some(words)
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
    // Nobody knows here where lines end in a font that only Google Slides has.
    let is_guess = |piece: &Piece| {
        let font = piece.style.latin.as_deref().filter(|_| !piece.text.trim().is_empty());
        font.is_some_and(|font| !has_font(font) && other_font(font).is_none())
    };
    let is_guess = paragraph.pieces.iter().any(is_guess);
    if words.direction != Direction::Across || paragraph.is_rtl || is_shrunk || is_guess {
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
        let space = has_next.then(|| end_space(paragraph, &text, at, free, (words.maker, layout.kerning))).flatten();
        ends.push(End { at, less, space, is_kept: false });
        start = at;
    }
    ends
}

/// The same for lines that end at these places, without anything but a line break that keeps them so.
pub fn plain_ends(ends: &[(usize, f64)], is_kept: bool) -> Vec<End> {
    ends.iter().map(|(at, _)| End { at: *at, less: 0.0, space: None, is_kept }).collect()
}

fn end_space(paragraph: &Paragraph, text: &str, at: usize, free: f64, (maker, kerning): (Maker, bool)) -> Option<f64> {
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
    let needed = width_in(maker, next, style, kerning) * 0.97 - 1.0 + if last == ' ' { style.size * 0.25 } else { 0.0 };
    if can_break { needed < free } else { !is_inside }.then(|| free.max(0.0))
}

/// Gives shapes with a fill or a line that only PowerPoint knows a second version. Those with a text
/// come later, and get what is returned here as a start.
fn simple_looks(deck: &mut Deck, slide: usize, shapes: &[Shape], looks: &mut HashMap<u32, Element>) {
    for shape in shapes.iter().filter(|shape| !shape.is_fixed && !shape.is_substitute) {
        simple_looks(deck, slide, shape.children(), looks);
        let Some(node) = edit::shape_mut(deck.root_mut(slide), shape.id).cloned() else { continue };
        let part = deck.part(slide).to_owned();
        if let Some(new) = drawn::without_special(deck, &part, &node, shape) {
            looks.insert(shape.id, new);
        }
    }
}

/// The name of the version that PowerPoint made for older programs. Another one takes its place.
const OLDER: &str = "older";

fn is_older(e: &Element) -> bool {
    e.name == "mc:Choice" && e.attr("Requires") == Some(OLDER)
}

/// Tables with formulas have two versions already, and Google Slides takes the one for older programs.
/// It has pictures in its cells, which are not shown there.
fn replace_older(deck: &mut Deck, slide: usize, shapes: &[Shape]) {
    for shape in shapes.iter().filter(|shape| shape.is_substitute && !shape.is_fixed) {
        let Body::Table(table) = &shape.body else { continue };
        let (pictures, places) = special_cells(shape, table);
        if pictures.is_empty() && places.is_empty() {
            continue;
        }
        let place = edit::place_mut(deck.root_mut(slide), shape.id).and_then(|place| place.child("mc:Fallback"));
        let Some(older) = place.and_then(|older| older.elements().next()).cloned() else { continue };
        let shape = Shape { is_substitute: false, ..shape.clone() };
        let mut second = older.clone();
        fit(&mut second, &shape, &texts(std::slice::from_ref(&shape)));
        let second = with_special_cells(deck, slide, second, &older, &shape);
        let Some(place) = edit::place_mut(deck.root_mut(slide), shape.id) else { continue };
        let is_last = |node: &Node| matches!(node, Node::Element(e) if e.name == "mc:Fallback");
        let Some(last) = place.children.iter().position(is_last) else { continue };
        let choice = Element::new("mc:Choice").with("xmlns:older", "urn:quickslides:older").with("Requires", OLDER);
        place.children[last] = Node::Element(Element::new("mc:Fallback").add(second));
        place.children.insert(last, Node::Element(choice.add(older)));
    }
}

/// Puts what Google Slides does not show in the cells of a table into shapes that lie on it.
fn with_special_cells(deck: &mut Deck, slide: usize, mut second: Element, own: &Element, shape: &Shape) -> Element {
    let Body::Table(table) = &shape.body else { return second };
    let (pictures, places) = special_cells(shape, table);
    if pictures.is_empty() && places.is_empty() {
        return second;
    }
    let mut boxes = Vec::new();
    for place in &places {
        let mut own = own.clone();
        let node = edit::cell_mut(&mut own, Some((place.row, place.column))).and_then(|cell| as_box(cell, place));
        boxes.extend(node.map(|mut node| {
            fit(&mut node, &place.shape, &[(Target { shape: shape.id, cell: None }, place.words)]);
            node
        }));
    }
    for (row, cells) in table.rows.iter().enumerate() {
        for (column, cell) in cells.cells.iter().enumerate() {
            let is_special = places.iter().any(|place| (place.row, place.column) == (row, column));
            if is_special || matches!(cell.fill, Fill::Picture(_)) {
                edit::cell_mut(&mut second, Some((row, column))).into_iter().for_each(clear_cell);
            }
        }
    }
    let part = deck.part(slide).to_owned();
    let pictures = pictures.iter().filter_map(|cell| drawn::as_picture(deck, &part, cell));
    let seen = std::iter::once(second).chain(pictures).collect();
    canva::bundle(shape, seen, boxes).unwrap_or_default()
}

fn add_versions(deck: &mut Deck, slide: usize, scene: &Scene) {
    let places = texts(&scene.shapes);
    let mut looks = HashMap::new();
    simple_looks(deck, slide, &scene.shapes, &mut looks);
    let mut ids: Vec<u32> = places.iter().map(|(target, _)| target.shape).collect();
    ids.dedup();
    for id in ids {
        let Some(shape) = scene.shape(id) else { continue };
        let Some(node) = edit::shape_mut(deck.root_mut(slide), id).cloned() else { continue };
        let mut second = looks.remove(&id).unwrap_or_else(|| node.clone());
        let words: Vec<(Target, &Words)> = places.iter().filter(|(target, _)| target.shape == id).copied().collect();
        fit(&mut second, shape, &words);
        let second = with_special_cells(deck, slide, second, &node, shape);
        edit::shape_mut(deck.root_mut(slide), id).into_iter().for_each(|node| put_versions(node, second.clone()));
    }
    for (id, second) in looks {
        if let Some(node) = edit::shape_mut(deck.root_mut(slide), id) {
            put_versions(node, second);
        }
    }
    replace_older(deck, slide, &scene.shapes);
}

/// Writes texts of a shape so that Google Slides has them in the same place.
fn fit(second: &mut Element, shape: &Shape, places: &[(Target, &Words)]) {
    let grid = keep_rows(second, shape);
    for (target, words) in places {
        let shrunk = unshrink(second, target.cell, words);
        let words = shrunk.as_ref().unwrap_or(words);
        let area = match (&grid, &shape.body, target.cell) {
            (Some(grid), Body::Table(table), Some((row, column))) => {
                let cell = grid.area(column, row, table.rows[row].cells[column].span);
                [0.0, 0.0, cell.w as f64, cell.h as f64]
            }
            _ => shape.text_area,
        };
        let layout = render::lay_out(words, area);
        let more = match move_lines(second, target.cell, words, &layout, area[3] - area[1]) {
            Some(down) if target.cell.is_none() => move_box(second, shape, words, &layout, down),
            _ => 0.0,
        };
        move_bullets(second, target.cell, words, &layout);
        let Some(body) = edit::text_body_mut(second, target.cell) else { continue };
        if target.cell.is_none() {
            straighten(body, words);
        }
        let paragraphs = words.paragraphs.iter().zip(sizes(words)).enumerate();
        for (e, (index, (paragraph, size))) in body.elements_mut().filter(|e| e.name == "a:p").zip(paragraphs) {
            let look = Look {
                other_font,
                spare_font: spare_font_there,
                space: None,
                maker: words.maker,
                kerning: layout.kerning
                    && paragraph.pieces.iter().all(|piece| piece.style.kerning || piece.text.trim().is_empty()),
                spaces: layout.spaces(index),
                ends: line_ends(words, &layout, index, more),
                is_in_table: target.cell.is_some(),
            };
            use_known_fonts(e, paragraph, &look);
            if is_free(paragraph) {
                let order = ["a:pPr", "a:br", "a:r", "a:fld", "a:endParaRPr"];
                e.need("a:endParaRPr", &order).set("sz", (size * 100.0).round() as i64);
            }
        }
    }
}

/// Writes how high the rows of a table are, which can follow from their text.
fn keep_rows(e: &mut Element, shape: &Shape) -> Option<TableGrid> {
    let Body::Table(table) = &shape.body else { return None };
    let grid = TableGrid::new(table, shape.frame.w);
    let rows = e.at_mut(&["a:graphic", "a:graphicData", "a:tbl"])?.elements_mut().filter(|e| e.name == "a:tr");
    for (row, place) in rows.zip(grid.rows.windows(2)) {
        row.set("h", (f64::from(place[1] - place[0]) * EMU).round() as i64);
    }
    Some(grid)
}

/// What a paragraph looks like here, apart from its styles, and what another program does with it.
pub struct Look<'a> {
    pub other_font: fn(&str) -> Option<Other>,
    pub spare_font: fn(Maker, &Style, char, &str) -> Option<String>,
    /// The space between all letters, as a share of their size. Without it each part gets its own.
    pub space: Option<f64>,
    /// Where the text comes from.
    pub maker: Maker,
    pub kerning: bool,
    /// See [`TextLayout::spaces`].
    pub spaces: &'a [(Range<usize>, f32)],
    pub ends: Vec<End>,
    /// Whether the text is in a table, where Google Slides does not look for the font of the design.
    pub is_in_table: bool,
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
    chinese: Option<String>,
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
    // The size of the letters before a line break. A larger one would make their line higher.
    let mut size = f64::INFINITY;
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
            size = piece.style.size;
            continue;
        }
        if matches!(run.local(), "r" | "fld" | "br") {
            let part = Part::new(piece.text.clone());
            let place = run.need("a:rPr", &TEXT_ORDER);
            set_font(place, &piece.style, &part, look);
            if piece.text == "\n" && piece.style.size > size {
                place.set("sz", (size * 100.0).round() as i64);
            }
        }
        size = if piece.text.ends_with('\n') { f64::INFINITY } else { piece.style.size };
        nodes.push(node);
    }
    e.children = nodes;
}

/// Takes a piece of text from Canva apart. Google Slides has the same font for Chinese, but uses it
/// only where the text says so. It also does not know that Canva draws some letters closer together
/// or further apart, and that the space after the last letter of a line does not count there.
fn parts(paragraph: &Paragraph, text: &str, range: Range<usize>, style: &Style, look: &Look) -> Vec<Part> {
    let font = style.latin.as_deref().unwrap_or_default();
    let font = english_name(font).unwrap_or_else(|| font.to_owned());
    // Canva shows a whole line in one font, and finds the Chinese letters itself.
    let similar = (look.other_font)(&font).filter(|_| look.space.is_none()).and_then(|_| similar_chinese(&font, text));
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
            _ => (look.spare_font)(look.maker, style, letter, text)
                .or_else(|| similar.filter(|_| is_chinese(letter)).map(str::to_owned)),
        };
        let part = Part { line, is_end, chinese, space, ..Part::new(letter.to_string()) };
        match parts.last_mut() {
            Some(last)
                if last.chinese == part.chinese
                    && last.space == part.space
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
    let other = match &part.chinese {
        Some(name) => Some(Other { name: name.clone(), widths: None, is_bold: false }),
        None => old.and_then(look.other_font),
    };
    let mut spacing = part.space.unwrap_or(style.spacing);
    let widths = other.as_ref().and_then(|other| other.widths.as_deref());
    if let Some(space) = look.space.filter(|_| !part.text.is_empty()) {
        spacing = space * style.size;
    } else if !part.text.is_empty() && part.chinese.is_none() && (widths.is_some() || !look.kerning) {
        spacing += space_for(&part.text, style, look, widths);
    }
    // Links get a line below them if the file does not say something else.
    if style.link.is_some() && !style.underline {
        place.set("u", "none");
        place.put(Element::new("a:uFill").add(Element::new("a:noFill")), &RUN_ORDER);
    }
    if let (true, Some(font)) = (look.is_in_table, old) {
        let name = Element::new("a:latin").with("typeface", font);
        if place.child("a:latin").is_none() {
            place.put(name, &RUN_ORDER);
        }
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
    // Letters that are hollow or have several colors get one color. Links in files from PowerPoint
    // have the color of the design, whatever they say themselves.
    let is_link = style.link.is_some() && look.maker == Maker::PowerPoint;
    if is_link || style.hollow.is_some() || place.child("a:gradFill").is_some() {
        place.remove_any(&["a:ln", "a:noFill", "a:gradFill"]);
        place.put(solid_fill(style.color), &RUN_ORDER);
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
    /// Which share of their usual height the lines have in Google Slides.
    share: f64,
    /// How far the first line begins above its baseline there.
    above: f64,
    /// How far the last line reaches below its baseline there, and how far without extra space.
    below: f64,
    least: f64,
    /// The size of the letters in the last line.
    size: f64,
}

impl Lines {
    /// Takes the baselines of the first and the last line, the height of a line, and the size of the
    /// letters in each of them.
    fn new(first: f64, last: f64, height: f64, sizes: &[f64]) -> Lines {
        let [start, end] = [sizes.first(), sizes.last()].map(|size| size.copied().unwrap_or(1.0));
        let usual: f64 = sizes.iter().skip(1).zip(sizes).map(|(_, size)| line_height(*size)).sum();
        let baseline = GOOGLE_BASELINE as f64;
        let more = baseline * (end - start);
        let share = match (last - first) / (usual + more).max(1.0) {
            _ if sizes.len() < 2 => height / line_height(start),
            share if share > 1.0 => (last - first - more) / usual,
            share => share,
        };
        let down = baseline * end * share.min(1.0);
        Lines {
            first,
            last,
            share,
            above: baseline * start * share.min(1.0),
            below: line_height(end) * share - down,
            least: line_height(end) * share.min(1.0) - down,
            size: end,
        }
    }

    fn move_to(&mut self, first: f64) {
        (self.first, self.last) = (first, self.last + first - self.first);
    }

    /// Lets a single line end a bit earlier, so that there is room for what follows. Only its share
    /// can do that, and the room above it makes up for the rest.
    fn shorten(&mut self, less: f64) {
        let (size, baseline) = (self.size, GOOGLE_BASELINE as f64);
        let usual = line_height(size) - baseline * size;
        let below = self.below - less;
        let share = if below > usual { (below + baseline * size) / line_height(size) } else { below / usual };
        if self.first == self.last && share > 0.5 {
            *self = Lines::new(self.first, self.last, line_height(size) * share, &[size]);
        }
    }
}

/// How much more room than here a line can need. In the PDF files that Google Slides makes, letters
/// take about 5% more than on its page.
const SPARE: f64 = 1.08;

/// By how much a box is too narrow to be sure that no line breaks in Google Slides, if none does
/// here. The second value is the side to which it can grow, or 0 for both.
fn missing_width(shape: &Shape, words: &Words, layout: &TextLayout) -> Option<(f64, f64)> {
    let breaks = |paragraph: &Paragraph| paragraph.text().matches('\n').count();
    let mut paragraphs = words.paragraphs.iter().enumerate();
    // Google Slides also breaks lines in boxes that say that they must not break.
    if !paragraphs.all(|(i, p)| layout.baselines(i).count() == breaks(p) + 1 && !p.is_rtl) {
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
/// how far the text has to move down on top of that, or nothing if its lines stay as they are.
fn move_lines(
    e: &mut Element,
    cell: Option<(usize, usize)>,
    words: &Words,
    layout: &TextLayout,
    room: f64,
) -> Option<f64> {
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, spacing } if size < 1.0 || spacing < 1.0);
    if words.direction != Direction::Across || words.columns > 1 || is_shrunk {
        return None;
    }
    let mut all: Vec<Lines> = Vec::new();
    for (index, (paragraph, size)) in words.paragraphs.iter().zip(sizes(words)).enumerate() {
        let own: Vec<(f64, f64)> = layout.baselines(index).collect();
        let (Some(&(first, height)), Some(&(last, _))) = (own.first(), own.last()) else { return None };
        let is_free = is_free(paragraph);
        let sizes = layout.sizes(index).into_iter().map(|own| if is_free || own == 0.0 { size } else { own });
        let mut sizes: Vec<f64> = sizes.collect();
        // There a large bullet makes its line higher.
        if let (Some(size), Some(_)) = (sizes.first_mut(), layout.sign(index)) {
            *size = size.max(bullet_style(paragraph, first_style(paragraph)).size);
        }
        all.push(Lines::new(first, last, height, &sizes));
    }
    // Empty lines are right below what is above them. Those at the top go by the text that follows.
    let free: Vec<bool> = words.paragraphs.iter().map(|p| p.text().trim().is_empty()).collect();
    let start = free.iter().take_while(|free| **free).count();
    for index in (start + 1..all.len()).filter(|index| free[*index]) {
        let above = &all[index - 1];
        let first = above.last + above.below + all[index].above;
        all[index].move_to(first);
    }
    for index in (0..start.min(all.len() - 1)).rev() {
        let below = &all[index + 1];
        let last = below.first - below.above - all[index].below;
        let first = last - (all[index].last - all[index].first);
        all[index].move_to(first);
    }
    for index in 1..all.len() {
        let less = all[index - 1].last + all[index - 1].below + all[index].above - all[index].first;
        if less > 0.05 {
            all[index - 1].shorten(less);
        }
    }
    let (first, last) = (all.first()?, all.last()?);
    let top = first.first - first.above;
    // The gaps above the paragraphs, which go by where the one above ends there.
    let mut end = top;
    let mut gaps = Vec::new();
    for lines in &all {
        gaps.push((lines.first - lines.above - end).max(0.0));
        end += gaps.last().unwrap_or(&0.0) + lines.above + lines.last - lines.first + lines.below;
    }
    // A higher last line has no space below it.
    let bottom = room - (end - last.below + last.least);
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
    if let Some(place) = edit::cell_mut(e, cell) {
        let edges = place.need("a:tcPr", &["a:txBody", "a:tcPr", "a:extLst"]);
        edges.set("marT", (insets[0] * EMU).round() as i64);
        edges.set("marB", (insets[1] * EMU).round() as i64);
    }
    let body = edit::text_body_mut(e, cell)?;
    if cell.is_none() {
        set_inset(body, "tIns", insets[0]);
        set_inset(body, "bIns", insets[1]);
    }
    for (paragraph, (lines, gap)) in body.elements_mut().filter(|e| e.name == "a:p").zip(all.iter().zip(gaps)) {
        set_gap(paragraph, "a:lnSpc", Gap::Share(lines.share));
        set_gap(paragraph, "a:spcBef", Gap::Points(gap));
        set_gap(paragraph, "a:spcAft", Gap::Points(0.0));
    }
    Some(down)
}

/// How wide the signs are that Google Slides has instead of those of Wingdings, for letters that are 1
/// high.
const SIGNS: [(char, f64); 9] = [
    ('\u{A7}', 0.354), ('\u{D8}', 0.861), ('\u{FC}', 0.8), ('q', 0.884), ('v', 0.888), ('l', 0.604),
    ('n', 0.604), ('u', 0.836), ('\u{E0}', 0.957),
];

/// Puts bullets where they are here. Google Slides lets each one end half of its size behind the
/// place where the file says that it begins.
fn move_bullets(e: &mut Element, cell: Option<(usize, usize)>, words: &Words, layout: &TextLayout) {
    const PIXEL: f64 = 0.75;
    let own_sign = |(index, p): (usize, &Paragraph)| Some(sign_of(&p.bullet, layout.sign(index)?.text)?.to_string());
    let signs: Vec<Option<String>> = words.paragraphs.iter().enumerate().map(own_sign).collect();
    let place = |(index, p): (usize, &Paragraph)| {
        let own = layout.sign(index)?;
        let sign = signs[index].as_deref().unwrap_or(own.text);
        if p.is_rtl || !matches!(p.align, Align::Left | Align::Justify) {
            return None;
        }
        let style = bullet_style(p, first_style(p));
        let letter = sign.chars().next()?;
        let letter = char::from_u32(letter as u32 & 0xFF).filter(|_| matches!(letter, '\u{F000}'..='\u{F0FF}')).unwrap_or(letter);
        let is_sign = style.latin.as_deref().is_some_and(|font| font.starts_with("Wingdings"));
        let width = match SIGNS.iter().find(|(own, _)| is_sign && *own == letter) {
            Some((_, share)) => share * style.size,
            None => {
                let other = style.latin.as_deref().and_then(other_font).and_then(|other| other.widths);
                width(sign, &with_font(&style, other.as_deref()), true)
            }
        };
        let half = (style.size / 2.0 / PIXEL).round() * PIXEL;
        // A bullet can move the first line aside, but there it would move them all.
        let left = if layout.baselines(index).count() == 1 { p.left + own.more } else { p.left };
        Some((own.x + width - half, left))
    };
    let places: Vec<Option<(f64, f64)>> = words.paragraphs.iter().enumerate().map(place).collect();
    if places.iter().all(Option::is_none) {
        return;
    }
    // Nothing can begin outside of the box, so its edge moves instead.
    let least = places.iter().flatten().map(|(start, _)| *start).fold(0.0, f64::min);
    let more = if cell.is_none() { (-least).min(words.insets[0]) } else { 0.0 };
    let Some(body) = edit::text_body_mut(e, cell) else { return };
    if more > 0.0 {
        set_inset(body, "lIns", words.insets[0] - more);
    }
    let all = words.paragraphs.iter().zip(places).zip(signs);
    for (e, ((p, place), sign)) in body.elements_mut().filter(|e| e.name == "a:p").zip(all) {
        let (start, left) = place.unwrap_or((p.left + p.indent, p.left));
        let style = e.need("a:pPr", &["a:pPr", "a:r"]);
        style.set("marL", ((left + more) * EMU).round() as i64);
        style.set("indent", ((start.max(-more) - left) * EMU).round() as i64);
        if let Some(sign) = sign {
            style.remove("a:buAutoNum");
            style.put(Element::new("a:buChar").with("char", sign), &PARAGRAPH_ORDER);
        }
    }
}

/// A sign for a number of a kind that Google Slides does not have, such as Chinese ones. It takes only
/// one letter.
fn sign_of(bullet: &Bullet, text: &str) -> Option<char> {
    let Bullet::Number(kind, _) = bullet else { return None };
    let is_known = ["arabicP", "alpha", "roman"].iter().any(|known| kind.starts_with(known));
    let mut letters = text.chars().filter(|letter| !"().".contains(*letter));
    letters.next().filter(|_| !is_known && letters.next().is_none())
}

/// Gives lines the room at the edges of a box, where the box itself has to stay as it is.
fn use_edges(e: &mut Element, shape: &Shape, words: &Words, layout: &TextLayout) -> Option<f64> {
    let (missing, side) = missing_width(shape, words, layout)?;
    let [left, _, right, _] = words.insets;
    let less = match side {
        0.0 => (missing / 2.0).min(left).min(right),
        1.0 => missing.min(right),
        _ => missing.min(left),
    };
    let body = edit::text_body_mut(e, None)?;
    if side <= 0.0 {
        set_inset(body, "lIns", left - less);
    }
    if side >= 0.0 {
        set_inset(body, "rIns", right - less);
    }
    Some(if side == 0.0 { less * 2.0 } else { less })
}

/// Moves a box down, and makes it wide enough for its lines. Returns how much wider it is then.
fn move_box(e: &mut Element, shape: &Shape, words: &Words, layout: &TextLayout, down: f64) -> f64 {
    // Nobody can see where a box without fill and line is, so it can move and grow.
    let old = shape.frame;
    let is_bare = shape.fill == Fill::None && shape.line.is_none();
    if !is_bare || shape.unit != Unit::default() || old.flip_h || old.flip_v || shape.text_turn != 0.0 {
        return use_edges(e, shape, words, layout).unwrap_or(0.0);
    }
    let more = missing_width(shape, words, layout).or_else(|| spare_width(shape, words, layout));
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
