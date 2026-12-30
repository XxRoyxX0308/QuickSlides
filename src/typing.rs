//! Changes to text: typing, deleting, and how letters and paragraphs look. This works on the
//! text as it is in the file, so everything that is not changed stays as it was.

use crate::colors::Color;
use crate::text::Spot;
use crate::words::{Align, Caps, Style, piece_text};
use crate::xml::{Element, Node};

/// What the format allows inside `a:rPr` and `a:pPr`, in this order.
pub const RUN_ORDER: [&str; 20] = [
    "a:ln", "a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill",
    "a:effectLst", "a:effectDag", "a:highlight", "a:uLnTx", "a:uLn", "a:uFillTx", "a:uFill",
    "a:latin", "a:ea", "a:cs", "a:sym", "a:hlinkClick", "a:hlinkMouseOver",
];
pub const PARAGRAPH_ORDER: [&str; 16] = [
    "a:lnSpc", "a:spcBef", "a:spcAft", "a:buClrTx", "a:buClr", "a:buSzTx", "a:buSzPct",
    "a:buSzPts", "a:buFontTx", "a:buFont", "a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip",
    "a:tabLst", "a:defRPr",
];
const FILLS: [&str; 6] =
    ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill"];

/// Something to change about letters.
#[derive(Clone, Debug, PartialEq)]
pub enum LetterChange {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    /// In points.
    Size(f64),
    Color(Color),
    /// `None` takes it away.
    Highlight(Option<Color>),
    Font(String),
    /// Everything about how other letters look.
    Look(Box<Style>),
    /// The id of an address that the slide refers to. `None` takes the link away.
    Link(Option<String>),
}

/// Something to change about whole paragraphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParagraphChange {
    Align(Align),
    List(List),
    /// One level deeper or back.
    Level(i32),
    /// As a multiple of the usual height.
    LineSpacing(f64),
    /// In points.
    SpaceBefore(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    None,
    Signs,
    Numbers,
}

/// A paragraph taken apart: its properties, its pieces, and the style for more text.
struct Parts {
    properties: Option<Element>,
    pieces: Vec<Element>,
    end: Option<Element>,
}

impl Parts {
    fn take(paragraph: &mut Element) -> Parts {
        let mut parts = Parts { properties: None, pieces: Vec::new(), end: None };
        for node in std::mem::take(&mut paragraph.children) {
            let Node::Element(e) = node else { continue };
            match e.name.as_str() {
                "a:pPr" => parts.properties = Some(e),
                "a:endParaRPr" => parts.end = Some(e),
                _ => parts.pieces.push(e),
            }
        }
        parts
    }

    fn put(mut self, paragraph: &mut Element) {
        self.join();
        let all = self.properties.into_iter().chain(self.pieces).chain(self.end);
        paragraph.children = all.map(Node::Element).collect();
    }

    /// Puts neighbors that look the same together, and drops empty ones.
    fn join(&mut self) {
        let mut joined: Vec<Element> = Vec::new();
        for piece in std::mem::take(&mut self.pieces) {
            if piece.name != "a:r" {
                joined.push(piece);
                continue;
            }
            let text = run_text(&piece);
            if text.is_empty() {
                // Its style is what an empty paragraph goes on with.
                if self.end.is_none() && let Some(style) = piece.child("a:rPr") {
                    self.end = Some(Element { name: "a:endParaRPr".to_owned(), ..style.clone() });
                }
                continue;
            }
            match joined.last_mut() {
                Some(last) if last.name == "a:r" && last.child("a:rPr") == piece.child("a:rPr") => {
                    let both = run_text(last) + &text;
                    set_run_text(last, &both);
                }
                _ => joined.push(piece),
            }
        }
        self.pieces = joined;
    }

    fn length(&self) -> usize {
        self.pieces.iter().map(length).sum()
    }

    /// Makes sure that a piece begins at this place, and returns its index. Pieces that are not
    /// plain text cannot be cut, so the place moves behind them.
    fn cut(&mut self, at: usize) -> usize {
        let mut start = 0;
        for index in 0..self.pieces.len() {
            let length = length(&self.pieces[index]);
            if at <= start {
                return index;
            }
            if at < start + length {
                if self.pieces[index].name != "a:r" {
                    return index + 1;
                }
                let text = run_text(&self.pieces[index]);
                let mut middle = at - start;
                while !text.is_char_boundary(middle) {
                    middle -= 1;
                }
                let mut rest = self.pieces[index].clone();
                set_run_text(&mut self.pieces[index], &text[..middle]);
                set_run_text(&mut rest, &text[middle..]);
                self.pieces.insert(index + 1, rest);
                return index + 1;
            }
            start += length;
        }
        self.pieces.len()
    }

    /// The style for text that is typed before the piece with this index.
    fn style(&self, index: usize) -> Option<Element> {
        let before = index.checked_sub(1).and_then(|i| self.pieces.get(i));
        let after = self.pieces.get(index);
        let mut style = [before, after].into_iter().flatten().find_map(|p| p.child("a:rPr")).cloned();
        if let Some(style) = &mut style {
            // Typing at the end of a link does not make it longer.
            let goes_on = after.and_then(|p| p.at(&["a:rPr", "a:hlinkClick"])).is_some();
            if !goes_on {
                apply(style, &LetterChange::Link(None));
            }
        }
        let end = || {
            let end = self.end.clone()?;
            Some(Element { name: "a:rPr".to_owned(), ..end })
        };
        let mut style = style.or_else(|| end().filter(|_| before.is_none() && after.is_none()))?;
        for mark in ["err", "dirty", "smtClean"] {
            style.unset(mark);
        }
        Some(style)
    }
}

fn run_text(run: &Element) -> String {
    run.child("a:t").map(Element::text).unwrap_or_default()
}

fn set_run_text(run: &mut Element, text: &str) {
    run.need("a:t", &["a:rPr", "a:t"]).set_text(text);
}

fn new_run(style: Option<Element>, text: &str) -> Element {
    let mut run = Element::new("a:r");
    run.children.extend(style.map(Node::Element));
    run.push(Element::new("a:t").with_text(text));
    run
}

fn length(piece: &Element) -> usize {
    piece_text(piece, 0).map_or(0, |text| text.len())
}

fn paragraphs(body: &mut Element) -> Vec<&mut Element> {
    body.elements_mut().filter(|e| e.name == "a:p").collect()
}

/// Call this before other changes, so that places in the text on the slide and in the file are
/// the same: slide numbers are written out, and old line breaks become new ones.
pub fn prepare(body: &mut Element, slide_number: usize) {
    if body.child("a:p").is_none() {
        body.push(Element::new("a:p"));
    }
    for paragraph in paragraphs(body) {
        let is_old = |e: &Element| {
            e.name == "a:r" && run_text(e).contains(['\u{b}', '\n']) || run_text(e).contains("_x000B_")
        };
        for field in paragraph.elements_mut().filter(|e| e.name == "a:fld") {
            if field.attr("type") == Some("slidenum") {
                field.need("a:t", &["a:rPr", "a:pPr", "a:t"]).set_text(&slide_number.to_string());
            }
        }
        if !paragraph.elements().any(is_old) {
            continue;
        }
        let mut parts = Parts::take(paragraph);
        let mut pieces = Vec::new();
        for piece in parts.pieces {
            if !is_old(&piece) {
                pieces.push(piece);
                continue;
            }
            let style = piece.child("a:rPr").cloned();
            let text = run_text(&piece).replace("_x000B_", "\n").replace('\u{b}', "\n");
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    pieces.push(line_break(style.clone()));
                }
                if !line.is_empty() {
                    pieces.push(new_run(style.clone(), line));
                }
            }
        }
        parts.pieces = pieces;
        parts.put(paragraph);
    }
}

fn line_break(style: Option<Element>) -> Element {
    let mut line_break = Element::new("a:br");
    line_break.children.extend(style.map(Node::Element));
    line_break
}

/// Types text. `\n` begins a new paragraph and `\u{b}` a new line in the same one. Returns the
/// place behind it.
pub fn insert(body: &mut Element, at: Spot, text: &str) -> Spot {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.split('\n');
    let mut paragraphs = paragraphs(body);
    let Some(paragraph) = paragraphs.get_mut(at.paragraph) else { return at };
    let mut parts = Parts::take(paragraph);
    let index = parts.cut(at.at);
    let style = parts.style(index);
    let rest = parts.pieces.split_off(index);
    let add = |parts: &mut Parts, line: &str| {
        for (index, part) in line.split('\u{b}').enumerate() {
            if index > 0 {
                parts.pieces.push(line_break(style.clone()));
            }
            if !part.is_empty() {
                parts.pieces.push(new_run(style.clone(), part));
            }
        }
    };
    add(&mut parts, lines.next().unwrap_or_default());

    let mut spot = Spot::new(at.paragraph, parts.length());
    let mut new: Vec<Element> = Vec::new();
    let end = || {
        let style = style.clone().map(|s| Element { name: "a:endParaRPr".to_owned(), ..s });
        style.or_else(|| parts.end.clone())
    };
    let (properties, end) = (parts.properties.clone(), end());
    for line in lines {
        let mut next =
            Parts { properties: properties.clone(), pieces: Vec::new(), end: end.clone() };
        add(&mut next, line);
        if parts.end.is_none() {
            parts.end = end.clone();
        }
        parts.put(match new.last_mut() {
            Some(last) => last,
            None => paragraph,
        });
        new.push(Element::new("a:p"));
        spot = Spot::new(spot.paragraph + 1, next.length());
        parts = next;
    }
    parts.pieces.extend(rest);
    parts.put(new.last_mut().unwrap_or(paragraph));

    let is_it = |node: &Node| matches!(node, Node::Element(e) if e.name == "a:p");
    let index = body.children.iter().enumerate().filter(|(_, n)| is_it(n)).nth(at.paragraph);
    if let Some((index, _)) = index {
        body.children.splice(index + 1..index + 1, new.into_iter().map(Node::Element));
    }
    spot
}

/// Deletes everything between two places, and returns the first one.
pub fn remove(body: &mut Element, from: Spot, to: Spot) -> Spot {
    if from >= to {
        return from;
    }
    let mut all = paragraphs(body);
    if to.paragraph >= all.len() {
        return from;
    }
    let mut last = Parts::take(all[to.paragraph]);
    let index = last.cut(to.at);
    let mut rest = last.pieces.split_off(index);
    if from.paragraph == to.paragraph {
        let index = last.cut(from.at);
        // A piece that cannot be cut is deleted as a whole.
        let kept: usize = last.pieces[..index].iter().map(length).sum();
        let index = if kept > from.at { index - 1 } else { index };
        let gone = last.pieces.split_off(index);
        if last.pieces.is_empty() && rest.is_empty() && last.end.is_none() {
            // An empty paragraph goes on in the same style.
            let style = gone.iter().find_map(|p| p.child("a:rPr")).cloned();
            last.end = style.map(|s| Element { name: "a:endParaRPr".to_owned(), ..s });
        }
        last.pieces.append(&mut rest);
        last.put(all[to.paragraph]);
        return from;
    }
    let mut first = Parts::take(all[from.paragraph]);
    let index = first.cut(from.at);
    first.pieces.truncate(index);
    first.pieces.append(&mut rest);
    first.put(all[from.paragraph]);
    let mut index = 0;
    body.children.retain(|node| {
        let is_paragraph = matches!(node, Node::Element(e) if e.name == "a:p");
        index += is_paragraph as usize;
        !is_paragraph || !(from.paragraph + 1..=to.paragraph).contains(&(index - 1))
    });
    from
}

/// Changes how letters look. Without a range, everything changes, also what will be typed later.
pub fn change_letters(body: &mut Element, range: Option<(Spot, Spot)>, change: &LetterChange) {
    let mut all = paragraphs(body);
    let last = all.len().saturating_sub(1);
    let (from, to) = range.unwrap_or((Spot::default(), Spot::new(last, usize::MAX)));
    for (index, paragraph) in all.iter_mut().enumerate().take(to.paragraph + 1).skip(from.paragraph) {
        let mut parts = Parts::take(paragraph);
        let end = if index == to.paragraph { to.at } else { usize::MAX };
        let start = if index == from.paragraph { from.at } else { 0 };
        let end = parts.cut(end);
        let count = parts.pieces.len();
        let start = parts.cut(start);
        // Cutting at the start can have moved the end.
        let end = end + parts.pieces.len() - count;
        let is_empty = parts.length() == 0;
        for piece in &mut parts.pieces[start.min(end)..end] {
            if matches!(piece.name.as_str(), "a:r" | "a:fld" | "a:br") {
                apply(piece.need("a:rPr", &["a:rPr", "a:pPr", "a:t"]), change);
            }
        }
        if (range.is_none() || is_empty) && !matches!(change, LetterChange::Link(_)) {
            let end = parts.end.get_or_insert_with(|| Element::new("a:endParaRPr"));
            apply(end, change);
        }
        parts.put(paragraph);
    }
}

fn apply(style: &mut Element, change: &LetterChange) {
    let flag = |on: bool| if on { "1" } else { "0" };
    match change {
        LetterChange::Bold(on) => style.set("b", flag(*on)),
        LetterChange::Italic(on) => style.set("i", flag(*on)),
        LetterChange::Underline(on) => {
            style.set("u", if *on { "sng" } else { "none" });
            show_line(style);
        }
        LetterChange::Strike(on) => style.set("strike", if *on { "sngStrike" } else { "noStrike" }),
        LetterChange::Size(size) => {
            style.set("sz", (size.clamp(1.0, 4000.0) * 100.0).round() as i64);
        }
        LetterChange::Color(color) => {
            style.remove_any(&FILLS);
            style.put(solid_fill(*color), &RUN_ORDER);
            style.child_mut("a:hlinkClick").into_iter().for_each(keep_color);
        }
        LetterChange::Highlight(color) => {
            style.remove("a:highlight");
            if let Some(color) = color {
                let mut highlight = Element::new("a:highlight");
                highlight.children = solid_fill(*color).children;
                style.put(highlight, &RUN_ORDER);
            }
        }
        LetterChange::Font(name) => {
            // The same font for Chinese letters, if it has them. Otherwise another one steps in.
            for kind in ["a:latin", "a:ea"] {
                style.put(Element::new(kind).with("typeface", name), &RUN_ORDER);
            }
        }
        LetterChange::Look(look) => {
            for change in [
                LetterChange::Bold(look.bold),
                LetterChange::Italic(look.italic),
                LetterChange::Underline(look.underline),
                LetterChange::Strike(look.strike),
                LetterChange::Size(look.size),
                LetterChange::Color(look.color),
                LetterChange::Highlight(look.highlight),
            ] {
                apply(style, &change);
            }
            for (kind, font) in [("a:latin", &look.latin), ("a:ea", &look.asian)] {
                style.remove(kind);
                if let Some(name) = font {
                    style.put(Element::new(kind).with("typeface", name), &RUN_ORDER);
                }
            }
            style.set("baseline", (look.shift * 100_000.0).round() as i64);
            style.set("spc", (look.spacing * 100.0).round() as i64);
            style.set("cap", match look.caps {
                Caps::None => "none",
                Caps::Small => "small",
                Caps::All => "all",
            });
        }
        LetterChange::Link(None) => {
            // The line below it and the color for links belong to the link.
            if style.child("a:hlinkClick").is_some() {
                style.remove("a:hlinkClick");
                style.unset("u");
                if style.at(&["a:solidFill", "a:schemeClr"]).is_some_and(|c| c.attr("val") == Some("hlink")) {
                    style.remove("a:solidFill");
                }
            }
        }
        LetterChange::Link(Some(id)) => {
            let mut link = Element::new("a:hlinkClick").with("r:id", id);
            let fill = style.elements().find(|e| FILLS.contains(&e.name.as_str()));
            let is_plain = |e: &Element| e.child("a:schemeClr").is_some_and(|c| c.attr("val") == Some("hlink"));
            match fill {
                Some(fill) if !is_plain(fill) => keep_color(&mut link),
                Some(_) => {}
                // PowerPoint gives links this color by itself, but Google Slides wants to be told.
                None => {
                    let color = Element::new("a:schemeClr").with("val", "hlink");
                    style.put(Element::new("a:solidFill").add(color), &RUN_ORDER);
                }
            }
            style.put(link, &RUN_ORDER);
            style.set("u", "sng");
            show_line(style);
        }
    }
}

/// Google Slides hides the line below a link by giving it no fill.
fn show_line(style: &mut Element) {
    if style.at(&["a:uFill", "a:noFill"]).is_some() {
        style.remove("a:uFill");
    }
}

/// Tells PowerPoint to leave a link in the color of its letters. It would show it in the color that
/// the design has for links otherwise.
pub fn keep_color(link: &mut Element) {
    if link.find("hlinkClr").is_none() {
        let color = Element::new("ahyp:hlinkClr")
            .with("xmlns:ahyp", "http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor")
            .with("val", "tx");
        let more = Element::new("a:ext").with("uri", "{A12FA001-AC4F-418D-AE19-62706E023703}").add(color);
        link.need("a:extLst", &["a:snd", "a:extLst"]).push(more);
    }
}

pub fn solid_fill(color: Color) -> Element {
    let mut inner = Element::new("a:srgbClr").with("val", color.hex());
    if color.a < 1.0 {
        inner.push(Element::new("a:alpha").with("val", (color.a * 100_000.0).round() as i64));
    }
    Element::new("a:solidFill").add(inner)
}

/// Changes the paragraphs from the first to the last one given.
pub fn change_paragraphs(body: &mut Element, from: usize, to: usize, change: ParagraphChange) {
    for paragraph in paragraphs(body).into_iter().take(to.saturating_add(1)).skip(from) {
        if paragraph.child("a:pPr").is_none() {
            paragraph.children.insert(0, Node::Element(Element::new("a:pPr")));
        }
        let Some(style) = paragraph.child_mut("a:pPr") else { continue };
        let level = style.number("lvl").unwrap_or(0.0) as i32;
        let spacing = |name: &str, kind: &str, value: f64| {
            Element::new(name).add(Element::new(kind).with("val", value.round() as i64))
        };
        match change {
            ParagraphChange::Align(align) => style.set(
                "algn",
                match align {
                    Align::Left => "l",
                    Align::Center => "ctr",
                    Align::Right => "r",
                    Align::Justify => "just",
                },
            ),
            ParagraphChange::Level(step) => {
                let new = (level + step).clamp(0, 8);
                style.set("lvl", new);
                // A distance of its own would hide the one of the new level.
                if let Some(left) = style.number("marL") {
                    let left = left + (new - level) as f64 * 457_200.0;
                    style.set("marL", left.max(0.0).round() as i64);
                }
            }
            ParagraphChange::List(list) => {
                style.remove_any(&["a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip", "a:buFont", "a:buFontTx"]);
                let left = if list == List::None { 0 } else { 342_900 };
                style.set("marL", left + level * 457_200);
                style.set("indent", -left);
                if list != List::Numbers {
                    let font = Element::new("a:buFont").with("typeface", "Arial");
                    if list == List::Signs {
                        style.put(font, &PARAGRAPH_ORDER);
                    }
                } else {
                    let font = Element::new("a:buFont").with("typeface", "+mj-lt");
                    style.put(font, &PARAGRAPH_ORDER);
                }
                let sign = match list {
                    List::None => Element::new("a:buNone"),
                    List::Signs => Element::new("a:buChar").with("char", "•"),
                    List::Numbers => Element::new("a:buAutoNum").with("type", "arabicPeriod"),
                };
                style.put(sign, &PARAGRAPH_ORDER);
            }
            ParagraphChange::LineSpacing(share) => {
                style.put(spacing("a:lnSpc", "a:spcPct", share * 100_000.0), &PARAGRAPH_ORDER);
            }
            ParagraphChange::SpaceBefore(points) => {
                style.put(spacing("a:spcBef", "a:spcPts", points * 100.0), &PARAGRAPH_ORDER);
            }
        }
    }
}

/// The plain text between two places.
pub fn copy(body: &Element, from: Spot, to: Spot) -> String {
    let mut lines = Vec::new();
    for (index, paragraph) in body.all("a:p").enumerate().take(to.paragraph + 1).skip(from.paragraph) {
        let text: String = paragraph.elements().filter_map(|e| piece_text(e, 0)).collect();
        let start = if index == from.paragraph { from.at } else { 0 };
        let end = if index == to.paragraph { to.at.min(text.len()) } else { text.len() };
        lines.push(text.get(start..end).unwrap_or_default().to_owned());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::build;

    fn body() -> Element {
        build(
            r#"<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr lvl="1"/><a:r><a:rPr b="1" err="1"/><a:t>Hello </a:t></a:r><a:r><a:rPr i="1"/><a:t>world</a:t></a:r><a:endParaRPr sz="900"/></a:p><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:txBody>"#,
        )
    }

    fn all(body: &Element) -> String {
        copy(body, Spot::default(), Spot::new(usize::MAX - 1, usize::MAX))
    }

    fn runs(body: &Element) -> Vec<(String, String)> {
        let runs = body.all("a:p").flat_map(|p| p.all("a:r"));
        let style = |r: &Element| {
            let style = r.child("a:rPr").cloned().unwrap_or_default();
            style.attrs.iter().map(|(n, v)| format!("{n}{v}")).collect::<Vec<_>>().join(" ")
        };
        runs.map(|r| (run_text(r), style(r))).collect()
    }

    #[test]
    fn typed_text_looks_like_the_text_before_it() {
        let mut b = body();
        assert_eq!(insert(&mut b, Spot::new(0, 6), "big "), Spot::new(0, 10));
        assert_eq!(all(&b), "Hello big world\nSecond");
        // Marks from the spelling check are gone, so the pieces do not fit together any more.
        assert_eq!(runs(&b)[1], ("big ".to_owned(), "b1".to_owned()));
        // At the very start there is only the text after it.
        insert(&mut b, Spot::new(1, 0), "\u{4F60}\u{597D}");
        assert_eq!(all(&b), "Hello big world\n\u{4F60}\u{597D}Second");
    }

    #[test]
    fn new_lines_become_paragraphs() {
        let mut b = body();
        let end = insert(&mut b, Spot::new(0, 5), ",\r\nmy\u{b}old\n");
        assert_eq!(end, Spot::new(2, 0));
        assert_eq!(all(&b), "Hello,\nmy\nold\n world\nSecond");
        assert_eq!(b.all("a:p").count(), 4);
        // They keep the look of the paragraph they come from.
        assert!(b.all("a:p").take(3).all(|p| p.child("a:pPr").unwrap().attr("lvl") == Some("1")));
        assert_eq!(b.all("a:p").nth(1).unwrap().all("a:br").count(), 1);
    }

    #[test]
    fn deleting_joins_paragraphs() {
        let mut b = body();
        assert_eq!(remove(&mut b, Spot::new(0, 3), Spot::new(1, 3)), Spot::new(0, 3));
        assert_eq!(all(&b), "Helond");
        let mut b = body();
        remove(&mut b, Spot::new(0, 0), Spot::new(0, 11));
        assert_eq!(all(&b), "\nSecond");
        // Typing goes on in the style that was there.
        insert(&mut b, Spot::new(0, 0), "x");
        assert_eq!(runs(&b)[0].1, "sz900");
        let mut b = body();
        remove(&mut b, Spot::new(1, 0), Spot::new(1, 6));
        remove(&mut b, Spot::new(0, 11), Spot::new(1, 0));
        assert_eq!(all(&b), "Hello world");
    }

    #[test]
    fn fields_are_deleted_as_a_whole() {
        let mut b = build(
            r#"<p:txBody><a:p><a:r><a:t>No. </a:t></a:r><a:fld type="slidenum"><a:t>9</a:t></a:fld><a:r><a:t>!</a:t></a:r></a:p></p:txBody>"#,
        );
        prepare(&mut b, 12);
        assert_eq!(all(&b), "No. 12!");
        assert_eq!(insert(&mut b, Spot::new(0, 5), "x"), Spot::new(0, 7));
        remove(&mut b, Spot::new(0, 5), Spot::new(0, 6));
        assert_eq!(all(&b), "No. x!");
    }

    #[test]
    fn letters_change_only_in_the_range() {
        let mut b = body();
        let range = Some((Spot::new(0, 3), Spot::new(0, 8)));
        change_letters(&mut b, range, &LetterChange::Size(20.0));
        let texts: Vec<_> = runs(&b).into_iter().map(|r| (r.0, r.1.contains("sz2000"))).collect();
        let expected = [("Hel", false), ("lo ", true), ("wo", true), ("rld", false), ("Second", false)];
        assert_eq!(texts, expected.map(|(t, on)| (t.to_owned(), on)));
        change_letters(&mut b, None, &LetterChange::Color(Color::rgb(255, 0, 0)));
        assert!(b.all("a:p").all(|p| p.at(&["a:endParaRPr", "a:solidFill"]).is_some()));
        let order: Vec<_> = {
            let mut e = Element::new("a:rPr");
            apply(&mut e, &LetterChange::Font("Arial".to_owned()));
            apply(&mut e, &LetterChange::Highlight(Some(Color::WHITE)));
            apply(&mut e, &LetterChange::Color(Color::BLACK));
            e.elements().map(|c| c.name.clone()).collect()
        };
        assert_eq!(order, ["a:solidFill", "a:highlight", "a:latin", "a:ea"]);
    }

    #[test]
    fn lists_and_levels() {
        let mut b = body();
        change_paragraphs(&mut b, 0, 1, ParagraphChange::List(List::Numbers));
        let first = b.child("a:p").unwrap().child("a:pPr").unwrap().clone();
        assert_eq!(first.attr("marL"), Some("800100"));
        assert!(first.child("a:buAutoNum").is_some());
        change_paragraphs(&mut b, 0, 0, ParagraphChange::Level(-1));
        change_paragraphs(&mut b, 0, 0, ParagraphChange::List(List::None));
        let first = b.child("a:p").unwrap().child("a:pPr").unwrap();
        assert_eq!((first.attr("lvl"), first.attr("marL")), (Some("0"), Some("0")));
        assert!(first.child("a:buAutoNum").is_none() && first.child("a:buNone").is_some());
    }

    #[test]
    fn old_line_breaks_become_new_ones() {
        let mut b = build("<p:txBody><a:p><a:r><a:rPr b=\"1\"/><a:t>one_x000B_two</a:t></a:r></a:p></p:txBody>");
        prepare(&mut b, 1);
        let names: Vec<_> = b.child("a:p").unwrap().elements().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a:r", "a:br", "a:r"]);
        assert_eq!(all(&b), "one\ntwo");
    }
}
