//! Charts. The numbers are saved in the presentation next to the spreadsheet they come from.

use crate::canvas::{Area, Canvas, Paint};
use crate::colors::{Color, Palette, share};
use crate::numbers;
use crate::style::{Fill, Line, Look};
use crate::text::Label;
use crate::words::{Caps, Style};
use crate::xml::Element;
use std::f32::consts::PI;
use std::sync::Arc;
use tiny_skia::{FillRule, Path, PathBuilder, Transform};

#[derive(Clone, Debug)]
pub struct Chart {
    title: Option<String>,
    title_style: Style,
    legend: Option<Legend>,
    plots: Vec<Plot>,
    axes: Vec<Axis>,
    /// The part of the chart that the axes enclose: left, top, width and height from 0 to 1.
    inner: Option<[f32; 4]>,
    style: Style,
    pub fill: Fill,
    pub line: Option<Line>,
    plot_fill: Fill,
}

#[derive(Clone, Debug)]
struct Legend {
    side: Side,
    style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bars,
    Lines,
    Areas,
    Pie,
    Scatter,
    Bubbles,
    Radar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stack {
    No,
    Sum,
    Share,
}

#[derive(Clone, Debug)]
struct Plot {
    kind: Kind,
    is_sideways: bool,
    stack: Stack,
    /// The space between groups of bars, as a share of the width of a bar.
    gap: f32,
    overlap: f32,
    hole: f32,
    start: f32,
    series: Vec<Series>,
    axes: Vec<String>,
}

#[derive(Clone, Debug)]
struct Series {
    name: String,
    values: Vec<Option<f64>>,
    names: Vec<String>,
    /// For scatter charts, where things are from left to right.
    across: Vec<Option<f64>>,
    sizes: Vec<Option<f64>>,
    color: Color,
    line: Option<Line>,
    has_fill: bool,
    points: Vec<(usize, Color)>,
    /// The sign at every point, and its size.
    marker: Option<(String, f32)>,
    is_smooth: bool,
    labels: Option<Labels>,
    format: String,
}

#[derive(Clone, Debug)]
struct Labels {
    value: bool,
    share: bool,
    name: bool,
    series: bool,
    format: Option<String>,
    style: Style,
}

#[derive(Clone, Debug)]
struct Axis {
    id: String,
    is_value: bool,
    is_hidden: bool,
    side: Side,
    low: Option<f64>,
    high: Option<f64>,
    step: Option<f64>,
    is_reversed: bool,
    format: Option<String>,
    grid: Option<Line>,
    line: Option<Line>,
    title: Option<String>,
    style: Style,
    has_labels: bool,
    has_ticks: bool,
}

/// Reads the part with a chart. `outside` is the look of the slide it is on.
pub fn read(part: &str, outside: &Look) -> Option<Chart> {
    let root = outside.package.xml(part)?;
    let chart = root.child("c:chart")?;
    let look = Look { rels: Arc::new(outside.package.rels(part)), ..outside.clone() };
    let area = chart.child("c:plotArea")?;

    let text_color = look.palette.named("tx1").unwrap_or(Color::BLACK);
    let usual = Style {
        size: 10.0,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        color: text_color,
        hollow: None,
        highlight: None,
        latin: look.font("+mn-lt", None),
        asian: look.font("+mn-ea", None),
        symbol: None,
        language: None,
        shift: 0.0,
        spacing: 0.0,
        kerning: true,
        caps: Caps::None,
        link: None,
    };
    let style = text_style(root, &usual, &look);
    let axes: Vec<Axis> = area.elements().filter_map(|e| read_axis(e, &style, &look)).collect();
    let mut plots: Vec<Plot> = Vec::new();
    let mut index = 0;
    for e in area.elements() {
        if let Some(plot) = read_plot(e, &style, &look, &mut index) {
            plots.push(plot);
        }
    }
    if plots.iter().all(|p| p.series.is_empty()) {
        return None;
    }
    let usual_title = Style { size: style.size * 1.2, bold: true, ..style.clone() };
    let title = chart.child("c:title");
    let is_titled = !chart.child("c:autoTitleDeleted").is_some_and(|e| e.flag("val") == Some(true));
    let only = plots.iter().flat_map(|p| &p.series);
    // A chart with a single row of numbers is named after that.
    let mut names = only.map(|s| s.name.clone());
    let first = names.next().filter(|_| names.next().is_none());
    let title_text = match title {
        Some(title) => Some(rich_text(title).or(first).unwrap_or_else(|| "Chart Title".to_owned())),
        None => first,
    };
    let legend = chart.child("c:legend").map(|e| Legend {
        side: match e.child("c:legendPos").and_then(|p| p.attr("val")) {
            Some("l") => Side::Left,
            Some("t") => Side::Top,
            Some("b") => Side::Bottom,
            _ => Side::Right,
        },
        style: text_style(e, &style, &look),
    });
    let shape = |e: &Element| {
        let properties = e.child("c:spPr");
        let fill = properties.and_then(|p| look.fill_in(p));
        let line = properties.and_then(|p| p.child("a:ln")).and_then(|line| look.line(&[line], None));
        (fill.unwrap_or_default(), line)
    };
    let (fill, line) = shape(root);
    let inner = area.at(&["c:layout", "c:manualLayout"]).and_then(|l| {
        let part = |name: &str| l.child(name)?.number("val").map(|v| v as f32);
        let is_inner = l.child("c:layoutTarget").and_then(|t| t.attr("val")) == Some("inner");
        let place = [part("c:x")?, part("c:y")?, part("c:w")?, part("c:h")?];
        (is_inner && place[2] > 0.05 && place[3] > 0.05).then_some(place)
    });
    Some(Chart {
        title: title_text.filter(|t| is_titled && !t.is_empty()),
        title_style: title.map_or(usual_title.clone(), |t| text_style(t, &usual_title, &look)),
        legend,
        plots,
        axes,
        inner,
        style,
        fill,
        line,
        plot_fill: shape(area).0,
    })
}

/// The style of text in a part of a chart, from `c:txPr` or from the text itself.
fn text_style(e: &Element, usual: &Style, look: &Look) -> Style {
    let in_text = || e.at(&["c:tx", "c:rich", "a:p"]);
    let paragraph = e.at(&["c:txPr", "a:p"]).or_else(in_text);
    let general = paragraph.and_then(|p| p.at(&["a:pPr", "a:defRPr"]));
    let own = paragraph.and_then(|p| p.at(&["a:r", "a:rPr"]));
    let mut style = usual.clone();
    for run in [general, own].into_iter().flatten() {
        if let Some(size) = run.number("sz") {
            style.size = size / 100.0;
        }
        style.bold = run.flag("b").unwrap_or(style.bold);
        style.italic = run.flag("i").unwrap_or(style.italic);
        style.color = look.fill_in(run).and_then(|f| f.color()).unwrap_or(style.color);
        let font = |name| look.font(run.child(name)?.attr("typeface")?, None);
        style.latin = font("a:latin").or(style.latin);
        style.asian = font("a:ea").or(style.asian);
    }
    style
}

fn rich_text(e: &Element) -> Option<String> {
    let rich = e.at(&["c:tx", "c:rich"])?;
    let line = |p: &Element| -> String {
        let runs = p.elements().filter(|r| matches!(r.name.as_str(), "a:r" | "a:fld"));
        runs.filter_map(|r| r.child("a:t")).map(Element::text).collect()
    };
    Some(rich.all("a:p").map(line).collect::<Vec<_>>().join("\n"))
}

fn value(e: &Element, name: &str) -> Option<f64> {
    e.child(name)?.number("val")
}

fn is_on(e: &Element, name: &str) -> bool {
    e.child(name).is_some_and(|e| e.flag("val").unwrap_or(true))
}

fn read_axis(e: &Element, style: &Style, look: &Look) -> Option<Axis> {
    if !matches!(e.local(), "valAx" | "catAx" | "dateAx" | "serAx") {
        return None;
    }
    let scale = e.child("c:scaling")?;
    let gray = || Line::solid(0.75, Color::rgb(0x86, 0x86, 0x86));
    let line_of = |e: Option<&Element>| match e.and_then(|e| e.at(&["c:spPr", "a:ln"])) {
        Some(line) => look.line(&[line], None),
        None => Some(gray()),
    };
    Some(Axis {
        id: e.child("c:axId")?.attr("val")?.to_owned(),
        is_value: e.local() == "valAx",
        is_hidden: is_on(e, "c:delete"),
        side: match e.child("c:axPos").and_then(|p| p.attr("val")) {
            Some("l") => Side::Left,
            Some("r") => Side::Right,
            Some("t") => Side::Top,
            _ => Side::Bottom,
        },
        low: value(scale, "c:min"),
        high: value(scale, "c:max"),
        step: value(e, "c:majorUnit").filter(|step| *step > 0.0),
        is_reversed: scale.child("c:orientation").and_then(|o| o.attr("val")) == Some("maxMin"),
        format: e
            .child("c:numFmt")
            .filter(|f| f.flag("sourceLinked") != Some(true))
            .and_then(|f| f.attr("formatCode"))
            .map(str::to_owned),
        grid: e.child("c:majorGridlines").and_then(|grid| line_of(Some(grid))),
        line: line_of(Some(e)),
        title: e.child("c:title").and_then(rich_text),
        style: text_style(e, style, look),
        has_labels: e.child("c:tickLblPos").and_then(|p| p.attr("val")) != Some("none"),
        has_ticks: e.child("c:majorTickMark").and_then(|p| p.attr("val")) != Some("none"),
    })
}

/// The color of a row of numbers that has none of its own.
fn usual_color(palette: &Palette, index: usize) -> Color {
    let accent = palette.named(&format!("accent{}", index % 6 + 1));
    let color = accent.unwrap_or(Color::rgb(0x44, 0x72, 0xC4));
    match index / 6 {
        0 => color,
        round if round % 2 == 1 => color.mix(Color::BLACK, 0.35),
        _ => color.mix(Color::WHITE, 0.4),
    }
}

fn read_plot(e: &Element, style: &Style, look: &Look, index: &mut usize) -> Option<Plot> {
    let kind = match e.local() {
        "barChart" | "bar3DChart" => Kind::Bars,
        "lineChart" | "line3DChart" | "stockChart" => Kind::Lines,
        "areaChart" | "area3DChart" => Kind::Areas,
        "pieChart" | "pie3DChart" | "doughnutChart" | "ofPieChart" => Kind::Pie,
        "scatterChart" => Kind::Scatter,
        "bubbleChart" => Kind::Bubbles,
        "radarChart" => Kind::Radar,
        _ => return None,
    };
    let stack = match e.child("c:grouping").and_then(|g| g.attr("val")) {
        Some("stacked") => Stack::Sum,
        Some("percentStacked") => Stack::Share,
        _ => Stack::No,
    };
    let labels = |e: &Element| -> Option<Labels> {
        let e = e.child("c:dLbls").filter(|l| !is_on(l, "c:delete"))?;
        let labels = Labels {
            value: is_on(e, "c:showVal"),
            share: is_on(e, "c:showPercent"),
            name: is_on(e, "c:showCatName"),
            series: is_on(e, "c:showSerName"),
            format: e
                .child("c:numFmt")
                .filter(|f| f.flag("sourceLinked") != Some(true))
                .and_then(|f| f.attr("formatCode"))
                .map(str::to_owned),
            style: text_style(e, style, look),
        };
        (labels.value || labels.share || labels.name || labels.series).then_some(labels)
    };
    let general = labels(e);
    let is_filled_radar = e.child("c:radarStyle").and_then(|s| s.attr("val")) == Some("filled");
    let hides_lines = e.child("c:scatterStyle").and_then(|s| s.attr("val")) == Some("marker");
    let varies = is_on(e, "c:varyColors") && (kind == Kind::Pie || e.all("c:ser").count() == 1);

    let mut series = Vec::new();
    for ser in e.all("c:ser") {
        let order = value(ser, "c:idx").map_or(*index, |i| i as usize);
        *index += 1;
        let (names, _) = ser.child("c:cat").map(text_values).unwrap_or_default();
        let source = ser.child("c:val").or_else(|| ser.child("c:yVal"));
        let (values, format) = source.map(number_values).unwrap_or_default();
        let properties = ser.child("c:spPr");
        let fill = properties.and_then(|p| look.fill_in(p));
        let own_line = properties.and_then(|p| p.child("a:ln"));
        let hides_line = own_line.is_some_and(|line| line.child("a:noFill").is_some());
        let is_line = matches!(kind, Kind::Lines | Kind::Scatter | Kind::Radar);
        let line = own_line.and_then(|line| look.line(&[line], None));
        let color = match (is_line, &line, &fill) {
            (true, Some(line), _) => line.fill.color(),
            (true, None, _) => ser
                .at(&["c:marker", "c:spPr"])
                .and_then(|m| look.fill_in(m)?.color()),
            (false, _, Some(fill)) => fill.color(),
            _ => None,
        };
        let color = color.unwrap_or_else(|| usual_color(&look.palette, order));
        let mut points: Vec<(usize, Color)> = ser
            .all("c:dPt")
            .filter_map(|point| {
                let fill = look.fill_in(point.child("c:spPr")?)?;
                Some((value(point, "c:idx")? as usize, fill.color()?))
            })
            .collect();
        if varies && fill.is_none() {
            for i in 0..values.len() {
                if !points.iter().any(|p| p.0 == i) {
                    points.push((i, usual_color(&look.palette, i)));
                }
            }
        }
        let symbol = ser.at(&["c:marker", "c:symbol"]).and_then(|s| s.attr("val"));
        let has_marker = match kind {
            Kind::Lines => symbol.is_some() || is_on(e, "c:marker"),
            Kind::Scatter => true,
            Kind::Radar => symbol.is_some(),
            _ => false,
        };
        let marker = symbol.filter(|symbol| *symbol != "auto").unwrap_or(MARKERS[order % MARKERS.len()]);
        let marker_size = ser.child("c:marker").and_then(|marker| value(marker, "c:size"));
        let marker_size = marker_size.unwrap_or(if symbol.is_some() { 5.0 } else { 7.0 }) as f32;
        let usual_line = Line::solid(2.25, color);
        series.push(Series {
            name: ser.child("c:tx").map(text_values).and_then(|t| t.0.into_iter().next()).unwrap_or_default(),
            values,
            names,
            across: ser
                .child("c:xVal")
                .map(|e| number_values(e).0)
                .filter(|values| values.iter().any(Option::is_some))
                .unwrap_or_default(),
            sizes: ser.child("c:bubbleSize").map(number_values).unwrap_or_default().0,
            color,
            line: match is_line {
                true if hides_line || hides_lines && line.is_none() => None,
                true => Some(line.unwrap_or(usual_line)),
                false => line,
            },
            has_fill: match kind {
                Kind::Radar => is_filled_radar,
                _ => fill != Some(Fill::None),
            },
            points,
            marker: (has_marker && marker != "none").then(|| (marker.to_owned(), marker_size)),
            is_smooth: is_on(ser, "c:smooth"),
            labels: if ser.child("c:dLbls").is_some() { labels(ser) } else { general.clone() },
            format,
        });
    }
    let part = |name: &str, usual: f64| (value(e, name).unwrap_or(usual) / 100.0) as f32;
    Some(Plot {
        kind,
        is_sideways: e.child("c:barDir").and_then(|d| d.attr("val")) == Some("bar"),
        stack,
        gap: part("c:gapWidth", 150.0).clamp(0.0, 5.0),
        overlap: part("c:overlap", if stack == Stack::No { 0.0 } else { 100.0 }).clamp(-1.0, 1.0),
        hole: if e.local() == "doughnutChart" { part("c:holeSize", 50.0).clamp(0.1, 0.9) } else { 0.0 },
        start: value(e, "c:firstSliceAng").unwrap_or(0.0) as f32,
        series,
        axes: e.all("c:axId").filter_map(|a| a.attr("val")).map(str::to_owned).collect(),
    })
}

/// The points of the saved copy inside `c:cat`, `c:val` and the like, and their format.
fn cached(e: &Element) -> (Vec<Option<String>>, String) {
    let Some(cache) = e.elements().find_map(|source| match source.local() {
        "numRef" | "strRef" | "multiLvlStrRef" => source.elements().find(|c| c.local().ends_with("Cache")),
        "numLit" | "strLit" => Some(source),
        _ => None,
    }) else {
        return Default::default();
    };
    let format = cache.child("c:formatCode").map(Element::text).unwrap_or_default();
    let points = cache.child("c:lvl").unwrap_or(cache);
    let count = value(cache, "c:ptCount").unwrap_or(0.0).clamp(0.0, 10_000.0) as usize;
    let mut texts = vec![None; count];
    for point in points.all("c:pt") {
        let index = point.number("idx").unwrap_or(0.0) as usize;
        if let (Some(place), Some(text)) = (texts.get_mut(index), point.child("c:v")) {
            *place = Some(text.text());
        }
    }
    (texts, format)
}

fn text_values(e: &Element) -> (Vec<String>, String) {
    if let Some(text) = e.child("c:v") {
        return (vec![text.text()], String::new());
    }
    let (texts, format) = cached(e);
    let is_number = e.child("c:numRef").is_some();
    let texts = texts.into_iter().map(Option::unwrap_or_default).map(|text| {
        let number = text.parse::<f64>().ok().filter(|_| is_number);
        number.map_or(text, |number| numbers::format(number, &format))
    });
    (texts.collect(), format)
}

fn number_values(e: &Element) -> (Vec<Option<f64>>, String) {
    let (texts, format) = cached(e);
    let number = |text: Option<String>| {
        let text = text?;
        // Percentages are written out now and then.
        text.trim().parse().ok().or_else(|| share(&text)).filter(|n: &f64| n.is_finite())
    };
    (texts.into_iter().map(number).collect(), format)
}

/// The signs that PowerPoint gives to one series after the other.
const MARKERS: [&str; 6] = ["diamond", "square", "triangle", "x", "star", "circle"];

/// The numbers along an axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    low: f64,
    high: f64,
    step: f64,
}

impl Scale {
    /// Finds round numbers around the values with at most `count` steps, like PowerPoint.
    fn new(low: f64, high: f64, axis: Option<&Axis>, count: f64) -> Scale {
        let (mut from, mut to) = if low.is_finite() && high.is_finite() { (low, high) } else { (0.0, 1.0) };
        // Bars and lines begin at zero, unless all values are far from it.
        if from > 0.0 && (to - from) > to / 6.0 || from >= 0.0 && from == to {
            from = 0.0;
        }
        if to < 0.0 && (to - from) > -from / 6.0 || to <= 0.0 && from == to {
            to = 0.0;
        }
        if from == to {
            to = from + 1.0;
        }
        // The highest bar does not touch the top.
        let size = to - from;
        if from > 0.0 { from -= size / 2.0 } else if from < 0.0 { from -= size * 0.05 }
        if to < 0.0 { to += size / 2.0 } else if to > 0.0 { to += size * 0.05 }
        let (fixed_low, fixed_high) = (axis.and_then(|a| a.low), axis.and_then(|a| a.high));
        let from = fixed_low.unwrap_or(from);
        let to = fixed_high.unwrap_or(to).max(from + 1e-9);
        let ends = |step: f64| {
            let low = fixed_low.unwrap_or_else(|| (from / step + 1e-9).floor() * step);
            let high = fixed_high.unwrap_or_else(|| (to / step - 1e-9).ceil() * step);
            (low, high.max(low + step * 0.01))
        };
        let fits = |step: &f64, count: f64| {
            let (low, high) = ends(*step);
            (high - low) / step <= count + 1e-6
        };
        let round = |count: f64| {
            let size = 10f64.powf(((to - from) / count).log10().floor());
            let steps = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0].map(|s| s * size);
            steps.into_iter().find(|step| fits(step, count)).unwrap_or(size * 50.0)
        };
        let step = axis.and_then(|a| a.step).filter(|step| fits(step, 200.0));
        let step = step.unwrap_or_else(|| round(count.max(1.0)));
        let (low, high) = ends(step);
        Scale { low, high, step }
    }

    fn place(&self, value: f64) -> f32 {
        ((value - self.low) / (self.high - self.low)) as f32
    }

    fn ticks(&self) -> impl Iterator<Item = f64> {
        let count = ((self.high - self.low) / self.step + 1e-6).floor() as usize;
        (0..=count.min(500)).map(|i| self.low + self.step * i as f64)
    }
}

/// The canvas together with where the chart is on it.
struct Board<'a> {
    canvas: &'a mut dyn Canvas,
    at: Transform,
}

impl Board<'_> {
    fn fill(&mut self, path: Option<Path>, color: Color) {
        if let Some(path) = path {
            self.canvas.fill(&path, &Paint::Solid(color), FillRule::Winding, self.at);
        }
    }

    fn stroke(&mut self, path: Option<Path>, line: &Line) {
        if let (Some(path), Some(color)) = (path, line.fill.color()) {
            let stroke = crate::render::stroke_of(line);
            self.canvas.stroke(&path, &Paint::Solid(color), &stroke, self.at);
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), line: &Line) {
        self.stroke(polyline(&[from, to]), line);
    }

    /// Draws text around a point: 0 puts it right of or below the point, 1 left or above.
    fn text(&mut self, text: &str, style: &Style, x: f32, y: f32, align: (f32, f32)) {
        let label = Label::new(text, style);
        let (dx, dy) = (label.width() * align.0, label.height() * align.1);
        label.draw(self.canvas, self.at.pre_translate(x - dx, y - dy));
    }
}

fn polyline(points: &[(f32, f32)]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for (index, &(x, y)) in points.iter().enumerate() {
        if index == 0 { builder.move_to(x, y) } else { builder.line_to(x, y) }
    }
    builder.finish()
}

/// A line through all points without corners.
fn smooth_line(points: &[(f32, f32)]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
    let first = points.first()?;
    builder.move_to(first.0, first.1);
    for i in 0..points.len() as isize - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let ahead = |p: f32, from: f32, to: f32, side: f32| p + side * (to - from) / 6.0;
        builder.cubic_to(
            ahead(b.0, a.0, c.0, 1.0),
            ahead(b.1, a.1, c.1, 1.0),
            ahead(c.0, b.0, d.0, -1.0),
            ahead(c.1, b.1, d.1, -1.0),
            c.0,
            c.1,
        );
    }
    builder.finish()
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Path> {
    Area { x: x0.min(x1), y: y0.min(y1), w: (x1 - x0).abs(), h: (y1 - y0).abs() }.path()
}

/// A slice of a ring, with angles clockwise from the top in degrees.
fn slice(center: (f32, f32), radius: f32, hole: f32, from: f32, sweep: f32) -> Option<Path> {
    let mut builder = PathBuilder::new();
    let steps = ((sweep.abs() / 3.0).ceil() as usize).max(2);
    let on = |radius: f32, step: usize| {
        let angle = (from + sweep * step as f32 / steps as f32 - 90.0) * PI / 180.0;
        (center.0 + radius * angle.cos(), center.1 + radius * angle.sin())
    };
    let start = on(radius, 0);
    builder.move_to(start.0, start.1);
    for step in 1..=steps {
        let (x, y) = on(radius, step);
        builder.line_to(x, y);
    }
    if hole > 0.0 {
        for step in (0..=steps).rev() {
            let (x, y) = on(radius * hole, step);
            builder.line_to(x, y);
        }
    } else if sweep.abs() < 359.9 {
        builder.line_to(center.0, center.1);
    }
    builder.close();
    builder.finish()
}

impl Chart {
    pub fn draw(&self, canvas: &mut dyn Canvas, width: f64, height: f64, at: Transform) {
        let (width, height) = (width as f32, height as f32);
        let mut board = Board { canvas, at };
        let mut area = [8.0, 8.0, width - 8.0, height - 8.0];
        if let Some(title) = &self.title {
            for part in wrap(title, &self.title_style, width * 0.8) {
                board.text(&part, &self.title_style, width / 2.0, area[1], (0.5, 0.0));
                area[1] += Label::new(&part, &self.title_style).height();
            }
            area[1] += 6.0;
        }
        self.draw_legend(&mut board, &mut area);
        let inner = self.inner.map(|[x, y, w, h]| {
            [x * width, y * height, (x + w) * width, (y + h) * height]
        });
        match self.plots[0].kind {
            Kind::Pie => self.draw_pie(&mut board, inner.unwrap_or(area)),
            Kind::Radar => self.draw_radar(&mut board, inner.unwrap_or(area)),
            _ => self.draw_grid(&mut board, area, inner),
        }
    }

    fn draw_legend(&self, board: &mut Board, area: &mut [f32; 4]) {
        let Some(legend) = &self.legend else { return };
        let mut entries: Vec<(String, Color, bool)> = Vec::new();
        for plot in &self.plots {
            for (index, series) in plot.series.iter().enumerate() {
                let is_line = matches!(plot.kind, Kind::Lines | Kind::Scatter | Kind::Radar);
                if series.points.len() > 1 && (plot.kind == Kind::Pie || plot.series.len() == 1) {
                    if index == 0 {
                        for (i, name) in series.names.iter().enumerate() {
                            entries.push((name.clone(), series.color_of(i), false));
                        }
                    }
                } else {
                    entries.push((series.name.clone(), series.color, is_line && series.line.is_some()));
                }
            }
        }
        let labels: Vec<Label> = entries.iter().map(|e| Label::new(&e.0, &legend.style)).collect();
        let size = legend.style.size as f32;
        let (key, gap) = (size * 0.7, size * 0.5);
        let height = labels.iter().map(Label::height).fold(0.0, f32::max) + 2.0;
        let mut draw = |x: f32, y: f32, index: usize| {
            let (_, color, is_line) = &entries[index];
            let middle = y + height / 2.0;
            if *is_line {
                board.fill(rect(x - key * 0.4, middle - 1.0, x + key * 1.4, middle + 1.0), *color);
            } else {
                board.fill(rect(x, middle - key / 2.0, x + key, middle + key / 2.0), *color);
            }
            let place = board.at.pre_translate(x + key + gap, y + 1.0);
            labels[index].draw(board.canvas, place);
        };
        let widest = labels.iter().map(Label::width).fold(0.0, f32::max) + key + gap;
        match legend.side {
            Side::Left | Side::Right => {
                let widest = widest.min((area[2] - area[0]) * 0.4);
                let x = if legend.side == Side::Left { area[0] + 4.0 } else { area[2] - widest };
                let total = height * entries.len() as f32;
                let y = ((area[1] + area[3] - total) / 2.0).max(area[1]);
                (0..entries.len()).for_each(|i| draw(x, y + height * i as f32, i));
                if legend.side == Side::Left {
                    area[0] += widest + 10.0;
                } else {
                    area[2] -= widest + 10.0;
                }
            }
            Side::Top | Side::Bottom => {
                // In as many rows as needed.
                let room = area[2] - area[0];
                let own = |i: usize| labels[i].width() + key + gap * 3.0;
                let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
                let mut used = 0.0;
                for i in 0..entries.len() {
                    if used + own(i) > room && used > 0.0 {
                        rows.push(Vec::new());
                        used = 0.0;
                    }
                    used += own(i);
                    rows.last_mut().expect("never empty").push(i);
                }
                let total = height * rows.len() as f32;
                let top = if legend.side == Side::Top { area[1] } else { area[3] - total };
                for (index, row) in rows.iter().enumerate() {
                    let width: f32 = row.iter().map(|&i| own(i)).sum::<f32>() - gap * 2.0;
                    let mut x = area[0] + (room - width) / 2.0;
                    for &i in row {
                        draw(x, top + height * index as f32, i);
                        x += own(i);
                    }
                }
                if legend.side == Side::Top {
                    area[1] += total + 6.0;
                } else {
                    area[3] -= total + 6.0;
                }
            }
        }
    }

    fn draw_pie(&self, board: &mut Board, area: [f32; 4]) {
        let plot = &self.plots[0];
        let center = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
        let radius = ((area[2] - area[0]).min(area[3] - area[1]) / 2.0 - 4.0).max(4.0);
        let rings = if plot.hole > 0.0 { plot.series.len() } else { 1 };
        for (ring, series) in plot.series.iter().take(rings).enumerate() {
            // Rings lie inside each other, the first one innermost.
            let width = (1.0 - plot.hole) / rings as f32;
            let outer = plot.hole + width * (ring + 1) as f32;
            let hole = if plot.hole > 0.0 { (outer - width) / outer } else { 0.0 };
            let outer = radius * if plot.hole > 0.0 { outer } else { 1.0 };
            let values = series.values.iter().map(|v| v.unwrap_or(0.0).abs());
            let total: f64 = values.clone().sum::<f64>().max(1e-12);
            let mut from = plot.start;
            for (index, value) in values.enumerate() {
                let sweep = (value / total * 360.0) as f32;
                if sweep <= 0.0 {
                    continue;
                }
                let path = slice(center, outer, hole, from, sweep);
                board.fill(path.clone(), series.color_of(index));
                if let Some(line) = &series.line {
                    board.stroke(path, line);
                }
                if let Some(labels) = &series.labels {
                    let text = labels.text(series, index, value, Some(value / total));
                    let angle = (from + sweep / 2.0 - 90.0) * PI / 180.0;
                    let far = outer * if hole > 0.0 { (1.0 + hole) / 2.0 } else { 0.68 };
                    let (x, y) = (center.0 + far * angle.cos(), center.1 + far * angle.sin());
                    board.text(&text, &labels.style, x, y, (0.5, 0.5));
                }
                from += sweep;
            }
        }
    }

    fn draw_radar(&self, board: &mut Board, area: [f32; 4]) {
        let plot = &self.plots[0];
        let axis = self.axes.iter().find(|a| a.is_value);
        let count = plot.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        if count < 2 {
            return;
        }
        let (low, high) = range(plot.series.iter().flat_map(|s| s.values.iter().flatten().copied()));
        let scale = Scale::new(low.min(0.0), high, axis, 5.0);
        let center = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
        let room = self.style.size as f32 * 1.8;
        let radius = ((area[2] - area[0]).min(area[3] - area[1]) / 2.0 - room).max(4.0);
        let on = |index: usize, far: f32| {
            let angle = (index as f32 / count as f32 * 2.0 - 0.5) * PI;
            (center.0 + radius * far * angle.cos(), center.1 + radius * far * angle.sin())
        };
        let ring = |far: &dyn Fn(usize) -> f32| {
            let points: Vec<_> = (0..=count).map(|i| on(i % count, far(i % count))).collect();
            polyline(&points)
        };
        if let Some(grid) = axis.and_then(|a| a.grid.as_ref()) {
            for tick in scale.ticks() {
                board.stroke(ring(&|_| scale.place(tick)), grid);
            }
            (0..count).for_each(|i| board.line(center, on(i, 1.0), grid));
        }
        for series in &plot.series {
            let far = |i: usize| scale.place(series.values.get(i).copied().flatten().unwrap_or(0.0)).max(0.0);
            if series.has_fill {
                board.fill(ring(&far), series.color);
            } else if let Some(line) = &series.line {
                board.stroke(ring(&far), line);
            }
            if series.marker.is_some() {
                (0..count).for_each(|i| series.marker(board, on(i, far(i)), i));
            }
        }
        if let Some(axis) = axis.filter(|a| !a.is_hidden && a.has_labels) {
            for tick in scale.ticks() {
                let (x, y) = on(0, scale.place(tick));
                let text = numbers::format(tick, axis.format.as_deref().unwrap_or(&plot.series[0].format));
                board.text(&text, &axis.style, x - 3.0, y, (1.0, 0.5));
            }
        }
        for (i, name) in plot.series[0].names.iter().enumerate().take(count) {
            let (x, y) = on(i, 1.0);
            let align = |at: f32, center: f32| 0.5 - ((at - center) / radius) * 0.5;
            let (ax, ay) = (align(x, center.0), align(y, center.1));
            board.text(name, &self.style, x + (0.5 - ax) * 8.0, y + (0.5 - ay) * 4.0, (ax, ay));
        }
    }

    fn axis(&self, plot: &Plot, is_value: bool) -> Option<&Axis> {
        let mut own = self.axes.iter().filter(|a| plot.axes.contains(&a.id));
        if matches!(plot.kind, Kind::Scatter | Kind::Bubbles) {
            // Both axes have values, and the one at the side counts as the value axis.
            return own.find(|a| matches!(a.side, Side::Left | Side::Right) == is_value);
        }
        own.find(|a| a.is_value == is_value)
    }

    fn draw_grid(&self, board: &mut Board, area: [f32; 4], fixed: Option<[f32; 4]>) {
        let first = &self.plots[0];
        let is_sideways = first.kind == Kind::Bars && first.is_sideways;
        // Up to two value axes, each with the plots that use it.
        let mut scales: Vec<(Option<&Axis>, Scale, String)> = Vec::new();
        let mut scale_of = Vec::new();
        for plot in &self.plots {
            let axis = self.axis(plot, true);
            let id = axis.map(|a| a.id.as_str());
            let known = scales.iter().position(|(a, ..)| a.map(|a| a.id.as_str()) == id);
            scale_of.push(known.unwrap_or(scales.len()));
            if known.is_none() {
                let same = self.plots.iter().filter(|p| self.axis(p, true).map(|a| a.id.as_str()) == id);
                let (low, high) = range(same.flat_map(Plot::extremes));
                let area = fixed.unwrap_or(area);
                let is_share = plot.stack == Stack::Share;
                let format = plot.series.first().map(|s| s.format.clone()).unwrap_or_default();
                let format = axis.and_then(|a| a.format.clone()).unwrap_or(format);
                let format = if is_share { "0%".to_owned() } else { format };
                // As many numbers as there is room for, but not more than ten steps.
                let style = axis.map_or(&self.style, |a| &a.style);
                let size = style.size as f32;
                let count = if is_sideways {
                    let widest = numbers::format(high, &format);
                    let names = if fixed.is_none() { 0.75 } else { 1.0 };
                    (area[2] - area[0]) * names / (Label::new(&widest, style).width() + size * 1.2)
                } else {
                    let names = if fixed.is_none() { size * 2.0 } else { 0.0 };
                    (area[3] - area[1] - names) / (size * 1.4)
                };
                let count = count.clamp(2.0, 10.0);
                let scale = match is_share {
                    true => Scale { low: low.min(0.0).floor(), high: 1.0, step: if count > 9.9 { 0.1 } else { 0.2 } },
                    false => Scale::new(low, high, axis, count as f64),
                };
                scales.push((axis, scale, format));
            }
        }
        let category = self.axis(first, false);
        let is_scatter = matches!(first.kind, Kind::Scatter | Kind::Bubbles);
        let across = is_scatter.then(|| {
            let values = self.plots.iter().flat_map(|p| &p.series).flat_map(Series::places);
            let (low, high) = range(values);
            Scale::new(low, high, category, ((area[2] - area[0]) / 60.0).clamp(2.0, 10.0) as f64)
        });
        let names = self.plots.iter().flat_map(|p| &p.series).map(|s| &s.names).max_by_key(|n| n.len());
        let empty = Vec::new();
        let names = names.unwrap_or(&empty);
        let count = self.plots.iter().flat_map(|p| &p.series).map(|s| s.values.len()).max().unwrap_or(1).max(1);
        let category_format = category.and_then(|a| a.format.clone()).unwrap_or_default();
        let category_texts: Vec<String> = match &across {
            Some(scale) => scale.ticks().map(|t| numbers::format(t, &category_format)).collect(),
            None => (0..count)
                .map(|i| names.get(i).cloned().unwrap_or_else(|| (i + 1).to_string()))
                .collect(),
        };

        // Make room for the numbers and names around the plot.
        let shows = |axis: Option<&Axis>| axis.filter(|a| !a.is_hidden && a.has_labels).is_some();
        let widest = |texts: &[String], style: &Style| {
            texts.iter().map(|t| Label::new(t, style).width()).fold(0.0, f32::max)
        };
        let mut inner = area;
        let line = |style: &Style| style.size as f32 * 1.3;
        for (index, (axis, scale, format)) in scales.iter().enumerate().take(2) {
            let Some(axis) = axis else { continue };
            let title = axis.title.as_ref().map_or(0.0, |_| line(&axis.style) + 4.0);
            if shows(Some(axis)) || title > 0.0 {
                let texts: Vec<String> = scale.ticks().map(|t| numbers::format(t, format)).collect();
                if is_sideways {
                    inner[3] -= line(&axis.style) + title + 4.0;
                } else {
                    let own = if shows(Some(axis)) { widest(&texts, &axis.style) + 8.0 } else { 0.0 };
                    let is_right = axis.side == Side::Right || index == 1;
                    if is_right { inner[2] -= own + title } else { inner[0] += own + title }
                }
            }
        }
        // Names that are too long go into several lines, or they are turned.
        let mut turn = 0.0_f32;
        if let Some(axis) = category {
            let title = axis.title.as_ref().map_or(0.0, |_| line(&axis.style) + 4.0);
            let own = widest(&category_texts, &axis.style);
            if is_sideways {
                inner[0] += title + if shows(category) { own.min((area[2] - area[0]) * 0.4) + 8.0 } else { 0.0 };
            } else {
                let room = (inner[2] - inner[0]) / category_texts.len().max(1) as f32;
                let parts = category_texts.iter().map(|text| wrap(text, &axis.style, room));
                let parts: Vec<String> = if is_scatter { Vec::new() } else { parts.flatten().collect() };
                if widest(&parts, &axis.style) > room {
                    turn = if room > line(&axis.style) * 1.42 { 45.0 } else { 90.0 };
                }
                let height = if turn > 0.0 {
                    let height = own * turn.to_radians().sin() + if turn < 90.0 { line(&axis.style) * 0.7 } else { 0.0 };
                    height.min((area[3] - area[1]) * 0.35)
                } else {
                    let count = |text| wrap(text, &axis.style, room).len();
                    let most = category_texts.iter().map(|text| count(text)).max().filter(|_| !is_scatter);
                    line(&axis.style) * most.unwrap_or(1) as f32
                };
                inner[3] -= title + if shows(category) { height + 5.0 } else { 0.0 };
            }
        }
        inner[1] += 4.0;
        if !is_sideways && !scales.iter().any(|s| s.0.is_some_and(|a| a.side == Side::Right)) {
            inner[2] -= 4.0;
        }
        let inner = fixed.unwrap_or(inner);
        let (left, top, right, bottom) = (inner[0], inner[1], inner[2].max(inner[0] + 4.0), inner[3].max(inner[1] + 4.0));
        if let Some(color) = self.plot_fill.color() {
            board.fill(rect(left, top, right, bottom), color);
        }

        let is_flipped = |axis: Option<&Axis>| axis.is_some_and(|a| a.is_reversed);
        let value_place = |index: usize, value: f64| {
            let (axis, scale, _) = &scales[index];
            let part = scale.place(value).clamp(-0.02, 1.02);
            let part = if is_flipped(*axis) { 1.0 - part } else { part };
            if is_sideways { left + part * (right - left) } else { bottom - part * (bottom - top) }
        };
        let category_place = |part: f32| {
            let part = if is_flipped(category) { 1.0 - part } else { part };
            if is_sideways { bottom - part * (bottom - top) } else { left + part * (right - left) }
        };

        for (index, (axis, scale, format)) in scales.iter().enumerate().take(2) {
            let Some(axis) = axis else { continue };
            for tick in scale.ticks() {
                let place = value_place(index, tick);
                if let Some(grid) = &axis.grid {
                    match is_sideways {
                        true => board.line((place, top), (place, bottom), grid),
                        false => board.line((left, place), (right, place), grid),
                    }
                }
                if shows(Some(axis)) {
                    let text = numbers::format(tick, format);
                    let is_right = axis.side == Side::Right || index == 1;
                    match (is_sideways, is_right) {
                        (true, _) => board.text(&text, &axis.style, place, bottom + 4.0, (0.5, 0.0)),
                        (_, true) => board.text(&text, &axis.style, right + 5.0, place, (0.0, 0.5)),
                        _ => board.text(&text, &axis.style, left - 5.0, place, (1.0, 0.5)),
                    }
                }
            }
            if let Some(line) = axis.line.as_ref().filter(|_| !axis.is_hidden) {
                let is_right = axis.side == Side::Right || index == 1;
                let (x, out) = if is_right { (right, 3.0) } else { (left, -3.0) };
                match is_sideways {
                    true => board.line((left, bottom), (right, bottom), line),
                    false => board.line((x, top), (x, bottom), line),
                }
                for tick in scale.ticks().filter(|_| axis.has_ticks) {
                    let place = value_place(index, tick);
                    match is_sideways {
                        true => board.line((place, bottom), (place, bottom + 3.0), line),
                        false => board.line((x, place), (x + out, place), line),
                    }
                }
            }
            if let Some(title) = &axis.title {
                match is_sideways {
                    true => board.text(title, &axis.style, (left + right) / 2.0, area[3], (0.5, 1.0)),
                    false => {
                        let label = Label::new(title, &axis.style);
                        let is_right = axis.side == Side::Right || index == 1;
                        let x = if is_right { area[2] - label.height() } else { area[0] };
                        let y = (top + bottom + label.width()) / 2.0;
                        label.draw(board.canvas, board.at.pre_translate(x, y).pre_rotate(-90.0));
                    }
                }
            }
        }
        if let (Some(axis), Some(scale)) = (category, &across) {
            for (tick, text) in scale.ticks().zip(&category_texts) {
                let x = category_place(scale.place(tick));
                if let Some(grid) = &axis.grid {
                    board.line((x, top), (x, bottom), grid);
                }
                if shows(category) {
                    board.text(text, &axis.style, x, bottom + 4.0, (0.5, 0.0));
                }
            }
        }

        // Areas lie behind bars, and lines are in front.
        let order = |kind| match kind {
            Kind::Areas => 0,
            Kind::Bars => 1,
            _ => 2,
        };
        let mut plots: Vec<(usize, &Plot)> = scale_of.iter().copied().zip(&self.plots).collect();
        plots.sort_by_key(|(_, plot)| order(plot.kind));
        for (index, plot) in plots {
            let scale = &scales[index].1;
            let base = 0f64.clamp(scale.low, scale.high);
            let value = |v: f64| value_place(index, v);
            match plot.kind {
                Kind::Bars => plot.draw_bars(board, count, base, is_sideways, &value, &category_place),
                Kind::Scatter | Kind::Bubbles => {
                    let Some(across) = &across else { continue };
                    let x = |v: f64| category_place(across.place(v));
                    plot.draw_scatter(board, &x, &value, (right - left).min(bottom - top));
                }
                _ => plot.draw_lines(board, count, base, first.kind == Kind::Bars, &value, &category_place),
            }
        }

        let Some(axis) = category else { return };
        if !axis.is_hidden && let Some(line) = &axis.line {
            let place = value_place(0, 0f64.clamp(scales[0].1.low, scales[0].1.high));
            match is_sideways {
                true => board.line((place, top), (place, bottom), line),
                false => board.line((left, place), (right, place), line),
            }
        }
        if let Some(title) = &axis.title {
            if is_sideways {
                let label = Label::new(title, &axis.style);
                let y = (top + bottom + label.width()) / 2.0;
                label.draw(board.canvas, board.at.pre_translate(area[0], y).pre_rotate(-90.0));
            } else {
                board.text(title, &axis.style, (left + right) / 2.0, area[3], (0.5, 1.0));
            }
        }
        if across.is_some() || !shows(category) {
            return;
        }
        // If there are too many names, only some are shown.
        let room = if is_sideways { bottom - top } else { right - left } / count as f32;
        let needed = if is_sideways || turn > 0.0 { line(&axis.style) * 0.9 } else { 12.0 };
        let every = (needed / room.max(0.01)).ceil().max(1.0) as usize;
        let has_wide_areas = count > 1 && self.plots.iter().all(|plot| plot.kind == Kind::Areas);
        for (i, text) in category_texts.iter().enumerate().step_by(every) {
            let place = category_place(match has_wide_areas {
                true => i as f32 / (count - 1) as f32,
                false => (i as f32 + 0.5) / count as f32,
            });
            if is_sideways {
                board.text(text, &axis.style, left - 5.0, place, (1.0, 0.5));
            } else if turn > 0.0 {
                let label = Label::new(text, &axis.style);
                let up = if turn < 90.0 { 0.0 } else { label.height() / 2.0 };
                let at = board.at.pre_translate(place, bottom + 5.0).pre_rotate(-turn);
                label.draw(board.canvas, at.pre_translate(-label.width(), -up));
            } else {
                for (index, line_text) in wrap(text, &axis.style, room * every as f32).iter().enumerate() {
                    let y = bottom + 4.0 + index as f32 * line(&axis.style);
                    board.text(line_text, &axis.style, place, y, (0.5, 0.0));
                }
            }
        }
    }
}

/// Puts a text into as many lines as it needs. Words stay whole.
fn wrap(text: &str, style: &Style, room: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let longer = lines.last().map(|line| format!("{line} {word}"));
        match longer.filter(|longer| Label::new(longer, style).width() <= room) {
            Some(longer) => *lines.last_mut().expect("there is one") = longer,
            None => lines.push(word.to_owned()),
        }
    }
    lines
}

fn range(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)))
}

impl Labels {
    fn text(&self, series: &Series, index: usize, value: f64, part: Option<f64>) -> String {
        let mut texts = Vec::new();
        if self.series {
            texts.push(series.name.clone());
        }
        if self.name {
            texts.push(series.names.get(index).cloned().unwrap_or_default());
        }
        let format = self.format.as_deref();
        if self.value {
            texts.push(numbers::format(value, format.unwrap_or(&series.format)));
        }
        if let Some(part) = part.filter(|_| self.share) {
            let format = format.filter(|f| f.contains('%')).unwrap_or("0%");
            texts.push(numbers::format(part, format));
        }
        texts.join("\n")
    }
}

impl Series {
    fn color_of(&self, index: usize) -> Color {
        self.points.iter().find(|p| p.0 == index).map_or(self.color, |p| p.1)
    }

    /// Values from left to right in a scatter chart. Without any, things are simply counted.
    fn places(&self) -> impl Iterator<Item = f64> {
        (0..self.values.len()).map(|i| match self.across.is_empty() {
            true => (i + 1) as f64,
            false => self.across.get(i).copied().flatten().unwrap_or(0.0),
        })
    }

    fn marker(&self, board: &mut Board, (x, y): (f32, f32), index: usize) {
        let Some((form, size)) = &self.marker else { return };
        let (color, far) = (self.color_of(index), size / 2.0);
        let points = |points: &[(f32, f32)]| {
            let points: Vec<_> = points.iter().map(|p| (x + p.0 * far, y + p.1 * far)).collect();
            polyline(&points)
        };
        let mut bars = |ends: &[(f32, f32)]| {
            for end in ends {
                board.stroke(points(&[*end, (-end.0, -end.1)]), &Line::solid(1.0, color));
            }
        };
        match form.as_str() {
            "x" => return bars(&[(1.0, 1.0), (1.0, -1.0)]),
            "star" => return bars(&[(1.0, 1.0), (1.0, -1.0), (0.0, 1.0)]),
            "plus" => return bars(&[(1.0, 0.0), (0.0, 1.0)]),
            _ => {}
        }
        let path = match form.as_str() {
            "diamond" => points(&[(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)]),
            "square" => points(&[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]),
            "triangle" => points(&[(0.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]),
            "dash" => points(&[(-1.0, -0.2), (1.0, -0.2), (1.0, 0.2), (-1.0, 0.2)]),
            _ => PathBuilder::from_circle(x, y, far),
        };
        board.fill(path, color);
    }
}

impl Plot {
    /// All heights that must fit on the value axis.
    fn extremes(&self) -> Vec<f64> {
        if self.stack == Stack::No {
            return self.series.iter().flat_map(|s| s.values.iter().flatten().copied()).collect();
        }
        let count = self.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        let mut ends = Vec::new();
        for index in 0..count {
            let (mut up, mut down) = (0.0, 0.0);
            for (_, from, to) in self.stacked(index) {
                (up, down) = (f64::max(up, from.max(to)), f64::min(down, from.min(to)));
            }
            ends.extend([up, down]);
        }
        ends
    }

    /// The parts of a stack: the series, where it begins and where it ends.
    fn stacked(&self, index: usize) -> Vec<(usize, f64, f64)> {
        let value = |s: &Series| s.values.get(index).copied().flatten().unwrap_or(0.0);
        let total: f64 = self.series.iter().map(|s| value(s).abs()).sum();
        let scale = if self.stack == Stack::Share && total > 0.0 { 1.0 / total } else { 1.0 };
        let (mut up, mut down) = (0.0, 0.0);
        let parts = self.series.iter().enumerate().map(|(i, s)| {
            let height = value(s) * scale;
            let end = if height >= 0.0 { &mut up } else { &mut down };
            let from = *end;
            *end += height;
            (i, from, *end)
        });
        parts.collect()
    }

    fn draw_bars(
        &self,
        board: &mut Board,
        count: usize,
        base: f64,
        is_sideways: bool,
        value: &dyn Fn(f64) -> f32,
        category: &dyn Fn(f32) -> f32,
    ) {
        let columns = if self.stack == Stack::No { self.series.len() } else { 1 };
        // Everything is measured in widths of a bar.
        let group = columns as f32 - self.overlap * (columns - 1) as f32;
        let unit = 1.0 / (group + self.gap) / count as f32;
        for index in 0..count {
            let start = index as f32 / count as f32 + self.gap / 2.0 * unit;
            let parts = match self.stack {
                Stack::No => {
                    let value = |s: &Series| s.values.get(index).copied().flatten();
                    let own = self.series.iter().enumerate();
                    own.filter_map(|(i, s)| Some((i, base, value(s)?))).collect()
                }
                _ => self.stacked(index),
            };
            for (i, from, to) in parts {
                let series = &self.series[i];
                let column = if self.stack == Stack::No { i } else { 0 } as f32;
                let from_side = start + column * (1.0 - self.overlap) * unit;
                let (a, b) = (category(from_side), category(from_side + unit));
                let (c, d) = (value(from), value(to));
                let path = if is_sideways { rect(c, a, d, b) } else { rect(a, c, b, d) };
                if series.has_fill {
                    board.fill(path.clone(), series.color_of(index));
                }
                if let Some(line) = &series.line {
                    board.stroke(path, line);
                }
                if let Some(labels) = &series.labels {
                    let shown = series.values.get(index).copied().flatten().unwrap_or(0.0);
                    let text = labels.text(series, index, shown, None);
                    let middle = (a + b) / 2.0;
                    let (place, align) = match (self.stack, is_sideways) {
                        (Stack::No, false) => ((middle, d), (0.5, if to >= base { 1.0 } else { 0.0 })),
                        (Stack::No, true) => ((d + 3.0, middle), (0.0, 0.5)),
                        (_, false) => ((middle, (c + d) / 2.0), (0.5, 0.5)),
                        (_, true) => (((c + d) / 2.0, middle), (0.5, 0.5)),
                    };
                    board.text(&text, &labels.style, place.0, place.1, align);
                }
            }
        }
    }

    fn draw_lines(
        &self,
        board: &mut Board,
        count: usize,
        base: f64,
        between_bars: bool,
        value: &dyn Fn(f64) -> f32,
        category: &dyn Fn(f32) -> f32,
    ) {
        // Areas reach from one side to the other, and lines stay in the middle of their place.
        let is_wide = self.kind == Kind::Areas && !between_bars && count > 1;
        let x = |index: usize| match is_wide {
            true => category(index as f32 / (count - 1) as f32),
            false => category((index as f32 + 0.5) / count as f32),
        };
        let stacks: Vec<_> = (0..count).map(|i| self.stacked(i)).collect();
        for (number, series) in self.series.iter().enumerate() {
            let place = |index: usize| -> Option<(f64, f64)> {
                match self.stack {
                    Stack::No => Some((base, series.values.get(index).copied().flatten()?)),
                    _ => stacks[index].get(number).map(|(_, from, to)| (*from, *to)),
                }
            };
            // Missing values leave a gap.
            let places: Vec<Option<(f64, f64)>> = (0..count).map(place).collect();
            let mut index = 0;
            while index < count {
                let length = places[index..].iter().take_while(|p| p.is_some()).count();
                let run: Vec<(usize, (f64, f64))> =
                    (index..index + length).filter_map(|i| Some((i, places[i]?))).collect();
                index += length.max(1);
                let tops: Vec<(f32, f32)> = run.iter().map(|(i, p)| (x(*i), value(p.1))).collect();
                if tops.is_empty() {
                    continue;
                }
                if self.kind == Kind::Areas {
                    let bottoms = run.iter().rev().map(|(i, p)| (x(*i), value(p.0)));
                    let outline: Vec<_> = tops.iter().copied().chain(bottoms).collect();
                    board.fill(polyline(&outline), series.color);
                }
                if let Some(line) = &series.line {
                    let path = if series.is_smooth { smooth_line(&tops) } else { polyline(&tops) };
                    board.stroke(path, line);
                }
                for (&(i, _), &at) in run.iter().zip(&tops) {
                    series.marker(board, at, i);
                    if let Some(labels) = &series.labels {
                        let shown = series.values.get(i).copied().flatten().unwrap_or(0.0);
                        let text = labels.text(series, i, shown, None);
                        board.text(&text, &labels.style, at.0, at.1 - 4.0, (0.5, 1.0));
                    }
                }
            }
        }
    }

    fn draw_scatter(&self, board: &mut Board, x: &dyn Fn(f64) -> f32, y: &dyn Fn(f64) -> f32, room: f32) {
        let largest = self.series.iter().flat_map(|s| s.sizes.iter().flatten()).fold(0.0, |a: f64, b| a.max(b.abs()));
        for series in &self.series {
            let points: Vec<(usize, (f32, f32))> = series
                .places()
                .enumerate()
                .filter_map(|(i, across)| Some((i, (x(across), y(series.values[i]?)))))
                .collect();
            let line: Vec<_> = points.iter().map(|p| p.1).collect();
            if let Some(own) = series.line.as_ref().filter(|_| self.kind == Kind::Scatter) {
                board.stroke(if series.is_smooth { smooth_line(&line) } else { polyline(&line) }, own);
            }
            for (i, at) in points {
                if self.kind == Kind::Bubbles {
                    let size = series.sizes.get(i).copied().flatten().unwrap_or(largest).abs();
                    let radius = room * 0.125 * (size / largest.max(1e-12)).sqrt() as f32;
                    let color = Color { a: 0.75, ..series.color_of(i) };
                    board.fill(PathBuilder::from_circle(at.0, at.1, radius.max(1.0)), color);
                } else {
                    series.marker(board, at, i);
                }
                if let Some(labels) = &series.labels {
                    let shown = series.values.get(i).copied().flatten().unwrap_or(0.0);
                    let text = labels.text(series, i, shown, None);
                    board.text(&text, &labels.style, at.0, at.1 - 4.0, (0.5, 1.0));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_get_round_numbers() {
        let scale = Scale::new(1.8, 5.0, None, 7.0);
        assert_eq!(scale, Scale { low: 0.0, high: 6.0, step: 1.0 });
        assert_eq!(scale.ticks().count(), 7);
        let scale = Scale::new(-30.0, 80.0, None, 8.0);
        assert_eq!((scale.low, scale.high, scale.step), (-40.0, 100.0, 20.0));
        // Values close together do not begin at zero. These numbers are from PowerPoint.
        let scale = Scale::new(105.0, 118.0, None, 10.0);
        assert_eq!((scale.low, scale.high, scale.step), (95.0, 120.0, 5.0));
        let scale = Scale::new(14.0, 907.0, None, 10.0);
        assert_eq!((scale.low, scale.high, scale.step), (0.0, 1000.0, 100.0));
        for (low, high) in [(0.0, 0.0), (f64::INFINITY, f64::NEG_INFINITY), (5.0, 5.0), (-3.0, -3.0)] {
            let scale = Scale::new(low, high, None, 5.0);
            assert!(scale.high > scale.low && scale.step > 0.0, "{scale:?}");
        }
    }
}
