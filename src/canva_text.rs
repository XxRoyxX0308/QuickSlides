//! Text boxes for Canva. Everything here follows from how Canva sets text, see [`crate::canva`].
//!
//! A box there can have paragraphs that all begin at the same place, and then lists with its own
//! bullets. Anything else gets several boxes, and signs that Canva does not have get one, too. The
//! same goes for letters of another size: a whole line gets the size and the font that most of its
//! letters have.

use crate::canva::PIXEL;
use crate::drawn;
use crate::edit::{self, SHAPE_ORDER};
use crate::google::{self, End, Look, Other};
use crate::render;
use crate::scene::{Body, Frame, Shape, placeholder};
use crate::style::Fill;
use crate::text::{
    self,
    SANS_WIDTHS, Spot, TextLayout, bullet_style, canva_baseline, english_name, has_font, is_chinese, is_traditional,
    line_height, reach_of, width, width_in,
};
use crate::typing::{PARAGRAPH_ORDER, RUN_ORDER, solid_fill};
use crate::words::{
    Align, Anchor, Bullet, Caps, Direction, Fit, Gap, Maker, Paragraph, Piece, Style, Words, piece_text,
};
use crate::xml::{Element, Node, build};
use std::ops::Range;
use tiny_skia::{Path, PathBuilder};

/// The room between a bullet and its text, as a share of the size of the letters.
const BULLET: f64 = 0.95;
/// The space above a paragraph can be this many times as high as its letters.
pub const MOST_SPACE: f64 = 5.0;
/// A line can be this many times as high as its letters.
const MOST_HEIGHT: f64 = 2.5;
/// How far bullets can be off, in points, before they become texts of their own.
const NEAR: f64 = 4.2;

pub fn is_bare(shape: &Shape) -> bool {
    shape.fill == Fill::None && shape.line.is_none()
}

/// The boxes for the text of a shape. If the text has to stay inside, this returns the whole shape.
pub fn boxes(node: &Element, shape: &Shape, words: &Words, scale: f64) -> Result<Vec<Element>, Element> {
    let mut node = node.clone();
    let shrunk = google::unshrink(&mut node, None, words);
    let words = in_the_middle(shape, shrunk.as_ref().unwrap_or(words));
    let is_whole = shape.text_area == [0.0, 0.0, shape.frame.w, shape.frame.h] && shape.text_turn == 0.0;
    let is_flipped = shape.frame.flip_h || shape.frame.flip_v;
    let is_upright = words.direction == Direction::Across && !is_flipped;
    let is_shrunk = matches!(words.fit, Fit::Shrink { size, spacing } if size < 1.0 || spacing < 1.0);
    if words.direction == Direction::DownUpright || words.columns > 1 && !is_upright || is_shrunk {
        return Err(Sheet::new(shape, &words).styled(node, scale).0);
    }
    if is_bare(shape) && is_whole && is_upright {
        let sheet = Sheet::new(shape, &words);
        return Ok(if sheet.is_simple(scale) { vec![sheet.placed(node, scale)] } else { sheet.apart(&node, scale) });
    }
    if node.name != "p:sp" {
        return Err(Sheet::new(shape, &words).placed(node, scale));
    }
    // Text in a shape that can be seen would move, so there it becomes a box of its own.
    let (place, words) = standing(shape, &words);
    let sheet = Sheet::new(&place, &words);
    let Some(mut text) = text_only(&node, &place) else { return Err(node) };
    if placeholder(&node).is_some() {
        spell_lists(&mut text, &words);
    }
    Ok(if sheet.is_simple(scale) { vec![sheet.placed(text, scale)] } else { sheet.apart(&text, scale) })
}

/// Lines that are as a whole in the middle get edges that put them there.
fn in_the_middle(shape: &Shape, words: &Words) -> Words {
    let mut words = words.clone();
    if words.is_centered && words.direction == Direction::Across {
        let room = shape.text_area[2] - shape.text_area[0] - words.insets[0] - words.insets[2];
        let free = room - render::lay_out(&words, shape.text_area).width;
        words.is_centered = false;
        words.insets[0] += free / 2.0;
        words.insets[2] += free / 2.0;
    }
    words
}

/// The place of the text of a shape, as if it was a box of its own in which the text runs across.
fn standing(shape: &Shape, words: &Words) -> (Shape, Words) {
    let [left, top, right, bottom] = shape.text_area;
    let (w, h) = (right - left, bottom - top);
    let mut middle = tiny_skia::Point::from_xy(w as f32 / 2.0, h as f32 / 2.0);
    render::text_transform(shape).map_point(&mut middle);
    let turn = shape.frame.turn + shape.text_turn + if shape.frame.flip_v { 180.0 } else { 0.0 };
    let (w, h, turn) = match words.direction {
        Direction::Down => (h, w, turn + 90.0),
        Direction::Up => (h, w, turn + 270.0),
        _ => (w, h, turn),
    };
    let (x, y) = (f64::from(middle.x) - w / 2.0, f64::from(middle.y) - h / 2.0);
    let frame = Frame { x, y, w, h, turn: turn.rem_euclid(360.0), flip_h: false, flip_v: false };
    let place = Shape {
        frame,
        body: Body::Shape,
        fill: Fill::None,
        line: None,
        shadow: None,
        text_area: [0.0, 0.0, w, h],
        text_turn: 0.0,
        ..shape.clone()
    };
    (place, Words { direction: Direction::Across, insets: words.insets_along(), ..words.clone() })
}

/// The text of a shape in a box that nobody sees.
fn text_only(node: &Element, place: &Shape) -> Option<Element> {
    let mut text = node.clone();
    let mut look = build(
        r#"<p:spPr><a:xfrm/><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr>"#,
    );
    edit::write_frame(look.child_mut("a:xfrm")?, &place.unit.write(place.frame));
    *text.child_mut("p:spPr")? = look;
    for part in text.child_mut("p:style").into_iter().flat_map(Element::elements_mut) {
        if part.name != "a:fontRef" {
            part.set("idx", 0);
        }
    }
    let about = text.child_mut("p:nvSpPr")?;
    about.child_mut("p:cNvSpPr")?.set("txBox", 1);
    about.child_mut("p:nvPr").into_iter().for_each(|e| e.remove("p:ph"));
    let frame = edit::text_body_mut(&mut text, None)?.child_mut("a:bodyPr")?;
    ["vert", "rot", "numCol", "spcCol", "anchorCtr", "upright"].iter().for_each(|name| frame.unset(name));
    frame.remove_any(&["a:prstTxWarp", "a:scene3d", "a:sp3d", "a:flatTx"]);
    Some(text)
}

/// Writes down what a text otherwise has from its layout.
pub fn spell_lists(text: &mut Element, words: &Words) {
    let paragraphs = edit::text_body_mut(text, None).into_iter().flat_map(Element::elements_mut).filter(|e| e.name == "a:p");
    for (e, paragraph) in paragraphs.zip(&words.paragraphs) {
        spell_out(e, paragraph);
        let style = e.need("a:pPr", &["a:pPr", "a:r"]);
        if paragraph.level > 0 {
            style.set("lvl", paragraph.level);
        }
        style.remove_any(&["a:buNone", "a:buAutoNum", "a:buChar", "a:buBlip"]);
        style.put(match &paragraph.bullet {
            Bullet::None => Element::new("a:buNone"),
            Bullet::Sign(sign) => Element::new("a:buChar").with("char", sign),
            Bullet::Number(kind, first) => Element::new("a:buAutoNum").with("type", kind).with("startAt", *first),
        }, &PARAGRAPH_ORDER);
    }
}

/// The text of a box and its lines.
pub struct Sheet<'a> {
    pub shape: &'a Shape,
    pub words: &'a Words,
    pub layout: TextLayout,
    pub lines: Vec<Vec<Line>>,
    /// See [`TextLayout::ends`].
    pub ends: Vec<Vec<(usize, f64)>>,
}

/// A line here, in points from the top of the area for the text.
#[derive(Clone, Copy)]
pub struct Line {
    pub baseline: f64,
    pub height: f64,
    /// Of most of its letters.
    pub size: f64,
    pub is_empty: bool,
    /// How far the column in which it is begins behind the first one.
    pub column: f64,
}

/// Lines next to each other that begin at the same place, taken out of a text.
struct Strip {
    start: f64,
    column: f64,
    items: Vec<Item>,
}

/// Some lines of a paragraph.
struct Item {
    node: Element,
    paragraph: Paragraph,
    lines: Vec<Line>,
    /// The same for these lines.
    ends: Vec<(usize, f64)>,
}

/// Whether the space between two lines is larger than it can be there.
fn is_far(above: &Line, below: &Line) -> bool {
    let height = |line: &Line| line.height.min(line.size * MOST_HEIGHT);
    below.baseline - above.baseline - (height(above) + height(below)) / 2.0 > below.size * MOST_SPACE * 0.98
}

/// A sign in front of a paragraph.
#[derive(Clone)]
struct Sign {
    text: String,
    x: f64,
    baseline: f64,
    style: Style,
    /// Its form, if no font there has it.
    form: Option<Path>,
}

impl<'a> Sheet<'a> {
    pub fn new(shape: &'a Shape, words: &'a Words) -> Sheet<'a> {
        let layout = render::lay_out(words, shape.text_area);
        let lines = words.paragraphs.iter().enumerate().map(|(index, paragraph)| {
            let (sizes, text, even) = (layout.sizes(index), paragraph.text(), even(paragraph));
            let ends = &layout.breaks()[index];
            let own = layout.baselines(index).enumerate().map(|(line, (baseline, height))| {
                let start = line.checked_sub(1).map_or(0, |above| ends[above]);
                let is_empty = text.get(start..ends[line]).is_some_and(|line| line.trim().is_empty());
                let size = if is_empty { sizes.get(line).copied() } else { size_at(&even, start) };
                let size = size.filter(|size| *size > 0.0).unwrap_or_else(|| google::largest(paragraph));
                let (column, down) = layout.aside(index, line);
                Line { baseline: baseline + down, height, size, is_empty, column }
            });
            own.collect()
        });
        let lines = lines.collect();
        let ends = (0..words.paragraphs.len()).map(|index| layout.ends(index)).collect();
        Sheet { shape, words, layout, lines, ends }
    }

    /// Whether the lines of a paragraph are further apart than they can be there.
    pub fn is_loose(&self, index: usize) -> bool {
        self.lines[index].windows(2).any(|pair| pair[1].baseline - pair[0].baseline > pair[1].size * MOST_HEIGHT * 1.01)
    }

    /// Whether Canva can show all of it in one box.
    fn is_simple(&self, scale: f64) -> bool {
        let next_to = |lines: &[Vec<Line>]| Some(is_far(lines[0].last()?, lines[1].first()?));
        if self.words.columns > 1 || self.lines.windows(2).any(|lines| next_to(lines) == Some(true)) {
            return false;
        }
        let mut starts: Vec<f64> = Vec::new();
        let mut singles: Vec<usize> = Vec::new();
        let mut is_short = true;
        let mut lists: Vec<f64> = Vec::new();
        let mut number = 0;
        for (index, paragraph) in self.words.paragraphs.iter().enumerate() {
            let text = paragraph.text();
            if has_sizes(paragraph) || self.is_loose(index) {
                return false;
            }
            if text.trim().is_empty() || paragraph.is_rtl || !matches!(paragraph.align, Align::Left | Align::Justify) {
                continue;
            }
            let Some(sign) = self.layout.sign(index) else {
                let count = self.lines[index].len();
                let begin = paragraph.left + if count > 1 { 0.0 } else { paragraph.indent };
                if !lists.is_empty() || count > 1 && paragraph.indent.abs() > 0.5 {
                    return false;
                }
                starts.push(begin);
                singles.push(index);
                is_short &= count < 2;
                continue;
            };
            let is_known = match &paragraph.bullet {
                Bullet::Number(kind, first) => {
                    number += 1;
                    matches!(kind.as_str(), "arabicPeriod" | "alphaLcPeriod" | "romanLcPeriod")
                        && *first == 1
                        && paragraph.level == 0
                        && sign.text == self.first_number(kind, number)
                }
                _ => self.level(index).is_some(),
            };
            let is_near = self.words.maker == Maker::Canva || self.is_near(paragraph, &sign);
            if !is_known || text.contains('\n') || sign.more.abs() > 0.5 || !is_near || !self.has_usual_sign(paragraph) {
                return false;
            }
            lists.push(paragraph.left - usual(paragraph).size * BULLET * scale);
        }
        let first = starts.first().copied().unwrap_or(0.0);
        let has_numbers = number > 0;
        let (spaces, others) = self.spaces(self.words);
        // Spaces can move a single line next to lists that begin further to the left.
        let left = lists.iter().copied().fold(first - 1.0, f64::min);
        let can_move = || {
            let miss = |index: &usize| missed_by(first - left, &self.words.paragraphs[*index], spaces[*index]);
            is_short && singles.iter().all(|index| miss(index) < 0.5)
        };
        starts.iter().all(|start| (start - first).abs() < 0.5)
            && (starts.is_empty() || left >= first - 1.0 || can_move())
            && (!has_numbers || lists.len() == number)
            // A line break would start another item.
            && (lists.is_empty() || others.iter().all(|index| self.layout.sign(*index).is_none()))
    }

    /// Whether a sign is where Canva puts the one of its own lists, which is always as far from the
    /// text as its letters are large.
    fn is_near(&self, paragraph: &Paragraph, sign: &text::Sign) -> bool {
        let style = bullet_style(paragraph, google::first_style(paragraph));
        let own = width(sign.text, &style, false);
        let there = match &paragraph.bullet {
            Bullet::Number(..) => paragraph.left - own,
            _ => paragraph.left - usual(paragraph).size * 0.6 - own / 2.0,
        };
        (there - sign.x).abs() < NEAR && matches!(paragraph.bullet_size, Gap::Share(share) if (0.8..1.25).contains(&share))
    }

    /// The number that Canva counts up to, in one of the ways that it knows.
    fn first_number(&self, kind: &str, number: usize) -> String {
        let signs = (0..self.words.paragraphs.len()).filter_map(|index| {
            let is_it = matches!(&self.words.paragraphs[index].bullet, Bullet::Number(own, _) if own == kind);
            self.layout.sign(index).filter(|_| is_it).map(|sign| sign.text.to_owned())
        });
        let sign = signs.into_iter().nth(number - 1).unwrap_or_default();
        // It goes on without a gap if each number is another one, and the first is the first one.
        let is_first = ["1.", "a.", "i."].contains(&sign.as_str());
        if (number == 1) == is_first { sign } else { String::new() }
    }

    /// Whether a sign has the color of its text.
    fn has_usual_sign(&self, paragraph: &Paragraph) -> bool {
        let first = google::first_style(paragraph);
        let style = bullet_style(paragraph, first);
        style.color == first.color
    }

    /// Writes the styles and where lines end, but not where the text is.
    fn styled(&self, mut node: Element, scale: f64) -> (Element, Vec<f64>) {
        let Some(body) = edit::text_body_mut(&mut node, None) else { return (node, Vec::new()) };
        // The edges stay as they are when the page grows.
        let edges = ["lIns", "tIns", "rIns", "bIns"];
        body.child_mut("a:bodyPr").into_iter().for_each(|e| edges.iter().for_each(|name| e.unset(name)));
        let [left, top, right, bottom] = self.words.insets;
        for (name, inset) in edges.into_iter().zip([left, top, right + right_margin(self.words), bottom]) {
            google::set_inset(body, name, inset * scale);
        }
        let (spaces, others) = self.spaces(self.words);
        for (index, (e, paragraph)) in
            body.elements_mut().filter(|e| e.name == "a:p").zip(&self.words.paragraphs).enumerate()
        {
            let is_other = others.contains(&index);
            // A justified line would not be stretched before a line break.
            let is_justified = paragraph.align == Align::Justify;
            let ends = google::plain_ends(&self.ends[index], is_other && !is_justified);
            if let (Some(level), Some(_)) = (self.level(index), self.layout.sign(index))
                && level != paragraph.level
            {
                spell_out(e, paragraph);
                let style = e.need("a:pPr", &["a:pPr", "a:r"]);
                if level > 0 { style.set("lvl", level) }
                style.put(build(r#"<a:buChar char="&#8226;"/>"#), &PARAGRAPH_ORDER);
            }
            set_style(e, paragraph, spaces[index], ends);
            if is_other && is_justified {
                keep_together(e, &paragraph.text(), &self.ends[index], google::largest(paragraph));
            }
        }
        (node, spaces)
    }

    /// The space between the letters of all paragraphs, and those with lines that end elsewhere there.
    /// The place of the text can be another one there.
    pub fn spaces(&self, there: &Words) -> (Vec<f64>, Vec<usize>) {
        let mut here = self.layout.breaks();
        for (here, ends) in here.iter_mut().zip(&self.ends).filter(|(_, ends)| !ends.is_empty()) {
            *here = ends.iter().map(|(at, _)| *at).collect();
        }
        let paragraphs = self.words.paragraphs.iter().zip(&self.ends).zip(&here);
        let mut spaces: Vec<f64> = paragraphs
            .map(|((p, ends), here)| {
                // Lines that do not break at the edge of their box have all the room that they need. Letters
                // that do not stand for themselves are not counted in the same way, so all are one line.
                let text = p.text();
                let is_exact = here.last() == Some(&text.len()) && here.iter().all(|at| text.is_char_boundary(*at));
                let ends_here = if is_exact { here.clone() } else { vec![text.len()] };
                let free: Vec<(usize, f64)> = ends_here.into_iter().map(|at| (at, f64::INFINITY)).collect();
                space_between(self.words, p, if ends.is_empty() { &free } else { ends }, self.layout.kerning)
            })
            .collect();
        let usual = fit_justified(there, &mut spaces, self.shape, &here);
        // A line that only just ends here may not do so there.
        let mut wider = there.clone();
        wider.insets[2] -= 0.5;
        let wider = breaks_there(&wider, &spaces, self.shape);
        let is_other = |index: &usize| {
            let is_list = self.layout.sign(*index).is_some();
            usual.get(*index) != here.get(*index) || !is_list && wider.get(*index) != here.get(*index)
        };
        let others = (0..here.len()).filter(is_other).collect();
        (spaces, others)
    }

    /// The level of a list that has this kind of bullet in Canva.
    fn level(&self, index: usize) -> Option<usize> {
        let paragraph = &self.words.paragraphs[index];
        let sign = self.layout.sign(index)?;
        // Its own files have the right level, but always the same bullet.
        if self.words.maker == Maker::Canva { Some(paragraph.level) } else { native_level(paragraph, sign.text) }
    }

    /// The box with all of the text where it is here.
    fn placed(&self, node: Element, scale: f64) -> Element {
        let (mut node, spaces) = self.styled(node, scale);
        set_places(&mut node, self, &spaces, scale);
        node
    }

    /// The text in several boxes. Each has lines that begin at the same place.
    fn apart(&self, node: &Element, scale: f64) -> Vec<Element> {
        let place = standing(self.shape, self.words).0;
        let Some(template) = text_only(node, &place) else { return Vec::new() };
        let nodes: Vec<&Element> = node.child("p:txBody").into_iter().flat_map(|body| body.all("a:p")).collect();
        let breaks = self.layout.breaks();
        let mut strips: Vec<Strip> = Vec::new();
        let mut signs: Vec<Sign> = Vec::new();
        for (index, paragraph) in self.words.paragraphs.iter().enumerate() {
            let (lines, breaks, ends) = (&self.lines[index], &breaks[index], &self.ends[index]);
            let text = paragraph.text();
            let Some(e) = nodes.get(index).filter(|_| !text.trim().is_empty() && !lines.is_empty()) else { continue };
            let is_left = matches!(paragraph.align, Align::Left | Align::Justify) && !paragraph.is_rtl;
            let mut first = paragraph.left + paragraph.indent;
            if let Some(sign) = self.layout.sign(index) {
                first = paragraph.left + sign.more;
                let style = bullet_style(paragraph, google::first_style(paragraph));
                let form = drawn::sign(&self.layout, index).filter(|_| !is_letter(sign.text, &style));
                let x = sign.x + lines[0].column;
                signs.push(Sign { text: sign.text.to_owned(), x, baseline: lines[0].baseline, style, form });
            }
            let count = lines.len();
            // Letters that do not stand for themselves cannot be taken apart.
            let is_exact = breaks.last() == Some(&text.len());
            let has_sizes = is_exact && (has_sizes(paragraph) || self.is_loose(index));
            let mut parts: Vec<(f64, Range<usize>)> = vec![(first, 0..count)];
            if has_sizes {
                parts = (0..count).map(|line| (if line == 0 { first } else { paragraph.left }, line..line + 1)).collect();
            } else if count > 1 && (first - paragraph.left).abs() > 0.5 {
                parts = vec![(first, 0..1), (paragraph.left, 1..count)];
            }
            if !is_exact {
                parts = vec![(paragraph.left, 0..count)];
            }
            if is_exact && self.words.columns > 1 {
                let of = |start: f64, lines_there: Range<usize>| {
                    let same = lines[lines_there.clone()].chunk_by(|a, b| a.column == b.column).map(<[Line]>::len);
                    let mut from = lines_there.start;
                    let parts = same.map(|count| {
                        from += count;
                        (start, from - count..from)
                    });
                    parts.collect::<Vec<_>>()
                };
                parts = parts.into_iter().flat_map(|(start, part)| of(start, part)).collect();
            }
            for (start, part) in parts {
                let column = lines[part.start].column;
                let start = if is_left { start } else { 0.0 } + column;
                let end = if is_exact { breaks[part.end - 1] } else { text.len() };
                let range = part.start.checked_sub(1).map_or(0, |line| breaks[line])..end;
                if has_sizes {
                    let line = lines[part.start];
                    let pieces = same_size(paragraph, range.clone());
                    if pieces.len() > 1 {
                        strips.extend(pieces.into_iter().filter_map(|piece| self.piece(e, index, piece, line)));
                        continue;
                    }
                }
                let whole = range == (0..text.len());
                let seen = text[range.clone()].trim_end_matches([' ', '\n']).len();
                let range = if whole { range } else { range.start..range.start + seen };
                let (node, cut) = cut(e, paragraph, range.clone());
                let ends = ends.get(part.clone()).unwrap_or(&[]).iter();
                let ends = ends.map(|(at, free)| (at.min(&range.end) - range.start, *free)).collect();
                let size = size_at(&even(&cut), 0).filter(|_| has_sizes);
                let lines = lines[part].iter().map(|line| Line { size: size.unwrap_or(line.size), ..*line });
                let lines: Vec<Line> = lines.collect();
                let is_near = |strip: &Strip| {
                    let above = strip.items.last().and_then(|item| item.lines.last());
                    above.is_none_or(|above| !is_far(above, &lines[0]))
                };
                let is_same = |strip: &Strip| (strip.start - start).abs() < 0.5 && strip.column == column && is_near(strip);
                let is_next = strips.last().is_some_and(is_same);
                let item = Item { node, paragraph: cut, lines, ends };
                match strips.last_mut() {
                    Some(strip) if is_next => strip.items.push(item),
                    _ => strips.push(Strip { start, column, items: vec![item] }),
                }
            }
        }
        let mut all: Vec<Element> =
            strips.into_iter().map(|strip| self.strip(&template, &place, strip, scale)).collect();
        // Forms of the same color become one shape.
        let (mut drawn, mut signs): (Vec<Sign>, Vec<Sign>) = signs.into_iter().partition(|sign| sign.form.is_some());
        while let Some(color) = drawn.first().map(|sign| sign.style.color) {
            let (same, others): (Vec<Sign>, Vec<Sign>) = drawn.into_iter().partition(|sign| sign.style.color == color);
            let mut forms = PathBuilder::new();
            same.iter().filter_map(|sign| sign.form.as_ref()).for_each(|form| forms.push_path(form));
            all.extend(forms.finish().and_then(|forms| drawn::area(&place, &forms, color)));
            drawn = others;
        }
        while let Some(first) = signs.first() {
            let x = first.x;
            let (same, others): (Vec<Sign>, Vec<Sign>) = signs.into_iter().partition(|sign| (sign.x - x).abs() < 0.5);
            let is_near = |a: &Sign, b: &Sign| b.baseline - a.baseline < b.style.size * (1.2 + MOST_SPACE * 0.98);
            all.extend(same.chunk_by(is_near).map(|signs| self.column(&template, &place, signs.to_vec(), scale)));
            signs = others;
        }
        all
    }

    /// Letters of the same size in the middle of a line.
    fn piece(&self, e: &Element, index: usize, range: Range<usize>, line: Line) -> Option<Strip> {
        let paragraph = Paragraph { align: Align::Left, ..self.words.paragraphs[index].clone() };
        let seen = paragraph.text()[range.clone()].trim_end_matches([' ', '\n']).len();
        let [(x, _), ..] = self.layout.cursor(Spot::new(index, range.start))?;
        let (node, own) = cut(e, &paragraph, range.start..range.start + seen);
        let size = size_at(&own, 0)?;
        // Lines are usually as high as their largest letters need.
        let height = line.height.min(line_height(size));
        let lines = vec![Line { height, size, ..line }];
        let item = Item { node, paragraph: own, lines, ends: vec![(seen, f64::INFINITY)] };
        Some(Strip { start: f64::from(x) - self.words.insets[0], column: line.column, items: vec![item] })
    }

    /// A box with some lines, just as large as they are.
    fn strip(&self, template: &Element, place: &Shape, strip: Strip, scale: f64) -> Element {
        let [left, _, right, _] = self.words.insets;
        let Strip { start, column, items } = strip;
        let ends: Vec<Line> = items.iter().filter_map(|item| Some([*item.lines.first()?, *item.lines.last()?])).flatten().collect();
        let top = ends.first().map_or(0.0, |line| line.baseline - line.size * 1.1);
        let bottom = ends.last().map_or(0.0, |line| line.baseline + line.size * 0.35);
        let (w, h) = (self.shape.frame.w, self.shape.frame.h);
        // Boxes can be too narrow for a single letter.
        let least = items.iter().map(|item| google::largest(&item.paragraph)).fold(1.0, f64::max);
        let gaps = self.words.column_gap * (self.words.columns.max(1) - 1) as f64;
        let wide = (w - left - right - gaps) / self.words.columns.max(1) as f64;
        let room = (wide - (start - column)).max(least);
        let frame = grow(place.frame, [-(left + start), -top, left + start + room - w, bottom - h]);
        let place = Shape { frame, text_area: [0.0, 0.0, frame.w, frame.h], ..place.clone() };
        let is_one_line = |item: &Item| item.lines.len() == 1;
        let words = Words {
            paragraphs: items.iter().map(|item| item.paragraph.clone()).collect(),
            insets: [0.0; 4],
            anchor: Anchor::Top,
            // A line that is alone does not break, even if it is as long as the box is wide.
            wraps: self.words.wraps && !items.iter().all(is_one_line),
            is_centered: false,
            has_outer_gaps: false,
            fit: Fit::None,
            columns: 1,
            ..self.words.clone()
        };
        let mut node = template.clone();
        if let Some(xfrm) = node.at_mut(&["p:spPr", "a:xfrm"]) {
            edit::write_frame(xfrm, &place.unit.write(place.frame));
        }
        if let Some(body) = edit::text_body_mut(&mut node, None) {
            body.children.retain(|node| !matches!(node, Node::Element(e) if e.name == "a:p"));
            items.iter().for_each(|item| body.push(item.node.clone()));
            if let Some(frame) = body.child_mut("a:bodyPr") {
                frame.set("wrap", "square");
            }
        }
        let mut sheet = Sheet::new(&place, &words);
        let moved = |item: &Item| item.lines.iter().map(|line| Line { baseline: line.baseline - top, ..*line }).collect();
        sheet.lines = items.iter().map(moved).collect();
        for (own, item) in sheet.ends.iter_mut().zip(&items).filter(|(_, item)| !item.ends.is_empty()) {
            own.clone_from(&item.ends);
        }
        sheet.placed(node, scale)
    }

    /// A box with signs that stand below each other.
    fn column(&self, template: &Element, place: &Shape, signs: Vec<Sign>, scale: f64) -> Element {
        let mut items = Vec::new();
        let x = signs.first().map_or(0.0, |sign| sign.x);
        let below: Vec<f64> = signs.iter().skip(1).map(|sign| sign.baseline).collect();
        let mut above = f64::NEG_INFINITY;
        for Sign { text, baseline, style, .. } in signs {
            let (text, font) = plain_sign(&text, style.latin.as_deref().unwrap_or_default());
            let latin = font.map(str::to_owned).or(style.latin.clone());
            let style = Style { latin, symbol: None, ..style };
            let mut e = build(r#"<a:p><a:pPr marL="0" indent="0" algn="l"><a:buNone/></a:pPr><a:r><a:rPr lang="en-US"/><a:t/></a:r></a:p>"#);
            if let Some(run) = e.child_mut("a:r") {
                run.child_mut("a:rPr").into_iter().for_each(|place| spell_style(place, &style));
                run.child_mut("a:t").into_iter().for_each(|place| place.set_text(&text));
            }
            // As high as usual, or as much as there is room for on both sides.
            let below = below.get(items.len()).map_or(f64::INFINITY, |below| below - baseline);
            let height = line_height(style.size).min(baseline - above).min(below);
            above = baseline;
            let size = style.size;
            let paragraph = plain_paragraph(Piece { text, style });
            items.push(Item { node: e, paragraph, lines: vec![Line { baseline, height, size, is_empty: false, column: 0.0 }], ends: Vec::new() });
        }
        let mut wide = self.words.clone();
        (wide.wraps, wide.insets[2], wide.columns) = (false, 0.0, 1);
        let widest = items.iter().map(|item| width(&item.paragraph.text(), &item.paragraph.end, false)).fold(1.0, f64::max);
        // Only as wide as the signs, so that the text next to them can be reached.
        let mut place = place.clone();
        let (left, w) = (self.words.insets[0], self.shape.frame.w);
        place.frame = grow(place.frame, [0.0, 0.0, left + x + widest * 1.2 - w, 0.0]);
        let narrow = Shape { frame: Frame { w: place.frame.w, ..self.shape.frame }, ..self.shape.clone() };
        Sheet::new(&narrow, &wide).strip(template, &place, Strip { start: x, column: 0.0, items }, scale)
    }
}

pub fn plain_paragraph(piece: Piece) -> Paragraph {
    Paragraph {
        end: piece.style.clone(),
        pieces: vec![piece],
        level: 0,
        align: Align::Left,
        is_rtl: false,
        hangs: false,
        left: 0.0,
        right: 0.0,
        indent: 0.0,
        line: Gap::Share(1.0),
        before: Gap::Points(0.0),
        after: Gap::Points(0.0),
        bullet: Bullet::None,
        bullet_color: None,
        bullet_font: None,
        bullet_size: Gap::Share(1.0),
        tabs: Vec::new(),
        tab_size: 72.0,
    }
}

// ---- Lines with several looks ----

/// The pieces between two line breaks.
fn groups(pieces: &mut [Piece]) -> impl Iterator<Item = &mut [Piece]> {
    pieces.split_mut(|piece| piece.text == "\n")
}

/// The first of the pieces with what most of the letters have, if only some letters count.
fn most(pieces: &[Piece], counts: fn(char) -> bool, is_same: impl Fn(&Style, &Style) -> bool) -> Option<&Style> {
    let letters = |style: &Style| -> usize {
        let same = pieces.iter().filter(|piece| is_same(&piece.style, style));
        same.map(|piece| piece.text.chars().filter(|letter| counts(*letter)).count()).sum()
    };
    let best = pieces.iter().rev().map(|piece| (letters(&piece.style), &piece.style)).max_by_key(|(count, _)| *count);
    best.filter(|(count, _)| *count > 0).map(|(_, style)| style)
}

/// The paragraph as Canva shows it: each line has the size and the font that most of its letters have.
/// Fonts without Chinese get it from the same font everywhere, so it can have the one of the others.
pub fn even(paragraph: &Paragraph) -> Paragraph {
    let mut paragraph = paragraph.clone();
    for pieces in groups(&mut paragraph.pieces) {
        let is_same_font = |a: &Style, b: &Style| a.latin == b.latin;
        let font = most(pieces, |letter| !letter.is_whitespace() && !is_chinese(letter), is_same_font)
            .or_else(|| most(pieces, |letter| !letter.is_whitespace(), is_same_font));
        let size = most(pieces, |letter| !letter.is_whitespace(), |a, b| (a.size - b.size).abs() < 0.25);
        let (Some(font), Some(size)) = (font.map(|style| style.latin.clone()), size.map(|style| style.size)) else { continue };
        let special = chinese_font(pieces).or_else(|| font_with_letters(pieces, font.as_deref()?));
        let font = special.map(str::to_owned).or(font);
        for Piece { style, .. } in pieces {
            if style.latin != font {
                let heavy = |name: &Option<String>| name.as_deref().is_some_and(is_heavy);
                style.bold |= heavy(&style.latin) && !heavy(&font);
                style.latin.clone_from(&font);
            }
            style.size = size;
        }
    }
    paragraph
}

/// The font for a line that is mostly Chinese, if the usual one there looks different.
fn chinese_font(pieces: &[Piece]) -> Option<&'static str> {
    let letters = || pieces.iter().flat_map(|piece| piece.text.chars()).filter(|letter| !letter.is_whitespace());
    let count = letters().filter(|letter| is_chinese(*letter)).count();
    if count * 2 <= letters().count() {
        return None;
    }
    let style = most(pieces, is_chinese, |a, b| a.latin == b.latin && a.asian == b.asian)?;
    let similar = |name: &Option<String>| {
        let name = name.as_deref()?;
        let name = english_name(name).unwrap_or_else(|| name.to_owned());
        CHINESE.iter().find(|(start, ..)| name.starts_with(start))
    };
    let (_, usual, simple) = similar(&style.latin).or_else(|| similar(&style.asian))?;
    if is_traditional(&letters().collect::<String>()) { Some(usual) } else { *simple }
}

pub fn is_greek_or_cyrillic(letter: char) -> bool {
    ('\u{370}'..='\u{52F}').contains(&letter)
}

/// The font for a line that is mostly Greek or Cyrillic, if the usual one there has no such letters.
fn font_with_letters(pieces: &[Piece], font: &str) -> Option<&'static str> {
    let letters = || pieces.iter().flat_map(|piece| piece.text.chars()).filter(|letter| letter.is_alphabetic());
    let count = letters().filter(|letter| is_greek_or_cyrillic(*letter)).count();
    let has_none = other_font(font).is_some_and(|other| other.name.starts_with("Caladea"));
    (has_none && count * 2 > letters().count()).then_some("Times New Roman")
}

/// How the first line of a paragraph looks there.
fn usual(paragraph: &Paragraph) -> Style {
    google::first_style(&even(paragraph)).clone()
}

/// Whether letters in one line would lose their size.
fn has_sizes(paragraph: &Paragraph) -> bool {
    let is_other = |(own, there): (&Piece, &Piece)| {
        !own.text.trim().is_empty() && (own.style.size - there.style.size).abs() > 0.25
    };
    paragraph.pieces.iter().zip(&even(paragraph).pieces).any(is_other)
}

fn size_at(paragraph: &Paragraph, at: usize) -> Option<f64> {
    let mut end = 0;
    let piece = paragraph.pieces.iter().find(|piece| {
        end += piece.text.len();
        at < end
    });
    piece.map(|piece| piece.style.size)
}

/// Takes a line apart where the size of the letters changes. Spaces belong to what is before them.
fn same_size(paragraph: &Paragraph, line: Range<usize>) -> Vec<Range<usize>> {
    let mut parts: Vec<(f64, Range<usize>)> = Vec::new();
    let mut end = 0;
    for piece in &paragraph.pieces {
        let start = end;
        end += piece.text.len();
        let own = line.start.max(start)..line.end.min(end);
        if own.is_empty() {
            continue;
        }
        let is_space = piece.text[own.start - start..own.end - start].trim().is_empty();
        match parts.last_mut() {
            Some((size, part)) if is_space || (*size - piece.style.size).abs() < 0.25 => part.end = own.end,
            _ => parts.push((piece.style.size, own)),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

/// The level of a list in Canva that has the same sign as a paragraph: a dot, a circle or a square.
fn native_level(paragraph: &Paragraph, sign: &str) -> Option<usize> {
    let font = paragraph.bullet_font.as_deref().unwrap_or_default();
    match (plain_sign(sign, font).0.as_str(), font) {
        ("\u{2022}" | "\u{25CF}" | "\u{B7}", _) => Some(0),
        ("\u{25CB}" | "\u{25E6}", _) | ("o", "Courier New") => Some(1),
        ("\u{25A0}" | "\u{25AA}", _) => Some(2),
        _ => None,
    }
}

/// Whether a sign looks the same in the fonts of Canva.
fn is_letter(sign: &str, style: &Style) -> bool {
    let (text, font) = plain_sign(sign, style.latin.as_deref().unwrap_or_default());
    let is_usual = |letter: char| letter.is_alphanumeric() || letter.is_ascii() || "\u{2022}\u{2013}\u{2014}\u{BB}\u{B7}\u{3001}".contains(letter);
    font.is_none_or(|_| text == "\u{2022}") && text.chars().all(is_usual)
}

/// The usual letter for a sign that only fonts for signs have, and a font with it that Canva knows.
pub fn plain_sign(sign: &str, font: &str) -> (String, Option<&'static str>) {
    const WINGDINGS: [(char, char); 26] = [
        ('l', '\u{25CF}'), ('n', '\u{25A0}'), ('u', '\u{25C6}'), ('v', '\u{2756}'), ('q', '\u{2751}'),
        ('\u{D8}', '\u{27A2}'), ('\u{FC}', '\u{2714}'), ('\u{FB}', '\u{2718}'), ('\u{A7}', '\u{25AA}'),
        ('\u{E0}', '\u{2192}'), ('\u{E8}', '\u{2794}'), ('\u{F0}', '\u{21E8}'), ('\u{9F}', '\u{2022}'),
        ('\u{A8}', '\u{25FB}'), ('o', '\u{25A1}'), ('p', '\u{2750}'), ('r', '\u{2752}'), ('s', '\u{2B27}'),
        ('w', '\u{2B25}'), ('\u{FE}', '\u{2611}'), ('\u{FD}', '\u{2612}'), ('J', '\u{263A}'),
        ('F', '\u{261E}'), ('\u{A1}', '\u{25CB}'), ('\u{AB}', '\u{2605}'), ('\u{B2}', '\u{2727}'),
    ];
    const SYMBOL: [(char, char); 3] = [('\u{B7}', '\u{2022}'), ('\u{AE}', '\u{2192}'), ('\u{A8}', '\u{2666}')];
    let list: &[(char, char)] = match font {
        "Wingdings" => &WINGDINGS,
        "Symbol" => &SYMBOL,
        _ => &[],
    };
    // Some files have these letters in an area of their own.
    let plain = |letter: char| match letter as u32 {
        code @ 0xF020..=0xF0FF => char::from_u32(code - 0xF000).unwrap_or(letter),
        _ => letter,
    };
    let Some(letter) = sign.chars().next().filter(|_| !list.is_empty()) else { return (sign.to_owned(), None) };
    match list.iter().find(|(own, _)| *own == plain(letter)) {
        Some((_, '\u{2022}')) => ("\u{2022}".to_owned(), Some("Arial")),
        Some((_, usual)) => (usual.to_string(), Some("Noto Sans Symbols 2")),
        None => ("\u{2022}".to_owned(), Some("Arial")),
    }
}

/// A part of a paragraph, without its bullet.
pub fn cut(e: &Element, paragraph: &Paragraph, range: Range<usize>) -> (Element, Paragraph) {
    let mut e = e.clone();
    spell_out(&mut e, paragraph);
    let mut own = Paragraph {
        pieces: Vec::new(),
        left: 0.0,
        indent: 0.0,
        bullet: Bullet::None,
        level: 0,
        before: Gap::Points(0.0),
        after: Gap::Points(0.0),
        ..paragraph.clone()
    };
    let style = e.need("a:pPr", &["a:pPr", "a:r"]);
    style.remove_any(&["a:buChar", "a:buAutoNum", "a:buBlip", "a:buNone"]);
    style.put(Element::new("a:buNone"), &PARAGRAPH_ORDER);
    ["marL", "indent"].iter().for_each(|name| style.set(name, 0));
    let mut pieces = paragraph.pieces.iter();
    let mut at = 0;
    for mut node in std::mem::take(&mut e.children) {
        let piece = match &node {
            Node::Element(run) => piece_text(run, 1).and_then(|_| pieces.next()),
            Node::Text(_) => None,
        };
        let (Node::Element(run), Some(piece)) = (&mut node, piece) else {
            e.children.push(node);
            continue;
        };
        let from = range.start.max(at) - at;
        let to = range.end.min(at + piece.text.len()).saturating_sub(at);
        at += piece.text.len();
        if from >= to {
            continue;
        }
        let part = &piece.text[from..to];
        if part.len() < piece.text.len() {
            run.child_mut("a:t").into_iter().for_each(|text| text.set_text(part));
        }
        own.pieces.push(Piece { text: part.to_owned(), style: piece.style.clone() });
        e.children.push(node);
    }
    (e, own)
}

/// Writes down what a paragraph otherwise has from its level and its placeholder.
pub fn spell_out(e: &mut Element, paragraph: &Paragraph) {
    styles(e, paragraph).for_each(|(place, piece)| spell_style(place, &piece.style));
    let style = e.need("a:pPr", &["a:pPr", "a:r"]);
    style.unset("lvl");
    style.set("algn", match paragraph.align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
        Align::Justify => "just",
    });
}

/// The places where a paragraph has the styles of its pieces.
fn styles<'a>(e: &'a mut Element, paragraph: &'a Paragraph) -> impl Iterator<Item = (&'a mut Element, &'a Piece)> {
    let runs = e.elements_mut().filter(|run| piece_text(run, 1).is_some());
    runs.zip(&paragraph.pieces).map(|(run, piece)| (run.need("a:rPr", &["a:rPr", "a:pPr", "a:t"]), piece))
}

pub fn spell_style(place: &mut Element, style: &Style) {
    place.set("sz", (style.size * 100.0).round() as i64);
    for (name, is_on) in [("b", style.bold), ("i", style.italic)] {
        place.set(name, i32::from(is_on));
    }
    if style.underline && place.attr("u").is_none() {
        place.set("u", "sng");
    }
    place.set("spc", (style.spacing * 100.0).round() as i64);
    match style.caps {
        Caps::All => place.set("cap", "all"),
        Caps::Small => place.set("cap", "small"),
        Caps::None => {}
    }
    if place.child("a:solidFill").is_none() {
        place.remove_any(&["a:noFill", "a:gradFill"]);
        place.put(solid_fill(style.color), &RUN_ORDER);
    }
    if let Some(font) = &style.latin {
        place.put(Element::new("a:latin").with("typeface", font), &RUN_ORDER);
    }
}

// ---- Fonts and lines ----

/// Fonts that Canva has, the names of fonts that say how wide their letters are, and other fonts that
/// it does not have, or shows as something else, and that look like them.
const FONTS: [(&str, &str, &[&str]); 17] = [
    ("Aptos", "Aptos", &["Aptos Display", "Aptos Narrow"]),
    ("Arial", "Arial", &[
        "SimHei", "MS Gothic", "MS PGothic", "MS UI Gothic", "Bahnschrift", "Franklin Gothic", "Franklin Gothic Medium",
        "Franklin Gothic Book", "Helvetica", "Arial Narrow", "Microsoft Sans Serif",
    ]),
    // It moves all text in Cambria down as soon as there is a space that does not break a line.
    ("Caladea", "Canva Caladea", &["Caladea", "Cambria", "Cambria Math", "Constantia"]),
    ("Calibri", "Calibri", &["DengXian", "Candara", "Corbel"]),
    ("Comic Sans MS", "Comic Sans MS", &["Segoe Print", "Ink Free", "MV Boli"]),
    ("Consolas", "Consolas", &["Cascadia Code", "Cascadia Mono"]),
    ("Georgia", "Georgia", &[
        "Bookman Old Style", "Century", "Century Schoolbook", "Gelasio", "Rockwell", "Sitka Banner", "Sitka Display",
        "Sitka Heading", "Sitka Small", "Sitka Subheading", "Sitka Text",
    ]),
    ("Impact", "Impact LT Std", &["Impact"]),
    ("Noto Sans", SANS_WIDTHS, &["Selawik", "Noto Sans HK", "Noto Sans TC"]),
    ("Palatino Linotype", "Palatino Linotype", &["Book Antiqua"]),
    ("Roboto", "Roboto", &[]),
    ("Segoe UI", "Segoe UI", &[
        "Microsoft JhengHei", "Microsoft JhengHei UI", "Microsoft YaHei", "Microsoft YaHei UI", "Meiryo", "Meiryo UI",
        "Yu Gothic", "Yu Gothic UI", "Malgun Gothic", "Gadugi", "Ebrima", "Nirmala Text", "Nirmala UI", "Leelawadee UI",
        "Segoe UI Emoji", "Segoe UI Historic", "Segoe UI Symbol", "Segoe UI Variable Display", "Segoe UI Variable Small",
        "Segoe UI Variable Text",
    ]),
    ("Times New Roman", "Times New Roman", &[
        "PMingLiU", "MingLiU", "DFKai-SB", "SimSun", "NSimSun", "KaiTi", "FangSong", "Batang", "MS Mincho", "MS PMincho",
        "Baskerville Old Face", "Bodoni MT", "Perpetua", "Sylfaen",
    ]),
    ("Verdana", "Verdana", &["Lucida Grande", "Lucida Sans", "Lucida Sans Unicode"]),
    // It finds these only by such names.
    ("\u{82AB}\u{837D}", BRUSH, &[BRUSH, "\u{82AB}\u{837D}"]),
    ("SimSun", SERIF, &[SERIF, "Noto Serif HK", "Noto Serif TC"]),
    ("\u{601D}\u{6E90}\u{5B8B}\u{4F53}", SERIF_SIMPLE, &[SERIF_SIMPLE, "Noto Serif SC", "\u{601D}\u{6E90}\u{5B8B}\u{4F53}"]),
];

/// Fonts for Chinese that Canva has.
const BRUSH: &str = "Iansui";
const SERIF: &str = "Source Han Serif TC";
const SERIF_SIMPLE: &str = "Source Han Serif SC";

/// How the names of fonts for Chinese begin that look like one of these, for traditional and for
/// simplified Chinese. All others look like the one that Canva takes by itself.
const CHINESE: [(&str, &str, Option<&str>); 10] = [
    ("DFKai-SB", BRUSH, Some(BRUSH)),
    (BRUSH, BRUSH, Some(BRUSH)),
    ("\u{82AB}\u{837D}", BRUSH, Some(BRUSH)),
    ("KaiTi", BRUSH, None),
    ("PMingLiU", SERIF, Some(SERIF_SIMPLE)),
    ("MingLiU", SERIF, Some(SERIF_SIMPLE)),
    ("SimSun", SERIF, Some(SERIF_SIMPLE)),
    ("NSimSun", SERIF, Some(SERIF_SIMPLE)),
    ("Noto Serif", SERIF, Some(SERIF_SIMPLE)),
    ("Source Han Serif", SERIF, Some(SERIF_SIMPLE)),
];

/// More fonts that Canva has under these names, and that this computer may not have.
const THEIRS: [&str; 12] = [
    "Century Gothic", "Courier New", "Garamond", "Tahoma", "Trebuchet MS", "Source Sans Pro", "Noto Sans",
    "Noto Sans Symbols 2", "Canva Sans", "Open Sauce", "Symbol", "Wingdings",
];

/// How far the letters of fonts reach above and below the baseline, for those that this computer does
/// not have or has in another version.
const REACHES: [(&str, (f32, f32)); 11] = [
    ("Aptos", (0.939, 0.2817)),
    ("Canva Caladea", (0.9, 0.25)),
    ("Century Gothic", (1.122, 0.307)),
    ("Garamond", (0.8618, 0.2632)),
    ("Roboto", (0.9277, 0.2441)),
    ("Palatino Linotype", (0.726, 0.274)),
    ("Impact LT Std", (0.714, 0.286)),
    ("Noto Sans Symbols 2", (1.069, 0.63)),
    (BRUSH, (0.94, 0.18)),
    (SERIF, (0.88, 0.12)),
    (SERIF_SIMPLE, (1.151, 0.286)),
];

/// Another font for one that Canva does not have, or shows with letters of another width.
fn other_font(name: &str) -> Option<Other> {
    let english = english_name(name);
    let own = name;
    let name = english.as_deref().unwrap_or(name);
    let family = google::family_of(name);
    let weight = name[family.len()..].to_lowercase();
    let is_bold = is_heavy(name);
    let bold = if is_bold { " Bold" } else { "" };
    let known = |name: &str| {
        let is_it = |other: &&str| other.eq_ignore_ascii_case(name);
        let similar = FONTS.iter().find(|(_, _, names)| names.iter().any(is_it));
        similar.or_else(|| FONTS.iter().find(|(there, widths, _)| there == widths && is_it(there)))
    };
    let (other, widths) = match known(name).or_else(|| known(family)) {
        Some((other, widths, _)) if other == widths && *other == own => return None,
        // The names of weights lead to other fonts there.
        Some((other, widths, _)) => (*other, *widths),
        None if family == "Source Sans Pro" && weight.contains("black") => (family, family),
        None => {
            let is_theirs = THEIRS.iter().any(|theirs| theirs.eq_ignore_ascii_case(family));
            if is_theirs || has_font(name) || google::is_known(family) {
                return None;
            }
            ("Arial", "Arial")
        }
    };
    Some(Other { name: format!("{other}{bold}"), widths: Some(format!("{widths}{bold}")), is_bold })
}

fn is_heavy(name: &str) -> bool {
    let weight = name[google::family_of(name).len()..].to_lowercase();
    ["bold", "black", "heavy"].iter().any(|word| weight.contains(word))
}

/// A style with letters that are as wide as they are there, but for the space between them.
pub fn style_there(style: &Style) -> Style {
    let other = style.latin.as_deref().and_then(other_font).and_then(|other| other.widths);
    Style { spacing: 0.0, ..google::with_font(style, other.as_deref()) }
}

/// The same with the name that the font has there.
pub fn named_there(style: &Style) -> Style {
    let other = style.latin.as_deref().and_then(other_font);
    Style { spacing: 0.0, ..google::with_font(style, other.map(|other| other.name).as_deref()) }
}

/// The reach of the font that Canva uses.
pub fn reach_there(style: &Style) -> (f32, f32) {
    let style = style_there(style);
    let known = REACHES.iter().find(|(name, _)| style.latin.as_deref() == Some(name));
    known.map_or_else(|| reach_of(&style), |(_, reach)| *reach)
}

/// The space between the letters of a paragraph that makes its lines as wide there as they are here,
/// as a share of the size of the letters.
fn space_between(words: &Words, paragraph: &Paragraph, ends: &[(usize, f64)], kerning: bool) -> f64 {
    let text = paragraph.text();
    let even = even(paragraph);
    let (mut more, mut sizes, mut most) = (0.0, 0.0, f64::INFINITY);
    let mut start = 0;
    for &(end, free) in ends {
        let seen = start + text[start..end].trim_end_matches([' ', '\n']).len();
        let (mut own, mut own_sizes, mut part_count) = (0.0, 0.0, 0.0);
        let mut at = 0;
        for (Piece { text: piece, style }, there) in paragraph.pieces.iter().zip(&even.pieces) {
            let range = start.max(at)..seen.min(at + piece.len());
            at += piece.len();
            if range.is_empty() || piece.contains(['\t', '\n']) {
                continue;
            }
            let part = &text[range.clone()];
            // There is no space behind the last letter.
            let count = part.chars().count() - usize::from(range.end == seen);
            let less = if range.end == seen { style.spacing } else { 0.0 };
            own += width_in(words.maker, part, style, kerning) - less - width(part, &style_there(&there.style), false);
            own_sizes += count as f64 * there.style.size;
            part_count += count as f64;
        }
        if own_sizes > 0.0 {
            // No line may become too long for its box, also after the space is rounded.
            let rounded = 0.006 * part_count / own_sizes;
            most = most.min((own + free.max(0.0)) / own_sizes - rounded);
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

/// The room that all paragraphs leave at the right. Canva only knows the one of the whole box.
fn right_margin(words: &Words) -> f64 {
    let seen = words.paragraphs.iter().filter(|paragraph| !paragraph.text().trim().is_empty());
    seen.map(|paragraph| paragraph.right).reduce(f64::min).unwrap_or(0.0).max(0.0)
}

/// Where the lines would end there.
fn breaks_there(words: &Words, spaces: &[f64], shape: &Shape) -> Vec<Vec<usize>> {
    let mut there = Words { maker: Maker::Canva, ..words.clone() };
    there.insets[2] += right_margin(words);
    for (paragraph, space) in there.paragraphs.iter_mut().zip(spaces) {
        // Signs at the end of a line do not go beyond it there.
        *paragraph = Paragraph { right: 0.0, hangs: false, ..even(paragraph) };
        for Piece { style, .. } in &mut paragraph.pieces {
            *style = Style { spacing: space * style.size, ..style_there(style) };
        }
    }
    // The height of the box could make it look like one with kerning.
    let [left, top, right, bottom] = shape.text_area;
    let is_across = words.direction == Direction::Across;
    render::lay_out(&there, [left, top, right, if is_across { bottom + 1e4 } else { bottom }]).breaks()
}

/// The same, after the space between the letters of justified paragraphs has been changed a bit where
/// that keeps the ends of their lines. Nobody sees this, as all of these lines are equally long.
fn fit_justified(words: &Words, spaces: &mut [f64], shape: &Shape, here: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let there = breaks_there(words, spaces, shape);
    let is_wrong = |index: usize| words.paragraphs[index].align == Align::Justify && there.get(index) != here.get(index);
    let wrong: Vec<usize> = (0..words.paragraphs.len()).filter(|index| is_wrong(*index)).collect();
    if wrong.is_empty() {
        return there;
    }
    let usual = spaces.to_vec();
    let mut open = wrong;
    for step in 1..=12 {
        for more in [f64::from(step) * 0.0025, f64::from(step) * -0.0025] {
            let mut tried = spaces.to_vec();
            open.iter().for_each(|index| tried[*index] = usual[*index] + more);
            let there = breaks_there(words, &tried, shape);
            open.retain(|index| {
                let is_right = there.get(*index) == here.get(*index);
                if is_right {
                    spaces[*index] = tried[*index];
                }
                !is_right
            });
        }
        if open.is_empty() {
            break;
        }
    }
    breaks_there(words, spaces, shape)
}

pub fn set_style(e: &mut Element, paragraph: &Paragraph, space: f64, ends: Vec<End>) {
    let own: Vec<Style> = paragraph.pieces.iter().map(|piece| piece.style.clone()).collect();
    let paragraph = &even(paragraph);
    for ((place, piece), own) in styles(e, paragraph).zip(&own) {
        let Style { size, latin, bold, .. } = &piece.style;
        if *size != own.size {
            place.set("sz", (size * 100.0).round() as i64);
        }
        if let Some(font) = latin {
            place.put(Element::new("a:latin").with("typeface", font), &RUN_ORDER);
            if *latin != own.latin {
                place.set("b", i32::from(*bold));
            }
        }
    }
    let look = Look {
        other_font,
        spare_font: |_, _, _, _| None,
        space: Some(space),
        maker: Maker::PowerPoint,
        kerning: false,
        spaces: &[],
        ends,
        is_in_table: false,
    };
    google::use_known_fonts(e, paragraph, &look);
    if matches!(paragraph.align, Align::Center | Align::Right) {
        drop_spaces(e);
    }
    // An empty line would get the size of the letters above it.
    if !paragraph.pieces.iter().any(|piece| !piece.text.is_empty()) {
        let end = e.need("a:endParaRPr", &["a:pPr", "a:br", "a:r", "a:fld", "a:endParaRPr"]);
        end.set("sz", (paragraph.end.size * 100.0).round() as i64);
    }
    for run in e.elements_mut() {
        let Some(style) = run.child_mut("a:rPr") else { continue };
        // Next to a weight in the name, `b` leads to another weight.
        let name = style.child("a:latin").and_then(|e| e.attr("typeface")).unwrap_or_default();
        let weight = name[google::family_of(name).len()..].to_lowercase();
        if ["thin", "light", "medium", "semi", "extra", "ultra", "black", "heavy"].iter().any(|w| weight.contains(w)) {
            style.unset("b");
        }
        // Chinese letters have the font for Chinese there, and most letters decide about a whole line.
        if let Some(font) = style.child("a:latin").and_then(|e| e.attr("typeface")).map(str::to_owned) {
            style.put(Element::new("a:ea").with("typeface", font), &RUN_ORDER);
        }
        // Without a space of its own, a paragraph gets the one of the paragraph above it.
        if style.number("spc").is_none_or(|space| space == 0.0) {
            style.set("spc", 1);
        }
    }
}

/// Keeps the first words of a line together if they would otherwise fit into the line above it.
pub fn keep_together(paragraph: &mut Element, text: &str, ends: &[(usize, f64)], size: f64) {
    let mut places = Vec::new();
    for (index, (start, free)) in ends.iter().enumerate().take(ends.len().saturating_sub(1)) {
        let line = &text[*start..ends[index + 1].0];
        // Letters are about half as wide as they are high.
        let least = (free / size * 2.0) as usize + 4;
        let line = &line[..line.trim_end().len()];
        let spaces = line.char_indices().take_while(|(at, _)| *at < least).filter(|(_, letter)| *letter == ' ');
        let before = text[..*start].chars().count();
        places.extend(spaces.map(|(at, _)| before + line[..at].chars().count()));
    }
    let mut count = 0;
    for run in paragraph.elements_mut() {
        let Some(own) = piece_text(run, 1) else { continue };
        let new: String = own.chars().enumerate().map(|(at, letter)| if places.contains(&(count + at)) { '\u{A0}' } else { letter }).collect();
        count += own.chars().count();
        if new != own && let Some(place) = run.child_mut("a:t") {
            place.set_text(&new);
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

/// Moves a line by spaces at its start or, if it is less than nothing, at its end.
pub fn put_spaces(e: &mut Element, paragraph: &Paragraph, aside: f64, space: f64) {
    let Some(run) = some_spaces(aside.abs(), paragraph, space).map(Node::Element) else { return };
    let is_text = |node: &Node| matches!(node, Node::Element(e) if ["a:r", "a:fld", "a:br"].contains(&e.name.as_str()));
    let place = if aside > 0.0 {
        e.children.iter().position(is_text)
    } else {
        e.children.iter().rposition(is_text).map(|last| last + 1)
    };
    if let Some(place) = place {
        e.children.insert(place, run);
    }
}

/// The spaces that come closest to a width.
pub fn some_spaces(wide: f64, paragraph: &Paragraph, space: f64) -> Option<Element> {
    let look = usual(paragraph);
    let (text, _) = spaces_for(wide / look.size, space);
    if text.is_empty() {
        return None;
    }
    let mut run = build(r#"<a:r><a:rPr lang="en-US"/><a:t/></a:r>"#);
    let spacing = written_space(space * look.size);
    let look = Style { underline: false, strike: false, highlight: None, link: None, ..look };
    spell_style(run.child_mut("a:rPr")?, &Style { spacing, ..named_there(&look) });
    run.child_mut("a:t")?.set_text(&text);
    Some(run)
}

/// Without a space of its own, a text gets the one of the text above it. So nothing is a bit more.
pub fn written_space(space: f64) -> f64 {
    if space.abs() < 0.005 { 0.01 } else { space }
}

/// Spaces that are as wide in all fonts, as shares of the size of the letters. The first one is the
/// widest.
const SPACES: [(char, f64); 7] = [
    ('\u{2003}', 1.0), ('\u{2002}', 0.5), ('\u{2004}', 0.3335), ('\u{2005}', 0.25), ('\u{2009}', 0.2),
    ('\u{2006}', 0.1665), ('\u{200A}', 0.1),
];

/// The spaces that are together closest to a width, and how wide they are. The space between letters is
/// also behind each of them. All widths are shares of the size of the letters.
pub fn spaces_for(wide: f64, more: f64) -> (String, f64) {
    fn try_more(wide: f64, more: f64, kinds: &[(char, f64)], count: usize, own: (String, f64), best: &mut (String, f64)) {
        // Another space has to be worth it.
        if (wide - own.1).abs() < (wide - best.1).abs() - 0.01 {
            best.clone_from(&own);
        }
        if count == 0 || own.1 > wide {
            return;
        }
        for (index, (letter, width)) in kinds.iter().enumerate() {
            let longer = (format!("{}{letter}", own.0), own.1 + width + more);
            try_more(wide, more, &kinds[index..], count - 1, longer, best);
        }
    }
    let (widest, one) = (SPACES[0].0, SPACES[0].1 + more);
    let many = ((wide / one.max(0.5)).floor() - 1.0).max(0.0) as usize;
    let first = (String::from(widest).repeat(many), many as f64 * one);
    let mut best = first.clone();
    try_more(wide, more, &SPACES, 4, first, &mut best);
    best
}

/// By how much some spaces miss a width.
pub fn missed_by(wide: f64, paragraph: &Paragraph, space: f64) -> f64 {
    let size = usual(paragraph).size;
    (wide - spaces_for(wide / size, space).1 * size).abs()
}

// ---- Places ----

/// A paragraph in Canva, in its pixels.
pub struct Lines {
    /// The baseline of the first line, from the top of the area for the text.
    pub first: f64,
    pub count: usize,
    /// The height of all lines together.
    pub all: f64,
    /// The height of the first line.
    pub height: f64,
    /// The size of its letters.
    pub size: f64,
    /// The same for the last line.
    pub end: (f64, f64),
    /// From the top of the first line to its baseline.
    pub baseline: f64,
    /// How far its letters reach.
    pub reach: (f32, f32),
}

impl Lines {
    pub fn new(paragraph: &Paragraph, own: &[Line], pixel: f64) -> Option<Lines> {
        // Empty lines at the end can be less high, and nobody sees them.
        let seen = own.iter().rposition(|line| !line.is_empty).unwrap_or(0);
        let (first, last) = (own.first()?, own.get(seen)?);
        let reach = reach_there(&usual(paragraph));
        let end_size = own.last()?.size / pixel;
        let is_even = own[..=seen].iter().all(|line| (line.size - first.size).abs() < 0.1) || matches!(paragraph.line, Gap::Points(_));
        if is_even || own.len() == 1 {
            let size = first.size / pixel;
            let single = first.height.min(first.size * MOST_HEIGHT);
            let height = if seen > 0 { (last.baseline - first.baseline) / seen as f64 } else { single };
            let exact = height / pixel;
            let height = exact.round();
            let all = own.len() as f64 * height;
            let baseline = baseline_in(height, size, reach);
            // The difference between both heights adds up, so half of it goes above the first line.
            let first = first.baseline / pixel - (height - exact) * seen as f64 / 2.0;
            return Some(Lines { first, count: own.len(), all, height, size, end: (height, end_size), baseline, reach });
        }
        // The height of each line there is a share of its letters.
        let middle = f64::from(reach.0 - reach.1) / 2.0;
        let between: f64 = own[..=seen].windows(2).map(|pair| (pair[0].size + pair[1].size) * 0.6).sum();
        let share = (last.baseline - first.baseline - middle * (last.size - first.size)) / between.max(1.0);
        let size = first.size / pixel;
        let height = size * 1.2 * share;
        let all = own.iter().map(|line| line.size * 1.2 * share / pixel).sum();
        let baseline = baseline_in(height, size, reach);
        let end = (end_size * 1.2 * share, end_size);
        Some(Lines { first: first.baseline / pixel, count: own.len(), all, height, size, end, baseline, reach })
    }

    /// Gives a single line another height. Its letters stay where they are.
    fn set_height(&mut self, height: f64) {
        (self.height, self.all, self.end.0) = (height, height, height);
        self.baseline = baseline_in(height, self.size, self.reach);
    }
}

/// From the top of a line to its baseline, in pixels.
fn baseline_in(height: f64, size: f64, reach: (f32, f32)) -> f64 {
    f64::from(canva_baseline((height * PIXEL) as f32, (size * PIXEL) as f32, reach)) / PIXEL
}

/// Makes single lines less high if the paragraph next to them would not have enough room, such as a
/// small line right below a large one.
pub fn make_room(all: &mut [Lines]) {
    for next in 1..all.len() {
        for index in [next - 1, next] {
            let (above, below) = (&all[next - 1], &all[next]);
            let missing = above.first - above.baseline + above.all - (below.first - below.baseline);
            let lines = &mut all[index];
            if missing > 0.5 && lines.count == 1 {
                let least = (lines.size * 1.2 * LEAST).min(lines.height);
                lines.set_height((lines.height - missing * 2.0).round().max(least));
            }
        }
    }
}

/// Lines can hardly be less high than this share of the usual height.
const LEAST: f64 = 0.6;

/// Puts the lines where they are here.
fn set_places(node: &mut Element, sheet: &Sheet, spaces: &[f64], scale: f64) {
    let Sheet { shape, words, layout, lines, .. } = sheet;
    let pixel = PIXEL / scale;
    let all: Option<Vec<Lines>> = words.paragraphs.iter().zip(lines).map(|(p, own)| Lines::new(p, own, pixel)).collect();
    let Some(mut all) = all else { return };
    make_room(&mut all);
    let Some(start) = all.first() else { return };
    let top = start.first - start.baseline - (start.size * 1.2 - start.height) / 2.0;
    let side = Side::new(words, &all, scale);

    // Nobody can see where a box without fill and line is, so it can move and grow.
    let is_whole = shape.text_area == [0.0, 0.0, shape.frame.w, shape.frame.h] && shape.text_turn == 0.0;
    let can_move = is_bare(shape) && is_whole && !shape.frame.flip_h && !shape.frame.flip_v;
    if can_move {
        let aside = last_space(words);
        // Canva puts everything into one line if the box is only as high as one.
        let end = all.last().map_or(0.0, |last| last.first - last.baseline + last.all) * pixel;
        let below = (end - shape.frame.h).max(0.0);
        let mut grown = [(-side.start).max(0.0) * pixel + aside, (-top).max(0.0) * pixel, -aside, below];
        if let Some((more, side)) = google::spare_width(shape, words, layout).or_else(|| missing_width(sheet)) {
            grown[0] += more * (1.0 - side) / 2.0;
            grown[2] += more * (1.0 + side) / 2.0;
        }
        let frame = shape.unit.write(grow(shape.frame, grown));
        if grown != [0.0; 4]
            && let Some(properties) = node.elements_mut().find(|p| p.local() == "spPr")
        {
            edit::write_frame(properties.need("a:xfrm", &SHAPE_ORDER), &frame);
        }
    }
    let Some(body) = edit::text_body_mut(node, None) else { return };
    // Lines that do not fill their box are easier to place from the top.
    google::set_inset(body, "tIns", top.max(0.0) * PIXEL);
    google::set_inset(body, "bIns", 0.0);
    google::set_inset(body, "lIns", side.start.max(0.0) * PIXEL);
    body.child_mut("a:bodyPr").into_iter().for_each(|e| e.set("anchor", "t"));
    let left = if can_move { side.start } else { side.start.max(0.0) };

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
            let start = (start - left).max(0.0);
            let style = e.child_mut("a:pPr").into_iter();
            style.for_each(|style| {
                style.set("marL", ((start + room) * pixel * crate::shapes::EMU).round() as i64);
                style.set("indent", (-room * pixel * crate::shapes::EMU).round() as i64);
            });
        }
        if let Some(aside) = side.asides[index] {
            put_spaces(e, paragraph, aside * pixel, spaces[index]);
        }
        let first = above.map_or(first, |above| above + before + lines.baseline);
        above = Some(first - lines.baseline + lines.all);
    }
}

/// By how much a box is too narrow for lines that do not break here. Canva breaks them all the same.
/// The second value is the side to which it can grow, or 0 for both.
fn missing_width(sheet: &Sheet) -> Option<(f64, f64)> {
    let Sheet { shape, words, layout, .. } = sheet;
    let room = shape.text_area[2] - shape.text_area[0] - words.insets[0] - words.insets[2];
    let missing = Some(layout.width * 1.02 + 2.0 - room).filter(|missing| !words.wraps && *missing > 0.0)?;
    Some((missing, match words.paragraphs.first()?.align {
        Align::Center => 0.0,
        Align::Right => -1.0,
        _ => 1.0,
    }))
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
    /// How much further to the right than the lists other lines begin.
    asides: Vec<Option<f64>>,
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
                let room = usual(p).size * BULLET * scale;
                is_it.then_some((words.insets[0] + p.left - room) / pixel)
            })
            .collect();
        // The first line can begin elsewhere here, but not there.
        let begin = |p: &Paragraph, lines: &Lines| if lines.count > 1 { p.left } else { p.left + p.indent };
        let is_other = |p: &Paragraph| !is_list(p) && !p.text().trim().is_empty();
        let others = words.paragraphs.iter().zip(all).map(|(p, lines)| {
            is_other(p).then(|| (words.insets[0] + begin(p, lines)) / pixel)
        });
        let others: Vec<Option<f64>> = others.collect();
        let first = |starts: &[Option<f64>]| starts.iter().flatten().copied().reduce(f64::min);
        let start = match (first(&others), first(&lists)) {
            (Some(other), Some(list)) if list < other - 1.0 => list,
            (other, list) => other.or(list).unwrap_or(words.insets[0] / pixel),
        };
        let is_left = |p: &Paragraph| matches!(p.align, Align::Left | Align::Justify) && !p.is_rtl;
        let asides = others.iter().zip(all).zip(&words.paragraphs).map(|((other, lines), p)| {
            other.map(|other| other - start).filter(|aside| lines.count < 2 && is_left(p) && *aside > 0.5)
        });
        Side { start, asides: asides.collect(), lists }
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
