//! Reads the shapes and pictures of old PowerPoint files.

use crate::colors::Color;
use crate::convert::{
    self, Body, Dash, Draw, Drawn, Filling, Ink, Kind, Letters, Media, Named, Paragraph, Part, Spread,
    Stroke, Thing,
};
use crate::images;
use crate::metafile;
use crate::ppt::{Page, Record, UNIT, read_text, records, wide};
use crate::scene::Frame;
use crate::shapes::EMU;
use crate::style::Tip;
use crate::words::Anchor;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;

const PICTURE_LIST: u16 = 0xF001;
const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const PICTURE: u16 = 0xF007;
const GROUP_SPACE: u16 = 0xF009;
const ABOUT: u16 = 0xF00A;
pub const PROPERTIES: u16 = 0xF00B;
const TEXT_BOX: u16 = 0xF00D;
const CHILD_PLACE: u16 = 0xF00F;
const PLACE: u16 = 0xF010;
const CLIENT_DATA: u16 = 0xF011;
const MORE_PROPERTIES: [u16; 2] = [0xF121, 0xF122];
const PLACEHOLDER: u16 = 0x0BC3;

/// The names of outlines by their old numbers. Empty ones are pictures and drawn lettering.
const NAMES: [&str; 203] = [
    "", "rect", "roundRect", "ellipse", "diamond", "triangle", "rtTriangle", "parallelogram",
    "trapezoid", "hexagon", "octagon", "plus", "star5", "rightArrow", "rightArrow", "homePlate",
    "cube", "wedgeRoundRectCallout", "star16", "arc", "line", "plaque", "can", "donut", "rect",
    "octagon", "hexagon", "rect", "rect", "rect", "rect", "rect", "straightConnector1",
    "bentConnector2", "bentConnector3", "bentConnector4", "bentConnector5", "curvedConnector2",
    "curvedConnector3", "curvedConnector4", "curvedConnector5", "callout1", "callout2", "callout3",
    "accentCallout1", "accentCallout2", "accentCallout3", "borderCallout1", "borderCallout2",
    "borderCallout3", "accentBorderCallout1", "accentBorderCallout2", "accentBorderCallout3",
    "ribbon", "ribbon2", "chevron", "pentagon", "noSmoking", "star8", "star16", "star32",
    "wedgeRectCallout", "wedgeRoundRectCallout", "wedgeEllipseCallout", "wave", "foldedCorner",
    "leftArrow", "downArrow", "upArrow", "leftRightArrow", "upDownArrow", "irregularSeal1",
    "irregularSeal2", "lightningBolt", "heart", "rect", "quadArrow", "leftArrowCallout",
    "rightArrowCallout", "upArrowCallout", "downArrowCallout", "leftRightArrowCallout",
    "upDownArrowCallout", "quadArrowCallout", "bevel", "leftBracket", "rightBracket", "leftBrace",
    "rightBrace", "leftUpArrow", "bentUpArrow", "bentArrow", "star24", "stripedRightArrow",
    "notchedRightArrow", "blockArc", "smileyFace", "verticalScroll", "horizontalScroll",
    "circularArrow", "circularArrow", "uturnArrow", "curvedRightArrow", "curvedLeftArrow",
    "curvedUpArrow", "curvedDownArrow", "cloudCallout", "ellipseRibbon", "ellipseRibbon2",
    "flowChartProcess", "flowChartDecision", "flowChartInputOutput", "flowChartPredefinedProcess",
    "flowChartInternalStorage", "flowChartDocument", "flowChartMultidocument",
    "flowChartTerminator", "flowChartPreparation", "flowChartManualInput",
    "flowChartManualOperation", "flowChartConnector", "flowChartPunchedCard",
    "flowChartPunchedTape", "flowChartSummingJunction", "flowChartOr", "flowChartCollate",
    "flowChartSort", "flowChartExtract", "flowChartMerge", "flowChartOfflineStorage",
    "flowChartOnlineStorage", "flowChartMagneticTape", "flowChartMagneticDisk",
    "flowChartMagneticDrum", "flowChartDisplay", "flowChartDelay", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "flowChartAlternateProcess", "flowChartOffpageConnector",
    "callout1", "accentCallout1", "borderCallout1", "accentBorderCallout1", "leftRightUpArrow",
    "sun", "moon", "bracketPair", "bracePair", "star4", "doubleWave", "actionButtonBlank",
    "actionButtonHome", "actionButtonHelp", "actionButtonInformation", "actionButtonForwardNext",
    "actionButtonBackPrevious", "actionButtonEnd", "actionButtonBeginning", "actionButtonReturn",
    "actionButtonDocument", "actionButtonSound", "actionButtonMovie", "rect", "rect",
];

// ---- Pictures ----

/// The pictures of a file. Only those that are used end up in the new one.
pub struct Pictures<'a> {
    list: Vec<Record<'a>>,
    data: &'a [u8],
    /// The number in the new file for each one that was asked for.
    known: RefCell<HashMap<u32, Option<usize>>>,
    media: RefCell<Vec<Media>>,
}

impl<'a> Pictures<'a> {
    pub fn new(drawings: Record<'a>, data: &'a [u8]) -> Pictures<'a> {
        let list = drawings.child(PICTURE_LIST).into_iter().flat_map(|list| list.all(PICTURE));
        Pictures { list: list.collect(), data, known: RefCell::default(), media: RefCell::default() }
    }

    /// The number begins with 1.
    fn get(&self, number: u32) -> Option<usize> {
        if let Some(known) = self.known.borrow().get(&number) {
            return *known;
        }
        let entry = self.list.get((number as usize).checked_sub(1)?)?;
        let inside = entry.data.get(36 + entry.data.get(33).copied().unwrap_or(0) as usize..);
        let place = entry.u32(28).map(|at| at as usize).filter(|at| *at < self.data.len());
        let record = place.and_then(|at| records(&self.data[at..]).next()).filter(|r| r.kind >= 0xF018);
        let record = record.or_else(|| inside.and_then(|data| records(data).next()));
        let media = record.and_then(read_picture);
        let index = media.map(|media| {
            let mut all = self.media.borrow_mut();
            all.push(media);
            all.len() - 1
        });
        self.known.borrow_mut().insert(number, index);
        index
    }

    pub fn into_media(self) -> Vec<Media> {
        self.media.into_inner()
    }
}

fn read_picture(record: Record) -> Option<Media> {
    // One or two numbers of 16 bytes come first.
    let has_two = matches!(
        record.instance,
        0x217 | 0x3D5 | 0x46B | 0x543 | 0x6E1 | 0x6E3 | 0x6E5 | 0x7A9
    );
    let data = record.data.get(if has_two { 32 } else { 16 }..)?;
    if matches!(record.kind, 0xF01A..=0xF01C) {
        let head = data.get(..34)?;
        let number = |at: usize| i32::from_le_bytes(head[at..at + 4].try_into().unwrap());
        let packed = &data[34..];
        let mut bytes = Vec::new();
        if head[32] == 0 {
            let limit = 256 << 20;
            flate2::read::ZlibDecoder::new(packed).take(limit).read_to_end(&mut bytes).ok()?;
        } else {
            bytes = packed.to_vec();
        }
        return match record.kind {
            0xF01A => Some(Media { bytes, ending: "emf", content_type: "image/x-emf" }),
            0xF01B => {
                let size = (number(20) as f64 / EMU, number(24) as f64 / EMU);
                let bytes = [metafile::placeable(size).to_vec(), bytes].concat();
                Some(Media { bytes, ending: "wmf", content_type: "image/x-wmf" })
            }
            // Pictures of old Macs.
            _ => None,
        };
    }
    let data = data.get(1..)?;
    if let Some((ending, content_type)) = images::kind(data) {
        return Some(Media { bytes: data.to_vec(), ending, content_type });
    }
    // A bitmap without the start of its file.
    let head = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    let depth = u16::from_le_bytes(data.get(14..16)?.try_into().ok()?);
    let used = data.get(32..36).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    let colors = if depth <= 8 && used == 0 { 1 << depth } else { used };
    let start = 14 + head.checked_add(colors.checked_mul(4)?)?;
    let mut bytes = b"BM".to_vec();
    bytes.extend((data.len() as u32 + 14).to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(start.to_le_bytes());
    bytes.extend(data);
    Some(Media { bytes, ending: "bmp", content_type: "image/bmp" })
}

// ---- Properties ----

/// The properties of a shape by their numbers, with data for those that need more room.
#[derive(Clone, Default)]
struct Properties<'a>(HashMap<u16, (u32, &'a [u8])>);

impl<'a> Properties<'a> {
    fn add(&mut self, record: Record<'a>) {
        let count = record.instance as usize;
        let mut rest = record.data.get(count * 6..).unwrap_or_default();
        for index in 0..count {
            let (Some(id), Some(value)) = (record.u16(index * 6), record.u32(index * 6 + 2)) else { return };
            let mut data: &[u8] = &[];
            if id & 0x8000 != 0 {
                let mut length = value as usize;
                if matches!(id & 0x3FFF, 0x145 | 0x146 | 0x197) && rest.len() >= 6 {
                    // Some files leave the head of a list out of its length.
                    let number = |at: usize| u16::from_le_bytes([rest[at], rest[at + 1]]) as usize;
                    let size = if number(4) == 0xFFF0 { 4 } else { number(4) };
                    length = length.max(6 + number(0) * size);
                }
                data = &rest[..length.min(rest.len())];
                rest = &rest[length.min(rest.len())..];
            }
            let id = id & 0x3FFF;
            let mut value = value;
            if id & 0x3F == 0x3F
                && let Some((known, _)) = self.0.get(&id)
            {
                // These are 16 switches, and the upper half says which of them are meant.
                let meant = value >> 16;
                value = (known | value) & 0xFFFF_0000 | known & 0xFFFF & !meant | value & meant;
            }
            self.0.insert(id, (value, data));
        }
    }

    fn get(&self, id: u16) -> Option<u32> {
        self.0.get(&id).map(|p| p.0)
    }

    fn data(&self, id: u16) -> Option<&'a [u8]> {
        self.0.get(&id).map(|p| p.1).filter(|data| !data.is_empty())
    }

    /// A number with 16 bits behind the point.
    fn fixed(&self, id: u16) -> Option<f64> {
        self.get(id).map(|v| v as i32 as f64 / 65_536.0)
    }

    fn points(&self, id: u16) -> Option<f64> {
        self.get(id).map(|v| v as i32 as f64 / EMU)
    }

    /// One of several switches in a number. The upper half says which ones are set at all.
    fn flag(&self, id: u16, bit: u32) -> Option<bool> {
        let value = self.get(id)?;
        (value & (bit << 16) != 0).then_some(value & bit != 0)
    }
}

/// A color of a shape. Some depend on the color of the filling.
fn ink(value: u32, page: &Page, base: Option<Ink>, alpha: f64) -> Ink {
    let [r, g, b, flags] = value.to_le_bytes();
    let ink = if flags & 0x08 != 0 {
        page.scheme.ink(r as usize)
    } else if flags & 0x10 != 0 {
        let base = base.unwrap_or(Ink::Own(Color::WHITE));
        let own = match base {
            Ink::Own(color) => color,
            Ink::Design(name, _) => {
                let names = ["bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "hlink", "folHlink"];
                page.scheme.colors[names.iter().position(|n| *n == name).unwrap_or(0)]
            }
        };
        let share = b as f32 / 255.0;
        match g & 0x0F {
            1 => Ink::Own(own.mix(Color::BLACK, 1.0 - share)),
            2 => Ink::Own(own.mix(Color::WHITE, 1.0 - share)),
            _ => base,
        }
    } else {
        Ink::Own(Color::rgb(r, g, b))
    };
    match ink {
        Ink::Own(color) => Ink::Own(Color { a: alpha as f32, ..color }),
        Ink::Design(name, _) => Ink::Design(name, alpha as f32),
    }
}

fn filling(own: &Properties, page: &Page) -> Filling {
    let color = |id: u16, usual: u32, opacity: u16, base: Option<Ink>| {
        let alpha = own.fixed(opacity).unwrap_or(1.0).clamp(0.0, 1.0);
        ink(own.get(id).unwrap_or(usual), page, base, alpha)
    };
    let front = color(0x181, 0xFF_FFFF, 0x182, None);
    let back = color(0x183, 0xFF_FFFF, 0x184, Some(front));
    let picture = |spread: Spread| {
        let index = own.get(0x186).and_then(|number| page.shared.pictures.get(number));
        index.map_or(Filling::Solid(front), |index| Filling::Picture(index, spread))
    };
    match own.get(0x180).unwrap_or(0) {
        // The pattern itself is a tiny picture. Its name is not in the file.
        1 => Filling::Pattern("pct50", front, back),
        2 => picture(Spread::Tiles((1.0, 1.0), "tl")),
        3 => picture(Spread::Whole([0.0; 4])),
        kind @ 4..=8 => {
            let mut stops: Vec<(f64, Ink)> = vec![(0.0, front), (1.0, back)];
            if let Some(list) = own.data(0x197) {
                let entries = list.get(6..).unwrap_or_default().as_chunks::<8>().0;
                let stop = |e: &[u8; 8]| {
                    let value = u32::from_le_bytes(e[..4].try_into().unwrap());
                    let at = i32::from_le_bytes(e[4..].try_into().unwrap()) as f64 / 65_536.0;
                    (at, ink(value, page, Some(front), 1.0))
                };
                if entries.len() > 1 {
                    stops = entries.iter().map(stop).collect();
                }
            }
            // The place where the colors turn back, in percent. Below zero, they are swapped.
            let focus = own.get(0x18C).unwrap_or(0) as i32 as f64 / 100.0;
            if focus.abs() >= 0.995 {
                stops.iter_mut().for_each(|stop| stop.0 = 1.0 - stop.0);
            } else if focus != 0.0 {
                let share = focus.abs();
                let there = stops.iter().map(|(at, ink)| (at * share, *ink));
                let back = stops.iter().rev().map(|(at, ink)| (1.0 - at * (1.0 - share), *ink));
                stops = there.chain(back).collect();
            }
            if focus < 0.0 && focus > -0.995 {
                stops.iter_mut().for_each(|stop| stop.0 = 1.0 - stop.0);
            }
            if matches!(kind, 5 | 6) {
                // From the middle to the outside.
                stops.iter_mut().for_each(|stop| stop.0 = 1.0 - stop.0);
                return Filling::Gradient(stops, None);
            }
            let angle = own.fixed(0x18B).unwrap_or(0.0);
            Filling::Gradient(stops, Some(270.0 + angle))
        }
        9 => Filling::None,
        _ => Filling::Solid(front),
    }
}

fn stroke(own: &Properties, page: &Page) -> Stroke {
    let alpha = own.fixed(0x1C1).unwrap_or(1.0).clamp(0.0, 1.0);
    let tip = |id: u16| match own.get(id).unwrap_or(0) {
        1 => Tip::Triangle,
        2 => Tip::Stealth,
        3 => Tip::Diamond,
        4 => Tip::Oval,
        5 => Tip::Arrow,
        _ => Tip::None,
    };
    Stroke {
        width: own.points(0x1CB).unwrap_or(0.75).max(0.0),
        ink: ink(own.get(0x1C0).unwrap_or(0), page, None, alpha),
        dash: Dash::Usual(match own.get(0x1CE).unwrap_or(0) {
            1 => "sysDash",
            2 => "sysDot",
            3 => "sysDashDot",
            4 => "sysDashDotDot",
            5 => "dot",
            6 => "dash",
            7 => "lgDash",
            8 => "dashDot",
            9 => "lgDashDot",
            10 => "lgDashDotDot",
            _ => "solid",
        }),
        start: tip(0x1D0),
        end: tip(0x1D1),
    }
}

// ---- Shapes ----

/// The background and the things in a drawing.
pub fn read(drawing: Record, page: &Page) -> (Option<Filling>, Vec<Thing>) {
    let background = drawing.all(SHAPE).find(|shape| {
        shape.child(ABOUT).and_then(|about| about.u32(4)).is_some_and(|flags| flags & 0x400 != 0)
    });
    let background = background.map(|shape| {
        let own = properties(shape, page, false);
        let is_plain = own.get(0x180).unwrap_or(0) == 0 && own.get(0x181).is_none();
        if is_plain || own.flag(0x1BF, 0x10) == Some(false) {
            return Filling::Solid(page.scheme.ink(0));
        }
        filling(&own, page)
    });
    let mut things = Vec::new();
    // The first shape of a group is the group itself.
    let group = drawing.child(GROUP).into_iter().flat_map(|group| records(group.data).skip(1));
    let mut texts = 0;
    for record in group {
        things.extend(thing(record, page, &mut texts));
    }
    (background, things)
}

fn properties<'a>(shape: Record<'a>, page: &Page<'a, '_>, has_usual: bool) -> Properties<'a> {
    let mut own = Properties::default();
    if has_usual {
        own.add(page.shared.usual);
    }
    for record in records(shape.data) {
        if record.kind == PROPERTIES || MORE_PROPERTIES.contains(&record.kind) {
            own.add(record);
        }
    }
    own
}

fn place(shape: Record) -> Option<Frame> {
    let sides = if let Some(place) = shape.child(CHILD_PLACE) {
        [place.i32(0)?, place.i32(4)?, place.i32(8)?, place.i32(12)?]
    } else {
        let place = shape.child(PLACE)?;
        // Top, left, right and bottom.
        let [top, left, right, bottom] = if place.data.len() >= 16 {
            [place.i32(0)?, place.i32(4)?, place.i32(8)?, place.i32(12)?]
        } else {
            [place.i16(0)? as i32, place.i16(2)? as i32, place.i16(4)? as i32, place.i16(6)? as i32]
        };
        [left, top, right, bottom]
    };
    let [left, top, right, bottom] = sides.map(|v| v as f64 / UNIT);
    Some(Frame {
        x: left.min(right),
        y: top.min(bottom),
        w: (right - left).abs(),
        h: (bottom - top).abs(),
        ..Frame::default()
    })
}

fn thing(record: Record, page: &Page, texts: &mut usize) -> Option<Thing> {
    let is_group = record.kind == GROUP;
    let shape = match record.kind {
        SHAPE => record,
        GROUP => record.child(SHAPE)?,
        _ => return None,
    };
    let about = shape.child(ABOUT)?;
    let flags = about.u32(4)?;
    // Deleted, or the background.
    if flags & 0x408 != 0 {
        return None;
    }
    let number = about.instance as usize;
    let client = shape.child(CLIENT_DATA);
    let holder = client.and_then(|c| c.child(PLACEHOLDER)).and_then(|p| p.data.get(4)).copied();
    // Placeholders on slides leave out what they have from the master.
    let own = properties(shape, page, true);
    let said = properties(shape, page, false);
    let mut frame = place(shape)?;
    frame.turn = own.fixed(4).unwrap_or(0.0).rem_euclid(360.0);
    frame.flip_h = flags & 0x40 != 0;
    frame.flip_v = flags & 0x80 != 0;
    let side = frame.turn.rem_euclid(180.0);
    if side > 45.0 && side <= 135.0 {
        // The place is the one of the shape on its side.
        let (x, y) = frame.center();
        (frame.w, frame.h) = (frame.h, frame.w);
        (frame.x, frame.y) = (x - frame.w / 2.0, y - frame.h / 2.0);
    }
    let text = |id: u16| own.data(id).map(wide).unwrap_or_default();
    let mut thing = Thing { name: text(0x380), description: text(0x381), frame, ..Thing::default() };

    if is_group {
        let space = shape.child(GROUP_SPACE)?;
        let side = |at: usize| space.i32(at).map(|v| v as f64 / UNIT);
        let (left, top, right, bottom) = (side(0)?, side(4)?, side(8)?, side(12)?);
        let things = records(record.data).skip(1).filter_map(|r| self::thing(r, page, texts)).collect();
        thing.kind = Kind::Group([left, top, right - left, bottom - top], things);
        return Some(thing);
    }

    let picture = own.get(0x104).filter(|n| *n > 0).and_then(|number| page.shared.pictures.get(number));
    let is_line = number == 20 || (32..=40).contains(&number);
    if let Some(index) = picture {
        let crop = [0x102, 0x100, 0x103, 0x101].map(|id| own.fixed(id).unwrap_or(0.0));
        thing.kind = Kind::Picture(index, crop);
    } else if is_line {
        thing.kind = Kind::Line;
    }
    let is_picture = matches!(thing.kind, Kind::Picture(..));

    thing.outline = match drawn(&own) {
        Some(drawn) if number == 0 || number >= NAMES.len() => Err(drawn),
        _ => {
            let adjust = |index: u16| own.get(0x146 + index).map(|v| v as i32 as f64);
            Ok(outline(number, &adjust, &mut thing.frame))
        }
    };
    let words = shape.child(TEXT_BOX).and_then(|text| read_text(text, client, page));
    let holder = holder.filter(|_| !is_picture).and_then(|id| placeholder(id, page.is_master, texts));
    // Files from even older versions only say what kind of text it is.
    let holder = holder.or_else(|| match words.as_ref().filter(|_| !page.is_master)?.0 {
        0 => Some(("title", 0)),
        1 => placeholder(14, false, texts),
        _ => None,
    });
    let is_inherited = holder.is_some() && !page.is_master;
    let is_text_box = number == 202 && holder.is_none();
    // Only drawn shapes have a filling and a line without being told so.
    let looks = if holder.is_some() || is_picture || is_text_box { &said } else { &own };
    let is_filled = looks.flag(0x1BF, 0x10);
    if !is_line {
        thing.fill = match is_filled {
            None if holder.is_some() || is_picture => None,
            None if is_text_box => Some(Filling::None),
            Some(false) => Some(Filling::None),
            _ => Some(filling(&own, page)),
        };
    }
    thing.line = match looks.flag(0x1FF, 0x8) {
        None if holder.is_some() => None,
        None if is_picture || is_text_box => Some(None),
        Some(false) => Some(None),
        _ => Some(Some(stroke(&own, page))),
    };
    if looks.flag(0x23F, 0x2) == Some(true) && (is_filled != Some(false) || is_picture) {
        let alpha = own.fixed(0x204).unwrap_or(1.0).clamp(0.0, 1.0);
        let color = ink(own.get(0x201).unwrap_or(0x80_8080), page, None, alpha);
        let offset = (own.points(0x205).unwrap_or(2.0), own.points(0x206).unwrap_or(2.0));
        thing.shadow = Some((color, offset, 0.0));
    }

    if !is_line && !is_picture {
        thing.body = Some(body(&said, is_inherited, words.map(|w| w.1)));
    }
    if (136..=175).contains(&number) {
        lettering(&mut thing, &own);
    }
    thing.is_text_box = is_text_box;
    if thing.is_text_box && thing.body.as_ref().is_none_or(|b| b.paragraphs.iter().all(|p| p.runs.is_empty()))
        && thing.fill == Some(Filling::None)
        && thing.line == Some(None)
    {
        // An empty box that nobody can see.
        return None;
    }
    if let Some(holder) = holder {
        // A placeholder without a word on a slide is still there, ready for text.
        thing.placeholder = Some(holder);
    }
    Some(thing)
}

/// Which placeholder a shape is, by its old number.
fn placeholder(id: u8, is_master: bool, texts: &mut usize) -> Option<(&'static str, usize)> {
    Some(match id {
        1 | 13 | 17 => ("title", 0),
        3 | 15 => ("ctrTitle", 0),
        4 | 16 => ("subTitle", 1),
        2 if is_master => ("body", 1),
        2 | 14 | 18..=26 => {
            *texts += 1;
            // The numbers 10 to 12 belong to the footers.
            ("body", if *texts < 10 { *texts } else { *texts + 10 })
        }
        7 => ("dt", 10),
        9 => ("ftr", 11),
        8 => ("sldNum", 12),
        6 | 12 => ("notes", 1),
        _ => return None,
    })
}

fn body(looks: &Properties, is_inherited: bool, text: Option<Vec<Paragraph>>) -> Body {
    let anchor = looks.get(0x87).or((!is_inherited).then_some(0));
    let mut paragraphs = text.unwrap_or_default();
    if let [only] = &paragraphs[..]
        && only.runs.is_empty()
        && is_inherited
    {
        paragraphs.clear();
    }
    Body {
        insets: [0x81, 0x82, 0x83, 0x84].map(|id| looks.points(id)),
        anchor: anchor.map(|anchor| match anchor % 3 {
            _ if anchor > 5 => Anchor::Top,
            1 => Anchor::Middle,
            2 => Anchor::Bottom,
            _ => Anchor::Top,
        }),
        is_centered: matches!(anchor, Some(3..=5)),
        wraps: looks.get(0x85).map(|wrap| wrap != 2),
        grows: looks.flag(0xBF, 0x2) == Some(true),
        shrinks: false,
        direction: match looks.get(0x88) {
            Some(1 | 5) => Some("eaVert"),
            Some(2) => Some("vert270"),
            Some(3) => Some("vert"),
            _ => None,
        },
        paragraphs,
    }
}

fn lettering(thing: &mut Thing, own: &Properties) {
    let Some(text) = own.data(0xC0).map(wide) else { return };
    let lines = text.split(['\r', '\n']).filter(|line| !line.is_empty());
    let lines: Vec<String> = lines.map(str::to_owned).collect();
    let letters = Letters {
        latin: own.data(0xC5).map(wide).filter(|name| !name.is_empty()),
        bold: Some(own.flag(0xFF, 0x20) == Some(true)),
        ..Letters::default()
    };
    convert::lettering(thing, &lines, letters);
}

/// The new name of an outline, and its values in the new way of counting. The old values are
/// numbered from 1.
pub fn outline(
    number: usize,
    adjust: &dyn Fn(u16) -> Option<f64>,
    frame: &mut Frame,
) -> Named {
    let name = NAMES.get(number).copied().filter(|name| !name.is_empty()).unwrap_or("rect");
    let value = |index: u16, usual: f64| adjust(index).unwrap_or(usual) / 21_600.0;
    let least = frame.w.min(frame.h).max(1.0);
    // The new values count from the shorter side.
    let (wide, high) = (frame.w / least, frame.h / least);
    let all = 100_000.0;
    let has_own = adjust(1).is_some() || adjust(2).is_some();
    let one = |v: f64| vec![("adj", v * all)];
    let two = |a: f64, b: f64| vec![("adj1", a * all), ("adj2", b * all)];
    let values = match name {
        "trapezoid" => {
            // The old one stands on its short side.
            frame.flip_v = !frame.flip_v;
            one(value(1, 5400.0) * wide)
        }
        "rightArrow" => two(1.0 - 2.0 * value(2, 5400.0), (1.0 - value(1, 16_200.0)) * wide),
        "leftArrow" => two(1.0 - 2.0 * value(2, 5400.0), value(1, 5400.0) * wide),
        "downArrow" => two(1.0 - 2.0 * value(2, 5400.0), (1.0 - value(1, 16_200.0)) * high),
        "upArrow" => two(1.0 - 2.0 * value(2, 5400.0), value(1, 5400.0) * high),
        "leftRightArrow" => two(1.0 - 2.0 * value(2, 5400.0), value(1, 4320.0) * wide),
        "upDownArrow" => two(1.0 - 2.0 * value(1, 5400.0), value(2, 4320.0) * high),
        "homePlate" | "chevron" => one((1.0 - value(1, 16_200.0)) * wide),
        "parallelogram" => one(value(1, 5400.0) * wide),
        "hexagon" => vec![("adj", value(1, 5400.0) * wide * all), ("vf", 115_470.0)],
        "can" => one(value(1, 5400.0) * high),
        "donut" | "bevel" => one(value(1, if name == "donut" { 5400.0 } else { 2700.0 }) * wide),
        "wedgeRectCallout" | "wedgeRoundRectCallout" | "wedgeEllipseCallout" | "cloudCallout" => {
            let mut values = two(value(1, 1350.0) - 0.5, value(2, 25_920.0) - 0.5);
            if name == "wedgeRoundRectCallout" {
                values.push(("adj3", 16_667.0));
            }
            values
        }
        "blockArc" if has_own => {
            let angle = adjust(1).map_or(180.0, |v| v / 65_536.0).rem_euclid(360.0);
            let other = (540.0 - angle).rem_euclid(360.0);
            vec![("adj1", angle * 60_000.0), ("adj2", other * 60_000.0), ("adj3", (0.5 - value(2, 5400.0)) * all)]
        }
        "arc" => {
            let angle = |index: u16, usual: f64| {
                adjust(index).map_or(usual, |v| v / 65_536.0).rem_euclid(360.0) * 60_000.0
            };
            vec![("adj1", angle(1, 270.0)), ("adj2", angle(2, 0.0))]
        }
        _ if !has_own => Vec::new(),
        "roundRect" | "triangle" | "octagon" | "plus" | "cube" | "sun" | "moon" | "bracketPair"
        | "bracePair" | "plaque" => one(value(1, 5400.0)),
        "foldedCorner" => one(1.0 - value(1, 18_900.0)),
        "leftBracket" | "rightBracket" => one(value(1, 1800.0) * high),
        "star4" | "star8" | "star16" | "star24" | "star32" => one(0.5 - value(1, 2700.0)),
        "bentConnector3" | "curvedConnector3" => vec![("adj1", value(1, 10_800.0) * all)],
        _ => Vec::new(),
    };
    (name, values)
}

/// An outline drawn by hand.
fn drawn(own: &Properties) -> Option<Drawn> {
    let side = |id: u16, usual: i32| own.get(id).map_or(usual, |v| v as i32) as f64;
    let (left, top) = (side(0x140, 0), side(0x141, 0));
    let (width, height) = (side(0x142, 21_600) - left, side(0x143, 21_600) - top);
    let list = own.data(0x145)?;
    let is_small = list.get(4..6)? == [0xF0, 0xFF] || list.get(4..6)? == [4, 0];
    let points: Vec<(f64, f64)> = if is_small {
        let number = |a: u8, b: u8| i16::from_le_bytes([a, b]) as f64;
        list[6..].as_chunks::<4>().0.iter().map(|p| (number(p[0], p[1]), number(p[2], p[3]))).collect()
    } else {
        let number = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as f64;
        list[6..].as_chunks::<8>().0.iter().map(|p| (number(&p[..4]), number(&p[4..]))).collect()
    };
    let mut points = points.into_iter().map(|(x, y)| (x - left, y - top));
    let mut parts = Vec::new();
    let mut steps = Vec::new();
    let can_fill = own.flag(0x1BF, 0x10) != Some(false);
    let (mut is_filled, mut has_line) = (can_fill, true);
    match own.data(0x146).and_then(|data| data.get(6..)) {
        Some(segments) => {
            for segment in segments.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)) {
                let count = (segment & 0x1FFF) as usize;
                match segment >> 13 {
                    0 => {
                        for _ in 0..count.max(1) {
                            let Some((x, y)) = points.next() else { break };
                            steps.push(Draw::Line(x, y));
                        }
                    }
                    1 => {
                        for _ in 0..count.max(1) {
                            let (Some(a), Some(b), Some(c)) = (points.next(), points.next(), points.next())
                            else {
                                break;
                            };
                            steps.push(Draw::Curve([a, b, c]));
                        }
                    }
                    2 => steps.extend(points.next().map(|(x, y)| Draw::Move(x, y))),
                    3 => steps.push(Draw::Close),
                    4 => {
                        let steps = std::mem::take(&mut steps);
                        parts.push(Part { steps, is_filled, has_line });
                        (is_filled, has_line) = (can_fill, true);
                    }
                    // Others draw with formulas, or say what this part does not have.
                    _ => match segment >> 8 & 0x1F {
                        10 => is_filled = false,
                        11 => has_line = false,
                        _ => {}
                    },
                }
            }
        }
        None => {
            steps.extend(points.next().map(|(x, y)| Draw::Move(x, y)));
            steps.extend(points.map(|(x, y)| Draw::Line(x, y)));
        }
    }
    parts.push(Part { steps, is_filled, has_line });
    parts.retain(|part| !part.steps.is_empty());
    let is_usable = !parts.is_empty() && (width > 0.0 || height > 0.0);
    is_usable.then_some(Drawn { width, height, parts })
}
