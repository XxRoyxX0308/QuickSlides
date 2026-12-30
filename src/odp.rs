//! Reads OpenDocument presentations (.odp), as LibreOffice Impress writes them, and turns them
//! into new ones.
//!
//! The look of everything is in styles that are based on each other. This file reads styles,
//! masters, slides and texts, and `odp_shapes` reads what is on them.

use crate::blank::{DESIGNS, Theme};
use crate::colors::Color;
use crate::convert::{
    self, Filling, Found, Ink, Letters, Levels, Lines, Mark, Master, Media, Paragraph, Run,
    Slide, Thing,
};
use crate::deck::Deck;
use crate::images;
use crate::metafile;
use crate::numbers;
use crate::odp_shapes::{self, is_dark};
use crate::package::{Problem, damaged};
use crate::scene::Frame;
use crate::svm;
use crate::words::{Align, Gap};
use crate::xml::{self, Element, Node};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Read};

/// Reads a length in points.
pub fn length(text: &str) -> Option<f64> {
    let text = text.trim();
    let end = text.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(text.len());
    let number: f64 = text[..end].trim().parse().ok()?;
    Some(match &text[end..] {
        "cm" => number * 72.0 / 2.54,
        "mm" => number * 7.2 / 2.54,
        "in" => number * 72.0,
        "pc" => number * 12.0,
        "pt" => number,
        "px" => number * 0.75,
        // The unit of the program itself: hundredths of a millimeter.
        "" => number * 0.072 / 2.54,
        _ => return None,
    })
}

/// Reads a share such as `50%`.
pub fn share(text: &str) -> Option<f64> {
    text.trim().strip_suffix('%')?.trim().parse::<f64>().ok().map(|v| v / 100.0)
}

pub fn color(text: &str) -> Option<Color> {
    Color::from_hex(text.trim().strip_prefix('#')?)
}

/// The value of a length in an attribute.
pub fn side(e: &Element, name: &str) -> Option<f64> {
    e.attr(name).and_then(length)
}

/// All parts of a file that are needed for its slides.
pub struct Source {
    files: HashMap<String, Vec<u8>>,
    /// Styles by their family and name.
    styles: HashMap<(String, String), Element>,
    /// Other named things, such as gradients, by their kind and name.
    named: HashMap<(String, String), Element>,
    fonts: HashMap<String, String>,
    pub media: RefCell<Vec<Media>>,
    known: RefCell<HashMap<String, Option<usize>>>,
}

/// A style and those it is based on, the most special one first.
pub type Chain<'a> = Vec<&'a Element>;

impl Source {
    fn read_styles(&mut self, root: &Element) {
        for place in ["office:font-face-decls", "office:styles", "office:automatic-styles"] {
            let Some(list) = root.child(place) else { continue };
            for e in list.elements() {
                let mut e = e.clone();
                // A newer name for the same thing.
                for part in e.elements_mut().filter(|part| part.name == "loext:graphic-properties") {
                    part.name = "style:graphic-properties".to_owned();
                }
                let name = ["style:name", "draw:name", "table:name"].iter().find_map(|name| e.attr(name));
                let name = name.unwrap_or_default().to_owned();
                match e.name.as_str() {
                    "style:font-face" => {
                        let font = e.attr("svg:font-family").unwrap_or(&name);
                        self.fonts.insert(name.clone(), font_name(font));
                    }
                    "style:style" | "style:default-style" => {
                        let family = e.attr("style:family").unwrap_or_default().to_owned();
                        self.styles.insert((family, name), e);
                    }
                    kind => {
                        let kind = kind.to_owned();
                        self.named.insert((kind, name), e);
                    }
                }
            }
        }
    }

    pub fn named(&self, kind: &str, name: &str) -> Option<&Element> {
        self.named.get(&(kind.to_owned(), name.to_owned()))
    }

    /// The style with a name, and what it is based on.
    pub fn chain(&self, family: &str, name: &str) -> Chain<'_> {
        let mut chain = Vec::new();
        let mut next = Some(name.to_owned());
        while let Some(name) = next.filter(|name| !name.is_empty() && chain.len() < 40) {
            let Some(style) = self.styles.get(&(family.to_owned(), name)) else { break };
            chain.push(style);
            next = style.attr("style:parent-style-name").map(str::to_owned);
        }
        chain
    }

    /// The style for everything that has no other one. Its name is empty.
    pub fn usual(&self, family: &str) -> Option<&Element> {
        self.styles.get(&(family.to_owned(), String::new()))
    }

    /// The number of a picture in the new file.
    pub fn picture(&self, address: &str) -> Option<usize> {
        let name = address.trim_start_matches("./").to_owned();
        if let Some(known) = self.known.borrow().get(&name) {
            return *known;
        }
        let media = self.files.get(&name).and_then(|bytes| read_picture(bytes));
        let index = media.map(|media| {
            let mut all = self.media.borrow_mut();
            all.push(media);
            all.len() - 1
        });
        self.known.borrow_mut().insert(name, index);
        index
    }
}

fn read_picture(bytes: &[u8]) -> Option<Media> {
    if let Some(bytes) = svm::to_emf(bytes) {
        return Some(Media { bytes, ending: "emf", content_type: "image/x-emf" });
    }
    if let Some(bytes) = metafile::with_size(bytes) {
        return Some(Media { bytes, ending: "wmf", content_type: "image/x-wmf" });
    }
    let kind = images::kind(bytes).or_else(|| match bytes {
        [0xD7, 0xCD, 0xC6, 0x9A, ..] => Some(("wmf", "image/x-wmf")),
        [1, 0, 0, 0, ..] if bytes.get(40..44) == Some(b" EMF") => Some(("emf", "image/x-emf")),
        _ => None,
    });
    if let Some((ending, content_type)) = kind {
        return Some(Media { bytes: bytes.to_vec(), ending, content_type });
    }
    // Other formats that can be read become PNG.
    let import = images::import(bytes.to_vec())?;
    Some(Media { bytes: import.bytes, ending: import.ending, content_type: import.content_type })
}

/// The first of several fonts, without quotes.
fn font_name(list: &str) -> String {
    let first = list.split(',').next().unwrap_or_default();
    first.trim().trim_matches(['\'', '"']).to_owned()
}

/// The first value for an attribute in the properties of a chain of styles.
pub fn find<'a>(chain: &[&'a Element], group: &str, name: &str) -> Option<&'a str> {
    chain.iter().find_map(|style| style.child(group)?.attr(name))
}

pub fn read(bytes: &[u8]) -> Result<Deck, Problem> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    let mut files = HashMap::new();
    for index in 0..archive.len() {
        let file = archive.by_index(index).map_err(damaged)?;
        let name = file.name().map_err(damaged)?.to_string();
        let mut data = Vec::new();
        file.take(512 << 20).read_to_end(&mut data).map_err(damaged)?;
        files.insert(name, data);
    }
    let is_locked = files
        .get("META-INF/manifest.xml")
        .is_some_and(|list| String::from_utf8_lossy(list).contains("encryption-data"));
    if is_locked {
        return Err(Problem::Locked);
    }
    let tree = |name: &str| files.get(name).and_then(|bytes| xml::parse(bytes).ok());
    let content = tree("content.xml").ok_or(Problem::Unknown)?;
    let styles = tree("styles.xml").unwrap_or_default();
    let slides = content.at(&["office:body", "office:presentation"]).ok_or(Problem::Unknown)?;

    // Names of automatic styles are used twice: for the masters, and for the slides.
    let mut source = Source {
        files,
        styles: HashMap::new(),
        named: HashMap::new(),
        fonts: HashMap::new(),
        media: RefCell::default(),
        known: RefCell::default(),
    };
    source.read_styles(&styles);
    let mut for_masters = source;
    let mut found = Found::default();
    let mut names = Vec::new();
    let list = styles.child("office:master-styles");
    let masters: Vec<&Element> =
        list.into_iter().flat_map(|list| list.all("style:master-page")).collect();
    let used = |master: &Element| {
        let name = master.attr("style:name");
        slides.all("draw:page").any(|page| page.attr("draw:master-page-name") == name)
    };
    let layout_of = |master: &Element| {
        let name = master.attr("style:page-layout-name")?;
        let layout = for_masters.named("style:page-layout", name)?.child("style:page-layout-properties")?;
        Some((side(layout, "fo:page-width")?, side(layout, "fo:page-height")?))
    };
    let first = masters.iter().find(|m| used(m)).or(masters.first());
    found.size = first.and_then(|m| layout_of(m)).unwrap_or((793.7, 446.5));
    let mut pages = Vec::new();
    for master in masters.iter().filter(|m| used(m) || masters.len() == 1) {
        let page = MasterPage::read(master, &for_masters, found.size);
        found.masters.push(page.master);
        names.push(master.attr("style:name").unwrap_or_default());
        pages.push(page.footers);
    }
    if found.masters.is_empty() {
        let page = MasterPage::read(&Element::default(), &for_masters, found.size);
        found.masters.push(page.master);
        pages.push(page.footers);
        names.push("");
    }
    let usual: Chain = for_masters.usual("graphic").into_iter().collect();
    let look = letters(&for_masters, &usual, auto_ink(false));
    found.text_style = vec![(Lines::default(), look); 9];

    for_masters.read_styles(&content);
    let declared = Declared::read(slides);
    for page in slides.all("draw:page") {
        let index = names.iter().position(|n| Some(*n) == page.attr("draw:master-page-name"));
        let index = index.unwrap_or(0);
        let is_dark = is_dark(&found.masters[index].background);
        let look = Page {
            source: &for_masters,
            master: names[index].to_owned(),
            is_master: false,
            size: found.size,
            is_dark,
            is_master_dark: is_dark,
        };
        let mut slide = read_slide(page, look, &declared, &pages[index]);
        slide.layout.0 = index;
        found.slides.push(slide);
    }
    found.media = for_masters.media.into_inner();
    let mut deck = convert::write(&found);
    // The program makes long texts smaller whenever it opens a file.
    for slide in 0..deck.len() {
        deck.shrink_texts(slide);
    }
    Ok(deck)
}

/// Texts of footers and dates that several slides share.
struct Declared(HashMap<(String, String), String>);

impl Declared {
    fn read(slides: &Element) -> Declared {
        let list = slides.elements().filter(|e| e.name.ends_with("-decl")).map(|e| {
            let name = e.attr("presentation:name").unwrap_or_default().to_owned();
            let is_fixed = e.attr("presentation:source") != Some("current-date");
            let text = if is_fixed { e.text() } else { numbers::today() };
            ((e.local().trim_end_matches("-decl").to_owned(), name), text)
        });
        Declared(list.collect())
    }

    fn get(&self, page: &Element, kind: &str) -> String {
        let name = page.attr(&format!("presentation:use-{kind}-name")).unwrap_or_default();
        self.0.get(&(kind.to_owned(), name.to_owned())).cloned().unwrap_or_default()
    }
}

struct MasterPage {
    master: Master,
    /// Date, footer and slide number, to be copied to the slides that show them.
    footers: Vec<Thing>,
}

/// What a reader of shapes needs to know about the slide or master.
pub struct Page<'a> {
    pub source: &'a Source,
    /// The name of the master, which the names of its styles begin with.
    pub master: String,
    pub is_master: bool,
    pub size: (f64, f64),
    /// Automatic letters are light on dark slides.
    pub is_dark: bool,
    pub is_master_dark: bool,
}

/// The color for letters that can be read on a background.
fn auto_ink(is_dark: bool) -> Ink {
    Ink::Own(if is_dark { Color::WHITE } else { Color::BLACK })
}

impl MasterPage {
    fn read(e: &Element, source: &Source, size: (f64, f64)) -> MasterPage {
        let name = e.attr("style:name").unwrap_or_default().to_owned();
        let own = source.chain("drawing-page", e.attr("draw:style-name").unwrap_or_default());
        let known = source.chain("presentation", &format!("{name}-background"));
        let is_there = |fill: &Filling| *fill != Filling::None;
        let background = odp_shapes::filling(source, &own, "style:drawing-page-properties", size)
            .filter(is_there)
            .or_else(|| odp_shapes::filling(source, &known, "style:graphic-properties", size))
            .filter(is_there)
            .unwrap_or(Filling::Solid(Ink::Own(Color::WHITE)));
        let is_dark = is_dark(&background);
        let page = Page { source, master: name.clone(), is_master: true, size, is_dark, is_master_dark: is_dark };
        let ink = auto_ink(is_dark);
        let letters = |chain: &[&Element]| {
            let letters = letters(source, chain, ink);
            Letters { ink: letters.ink.or(Some(ink)), ..letters }
        };
        let things = odp_shapes::read(e, &page);

        let style = |name: String| {
            let mut chain = source.chain("presentation", &name);
            chain.extend(source.usual("graphic"));
            chain
        };
        // The styles have the names of the levels.
        let level = |level: usize| {
            let chain = style(format!("{name}-outline{level}"));
            let list = chain.iter().find_map(|s| s.at(&["style:graphic-properties", "text:list-style"]));
            let first = style(format!("{name}-outline1"));
            let list = list.or_else(|| {
                first.iter().find_map(|s| s.at(&["style:graphic-properties", "text:list-style"]))
            });
            let mut own = lines(&chain);
            if let Some(list) = list {
                own = with_list(own, source, list, level);
            }
            (complete(own), letters(&chain))
        };
        let plain = |name: String| {
            let chain = style(name);
            let own = Lines { mark: Some(Mark::None), ..lines(&chain) };
            vec![(complete(own), letters(&chain))]
        };
        let title_style: Levels = plain(format!("{name}-title"));
        let text_style: Levels = (1..=9).map(level).collect();

        let place = |kind: &str| {
            let thing = things.iter().find(|t| t.placeholder.is_some_and(|p| p.0 == kind));
            thing.map(|t| t.frame)
        };
        let (w, h) = size;
        let usual = |x: f64, y: f64, ww: f64, hh: f64| Frame { x: x * w, y: y * h, w: ww * w, h: hh * h, ..Frame::default() };
        let title = place("title").unwrap_or(usual(0.05, 0.04, 0.9, 0.17));
        let text = place("body").unwrap_or(usual(0.05, 0.235, 0.9, 0.66));
        let mut layouts = convert::usual_layouts(title, text, text);
        layouts[0].text_style = plain(format!("{name}-subtitle"));
        let subtitle = style(format!("{name}-subtitle"));
        layouts[0].things[1].body = Some(odp_shapes::body(&subtitle, false));
        let is_footer = |t: &&Thing| t.placeholder.is_some_and(|p| matches!(p.0, "dt" | "ftr" | "sldNum"));
        let footers = things.iter().filter(is_footer).cloned().collect();
        let font = |levels: &Levels| {
            let letters = levels.first().map(|l| l.1.clone()).unwrap_or_default();
            (letters.latin.unwrap_or("Arial".to_owned()), letters.asian.unwrap_or_default())
        };
        let ink = text_style.first().and_then(|level| level.1.ink);
        let paper = match &background {
            Filling::Solid(Ink::Own(color)) => color.hex(),
            _ if is_dark => "000000".to_owned(),
            _ => "FFFFFF".to_owned(),
        };
        let ink = match ink {
            Some(Ink::Own(color)) => color.hex(),
            _ if is_dark => "FFFFFF".to_owned(),
            _ => "000000".to_owned(),
        };
        let design = DESIGNS[0];
        let [a1, a2, a3, a4, a5, a6] = design.accents.map(str::to_owned);
        let (dark2, light2) = (design.dark2.to_owned(), design.light2.to_owned());
        let theme = Theme {
            name: if name.is_empty() { "Converted".to_owned() } else { name.clone() },
            colors: [ink, paper, dark2, light2, a1.clone(), a2, a3, a4, a5.clone(), a6, a1, a5],
            heading_font: font(&title_style),
            text_font: font(&text_style),
        };
        let master = Master {
            theme,
            background,
            things,
            title_style,
            text_style,
            other_style: Levels::new(),
            layouts,
        };
        MasterPage { master, footers }
    }
}

fn read_slide(page: &Element, mut look: Page, declared: &Declared, footers: &[Thing]) -> Slide {
    const GROUP: &str = "style:drawing-page-properties";
    let source = look.source;
    let own = source.chain("drawing-page", page.attr("draw:style-name").unwrap_or_default());
    let flag = |name: &str| find(&own, GROUP, name).map(xml::is_true);
    let background = odp_shapes::filling(source, &own, GROUP, look.size).filter(|fill| *fill != Filling::None);
    look.is_dark = background.as_ref().map_or(look.is_master_dark, is_dark);
    let mut things = odp_shapes::read(page, &look);
    let has = |things: &[Thing], kind: &str| {
        things.iter().any(|t| t.placeholder.is_some_and(|p| p.0 == kind))
    };
    for footer in footers {
        let kind = footer.placeholder.map_or("", |p| p.0);
        let (name, text) = match kind {
            "dt" => ("date-time", declared.get(page, "date-time")),
            "ftr" => ("footer", declared.get(page, "footer")),
            _ => ("page-number", String::new()),
        };
        let is_shown = flag(&format!("presentation:display-{name}")).unwrap_or(false);
        if !is_shown || has(&things, kind) || kind != "sldNum" && text.is_empty() {
            continue;
        }
        let mut thing = footer.clone();
        if kind != "sldNum"
            && let Some(body) = &mut thing.body
        {
            let mut paragraph = body.paragraphs.first().cloned().unwrap_or_default();
            let letters = paragraph.runs.first().map_or(paragraph.end.clone(), |run| run.letters.clone());
            paragraph.runs = vec![Run { text, letters, ..Run::default() }];
            body.paragraphs = vec![paragraph];
        }
        things.push(thing);
    }
    if has(&things, "subTitle") {
        for thing in &mut things {
            if let Some(("title", _)) = thing.placeholder {
                thing.placeholder = Some(("ctrTitle", 0));
            }
        }
    }
    let bodies = things.iter().filter(|t| t.placeholder.is_some_and(|p| p.0 == "body")).count();
    let layout = match (has(&things, "title"), bodies) {
        _ if has(&things, "subTitle") => 0,
        (_, 1) => 1,
        (_, 2..) => 2,
        (true, 0) => 3,
        (false, 0) => 4,
    };
    let notes = page.child("presentation:notes").into_iter().flat_map(|notes| notes.all("draw:frame"));
    let notes = notes.filter(|frame| frame.attr("presentation:class") == Some("notes"));
    let notes = notes.filter_map(|frame| frame.child("draw:text-box")).map(|text| {
        let ink = auto_ink(false);
        let reader = Text { page: &look, shape: &[], is_outline: false, auto_ink: ink, usual_ink: None };
        let paragraphs = reader.read(text);
        let line = |p: &Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
        paragraphs.iter().map(line).collect::<Vec<_>>().join("\n")
    });
    Slide {
        layout: (0, layout),
        background,
        shows_master: flag("presentation:background-objects-visible").unwrap_or(true),
        is_hidden: find(&own, GROUP, "presentation:visibility") == Some("hidden"),
        things,
        notes: notes.collect::<Vec<_>>().join("\n"),
    }
}

// ---- Text ----

/// The look of letters in a chain of styles. Shares of a size count from the style below.
/// Letters can say that they want the color that can be read best, which is `auto_ink`.
pub fn letters(source: &Source, chain: &[&Element], auto_ink: Ink) -> Letters {
    const GROUP: &str = "style:text-properties";
    let get = |name: &str| find(chain, GROUP, name);
    let font = |name: &str, family: &str| {
        let named = |style: &&&Element| {
            let own = style.child(GROUP)?;
            let direct = own.attr(family).map(font_name);
            direct.or_else(|| source.fonts.get(own.attr(name)?).cloned())
        };
        chain.iter().find_map(|style| named(&style)).filter(|name| !name.is_empty())
    };
    let mut scale = 1.0;
    let size = chain.iter().filter_map(|style| style.child(GROUP)?.attr("fo:font-size")).find_map(|size| {
        if let Some(share) = share(size) {
            scale *= share;
            return None;
        }
        length(size)
    });
    let highlight = get("fo:background-color").and_then(color);
    // On a highlight, that one counts.
    let auto_ink = highlight.map_or(auto_ink, |back| self::auto_ink(is_dark(&Filling::Solid(Ink::Own(back)))));
    let ink = chain.iter().find_map(|style| {
        let own = style.child(GROUP)?;
        if own.attr("style:use-window-font-color") == Some("true") {
            return Some(auto_ink);
        }
        let alpha = own.attr("loext:opacity").and_then(share).unwrap_or(1.0) as f32;
        own.attr("fo:color").and_then(color).map(|color| Ink::Own(Color { a: alpha, ..color }))
    });
    let on = |name: &str| get(name).map(|value| value != "none");
    Letters {
        size: size.map(|size| size * scale),
        bold: get("fo:font-weight").map(|w| w == "bold" || w.parse::<u32>().is_ok_and(|w| w >= 600)),
        italic: get("fo:font-style").map(|style| style != "normal"),
        underline: on("style:text-underline-style"),
        strike: on("style:text-line-through-style").or(on("style:text-line-through-type")),
        ink,
        latin: font("style:font-name", "fo:font-family"),
        asian: font("style:font-name-asian", "style:font-family-asian"),
        shift: get("style:text-position").and_then(|position| {
            let first = position.split_whitespace().next()?;
            match first {
                "super" => Some(0.33),
                "sub" => Some(-0.25),
                other => share(other).filter(|v| *v != 0.0),
            }
        }),
        spacing: get("fo:letter-spacing").and_then(|s| if s == "normal" { Some(0.0) } else { length(s) }),
        highlight,
    }
}

/// The look of paragraphs in a chain of styles.
pub fn lines(chain: &[&Element]) -> Lines {
    const GROUP: &str = "style:paragraph-properties";
    let get = |name: &str| find(chain, GROUP, name);
    let gap = |name: &str| {
        let value = get(name)?;
        share(value).map(Gap::Share).or_else(|| length(value).map(Gap::Points))
    };
    let mut tabs = Vec::new();
    let stops = chain.iter().find_map(|style| style.at(&[GROUP, "style:tab-stops"]));
    for stop in stops.into_iter().flat_map(|list| list.all("style:tab-stop")) {
        let align = match stop.attr("style:type") {
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            Some("char") => Align::Justify,
            _ => Align::Left,
        };
        tabs.extend(side(stop, "style:position").map(|at| (at, align)));
    }
    let is_rtl = get("style:writing-mode") == Some("rl-tb");
    Lines {
        align: get("fo:text-align").map(|align| match align {
            "center" => Align::Center,
            "end" if !is_rtl => Align::Right,
            "right" => Align::Right,
            "start" if is_rtl => Align::Right,
            "justify" => Align::Justify,
            _ => Align::Left,
        }),
        left: get("fo:margin-left").and_then(length),
        indent: get("fo:text-indent").and_then(length),
        line: gap("fo:line-height"),
        before: gap("fo:margin-top"),
        after: gap("fo:margin-bottom"),
        tabs,
        ..Lines::default()
    }
}

/// Whatever nobody says about a level is zero, and does not come from another style.
fn complete(lines: Lines) -> Lines {
    Lines {
        align: lines.align.or(Some(Align::Left)),
        left: lines.left.or(Some(0.0)),
        indent: lines.indent.or(Some(0.0)),
        line: lines.line.or(Some(Gap::Share(1.0))),
        before: lines.before.or(Some(Gap::Points(0.0))),
        after: lines.after.or(Some(Gap::Points(0.0))),
        ..lines
    }
}

/// Adds what a list says about one of its levels, counted from 1. The space of the list comes
/// on top of the one of the paragraph.
fn with_list(own: Lines, source: &Source, list: &Element, level: usize) -> Lines {
    let wanted = level.to_string();
    let Some(e) = list.elements().find(|e| e.attr("text:level") == Some(&wanted)) else { return own };
    let mut lines = own;
    if let Some(place) = e.child("style:list-level-properties") {
        let label = place.child("style:list-level-label-alignment");
        if let Some(label) = label {
            lines.left = side(label, "fo:margin-left").or(lines.left);
            lines.indent = side(label, "fo:text-indent").or(lines.indent);
        } else {
            let start = side(place, "text:space-before").unwrap_or(0.0);
            let width = side(place, "text:min-label-width").unwrap_or(0.0);
            lines.left = Some(lines.left.unwrap_or(0.0) + start + width);
            lines.indent = Some(lines.indent.unwrap_or(0.0) - width);
        }
    }
    let look = e.child("style:text-properties");
    let look = |name: &str| look.and_then(|look| look.attr(name));
    lines.mark_ink = look("fo:color").and_then(color).map(Ink::Own);
    lines.mark_size = look("fo:font-size").and_then(share).map(Gap::Share);
    let prefix = e.attr("style:num-prefix").unwrap_or_default();
    let suffix = e.attr("style:num-suffix").unwrap_or_default();
    lines.mark = Some(match e.name.as_str() {
        "text:list-level-style-number" => {
            let kind = match (e.attr("style:num-format").unwrap_or_default(), prefix, suffix) {
                ("", ..) => return Lines { mark: Some(Mark::None), ..lines },
                ("a", "(", _) => "alphaLcParenBoth",
                ("a", _, ")") => "alphaLcParenR",
                ("a", ..) => "alphaLcPeriod",
                ("A", "(", _) => "alphaUcParenBoth",
                ("A", _, ")") => "alphaUcParenR",
                ("A", ..) => "alphaUcPeriod",
                ("i", _, ")") => "romanLcParenR",
                ("i", ..) => "romanLcPeriod",
                ("I", _, ")") => "romanUcParenR",
                ("I", ..) => "romanUcPeriod",
                (_, "(", _) => "arabicParenBoth",
                (_, _, ")") => "arabicParenR",
                (_, _, "") => "arabicPlain",
                _ => "arabicPeriod",
            };
            let first = e.number("text:start-value").unwrap_or(1.0).max(1.0) as usize;
            Mark::Number(kind, first)
        }
        "text:list-level-style-bullet" => {
            let sign = e.attr("text:bullet-char").and_then(|sign| sign.chars().next());
            let font = look("fo:font-family").map(font_name);
            let font = font.or_else(|| source.fonts.get(look("style:font-name")?).cloned());
            // Other fonts have the signs of these, too, but not under their private numbers.
            let is_own = |font: &String| matches!(font.to_lowercase().as_str(), "" | "starsymbol" | "opensymbol");
            let is_private = |sign: char| ('\u{E000}'..='\u{F8FF}').contains(&sign);
            let is_dot = |sign: char| sign == '\u{25CF}' || is_private(sign) && font.as_ref().is_none_or(is_own);
            let is_small = matches!(lines.mark_size, Some(Gap::Share(size)) if size < 0.7);
            match sign {
                // A large dot made small is an ordinary one, only lower.
                Some(sign) if is_small && is_dot(sign) => {
                    lines.mark_size = lines.mark_size.map(|_| Gap::Share(1.0));
                    Mark::Sign('\u{2022}', None)
                }
                Some(sign) if font.as_ref().is_none_or(is_own) => {
                    Mark::Sign(if is_private(sign) { '\u{2022}' } else { sign }, None)
                }
                Some(sign) => Mark::Sign(sign, font),
                None => Mark::None,
            }
        }
        // Pictures as signs become dots.
        _ => Mark::Sign('\u{2022}', None),
    });
    lines
}

/// Reads the paragraphs of a text.
pub struct Text<'a, 'b> {
    pub page: &'b Page<'a>,
    /// The styles of the shape, without those that the master has as well.
    pub shape: &'b [&'a Element],
    /// Paragraphs outside of lists show that lists have been switched off.
    pub is_outline: bool,
    /// The color of letters that want one that can be read.
    pub auto_ink: Ink,
    /// The color of letters that say nothing, if not the one of the master.
    pub usual_ink: Option<Ink>,
}

/// The lists around a paragraph: their level, the name of their style, and whether it has a sign.
#[derive(Clone, Copy, Default)]
struct Place<'a> {
    level: usize,
    list: Option<&'a str>,
    has_sign: bool,
}

impl<'a, 'b> Text<'a, 'b> {
    pub fn read(&self, e: &Element) -> Vec<Paragraph> {
        let mut paragraphs = Vec::new();
        self.collect(e, Place::default(), &mut paragraphs);
        paragraphs
    }

    fn collect(&self, e: &Element, place: Place, paragraphs: &mut Vec<Paragraph>) {
        for child in e.elements() {
            match child.name.as_str() {
                "text:p" | "text:h" => paragraphs.push(self.paragraph(child, place)),
                "text:list" => {
                    let list = child.attr("text:style-name").or(place.list);
                    let place = Place { level: place.level + 1, list, has_sign: true };
                    self.collect(child, place, paragraphs);
                }
                "text:list-item" => {
                    // Only the first paragraph of an item has a sign.
                    let before = paragraphs.len();
                    self.collect(child, place, paragraphs);
                    let own = child.elements().take_while(|e| e.name != "text:list").count();
                    for paragraph in paragraphs.iter_mut().skip(before + 1).take(own.saturating_sub(1)) {
                        paragraph.lines.mark = Some(Mark::None);
                    }
                }
                "text:list-header" => self.collect(child, Place { has_sign: false, ..place }, paragraphs),
                _ => {}
            }
        }
    }

    fn paragraph(&self, e: &Element, place: Place) -> Paragraph {
        let source = self.page.source;
        let own = source.chain("paragraph", e.attr("text:style-name").unwrap_or_default());
        let chain: Chain = own.iter().copied().chain(self.shape.iter().copied()).collect();
        let mut lines = lines(&chain);
        if place.level > 0 {
            let list = place.list.and_then(|name| source.named("text:list-style", name));
            if let Some(list) = list {
                lines = with_list(lines, source, list, place.level);
            }
            if !place.has_sign {
                lines.mark = Some(Mark::None);
            }
        } else if self.is_outline {
            lines.mark = Some(Mark::None);
            lines.left = lines.left.or(Some(0.0));
            lines.indent = lines.indent.or(Some(0.0));
        }
        let mut runs = Vec::new();
        self.runs(e, &chain, None, &mut runs);
        Paragraph {
            level: place.level.saturating_sub(1),
            lines,
            runs: without_spaces(runs),
            end: self.letters(&chain),
        }
    }

    fn letters(&self, chain: &[&Element]) -> Letters {
        let letters = letters(self.page.source, chain, self.auto_ink);
        Letters { ink: letters.ink.or(self.usual_ink), ..letters }
    }

    fn runs(&self, e: &Element, chain: &[&'a Element], link: Option<&str>, runs: &mut Vec<Run>) {
        let mut letters = self.letters(chain);
        if link.is_some() {
            // Links look like the styles say, even if they say nothing.
            letters.underline = letters.underline.or(Some(false));
        }
        for node in &e.children {
            let child = match node {
                Node::Text(text) => {
                    add(runs, text.replace(['\n', '\r', '\t'], " "), &letters, None, link);
                    continue;
                }
                Node::Element(child) => child,
            };
            let (text, field) = match child.name.as_str() {
                "text:span" | "text:a" => {
                    let name = child.attr("text:style-name").unwrap_or_default();
                    let mut inner = self.page.source.chain("text", name);
                    inner.extend(chain);
                    let address = child.attr("xlink:href");
                    let address = address.filter(|a| a.contains("://") || a.starts_with("mailto:"));
                    self.runs(child, &inner, address.or(link), runs);
                    continue;
                }
                "text:s" => {
                    let count = child.number("text:c").unwrap_or(1.0).clamp(1.0, 1000.0);
                    (FIXED_SPACE.repeat(count as usize), None)
                }
                "text:tab" => ("\t".to_owned(), None),
                "text:line-break" => ("\n".to_owned(), None),
                "text:page-number" => ("\u{2039}#\u{203A}".to_owned(), Some("slidenum")),
                "text:date" | "text:time" if child.attr("text:fixed") != Some("true") => {
                    (child.text(), Some("datetime1"))
                }
                "text:note" => continue,
                name if name.starts_with("text:") || name.starts_with("presentation:") => {
                    (child.text(), None)
                }
                _ => continue,
            };
            add(runs, text, &letters, field, link);
        }
    }
}

/// Stands for a space that must be kept, until all others have been looked at.
const FIXED_SPACE: &str = "\u{E000}";

/// Adds text, to the run before if it looks the same.
fn add(runs: &mut Vec<Run>, text: String, letters: &Letters, field: Option<&'static str>, link: Option<&str>) {
    if let Some(last) = runs.last_mut()
        && (last.field, field) == (None, None)
        && last.letters == *letters
        && last.link.as_deref() == link
    {
        last.text.push_str(&text);
    } else if !text.is_empty() {
        runs.push(Run { text, letters: letters.clone(), field, link: link.map(str::to_owned) });
    }
}

/// Several spaces in a row count as one, and those at the beginning do not count at all.
fn without_spaces(mut runs: Vec<Run>) -> Vec<Run> {
    let mut is_after_space = true;
    for run in &mut runs {
        run.text.retain(|c| {
            let is_kept = c != ' ' || !is_after_space;
            is_after_space = c == ' ';
            is_kept
        });
        run.text = run.text.replace(FIXED_SPACE, " ");
    }
    runs.retain(|run| !run.text.is_empty());
    runs
}
