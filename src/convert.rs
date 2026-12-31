//! Builds a presentation out of what the readers of other formats have found. They describe
//! masters and slides in simple terms, and this writes them down the way PowerPoint does.

use crate::blank::{self, GROUP, MAIN, Theme, office, part};
use crate::colors::Color;
use crate::deck::{Deck, SIDE};
use crate::edit::line_end;
use crate::package::Package;
use crate::scene::Frame;
use crate::shapes::{ANGLE, EMU};
use crate::style::Tip;
use crate::table::NO_STYLE;
use crate::typing;
use crate::words::{Align, Anchor, Gap};
use crate::xml::{Element, build};

/// A color of its own, or one of the design, such as `accent1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Own(Color),
    /// The name, and how much of it covers what is behind.
    Design(&'static str, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Filling {
    None,
    Solid(Ink),
    /// Colors with their places from 0 to 1, and an angle in degrees. Without an angle, the
    /// colors go from the middle to the outside.
    Gradient(Vec<(f64, Ink)>, Option<f64>),
    /// The number of a picture, and how it covers the shape.
    Picture(usize, Spread),
    /// The name of a pattern with its two colors.
    Pattern(&'static str, Ink, Ink),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spread {
    /// Stretched, with some space at the left, top, right and bottom as shares of the shape.
    Whole([f64; 4]),
    /// Repeated in a size of its own, beginning at a place such as `tl` for the upper left.
    Tiles((f64, f64), &'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dash {
    /// The name of a usual kind.
    Usual(&'static str),
    /// Lengths of dashes and of the spaces behind them, in widths of the line.
    Own(Vec<(f64, f64)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub ink: Ink,
    pub dash: Dash,
    pub start: Tip,
    pub end: Tip,
}

/// The look of letters. What is `None` comes from the master.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub ink: Option<Ink>,
    pub latin: Option<String>,
    pub asian: Option<String>,
    /// Raised or lowered, as a share of the size.
    pub shift: Option<f64>,
    /// More space between letters, or less, in points.
    pub spacing: Option<f64>,
    pub highlight: Option<Color>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    None,
    /// A sign and its font.
    Sign(char, Option<String>),
    /// The kind of numbers, and the first one.
    Number(&'static str, usize),
}

/// The look of a paragraph. What is `None` comes from the master.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    pub align: Option<Align>,
    /// In points. The first line begins at `left + indent`.
    pub left: Option<f64>,
    pub indent: Option<f64>,
    pub line: Option<Gap>,
    pub before: Option<Gap>,
    pub after: Option<Gap>,
    pub mark: Option<Mark>,
    pub mark_ink: Option<Ink>,
    /// As a share of the text, or in points.
    pub mark_size: Option<Gap>,
    pub tabs: Vec<(f64, Align)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    /// `\n` stands for a new line in the same paragraph.
    pub text: String,
    pub letters: Letters,
    /// The kind of a field, such as `slidenum`.
    pub field: Option<&'static str>,
    /// An address on the web.
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    pub level: usize,
    pub lines: Lines,
    pub runs: Vec<Run>,
    pub end: Letters,
}

/// The styles for all levels of an outline.
pub type Levels = Vec<(Lines, Letters)>;

/// The text of a thing. What is `None` comes from the master.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Body {
    /// Left, top, right and bottom.
    pub insets: [Option<f64>; 4],
    pub anchor: Option<Anchor>,
    pub is_centered: bool,
    pub wraps: Option<bool>,
    /// Whether the shape grows with its text.
    pub grows: bool,
    /// Whether the letters shrink if there are too many.
    pub shrinks: bool,
    /// The name of another direction, such as `vert`.
    pub direction: Option<&'static str>,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Columns and rows it covers.
    pub span: (usize, usize),
    /// Lies below another cell that covers it.
    pub is_covered: bool,
    pub fill: Filling,
    /// Left, right, top and bottom.
    pub lines: [Option<Stroke>; 4],
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Shape,
    Line,
    /// The number of a picture, and its crop: left, top, right and bottom as shares.
    Picture(usize, [f64; 4]),
    /// Things in a space of its own: left, top, width and height.
    Group([f64; 4], Vec<Thing>),
    /// The widths of columns, and rows with their heights.
    Table(Vec<f64>, Vec<(f64, Vec<Cell>)>),
}

/// The name of an outline with its values, or else a drawn one.
pub type Outline = Result<Named, Drawn>;
pub type Named = (&'static str, Vec<(&'static str, f64)>);

/// Something on a slide or master.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: Kind,
    pub name: String,
    pub description: String,
    pub frame: Frame,
    pub outline: Outline,
    /// `None` leaves it to the master.
    pub fill: Option<Filling>,
    pub line: Option<Option<Stroke>>,
    /// How much a picture covers what is behind it.
    pub opacity: f64,
    /// Color, distance to the right and down, and blur.
    pub shadow: Option<(Ink, (f64, f64), f64)>,
    pub body: Option<Body>,
    /// The kind of a placeholder, and its number among those of the slide.
    pub placeholder: Option<(&'static str, usize)>,
    pub is_text_box: bool,
}

impl Default for Thing {
    fn default() -> Thing {
        Thing {
            kind: Kind::Shape,
            name: String::new(),
            description: String::new(),
            frame: Frame::default(),
            outline: Ok(("rect", Vec::new())),
            fill: None,
            line: None,
            opacity: 1.0,
            shadow: None,
            body: None,
            placeholder: None,
            is_text_box: false,
        }
    }
}

/// A drawn outline in a space of its own size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub width: f64,
    pub height: f64,
    /// Drawn one over the other.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub steps: Vec<Draw>,
    pub is_filled: bool,
    pub has_line: bool,
}

impl Drawn {
    pub fn is_filled(&self) -> bool {
        self.parts.iter().any(|part| part.is_filled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Draw {
    Move(f64, f64),
    Line(f64, f64),
    Curve([(f64, f64); 3]),
    Close,
}

pub struct Layout {
    pub name: String,
    /// What the file format calls it, such as `title` or `obj`.
    pub kind: &'static str,
    pub background: Option<Filling>,
    pub shows_master: bool,
    pub things: Vec<Thing>,
    /// The styles of its first two placeholders.
    pub title_style: Levels,
    pub text_style: Levels,
}

pub struct Master {
    pub theme: Theme,
    pub background: Filling,
    pub things: Vec<Thing>,
    pub title_style: Levels,
    pub text_style: Levels,
    pub other_style: Levels,
    pub layouts: Vec<Layout>,
}

#[derive(Default)]
pub struct Slide {
    /// The numbers of the master and the layout there.
    pub layout: (usize, usize),
    pub background: Option<Filling>,
    pub shows_master: bool,
    pub is_hidden: bool,
    pub things: Vec<Thing>,
    pub notes: String,
}

/// A picture with its ending and type.
pub struct Media {
    pub bytes: Vec<u8>,
    pub ending: &'static str,
    pub content_type: &'static str,
}

#[derive(Default)]
pub struct Found {
    /// In points.
    pub size: (f64, f64),
    /// The style of text outside of placeholders.
    pub text_style: Levels,
    pub masters: Vec<Master>,
    pub slides: Vec<Slide>,
    pub media: Vec<Media>,
}

fn emu(points: f64) -> i64 {
    // Groups and outlines can have a space of their own with very large numbers.
    (points.clamp(-1e8, 1e8) * EMU).round() as i64
}

/// Writes one part, and the pictures and links that it needs.
struct Writer<'a> {
    package: Package,
    media: &'a [Media],
    /// The names of the media that are in the package already.
    names: Vec<Option<String>>,
    /// The part that is being written.
    part: String,
    next_id: u32,
}

/// Puts everything together.
pub fn write(found: &Found) -> Deck {
    let side = |side: f64| emu(side.clamp(SIDE.0, SIDE.1));
    let size = (side(found.size.0), side(found.size.1));
    let mut writer = Writer {
        package: Package::default(),
        media: &found.media,
        names: vec![None; found.media.len()],
        part: MAIN.to_owned(),
        next_id: 2,
    };
    let style = writer.levels("p:defaultTextStyle", &found.text_style);
    let style: String = style.elements().map(|e| String::from_utf8_lossy(&e.to_bytes()).into_owned()).map(bare).collect();
    writer.package = blank::without_masters(size, &style);
    let mut next_id = 2_147_483_648u32;
    let mut layouts = Vec::new();
    let mut masters = Element::new("p:sldMasterIdLst");
    for (index, master) in found.masters.iter().enumerate() {
        let id = next_id;
        layouts.push(writer.master(index, master, &mut next_id));
        let name = format!("ppt/slideMasters/slideMaster{}.xml", index + 1);
        let rel = writer.package.relate(MAIN, "slideMaster", &name);
        masters.push(Element::new("p:sldMasterId").with("id", id).with("r:id", rel));
    }
    if let Some(list) = writer.package.xml_mut(MAIN).and_then(|m| m.child_mut("p:sldMasterIdLst")) {
        *list = masters;
    }
    writer.package.relate(MAIN, "theme", "ppt/theme/theme1.xml");
    let mut ids = Element::new("p:sldIdLst");
    for (index, slide) in found.slides.iter().enumerate() {
        let layout = layouts.get(slide.layout.0).and_then(|l| l.get(slide.layout.1));
        let name = writer.slide(index, slide, layout.map(String::as_str).unwrap_or_default());
        let rel = writer.package.relate(MAIN, "slide", &name);
        ids.push(Element::new("p:sldId").with("id", 256 + index).with("r:id", rel));
    }
    if let Some(list) = writer.package.xml_mut(MAIN).and_then(|m| m.child_mut("p:sldIdLst")) {
        *list = ids;
    }
    let mut deck = Deck::new(writer.package).expect("it has all parts it needs");
    for (index, slide) in found.slides.iter().enumerate() {
        if !slide.notes.trim().is_empty() {
            deck.set_notes(index, &slide.notes);
        }
    }
    deck
}

/// Without the first line of a file.
fn bare(xml: String) -> String {
    xml.split_once("?>").map_or(xml.clone(), |(_, rest)| rest.trim_start().to_owned())
}

impl Writer<'_> {
    fn begin(&mut self, part: &str) {
        self.part = part.to_owned();
        self.next_id = 2;
    }

    fn master(&mut self, index: usize, master: &Master, next_id: &mut u32) -> Vec<String> {
        let name = format!("ppt/slideMasters/slideMaster{}.xml", index + 1);
        let theme = format!("ppt/theme/theme{}.xml", index + 1);
        self.package.insert_xml(&theme, blank::write_theme(&master.theme), &office("theme"));
        *next_id += 1;
        self.begin(&name);
        let slide = self.common("", Some(&master.background), &master.things);
        let mut root = part("p:sldMaster", "", "");
        root.push(slide);
        root.push(build(r#"<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>"#));
        let styles = Element::new("p:txStyles")
            .add(self.levels("p:titleStyle", &master.title_style))
            .add(self.levels("p:bodyStyle", &master.text_style))
            .add(self.levels("p:otherStyle", &master.other_style));
        self.package.insert_xml(&name, root, &office("presentationml.slideMaster"));
        let mut ids = Element::new("p:sldLayoutIdLst");
        let mut names = Vec::new();
        for layout in &master.layouts {
            let part_name = self.package.free_name("ppt/slideLayouts/slideLayout", ".xml");
            self.begin(&part_name);
            let slide = self.layout(layout);
            self.package.insert_xml(&part_name, slide, &office("presentationml.slideLayout"));
            self.package.relate(&part_name, "slideMaster", &name);
            let rel = self.package.relate(&name, "slideLayout", &part_name);
            ids.push(Element::new("p:sldLayoutId").with("id", *next_id).with("r:id", rel));
            *next_id += 1;
            names.push(part_name);
        }
        self.package.relate(&name, "theme", &theme);
        if let Some(root) = self.package.xml_mut(&name) {
            root.push(ids);
            root.push(styles);
        }
        names
    }

    fn layout(&mut self, layout: &Layout) -> Element {
        let mut slide = self.common(&layout.name, layout.background.as_ref(), &layout.things);
        // The styles go into the placeholders themselves.
        if let Some(tree) = slide.child_mut("p:spTree") {
            for shape in tree.elements_mut() {
                let kind = crate::scene::placeholder(shape).and_then(|ph| ph.attr("type")).unwrap_or("");
                let levels = match kind {
                    "title" | "ctrTitle" => &layout.title_style,
                    "body" | "subTitle" | "" => &layout.text_style,
                    _ => continue,
                };
                let list = self.levels("a:lstStyle", levels);
                if let Some(own) = shape.at_mut(&["p:txBody", "a:lstStyle"]) {
                    *own = list;
                }
            }
        }
        let mut root = part("p:sldLayout", "", "").with("type", layout.kind).with("preserve", 1);
        if !layout.shows_master {
            root.set("showMasterSp", 0);
        }
        root.push(slide);
        root.push(build("<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"));
        root
    }

    fn slide(&mut self, index: usize, slide: &Slide, layout: &str) -> String {
        let name = format!("ppt/slides/slide{}.xml", index + 1);
        self.begin(&name);
        let common = self.common("", slide.background.as_ref(), &slide.things);
        let mut root = part("p:sld", "", "");
        if !slide.shows_master {
            root.set("showMasterSp", 0);
        }
        if slide.is_hidden {
            root.set("show", 0);
        }
        root.push(common);
        root.push(build("<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"));
        self.package.insert_xml(&name, root, &office("presentationml.slide"));
        self.package.relate(&name, "slideLayout", layout);
        name
    }

    /// `p:cSld` with the background and all things.
    fn common(&mut self, name: &str, background: Option<&Filling>, things: &[Thing]) -> Element {
        let mut slide = Element::new("p:cSld");
        if !name.is_empty() {
            slide.set("name", name);
        }
        if let Some(filling) = background {
            let fill = self.filling(filling);
            let properties = Element::new("p:bgPr").add(fill).add(Element::new("a:effectLst"));
            slide.push(Element::new("p:bg").add(properties));
        }
        let mut tree = build(&format!("<p:spTree>{GROUP}</p:spTree>"));
        for thing in things {
            tree.push(self.thing(thing));
        }
        slide.add(tree)
    }

    // ---- Things ----

    fn thing(&mut self, thing: &Thing) -> Element {
        let id = self.next_id;
        self.next_id += 1;
        let about = |kind: &str, more: Element| {
            let mut identity = Element::new("p:cNvPr").with("id", id);
            let name = if thing.name.is_empty() { format!("{kind} {id}") } else { thing.name.clone() };
            identity.set("name", name);
            if !thing.description.is_empty() {
                identity.set("descr", &thing.description);
            }
            let mut own = Element::new("p:nvPr");
            if let Some((kind, index)) = thing.placeholder {
                let mut ph = Element::new("p:ph");
                if !kind.is_empty() {
                    ph.set("type", kind);
                }
                if index > 0 {
                    ph.set("idx", index);
                }
                own.push(ph);
            }
            (identity, more, own)
        };
        let wrap = |name: &str, (identity, more, own): (Element, Element, Element)| {
            Element::new(name).add(identity).add(more).add(own)
        };
        match &thing.kind {
            Kind::Shape => {
                let mut more = Element::new("p:cNvSpPr");
                if thing.is_text_box {
                    more.set("txBox", 1);
                }
                if thing.placeholder.is_some() {
                    more.push(Element::new("a:spLocks").with("noGrp", 1));
                }
                let mut shape = Element::new("p:sp").add(wrap("p:nvSpPr", about("Shape", more)));
                shape.push(self.properties(thing));
                let empty = Body::default();
                let body = self.body("p:txBody", thing.body.as_ref().unwrap_or(&empty));
                shape.push(body);
                shape
            }
            Kind::Line => {
                let about = wrap("p:nvCxnSpPr", about("Line", Element::new("p:cNvCxnSpPr")));
                Element::new("p:cxnSp").add(about).add(self.properties(thing))
            }
            Kind::Picture(picture, crop) => {
                let locks = Element::new("a:picLocks").with("noChangeAspect", 1);
                let about = wrap("p:nvPicPr", about("Picture", Element::new("p:cNvPicPr").add(locks)));
                let mut fill = Element::new("p:blipFill");
                let mut blip = Element::new("a:blip");
                if let Some(rel) = self.picture(*picture) {
                    blip.set("r:embed", rel);
                }
                if thing.opacity < 0.999 {
                    let amount = (thing.opacity.max(0.0) * 100_000.0).round() as i64;
                    blip.push(Element::new("a:alphaModFix").with("amt", amount));
                }
                fill.push(blip);
                let mut rect = Element::new("a:srcRect");
                for (side, share) in ["l", "t", "r", "b"].into_iter().zip(crop) {
                    if share.abs() > 1e-4 {
                        rect.set(side, (share.clamp(-10.0, 1.0) * 100_000.0).round() as i64);
                    }
                }
                fill.push(rect);
                fill.push(build("<a:stretch><a:fillRect/></a:stretch>"));
                Element::new("p:pic").add(about).add(fill).add(self.properties(thing))
            }
            Kind::Group(space, things) => {
                let about = wrap("p:nvGrpSpPr", about("Group", Element::new("p:cNvGrpSpPr")));
                let mut xfrm = place("a:xfrm", &thing.frame);
                xfrm.push(Element::new("a:chOff").with("x", emu(space[0])).with("y", emu(space[1])));
                xfrm.push(Element::new("a:chExt").with("cx", emu(space[2])).with("cy", emu(space[3])));
                let mut group = Element::new("p:grpSp").add(about).add(Element::new("p:grpSpPr").add(xfrm));
                for thing in things {
                    group.push(self.thing(thing));
                }
                group
            }
            Kind::Table(columns, rows) => {
                let locks = Element::new("a:graphicFrameLocks").with("noGrp", 1);
                let more = Element::new("p:cNvGraphicFramePr").add(locks);
                let about = wrap("p:nvGraphicFramePr", about("Table", more));
                let data = Element::new("a:graphicData")
                    .with("uri", "http://schemas.openxmlformats.org/drawingml/2006/table")
                    .add(self.table(columns, rows));
                Element::new("p:graphicFrame")
                    .add(about)
                    .add(place("p:xfrm", &thing.frame))
                    .add(Element::new("a:graphic").add(data))
            }
        }
    }

    fn table(&mut self, columns: &[f64], rows: &[(f64, Vec<Cell>)]) -> Element {
        let style = Element::new("a:tableStyleId").with_text(NO_STYLE);
        let mut table = Element::new("a:tbl").add(Element::new("a:tblPr").add(style));
        let mut grid = Element::new("a:tblGrid");
        for width in columns {
            grid.push(Element::new("a:gridCol").with("w", emu(*width).max(0)));
        }
        table.push(grid);
        for (y, (height, cells)) in rows.iter().enumerate() {
            let mut row = Element::new("a:tr").with("h", emu(*height).max(0));
            for (x, cell) in cells.iter().enumerate() {
                let mut e = Element::new("a:tc");
                if cell.span.1 > 1 {
                    e.set("rowSpan", cell.span.1);
                }
                if cell.span.0 > 1 {
                    e.set("gridSpan", cell.span.0);
                }
                if cell.is_covered {
                    // Below a cell in a row before, or beside one in the same row.
                    let is_beside = cells[..x].iter().enumerate().any(|(i, c)| i + c.span.0 > x);
                    e.set(if is_beside || y == 0 { "hMerge" } else { "vMerge" }, 1);
                }
                e.push(self.body("a:txBody", &cell.body));
                let mut properties = Element::new("a:tcPr");
                let names = ["marL", "marT", "marR", "marB"];
                for (name, inset) in names.into_iter().zip(cell.body.insets) {
                    if let Some(inset) = inset {
                        properties.set(name, emu(inset).max(0));
                    }
                }
                if let Some(anchor) = cell.body.anchor {
                    properties.set("anchor", anchor_name(anchor));
                }
                for (name, line) in ["a:lnL", "a:lnR", "a:lnT", "a:lnB"].into_iter().zip(&cell.lines) {
                    properties.push(self.stroke(name, line.as_ref()));
                }
                let fill = self.filling(&cell.fill);
                properties.push(fill);
                e.push(properties);
                row.push(e);
            }
            table.push(row);
        }
        table
    }

    /// `p:spPr`
    fn properties(&mut self, thing: &Thing) -> Element {
        let mut properties = Element::new("p:spPr");
        if thing.placeholder.is_some() && thing.frame == Frame::default() {
            // It takes the place that the master says.
            return properties;
        }
        properties.push(place("a:xfrm", &thing.frame));
        properties.push(match &thing.outline {
            Ok((name, values)) => {
                let mut list = Element::new("a:avLst");
                for (name, value) in values {
                    let formula = format!("val {}", value.round() as i64);
                    list.push(Element::new("a:gd").with("name", name).with("fmla", formula));
                }
                Element::new("a:prstGeom").with("prst", name).add(list)
            }
            Err(drawn) => draw(drawn),
        });
        if let Some(filling) = &thing.fill {
            let fill = self.filling(filling);
            properties.push(fill);
        }
        if let Some(line) = &thing.line {
            let line = self.stroke("a:ln", line.as_ref());
            properties.push(line);
        }
        if let Some((ink, (dx, dy), blur)) = &thing.shadow {
            let mut shadow = Element::new("a:outerShdw")
                .with("blurRad", emu(*blur).max(0))
                .with("dist", emu(dx.hypot(*dy)))
                .with("dir", (dy.atan2(*dx).to_degrees().rem_euclid(360.0) * ANGLE).round() as i64);
            shadow.set("algn", "ctr");
            shadow.set("rotWithShape", 0);
            shadow.push(color(*ink));
            properties.push(Element::new("a:effectLst").add(shadow));
        }
        properties
    }

    fn picture(&mut self, index: usize) -> Option<String> {
        let media = self.media.get(index)?;
        if self.names[index].is_none() {
            let name = self.package.free_name("ppt/media/image", &format!(".{}", media.ending));
            self.package.insert_bytes(&name, media.bytes.clone(), media.content_type);
            self.names[index] = Some(name);
        }
        let name = self.names[index].clone()?;
        let known = self.package.rels(&self.part).into_iter().find(|rel| rel.target == name);
        Some(known.map_or_else(|| self.package.relate(&self.part, "image", &name), |rel| rel.id))
    }

    fn filling(&mut self, filling: &Filling) -> Element {
        match filling {
            Filling::None => Element::new("a:noFill"),
            Filling::Solid(ink) => Element::new("a:solidFill").add(color(*ink)),
            Filling::Gradient(stops, angle) => {
                let mut list = Element::new("a:gsLst");
                let mut stops = stops.clone();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (at, ink) in stops {
                    let at = (at.clamp(0.0, 1.0) * 100_000.0).round() as i64;
                    list.push(Element::new("a:gs").with("pos", at).add(color(ink)));
                }
                let form = match angle {
                    Some(angle) => Element::new("a:lin")
                        .with("ang", (angle.rem_euclid(360.0) * ANGLE).round() as i64)
                        .with("scaled", 1),
                    None => build(r#"<a:path path="rect"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>"#),
                };
                Element::new("a:gradFill").with("rotWithShape", 1).add(list).add(form)
            }
            Filling::Picture(index, spread) => {
                let Some(rel) = self.picture(*index) else { return Element::new("a:noFill") };
                let share = |share: f64| (share.clamp(-100.0, 100.0) * 100_000.0).round() as i64;
                let form = match spread {
                    Spread::Tiles((x, y), place) => Element::new("a:tile")
                        .with("tx", 0)
                        .with("ty", 0)
                        .with("sx", share(*x))
                        .with("sy", share(*y))
                        .with("flip", "none")
                        .with("algn", place),
                    Spread::Whole(space) => {
                        let mut rect = Element::new("a:fillRect");
                        for (side, space) in ["l", "t", "r", "b"].into_iter().zip(space) {
                            if share(*space) != 0 {
                                rect.set(side, share(*space));
                            }
                        }
                        Element::new("a:stretch").add(rect)
                    }
                };
                Element::new("a:blipFill")
                    .with("rotWithShape", 1)
                    .add(Element::new("a:blip").with("r:embed", rel))
                    .add(form)
            }
            Filling::Pattern(name, front, back) => Element::new("a:pattFill")
                .with("prst", name)
                .add(Element::new("a:fgClr").add(color(*front)))
                .add(Element::new("a:bgClr").add(color(*back))),
        }
    }

    fn stroke(&mut self, name: &str, stroke: Option<&Stroke>) -> Element {
        let Some(stroke) = stroke else { return Element::new(name).add(Element::new("a:noFill")) };
        let mut line = Element::new(name).with("w", emu(stroke.width).max(0));
        line.push(Element::new("a:solidFill").add(color(stroke.ink)));
        line.push(match &stroke.dash {
            Dash::Usual(name) => Element::new("a:prstDash").with("val", name),
            Dash::Own(parts) => {
                let mut dash = Element::new("a:custDash");
                for (length, space) in parts {
                    let share = |v: f64| (v.clamp(0.0, 1000.0) * 100_000.0).round() as i64;
                    dash.push(Element::new("a:ds").with("d", share(*length)).with("sp", share(*space)));
                }
                dash
            }
        });
        if stroke.start != Tip::None {
            line.push(line_end("a:headEnd", stroke.start));
        }
        if stroke.end != Tip::None {
            line.push(line_end("a:tailEnd", stroke.end));
        }
        line
    }

    // ---- Text ----

    fn body(&mut self, name: &str, body: &Body) -> Element {
        let mut properties = Element::new("a:bodyPr");
        if name == "p:txBody" {
            if let Some(direction) = body.direction {
                properties.set("vert", direction);
            }
            if let Some(wraps) = body.wraps {
                properties.set("wrap", if wraps { "square" } else { "none" });
            }
            for (name, inset) in ["lIns", "tIns", "rIns", "bIns"].into_iter().zip(body.insets) {
                if let Some(inset) = inset {
                    properties.set(name, emu(inset));
                }
            }
            if let Some(anchor) = body.anchor {
                properties.set("anchor", anchor_name(anchor));
            }
            if body.is_centered {
                properties.set("anchorCtr", 1);
            }
            if body.grows {
                properties.push(Element::new("a:spAutoFit"));
            } else if body.shrinks {
                properties.push(Element::new("a:normAutofit"));
            }
        }
        let mut e = Element::new(name).add(properties).add(Element::new("a:lstStyle"));
        for paragraph in &body.paragraphs {
            e.push(self.paragraph(paragraph));
        }
        if body.paragraphs.is_empty() {
            e.push(Element::new("a:p"));
        }
        e
    }

    fn paragraph(&mut self, paragraph: &Paragraph) -> Element {
        let mut e = Element::new("a:p");
        let mut lines = write_lines("a:pPr", &paragraph.lines);
        if paragraph.level > 0 {
            lines.set("lvl", paragraph.level.min(8));
        }
        if !lines.attrs.is_empty() || !lines.children.is_empty() {
            e.push(lines);
        }
        for run in &paragraph.runs {
            let mut letters = write_letters("a:rPr", &run.letters);
            if let Some(address) = &run.link {
                let rel = self.package.relate_outside(&self.part, "hyperlink", address);
                let mut link = Element::new("a:hlinkClick").with("r:id", rel);
                // Only links that say nothing get the look that the design has for links.
                if run.letters.ink.is_some() || run.letters.underline.is_some() {
                    typing::keep_color(&mut link);
                    letters.set("u", if run.letters.underline == Some(true) { "sng" } else { "none" });
                }
                letters.push(link);
            }
            if let Some(kind) = run.field {
                let id = "{6E1F2C55-9E2A-4E0B-9F5B-0D6C3E3F7A11}";
                let field = Element::new("a:fld").with("id", id).with("type", kind);
                e.push(field.add(letters).add(Element::new("a:t").with_text(&run.text)));
                continue;
            }
            for (index, line) in run.text.split('\n').enumerate() {
                if index > 0 {
                    e.push(Element::new("a:br").add(letters.clone()));
                }
                if !line.is_empty() {
                    let text = Element::new("a:t").with_text(line);
                    e.push(Element::new("a:r").add(letters.clone()).add(text));
                }
            }
        }
        if paragraph.end != Letters::default() {
            e.push(write_letters("a:endParaRPr", &paragraph.end));
        }
        e
    }

    fn levels(&mut self, name: &str, levels: &Levels) -> Element {
        let mut list = Element::new(name);
        for (index, (lines, letters)) in levels.iter().take(9).enumerate() {
            // Signs are as large as the text anyway.
            let mark_size = lines.mark_size.filter(|size| *size != Gap::Share(1.0));
            let lines = &Lines { mark_size, ..lines.clone() };
            let mut level = write_lines(&format!("a:lvl{}pPr", index + 1), lines);
            level.push(write_letters("a:defRPr", letters));
            list.push(level);
        }
        list
    }
}

fn anchor_name(anchor: Anchor) -> &'static str {
    match anchor {
        Anchor::Top => "t",
        Anchor::Middle => "ctr",
        Anchor::Bottom => "b",
    }
}

fn color(ink: Ink) -> Element {
    let (mut e, alpha) = match ink {
        Ink::Own(color) => (Element::new("a:srgbClr").with("val", color.hex()), color.a),
        Ink::Design(name, alpha) => (Element::new("a:schemeClr").with("val", name), alpha),
    };
    if alpha < 0.999 {
        e.push(Element::new("a:alpha").with("val", (alpha.max(0.0) * 100_000.0).round() as i64));
    }
    e
}

fn place(name: &str, frame: &Frame) -> Element {
    let mut xfrm = Element::new(name);
    let turn = (frame.turn.rem_euclid(360.0) * ANGLE).round() as i64;
    if turn != 0 {
        xfrm.set("rot", turn);
    }
    if frame.flip_h {
        xfrm.set("flipH", 1);
    }
    if frame.flip_v {
        xfrm.set("flipV", 1);
    }
    xfrm.push(Element::new("a:off").with("x", emu(frame.x)).with("y", emu(frame.y)));
    xfrm.push(Element::new("a:ext").with("cx", emu(frame.w).max(0)).with("cy", emu(frame.h).max(0)));
    xfrm
}

fn draw(drawn: &Drawn) -> Element {
    let point = |(x, y): (f64, f64)| Element::new("a:pt").with("x", emu(x)).with("y", emu(y));
    let mut paths = Element::new("a:pathLst");
    for part in &drawn.parts {
        let mut path = Element::new("a:path")
            .with("w", emu(drawn.width).max(0))
            .with("h", emu(drawn.height).max(0));
        if !part.is_filled {
            path.set("fill", "none");
        }
        if !part.has_line {
            path.set("stroke", 0);
        }
        // Every line needs a start.
        let steps = part.steps.iter().skip_while(|step| !matches!(step, Draw::Move(..)));
        for step in steps {
            path.push(match step {
                Draw::Move(x, y) => Element::new("a:moveTo").add(point((*x, *y))),
                Draw::Line(x, y) => Element::new("a:lnTo").add(point((*x, *y))),
                Draw::Curve(points) => {
                    let mut curve = Element::new("a:cubicBezTo");
                    points.iter().for_each(|p| curve.push(point(*p)));
                    curve
                }
                Draw::Close => Element::new("a:close"),
            });
        }
        paths.push(path);
    }
    let mut geometry = Element::new("a:custGeom");
    for name in ["a:avLst", "a:gdLst", "a:ahLst", "a:cxnLst"] {
        geometry.push(Element::new(name));
    }
    geometry.push(build(r#"<a:rect l="0" t="0" r="r" b="b"/>"#));
    geometry.add(paths)
}

fn gap(name: &str, gap: Gap) -> Element {
    let inner = match gap {
        Gap::Share(share) => {
            Element::new("a:spcPct").with("val", (share.clamp(0.0, 132.0) * 100_000.0).round() as i64)
        }
        Gap::Points(points) => {
            Element::new("a:spcPts").with("val", (points.clamp(0.0, 1584.0) * 100.0).round() as i64)
        }
    };
    Element::new(name).add(inner)
}

fn write_lines(name: &str, lines: &Lines) -> Element {
    let mut e = Element::new(name);
    if let Some(left) = lines.left {
        e.set("marL", emu(left.clamp(0.0, 4000.0)));
    }
    if let Some(indent) = lines.indent {
        e.set("indent", emu(indent.clamp(-4000.0, 4000.0)));
    }
    if let Some(align) = lines.align {
        e.set("algn", align_name(align));
    }
    let gaps = [("a:lnSpc", lines.line), ("a:spcBef", lines.before), ("a:spcAft", lines.after)];
    for (name, value) in gaps {
        if let Some(value) = value {
            e.push(gap(name, value));
        }
    }
    if let Some(ink) = lines.mark_ink {
        e.push(Element::new("a:buClr").add(color(ink)));
    }
    match lines.mark_size {
        Some(Gap::Share(share)) => {
            let size = (share.clamp(0.25, 4.0) * 100_000.0).round() as i64;
            e.push(Element::new("a:buSzPct").with("val", size));
        }
        Some(Gap::Points(points)) => {
            let size = (points.clamp(1.0, 4000.0) * 100.0).round() as i64;
            e.push(Element::new("a:buSzPts").with("val", size));
        }
        None => {}
    }
    match &lines.mark {
        Some(Mark::None) => e.push(Element::new("a:buNone")),
        Some(Mark::Sign(sign, font)) => {
            if let Some(font) = font {
                e.push(Element::new("a:buFont").with("typeface", font));
            }
            e.push(Element::new("a:buChar").with("char", sign));
        }
        Some(Mark::Number(kind, first)) => {
            let mut number = Element::new("a:buAutoNum").with("type", kind);
            if *first > 1 {
                number.set("startAt", first.min(&32_767));
            }
            e.push(number);
        }
        None => {}
    }
    if !lines.tabs.is_empty() {
        let mut tabs = Element::new("a:tabLst");
        for (at, align) in lines.tabs.iter().take(32) {
            let align = if *align == Align::Justify { "dec" } else { align_name(*align) };
            tabs.push(Element::new("a:tab").with("pos", emu(*at)).with("algn", align));
        }
        e.push(tabs);
    }
    e
}

fn align_name(align: Align) -> &'static str {
    match align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
        Align::Justify => "just",
    }
}

fn write_letters(name: &str, letters: &Letters) -> Element {
    let mut e = Element::new(name);
    if let Some(size) = letters.size {
        e.set("sz", (size.clamp(1.0, 4000.0) * 100.0).round() as i64);
    }
    for (name, value) in [("b", letters.bold), ("i", letters.italic)] {
        if let Some(on) = value {
            e.set(name, on as u8);
        }
    }
    if let Some(on) = letters.underline {
        e.set("u", if on { "sng" } else { "none" });
    }
    if let Some(on) = letters.strike {
        e.set("strike", if on { "sngStrike" } else { "noStrike" });
    }
    if let Some(shift) = letters.shift {
        e.set("baseline", (shift.clamp(-1.0, 1.0) * 100_000.0).round() as i64);
    }
    if let Some(spacing) = letters.spacing {
        e.set("spc", (spacing.clamp(-4000.0, 4000.0) * 100.0).round() as i64);
    }
    if let Some(ink) = letters.ink {
        e.push(Element::new("a:solidFill").add(color(ink)));
    }
    if let Some(highlight) = letters.highlight {
        e.push(Element::new("a:highlight").add(color(Ink::Own(highlight))));
    }
    if let Some(font) = &letters.latin {
        e.push(Element::new("a:latin").with("typeface", font));
    }
    if let Some(font) = &letters.asian {
        e.push(Element::new("a:ea").with("typeface", font));
    }
    e
}

/// Lettering that is drawn in the size of its shape becomes text of about that size.
pub fn lettering(thing: &mut Thing, lines: &[String], letters: Letters) {
    let longest = lines.iter().map(|line| line.chars().count()).max().unwrap_or(1).max(1) as f64;
    let size = (thing.frame.h / lines.len().max(1) as f64 * 0.75).min(thing.frame.w / longest * 1.7);
    let ink = match thing.fill.take() {
        Some(Filling::Solid(ink)) => Some(ink),
        Some(Filling::Gradient(stops, _)) => stops.first().map(|stop| stop.1),
        _ => letters.ink,
    };
    let letters = Letters { size: Some(size.clamp(6.0, 200.0).round()), ink, ..letters };
    let paragraph = |line: &String| {
        let run = Run { text: line.clone(), letters: letters.clone(), ..Run::default() };
        let lines = Lines { align: Some(Align::Center), ..Lines::default() };
        Paragraph { lines, runs: vec![run], ..Paragraph::default() }
    };
    thing.body = Some(Body {
        insets: [Some(0.0); 4],
        anchor: Some(Anchor::Middle),
        wraps: Some(false),
        paragraphs: lines.iter().map(paragraph).collect(),
        ..Body::default()
    });
    (thing.fill, thing.line) = (Some(Filling::None), Some(None));
    thing.outline = Ok(("rect", Vec::new()));
}

/// The layouts that every converted master gets, for slides with a title and up to two texts.
/// Placeholders are at the given places: title, subtitle, and the text of the master.
pub fn usual_layouts(title: Frame, subtitle: Frame, text: Frame) -> Vec<Layout> {
    let placeholder = |kind: &'static str, index: usize, name: &str, frame: Frame| Thing {
        name: name.to_owned(),
        frame,
        placeholder: Some((kind, index)),
        body: Some(Body::default()),
        ..Thing::default()
    };
    let half = |x: f64| Frame { x, w: (text.w - 18.0) / 2.0, ..text };
    let halves = [half(text.x), half(text.x + (text.w + 18.0) / 2.0)];
    let layout = |name: &str, kind: &'static str, things: Vec<Thing>| Layout {
        name: name.to_owned(),
        kind,
        background: None,
        shows_master: true,
        things,
        title_style: Levels::new(),
        text_style: Levels::new(),
    };
    let own_title = || placeholder("title", 0, "Title", Frame::default());
    vec![
        layout("Title Slide", "title", vec![
            placeholder("ctrTitle", 0, "Title", title),
            placeholder("subTitle", 1, "Subtitle", subtitle),
        ]),
        layout("Title and Content", "obj", vec![own_title(), placeholder("", 1, "Content", text)]),
        layout("Two Content", "twoObj", vec![
            own_title(),
            placeholder("", 1, "Content", halves[0]),
            placeholder("", 2, "Content", halves[1]),
        ]),
        layout("Title Only", "titleOnly", vec![own_title()]),
        layout("Blank", "blank", Vec::new()),
    ]
}
