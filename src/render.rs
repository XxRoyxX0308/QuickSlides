//! Draws a slide, on whatever kind of canvas.

use crate::canvas::{Area, Canvas, Links, Paint};
use crate::colors::Color;
use crate::images::{self, Image};
use crate::media::{self, Media};
use crate::package::Package;
use crate::raster::{self, Moving, Raster};
use crate::scene::{Body, Scene, Shape};
use crate::shapes::{self, Tone};
use crate::style::{Cap, Effects, Fill, Gradient, GradientForm, Join, Line, LineEnd, Picture, Tip};
use crate::table::Table;
use crate::text::TextLayout;
use crate::words::{Direction, Piece, Style, Words};
use std::sync::Arc;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Path, PathBuilder, PathSegment, Pixmap, Point, Stroke, StrokeDash,
    Transform,
};

/// What empty placeholders say while editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompts {
    pub title: &'static str,
    pub text: &'static str,
    pub picture: &'static str,
}

/// Draws the slide with this width in pixels.
pub fn picture(package: &Package, scene: &Scene, width: u32) -> Pixmap {
    View { width, ..View::default() }.picture(package, scene).0
}

/// How the window shows a slide.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    /// The width of the whole slide in pixels.
    pub width: u32,
    /// While editing: a frame around empty text boxes, and prompts in all empty placeholders
    /// except the one with the id.
    pub prompts: Option<(Prompts, Option<u32>)>,
    /// For pictures that move, in milliseconds.
    pub time: u32,
    /// Only this part: left, top, width and height in pixels.
    pub part: Option<[u32; 4]>,
}

impl View {
    /// Draws the slide, and says where something moves.
    pub fn picture(&self, package: &Package, scene: &Scene) -> (Pixmap, Vec<Moving>) {
        let scale = self.width as f64 / scene.width.max(1.0);
        let all = [0, 0, self.width, (scene.height * scale).round() as u32];
        let [left, top, width, height] = self.part.unwrap_or(all);
        let mut raster = Raster::new(width, height);
        raster.pixels.fill(tiny_skia::Color::WHITE);
        let scale = scale as f32;
        let at = Transform::from_scale(scale, scale).post_translate(-(left as f32), -(top as f32));
        let (prompts, time) = (self.prompts, self.time);
        Painter { package, canvas: &mut raster, prompts, scale, time, background: None }.slide(scene, at);
        (raster.pixels, raster.moving)
    }
}

fn draw_prompt(shape: &Shape, prompts: Prompts, is_quiet: bool, scale: f32, canvas: &mut dyn Canvas, at: Transform) {
    let inside = at.pre_concat(shape.frame.transform());
    let area = Area { x: 0.0, y: 0.0, w: shape.frame.w as f32, h: shape.frame.h as f32 };
    let ink = shape.words.as_ref().and_then(|w| w.paragraphs.first()).map(|p| p.end.color);
    let ink = Color { a: 0.5, ..ink.unwrap_or(Color::rgb(0x80, 0x80, 0x80)) };
    if let Some(path) = area.path() {
        // As thin on a large screen as on a small one.
        let dash = StrokeDash::new(vec![5.0 / scale, 4.0 / scale], 0.0);
        let stroke = Stroke { width: 1.0 / scale, dash, ..Stroke::default() };
        canvas.stroke(&path, &Paint::Solid(ink), &stroke, inside);
    }
    let is_quiet = is_quiet || shape.placeholder.is_none();
    let Some(words) = shape.words.as_ref().filter(|_| !is_quiet) else { return };
    let text = match shape.placeholder.as_deref() {
        Some("title" | "ctrTitle") => prompts.title,
        Some("pic" | "media") => prompts.picture,
        _ => prompts.text,
    };
    let mut words = words.clone();
    words.paragraphs.truncate(1);
    if let Some(paragraph) = words.paragraphs.first_mut() {
        let style = Style { color: ink, ..paragraph.end.clone() };
        paragraph.pieces = vec![Piece { text: text.to_owned(), style }];
        paragraph.bullet_color = Some(ink);
    }
    lay_out(&words, shape.text_area).draw(canvas, at.pre_concat(text_transform(shape)));
}

/// Draws a slide in points. Empty placeholders stay invisible.
pub fn draw(package: &Package, scene: &Scene, canvas: &mut dyn Canvas, at: Transform) {
    Painter { package, canvas, prompts: None, scale: 1.0, time: 0, background: None }.slide(scene, at);
}

/// Draws a shape alone, with this many pixels per point and nothing behind it.
pub fn shape_alone(package: &Package, shape: &Shape, scale: f32) -> Pixmap {
    let size = |points: f64| (points * f64::from(scale)).round().max(1.0) as u32;
    let mut raster = Raster::new(size(shape.frame.w), size(shape.frame.h));
    let mut painter = Painter { package, canvas: &mut raster, prompts: None, scale, time: 0, background: None };
    painter.content(shape, Transform::from_scale(scale, scale));
    raster.pixels
}

/// Where a picture goes to fill an area without being stretched.
fn covering(image: &Image, area: Area) -> Area {
    let (width, height) = (image.width as f32, image.height as f32);
    let scale = (area.w / width).max(area.h / height);
    let (w, h) = (width * scale, height * scale);
    Area { x: area.x + (area.w - w) / 2.0, y: area.y + (area.h - h) / 2.0, w, h }
}

struct Painter<'a> {
    package: &'a Package,
    canvas: &'a mut dyn Canvas,
    /// While editing: what empty placeholders say, and the one that says nothing.
    prompts: Option<(Prompts, Option<u32>)>,
    /// Pixels per point.
    scale: f32,
    /// For pictures that move, in milliseconds.
    time: u32,
    /// The background of the slide and where it is, for shapes that look like it.
    background: Option<(Fill, Area, Transform)>,
}

impl Painter<'_> {
    fn slide(&mut self, scene: &Scene, at: Transform) {
        let paper = Area { x: 0.0, y: 0.0, w: scene.width as f32, h: scene.height as f32 };
        if let Some(path) = paper.path() {
            self.canvas.fill(&path, &Paint::Solid(Color::WHITE), FillRule::Winding, at);
            self.fill(&path, &scene.background, Tone::Normal, paper, at);
        }
        self.background = Some((scene.background.clone(), paper, at));
        for shape in &scene.shapes {
            self.shape(shape, at);
        }
    }

    fn shape(&mut self, shape: &Shape, at: Transform) {
        self.content(shape, at);
        // Right here, so that whatever lies on top of an empty place covers its prompt.
        if let Some((prompts, except)) = self.prompts
            && !shape.is_fixed
            && (shape.is_empty_placeholder() || shape.is_empty_text_box())
        {
            draw_prompt(shape, prompts, Some(shape.id) == except, self.scale, self.canvas, at);
        }
    }

    fn content(&mut self, shape: &Shape, at: Transform) {
        if shape.is_empty_placeholder() && shape.fill == Fill::None && shape.line.is_none() {
            return;
        }
        let inside = at.pre_concat(shape.frame.transform());
        let (w, h) = (shape.frame.w as f32, shape.frame.h as f32);
        let area = Area { x: 0.0, y: 0.0, w, h };
        self.shadow(shape, at);
        match &shape.body {
            Body::Group(shapes) => {
                // Without prompts: files from Canva have an empty text box on top of every shape.
                shapes.iter().for_each(|shape| self.content(shape, inside));
                return;
            }
            Body::Table(table) => return self.table(table, shape, at),
            Body::Chart(chart) => {
                if let Some(path) = area.path() {
                    self.fill(&path, &chart.fill, Tone::Normal, area, inside);
                    if let Some(line) = &chart.line {
                        self.line(&path, line, inside);
                    }
                }
                chart.draw(self.canvas, shape.frame.w, shape.frame.h, at.pre_concat(shape.frame.upright()));
                return;
            }
            Body::Unknown => {
                if let Some(path) = area.path() {
                    let gray = Color { a: 0.35, ..Color::rgb(0x80, 0x80, 0x80) };
                    let stroke = Stroke { dash: StrokeDash::new(vec![4.0, 4.0], 0.0), ..Stroke::default() };
                    self.canvas.stroke(&path, &Paint::Solid(gray), &stroke, inside);
                }
                return;
            }
            _ => {}
        }
        let cover = match &shape.body {
            Body::Picture(picture, Some(media)) => self.cover(picture, media),
            _ => None,
        };
        for outline in &shape.geometry.outlines {
            if outline.tone != Tone::Empty {
                self.fill(&outline.path, &shape.fill, outline.tone, area, inside);
                if let Body::Picture(picture, _) = &shape.body {
                    self.clipped(&outline.path, inside, |painter| match &cover {
                        Some(cover) => painter.canvas.image(cover, covering(cover, area), inside),
                        None => painter.put_picture(picture, area, inside),
                    });
                }
            }
        }
        if let Some(line) = &shape.line {
            for outline in shape.geometry.outlines.iter().filter(|o| o.has_line) {
                if line.is_inside && is_closed(&outline.path) {
                    // Twice as wide, and without the outer half.
                    let dash = line.dash.iter().map(|part| part / 2.0).collect();
                    let line = Line { width: line.width * 2.0, dash, ..line.clone() };
                    self.clipped(&outline.path, inside, |painter| painter.line(&outline.path, &line, inside));
                } else {
                    self.line(&outline.path, line, inside);
                }
            }
        }
        if let Body::Picture(_, Some(media)) = &shape.body {
            self.play_sign(area, media.youtube().is_some(), inside);
        }
        if let Some(words) = &shape.words {
            self.words(words, shape, at);
        }
    }

    fn clipped(&mut self, path: &Path, at: Transform, draw: impl FnOnce(&mut Self)) {
        self.canvas.clip(path, FillRule::EvenOdd, at);
        draw(self);
        self.canvas.unclip();
    }

    fn words(&mut self, words: &Words, shape: &Shape, at: Transform) {
        if words.is_empty() {
            return;
        }
        let layout = lay_out(words, shape.text_area);
        layout.draw(self.canvas, at.pre_concat(text_transform(shape)));
    }

    fn fill(&mut self, path: &Path, fill: &Fill, tone: Tone, area: Area, at: Transform) {
        match fill {
            Fill::None => {}
            Fill::Solid(color) => {
                let paint = Paint::Solid(toned(*color, tone));
                self.canvas.fill(path, &paint, FillRule::EvenOdd, at);
            }
            Fill::Gradient(gradient) => {
                let mut gradient = gradient.clone();
                gradient.stops.iter_mut().for_each(|stop| stop.1 = toned(stop.1, tone));
                self.canvas.fill(path, &gradient_paint(&gradient, area), FillRule::EvenOdd, at);
            }
            Fill::Picture(picture) => {
                self.clipped(path, at, |painter| painter.put_picture(picture, area, at));
            }
            Fill::Pattern { name, front, back } => {
                self.canvas.fill(path, &Paint::Solid(*back), FillRule::EvenOdd, at);
                self.clipped(path, at, |painter| painter.pattern(name, *front, area, at));
            }
            Fill::Background => match self.background.clone() {
                Some((Fill::None, ..)) => self.fill(path, &Fill::Solid(Color::WHITE), tone, area, at),
                Some((fill @ Fill::Solid(_), ..)) => self.fill(path, &fill, tone, area, at),
                Some((fill, paper, place)) => self.clipped(path, at, |painter| {
                    paper.path().into_iter().for_each(|path| painter.fill(&path, &fill, tone, paper, place));
                }),
                None => {}
            },
        }
    }

    /// Draws a picture into an area. Whatever is cut off lies outside of it.
    fn put_picture(&mut self, picture: &Picture, area: Area, at: Transform) {
        let Some(bytes) = self.package.bytes(&picture.part) else { return };
        let Some(image) = images::open_at(&bytes, &picture.effects, self.time) else {
            if let Some(path) = area.path() {
                let gray = Paint::Solid(Color { a: 0.2, ..Color::rgb(0x80, 0x80, 0x80) });
                self.canvas.fill(&path, &gray, FillRule::Winding, at);
            }
            return;
        };
        if let Some(tile) = picture.tile {
            let w = ((image.natural.0 * tile.scale.0) as f32).max(area.w / 200.0).max(1.0);
            let h = ((image.natural.1 * tile.scale.1) as f32).max(area.h / 200.0).max(1.0);
            let start = |offset: f64, place: f32, whole: f32, size: f32| {
                (offset as f32 + (whole - size) * place).rem_euclid(size) - size
            };
            let mut y = start(tile.offset.1, tile.place.1, area.h, h);
            while y < area.h {
                let mut x = start(tile.offset.0, tile.place.0, area.w, w);
                while x < area.w {
                    self.canvas.image(&image, Area { x: area.x + x, y: area.y + y, w, h }, at);
                    x += w;
                }
                y += h;
            }
            return;
        }
        let [left, top, right, bottom] = picture.inset.map(|v| v as f32);
        let w = area.w * (1.0 - left - right);
        let h = area.h * (1.0 - top - bottom);
        let (x, y) = (area.x + area.w * left, area.y + area.h * top);
        let [left, top, right, bottom] = picture.crop.map(|v| v as f32);
        let (seen_w, seen_h) = (1.0 - left - right, 1.0 - top - bottom);
        if seen_w <= 0.001 || seen_h <= 0.001 {
            return;
        }
        let (full_w, full_h) = (w / seen_w, h / seen_h);
        let place = Area { x: x - full_w * left, y: y - full_h * top, w: full_w, h: full_h };
        self.canvas.image(&image, place, at);
    }

    /// Simple versions of the patterns: dots for shades, and lines for the rest.
    fn pattern(&mut self, name: &str, front: Color, area: Area, at: Transform) {
        let paint = Paint::Solid(front);
        if let Some(percent) = name.strip_prefix("pct").and_then(|n| n.parse::<f32>().ok()) {
            if let Some(path) = area.path() {
                let shade = Paint::Solid(Color { a: front.a * percent / 100.0, ..front });
                self.canvas.fill(&path, &shade, FillRule::Winding, at);
            }
            return;
        }
        let lower = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
        let width = if has(&["dk", "wd"]) { 2.2 } else { 0.9 };
        let step = if has(&["wd", "lg"]) { 8.0 } else if has(&["nar", "sm"]) { 3.0 } else { 5.0 };
        let is_cross = has(&["cross", "grid", "check", "diamond", "trellis", "brick", "plaid", "weave"]);
        let is_diagonal = has(&["diag", "diamond", "trellis", "zigzag", "wave", "shingle"]);
        let mut builder = PathBuilder::new();
        let mut lines = |dx: f32, dy: f32, from: f32, to: f32| {
            let mut place = from;
            while place <= to {
                let (x, y) = if dx == 0.0 { (place, 0.0) } else { (0.0, place) };
                builder.move_to(area.x + x, area.y + y);
                builder.line_to(area.x + x + dx, area.y + y + dy);
                place += step;
            }
        };
        if is_diagonal {
            if is_cross || !has(&["up"]) {
                lines(area.w, area.w, -area.w, area.h);
            }
            if is_cross || has(&["up"]) {
                lines(area.w, -area.w, 0.0, area.h + area.w);
            }
        } else {
            if is_cross || has(&["horz"]) {
                lines(area.w, 0.0, 0.0, area.h);
            }
            if is_cross || !has(&["horz"]) {
                lines(0.0, area.h, 0.0, area.w);
            }
        }
        if let Some(path) = builder.finish() {
            let stroke = Stroke { width, ..Stroke::default() };
            self.canvas.stroke(&path, &paint, &stroke, at);
        }
    }

    fn line(&mut self, path: &Path, line: &Line, at: Transform) {
        let bounds = path.bounds();
        let area = Area { x: bounds.left(), y: bounds.top(), w: bounds.width(), h: bounds.height() };
        let paint = match &line.fill {
            Fill::Gradient(gradient) => gradient_paint(gradient, area),
            fill => match fill.color() {
                Some(color) => Paint::Solid(color),
                None => return,
            },
        };
        let (path, tips) = with_tips(path, line);
        self.canvas.stroke(&path, &paint, &stroke_of(line), at);
        for (tip, width) in tips {
            match width {
                Some(width) => self.canvas.stroke(&tip, &paint, &stroke_of_tip(width), at),
                None => self.canvas.fill(&tip, &paint, FillRule::Winding, at),
            }
        }
    }

    fn shadow(&mut self, shape: &Shape, at: Transform) {
        let Some(shadow) = shape.shadow else { return };
        let is_filled = shape.fill != Fill::None || matches!(shape.body, Body::Picture(..));
        let width = shape.line.as_ref().map(|line| line.width as f32);
        if !is_filled && width.is_none() {
            return;
        }
        // The light comes from the same side, however the shape is turned.
        let moved = at.pre_translate(shadow.offset.0 as f32, shadow.offset.1 as f32);
        let moved = moved.pre_concat(shape.frame.transform());
        for outline in shape.geometry.outlines.iter().filter(|o| o.tone != Tone::Empty || width.is_some()) {
            let stroke = if is_filled { None } else { width };
            let made = raster::shadow(&outline.path, shadow.color, shadow.blur as f32, stroke);
            if let Some((pixels, area)) = made {
                self.canvas.image(&Arc::new(images::Image::from_pixels(pixels)), area, moved);
            }
            if is_filled {
                break;
            }
        }
    }

    /// The picture of a video on YouTube, if the file has only an empty area for it.
    fn cover(&self, picture: &Picture, media: &Media) -> Option<Arc<Image>> {
        let name = media.youtube()?;
        if !media::has_no_cover(self.package, &picture.part) {
            return None;
        }
        images::open(&media::cover(name)?, &Effects::default())
    }

    /// Marks videos and sounds. The red sign is the one of YouTube.
    fn play_sign(&mut self, area: Area, is_youtube: bool, at: Transform) {
        let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        let mut size = (area.w.min(area.h) * 0.16).clamp(6.0, 36.0);
        if is_youtube {
            let (w, h) = (area.w * 0.088, area.w * 0.062);
            let button = shapes::preset("roundRect", &[("adj".to_owned(), 24000.0)], w as f64, h as f64);
            let red = Paint::Solid(Color::rgb(0xFF, 0x00, 0x33));
            let at = at.pre_translate(x - w / 2.0, y - h / 2.0);
            for outline in &button.outlines {
                self.canvas.fill(&outline.path, &red, FillRule::Winding, at);
            }
            size = h * 0.42;
        } else if let Some(circle) = PathBuilder::from_circle(x, y, size) {
            let dark = Paint::Solid(Color { a: 0.55, ..Color::BLACK });
            self.canvas.fill(&circle, &dark, FillRule::Winding, at);
        }
        let mut sign = PathBuilder::new();
        sign.move_to(x - size * 0.3, y - size * 0.5);
        sign.line_to(x + size * 0.55, y);
        sign.line_to(x - size * 0.3, y + size * 0.5);
        sign.close();
        if let Some(sign) = sign.finish() {
            self.canvas.fill(&sign, &Paint::Solid(Color::WHITE), FillRule::Winding, at);
        }
    }

    fn table(&mut self, table: &Table, shape: &Shape, at: Transform) {
        let at = at.pre_concat(shape.frame.upright());
        let grid = TableGrid::new(table, shape.frame.w);
        let cells = || {
            table.rows.iter().enumerate().flat_map(|(y, row)| {
                row.cells.iter().enumerate().map(move |(x, cell)| (x, y, cell))
            })
        };
        let area = grid.area(0, 0, (table.columns.len(), table.rows.len()));
        if let Some(path) = area.path() {
            self.fill(&path, &table.fill, Tone::Normal, area, at);
        }
        for (x, y, cell) in cells().filter(|(.., cell)| !cell.is_covered) {
            let area = grid.area(x, y, cell.span);
            if let Some(path) = area.path() {
                self.fill(&path, &cell.fill, Tone::Normal, area, at);
            }
        }
        for (x, y, cell) in cells().filter(|(.., cell)| !cell.is_covered) {
            let area = grid.area(x, y, cell.span);
            let (right, bottom) = (area.x + area.w, area.y + area.h);
            let sides = [
                ((area.x, area.y), (area.x, bottom)),
                ((area.x, area.y), (right, area.y)),
                ((right, area.y), (right, bottom)),
                ((area.x, bottom), (right, bottom)),
            ];
            for ((from, to), line) in sides.into_iter().zip(&cell.lines) {
                let mut path = PathBuilder::new();
                path.move_to(from.0, from.1);
                path.line_to(to.0, to.1);
                if let (Some(line), Some(path)) = (line, path.finish()) {
                    self.line(&path, line, at);
                }
            }
            if !cell.words.is_empty() {
                let layout = TextLayout::new(&cell.words, area.w as f64, area.h as f64);
                layout.draw(self.canvas, at.pre_translate(area.x, area.y));
            }
        }
    }
}

/// Calls a function with every text of a slide.
pub fn for_each_words(scene: &Scene, visit: &mut dyn FnMut(&Words)) {
    fn search(shapes: &[Shape], visit: &mut dyn FnMut(&Words)) {
        for shape in shapes {
            shape.words.iter().for_each(&mut *visit);
            if let Body::Table(table) = &shape.body {
                table.rows.iter().flat_map(|row| &row.cells).for_each(|cell| visit(&cell.words));
            }
            search(shape.children(), visit);
        }
    }
    search(&scene.shapes, visit);
}

/// Where the links in the texts of a slide are, in points.
pub fn links(scene: &Scene) -> Links {
    fn search(shapes: &[Shape], at: Transform, links: &mut Links) {
        let has_link = |words: &Words| {
            words.paragraphs.iter().any(|p| p.pieces.iter().any(|piece| piece.style.link.is_some()))
        };
        for shape in shapes {
            if let Some(words) = shape.words.as_ref().filter(|words| has_link(words)) {
                lay_out(words, shape.text_area).draw(links, at.pre_concat(text_transform(shape)));
            }
            if let Body::Table(table) = &shape.body {
                let grid = TableGrid::new(table, shape.frame.w);
                let at = at.pre_concat(shape.frame.upright());
                for (y, row) in table.rows.iter().enumerate() {
                    let cells = row.cells.iter().enumerate();
                    for (x, cell) in cells.filter(|(_, c)| !c.is_covered && has_link(&c.words)) {
                        let area = grid.area(x, y, cell.span);
                        let layout = TextLayout::new(&cell.words, area.w as f64, area.h as f64);
                        layout.draw(links, at.pre_translate(area.x, area.y));
                    }
                }
            }
            search(shape.children(), at.pre_concat(shape.frame.transform()), links);
        }
    }
    let mut links = Links::default();
    search(&scene.shapes, Transform::identity(), &mut links);
    links
}

/// Sets the text of a shape. The area is left, top, right and bottom.
pub fn lay_out(words: &Words, area: [f64; 4]) -> TextLayout {
    TextLayout::new(words, (area[2] - area[0]).max(1.0), (area[3] - area[1]).max(0.0))
}

/// From the text of a shape to what is around the shape.
pub fn text_transform(shape: &Shape) -> Transform {
    let [left, top, right, bottom] = shape.text_area.map(|v| v as f32);
    let (w, h) = (shape.frame.w as f32, shape.frame.h as f32);
    let mut at = shape.frame.upright();
    // Text stands on its head in shapes that are mirrored upside down.
    let (left, top) = if shape.frame.flip_v {
        at = at.pre_rotate_at(180.0, w / 2.0, h / 2.0);
        (if shape.frame.flip_h { left } else { w - right }, top)
    } else {
        (if shape.frame.flip_h { w - right } else { left }, top)
    };
    at.pre_translate(left, top)
        .pre_rotate_at(shape.text_turn as f32, (right - shape.text_area[0] as f32) / 2.0, (bottom - top) / 2.0)
}

/// Where the columns and rows of a table are, with rows as high as their text needs.
pub struct TableGrid {
    /// One more than there are columns and rows.
    pub columns: Vec<f32>,
    pub rows: Vec<f32>,
}

impl TableGrid {
    pub fn new(table: &Table, width: f64) -> TableGrid {
        let total: f64 = table.columns.iter().sum();
        // The frame can say something else, but PowerPoint goes by the columns, too.
        let scale = if total > 0.0 && width > 0.0 && total > width * 20.0 { width / total } else { 1.0 };
        let mut columns = vec![0.0];
        for column in &table.columns {
            columns.push(columns[columns.len() - 1] + (column * scale) as f32);
        }
        let mut heights: Vec<f64> = table.rows.iter().map(|r| r.height).collect();
        // First the cells in a single row, and then the ones that cover several.
        for is_tall in [false, true] {
            for (y, row) in table.rows.iter().enumerate() {
                for (x, cell) in row.cells.iter().enumerate() {
                    if cell.is_covered || (cell.span.1 > 1) != is_tall {
                        continue;
                    }
                    let last = (x + cell.span.0).min(columns.len() - 1);
                    let width = (columns[last] - columns[x]) as f64;
                    let needed = needed_height(&cell.words, width);
                    let rows = y..(y + cell.span.1).min(heights.len());
                    let own: f64 = heights[rows.clone()].iter().sum();
                    if needed > own {
                        heights[rows.end - 1] += needed - own;
                    }
                }
            }
        }
        let mut rows = vec![0.0];
        for height in heights {
            rows.push(rows[rows.len() - 1] + height as f32);
        }
        TableGrid { columns, rows }
    }

    pub fn height(&self) -> f64 {
        self.rows.last().copied().unwrap_or(0.0) as f64
    }

    pub fn area(&self, x: usize, y: usize, span: (usize, usize)) -> Area {
        let column = |i: usize| self.columns[i.min(self.columns.len() - 1)];
        let row = |i: usize| self.rows[i.min(self.rows.len() - 1)];
        Area {
            x: column(x),
            y: row(y),
            w: column(x + span.0) - column(x),
            h: row(y + span.1) - row(y),
        }
    }
}

/// The height that text needs at a width, with the space around it.
pub fn needed_height(words: &Words, width: f64) -> f64 {
    if words.direction != Direction::Across {
        // Turned text has as much room as the row is high.
        return 0.0;
    }
    TextLayout::new(words, width, 0.0).height + words.insets[1] + words.insets[3]
}

pub fn toned(color: Color, tone: Tone) -> Color {
    let alpha = color.a;
    let color = match tone {
        Tone::Lighter => color.mix(Color::WHITE, 0.4),
        Tone::LessLight => color.mix(Color::WHITE, 0.2),
        Tone::Darker => color.mix(Color::BLACK, 0.4),
        Tone::LessDark => color.mix(Color::BLACK, 0.2),
        Tone::Normal | Tone::Empty => color,
    };
    Color { a: alpha, ..color }
}

fn gradient_paint(gradient: &Gradient, area: Area) -> Paint {
    let stops = gradient.stops.clone();
    let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    match gradient.form {
        GradientForm::Line { angle, is_scaled } => {
            let (mut sin, mut cos) = (angle as f32).to_radians().sin_cos();
            if is_scaled && area.w > 0.0 && area.h > 0.0 {
                // From corner to corner instead of at a true angle.
                let (dx, dy) = (cos * area.w, sin * area.h);
                let length = dx.hypot(dy).max(1e-6);
                (cos, sin) = (dx / length, dy / length);
            }
            // The first and last color are at the corners farthest away.
            let reach = (area.w * cos.abs() + area.h * sin.abs()) / 2.0;
            let (dx, dy) = (cos * reach, sin * reach);
            Paint::Linear { from: (x - dx, y - dy), to: (x + dx, y + dy), stops }
        }
        GradientForm::Round([left, top, right, bottom]) | GradientForm::Circle([left, top, right, bottom]) => {
            let (cx, cy) = (((left + right) / 2.0) as f32, ((top + bottom) / 2.0) as f32);
            // The last color is at the corner farthest away.
            let (x, y) = (area.w * cx.max(1.0 - cx), area.h * cy.max(1.0 - cy));
            let radius = match gradient.form {
                GradientForm::Circle(_) => (x.hypot(y), x.hypot(y)),
                _ => (x * std::f32::consts::SQRT_2, y * std::f32::consts::SQRT_2),
            };
            Paint::Radial { center: (area.x + area.w * cx, area.y + area.h * cy), radius, stops }
        }
    }
}

pub fn stroke_of(line: &Line) -> Stroke {
    let width = line.width as f32;
    let dash = line.dash.iter().map(|d| d * width.max(0.75)).collect::<Vec<f32>>();
    Stroke {
        width,
        line_cap: match line.cap {
            Cap::Flat => LineCap::Butt,
            Cap::Round => LineCap::Round,
            Cap::Square => LineCap::Square,
        },
        line_join: match line.join {
            Join::Round => LineJoin::Round,
            Join::Bevel => LineJoin::Bevel,
            Join::Miter => LineJoin::Miter,
        },
        miter_limit: 8.0,
        dash: StrokeDash::new(dash, 0.0),
    }
}

/// The same for the open tip of an arrow.
pub fn stroke_of_tip(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Miter, ..Stroke::default() }
}

/// What a line is made of: itself, which can be shorter than its path, and its tips. Open arrows
/// are drawn as lines with the width given, and other tips are areas.
pub fn with_tips(path: &Path, line: &Line) -> (Path, Vec<(Path, Option<f32>)>) {
    let mut tips = Vec::new();
    let is_shorter = line.is_inside && line.cap == Cap::Round;
    if line.start.tip == Tip::None && line.end.tip == Tip::None && !is_shorter {
        return (path.clone(), tips);
    }
    let Some(mut ends) = Ends::of(path) else { return (path.clone(), tips) };
    let width = line.width as f32;
    for (is_start, end) in [(true, line.start), (false, line.end)] {
        if end.tip == Tip::None && is_shorter {
            ends.shorten(is_start, width / 2.0);
        }
        tips.extend(ends.tip(is_start, end, width, is_shorter));
    }
    (ends.path().unwrap_or_else(|| path.clone()), tips)
}

fn is_closed(path: &Path) -> bool {
    path.segments().last() == Some(PathSegment::Close)
}

/// A path whose ends can be shortened, to make room for the tips of arrows.
struct Ends {
    segments: Vec<PathSegment>,
}

impl Ends {
    /// Only for paths that are open.
    fn of(path: &Path) -> Option<Ends> {
        let segments: Vec<PathSegment> = path.segments().collect();
        let is_open = segments.len() > 1 && !segments.contains(&PathSegment::Close);
        is_open.then_some(Ends { segments })
    }

    fn path(&self) -> Option<Path> {
        let mut builder = PathBuilder::new();
        for segment in &self.segments {
            match *segment {
                PathSegment::MoveTo(p) => builder.move_to(p.x, p.y),
                PathSegment::LineTo(p) => builder.line_to(p.x, p.y),
                PathSegment::QuadTo(a, p) => builder.quad_to(a.x, a.y, p.x, p.y),
                PathSegment::CubicTo(a, b, p) => builder.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
                PathSegment::Close => builder.close(),
            }
        }
        builder.finish()
    }

    /// The point at an end, and the one before it that tells the direction.
    fn end(&self, is_start: bool) -> (Point, Point) {
        let last = |s: PathSegment| match s {
            PathSegment::MoveTo(p)
            | PathSegment::LineTo(p)
            | PathSegment::QuadTo(_, p)
            | PathSegment::CubicTo(_, _, p) => p,
            PathSegment::Close => Point::zero(),
        };
        let count = self.segments.len();
        let (tip, inner, next) = if is_start {
            let next = self.segments[1];
            let inner = match next {
                PathSegment::QuadTo(a, _) | PathSegment::CubicTo(a, _, _) => a,
                other => last(other),
            };
            (last(self.segments[0]), inner, last(next))
        } else {
            let before = last(self.segments[count - 2]);
            let inner = match self.segments[count - 1] {
                PathSegment::QuadTo(a, _) | PathSegment::CubicTo(_, a, _) => a,
                _ => before,
            };
            (last(self.segments[count - 1]), inner, before)
        };
        (tip, if (tip - inner).length() > 0.01 { inner } else { next })
    }

    fn set_end(&mut self, is_start: bool, to: Point) {
        let index = if is_start { 0 } else { self.segments.len() - 1 };
        match &mut self.segments[index] {
            PathSegment::MoveTo(p)
            | PathSegment::LineTo(p)
            | PathSegment::QuadTo(_, p)
            | PathSegment::CubicTo(_, _, p) => *p = to,
            PathSegment::Close => {}
        }
    }

    fn shorten(&mut self, is_start: bool, by: f32) {
        let (tip, inner) = self.end(is_start);
        let along = tip - inner;
        if along.length() > by {
            self.set_end(is_start, tip - Point::from((along.x * by / along.length(), along.y * by / along.length())));
        }
    }

    /// The form at the end of a line. Open arrows are drawn as lines with the width given. All of
    /// a tip can lie within the line.
    fn tip(&mut self, is_start: bool, end: LineEnd, width: f32, is_inside: bool) -> Option<(Path, Option<f32>)> {
        if end.tip == Tip::None {
            return None;
        }
        let (tip, inner) = self.end(is_start);
        let along = tip - inner;
        let far = along.length();
        if far < 0.01 {
            return None;
        }
        // Thin lines have tips of the size for a line of two points.
        let size = width.max(2.0);
        let (length, half) = (end.length as f32 * size, end.width as f32 * size / 2.0);
        let (dx, dy) = (along.x / far, along.y / far);
        // Points measured backwards from the tip, and to the side.
        let at = |back: f32, side: f32| (tip.x - dx * back - dy * side, tip.y - dy * back + dx * side);
        let polygon = |points: &[(f32, f32)], is_closed: bool| {
            let mut builder = PathBuilder::new();
            for (index, &(back, side)) in points.iter().enumerate() {
                let (x, y) = at(back, side);
                if index == 0 { builder.move_to(x, y) } else { builder.line_to(x, y) }
            }
            if is_closed {
                builder.close();
            }
            builder.finish()
        };
        let (path, cut) = match end.tip {
            Tip::None => return None,
            Tip::Triangle => (polygon(&[(0.0, 0.0), (length, half), (length, -half)], true)?, length * 0.9),
            Tip::Stealth => (
                polygon(&[(0.0, 0.0), (length, half), (length * 0.65, 0.0), (length, -half)], true)?,
                length * 0.6,
            ),
            Tip::Diamond => {
                let middle = length / 2.0;
                (polygon(&[(-middle, 0.0), (0.0, half), (middle, 0.0), (0.0, -half)], true)?, 0.0)
            }
            Tip::Oval => {
                let circle = PathBuilder::from_circle(0.0, 0.0, 1.0)?;
                let turned = Transform::from_row(dx, dy, -dy, dx, tip.x, tip.y);
                (circle.transform(turned.pre_scale(length / 2.0, half))?, 0.0)
            }
            Tip::Arrow => {
                let length = if is_inside { length + width * 0.5 } else { length };
                let path = polygon(&[(length, half), (width * 0.5, 0.0), (length, -half)], false)?;
                self.set_end(is_start, Point::from(at(width * 0.8, 0.0)));
                return Some((path, Some(width)));
            }
        };
        if cut > 0.0 && cut < far {
            self.set_end(is_start, Point::from(at(cut, 0.0)));
        }
        Some((path, None))
    }
}
