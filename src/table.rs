//! Tables, whose look comes from the cells and from the style of the table.

use crate::colors::Color;
use crate::shapes::EMU;
use crate::style::{Fill, Line, Look};
use crate::words::{Anchor, Direction, Maker, Styles, Words};
use crate::xml::{self, Element};

#[derive(Clone, Debug)]
pub struct Table {
    /// Widths in points.
    pub columns: Vec<f64>,
    pub rows: Vec<Row>,
    /// Lies behind all cells.
    pub fill: Fill,
}

#[derive(Clone, Debug)]
pub struct Row {
    /// The least height in points. Text can make a row higher.
    pub height: f64,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug)]
pub struct Cell {
    /// How many columns and rows it covers.
    pub span: (usize, usize),
    /// It lies under another cell.
    pub is_covered: bool,
    pub fill: Fill,
    /// Left, top, right and bottom.
    pub lines: [Option<Line>; 4],
    pub words: Words,
}

/// The style that new tables get, in six colors and gray.
const MEDIUM: [(&str, &str); 7] = [
    ("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", "accent1"),
    ("{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}", "accent2"),
    ("{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}", "accent3"),
    ("{00A15C55-8517-42AA-B614-E9B94910E393}", "accent4"),
    ("{7DF18680-E054-41AD-8BC1-D1AEF772440D}", "accent5"),
    ("{93296810-A885-4BE3-A3E7-6D5BEEA58F35}", "accent6"),
    ("{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}", "dk1"),
];
/// `Themed Style 1`, in six colors.
const THEMED: [(&str, &str); 6] = [
    ("{3C2FFA5D-87B4-456A-9821-1D502468CF0F}", "accent1"),
    ("{284E427A-3D55-4303-BF80-6455036E1DE7}", "accent2"),
    ("{69C7853C-536D-4A76-A0AE-DD22124D55A5}", "accent3"),
    ("{775DCB02-9BB8-47FD-8907-85C794F793BA}", "accent4"),
    ("{35758FB7-9AC5-4552-8A53-C91805E547FA}", "accent5"),
    ("{08FB837D-C827-4EFA-A057-4D05807E0F7C}", "accent6"),
];
/// Black lines around all cells. A table without a style looks like this in PowerPoint.
pub const GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";
/// The style without borders and fills.
pub const NO_STYLE: &str = "{2D5ABB26-0587-4C30-8999-92F81FD0307C}";
pub const USUAL_STYLE: &str = MEDIUM[0].0;

/// PowerPoint knows its own styles by heart, so files from other programs can use them without
/// describing them.
pub fn known_style(id: &str) -> Option<Element> {
    let line = |side: &str, color: &str, width: u32| {
        format!(
            r#"<a:{side}><a:ln w="{width}" cmpd="sng"><a:solidFill><a:schemeClr val="{color}"/></a:solidFill></a:ln></a:{side}>"#
        )
    };
    let sides = ["left", "right", "top", "bottom", "insideH", "insideV"];
    if id == GRID {
        let lines: String = sides.map(|side| line(side, "tx1", 12_700)).concat();
        return Some(xml::build(&format!(
            r#"<a:tblStyle styleId="{id}" styleName="No Style, Table Grid"><a:wholeTbl><a:tcTxStyle><a:schemeClr val="tx1"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{lines}</a:tcBdr><a:fill><a:noFill/></a:fill></a:tcStyle></a:wholeTbl></a:tblStyle>"#
        )));
    }
    if let Some((_, accent)) = THEMED.iter().find(|(known, _)| *known == id) {
        let line = |side: &str, index: u8, color: &str| {
            format!(r#"<a:{side}><a:lnRef idx="{index}"><a:schemeClr val="{color}"/></a:lnRef></a:{side}>"#)
        };
        let lines: String = sides.map(|side| line(side, 1, accent)).concat();
        let fill = |tint: &str| {
            format!(r#"<a:fill><a:solidFill><a:schemeClr val="{accent}">{tint}</a:schemeClr></a:solidFill></a:fill>"#)
        };
        let band = fill(r#"<a:alpha val="40000"/>"#);
        return Some(xml::build(&format!(
            r#"<a:tblStyle styleId="{id}" styleName="Themed Style 1"><a:tblBg><a:fillRef idx="2"><a:schemeClr val="{accent}"/></a:fillRef></a:tblBg><a:wholeTbl><a:tcTxStyle><a:fontRef idx="minor"/><a:schemeClr val="dk1"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{lines}</a:tcBdr><a:fill><a:noFill/></a:fill></a:tcStyle></a:wholeTbl><a:band1H><a:tcStyle><a:tcBdr/>{band}</a:tcStyle></a:band1H><a:band1V><a:tcStyle><a:tcBdr/>{band}</a:tcStyle></a:band1V><a:lastCol><a:tcTxStyle b="on"/></a:lastCol><a:firstCol><a:tcTxStyle b="on"/></a:firstCol><a:lastRow><a:tcTxStyle b="on"/><a:tcStyle><a:tcBdr>{}</a:tcBdr><a:fill><a:noFill/></a:fill></a:tcStyle></a:lastRow><a:firstRow><a:tcTxStyle b="on"><a:fontRef idx="minor"/><a:schemeClr val="lt1"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{}</a:tcBdr>{}</a:tcStyle></a:firstRow></a:tblStyle>"#,
            line("top", 2, accent),
            line("bottom", 2, "lt1"),
            fill(""),
        )));
    }
    let (_, accent) = MEDIUM.iter().find(|(known, _)| *known == id)?;
    let lines: String = sides.map(|side| line(side, "lt1", 12_700)).concat();
    let fill = |tint: &str| {
        format!(r#"<a:fill><a:solidFill><a:schemeClr val="{accent}">{tint}</a:schemeClr></a:solidFill></a:fill>"#)
    };
    let strong = |name: &str, border: String| {
        format!(
            r#"<a:{name}><a:tcTxStyle b="on"><a:fontRef idx="minor"/><a:schemeClr val="lt1"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{border}</a:tcBdr>{}</a:tcStyle></a:{name}>"#,
            fill("")
        )
    };
    let band = |name: &str| {
        format!(
            r#"<a:{name}><a:tcStyle><a:tcBdr/>{}</a:tcStyle></a:{name}>"#,
            fill(r#"<a:tint val="40000"/>"#)
        )
    };
    Some(xml::build(&format!(
        r#"<a:tblStyle styleId="{id}" styleName="Medium Style 2"><a:wholeTbl><a:tcTxStyle><a:fontRef idx="minor"/><a:schemeClr val="dk1"/></a:tcTxStyle><a:tcStyle><a:tcBdr>{lines}</a:tcBdr>{}</a:tcStyle></a:wholeTbl>{}{}{}{}{}{}</a:tblStyle>"#,
        fill(r#"<a:tint val="20000"/>"#),
        band("band1H"),
        band("band1V"),
        strong("lastCol", String::new()),
        strong("firstCol", String::new()),
        strong("lastRow", line("top", "lt1", 38_100)),
        strong("firstRow", line("bottom", "lt1", 38_100)),
    )))
}

/// The parts of a table style that apply to one cell, the most important one first.
struct Parts<'a> {
    parts: Vec<(&'static str, &'a Element)>,
    /// Whether the cell is at the left, top, right and bottom edge of the table.
    edges: [bool; 4],
}

impl<'a> Parts<'a> {
    fn text(&self, name: &str) -> Option<bool> {
        self.parts.iter().find_map(|(_, part)| part.child("a:tcTxStyle")?.attr(name)).map(|v| v == "on")
    }

    fn text_color(&self, look: &Look) -> Option<Color> {
        self.parts.iter().find_map(|(_, part)| look.palette.color_in(part.child("a:tcTxStyle")?))
    }

    fn fill(&self, look: &Look) -> Option<Fill> {
        self.parts.iter().find_map(|(_, part)| {
            let style = part.child("a:tcStyle")?;
            match (style.child("a:fill"), style.child("a:fillRef")) {
                (Some(fill), _) => look.fill_in(fill),
                (None, Some(reference)) => Some(look.fill_of_ref(reference)),
                _ => None,
            }
        })
    }

    fn line(&self, side: usize, look: &Look) -> Option<Line> {
        let outer = ["a:left", "a:top", "a:right", "a:bottom"][side];
        let inner = if side.is_multiple_of(2) { "a:insideV" } else { "a:insideH" };
        self.parts.iter().find_map(|(name, part)| {
            let borders = part.at(&["a:tcStyle", "a:tcBdr"])?;
            // The first row has a bottom edge of its own, but between its cells are inside lines.
            let is_edge = self.edges[side]
                || matches!((*name, side), ("a:firstRow", 1 | 3) | ("a:lastRow", 1 | 3))
                || matches!((*name, side), ("a:firstCol", 0 | 2) | ("a:lastCol", 0 | 2))
                || matches!((*name, side), ("a:band1H", 1 | 3) | ("a:band1V", 0 | 2));
            let border = borders.child(if is_edge { outer } else { inner })?;
            match (border.child("a:ln"), border.child("a:lnRef")) {
                (Some(line), _) => Some(look.line(&[line], None)),
                (None, Some(reference)) => Some(look.line(&[], Some(reference))),
                _ => None,
            }
        })?
    }
}

/// Reads `a:tbl`.
pub fn read<'a>(e: &'a Element, styles: &Styles<'a>, known: Option<&Element>) -> Table {
    let look = &styles.look;
    let properties = e.child("a:tblPr");
    let id = properties.and_then(|p| p.child("a:tableStyleId")).map(Element::text);
    let id = id.unwrap_or_else(|| if styles.maker == Maker::PowerPoint { GRID.to_owned() } else { String::new() });
    let in_file = known.and_then(|k| k.all("a:tblStyle").find(|s| s.attr("styleId") == Some(id.trim())));
    let style = in_file.cloned().or_else(|| known_style(id.trim()));
    let has = |name: &str| properties.and_then(|p| p.flag(name)).unwrap_or(false);

    let columns: Vec<f64> = e
        .child("a:tblGrid")
        .into_iter()
        .flat_map(Element::elements)
        .filter(|column| column.name == "a:gridCol")
        .map(|column| (column.number("w").unwrap_or(0.0) / EMU).max(1.0))
        .collect();
    let row_count = e.all("a:tr").count();
    let mut rows = Vec::new();
    for (y, tr) in e.all("a:tr").enumerate() {
        let mut cells = Vec::new();
        for (x, tc) in tr.all("a:tc").enumerate().take(columns.len()) {
            let span = |name: &str, most: usize| {
                (tc.number(name).unwrap_or(1.0) as usize).clamp(1, most.max(1))
            };
            let span = (span("gridSpan", columns.len() - x), span("rowSpan", row_count - y));
            let (last_x, last_y) = (x + span.0 == columns.len(), y + span.1 == row_count);
            let edges = [x == 0, y == 0, last_x, last_y];

            let (is_first_row, is_last_row) = (y == 0 && has("firstRow"), last_y && has("lastRow"));
            let (is_first_col, is_last_col) = (x == 0 && has("firstCol"), last_x && has("lastCol"));
            let is_band = |on: bool, first: bool, index: usize| on && (index - first as usize).is_multiple_of(2);
            let is_plain = !is_first_row && !is_last_row;
            let applies = [
                ("a:firstRow", is_first_row),
                ("a:lastRow", is_last_row),
                ("a:firstCol", is_first_col),
                ("a:lastCol", is_last_col),
                ("a:band1H", is_plain && is_band(has("bandRow"), has("firstRow"), y)),
                ("a:band2H", is_plain && has("bandRow") && !is_band(true, has("firstRow"), y)),
                ("a:band1V", is_plain && is_band(has("bandCol"), has("firstCol") && x > 0, x)),
                ("a:band2V", is_plain && has("bandCol") && !is_band(true, has("firstCol") && x > 0, x)),
                ("a:wholeTbl", true),
            ];
            let parts = applies.iter().filter(|(_, applies)| *applies);
            let parts = parts.filter_map(|(name, _)| Some((*name, style.as_ref()?.child(name)?)));
            let parts = Parts { parts: parts.collect(), edges };
            cells.push(read_cell(tc, styles, look, &parts, span));
        }
        let height = (tr.number("h").unwrap_or(0.0) / EMU).max(1.0);
        rows.push(Row { height, cells });
    }
    let back = style.as_ref().and_then(|style| style.child("a:tblBg"));
    let fill = back.and_then(|back| match back.child("a:fillRef") {
        Some(reference) => Some(look.fill_of_ref(reference)),
        None => look.fill_in(back.child("a:fill")?),
    });
    Table { columns, rows, fill: fill.unwrap_or_default() }
}

fn read_cell<'a>(
    tc: &'a Element,
    styles: &Styles<'a>,
    look: &Look,
    parts: &Parts,
    span: (usize, usize),
) -> Cell {
    let own = tc.child("a:tcPr");
    let lines = ["a:lnL", "a:lnT", "a:lnR", "a:lnB"];
    let lines = std::array::from_fn(|side| {
        let line = own.and_then(|p| p.child(lines[side]));
        // A line without a fill says nothing, so the one of the style stays.
        let line = line.filter(|line| look.fill_in(line).is_some());
        match line {
            Some(line) => look.line(&[line], None),
            None => parts.line(side, look),
        }
    });
    let styles = Styles {
        color: parts.text_color(look),
        bold: parts.text("b"),
        italic: parts.text("i"),
        ..styles.clone()
    };
    static EMPTY: std::sync::OnceLock<Element> = std::sync::OnceLock::new();
    let empty = EMPTY.get_or_init(|| xml::build("<a:txBody><a:p/></a:txBody>"));
    let mut words = match tc.child("a:txBody") {
        Some(body) => styles.words(body),
        None => styles.words(empty),
    };
    // Cells keep these next to their borders, not next to the text.
    let inset = |name: &str, usual: f64| own.and_then(|p| p.number(name)).unwrap_or(usual) / EMU;
    words.insets = [
        inset("marL", 91_440.0),
        inset("marT", 45_720.0),
        inset("marR", 91_440.0),
        inset("marB", 45_720.0),
    ];
    words.direction = Direction::named(own.and_then(|p| p.attr("vert")));
    words.anchor = match own.and_then(|p| p.attr("anchor")) {
        Some("ctr") => Anchor::Middle,
        Some("b") => Anchor::Bottom,
        _ => Anchor::Top,
    };
    Cell {
        span,
        is_covered: ["hMerge", "vMerge"].iter().any(|name| tc.flag(name).unwrap_or(false)),
        fill: own.and_then(|p| look.fill_in(p)).or_else(|| parts.fill(look)).unwrap_or_default(),
        lines,
        words,
    }
}
