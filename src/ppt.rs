//! Reads presentations from PowerPoint 97 to 2003 (.ppt), and turns them into new ones.
//!
//! Such a file is a long list of records, each with a number for its kind. Many contain other
//! records. This file finds slides, masters and texts, and `ppt_shapes` reads what is on them.

use crate::blank::Theme;
use crate::colors::Color;
use crate::convert::{
    self, Body, Filling, Found, Ink, Layout, Letters, Levels, Lines, Mark, Master, Paragraph, Run,
    Slide, Thing,
};
use crate::deck::Deck;
use crate::numbers;
use crate::package::{Problem, damaged};
use crate::ppt_shapes::{self, Pictures};
use crate::scene::Frame;
use crate::words::{Align, Gap};
use std::collections::HashMap;
use std::io::{Cursor, Read};

/// Lengths are in 576ths of an inch.
pub const UNIT: f64 = 8.0;

const DOCUMENT: u16 = 0x03E8;
const DOCUMENT_ATOM: u16 = 0x03E9;
const SLIDE: u16 = 0x03EE;
const SLIDE_ATOM: u16 = 0x03EF;
const NOTES: u16 = 0x03F0;
const ENVIRONMENT: u16 = 0x03F2;
const SLIDE_PLACE: u16 = 0x03F3;
const MAIN_MASTER: u16 = 0x03F8;
const SHOW_INFO: u16 = 0x03F9;
const DRAWINGS: u16 = 0x040B;
const DRAWING: u16 = 0x040C;
const LINKS: u16 = 0x0409;
const FONTS: u16 = 0x07D5;
const COLORS: u16 = 0x07F0;
const OUTLINE_TEXT: u16 = 0x0F9E;
const TEXT_HEADER: u16 = 0x0F9F;
const TEXT_CHARS: u16 = 0x0FA0;
const TEXT_STYLE: u16 = 0x0FA1;
const MASTER_STYLE: u16 = 0x0FA3;
const TEXT_RULER: u16 = 0x0FA6;
const TEXT_BYTES: u16 = 0x0FA8;
const FONT: u16 = 0x0FB7;
const STRING: u16 = 0x0FBA;
const LINK: u16 = 0x0FD7;
const FOOTERS: u16 = 0x0FD9;
const LINK_PLACE: u16 = 0x0FDF;
const LIST: u16 = 0x0FF0;
const CLICK: u16 = 0x0FF2;
const EDIT: u16 = 0x0FF5;
const TAGS: u16 = 0x1388;
const TAG: u16 = 0x138A;
const TAG_DATA: u16 = 0x138B;
const NUMBERS: u16 = 0x0FAC;
const OUTLINE_NUMBERS: u16 = 0x0FAE;
const PLACES: u16 = 0x1772;

#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    pub kind: u16,
    pub instance: u16,
    pub data: &'a [u8],
}

/// The records in a row, up to the first damaged one.
pub fn records(data: &[u8]) -> impl Iterator<Item = Record<'_>> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (record, length) = record_at(rest, 0)?;
        rest = &rest[length..];
        Some(record)
    })
}

/// The record at a place, and its length with the header.
fn record_at(data: &[u8], at: usize) -> Option<(Record<'_>, usize)> {
    let head = data.get(at..at + 8)?;
    let instance = u16::from_le_bytes([head[0], head[1]]) >> 4;
    let kind = u16::from_le_bytes([head[2], head[3]]);
    let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let end = (at + 8).saturating_add(length).min(data.len());
    Some((Record { kind, instance, data: &data[at + 8..end] }, end - at))
}

impl<'a> Record<'a> {
    pub fn all(self, kind: u16) -> impl Iterator<Item = Record<'a>> {
        records(self.data).filter(move |record| record.kind == kind)
    }

    pub fn child(self, kind: u16) -> Option<Record<'a>> {
        self.all(kind).next()
    }

    pub fn u16(self, at: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.data.get(at..at + 2)?.try_into().ok()?))
    }

    pub fn i16(self, at: usize) -> Option<i16> {
        self.u16(at).map(|v| v as i16)
    }

    pub fn u32(self, at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.data.get(at..at + 4)?.try_into().ok()?))
    }

    pub fn i32(self, at: usize) -> Option<i32> {
        self.u32(at).map(|v| v as i32)
    }
}

/// Text with two bytes for each letter, up to the first zero.
pub fn wide(data: &[u8]) -> String {
    let units = data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b));
    let units: Vec<u16> = units.take_while(|u| *u != 0).collect();
    String::from_utf16_lossy(&units)
}

/// What all slides share.
pub struct Shared<'a> {
    pub fonts: Vec<String>,
    /// Addresses on the web by their numbers.
    links: HashMap<u32, String>,
    outline_numbers: Vec<(u32, u32, Numbers)>,
    pub pictures: Pictures<'a>,
    /// The properties of shapes that say nothing themselves.
    pub usual: Record<'a>,
}

/// The eight colors of a slide: background, text, shadow, title, fill, accent and two for links.
#[derive(Clone, PartialEq)]
pub struct Scheme {
    pub colors: [Color; 8],
    /// Whether these are the colors of the master, which the new file knows by name.
    is_design: bool,
}

impl Scheme {
    fn read(container: Record) -> Option<Scheme> {
        let atom = container.all(COLORS).find(|record| record.instance == 1)?;
        let mut colors = [Color::BLACK; 8];
        for (color, bytes) in colors.iter_mut().zip(atom.data.as_chunks::<4>().0) {
            *color = Color::rgb(bytes[0], bytes[1], bytes[2]);
        }
        Some(Scheme { colors, is_design: true })
    }

    pub fn ink(&self, index: usize) -> Ink {
        const NAMES: [&str; 8] = ["bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "hlink", "folHlink"];
        let index = index.min(7);
        if self.is_design { Ink::Design(NAMES[index], 1.0) } else { Ink::Own(self.colors[index]) }
    }

    /// Reads a color in a text.
    fn text_ink(&self, value: u32) -> Option<Ink> {
        let [r, g, b, index] = value.to_le_bytes();
        match index {
            0..=7 => Some(self.ink(index as usize)),
            0xFE => Some(Ink::Own(Color::rgb(r, g, b))),
            _ => None,
        }
    }
}

/// A slide or master in the list of the document, with the texts that are kept there.
struct Listed<'a> {
    place: u32,
    id: u32,
    texts: Vec<Vec<Record<'a>>>,
}

/// The styles of a master by the kind of text.
#[derive(Clone, Default)]
pub struct TextStyles {
    levels: HashMap<u16, Levels>,
}

impl TextStyles {
    pub fn of(&self, kind: u16) -> Levels {
        self.levels.get(&kind).cloned().unwrap_or_default()
    }

    /// The style of a level, which half-size and centered texts take from the usual ones.
    fn level(&self, kind: u16, level: usize) -> (Lines, Letters) {
        let base = match kind {
            5 | 7 | 8 => 1,
            6 => 0,
            other => other,
        };
        let find = |kind: u16| self.levels.get(&kind).and_then(|l| l.get(level)).cloned();
        find(kind).filter(|_| kind == base).or_else(|| find(base)).unwrap_or_default()
    }
}

/// What a reader of shapes needs to know about the slide.
pub struct Page<'a, 'b> {
    pub shared: &'b Shared<'a>,
    pub scheme: &'b Scheme,
    pub styles: &'b TextStyles,
    /// The number by which the document knows the slide.
    id: u32,
    texts: &'b [Vec<Record<'a>>],
    pub is_master: bool,
    footers: Footers,
}

pub fn read(bytes: &[u8]) -> Result<Deck, Problem> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(damaged)?;
    let mut stream = |name: &str| -> Option<Vec<u8>> {
        let mut data = Vec::new();
        file.open_stream(name).ok()?.read_to_end(&mut data).ok()?;
        Some(data)
    };
    let main = stream("PowerPoint Document").ok_or(Problem::Unknown)?;
    let user = stream("Current User").unwrap_or_default();
    let pictures = stream("Pictures").unwrap_or_default();
    if user.get(12..16) == Some(&0xF3D1_C4DF_u32.to_le_bytes()) {
        return Err(Problem::Locked);
    }
    let start = user.get(16..20).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let (places, document) = find_places(&main, start)?;
    let at = |place: u32| record_at(&main, *places.get(&place)?).map(|(record, _)| record);
    let last = || records(&main).filter(|r| r.kind == DOCUMENT).last();
    let document = at(document).filter(|r| r.kind == DOCUMENT).or_else(last).ok_or(Problem::Unknown)?;
    let found = convert_document(document, &at, &pictures);
    if found.slides.is_empty() && !listed(document, 0).is_empty() {
        return Err(Problem::Damaged("its slides cannot be found".to_owned()));
    }
    Ok(convert::write(&found))
}

/// Where the parts of the document are. Every time a file was saved, some parts were written
/// again, and the last ones count.
fn find_places(main: &[u8], start: Option<usize>) -> Result<(HashMap<u32, usize>, u32), Problem> {
    let mut places = HashMap::new();
    let mut document = None;
    let mut add = |list: Record| {
        let mut at = 0;
        while let Some(head) = list.u32(at) {
            at += 4;
            for index in 0..head >> 20 {
                let Some(place) = list.u32(at) else { return };
                places.entry((head & 0xF_FFFF) + index).or_insert(place as usize);
                at += 4;
            }
        }
    };
    // From the last edit back to the first one.
    let mut next = start;
    let mut count = 0;
    let mut is_whole = false;
    while let Some(place) = next.filter(|_| count < 10_000) {
        is_whole = false;
        let edit = record_at(main, place).map(|r| r.0).filter(|r| r.kind == EDIT);
        let Some(edit) = edit else { break };
        if edit.data.len() >= 32 {
            return Err(Problem::Locked);
        }
        let list = edit.u32(12).and_then(|at| record_at(main, at as usize));
        let Some((list, _)) = list.filter(|(list, _)| list.kind == PLACES) else { break };
        add(list);
        document = document.or(edit.u32(16));
        next = edit.u32(8).map(|at| at as usize).filter(|at| *at != 0);
        count += 1;
        is_whole = next.is_none();
    }
    if !is_whole {
        // The chain is broken, so take whatever lists there are.
        let all: Vec<Record> = records(main).collect();
        all.iter().rev().filter(|r| r.kind == PLACES).for_each(|list| add(*list));
        let last = || all.iter().rev().find(|r| r.kind == EDIT).and_then(|edit| edit.u32(16));
        document = document.or_else(last);
    }
    Ok((places, document.unwrap_or(1)))
}

fn listed<'a>(document: Record<'a>, instance: u16) -> Vec<Listed<'a>> {
    let mut all: Vec<Listed> = Vec::new();
    let list = document.all(LIST).find(|record| record.instance == instance);
    for record in list.into_iter().flat_map(|list| records(list.data)) {
        match (record.kind, all.last_mut()) {
            (SLIDE_PLACE, _) => all.push(Listed {
                place: record.u32(0).unwrap_or(0),
                id: record.u32(12).unwrap_or(0),
                texts: Vec::new(),
            }),
            (TEXT_HEADER, Some(slide)) => slide.texts.push(vec![record]),
            (_, Some(slide)) => slide.texts.last_mut().into_iter().for_each(|text| text.push(record)),
            _ => {}
        }
    }
    all
}

fn convert_document<'a>(
    document: Record<'a>,
    at: &dyn Fn(u32) -> Option<Record<'a>>,
    pictures: &'a [u8],
) -> Found {
    let atom = document.child(DOCUMENT_ATOM);
    let side = |place| atom.and_then(|a| a.i32(place)).filter(|v| *v > 0).map(|v| v as f64 / UNIT);
    let size = (side(0).unwrap_or(720.0), side(4).unwrap_or(540.0));
    let environment = document.child(ENVIRONMENT);
    let fonts = environment.and_then(|e| e.child(FONTS));
    let fonts = fonts.into_iter().flat_map(|list| list.all(FONT));
    let empty = Record { kind: 0, instance: 0, data: &[] };
    let drawings = document.child(DRAWINGS).and_then(|d| records(d.data).next()).unwrap_or(empty);
    let shared = Shared {
        fonts: fonts.map(|font| wide(font.data.get(..64).unwrap_or(font.data))).collect(),
        links: links(document),
        outline_numbers: outline_numbers(document),
        pictures: Pictures::new(drawings, pictures),
        usual: drawings.child(ppt_shapes::PROPERTIES).unwrap_or(empty),
    };

    let mut found = Found { size, ..Found::default() };
    // The number of a master or title master, and where it went.
    let mut layouts: HashMap<u32, (usize, Option<usize>)> = HashMap::new();
    let mut looks: Vec<(Scheme, TextStyles)> = Vec::new();
    let mut footers_of: Vec<Vec<Thing>> = Vec::new();
    let all_masters = listed(document, 1);
    let is_main = |listed: &&Listed| at(listed.place).is_some_and(|r| r.kind == MAIN_MASTER);
    for entry in all_masters.iter().filter(is_main) {
        let Some(record) = at(entry.place) else { continue };
        let scheme = Scheme::read(record).unwrap_or(Scheme {
            colors: [Color::WHITE, Color::BLACK, Color::BLACK, Color::BLACK, Color::BLACK, Color::BLACK, Color::BLACK, Color::BLACK],
            is_design: true,
        });
        let mut styles = TextStyles::default();
        for style in record.all(MASTER_STYLE) {
            styles.levels.insert(style.instance, master_levels(style, &shared, &scheme));
        }
        if let Some(style) = environment.and_then(|e| e.all(MASTER_STYLE).find(|s| s.instance == 4)) {
            styles.levels.entry(4).or_insert_with(|| master_levels(style, &shared, &scheme));
        }
        let page = Page {
            shared: &shared,
            scheme: &scheme,
            styles: &styles,
            id: entry.id,
            texts: &entry.texts,
            is_master: true,
            footers: Footers::default(),
        };
        let (background, things) = page_content(record, &page);
        layouts.insert(entry.id, (found.masters.len(), None));
        let mut master = Master {
            theme: theme(&scheme, &styles),
            background: background.unwrap_or(Filling::Solid(Ink::Design("bg1", 1.0))),
            title_style: styles.of(0),
            text_style: styles.of(1),
            other_style: styles.of(4),
            layouts: Vec::new(),
            things: things.clone(),
        };
        let place = |kind: &str| {
            let thing = things.iter().find(|t| t.placeholder.is_some_and(|p| p.0 == kind));
            thing.map(|t| t.frame)
        };
        let (w, h) = size;
        let usual = |x: f64, y: f64, ww: f64, hh: f64| Frame { x: x * w, y: y * h, w: ww * w, h: hh * h, ..Frame::default() };
        let text = place("body").unwrap_or(usual(0.05, 0.25, 0.9, 0.6));
        master.layouts = convert::usual_layouts(usual(0.075, 0.31, 0.85, 0.21), usual(0.15, 0.57, 0.7, 0.26), text);
        master.layouts[0].title_style = styles.of(6);
        master.layouts[0].text_style = styles.of(5);
        found.masters.push(master);
        let is_footer = |t: &&Thing| t.placeholder.is_some_and(|p| matches!(p.0, "dt" | "ftr" | "sldNum"));
        footers_of.push(things.iter().filter(is_footer).cloned().collect());
        looks.push((scheme, styles));
    }
    if found.masters.is_empty() {
        return found;
    }
    // Masters for title slides become layouts of the master they belong to.
    for entry in &all_masters {
        let Some(record) = at(entry.place).filter(|r| r.kind == SLIDE) else { continue };
        let Some(atom) = record.child(SLIDE_ATOM) else { continue };
        let parent = atom.u32(12).and_then(|id| layouts.get(&id)).map_or(0, |known| known.0);
        let (own_scheme, styles) = (scheme_of(record, &atom, &looks[parent].0), &looks[parent].1);
        let page = Page {
            shared: &shared,
            scheme: &own_scheme,
            styles,
            id: entry.id,
            texts: &entry.texts,
            is_master: true,
            footers: Footers::default(),
        };
        let (background, things) = page_content(record, &page);
        let flags = atom.u16(20).unwrap_or(7);
        let master = &mut found.masters[parent];
        layouts.insert(entry.id, (parent, Some(master.layouts.len())));
        let (title_style, text_style) =
            (master.layouts[0].title_style.clone(), master.layouts[0].text_style.clone());
        master.layouts.push(Layout {
            name: "Title Slide 2".to_owned(),
            kind: "title",
            background: background.filter(|_| flags & 4 == 0),
            shows_master: flags & 1 != 0,
            things,
            title_style,
            text_style,
        });
    }

    let notes: HashMap<u32, Record> = listed(document, 2)
        .iter()
        .filter_map(|entry| at(entry.place).filter(|r| r.kind == NOTES).map(|r| (entry.id, r)))
        .collect();
    let common_footers =
        document.all(FOOTERS).find(|r| r.instance == 3).map(Footers::read).unwrap_or_default();
    for entry in listed(document, 0) {
        let Some(record) = at(entry.place).filter(|r| r.kind == SLIDE) else { continue };
        let Some(atom) = record.child(SLIDE_ATOM) else { continue };
        let known = atom.u32(12).and_then(|id| layouts.get(&id)).copied().unwrap_or((0, None));
        let (scheme, styles) = (scheme_of(record, &atom, &looks[known.0].0), &looks[known.0].1);
        let footers = record.child(FOOTERS).map(Footers::read).unwrap_or(common_footers.clone());
        let page = Page {
            shared: &shared,
            scheme: &scheme,
            styles,
            id: entry.id,
            texts: &entry.texts,
            is_master: false,
            footers: footers.clone(),
        };
        let (background, mut things) = page_content(record, &page);
        let flags = atom.u16(20).unwrap_or(7);
        let has = |things: &[Thing], kind: &str| {
            things.iter().any(|t| t.placeholder.is_some_and(|p| p.0 == kind))
        };
        for thing in &footers_of[known.0] {
            let kind = thing.placeholder.map_or("", |p| p.0);
            if footers.has(kind) && !has(&things, kind) {
                let mut thing = thing.clone();
                footers.fill(&mut thing);
                things.push(thing);
            }
        }
        let bodies = things.iter().filter(|t| t.placeholder.is_some_and(|p| p.0 == "body")).count();
        let layout = known.1.unwrap_or(match (has(&things, "title"), bodies) {
            _ if has(&things, "ctrTitle") || has(&things, "subTitle") => 0,
            (_, 1) => 1,
            (_, 2..) => 2,
            (true, 0) => 3,
            (false, 0) => 4,
        });
        let info = record.child(SHOW_INFO).and_then(|info| info.u16(10)).unwrap_or(0);
        let notes = atom.u32(16).and_then(|id| notes.get(&id));
        found.slides.push(Slide {
            layout: (known.0, layout),
            background: background.filter(|_| flags & 4 == 0),
            shows_master: flags & 1 != 0,
            is_hidden: info & 4 != 0,
            things,
            notes: notes.map(|record| notes_text(*record, &page)).unwrap_or_default(),
        });
    }
    found.text_style = looks[0].1.of(4);
    found.media = shared.pictures.into_media();
    found
}

/// The colors of a slide, which are those of the master unless it has its own.
fn scheme_of(slide: Record, atom: &Record, master: &Scheme) -> Scheme {
    let follows = atom.u16(20).unwrap_or(7) & 2 != 0;
    match Scheme::read(slide) {
        Some(own) if !follows && own.colors != master.colors => Scheme { is_design: false, ..own },
        _ => master.clone(),
    }
}

fn page_content(container: Record, page: &Page) -> (Option<Filling>, Vec<Thing>) {
    let drawing = container.child(DRAWING).and_then(|d| records(d.data).next());
    drawing.map(|drawing| ppt_shapes::read(drawing, page)).unwrap_or_default()
}

fn notes_text(notes: Record, page: &Page) -> String {
    let (_, things) = page_content(notes, page);
    let body = things.iter().find(|t| t.placeholder.is_some_and(|p| p.0 == "notes"));
    let paragraphs = body.and_then(|t| t.body.as_ref()).map(|b| &b.paragraphs[..]).unwrap_or_default();
    let line = |p: &Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
    paragraphs.iter().map(line).collect::<Vec<_>>().join("\n")
}

fn theme(scheme: &Scheme, styles: &TextStyles) -> Theme {
    let [background, text, shadow, title, fill, accent, link, visited] = scheme.colors;
    let mixed = [link, visited, fill.mix(Color::WHITE, 0.4), accent.mix(Color::BLACK, 0.25)];
    let colors = [
        text, background, title, shadow, fill, accent, mixed[0], mixed[1], mixed[2], mixed[3], link,
        visited,
    ];
    let font = |kind: u16| {
        let letters = styles.of(kind).first().map(|level| level.1.clone()).unwrap_or_default();
        (letters.latin.unwrap_or("Arial".to_owned()), letters.asian.unwrap_or_default())
    };
    Theme {
        name: "Converted".to_owned(),
        colors: colors.map(Color::hex),
        heading_font: font(0),
        text_font: font(1),
    }
}

fn links(document: Record) -> HashMap<u32, String> {
    const NUMBER: u16 = 0x0FD3;
    let list = document.child(LINKS).into_iter().flat_map(|list| list.all(LINK));
    list.filter_map(|link| {
        let id = link.child(NUMBER)?.u32(0)?;
        let target = link.all(STRING).find(|text| text.instance == 1)?;
        let address = wide(target.data);
        // Links to places in the presentation have no address that means something elsewhere.
        address.contains("://").then_some((id, address)).or_else(|| {
            let mail = wide(target.data);
            mail.starts_with("mailto:").then_some((id, mail))
        })
    })
    .collect()
}

// ---- Footers ----

/// Which of date, footer and slide number are shown, and their texts.
#[derive(Clone, Default)]
struct Footers {
    flags: u16,
    date: String,
    footer: String,
}

impl Footers {
    fn read(record: Record) -> Footers {
        const FLAGS: u16 = 0x0FDA;
        let text = |instance: u16| {
            let found = record.all(STRING).find(|text| text.instance == instance);
            found.map(|text| wide(text.data)).unwrap_or_default()
        };
        let flags = record.child(FLAGS).and_then(|flags| flags.u16(2)).unwrap_or(0);
        Footers { flags, date: text(0), footer: text(2) }
    }

    fn has(&self, kind: &str) -> bool {
        match kind {
            "dt" => self.flags & 1 != 0 && (self.flags & 2 != 0 || !self.date.is_empty()),
            "ftr" => self.flags & 0x20 != 0 && !self.footer.is_empty(),
            "sldNum" => self.flags & 8 != 0,
            _ => false,
        }
    }

    fn fill(&self, thing: &mut Thing) {
        let kind = thing.placeholder.map_or("", |p| p.0);
        let body = thing.body.get_or_insert_with(Body::default);
        let first = body.paragraphs.first().cloned().unwrap_or_default();
        let letters = first.runs.first().map(|run| run.letters.clone()).unwrap_or_default();
        let has_field = body.paragraphs.iter().flat_map(|p| &p.runs).any(|run| run.field.is_some());
        let (text, field) = match kind {
            // The number can stand between other words.
            "sldNum" if has_field => return,
            "sldNum" => ("\u{2039}#\u{203A}".to_owned(), Some("slidenum")),
            "dt" if self.flags & 2 != 0 => (numbers::today(), Some("datetime1")),
            "dt" => (self.date.clone(), None),
            _ => (self.footer.clone(), None),
        };
        let run = Run { text, letters, field, link: None };
        body.paragraphs = vec![Paragraph { runs: vec![run], ..first }];
    }
}

// ---- Text ----

/// Reads what is said about paragraphs and letters, one value after the other.
struct Values<'a> {
    data: &'a [u8],
    at: usize,
}

impl Values<'_> {
    fn u16(&mut self) -> Option<u16> {
        let bytes = self.data.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(u16::from_le_bytes(bytes.try_into().ok()?))
    }

    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes = self.data.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
}

/// What a file says about the sign before a paragraph.
#[derive(Clone, Default)]
struct Sign {
    is_on: Option<bool>,
    sign: Option<char>,
    font: Option<String>,
}

fn read_lines(values: &mut Values, shared: &Shared, scheme: &Scheme) -> Option<(Lines, Sign)> {
    let mask = values.u32()?;
    let has = |bit: u32| mask & bit != 0;
    let mut lines = Lines::default();
    let mut sign = Sign::default();
    let mut flags = 0;
    if has(0xF) {
        flags = values.u16()?;
        sign.is_on = has(1).then_some(flags & 1 != 0);
    }
    if has(0x80) {
        sign.sign = char::from_u32(values.u16()? as u32).filter(|c| !c.is_control());
    }
    if has(0x10) {
        let font = values.u16()? as usize;
        sign.font = shared.fonts.get(font).cloned().filter(|_| flags & 2 != 0 || !has(2));
    }
    if has(0x40) {
        let size = values.i16()? as f64;
        let size = if size < 0.0 { Gap::Points(-size) } else { Gap::Share(size / 100.0) };
        lines.mark_size = (flags & 8 != 0 || !has(8)).then_some(size);
    }
    if has(0x20) {
        let ink = scheme.text_ink(values.u32()?);
        lines.mark_ink = ink.filter(|_| flags & 4 != 0 || !has(4));
    }
    if has(0x800) {
        lines.align = Some(match values.u16()? {
            1 => Align::Center,
            2 => Align::Right,
            3..=6 => Align::Justify,
            _ => Align::Left,
        });
    }
    let gap = |value: i16| match value {
        0.. => Gap::Share(value as f64 / 100.0),
        _ => Gap::Points(-value as f64 / UNIT),
    };
    if has(0x1000) {
        lines.line = Some(gap(values.i16()?));
    }
    if has(0x2000) {
        lines.before = Some(gap(values.i16()?));
    }
    if has(0x4000) {
        lines.after = Some(gap(values.i16()?));
    }
    if has(0x100) {
        lines.left = Some(values.i16()? as f64 / UNIT);
    }
    if has(0x400) {
        // Here, both are measured from the edge.
        lines.indent = Some(values.i16()? as f64 / UNIT - lines.left.unwrap_or(0.0));
    }
    if has(0x8000) {
        values.i16()?;
    }
    if has(0x10_0000) {
        lines.tabs = read_tabs(values)?;
    }
    for bit in [0x1_0000, 0xE_0000, 0x20_0000] {
        if has(bit) {
            values.u16()?;
        }
    }
    Some((lines, sign))
}

fn read_tabs(values: &mut Values) -> Option<Vec<(f64, Align)>> {
    let count = values.u16()?;
    let mut tabs = Vec::new();
    for _ in 0..count {
        let at = values.i16()? as f64 / UNIT;
        let align = match values.u16()? {
            1 => Align::Center,
            2 => Align::Right,
            3 => Align::Justify,
            _ => Align::Left,
        };
        tabs.push((at, align));
    }
    Some(tabs)
}

/// What a file says about letters.
#[derive(Clone, Default)]
struct Look {
    letters: Letters,
    /// The font for signs that no usual font has.
    symbols: Option<String>,
    /// The number of what a later version has added.
    more: usize,
}

fn read_letters(values: &mut Values, shared: &Shared, scheme: &Scheme) -> Option<Look> {
    let mask = values.u32()?;
    let has = |bit: u32| mask & bit != 0;
    let mut letters = Letters::default();
    let mut more = 0;
    if has(0xFFFF) {
        let flags = values.u16()?;
        more = (flags >> 10 & 0xF) as usize;
        let flag = |bit: u16| has(bit as u32).then_some(flags & bit != 0);
        (letters.bold, letters.italic, letters.underline) = (flag(1), flag(2), flag(4));
    }
    let font = |index: u16| shared.fonts.get(index as usize).cloned().filter(|name| !name.is_empty());
    if has(0x1_0000) {
        letters.latin = font(values.u16()?);
    }
    if has(0x10_0000) {
        values.u32()?;
    }
    if has(0x20_0000) {
        letters.asian = font(values.u16()?);
    }
    if has(0x40_0000) {
        values.u16()?;
    }
    let symbols = if has(0x80_0000) { font(values.u16()?) } else { None };
    if has(0x2_0000) {
        letters.size = Some(values.u16()? as f64).filter(|size| (1.0..=4000.0).contains(size));
    }
    if has(0x4_0000) {
        letters.ink = scheme.text_ink(values.u32()?);
    }
    if has(0x8_0000) {
        letters.shift = Some(values.i16()? as f64 / 100.0);
    }
    Some(Look { letters, symbols, more })
}

fn mark(sign: &Sign, usual: Option<&Mark>) -> Option<Mark> {
    if sign.is_on.is_none() && sign.sign.is_none() && sign.font.is_none() {
        return None;
    }
    let is_on = sign.is_on.unwrap_or(!matches!(usual, None | Some(Mark::None)));
    if !is_on {
        return Some(Mark::None);
    }
    let (known, known_font) = match usual {
        Some(Mark::Sign(sign, font)) => (*sign, font.clone()),
        _ => ('\u{2022}', None),
    };
    // Hardly any computer has this font any more, but its signs are in other ones.
    if let (Some(sign), Some(font)) = (sign.sign, &sign.font)
        && ["monotype sorts", "zapfdingbats", "zapf dingbats"].contains(&font.to_lowercase().as_str())
    {
        return Some(Mark::Sign(dingbat(sign), None));
    }
    // A font belongs to its sign.
    let font = if sign.sign.is_some() { sign.font.clone() } else { sign.font.clone().or(known_font) };
    Some(Mark::Sign(sign.sign.unwrap_or(known), font))
}

/// The usual number of a sign in the font of ornaments that old printers had.
fn dingbat(sign: char) -> char {
    let number = sign as u32 & 0xFF;
    char::from_u32(match number {
        0x25 => 0x260E,
        0x2A => 0x261B,
        0x2B => 0x261E,
        0x48 => 0x2605,
        0x6C => 0x25CF,
        0x6E => 0x25A0,
        0x73 => 0x25B2,
        0x74 => 0x25BC,
        0x75 => 0x25C6,
        0x77 => 0x25D7,
        0x21..=0x7E => 0x26E0 + number,
        _ => 0x2022,
    })
    .unwrap_or('\u{2022}')
}

/// Takes what is missing from the level above.
fn with_lines(own: Lines, last: &Lines) -> Lines {
    Lines {
        align: own.align.or(last.align),
        left: own.left.or(last.left),
        indent: own.indent.or(last.indent),
        line: own.line.or(last.line),
        before: own.before.or(last.before),
        after: own.after.or(last.after),
        mark: own.mark.or(last.mark.clone()),
        mark_ink: own.mark_ink.or(last.mark_ink),
        mark_size: own.mark_size.or(last.mark_size),
        tabs: own.tabs,
    }
}

fn with_letters(own: Letters, last: &Letters) -> Letters {
    Letters {
        size: own.size.or(last.size),
        bold: own.bold.or(last.bold),
        italic: own.italic.or(last.italic),
        underline: own.underline.or(last.underline),
        ink: own.ink.or(last.ink),
        latin: own.latin.or(last.latin.clone()),
        asian: own.asian.or(last.asian.clone()),
        ..own
    }
}

fn master_levels(style: Record, shared: &Shared, scheme: &Scheme) -> Levels {
    let mut values = Values { data: style.data, at: 0 };
    let mut levels = Levels::new();
    let count = values.u16().unwrap_or(0);
    for _ in 0..count.min(5) {
        if style.instance >= 5 && values.u16().is_none() {
            break;
        }
        let Some((mut lines, sign)) = read_lines(&mut values, shared, scheme) else { break };
        let Some(letters) = read_letters(&mut values, shared, scheme) else { break };
        let last = levels.last().cloned().unwrap_or_default();
        lines.mark = mark(&sign, last.0.mark.as_ref());
        levels.push((with_lines(lines, &last.0), with_letters(letters.letters, &last.1)));
    }
    // The other levels look like the last one.
    while let Some(last) = levels.last().cloned().filter(|_| levels.len() < 9 && style.instance < 5) {
        levels.push(last);
    }
    levels
}

/// Reads the text of a shape, from the shape itself or from the list of the document.
pub fn read_text(text_box: Record, client: Option<Record>, page: &Page) -> Option<(u16, Vec<Paragraph>)> {
    let own: Vec<Record> = records(text_box.data).collect();
    let outside = own.iter().find(|r| r.kind == OUTLINE_TEXT).and_then(|r| r.u32(0));
    let list = outside.and_then(|index| page.texts.get(index as usize));
    let list: Vec<Record> = list.cloned().unwrap_or(own.clone());
    let kind = list.iter().find(|r| r.kind == TEXT_HEADER).and_then(|r| r.u32(0)).unwrap_or(4) as u16;
    let units: Vec<u16> = list
        .iter()
        .find_map(|record| match record.kind {
            TEXT_CHARS => {
                Some(record.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
            }
            TEXT_BYTES => Some(record.data.iter().map(|b| *b as u16).collect()),
            _ => None,
        })
        .unwrap_or_default();

    let length = units.len();
    let (mut line_runs, mut letter_runs) = (Vec::new(), Vec::new());
    if let Some(style) = list.iter().find(|r| r.kind == TEXT_STYLE) {
        let mut values = Values { data: style.data, at: 0 };
        let mut end = 0;
        while end <= length {
            let Some(count) = values.u32() else { break };
            let Some(level) = values.u16() else { break };
            let Some((lines, sign)) = read_lines(&mut values, page.shared, page.scheme) else { break };
            end += count.max(1) as usize;
            line_runs.push((end, level.min(8) as usize, lines, sign));
        }
        end = 0;
        while end <= length {
            let Some(count) = values.u32() else { break };
            let Some(look) = read_letters(&mut values, page.shared, page.scheme) else { break };
            end += count.max(1) as usize;
            letter_runs.push((end, look));
        }
    }
    let numbers = client.and_then(newer).and_then(|data| data.child(NUMBERS)).map(read_numbers);
    let numbers = numbers.or_else(|| {
        let known = page.shared.outline_numbers.iter().find(|n| (n.0, n.1) == (page.id, kind as u32));
        known.map(|known| known.2.clone())
    });
    let numbers = numbers.unwrap_or_default();
    let ruler = own.iter().chain(&list).find(|r| r.kind == TEXT_RULER).and_then(|r| read_ruler(*r));

    // Single letters that stand for something else, and the parts that are links.
    let mut fields: HashMap<usize, (&'static str, String)> = HashMap::new();
    let mut links: Vec<(usize, usize, String)> = Vec::new();
    let mut link = None;
    for record in own.iter().chain(list.iter().filter(|_| outside.is_some())) {
        let place = record.i32(0).unwrap_or(0).max(0) as usize;
        match record.kind {
            0x0FD8 => {
                fields.insert(place, ("slidenum", "\u{2039}#\u{203A}".to_owned()));
            }
            0x0FF7 | 0x1015 => {
                fields.insert(place, ("datetime1", numbers::today()));
            }
            0x0FF8 => {
                fields.insert(place, ("", page.footers.date.clone()));
            }
            0x0FFA => {
                fields.insert(place, ("", page.footers.footer.clone()));
            }
            CLICK if record.instance == 0 => {
                const ACTION: u16 = 0x0FF3;
                let id = record.child(ACTION).and_then(|action| action.u32(4));
                link = id.and_then(|id| page.shared.links.get(&id)).cloned();
            }
            LINK_PLACE => {
                if let (Some(address), Some(end)) = (link.take(), record.u32(4)) {
                    links.push((place, end as usize, address));
                }
            }
            _ => {}
        }
    }

    let mut paragraphs = Vec::new();
    let mut start = 0;
    while start <= length {
        let end = units[start..].iter().position(|u| *u == 0x0D).map_or(length, |i| start + i);
        let known = line_runs.iter().find(|run| start < run.0).or(line_runs.last());
        let (level, mut lines, sign) =
            known.map(|run| (run.1, run.2.clone(), run.3.clone())).unwrap_or_default();
        let usual = page.styles.level(kind, level);
        lines.mark = mark(&sign, usual.0.mark.as_ref());
        let more = letter_runs.iter().find(|run| start < run.0).or(letter_runs.last()).map(|run| run.1.more);
        if let Some(Some((kind, first))) = more.and_then(|more| numbers.get(more))
            && start < end
            && lines.mark != Some(Mark::None)
        {
            lines.mark = Some(Mark::Number(kind, *first));
        }
        if let Some((margins, tabs)) = &ruler {
            if let Some((Some(left), indent)) = margins.get(level) {
                lines.left = lines.left.or(Some(*left));
                lines.indent = lines.indent.or(indent.map(|indent| indent - left));
            }
            if lines.tabs.is_empty() {
                lines.tabs = tabs.clone();
            }
        }
        let mut paragraph = Paragraph { level, lines, ..Paragraph::default() };
        let letters_at = |at: usize, is_link: bool| {
            let run = letter_runs.iter().find(|run| at < run.0).or(letter_runs.last());
            let Look { mut letters, symbols, .. } = run.map(|run| run.1.clone()).unwrap_or_default();
            if units.get(at).is_some_and(|unit| (0xF000..=0xF0FF).contains(unit)) {
                letters.latin = symbols.or(letters.latin);
            }
            if letters.ink.is_none() && !page.scheme.is_design {
                // The master has other colors than this slide.
                let index = match kind {
                    _ if is_link => 6,
                    0 | 6 => 3,
                    _ => 1,
                };
                letters.ink = Some(page.scheme.ink(index));
                letters.underline = letters.underline.or(is_link.then_some(true));
            }
            letters
        };
        let mut at = start;
        while at < end {
            if let Some((field, text)) = fields.get(&at) {
                let field = Some(*field).filter(|f| !f.is_empty());
                paragraph.runs.push(Run { text: text.clone(), letters: letters_at(at, false), field, link: None });
                at += 1;
                continue;
            }
            let link = links.iter().find(|link| (link.0..link.1).contains(&at));
            // Up to the next change of anything.
            let ends = letter_runs.iter().map(|run| run.0);
            let ends = ends.chain(fields.keys().copied()).chain(links.iter().flat_map(|l| [l.0, l.1]));
            let stop = ends.filter(|end| *end > at).min().unwrap_or(end).min(end);
            let text = String::from_utf16_lossy(&units[at..stop]).replace('\u{b}', "\n");
            paragraph.runs.push(Run {
                text,
                letters: letters_at(at, link.is_some()),
                field: None,
                link: link.map(|link| link.2.clone()),
            });
            at = stop;
        }
        paragraph.end = letters_at(end, false);
        paragraphs.push(paragraph);
        start = end + 1;
    }
    Some((kind, paragraphs))
}

/// What PowerPoint 2000 and later have added to a record.
fn newer(record: Record) -> Option<Record> {
    let tags = record.child(TAGS)?;
    let is_it = |tag: &Record| tag.child(STRING).is_some_and(|name| wide(name.data) == "___PPT9");
    tags.all(TAG).find(is_it)?.child(TAG_DATA)
}

/// The kinds of numbers before paragraphs, and the first number.
type Numbers = Vec<Option<(&'static str, usize)>>;

fn read_numbers(record: Record) -> Numbers {
    const KINDS: [&str; 30] = [
        "alphaLcPeriod", "alphaUcPeriod", "arabicParenR", "arabicPeriod", "romanLcParenBoth",
        "romanLcParenR", "romanLcPeriod", "romanUcPeriod", "alphaLcParenBoth", "alphaLcParenR",
        "alphaUcParenBoth", "alphaUcParenR", "arabicParenBoth", "arabicPlain", "romanUcParenBoth",
        "romanUcParenR", "ea1ChsPlain", "ea1ChsPeriod", "circleNumDbPlain", "circleNumWdWhitePlain",
        "circleNumWdBlackPlain", "ea1ChtPlain", "ea1ChtPeriod", "arabic1Minus", "arabic2Minus",
        "hebrew2Minus", "ea1JpnKorPlain", "ea1JpnKorPeriod", "arabicDbPlain", "arabicDbPeriod",
    ];
    let mut values = Values { data: record.data, at: 0 };
    let mut next = || {
        let mask = values.u32()?;
        if mask & 0x80_0000 != 0 {
            values.u16()?;
        }
        let is_on = if mask & 0x200_0000 != 0 { values.u16()? != 0 } else { false };
        let mut number = None;
        if mask & 0x100_0000 != 0 {
            let kind = KINDS.get(values.u16()? as usize).copied().unwrap_or("arabicPeriod");
            number = Some((kind, values.u16()?.max(1) as usize));
        }
        // Nothing here is needed about letters and languages.
        if values.u32()? & 0x10_0000 != 0 {
            values.u32()?;
        }
        let mask = values.u32()?;
        for (bit, size) in [(1, 2), (2, 2), (4, 2), (0x40, 2), (0x20, 4), (0x200, 4)] {
            values.at += if mask & bit != 0 { size } else { 0 };
        }
        Some(number.or(is_on.then_some(("arabicPeriod", 1))).filter(|_| is_on))
    };
    std::iter::from_fn(&mut next).collect()
}

/// The same for texts in the list of the document: the slide, the kind of text, and the numbers.
fn outline_numbers(document: Record) -> Vec<(u32, u32, Numbers)> {
    const ABOUT: u16 = 0x0FAF;
    let lists = newer(document).into_iter().flat_map(|data| data.all(OUTLINE_NUMBERS));
    let read = |list: Record| {
        let about = list.child(ABOUT)?;
        Some((about.u32(0)?, about.u32(4)?, read_numbers(list.child(NUMBERS)?)))
    };
    lists.filter_map(read).collect()
}

/// The margins of each level, and the places of tabs.
type Ruler = (Vec<(Option<f64>, Option<f64>)>, Vec<(f64, Align)>);

fn read_ruler(record: Record) -> Option<Ruler> {
    let mut values = Values { data: record.data, at: 0 };
    let mask = values.u32()?;
    if mask & 2 != 0 {
        values.u16()?;
    }
    if mask & 1 != 0 {
        values.u16()?;
    }
    let tabs = if mask & 4 != 0 { read_tabs(&mut values)? } else { Vec::new() };
    let mut margins = Vec::new();
    for level in 0..5 {
        let mut value = |bit: u32| (mask & (bit << level) != 0).then(|| values.i16()).flatten();
        let left = value(0x8).map(|v| v as f64 / UNIT);
        let indent = value(0x100).map(|v| v as f64 / UNIT);
        margins.push((left, indent));
    }
    Some((margins, tabs))
}
