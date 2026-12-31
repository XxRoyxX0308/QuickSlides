//! Reads text and how it should look. Most of that is not written next to the text, but comes
//! from the layout, the master and the theme.

use crate::colors::{Color, share};
use crate::shapes::{ANGLE, EMU};
use crate::style::{Fill, Look};
use crate::xml::Element;

/// The program that a file comes from. Some set lines in their own way, and their files should look
/// the same here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Maker {
    /// This stands for all others, too.
    #[default]
    PowerPoint,
    Google,
    Canva,
}

/// The text of a shape or a table cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub paragraphs: Vec<Paragraph>,
    /// Left, top, right and bottom in points.
    pub insets: [f64; 4],
    pub anchor: Anchor,
    /// The text as a whole is in the middle between left and right.
    pub is_centered: bool,
    pub wraps: bool,
    pub direction: Direction,
    pub columns: usize,
    pub column_gap: f64,
    /// The space above the first paragraph and below the last one counts, too.
    pub has_outer_gaps: bool,
    pub fit: Fit,
    pub maker: Maker,
}

impl Words {
    pub fn is_empty(&self) -> bool {
        self.paragraphs.iter().all(|p| p.pieces.iter().all(|piece| piece.text.is_empty()))
    }

    /// The plain text, with a line for each paragraph.
    pub fn text(&self) -> String {
        let lines: Vec<String> = self.paragraphs.iter().map(Paragraph::text).collect();
        lines.join("\n")
    }

    /// The insets as the lines of turned text see them: at their start, above, at their end and below.
    pub fn insets_along(&self) -> [f64; 4] {
        let [left, top, right, bottom] = self.insets;
        match self.direction {
            Direction::Across => [left, top, right, bottom],
            Direction::Down | Direction::DownUpright => [top, right, bottom, left],
            Direction::Up => [bottom, left, top, right],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Across,
    /// From top to bottom, with the letters turned to the right.
    Down,
    /// The same, but Chinese and Japanese letters stay upright.
    DownUpright,
    Up,
}

impl Direction {
    /// The one that a `vert` attribute stands for.
    pub fn named(name: Option<&str>) -> Direction {
        match name {
            Some("vert") => Direction::Down,
            Some("eaVert" | "wordArtVert" | "wordArtVertRtl" | "mongolianVert") => Direction::DownUpright,
            Some("vert270") => Direction::Up,
            _ => Direction::Across,
        }
    }
}

/// What happens to text that is too long for its shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    None,
    /// The shape grows.
    Grow,
    /// Letters and the space between lines shrink to these shares.
    Shrink { size: f64, spacing: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gap {
    /// Of the height of a line.
    Share(f64),
    Points(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub pieces: Vec<Piece>,
    pub level: usize,
    pub align: Align,
    pub is_rtl: bool,
    /// A sign such as a full stop can be outside of the text at the end of a line.
    pub hangs: bool,
    /// Distances in points. The first line begins at `left + indent`.
    pub left: f64,
    pub right: f64,
    pub indent: f64,
    pub line: Gap,
    pub before: Gap,
    pub after: Gap,
    pub bullet: Bullet,
    /// `None` for the style of the first letters.
    pub bullet_color: Option<Color>,
    pub bullet_font: Option<String>,
    /// As a share of the size of the text, or in points.
    pub bullet_size: Gap,
    /// Places in points, and how text is set there.
    pub tabs: Vec<(f64, Align)>,
    pub tab_size: f64,
    /// The style for text typed into an empty paragraph.
    pub end: Style,
}

impl Paragraph {
    pub fn text(&self) -> String {
        self.pieces.iter().map(|piece| piece.text.as_str()).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bullet {
    None,
    Sign(String),
    /// The kind of numbers, and the first one.
    Number(String, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// `\n` for a new line in the same paragraph.
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// In points.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Color,
    /// Only the outlines of the letters are drawn. This is how wide they are, in points.
    pub hollow: Option<f64>,
    pub highlight: Option<Color>,
    pub latin: Option<String>,
    pub asian: Option<String>,
    pub symbol: Option<String>,
    pub language: Option<String>,
    /// How far up it is, as a share of the size. Raised and lowered letters are smaller.
    pub shift: f64,
    /// Extra space between letters in points.
    pub spacing: f64,
    /// Whether letters such as `Yo` are closer together. PowerPoint does this from some size on.
    pub kerning: bool,
    pub caps: Caps,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caps {
    None,
    Small,
    All,
}

/// Where the text of a shape takes its look from.
#[derive(Clone)]
pub struct Styles<'a> {
    pub look: Look<'a>,
    /// Elements with children `a:lvl1pPr` to `a:lvl9pPr`, the most important one first.
    pub lists: Vec<&'a Element>,
    /// How many of `lists` count more than `color` and `font`, which come with the shape.
    pub own_lists: usize,
    pub color: Option<Color>,
    pub font: Option<&'a str>,
    /// For table cells, where the style of the table decides.
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// The `a:bodyPr` of the shape, and those it is based on.
    pub bodies: Vec<&'a Element>,
    pub slide_number: usize,
    pub maker: Maker,
    /// Whether links have the color of the design even if their letters have another one.
    pub has_design_links: bool,
}

const LEVELS: [&str; 9] = [
    "a:lvl1pPr", "a:lvl2pPr", "a:lvl3pPr", "a:lvl4pPr", "a:lvl5pPr", "a:lvl6pPr", "a:lvl7pPr",
    "a:lvl8pPr", "a:lvl9pPr",
];

impl<'a> Styles<'a> {
    /// Reads `p:txBody` or `a:txBody`.
    pub fn words(&self, body: &'a Element) -> Words {
        let attr = |name: &str| self.bodies.iter().find_map(|b| b.attr(name));
        let number = |name: &str, usual: f64| {
            let own = attr(name).and_then(|v| v.parse::<f64>().ok());
            own.unwrap_or(usual) / EMU
        };
        let insets = [("lIns", 91440.0), ("tIns", 45720.0), ("rIns", 91440.0), ("bIns", 45720.0)];
        let fit = self.bodies.iter().find_map(|b| {
            b.elements().find_map(|e| match e.local() {
                "noAutofit" => Some(Fit::None),
                "spAutoFit" => Some(Fit::Grow),
                "normAutofit" => Some(Fit::Shrink {
                    size: e.attr("fontScale").and_then(share).unwrap_or(1.0).clamp(0.05, 1.0),
                    spacing: 1.0 - e.attr("lnSpcReduction").and_then(share).unwrap_or(0.0),
                }),
                _ => None,
            })
        });
        Words {
            paragraphs: body.all("a:p").map(|p| self.paragraph(p)).collect(),
            insets: insets.map(|(name, usual)| number(name, usual)),
            anchor: match attr("anchor") {
                Some("ctr") => Anchor::Middle,
                Some("b") => Anchor::Bottom,
                _ => Anchor::Top,
            },
            is_centered: attr("anchorCtr").is_some_and(crate::xml::is_true),
            wraps: attr("wrap") != Some("none"),
            direction: Direction::named(attr("vert")),
            columns: attr("numCol").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 16),
            column_gap: number("spcCol", 0.0),
            has_outer_gaps: self.maker == Maker::Google
                || self.maker == Maker::PowerPoint && attr("spcFirstLastPara").is_some_and(crate::xml::is_true),
            fit: fit.unwrap_or(Fit::None),
            maker: self.maker,
        }
    }

    fn paragraph(&self, p: &'a Element) -> Paragraph {
        let own = p.child("a:pPr");
        let level = own.and_then(|e| e.number("lvl")).unwrap_or(0.0).clamp(0.0, 8.0) as usize;
        let lists: Vec<&Element> =
            self.lists.iter().filter_map(|list| list.child(LEVELS[level])).collect();
        // How many of these belong to the shape and its placeholders.
        let own_lists =
            self.lists[..self.own_lists].iter().filter(|l| l.child(LEVELS[level]).is_some()).count();
        let layers = || own.into_iter().chain(lists.iter().copied());
        let attr = |name: &str| layers().find_map(|e| e.attr(name));
        let length = |name: &str| attr(name).and_then(|v| v.parse::<f64>().ok()).map(|v| v / EMU);
        let gap = |name: &str| layers().find_map(|e| read_gap(e.child(name)?));
        let choice = |names: &[&str]| {
            layers().find_map(|e| e.elements().find(|c| names.contains(&c.local())))
        };
        let texts = Texts { styles: self, lists: &lists, own_lists };

        let mut pieces: Vec<Piece> = Vec::new();
        for e in p.elements() {
            let Some(text) = piece_text(e, self.slide_number) else { continue };
            let e = plain_version(e).unwrap_or(e);
            pieces.push(Piece { text, style: texts.style(e.child("a:rPr")) });
        }

        // The end of a paragraph looks like its last letters, unless the file says more.
        let end = match (p.child("a:endParaRPr"), pieces.last()) {
            (None, Some(last)) => last.style.clone(),
            (end, _) => texts.style(end),
        };

        let bullet = match choice(&["buNone", "buChar", "buAutoNum", "buBlip"]) {
            Some(e) => match e.local() {
                "buChar" => Bullet::Sign(e.attr("char").unwrap_or("•").to_owned()),
                "buBlip" => Bullet::Sign("•".to_owned()),
                "buAutoNum" => Bullet::Number(
                    e.attr("type").unwrap_or("arabicPeriod").to_owned(),
                    e.number("startAt").unwrap_or(1.0).max(1.0) as usize,
                ),
                _ => Bullet::None,
            },
            None => Bullet::None,
        };
        let bullet_size = match choice(&["buSzPct", "buSzPts", "buSzTx"]) {
            Some(e) => match (e.local(), e.attr("val")) {
                ("buSzPct", Some(value)) => Gap::Share(share(value).unwrap_or(1.0)),
                ("buSzPts", Some(value)) => Gap::Points(value.parse().unwrap_or(1800.0) / 100.0),
                _ => Gap::Share(1.0),
            },
            None => Gap::Share(1.0),
        };
        let bullet_font = choice(&["buFont", "buFontTx"]).filter(|e| e.local() == "buFont");
        let bullet_color = choice(&["buClr", "buClrTx"]).filter(|e| e.local() == "buClr");
        let tabs = layers().find_map(|e| e.child("a:tabLst"));
        let tabs = tabs.into_iter().flat_map(Element::elements).filter_map(|tab| {
            let align = match tab.attr("algn") {
                Some("ctr") => Align::Center,
                Some("r" | "dec") => Align::Right,
                _ => Align::Left,
            };
            Some((tab.number("pos")? / EMU, align))
        });
        Paragraph {
            pieces,
            level,
            align: match attr("algn") {
                Some("ctr") => Align::Center,
                Some("r") => Align::Right,
                Some("just" | "dist" | "justLow" | "thaiDist") => Align::Justify,
                _ => Align::Left,
            },
            is_rtl: attr("rtl").is_some_and(crate::xml::is_true),
            // PowerPoint only does so where Chinese, Japanese or Korean is one of the languages.
            hangs: self.maker == Maker::PowerPoint
                && attr("hangingPunct").is_some_and(crate::xml::is_true)
                && p.elements().filter_map(|e| e.child("a:rPr").or((e.name == "a:endParaRPr").then_some(e))).any(is_asian),
            left: length("marL").unwrap_or(0.0),
            right: length("marR").unwrap_or(0.0),
            indent: length("indent").unwrap_or(0.0),
            line: gap("a:lnSpc").unwrap_or(Gap::Share(1.0)),
            before: gap("a:spcBef").unwrap_or(Gap::Points(0.0)),
            after: gap("a:spcAft").unwrap_or(Gap::Points(0.0)),
            bullet,
            bullet_color: bullet_color.and_then(|e| self.look.palette.color_in(e)),
            bullet_font: bullet_font
                .and_then(|e| self.look.font(e.attr("typeface")?, None)),
            bullet_size,
            tabs: tabs.collect(),
            tab_size: length("defTabSz").filter(|size| *size > 1.0).unwrap_or(72.0),
            end,
        }
    }
}

/// Whether letters are marked as Chinese, Japanese or Korean, or could be.
fn is_asian(e: &Element) -> bool {
    let mut names = ["lang", "altLang"].into_iter().filter_map(|name| e.attr(name));
    names.any(|name| ["zh", "ja", "ko"].iter().any(|start| name.starts_with(start)))
}

/// Math has a plain version for programs that cannot show it.
fn plain_version(e: &Element) -> Option<&Element> {
    if e.local() == "AlternateContent" { e.find("Fallback")?.elements().next() } else { Some(e) }
}

/// The text of one of the parts of a paragraph, if it has any.
pub fn piece_text(e: &Element, slide_number: usize) -> Option<String> {
    let e = plain_version(e)?;
    let text = match e.local() {
        "br" => "\n".to_owned(),
        "fld" if e.attr("type") == Some("slidenum") && slide_number > 0 => slide_number.to_string(),
        "r" | "fld" => e.child("a:t").map(Element::text).unwrap_or_default(),
        _ => return None,
    };
    // Old files have line breaks inside the text.
    Some(text.replace("_x000B_", "\n").replace('\u{b}', "\n"))
}

fn read_gap(e: &Element) -> Option<Gap> {
    let inner = e.elements().next()?;
    let value = inner.attr("val")?;
    Some(match inner.local() {
        "spcPct" => Gap::Share(share(value)?),
        _ => Gap::Points(value.parse::<f64>().ok()? / 100.0),
    })
}

/// The styles for the letters of one paragraph.
struct Texts<'a, 'b> {
    styles: &'b Styles<'a>,
    lists: &'b [&'a Element],
    own_lists: usize,
}

impl<'a> Texts<'a, '_> {
    fn style(&self, own: Option<&'a Element>) -> Style {
        let Styles { look, .. } = self.styles;
        let defaults = self.lists.iter().map(|e| e.child("a:defRPr"));
        let shape: Vec<&Element> = own.into_iter().chain(defaults.clone().take(self.own_lists).flatten()).collect();
        let rest: Vec<&Element> = defaults.skip(self.own_lists).flatten().collect();
        let layers = || shape.iter().chain(&rest).copied();
        let attr = |name: &str| layers().find_map(|e| e.attr(name));

        let color_in = |layers: &[&Element]| {
            layers.iter().find_map(|e| match look.fill_in(e)? {
                Fill::None => Some(look.outline_of(e).map_or(Color { a: 0.0, ..Color::BLACK }, |line| line.0)),
                fill => fill.color(),
            })
        };
        let filled = layers().find_map(|e| Some((e, look.fill_in(e)?)));
        let hollow = filled.filter(|(_, fill)| matches!(fill, Fill::None)).and_then(|(e, _)| look.outline_of(e));
        let link = own.and_then(|e| e.child("a:hlinkClick"));
        let link = link.and_then(|e| look.rel(e.attr("r:id")?)).filter(|rel| rel.is_outside);
        // What the file says about the letters of a link counts. Only links without a look of their
        // own get the one that the design has for links. Google Slides always says how links look.
        // PowerPoint only listens if the link says that the letters count.
        let is_google = self.styles.maker == Maker::Google;
        let keeps_color = is_google
            || own
                .and_then(|e| e.child("a:hlinkClick")?.find("hlinkClr")?.attr("val"))
                .is_some_and(|value| value == "tx");
        let has_color = own.is_some_and(|e| look.fill_in(e).is_some()) && !self.styles.has_design_links;
        let color = link.filter(|_| !keeps_color && !has_color).and_then(|_| look.palette.named("hlink"));
        let color = color
            .or_else(|| color_in(&shape))
            .or(self.styles.color)
            .or_else(|| color_in(&rest))
            .or_else(|| look.palette.named("tx1"))
            .unwrap_or(Color::BLACK);

        let language = attr("lang").map(str::to_owned);
        let asian_language = ["lang", "altLang"]
            .iter()
            .filter_map(|name| attr(name))
            .find(|l| ["zh", "ja", "ko"].iter().any(|start| l.starts_with(start)));
        let font = |kind: &str| {
            let in_layers = |layers: &[&Element]| {
                layers.iter().find_map(|e| e.child(kind)?.attr("typeface")).map(str::to_owned)
            };
            let by_shape = || {
                let font = self.styles.font?;
                Some(font.replace("-lt", if kind == "a:ea" { "-ea" } else { "-lt" }))
            };
            let name = in_layers(&shape).or_else(by_shape).or_else(|| in_layers(&rest))?;
            look.font(&name, asian_language)
        };
        // Bold and italic from a table count less than what is said in the cell.
        let flag = |name: &str, table: Option<bool>| {
            let own = shape.iter().find_map(|e| e.flag(name)).or(table);
            own.or_else(|| rest.iter().find_map(|e| e.flag(name))).unwrap_or(false)
        };
        let size = attr("sz").and_then(|v| v.parse::<f64>().ok()).unwrap_or(1800.0) / 100.0;
        // A line without a fill cannot be seen.
        let hides_line = own.is_some_and(|e| e.at(&["a:uFill", "a:noFill"]).is_some());
        Style {
            size: size.clamp(1.0, 4000.0),
            bold: flag("b", self.styles.bold),
            italic: flag("i", self.styles.italic),
            underline: match own.and_then(|e| e.attr("u")) {
                _ if hides_line => false,
                // PowerPoint underlines its links, also in other colors.
                None if link.is_some() && !is_google && (keeps_color || !has_color) => true,
                _ => attr("u").is_some_and(|u| u != "none"),
            },
            strike: attr("strike").is_some_and(|s| s != "noStrike"),
            color,
            hollow: hollow.map(|line| line.1),
            highlight: own
                .and_then(|e| e.child("a:highlight"))
                .and_then(|e| look.palette.color_in(e)),
            latin: font("a:latin"),
            asian: font("a:ea"),
            symbol: own
                .and_then(|e| e.child("a:sym")?.attr("typeface"))
                .map(str::to_owned),
            language,
            shift: attr("baseline").and_then(share).unwrap_or(0.0),
            spacing: attr("spc").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 100.0,
            kerning: self.styles.maker != Maker::PowerPoint
                || attr("kern").and_then(|v| v.parse::<f64>().ok()).is_some_and(|v| v > 0.0 && size >= v / 100.0),
            caps: match attr("cap") {
                Some("all") => Caps::All,
                Some("small") => Caps::Small,
                _ => Caps::None,
            },
            link: link.map(|rel| rel.target.clone()),
        }
    }
}

/// How far the text of a shape is turned on top of the shape itself, in degrees.
pub fn turn_of(body: &Element) -> f64 {
    body.number("rot").unwrap_or(0.0) / ANGLE
}
