//! The open presentation, with what is selected and where the cursor is. Everything the window
//! can do with a presentation goes through here, and can be undone.

use crate::colors::Color;
use crate::deck::{Deck, History};
use crate::edit::{Clip, Order, Target, end_of};
use crate::images::Import;
use crate::package::Problem;
use crate::render;
use crate::scene::{Body, Frame, Scene, Shape};
use crate::style::Tip;
use crate::text::{Spot, Step, TextLayout};
use crate::typing::{self, LetterChange, ParagraphChange};
use crate::words::{Paragraph, Style, Words};
use crate::xml::Element;
use std::path::PathBuf;
use std::sync::Arc;
use tiny_skia::Transform;

/// How far a copy lies from the original, in points.
const COPY_MOVED: f64 = 14.0;

/// What people type as an address, in a way that a browser understands.
fn web_address(text: &str) -> Option<String> {
    let text = text.trim().replace(' ', "%20");
    let is_whole = text.contains("://") || text.starts_with("mailto:") || text.starts_with("tel:");
    match text.as_str() {
        "" => None,
        _ if is_whole => Some(text),
        _ if text.contains('@') && !text.contains('/') => Some(format!("mailto:{text}")),
        _ => Some(format!("https://{text}")),
    }
}

/// Text that is being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct Typing {
    pub target: Target,
    pub cursor: Spot,
    /// The other end of the selection. The same as the cursor if nothing is selected.
    pub anchor: Spot,
    /// Letters of an input method that are not final yet.
    pub composing: Option<(Spot, Spot)>,
    /// What the next letters will look like, chosen before typing them.
    next: Vec<LetterChange>,
}

impl Typing {
    /// The selected part, from start to end.
    pub fn range(&self) -> (Spot, Spot) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    pub fn is_selecting(&self) -> bool {
        self.cursor != self.anchor
    }
}

/// Words on a slide in lines, with the place of the lines on the slide.
pub struct Laid {
    pub layout: TextLayout,
    pub at: Transform,
}

pub struct Document {
    pub deck: Deck,
    /// Where it is saved. `None` for new and converted presentations.
    pub path: Option<PathBuf>,
    /// The file name without its ending.
    pub name: String,
    saved: Deck,
    is_changed: bool,
    history: History,
    /// The state before a row of small changes, which become one undo step.
    before: Option<Deck>,
    slide: usize,
    selected: Vec<u32>,
    typing: Option<Typing>,
    scene: Arc<Scene>,
}

impl Document {
    pub fn new(deck: Deck, path: Option<PathBuf>, name: String) -> Document {
        let mut document = Document {
            saved: deck.clone(),
            deck,
            path,
            name,
            is_changed: false,
            history: History::default(),
            before: None,
            slide: 0,
            selected: Vec::new(),
            typing: None,
            scene: Arc::default(),
        };
        document.refresh();
        document
    }

    pub fn open(bytes: &[u8], path: Option<PathBuf>, name: String) -> Result<Document, Problem> {
        let deck = Deck::new(crate::package::Package::read(bytes)?)?;
        Ok(Document::new(deck, path, name))
    }

    /// The slide that is shown.
    pub fn slide(&self) -> usize {
        self.slide
    }

    pub fn has_slide(&self) -> bool {
        self.slide < self.deck.len()
    }

    pub fn scene(&self) -> &Arc<Scene> {
        &self.scene
    }

    pub fn selected(&self) -> &[u32] {
        &self.selected
    }

    pub fn typing(&self) -> Option<&Typing> {
        self.typing.as_ref()
    }

    pub fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Call when this version is in the file.
    pub fn mark_saved(&mut self, saved: Deck) {
        self.saved = saved;
        self.is_changed = self.deck != self.saved;
    }

    pub fn go_to(&mut self, slide: usize) {
        let slide = slide.min(self.deck.len().max(1) - 1);
        if slide != self.slide {
            self.finish_change();
            self.slide = slide;
            self.selected.clear();
            self.typing = None;
            self.refresh();
        }
    }

    /// Call after anything has changed what is shown.
    fn refresh(&mut self) {
        self.slide = self.slide.min(self.deck.len().max(1) - 1);
        self.scene = match self.has_slide() {
            true => Arc::new(self.deck.scene(self.slide)),
            false => Arc::default(),
        };
        let scene = &self.scene;
        self.selected.retain(|&id| scene.shape(id).is_some());
        if let Some(typing) = &self.typing
            && self.words(typing.target).is_none()
        {
            self.typing = None;
        }
    }

    // ---- Changes and undo ----

    /// Makes a change that can be undone.
    pub fn edit<T>(&mut self, change: impl FnOnce(&mut Deck, usize) -> T) -> T {
        self.finish_change();
        let result = self.change(change);
        self.finish_change();
        result
    }

    /// Makes one of a row of changes, such as moving a slider or typing. They become one undo
    /// step when [`Self::finish_change`] is called.
    pub fn change<T>(&mut self, change: impl FnOnce(&mut Deck, usize) -> T) -> T {
        let before = self.deck.clone();
        let result = change(&mut self.deck, self.slide);
        self.before.get_or_insert(before);
        self.refresh();
        result
    }

    /// The same, but always starting from the state before the row. This way, dragging something
    /// back undoes the whole drag.
    pub fn drag<T>(&mut self, change: impl FnOnce(&mut Deck, usize) -> T) -> T {
        if let Some(before) = &self.before {
            self.deck = before.clone();
        }
        self.change(change)
    }

    /// Goes back to the state before a row of changes.
    pub fn cancel_change(&mut self) {
        if let Some(before) = self.before.take() {
            self.deck = before;
            self.refresh();
        }
    }

    pub fn finish_change(&mut self) {
        if let Some(before) = self.before.take()
            && before != self.deck
        {
            self.history.record(before);
            self.is_changed = self.deck != self.saved;
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo() || self.before.as_ref().is_some_and(|before| *before != self.deck)
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) {
        self.finish_change();
        let old = self.deck.clone();
        if self.history.undo(&mut self.deck) {
            self.show_difference(&old);
        }
    }

    pub fn redo(&mut self) {
        self.finish_change();
        let old = self.deck.clone();
        if self.history.redo(&mut self.deck) {
            self.show_difference(&old);
        }
    }

    /// Goes to the slide that an undo has changed.
    fn show_difference(&mut self, old: &Deck) {
        let is_same = |index: usize| {
            index < old.len() && old.id(index) == self.deck.id(index) && {
                let (a, b) = (old.trees(index).0, self.deck.trees(index).0);
                a.zip(b).is_some_and(|(a, b)| Arc::ptr_eq(&a, &b))
            }
        };
        if let Some(changed) = (0..self.deck.len()).find(|&index| !is_same(index)) {
            self.slide = changed;
        }
        self.is_changed = self.deck != self.saved;
        // The cursor could be anywhere in what is now different text.
        self.typing = None;
        self.refresh();
    }

    // ---- Slides ----

    pub fn add_slide(&mut self, layout: Option<&str>) {
        let after = self.has_slide().then_some(self.slide);
        let layout = layout.map(str::to_owned).or_else(|| self.deck.next_layout(after));
        let Some(layout) = layout else { return };
        let new = self.edit(|deck, _| deck.add_slide(after, &layout));
        self.go_to(new);
    }

    pub fn duplicate_slide(&mut self) {
        if self.has_slide() {
            let new = self.edit(|deck, slide| deck.duplicate_slide(slide));
            self.go_to(new);
        }
    }

    pub fn remove_slide(&mut self) {
        if self.has_slide() {
            self.selected.clear();
            self.typing = None;
            self.edit(|deck, slide| deck.remove_slide(slide));
        }
    }

    pub fn move_slide(&mut self, from: usize, to: usize) {
        let shown = self.has_slide().then(|| self.deck.id(self.slide));
        self.edit(|deck, _| deck.move_slide(from, to));
        if let Some(index) = shown.and_then(|id| self.deck.index_of(id)) {
            self.slide = index;
            self.refresh();
        }
    }

    // ---- Selection ----

    /// Selects only this.
    pub fn select(&mut self, id: Option<u32>) {
        self.select_all_of(id.into_iter().collect());
    }

    pub fn select_all_of(&mut self, ids: Vec<u32>) {
        self.stop_typing();
        self.selected = ids;
    }

    /// Adds something to the selection, or takes it away again.
    pub fn toggle(&mut self, id: u32) {
        self.stop_typing();
        match self.selected.iter().position(|known| *known == id) {
            Some(index) => {
                self.selected.remove(index);
            }
            None => {
                // A shape and the group around it cannot both be selected.
                let scene = self.scene.clone();
                let is_near = |other: &u32| {
                    let has = |outer: u32, inner: u32| scene.path(inner).iter().any(|s| s.id == outer);
                    has(id, *other) || has(*other, id)
                };
                self.selected.retain(|other| !is_near(other));
                self.selected.push(id);
            }
        }
    }

    pub fn select_all(&mut self) {
        if let Some(typing) = &mut self.typing {
            let target = typing.target;
            if let Some(end) = self.words(target).map(end_of)
                && let Some(typing) = &mut self.typing
            {
                typing.anchor = Spot::default();
                typing.cursor = end;
            }
        } else {
            let all = self.scene.shapes.iter().filter(|s| !s.is_fixed && s.id != 0);
            self.selected = all.map(|s| s.id).collect();
        }
    }

    /// The selected shape, if there is exactly one.
    pub fn single(&self) -> Option<&Shape> {
        match self.selected[..] {
            [id] => self.scene.shape(id),
            _ => None,
        }
    }

    pub fn selected_shapes(&self) -> impl Iterator<Item = &Shape> {
        self.selected.iter().filter_map(|&id| self.scene.shape(id))
    }

    // ---- Things on the slide ----

    pub fn delete(&mut self) {
        if self.typing.is_some() {
            self.erase(Step::Right);
        } else if !self.selected.is_empty() {
            let ids = std::mem::take(&mut self.selected);
            self.edit(|deck, slide| deck.remove_shapes(slide, &ids));
        }
    }

    pub fn copy(&self) -> Option<Clip> {
        (!self.selected.is_empty()).then(|| self.deck.copy(self.slide, &self.selected))
    }

    pub fn paste(&mut self, clip: &Clip) {
        if !self.has_slide() {
            return;
        }
        self.stop_typing();
        // On another slide, things go to the same place.
        let is_here = clip.slide == self.deck.id(self.slide);
        let moved = if is_here { COPY_MOVED } else { 0.0 };
        self.selected = self.edit(|deck, slide| deck.paste(slide, clip, moved));
        self.refresh();
    }

    pub fn duplicate(&mut self) {
        if let Some(clip) = self.copy() {
            self.paste(&clip);
        }
    }

    /// Gives the thing with this id another size, as one of a row of changes.
    pub fn resize(&mut self, id: u32, frame: Frame) {
        self.change(|deck, slide| deck.resize(slide, id, frame));
    }

    pub fn nudge(&mut self, dx: f64, dy: f64) {
        let places = self.places();
        self.change(|deck, slide| {
            for (id, frame) in places {
                deck.set_frame(slide, id, Frame { x: frame.x + dx, y: frame.y + dy, ..frame });
            }
        });
    }

    /// Where the selected things are on the slide.
    pub fn places(&self) -> Vec<(u32, Frame)> {
        let place = |&id: &u32| Some((id, self.scene.place(id)?));
        self.selected.iter().filter_map(place).collect()
    }

    pub fn set_order(&mut self, order: Order) {
        let mut ids = self.selected.clone();
        // Several things keep their order among each other.
        let place = |id: &u32| self.scene.shapes.iter().position(|s| s.id == *id);
        ids.sort_by_key(place);
        if matches!(order, Order::Forward | Order::Back) {
            ids.reverse();
        }
        self.edit(|deck, slide| ids.iter().for_each(|&id| deck.set_order(slide, id, order)));
    }

    pub fn group(&mut self) {
        // Empty places would no longer be found by the layout.
        let shapes = self.selected_shapes().filter(|s| !s.is_empty_placeholder());
        let ids: Vec<u32> = shapes.map(|s| s.id).collect();
        if ids.len() > 1 {
            self.stop_typing();
            let group = self.edit(|deck, slide| deck.group(slide, &ids));
            if let Some(group) = group {
                self.selected = vec![group];
            }
        }
    }

    pub fn ungroup(&mut self) {
        if let Some(shape) = self.single().filter(|s| matches!(s.body, Body::Group(_))) {
            let id = shape.id;
            self.selected = self.edit(|deck, slide| deck.ungroup(slide, id));
            self.refresh();
        }
    }

    /// A place for something new: in the middle, but not exactly on top of something else.
    fn free_place(&self, width: f64, height: f64) -> Frame {
        let (w, h) = self.deck.size;
        let mut frame =
            Frame { x: (w - width) / 2.0, y: (h - height) / 2.0, w: width, h: height, ..Frame::default() };
        let is_taken = |frame: &Frame| {
            self.scene.shapes.iter().any(|s| {
                (s.frame.x - frame.x).abs() < 2.0 && (s.frame.y - frame.y).abs() < 2.0
            })
        };
        while is_taken(&frame) && frame.y + height < h {
            frame.x += COPY_MOVED;
            frame.y += COPY_MOVED;
        }
        frame
    }

    /// A place for a picture or table that nobody has used yet.
    fn empty_place(&self) -> Option<u32> {
        let is_content = |shape: &&Shape| {
            let kind = shape.placeholder.as_deref().unwrap_or_default();
            shape.is_empty_placeholder() && matches!(kind, "" | "obj" | "body" | "pic" | "tbl" | "clipArt")
        };
        // Texts such as the one below a title are smaller, and meant for words.
        let is_large = |shape: &&Shape| shape.frame.h > self.deck.size.1 * 0.35;
        self.scene.shapes.iter().find(|s| is_content(s) && is_large(s)).map(|s| s.id)
    }

    /// Adds something, and selects it. It can take the place of something that is still empty.
    fn add(&mut self, frame: Frame, into: Option<u32>, add: impl FnOnce(&mut Deck, usize, Frame) -> u32) {
        if !self.has_slide() {
            self.add_slide(None);
        }
        self.stop_typing();
        let id = self.edit(|deck, slide| {
            into.into_iter().for_each(|id| deck.remove_shapes(slide, &[id]));
            add(deck, slide, frame)
        });
        self.selected = vec![id];
        self.refresh();
    }

    /// A share of the slide, for things that have no size of their own.
    fn unit(&self) -> f64 {
        self.deck.size.1 / 10.0
    }

    pub fn add_text(&mut self) {
        let unit = self.unit();
        let frame = self.free_place(unit * 7.0, unit * 0.9);
        self.add(frame, None, |deck, slide, frame| deck.add_text(slide, frame, (unit / 54.0 * 24.0).round()));
        if let [id] = self.selected[..] {
            self.start_typing(Target { shape: id, cell: None }, None);
        }
    }

    pub fn add_shape(&mut self, preset: &str) {
        let unit = self.unit();
        let is_long = preset.ends_with("Arrow") && !preset.starts_with(['u', 'd']);
        let (w, h) = match preset {
            "rect" | "roundRect" | "homePlate" | "parallelogram" | "trapezoid" => (3.6, 2.2),
            preset if preset.contains("Callout") => (3.6, 2.2),
            _ if is_long => (3.6, 1.8),
            "upArrow" | "downArrow" | "can" => (1.8, 3.0),
            "cloud" => (3.6, 2.4),
            _ => (2.6, 2.6),
        };
        let frame = self.free_place(unit * w, unit * h);
        self.add(frame, None, |deck, slide, frame| deck.add_shape(slide, preset, frame));
    }

    /// Adds a line with a tip at none, one or both ends.
    pub fn add_line(&mut self, tips: usize) {
        let unit = self.unit();
        let frame = self.free_place(unit * 4.0, 0.0);
        self.add(frame, None, |deck, slide, frame| {
            let tip = |on: bool| if on { Tip::Triangle } else { Tip::None };
            let id = deck.add_line(slide, frame, tip(tips > 0));
            if tips > 1 {
                deck.set_line(slide, id, crate::edit::LineChange::Start(tip(true)));
            }
            id
        });
    }

    /// Adds a picture as large as it is, but no larger than most of the slide. With a point, it
    /// goes there. A picture placeholder can be filled with it.
    pub fn add_picture(&mut self, new: &Import, at: Option<(f64, f64)>, into: Option<u32>) {
        let (w, h) = self.deck.size;
        let own = (new.width.max(1) as f64 * 0.75, new.height.max(1) as f64 * 0.75);
        let into = if at.is_some() { into } else { into.or_else(|| self.empty_place()) };
        let place = into.and_then(|id| self.scene.place(id));
        let (most_w, most_h) = place.map_or((w * 0.8, h * 0.8), |p| (p.w, p.h));
        let mut scale = (most_w / own.0).min(most_h / own.1);
        if place.is_none() {
            scale = scale.min(1.0);
        }
        let mut frame = self.free_place(own.0 * scale, own.1 * scale);
        if let Some((x, y)) = at.or(place.map(|p| p.center())) {
            (frame.x, frame.y) = (x - frame.w / 2.0, y - frame.h / 2.0);
        }
        self.add(frame, into, |deck, slide, frame| deck.add_picture(slide, new, frame));
    }

    pub fn add_table(&mut self, columns: usize, rows: usize) {
        let (w, _) = self.deck.size;
        let unit = self.unit();
        let into = self.empty_place();
        let height = unit * 0.75 * rows as f64;
        let mut frame = self.free_place(w * 0.8, height);
        if let Some(place) = into.and_then(|id| self.scene.place(id)) {
            frame = Frame { h: height, ..place };
        }
        self.add(frame, into, |deck, slide, frame| deck.add_table(slide, columns, rows, frame));
    }

    // ---- Text ----

    /// The words of a shape or cell on this slide.
    pub fn words(&self, target: Target) -> Option<&Words> {
        let shape = self.scene.shape(target.shape)?;
        match (target.cell, &shape.body) {
            (None, _) => shape.words.as_ref().filter(|_| shape.takes_text()),
            (Some((row, column)), Body::Table(table)) => {
                let cell = table.rows.get(row)?.cells.get(column)?;
                (!cell.is_covered).then_some(&cell.words)
            }
            _ => None,
        }
    }

    /// The lines of a text and where they are.
    pub fn laid(&self, target: Target) -> Option<Laid> {
        let words = self.words(target)?;
        let path = self.scene.path(target.shape);
        let (shape, groups) = path.split_last()?;
        let mut at = Transform::identity();
        for group in groups {
            at = at.pre_concat(group.frame.transform());
        }
        let layout = match (target.cell, &shape.body) {
            (Some((row, column)), Body::Table(table)) => {
                let grid = render::TableGrid::new(table, shape.frame.w);
                let area = grid.area(column, row, table.rows[row].cells[column].span);
                at = at.pre_concat(shape.frame.upright()).pre_translate(area.x, area.y);
                TextLayout::new(words, area.w as f64, area.h as f64)
            }
            _ => {
                at = at.pre_concat(render::text_transform(shape));
                render::lay_out(words, shape.text_area)
            }
        };
        Some(Laid { layout, at })
    }

    /// Puts the cursor into a text, at a point of the slide or at the end.
    pub fn start_typing(&mut self, target: Target, at: Option<(f64, f64)>) {
        if self.words(target).is_none() {
            // Shapes get their words with the first letter. Until then, there is nothing to show.
            let takes_text = self.scene.shape(target.shape).is_some_and(Shape::takes_text);
            if target.cell.is_some() || !takes_text {
                return;
            }
            self.finish_change();
            self.change(|deck, slide| deck.change_text(slide, target, |_| ()));
        }
        let Some(words) = self.words(target) else { return };
        let end = end_of(words);
        let cursor = at.and_then(|point| self.spot_at(target, point)).unwrap_or(end);
        self.finish_change();
        self.selected = vec![target.shape];
        self.typing =
            Some(Typing { target, cursor, anchor: cursor, composing: None, next: Vec::new() });
    }

    pub fn stop_typing(&mut self) {
        if self.typing.take().is_some() {
            self.finish_change();
        }
    }

    /// Whether a shape has letters at a point of the slide, or close to it.
    pub fn has_letters_at(&self, shape: u32, (x, y): (f64, f64), reach: f64) -> bool {
        let target = Target { shape, cell: None };
        let Some((words, laid)) = self.words(target).zip(self.laid(target)) else { return false };
        let Some(back) = laid.at.invert() else { return false };
        let mut point = tiny_skia::Point::from_xy(x as f32, y as f32);
        back.map_point(&mut point);
        let is_near = |values: [f32; 4], value: f32| {
            let (low, high) = values.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            (low - reach as f32..=high + reach as f32).contains(&value)
        };
        let lines = laid.layout.selection(Spot::new(0, 0), end_of(words));
        lines.iter().any(|line| is_near(line.map(|c| c.0), point.x) && is_near(line.map(|c| c.1), point.y))
    }

    fn spot_at(&self, target: Target, (x, y): (f64, f64)) -> Option<Spot> {
        let laid = self.laid(target)?;
        let mut point = tiny_skia::Point::from_xy(x as f32, y as f32);
        laid.at.invert()?.map_point(&mut point);
        Some(laid.layout.spot_at(point.x, point.y))
    }

    /// Moves the cursor to a point of the slide.
    pub fn click_text(&mut self, point: (f64, f64), keeps_anchor: bool) {
        let Some(target) = self.typing.as_ref().map(|t| t.target) else { return };
        if let Some(spot) = self.spot_at(target, point) {
            self.set_cursor(spot, keeps_anchor);
        }
    }

    fn set_cursor(&mut self, spot: Spot, keeps_anchor: bool) {
        // What was typed before is a change of its own.
        if self.typing.as_ref().is_some_and(|t| t.cursor != spot) {
            self.finish_change();
        }
        if let Some(typing) = &mut self.typing {
            if typing.cursor != spot {
                typing.next.clear();
            }
            typing.cursor = spot;
            if !keeps_anchor {
                typing.anchor = spot;
            }
        }
    }

    pub fn select_word(&mut self, point: (f64, f64)) {
        let Some(target) = self.typing.as_ref().map(|t| t.target) else { return };
        let word = self
            .spot_at(target, point)
            .and_then(|spot| Some(self.laid(target)?.layout.word(spot)));
        if let (Some((from, to)), Some(typing)) = (word, &mut self.typing) {
            (typing.anchor, typing.cursor) = (from, to);
        }
    }

    /// Selects the paragraph with the cursor.
    pub fn select_paragraph(&mut self) {
        let Some(target) = self.typing.as_ref().map(|t| t.target) else { return };
        let Some(words) = self.words(target) else { return };
        let lengths: Vec<usize> = words.paragraphs.iter().map(|p| p.text().len()).collect();
        if let Some(typing) = &mut self.typing {
            let paragraph = typing.cursor.paragraph;
            typing.anchor = Spot::new(paragraph, 0);
            typing.cursor = Spot::new(paragraph, lengths.get(paragraph).copied().unwrap_or(0));
        }
    }

    pub fn step(&mut self, step: Step, keeps_anchor: bool) {
        let Some(typing) = self.typing.clone() else { return };
        let (from, to) = typing.range();
        // Without Shift, the arrows go to the ends of what is selected.
        let spot = match step {
            Step::Left if typing.is_selecting() && !keeps_anchor => from,
            Step::Right if typing.is_selecting() && !keeps_anchor => to,
            _ => match self.laid(typing.target) {
                Some(laid) => laid.layout.step(typing.cursor, step),
                None => return,
            },
        };
        self.set_cursor(spot, keeps_anchor);
    }

    /// Goes to the start or the end of the whole text.
    pub fn go_to_end(&mut self, is_start: bool, keeps_anchor: bool) {
        let Some(typing) = &self.typing else { return };
        let end = self.words(typing.target).map(end_of).unwrap_or_default();
        self.set_cursor(if is_start { Spot::default() } else { end }, keeps_anchor);
    }

    /// Changes the text, and puts the cursor where the change says.
    fn retype(&mut self, change: impl FnOnce(&mut Element, &Typing) -> Spot) {
        let Some(typing) = self.typing.clone() else { return };
        let target = typing.target;
        let spot =
            self.change(|deck, slide| deck.change_text(slide, target, |body| change(body, &typing)));
        if let (Some(spot), Some(typing)) = (spot, &mut self.typing) {
            (typing.cursor, typing.anchor) = (spot, spot);
            typing.composing = None;
        }
    }

    /// Types text, in place of what is selected. `\n` begins a new paragraph.
    pub fn insert(&mut self, text: &str) {
        let text: String =
            text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t' | '\u{b}')).collect();
        if text.is_empty() {
            return;
        }
        if text == "\n" {
            self.finish_change();
        }
        self.retype(|body, typing| {
            let (from, to) = typing.composing.unwrap_or(typing.range());
            typing::remove(body, from, to);
            let end = typing::insert(body, from, &text);
            for change in &typing.next {
                typing::change_letters(body, Some((from, end)), change);
            }
            end
        });
        if let Some(typing) = &mut self.typing
            && text != "\n"
        {
            typing.next.clear();
        }
    }

    /// Shows letters of an input method that are not final yet.
    pub fn compose(&mut self, text: &str) {
        let is_active = self.typing.as_ref().is_some_and(|t| t.composing.is_some());
        if text.is_empty() && !is_active {
            return;
        }
        let mut start = Spot::default();
        let mut next = Vec::new();
        self.retype(|body, typing| {
            let (from, to) = typing.composing.unwrap_or(typing.range());
            (start, next) = (from, typing.next.clone());
            typing::remove(body, from, to);
            let end = typing::insert(body, from, text);
            for change in &next {
                typing::change_letters(body, Some((from, end)), change);
            }
            end
        });
        if let Some(typing) = &mut self.typing {
            typing.composing = (typing.cursor != start).then_some((start, typing.cursor));
            typing.next = next;
        }
    }

    /// Ends what an input method has begun, with its final text.
    pub fn commit(&mut self, text: &str) {
        if text.is_empty() {
            self.compose("");
        } else {
            self.insert(text);
        }
    }

    /// Deletes what is selected, or else up to where a step leads.
    pub fn erase(&mut self, step: Step) {
        let Some(typing) = self.typing.clone() else { return };
        let (mut from, mut to) = typing.range();
        if from == to {
            let Some(laid) = self.laid(typing.target) else { return };
            // Backspace at the start of a line in a list ends the list first.
            if step == Step::Left && from.at == 0 && self.leave_list(&typing) {
                return;
            }
            let other = laid.layout.reach_of_key(from, step);
            (from, to) = (from.min(other), to.max(other));
        }
        self.retype(|body, _| typing::remove(body, from, to));
    }

    fn leave_list(&mut self, typing: &Typing) -> bool {
        let paragraph = self.words(typing.target).and_then(|w| w.paragraphs.get(typing.cursor.paragraph));
        let has_sign = paragraph.is_some_and(|p| p.bullet != crate::words::Bullet::None);
        if has_sign {
            self.change_paragraphs(ParagraphChange::List(typing::List::None));
        }
        has_sign
    }

    pub fn selected_text(&self) -> Option<String> {
        let typing = self.typing.as_ref().filter(|t| t.is_selecting())?;
        let body = self.deck.text_body(self.slide, typing.target)?;
        let (from, to) = typing.range();
        Some(typing::copy(body, from, to))
    }

    // ---- The look of text ----

    /// All texts that a change goes to if nothing in them is selected.
    fn targets(&self) -> Vec<Target> {
        fn collect(shape: &Shape, targets: &mut Vec<Target>) {
            match &shape.body {
                Body::Table(table) => {
                    for (y, row) in table.rows.iter().enumerate() {
                        let cells = row.cells.iter().enumerate().filter(|(_, c)| !c.is_covered);
                        targets.extend(cells.map(|(x, _)| Target { shape: shape.id, cell: Some((y, x)) }));
                    }
                }
                Body::Group(shapes) => shapes.iter().for_each(|s| collect(s, targets)),
                _ if shape.takes_text() => targets.push(Target { shape: shape.id, cell: None }),
                _ => {}
            }
        }
        let mut targets = Vec::new();
        self.selected_shapes().for_each(|shape| collect(shape, &mut targets));
        targets
    }

    pub fn has_text(&self) -> bool {
        self.typing.is_some() || !self.targets().is_empty()
    }

    /// The paragraph and letters that the controls for text describe: the ones at the cursor, or
    /// else the first ones.
    pub fn look(&self) -> Option<(Paragraph, Style, Words)> {
        let (target, spot) = match &self.typing {
            Some(typing) => (typing.target, typing.range().0),
            None => {
                let targets = self.targets();
                let has_words = |t: &&Target| self.words(**t).is_some_and(|w| !w.is_empty());
                (*targets.iter().find(has_words).or(targets.first())?, Spot::default())
            }
        };
        let words = self.words(target)?;
        let paragraph = words.paragraphs.get(spot.paragraph)?;
        // A cursor takes on the look of the letter before it, and a selection of the first in it.
        let is_selecting = self.typing.as_ref().is_some_and(Typing::is_selecting);
        let mut end = 0;
        let piece = paragraph.pieces.iter().find(|piece| {
            end += piece.text.len();
            end > spot.at || end == spot.at && !is_selecting
        });
        let mut style = piece.or(paragraph.pieces.last()).map_or(&paragraph.end, |p| &p.style).clone();
        for change in self.typing.iter().flat_map(|t| &t.next) {
            match change.clone() {
                LetterChange::Bold(on) => style.bold = on,
                LetterChange::Italic(on) => style.italic = on,
                LetterChange::Underline(on) => style.underline = on,
                LetterChange::Strike(on) => style.strike = on,
                LetterChange::Size(size) => style.size = size,
                LetterChange::Color(color) => style.color = color,
                LetterChange::Highlight(color) => style.highlight = color,
                LetterChange::Font(name) => style.latin = Some(name),
                LetterChange::Look(look) => style = Style { link: style.link, ..*look },
                LetterChange::Link(_) => {}
            }
        }
        let mut words = words.clone();
        words.paragraphs.clear();
        Some((paragraph.clone(), style, words))
    }

    /// Changes the look of selected letters, of the next ones that are typed, or of all text in
    /// the selected things.
    pub fn change_letters(&mut self, change: LetterChange) {
        let Some(typing) = self.typing.clone() else {
            let targets = self.targets();
            self.change(|deck, slide| {
                for target in targets {
                    deck.change_text(slide, target, |body| typing::change_letters(body, None, &change));
                }
            });
            return;
        };
        let is_empty = self.words(typing.target).is_none_or(Words::is_empty);
        if typing.is_selecting() || is_empty {
            let range = typing.is_selecting().then(|| typing.range());
            self.change(|deck, slide| {
                deck.change_text(slide, typing.target, |body| typing::change_letters(body, range, &change))
            });
        } else if let Some(typing) = &mut self.typing {
            let kind = std::mem::discriminant(&change);
            typing.next.retain(|known| std::mem::discriminant(known) != kind);
            typing.next.push(change);
        }
    }

    /// Gives a whole text the look of other letters, and selects the thing it is in.
    pub fn set_look(&mut self, target: Target, look: Box<Style>) {
        self.select(Some(target.shape));
        let change = LetterChange::Look(look);
        self.edit(|deck, slide| {
            deck.change_text(slide, target, |body| typing::change_letters(body, None, &change));
        });
    }

    /// Lets the selected letters lead to an address, or no longer. Without a selection this is about
    /// the link around the cursor, about the address itself as new text, or about all text in the
    /// selected things.
    pub fn set_link(&mut self, address: Option<&str>) {
        let address = address.and_then(web_address);
        self.finish_change();
        let places: Vec<(Target, Spot, Spot)> = match self.typing.clone() {
            None => {
                let end = |target: Target| self.words(target).map(end_of);
                self.targets().into_iter().filter_map(|t| Some((t, Spot::default(), end(t)?))).collect()
            }
            Some(typing) => {
                let (mut from, mut to) = typing.range();
                if from == to {
                    if let Some((start, end)) = self.link_around(typing.target, from) {
                        (from.at, to.at) = (start, end);
                    } else if let Some(address) = &address {
                        self.insert(address.strip_prefix("mailto:").unwrap_or(address));
                        to = self.typing.as_ref().map_or(from, |t| t.cursor);
                    }
                }
                vec![(typing.target, from, to)]
            }
        };
        self.change(|deck, slide| {
            let part = deck.part(slide).to_owned();
            let rel = address.map(|address| deck.package.relate_outside(&part, "hyperlink", &address));
            let change = LetterChange::Link(rel);
            for (target, from, to) in places.into_iter().filter(|(_, from, to)| from < to) {
                let range = Some((from, to));
                deck.change_text(slide, target, |body| typing::change_letters(body, range, &change));
            }
        });
        self.finish_change();
    }

    /// Where the link at a place in a paragraph starts and ends.
    fn link_around(&self, target: Target, spot: Spot) -> Option<(usize, usize)> {
        let paragraph = self.words(target)?.paragraphs.get(spot.paragraph)?;
        let mut links: Vec<(usize, usize, &str)> = Vec::new();
        let mut start = 0;
        for piece in &paragraph.pieces {
            let end = start + piece.text.len();
            if let Some(link) = &piece.style.link {
                // One link can have several looks.
                match links.last_mut().filter(|last| last.1 == start && last.2 == link) {
                    Some(last) => last.1 = end,
                    None => links.push((start, end, link)),
                }
            }
            start = end;
        }
        links.into_iter().find(|link| (link.0..=link.1).contains(&spot.at)).map(|link| (link.0, link.1))
    }

    pub fn change_paragraphs(&mut self, change: ParagraphChange) {
        let (targets, from, to) = match &self.typing {
            Some(typing) => {
                let (from, to) = typing.range();
                (vec![typing.target], from.paragraph, to.paragraph)
            }
            None => (self.targets(), 0, usize::MAX),
        };
        self.change(|deck, slide| {
            for target in targets {
                deck.change_text(slide, target, |body| typing::change_paragraphs(body, from, to, change));
            }
        });
    }

    /// Places the text of everything selected at the top, in the middle or at the bottom.
    pub fn set_anchor(&mut self, anchor: crate::words::Anchor) {
        let targets = self.typing.as_ref().map_or_else(|| self.targets(), |t| vec![t.target]);
        self.edit(|deck, slide| targets.iter().for_each(|&target| deck.set_anchor(slide, target, anchor)));
    }

    // ---- Tables ----

    /// The cell with the cursor.
    pub fn cell(&self) -> Option<(u32, (usize, usize))> {
        let target = self.typing.as_ref()?.target;
        Some((target.shape, target.cell?))
    }

    /// Goes to the next or last cell, and adds a row after the very last one.
    pub fn next_cell(&mut self, is_back: bool) {
        let Some((id, (row, column))) = self.cell() else { return };
        let Some(Body::Table(table)) = self.scene.shape(id).map(|s| &s.body) else { return };
        let columns = table.columns.len();
        let count = table.rows.len() * columns;
        let is_free = |index: &usize| {
            let cell = table.rows[index / columns].cells.get(index % columns);
            cell.is_some_and(|c| !c.is_covered)
        };
        let here = row * columns + column;
        let next = if is_back { (0..here).rev().find(is_free) } else { (here + 1..count).find(is_free) };
        let next = match next {
            Some(next) => next,
            None if is_back => return,
            None => {
                let rows = table.rows.len();
                self.edit(|deck, slide| deck.insert_row(slide, id, rows));
                count
            }
        };
        self.start_typing(Target { shape: id, cell: Some((next / columns, next % columns)) }, None);
        self.select_all();
    }

    /// Changes the rows or columns around the cursor, which then goes to the given cell.
    pub fn change_grid(
        &mut self,
        cell: (usize, usize),
        change: impl FnOnce(&mut Deck, usize, u32),
    ) {
        let Some((id, _)) = self.cell() else { return };
        self.typing = None;
        self.edit(|deck, slide| change(deck, slide, id));
        self.selected = vec![id];
        self.refresh();
        let Some(Body::Table(table)) = self.scene.shape(id).map(|s| &s.body) else { return };
        let row = cell.0.min(table.rows.len().max(1) - 1);
        let column = cell.1.min(table.columns.len().max(1) - 1);
        self.start_typing(Target { shape: id, cell: Some((row, column)) }, None);
    }

    pub fn set_cell_fill(&mut self, color: Option<Color>) {
        if let Some((id, cell)) = self.cell() {
            self.change(|deck, slide| deck.set_cell_fill(slide, id, cell, color));
        }
    }
}
