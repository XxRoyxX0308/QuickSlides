//! Tables for Canva. There all texts of a table are equally far from the borders, cells that say
//! nothing about their borders get black ones, and not all styles of PowerPoint are known. So here
//! every cell says everything itself, and spaces and tiny lines move its text to its place.
//!
//! Rows get higher if their texts need more room than they have. When Canva works that out, it does
//! not look at the space between lines and paragraphs, and takes all letters for those of its own
//! font. So texts that would make a row higher lie on the table in boxes of their own. Texts that are
//! turned and pictures do that, too, as Canva does not have them in cells.

use crate::canva::PIXEL;
use crate::canva_text::{
    Lines, MOST_SPACE, Sheet, boxes, cut, even, is_greek_or_cyrillic, keep_together, make_room, named_there,
    plain_paragraph, plain_sign, put_spaces, set_style, some_spaces, spaces_for, spell_lists, spell_out, spell_style,
    style_there, written_space,
};
use crate::edit;
use crate::google;
use crate::render::{self, TableGrid};
use crate::scene::{Body, Frame, Shape};
use crate::shapes::EMU;
use crate::style::{self, Fill};
use crate::table::{NO_STYLE, Table};
use crate::text::{bullet_style, width};
use crate::typing::{PARAGRAPH_ORDER, solid_fill};
use crate::words::{Align, Anchor, Bullet, Direction, Gap, Maker, Paragraph, Piece, Style, Words, piece_text};
use crate::xml::{Element, Node, build};

/// How far the middle of the first or the last line is away from the edge of its cell, as a share of
/// the size of its letters. Line spacing does not change it.
const HALF: f64 = 0.775;
/// Text can be this far off, in pixels, before a tiny line moves it.
const NEAR: f64 = 0.75;
/// How far texts at the bottom can be off in some fonts, in pixels.
const VAGUE: f64 = 0.8;
/// How high a row has to be for an empty line, whatever its size, in points.
const EMPTY: f64 = 21.6;
/// How much more room lines with fixed spaces need, as a share of the size of their letters.
const FIXED: f64 = 0.4;
/// How much wider than usual Greek and Cyrillic letters are where Canva works out the height of rows,
/// as a share of their size.
const OTHER: f64 = 0.12;
/// Lines can be moved by a share of the size of their letters that is too small for a space.
const TINY: f64 = 0.06;
/// The distance between formulas and the lines around them, in points.
const FREE: f64 = 1.5;
/// The largest distance between texts and borders, in points.
const WIDEST: f64 = 14.4;

/// A cell with a text, as if it was a box of its own.
pub struct Place<'a> {
    pub row: usize,
    pub column: usize,
    pub shape: Shape,
    pub words: &'a Words,
    /// Half as wide as the lines around it, which its text keeps away from, in the order of insets.
    lines: [f64; 4],
}

/// What stands in a cell, and where.
struct Cell<'a> {
    place: &'a Place<'a>,
    sheet: Sheet<'a>,
    asides: Vec<Asides>,
    /// The size of the letters of each paragraph.
    sizes: Vec<f64>,
    /// The lines from top to bottom, if the text runs across.
    stack: Option<Stack>,
}

/// A table with everything that Canva has to know, and what lies on it.
pub struct PlainTable {
    pub node: Element,
    /// Cells with pictures.
    pub pictures: Vec<Shape>,
    pub texts: Vec<Element>,
}

pub fn plain_table(node: &Element, shape: &Shape, table: &Table, scale: f64) -> Option<PlainTable> {
    let mut node = node.clone();
    let grid = TableGrid::new(table, shape.frame.w);
    let borders = Borders::new(table);
    let places = places(shape, table, &grid, &borders);
    let pictures = pictures(shape, table, &grid, &borders);
    let (outside, inside): (Vec<&Place>, Vec<&Place>) = places.iter().partition(|place| place.is_special(table));
    let mut cells: Vec<Cell> = inside.into_iter().map(|place| Cell::new(place, scale)).collect();
    let mut texts = Vec::new();
    let own = node.at(&["a:graphic", "a:graphicData", "a:tbl"])?;
    let own = |place: &Place| own.all("a:tr").nth(place.row).and_then(|row| row.all("a:tc").nth(place.column));
    let mut lay_on = |place: &Place| texts.extend(own(place).into_iter().flat_map(|cell| text_on(cell, place, scale)));
    outside.into_iter().for_each(&mut lay_on);
    // Without some of the texts, another distance to the borders can be better for the others.
    let edge = loop {
        let edge = edge(&cells);
        let body = |cell: &Cell| own(cell.place).and_then(|own| own.child("a:txBody")).cloned();
        let grows = |cell: &Cell| body(cell).is_some_and(|mut body| cell.grows(&mut body, edge));
        let (higher, others): (Vec<Cell>, Vec<Cell>) = cells.into_iter().partition(grows);
        cells = others;
        if higher.is_empty() {
            break edge;
        }
        higher.iter().for_each(|cell| lay_on(cell.place));
    };

    // Half of the lines around the table is outside of it, but Canva puts all of them inside.
    let (more_w, more_h) = borders.around_all();
    let (w, h) = (f64::from(*grid.columns.last()?), f64::from(*grid.rows.last()?));
    let (wider, higher) = ((w + more_w) / w, (h + more_h) / h);
    if more_w + more_h > 0.0 {
        let (x, y) = (shape.frame.x - more_w / 2.0, shape.frame.y - more_h / 2.0);
        let frame = Frame { x, y, w: w * wider, h: h * higher, ..shape.frame };
        edit::write_frame(node.child_mut("p:xfrm")?, &shape.unit.write(frame));
    }

    let whole = node.at_mut(&["a:graphic", "a:graphicData", "a:tbl"])?;
    let mut style = Element::new("a:tableStyleId");
    style.set_text(NO_STYLE);
    *whole.need("a:tblPr", &["a:tblPr", "a:tblGrid", "a:tr"]) = Element::new("a:tblPr").add(style);
    let columns = whole.child_mut("a:tblGrid").into_iter().flat_map(Element::elements_mut);
    for (e, width) in columns.filter(|e| e.name == "a:gridCol").zip(grid.columns.windows(2)) {
        e.set("w", (f64::from(width[1] - width[0]) * wider * EMU).round() as i64);
    }
    let rows = whole.elements_mut().filter(|e| e.name == "a:tr");
    for (y, (e, height)) in rows.zip(grid.rows.windows(2)).enumerate() {
        let height = f64::from(height[1] - height[0]);
        e.set("h", (height * higher * EMU).round() as i64);
        for (x, e) in e.elements_mut().filter(|e| e.name == "a:tc").enumerate().take(table.columns.len()) {
            let mut anchor = Anchor::Top;
            let cell = cells.iter().find(|cell| (cell.place.row, cell.place.column) == (y, x));
            if let Some(body) = e.child_mut("a:txBody") {
                match cell {
                    Some(cell) => anchor = cell.write(body, edge),
                    None => write_nothing(body, height - 2.0 * edge),
                }
            }
            let mut look = Element::new("a:tcPr");
            // These do not grow with the page.
            for name in ["marL", "marR", "marT", "marB"] {
                look.set(name, (edge * scale * EMU).round() as i64);
            }
            look.set("anchor", match anchor {
                Anchor::Top => "t",
                Anchor::Middle => "ctr",
                Anchor::Bottom => "b",
            });
            borders.around(table, x, y).into_iter().for_each(|line| look.push(write_line(line.0, line.1, scale)));
            look.push(write_fill(e.child("a:tcPr"), table, x, y));
            e.remove("a:tcPr");
            e.need("a:tcPr", &["a:txBody", "a:tcPr", "a:extLst"]).clone_from(&look);
        }
    }
    Some(PlainTable { node, pictures, texts })
}

/// What other programs do not show in cells: pictures, and texts that are turned or on a picture.
pub fn special_cells<'a>(shape: &Shape, table: &'a Table) -> (Vec<Shape>, Vec<Place<'a>>) {
    let grid = TableGrid::new(table, shape.frame.w);
    let borders = Borders::new(table);
    let mut places = places(shape, table, &grid, &borders);
    places.retain(|place| place.is_special(table));
    (pictures(shape, table, &grid, &borders), places)
}

/// Leaves out what lies on a cell in a shape of its own.
pub fn clear_cell(cell: &mut Element) {
    cell.child_mut("a:txBody").into_iter().for_each(|body| write_nothing(body, 0.0));
    if let Some(look) = cell.child_mut("a:tcPr") {
        look.unset("vert");
        for e in look.elements_mut().filter(|e| e.name == "a:blipFill") {
            *e = Element::new("a:noFill");
        }
    }
}

impl Place<'_> {
    fn is_special(&self, table: &Table) -> bool {
        let fill = &table.rows[self.row].cells[self.column].fill;
        self.words.direction != Direction::Across || matches!(fill, Fill::Picture(_))
    }
}

/// The text of a cell in boxes of its own.
fn text_on(cell: &Element, place: &Place, scale: f64) -> Vec<Element> {
    let Some(node) = as_box(cell, place) else { return Vec::new() };
    boxes(&node, &place.shape, place.words, scale).unwrap_or_else(|node| vec![node])
}

/// A cell as a box with the same text.
pub fn as_box(cell: &Element, place: &Place) -> Option<Element> {
    let mut node = build(
        r#"<p:sp><p:nvSpPr><p:cNvPr name="Text"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm/><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp>"#,
    );
    edit::write_frame(node.at_mut(&["p:spPr", "a:xfrm"])?, &place.shape.unit.write(place.shape.frame));
    let mut body = cell.child("a:txBody")?.clone();
    body.name = "p:txBody".to_owned();
    let mut frame = Element::new("a:bodyPr").with("wrap", "square").add(Element::new("a:noAutofit"));
    let look = cell.child("a:tcPr");
    for name in ["anchor", "vert"] {
        look.and_then(|look| look.attr(name)).into_iter().for_each(|value| frame.set(name, value));
    }
    *body.need("a:bodyPr", &["a:bodyPr", "a:lstStyle", "a:p"]) = frame;
    node.push(body);
    spell_lists(&mut node, place.words);
    let [left, top, right, bottom] = place.words.insets;
    let body = edit::text_body_mut(&mut node, None)?;
    for (name, inset) in ["lIns", "tIns", "rIns", "bIns"].into_iter().zip([left, top, right, bottom]) {
        google::set_inset(body, name, inset);
    }
    Some(node)
}

fn frame_of(shape: &Shape, grid: &TableGrid, (row, column): (usize, usize), span: (usize, usize)) -> Frame {
    let area = grid.area(column, row, span);
    let (x, y) = (shape.frame.x + f64::from(area.x), shape.frame.y + f64::from(area.y));
    Frame { x, y, w: f64::from(area.w), h: f64::from(area.h), ..Frame::default() }
}

/// A cell as a shape.
fn alone(shape: &Shape, frame: Frame, fill: Fill) -> Shape {
    Shape {
        frame,
        geometry: crate::shapes::preset("rect", &[], frame.w, frame.h),
        body: Body::Shape,
        fill,
        line: None,
        shadow: None,
        text_area: [0.0, 0.0, frame.w, frame.h],
        text_turn: 0.0,
        ..shape.clone()
    }
}

/// Cells that are filled with a picture, without the lines around them. PowerPoint shows formulas to
/// older programs that way.
fn pictures(shape: &Shape, table: &Table, grid: &TableGrid, borders: &Borders) -> Vec<Shape> {
    let mut pictures = Vec::new();
    for (row, cells) in table.rows.iter().enumerate() {
        for (column, cell) in cells.cells.iter().enumerate().take(table.columns.len()) {
            let Fill::Picture(picture) = &cell.fill else { continue };
            if cell.is_covered {
                continue;
            }
            let whole = frame_of(shape, grid, (row, column), cell.span);
            // Formulas are parts of a picture of the whole table. Nobody misses what is at their edges, but
            // lines that are a bit off would be covered.
            let more = if picture.inset.iter().any(|side| *side < 0.0) { FREE } else { 0.0 };
            let lines = borders.around(table, column, row).map(|(_, line)| wide(line) / 2.0 + more);
            let [left, right, top, bottom] = lines;
            let (w, h) = ((whole.w - left - right).max(1.0), (whole.h - top - bottom).max(1.0));
            let mut picture = picture.clone();
            let [from, above, to, below] = picture.inset;
            // It stays where it was.
            picture.inset = [
                (from * whole.w - left) / w,
                (above * whole.h - top) / h,
                (to * whole.w - right) / w,
                (below * whole.h - bottom) / h,
            ];
            let frame = Frame { x: whole.x + left, y: whole.y + top, w, h, ..whole };
            pictures.push(alone(shape, frame, Fill::Picture(picture)));
        }
    }
    pictures
}

fn places<'a>(shape: &Shape, table: &'a Table, grid: &TableGrid, borders: &Borders) -> Vec<Place<'a>> {
    let mut places = Vec::new();
    for (row, cells) in table.rows.iter().enumerate() {
        for (column, cell) in cells.cells.iter().enumerate().take(table.columns.len()) {
            if cell.is_covered || cell.words.text().trim().is_empty() {
                continue;
            }
            let frame = frame_of(shape, grid, (row, column), cell.span);
            let shape = alone(shape, frame, Fill::None);
            let [left, right, top, bottom] = borders.around(table, column, row).map(|(_, line)| wide(line) / 2.0);
            let lines = [left, top, right, bottom];
            places.push(Place { row, column, shape, words: &cell.words, lines });
        }
    }
    places
}

/// The distance between texts and borders that puts most texts where they are here, in points.
fn edge(cells: &[Cell]) -> f64 {
    let steps = (0..=(WIDEST * 10.0) as usize).map(|step| step as f64 / 10.0);
    let costs = steps.map(|edge| (edge, cells.iter().map(|cell| cell.cost(edge)).sum::<f64>()));
    costs.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0.0, |(edge, _)| edge)
}

// ---- Texts ----

/// A cell without a text must not make its row higher.
fn write_nothing(body: &mut Element, room: f64) {
    let mut first = body.child("a:p").cloned().unwrap_or_else(|| Element::new("a:p"));
    first.children.retain(|node| matches!(node, Node::Element(e) if ["a:pPr", "a:endParaRPr"].contains(&e.name.as_str())));
    let style = first.need("a:endParaRPr", &["a:pPr", "a:endParaRPr"]);
    let size = (style.number("sz").unwrap_or(1800.0) / 100.0).min(room / 1.2).max(1.0);
    style.set("sz", (size * 100.0) as i64);
    body.children.retain(|node| !matches!(node, Node::Element(e) if e.name == "a:p"));
    body.push(if room < EMPTY { small_line(size.floor(), 0.0) } else { first });
}

/// A line in which nothing can be seen. It has a space, as empty ones are always high.
fn small_line(size: f64, above: f64) -> Element {
    let mut e = build(
        r#"<a:p><a:pPr marL="0" indent="0"><a:buNone/></a:pPr><a:r><a:rPr lang="en-US" spc="1"><a:latin typeface="Arial"/></a:rPr><a:t>&#160;</a:t></a:r></a:p>"#,
    );
    for (name, gap) in [("a:lnSpc", Gap::Share(1.0)), ("a:spcBef", Gap::Points(above)), ("a:spcAft", Gap::Points(0.0))] {
        google::set_gap(&mut e, name, gap);
    }
    e.at_mut(&["a:r", "a:rPr"]).into_iter().for_each(|style| style.set("sz", (size * 100.0).round() as i64));
    e
}

fn is_empty(paragraph: &Paragraph) -> bool {
    paragraph.text().trim().is_empty()
}

impl<'a> Cell<'a> {
    fn new(place: &'a Place, scale: f64) -> Cell<'a> {
        let sheet = Sheet::new(&place.shape, place.words);
        let size = |paragraph: &Paragraph| google::first_style(&even(paragraph)).size;
        Cell {
            place,
            asides: (0..place.words.paragraphs.len()).map(|index| Asides::new(&sheet, index, place.lines)).collect(),
            sizes: place.words.paragraphs.iter().map(size).collect(),
            stack: Some(place.words).filter(|words| words.direction == Direction::Across).and_then(|_| Stack::new(&sheet, scale)),
            sheet,
        }
    }

    /// The room that is left in its row at a distance to the borders.
    fn free(&self, edge: f64) -> f64 {
        self.stack.as_ref().map_or(f64::INFINITY, |stack| stack.free(self.place, edge))
    }

    /// By how much its row would grow.
    fn missing(&self, edge: f64) -> f64 {
        (-self.free(edge)).max(0.0)
    }

    /// Whether the text would make its row higher after it is written, or is too far off as there is no
    /// room for a tiny line.
    fn grows(&self, body: &mut Element, edge: f64) -> bool {
        let Some(stack) = &self.stack else { return false };
        let error = |free: f64| stack.way(self.place, edge, free).error;
        let is_loose = (0..self.sheet.lines.len()).any(|index| self.sheet.is_loose(index));
        if is_loose || error(self.free(edge)) > error(f64::INFINITY) + 1.0 {
            return true;
        }
        self.write(body, edge);
        let Frame { w, h, .. } = self.place.shape.frame;
        let wide = w - 2.0 * edge - self.place.lines[0] - self.place.lines[2];
        let needed: f64 = body.all("a:p").map(|e| needed_height(e, self.place.words, wide)).sum();
        (needed + 2.0 * edge - 0.01).ceil() > h + 0.01
    }

    /// How bad a distance to the borders is, which is worse the further it moves the text.
    fn cost(&self, edge: f64) -> f64 {
        let Some(stack) = &self.stack else { return 0.0 };
        let way = stack.way(self.place, edge, self.free(edge));
        let missing = self.missing(edge);
        let asides = self.asides.iter().zip(&self.sizes).map(|(asides, size)| asides.at(edge).cost(*size));
        // Rows that grow move all that is below them.
        missing * 50.0 + asides.sum::<f64>() + way.error.powi(2) + if way.line.is_some() { 0.1 } else { 0.0 }
    }

    /// Writes the text. Returns where Canva has to put it.
    fn write(&self, body: &mut Element, edge: f64) -> Anchor {
        let sheet = &self.sheet;
        let words = sheet.words;
        let mut there = Words { insets: self.place.lines.map(|line| line + edge), ..words.clone() };
        for paragraph in &mut there.paragraphs {
            (paragraph.left, paragraph.indent, paragraph.right) = (0.0, 0.0, 0.0);
            paragraph.bullet = Bullet::None;
        }
        let (spaces, others) = sheet.spaces(&there);
        let is_across = words.direction == Direction::Across;
        for (index, (e, paragraph)) in
            body.elements_mut().filter(|e| e.name == "a:p").zip(&words.paragraphs).enumerate()
        {
            let (space, count) = (spaces[index], sheet.lines[index].len());
            let asides = self.asides[index].at(edge);
            let is_other = others.contains(&index);
            let is_justified = paragraph.align == Align::Justify && count > 1;
            let is_whole = count < 2 || !is_other && asides.others.abs() < self.sizes[index] * TINY;
            if !is_across || asides.sign.is_none() && (is_whole || is_justified) {
                spell_out(e, paragraph);
                set_style(e, paragraph, space, Vec::new());
                if is_other && is_justified {
                    keep_together(e, &paragraph.text(), &sheet.ends[index], google::largest(paragraph));
                }
                if is_across && count == 1 {
                    put_spaces(e, paragraph, asides.first, space);
                }
            } else {
                *e = line_by_line(e, sheet, index, &asides, space);
            }
            let style = e.need("a:pPr", &["a:pPr", "a:r"]);
            style.unset("lvl");
            ["marL", "marR", "indent"].iter().for_each(|name| style.set(name, 0));
            style.remove_any(&["a:buChar", "a:buAutoNum", "a:buBlip", "a:buNone"]);
            style.put(Element::new("a:buNone"), &PARAGRAPH_ORDER);
        }
        let Some(stack) = &self.stack else { return words.anchor };
        // The space above the next paragraph takes the place of empty ones.
        let mut paragraphs = words.paragraphs.iter();
        body.children.retain(|node| {
            !matches!(node, Node::Element(e) if e.name == "a:p") || paragraphs.next().is_none_or(|own| !is_empty(own))
        });
        let way = stack.way(self.place, edge, self.free(edge));
        stack.write(body, way.line.as_ref().map_or(0.0, |line| if line.is_above { line.space } else { 0.0 }));
        if let Some(SmallLine { is_above, size, space }) = way.line {
            let is_text = |node: &Node| matches!(node, Node::Element(e) if e.name == "a:p");
            let first = body.children.iter().position(is_text).filter(|_| is_above);
            let line = small_line(size, if is_above { 0.0 } else { space });
            body.children.insert(first.unwrap_or(body.children.len()), Node::Element(line));
        }
        way.anchor
    }
}

/// How far lines have to be moved to the right from where they would be. Less than nothing means to
/// the left.
#[derive(Clone)]
struct Asides {
    align: Align,
    first: f64,
    others: f64,
    /// A sign and its style, how far it has to be moved, and how wide it is.
    sign: Option<(String, Style, f64, f64)>,
}

impl Asides {
    /// For a text right next to the lines around its cell.
    fn new(sheet: &Sheet, index: usize, lines: [f64; 4]) -> Asides {
        let paragraph = &sheet.words.paragraphs[index];
        let [left, _, right, _] = sheet.words.insets;
        let (left, right) = (left - lines[0], right + paragraph.right - lines[2]);
        let begin = left + paragraph.left;
        let align = paragraph.align;
        let mut asides = match align {
            Align::Left | Align::Justify => {
                Asides { align, first: begin + paragraph.indent, others: begin, sign: None }
            }
            Align::Center => {
                let aside = begin - right;
                Asides { align, first: aside + paragraph.indent, others: aside, sign: None }
            }
            Align::Right => Asides { align, first: -right, others: -right, sign: None },
        };
        if let Some(sign) = sheet.layout.sign(index).filter(|_| align == Align::Left) {
            let style = bullet_style(paragraph, google::first_style(paragraph));
            let (text, _) = plain_sign(sign.text, style.latin.as_deref().unwrap_or_default());
            let there = even(paragraph);
            let usual = google::first_style(&there);
            let style = Style { latin: usual.latin.clone(), size: usual.size, symbol: None, ..style };
            let width = width(&text, &style_there(&style), false);
            asides.first = begin + sign.more;
            asides.sign = Some((text, style, left + sign.x, width));
        }
        asides
    }

    /// The same for a text at this distance.
    fn at(&self, edge: f64) -> Asides {
        let more = match self.align {
            Align::Left | Align::Justify => -edge,
            Align::Center => 0.0,
            Align::Right => edge,
        };
        let mut asides = self.clone();
        asides.first += more;
        asides.others += more;
        asides.sign.iter_mut().for_each(|sign| sign.2 += more);
        asides
    }

    /// How bad it is that spaces cannot move the lines exactly to their places, and that some need any.
    fn cost(&self, size: f64) -> f64 {
        let miss = |aside: f64| {
            // Spaces at the end of a line move it to the left, but not if it begins at the left.
            let is_possible = match self.align {
                Align::Left | Align::Justify => aside >= 0.0,
                Align::Center => true,
                Align::Right => aside <= 0.0,
            };
            let share = aside.abs() / size;
            // There is a space for nearly every width, but not for the smallest ones.
            let missed = if !is_possible || share < TINY { share } else { (0.1 - share).max(0.02) };
            missed * size * if self.align == Align::Center { 0.5 } else { 1.0 }
        };
        let sign = self.sign.as_ref().map_or(0.0, |sign| miss(sign.2));
        let is_moved = self.others.abs() >= size * TINY;
        (miss(self.first) + sign).max(miss(self.others)).powi(2) + if is_moved { 0.02 } else { 0.0 }
    }
}

/// The lines of a paragraph with line breaks between them, and spaces where they begin or end.
fn line_by_line(e: &Element, sheet: &Sheet, index: usize, asides: &Asides, space: f64) -> Element {
    let paragraph = &sheet.words.paragraphs[index];
    let text = paragraph.text();
    let mut whole = e.clone();
    whole.children.retain(|node| matches!(node, Node::Element(e) if e.name == "a:pPr"));
    let mut start = 0;
    let breaks = &sheet.layout.breaks()[index];
    // Letters that do not stand for themselves cannot be taken apart.
    let ends = if breaks.last() == Some(&text.len()) { breaks.as_slice() } else { &[text.len()] };
    for (line, end) in ends.iter().enumerate() {
        let seen = start + text[start..*end].trim_end_matches([' ', '\n']).len();
        let (mut e, own) = cut(e, paragraph, start..seen);
        set_style(&mut e, &own, space, Vec::new());
        if let Some((text, style, aside, width)) = asides.sign.as_ref().filter(|_| line == 0) {
            let mut sign = build(r#"<a:r><a:rPr lang="en-US"/><a:t/></a:r>"#);
            let spacing = written_space(space * style.size);
            sign.child_mut("a:rPr").into_iter().for_each(|place| spell_style(place, &Style { spacing, ..named_there(style) }));
            sign.child_mut("a:t").into_iter().for_each(|place| place.set_text(text));
            let before = spaces_for(aside / style.size, space).1 * style.size;
            let gap = asides.first - before - width - spacing * text.chars().count() as f64;
            let runs = [some_spaces(*aside, &own, space), Some(sign), some_spaces(gap.max(style.size * 0.1), &own, space)];
            let first = usize::from(e.child("a:pPr").is_some());
            let runs: Vec<Node> = runs.into_iter().flatten().map(Node::Element).collect();
            e.children.splice(first..first, runs);
        } else {
            put_spaces(&mut e, &own, if line == 0 { asides.first } else { asides.others }, space);
        }
        if line == 0 {
            whole.children = e.children.iter().filter(|node| matches!(node, Node::Element(e) if e.name == "a:pPr")).cloned().collect();
        } else {
            let look = e.child("a:r").and_then(|run| run.child("a:rPr")).cloned();
            let mut line_break = Element::new("a:br");
            look.into_iter().for_each(|look| line_break.push(look));
            whole.push(line_break);
        }
        let about = ["a:pPr", "a:endParaRPr"];
        let runs = e.children.into_iter().filter(|node| matches!(node, Node::Element(e) if !about.contains(&e.name.as_str())));
        whole.children.extend(runs);
        start = *end;
    }
    whole
}

/// The paragraphs of a cell below each other, without empty ones. All sizes are in points.
struct Stack {
    all: Vec<Lines>,
    /// The room above each of them.
    gaps: Vec<f64>,
    /// The height of all together.
    height: f64,
    /// How high they are for Canva when it asks if a row is high enough.
    needed: f64,
    pixel: f64,
}

/// How a text gets to its place in a cell.
struct Way {
    anchor: Anchor,
    line: Option<SmallLine>,
    /// How far the text is still off.
    error: f64,
}

/// A line that nobody sees above or below a text, which moves it down or up.
struct SmallLine {
    is_above: bool,
    size: f64,
    /// The space between both.
    space: f64,
}

impl Stack {
    fn new(sheet: &Sheet, scale: f64) -> Option<Stack> {
        let pixel = PIXEL / scale;
        let paragraphs = &sheet.words.paragraphs;
        let kept: Vec<usize> = (0..paragraphs.len()).filter(|index| !is_empty(&paragraphs[*index])).collect();
        let own = kept.iter().map(|index| Lines::new(&paragraphs[*index], &sheet.lines[*index], pixel));
        let mut all = own.collect::<Option<Vec<Lines>>>()?;
        make_room(&mut all);
        let start = all.first().map(|lines| lines.first - lines.baseline)?;
        let mut y = start;
        let gaps = all.iter().enumerate().map(|(index, lines)| {
            let gap = if index == 0 { 0.0 } else { (lines.first - lines.baseline - y).max(0.0).round() };
            let gap = gap.min(lines.size * MOST_SPACE);
            y += gap + lines.all;
            gap * pixel
        });
        let gaps: Vec<f64> = gaps.collect();
        let counts = needed_lines(sheet);
        let needed = kept.iter().map(|index| {
            let lines = &sheet.lines[*index];
            let more = counts[*index].saturating_sub(lines.len()) as f64;
            lines.iter().map(|line| line.size).sum::<f64>() + lines.last().map_or(0.0, |line| line.size * more)
        });
        Some(Stack { gaps, height: (y - start) * pixel, needed: needed.sum::<f64>() * 1.2, all, pixel })
    }

    /// The room that is left before a row has to grow. It only grows by whole points.
    fn free(&self, place: &Place, edge: f64) -> f64 {
        place.shape.frame.h - (self.needed + 2.0 * edge - 0.01).ceil()
    }

    fn way(&self, place: &Place, edge: f64, free: f64) -> Way {
        let (first, last) = (&self.all[0], &self.all[self.all.len() - 1]);
        let points = |pixels: f64| pixels * self.pixel;
        let (start, end) = ((points(first.height), points(first.size)), (points(last.end.0), points(last.end.1)));
        // All of this is about the middle of the first line. The line below the text is as far away.
        let between = self.height - (start.0 + end.0) / 2.0;
        let here = points(first.first - first.baseline + first.height / 2.0);
        let error = |anchor: Anchor| {
            here - match anchor {
                Anchor::Top => place.lines[1] + edge + HALF * start.1,
                Anchor::Middle => (place.shape.frame.h - between + HALF * (start.1 - end.1)) / 2.0,
                Anchor::Bottom => place.shape.frame.h - place.lines[3] - edge - HALF * end.1 - between,
            }
        };
        // Without enough room, texts at the top and at the bottom are moved in some other way.
        let least = 2.0 * edge + place.lines[1] + place.lines[3] + HALF * (start.1 + end.1) + between;
        let missing = (least - place.shape.frame.h).max(0.0);
        let off = |anchor: Anchor| error(anchor).abs() + match anchor {
            Anchor::Top => missing,
            Anchor::Middle => 0.0,
            Anchor::Bottom => missing + VAGUE * self.pixel,
        };
        let near = NEAR * self.pixel;
        let anchors = [place.words.anchor, Anchor::Middle, Anchor::Top, Anchor::Bottom];
        let ways = anchors.map(|anchor| Way { anchor, line: None, error: off(anchor) });
        let moved = self.with_line(error(Anchor::Middle), [start, end], free);
        // The first way that is good enough, or the best one.
        let ways = ways.into_iter().chain(moved);
        ways.min_by(|a, b| a.error.max(near).total_cmp(&b.error.max(near))).unwrap_or_else(|| unreachable!())
    }

    /// Moves a text that would be in the middle of its cell. The first and the last line have a height
    /// and a size.
    fn with_line(&self, down: f64, [start, end]: [(f64, f64); 2], free: f64) -> Option<Way> {
        let is_above = down > 0.0;
        let (height, size) = if is_above { start } else { end };
        // The line and the space together move the text by half of what they need.
        let share = 0.6 + HALF;
        let needed = down.abs() * 2.0 - height / 2.0 + HALF * size;
        // The space belongs to the lower one of both, and its letters say how large it can be.
        let own = match is_above {
            true => (needed - size * MOST_SPACE * 0.98) / share,
            false => needed / (share + MOST_SPACE * 0.98),
        };
        let own = own.ceil().max(1.0);
        if own * 1.2 > free {
            return None;
        }
        let space = ((needed - own * share) / self.pixel).round().max(0.0) * self.pixel;
        let error = (needed - own * share - space).abs() / 2.0;
        Some(Way { anchor: Anchor::Middle, line: Some(SmallLine { is_above, size: own, space }), error })
    }

    /// Writes the space between all lines. The one above the first of them is not always nothing.
    fn write(&self, body: &mut Element, above: f64) {
        let paragraphs = body.elements_mut().filter(|e| e.name == "a:p");
        for (index, ((e, lines), gap)) in paragraphs.zip(&self.all).zip(&self.gaps).enumerate() {
            google::set_gap(e, "a:lnSpc", Gap::Share(((lines.height + 0.01) / (lines.size * 1.2) * 1e5).ceil() / 1e5));
            google::set_gap(e, "a:spcBef", Gap::Points(if index == 0 { above } else { *gap }));
            google::set_gap(e, "a:spcAft", Gap::Points(0.0));
        }
    }
}

/// The room that a paragraph needs before its row gets higher.
fn needed_height(e: &Element, words: &Words, wide: f64) -> f64 {
    let pieces = e.elements().filter_map(|run| {
        let size = run.child("a:rPr").and_then(|look| look.number("sz")).map_or(18.0, |size| size / 100.0);
        let text = piece_text(run, 1)?;
        let style = Style { size, ..words.paragraphs.first()?.end.clone() };
        Some(Piece { style: of_tables(&style, &text), text })
    });
    let pieces: Vec<Piece> = pieces.collect();
    let Some(first) = pieces.first().cloned() else { return EMPTY };
    let largest = pieces.iter().map(|piece| piece.style.size).fold(0.0, f64::max);
    // Spaces with a fixed width are a bit wider there.
    let has_fixed = pieces.iter().any(|piece| piece.text.contains(|c| ('\u{2000}'..='\u{200A}').contains(&c)));
    let wide = wide - if has_fixed { FIXED * largest } else { 0.0 };
    let paragraphs = vec![Paragraph { pieces, ..plain_paragraph(first) }];
    let words = Words { paragraphs, insets: [0.0; 4], wraps: true, maker: Maker::Canva, ..words.clone() };
    let layout = render::lay_out(&words, [0.0, 0.0, wide.max(1.0), 1e6]);
    layout.breaks().first().map_or(1, Vec::len) as f64 * largest * 1.2
}

/// How many lines of each paragraph count for the height of a row.
fn needed_lines(sheet: &Sheet) -> Vec<usize> {
    let mut words = Words { maker: Maker::Canva, ..sheet.words.clone() };
    for piece in words.paragraphs.iter_mut().flat_map(|paragraph| &mut paragraph.pieces) {
        piece.style = of_tables(&piece.style, &piece.text);
    }
    render::lay_out(&words, sheet.shape.text_area).breaks().iter().map(Vec::len).collect()
}

/// The style that all letters have when Canva works out the height of rows.
fn of_tables(style: &Style, text: &str) -> Style {
    let spacing = if text.contains(is_greek_or_cyrillic) { OTHER * style.size } else { 0.0 };
    Style { bold: false, spacing, shift: 0.0, ..google::with_font(style, Some("Canva Sans")) }
}

// ---- Borders and fills ----

/// The lines between cells. Two cells can say something about the same one.
struct Borders<'a> {
    /// In each row, one more than there are columns.
    upright: Vec<Vec<Option<&'a style::Line>>>,
    /// Above each row and below the last one.
    level: Vec<Vec<Option<&'a style::Line>>>,
}

impl<'a> Borders<'a> {
    fn new(table: &'a Table) -> Borders<'a> {
        let (columns, rows) = (table.columns.len(), table.rows.len());
        let mut borders = Borders { upright: vec![vec![None; columns + 1]; rows], level: vec![vec![None; columns]; rows + 1] };
        for (y, row) in table.rows.iter().enumerate() {
            for (x, cell) in row.cells.iter().enumerate().filter(|(_, cell)| !cell.is_covered) {
                let (right, bottom) = ((x + cell.span.0).min(columns), (y + cell.span.1).min(rows));
                let [left_line, top_line, right_line, bottom_line] = cell.lines.each_ref().map(Option::as_ref);
                for row in &mut borders.upright[y..bottom] {
                    row[x] = left_line.or(row[x]);
                    row[right] = right_line.or(row[right]);
                }
                for column in x..right {
                    borders.level[y][column] = top_line.or(borders.level[y][column]);
                    borders.level[bottom][column] = bottom_line.or(borders.level[bottom][column]);
                }
            }
        }
        borders
    }

    /// How much the lines around the table need of its width and its height.
    fn around_all(&self) -> (f64, f64) {
        let widest = |lines: Vec<&Option<&style::Line>>| lines.into_iter().map(|line| wide(*line)).fold(0.0, f64::max);
        let sides = widest(self.upright.iter().flat_map(|row| row.first().into_iter().chain(row.last())).collect());
        let ends = widest(self.level.first().into_iter().chain(self.level.last()).flatten().collect());
        (sides, ends)
    }

    /// The lines around a cell, in the order of the file.
    fn around(&self, table: &Table, x: usize, y: usize) -> [(&'static str, Option<&'a style::Line>); 4] {
        let span = table.rows.get(y).and_then(|row| row.cells.get(x)).filter(|cell| !cell.is_covered).map_or((1, 1), |cell| cell.span);
        let (right, bottom) = ((x + span.0).min(table.columns.len()), (y + span.1).min(table.rows.len()));
        [
            ("a:lnL", self.upright[y][x]),
            ("a:lnR", self.upright[y][right]),
            ("a:lnT", self.level[y][x]),
            ("a:lnB", self.level[bottom][x]),
        ]
    }
}

/// How wide a line is, if it can be seen.
fn wide(line: Option<&style::Line>) -> f64 {
    line.filter(|line| line.fill.color().is_some()).map_or(0.0, |line| line.width)
}

fn write_line(name: &str, line: Option<&style::Line>, scale: f64) -> Element {
    let place = Element::new(name);
    let color = line.and_then(|line| Some((line, line.fill.color()?)));
    let Some((line, color)) = color else {
        return place.with("w", 0).add(Element::new("a:noFill"));
    };
    let dash = match line.dash.first() {
        None => "solid",
        Some(length) if *length <= 1.5 => "sysDot",
        Some(length) if *length <= 3.5 => "sysDash",
        Some(length) if *length <= 5.0 => "dash",
        Some(_) => "lgDash",
    };
    // The width does not grow with the page.
    place
        .with("w", (line.width * scale * EMU).round() as i64)
        .with("cap", "flat")
        .with("cmpd", "sng")
        .with("algn", "ctr")
        .add(solid_fill(color))
        .add(Element::new("a:prstDash").with("val", dash))
}

/// The fill of a cell, with what lies behind the whole table.
fn write_fill(own: Option<&Element>, table: &Table, x: usize, y: usize) -> Element {
    // A cell under another one looks like that one.
    let covers = |(row, column): &(usize, usize)| {
        let cell = &table.rows[*row].cells[*column];
        !cell.is_covered && (*column..*column + cell.span.0).contains(&x) && (*row..*row + cell.span.1).contains(&y)
    };
    let all = (0..=y).flat_map(|row| (0..table.rows[row].cells.len().min(x + 1)).map(move |column| (row, column)));
    let Some(cell) = all.rev().find(covers).map(|(row, column)| &table.rows[row].cells[column]) else {
        return Element::new("a:noFill");
    };
    let back = table.fill.color();
    match &cell.fill {
        Fill::Solid(color) => solid_fill(match back {
            Some(back) if color.a < 1.0 => {
                let share = color.a;
                crate::colors::Color { a: 1.0, ..back.mix(crate::colors::Color { a: 1.0, ..*color }, share) }
            }
            _ => *color,
        }),
        Fill::None | Fill::Background | Fill::Picture(_) => back.map_or_else(|| Element::new("a:noFill"), solid_fill),
        other => {
            let same = own.and_then(|own| own.child("a:gradFill")).cloned();
            same.or_else(|| other.color().map(solid_fill)).unwrap_or_else(|| Element::new("a:noFill"))
        }
    }
}
