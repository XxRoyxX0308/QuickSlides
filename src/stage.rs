//! The slide in the middle of the window: choosing, moving, resizing and turning what is on it,
//! and typing right where the text is.

use crate::canvas::{LinkPlace, Links};
use crate::document::Document;
use crate::edit::{Order, Target};
use crate::handles::{self, Guide, HANDLES, Marks, Point};
use crate::lang::Text;
use crate::pictures::{Pictures, Place};
use crate::render::{self, TableGrid};
use crate::scene::{Body, Frame, Scene, Shape};
use crate::shapes;
use crate::style::Fill;
use crate::text::Step;
use crate::theme;
use crate::typing::{LetterChange, ParagraphChange};
use crate::words::Style;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, ImeEvent, Key, Modifiers, OpenUrl, PointerButton, Pos2,
    Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2,
};
use egui_phosphor::regular as icon;
use std::sync::Arc;
use tiny_skia::Transform;

/// The shapes to choose from, by the names that files have for them.
pub const SHAPES: [&str; 24] = [
    "rect", "roundRect", "ellipse", "triangle", "diamond", "parallelogram", "trapezoid", "hexagon",
    "plus", "star5", "heart", "cloud", "rightArrow", "leftArrow", "upArrow", "downArrow",
    "leftRightArrow", "chevron", "homePlate", "wedgeRoundRectCallout", "wedgeEllipseCallout", "can",
    "donut", "lightningBolt",
];

/// The space around the slide, in pixels.
const MARGIN: f32 = 24.0;
/// How far guides go beyond the slide.
const OVERHANG: f32 = 12.0;
/// How close the mouse has to be, in pixels.
const REACH: f32 = 7.0;
const TURN_REACH: f32 = 26.0;
/// Keys pressed within this time become one undo step.
const BURST: f64 = 1.2;

/// What a click or a key asks the window to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Cut,
    Copy,
    Paste,
    /// Fill a picture placeholder.
    PickPicture(u32),
    /// Play the video or sound of a shape.
    Play(u32),
    /// Go forward or back by some slides.
    Go(i32),
}

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Nothing,
    Shape(u32),
    /// The frame around what is selected, or around an empty place.
    Frame(u32),
    /// The text that is being edited.
    Text,
    Handle((i8, i8)),
    Turn,
    /// The end of a line, or its start.
    End(bool),
    Knob(usize),
    /// The right side of a column.
    Column(usize),
}

enum Drag {
    Move { from: Point, places: Vec<(u32, Frame)>, marks: Marks },
    Size { id: u32, frame: Frame, handle: (i8, i8), marks: Marks },
    Turn { id: u32, frame: Frame },
    End { id: u32, frame: Frame, is_end: bool, marks: Marks },
    Knob { id: u32, frame: Frame, preset: String, adjust: Vec<(String, f64)>, knob: usize },
    Column { id: u32, column: usize, left: f64 },
    Choose { from: Point, to: Point },
    Text,
}

/// Where the slide is on screen.
#[derive(Clone, Copy)]
struct View {
    rect: Rect,
    /// Pixels per point of the slide.
    scale: f32,
}

impl View {
    fn to_screen(self, (x, y): Point) -> Pos2 {
        self.rect.min + vec2(x as f32, y as f32) * self.scale
    }

    fn to_slide(self, at: Pos2) -> Point {
        let v = (at - self.rect.min) / self.scale;
        (v.x as f64, v.y as f64)
    }

    fn reach(self) -> f64 {
        (REACH / self.scale) as f64
    }
}

pub struct Stage {
    /// Where the slide is on screen.
    pub frame: Rect,
    /// Pixels per point. `None` shows the whole slide.
    zoom: Option<f32>,
    /// How far the slide is moved from the middle.
    pan: Vec2,
    /// The width of the slide in points.
    width: f32,
    drag: Option<Drag>,
    /// What is under the mouse, or what is being dragged.
    hot: Hit,
    /// The look for the next text that is clicked or dragged across.
    pub brush: Option<Box<Style>>,
    /// The links on the slide, and the one under the mouse.
    links: Option<(Arc<Scene>, Links)>,
    link: Option<LinkPlace>,
    guides: Vec<Guide>,
    wheel: f32,
    last_key: f64,
    typing_since: f64,
}

impl Default for Stage {
    fn default() -> Stage {
        Stage {
            frame: Rect::NOTHING,
            zoom: None,
            pan: Vec2::ZERO,
            width: 1.0,
            drag: None,
            hot: Hit::Nothing,
            brush: None,
            links: None,
            link: None,
            guides: Vec::new(),
            wheel: 0.0,
            last_key: f64::MIN,
            typing_since: f64::MIN,
        }
    }
}

impl Stage {
    /// True shortly after a key that changed something, while more may come.
    pub fn is_in_burst(&self, now: f64) -> bool {
        now - self.last_key < BURST
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn is_fitted(&self) -> bool {
        self.zoom.is_none()
    }

    pub fn show_all(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
    }

    /// Zooms around the middle.
    pub fn zoom_by(&mut self, factor: f32) {
        self.pan *= factor;
        self.zoom = Some(self.last_scale() * factor);
    }

    fn last_scale(&self) -> f32 {
        self.frame.width() / self.width.max(1.0)
    }

    /// From the screen to the slide.
    pub fn to_slide(&self, at: Pos2) -> Option<(f64, f64)> {
        let view = View { rect: self.frame, scale: self.last_scale() };
        self.frame.contains(at).then(|| view.to_slide(at))
    }

    fn view(&mut self, area: Rect, scene: &Scene) -> View {
        let size = vec2(scene.width.max(1.0) as f32, scene.height.max(1.0) as f32);
        self.width = size.x;
        let room = (area.size() - Vec2::splat(2.0 * MARGIN)).max(Vec2::splat(40.0));
        let fit = (room.x / size.x).min(room.y / size.y);
        let scale = self.zoom.map_or(fit, |z| z.clamp(fit.min(0.3), 12.0));
        self.zoom = self.zoom.map(|_| scale);
        let most = ((size * scale - room) / 2.0).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-most, most);
        let rect = Rect::from_center_size(area.center() + self.pan, size * scale);
        self.frame = rect;
        View { rect, scale }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        document: &mut Document,
        pictures: &mut Pictures,
        t: &'static Text,
        is_active: bool,
    ) -> Vec<Action> {
        let area = ui.max_rect();
        let id = egui::Id::unique("stage");
        let response = ui.interact(area, id, Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, t.slide));
        let mut actions = Vec::new();
        let view = self.view(area, document.scene());

        let is_active = is_active && document.has_slide();
        let is_popup = egui::Popup::is_any_open(ui.ctx());
        if is_active && !is_popup {
            self.wheel(ui, &response, area, view, &mut actions);
            // Keys belong to the slide, unless something else has asked for them.
            if ui.memory(|m| m.focused().is_none()) || response.is_pointer_button_down_on() {
                ui.memory_mut(|m| m.request_focus(id));
            }
            let is_busy = document.typing().is_some() || !document.selected().is_empty();
            let filter = egui::EventFilter {
                tab: is_busy,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            if ui.memory(|m| m.has_focus(id)) {
                self.keys(ui, document, &mut actions);
            }
        }
        let view = self.view(area, document.scene());
        if is_active {
            self.mouse(ui, &response, document, view, &mut actions);
        } else {
            self.hot = Hit::Nothing;
        }
        if !is_active || is_popup {
            self.link = None;
        }

        self.paint(ui, document, pictures, t, view);
        self.paint_link(ui, t, view);
        if is_active && (response.contains_pointer() || self.drag.is_some()) {
            self.paint_pointer(ui, document);
        }
        if is_active && ui.memory(|m| m.has_focus(id)) {
            self.tell_input_method(ui, document, view);
        }
        if is_active {
            context_menu(&response, document, t, &mut actions);
        }
        actions
    }

    // ---- Wheel ----

    fn wheel(&mut self, ui: &egui::Ui, response: &egui::Response, area: Rect, view: View, actions: &mut Vec<Action>) {
        let Some(at) = response.hover_pos() else { return };
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            let center = area.center() + self.pan;
            self.pan = at + (center - at) * zoom - area.center();
            self.zoom = Some(view.scale * zoom);
            return;
        }
        let scroll = ui.input(|i| i.smooth_scroll_delta);
        if scroll == Vec2::ZERO {
            self.wheel = 0.0;
            return;
        }
        if view.rect.height() > area.height() || view.rect.width() > area.width() {
            self.pan += scroll;
            return;
        }
        // With the whole slide in view, the wheel goes to the next one.
        self.wheel += scroll.y;
        if self.wheel.abs() > 30.0 {
            actions.push(Action::Go(if self.wheel > 0.0 { -1 } else { 1 }));
            self.wheel = 0.0;
        }
    }

    // ---- Mouse ----

    fn mouse(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        document: &mut Document,
        view: View,
        actions: &mut Vec<Action>,
    ) {
        let modifiers = ui.input(|i| i.modifiers);
        let now = ui.input(|i| i.time);
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed()) {
            // A click elsewhere ends what an input method has begun.
            ui.memory_mut(|m| m.interrupt_ime());
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let point = view.to_slide(origin);
            if self.brush.is_some() {
                document.finish_change();
                if let Some(target) = text_at(document, point, view.reach()) {
                    document.start_typing(target, Some(point));
                    self.drag = Some(Drag::Text);
                }
            } else {
                self.hot = hit(document, view, origin);
                self.start_drag(document, self.hot, point, modifiers);
            }
        }
        if let Some(at) = response.interact_pointer_pos()
            && response.dragged_by(PointerButton::Primary)
        {
            self.drag_to(document, view, view.to_slide(at), modifiers);
        }
        if response.dragged_by(PointerButton::Middle) {
            self.pan += response.drag_delta();
        }
        if response.drag_stopped() && self.drag.take().is_some() {
            self.guides.clear();
            document.finish_change();
            if document.typing().is_some_and(|t| t.is_selecting())
                && let Some(look) = self.brush.take()
            {
                document.change_letters(LetterChange::Look(look));
                document.finish_change();
            }
        }
        self.find_link(ui, response, document, view);
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
            && let Some(look) = self.brush.take()
        {
            if let Some(target) = text_at(document, view.to_slide(at), view.reach()) {
                document.set_look(target, look);
            }
        } else if response.clicked()
            && modifiers.command
            && let Some(link) = self.link.as_ref().filter(|link| link.is_safe())
        {
            ui.ctx().open_url(OpenUrl::new_tab(&link.address));
        } else if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let hit = hit(document, view, at);
            let point = view.to_slide(at);
            if hit == Hit::Text {
                // The first clicks only got here.
                let is_settled = now - self.typing_since > 0.5;
                if response.triple_clicked() && is_settled {
                    document.select_paragraph();
                } else if response.double_clicked() && is_settled {
                    document.select_word(point);
                } else {
                    document.click_text(point, modifiers.shift);
                }
            } else {
                let was_typing = document.typing().is_some();
                click(document, hit, point, modifiers, actions);
                if !was_typing && document.typing().is_some() {
                    self.typing_since = now;
                }
                if response.double_clicked()
                    && let (Hit::Shape(top) | Hit::Frame(top), scene) = (hit, document.scene())
                    && let Some((id, _)) = scene.media_at(point.0, point.1)
                    && scene.path(id).iter().any(|shape| shape.id == top)
                {
                    actions.push(Action::Play(id));
                }
            }
        }
        if response.secondary_clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            // The menu is about what was clicked.
            match hit(document, view, at) {
                Hit::Shape(id) | Hit::Frame(id) if !document.selected().contains(&id) => {
                    document.select(Some(id));
                }
                Hit::Nothing => document.select(None),
                _ => {}
            }
        }
        if self.drag.is_none() {
            self.hot = response.hover_pos().map_or(Hit::Nothing, |at| hit(document, view, at));
        }
        if self.brush.is_some() {
            let at = response.hover_pos().map(|at| view.to_slide(at));
            if at.is_some_and(|at| text_at(document, at, view.reach()).is_some()) {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
        } else if response.hovered() || self.drag.is_some() {
            let opens = modifiers.command && self.link.as_ref().is_some_and(LinkPlace::is_safe);
            let icon = if opens { CursorIcon::PointingHand } else { cursor(document, self.hot) };
            ui.ctx().set_cursor_icon(icon);
        }
    }

    /// Looks for a link under the mouse.
    fn find_link(&mut self, ui: &egui::Ui, response: &egui::Response, document: &Document, view: View) {
        // Typing hides it until the mouse moves again, as it could cover what is typed.
        let moved = ui.input(|i| i.time - f64::from(i.pointer.time_since_last_movement()));
        let is_free = self.drag.is_none() && moved > self.last_key;
        self.link = response.hover_pos().filter(|_| is_free).and_then(|at| {
            if !matches!(hit(document, view, at), Hit::Text | Hit::Shape(_) | Hit::Frame(_) | Hit::Nothing) {
                return None;
            }
            let scene = document.scene();
            if self.links.as_ref().is_none_or(|(known, _)| !Arc::ptr_eq(known, scene)) {
                self.links = Some((scene.clone(), render::links(scene)));
            }
            let (x, y) = view.to_slide(at);
            self.links.as_ref()?.1.at(x as f32, y as f32).cloned()
        });
    }

    /// Links can look like any other text, so show where one is and where it leads.
    fn paint_link(&self, ui: &egui::Ui, t: &'static Text, view: View) {
        let (Some(link), Some((_, links))) = (&self.link, &self.links) else { return };
        let corners = |place: &LinkPlace| {
            place.corners().map(|(x, y)| view.to_screen((x.into(), y.into()))).to_vec()
        };
        // One link can go over several lines.
        for place in links.places.iter().filter(|place| place.address == link.address) {
            let color = theme::PENCIL.gamma_multiply(0.18);
            ui.painter().add(egui::Shape::convex_polygon(corners(place), color, Stroke::NONE));
        }
        let area = Rect::from_points(&corners(link));
        let id = egui::Id::unique("link");
        let bubble = egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, area);
        bubble.show(|ui| {
            ui.label(format!("{}  {}", icon::LINK, link.readable()));
            if link.is_safe() {
                ui.label(egui::RichText::new(t.open_link_hint).color(theme::INK_SOFT).size(12.0));
            }
        });
    }

    /// Signs that go with the mouse pointer, or take its place, as systems have none for this.
    fn paint_pointer(&self, ui: &egui::Ui, document: &Document) {
        if self.brush.is_none() && self.hot != Hit::Turn {
            return;
        }
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("pointer"));
        let painter = ui.ctx().layer_painter(layer);
        if self.brush.is_none() {
            let turn = single_place(document).map_or(0.0, |(_, frame)| frame.turn);
            return paint_turn_pointer(&painter, at, turn.to_radians() as f32);
        }
        let write = |moved: Vec2, color| {
            let at = at + vec2(15.0, 13.0) + moved;
            painter.text(at, Align2::CENTER_CENTER, icon::PAINT_BRUSH, theme::regular(23.0), color);
        };
        // White around it keeps it visible on every color.
        for step in 0..8 {
            write(Vec2::angled(step as f32 * std::f32::consts::FRAC_PI_4) * 1.5, Color32::WHITE);
        }
        write(Vec2::ZERO, theme::INK);
    }

    fn start_drag(&mut self, document: &mut Document, hit: Hit, from: Point, modifiers: Modifiers) {
        document.finish_change();
        self.drag = match hit {
            Hit::Nothing => {
                if !modifiers.shift {
                    document.select(None);
                }
                Some(Drag::Choose { from, to: from })
            }
            Hit::Text => {
                document.click_text(from, modifiers.shift);
                Some(Drag::Text)
            }
            Hit::Shape(id) | Hit::Frame(id) => {
                if !document.selected().contains(&id) {
                    if modifiers.shift { document.toggle(id) } else { document.select(Some(id)) }
                }
                document.stop_typing();
                let places = document.places();
                Some(Drag::Move { from, marks: marks(document), places })
            }
            _ => start_pull(document, hit),
        };
    }

    fn drag_to(&mut self, document: &mut Document, view: View, to: Point, modifiers: Modifiers) {
        self.guides.clear();
        // Holding Alt switches off lining up.
        let reach = if modifiers.alt { -1.0 } else { view.reach() };
        match &mut self.drag {
            None => {}
            Some(Drag::Text) => document.click_text(to, true),
            Some(Drag::Choose { from, to: end }) => {
                *end = to;
                let (x0, x1) = (from.0.min(to.0), from.0.max(to.0));
                let (y0, y1) = (from.1.min(to.1), from.1.max(to.1));
                let is_inside = |shape: &&Shape| {
                    let [left, top, right, bottom] = shape.frame.bounds();
                    left >= x0 && right <= x1 && top >= y0 && bottom <= y1
                };
                let shapes = document.scene().shapes.iter().filter(|s| !s.is_fixed && s.id != 0);
                let ids = shapes.filter(is_inside).map(|s| s.id).collect();
                document.select_all_of(ids);
            }
            Some(Drag::Move { from, places, marks }) => {
                let (mut dx, mut dy) = (to.0 - from.0, to.1 - from.1);
                if modifiers.shift {
                    if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                }
                let bounds = bounds(places.iter().map(|p| p.1));
                let [left, top, right, bottom] = bounds;
                let x = [left + dx, (left + right) / 2.0 + dx, right + dx];
                let y = [top + dy, (top + bottom) / 2.0 + dy, bottom + dy];
                let ((sx, sy), guides) = marks.snap(&x, &y, reach);
                self.guides = guides;
                document.drag(|deck, slide| {
                    for (id, frame) in places.iter() {
                        let (x, y) = (frame.x + dx + sx, frame.y + dy + sy);
                        deck.set_frame(slide, *id, Frame { x, y, ..*frame });
                    }
                });
            }
            Some(Drag::Size { id, frame, handle, marks }) => {
                let shape = document.scene().shape(*id);
                let is_whole = shape.is_some_and(|s| matches!(s.body, Body::Picture(..) | Body::Group(_)));
                let mut to = to;
                if frame.turn == 0.0 {
                    let x = if handle.0 == 0 { &[][..] } else { &[to.0][..] };
                    let y = if handle.1 == 0 { &[][..] } else { &[to.1][..] };
                    let ((dx, dy), guides) = marks.snap(x, y, reach);
                    to = (to.0 + dx, to.1 + dy);
                    self.guides = guides;
                }
                // Pictures keep their shape, and everything else does so with Shift.
                let new = handles::resized(frame, *handle, to, is_whole != modifiers.shift);
                document.drag(|deck, slide| deck.resize(slide, *id, new));
            }
            Some(Drag::Turn { id, frame }) => {
                let new = handles::turned(frame, to, !modifiers.alt);
                document.drag(|deck, slide| deck.set_frame(slide, *id, new));
            }
            Some(Drag::End { id, frame, is_end, marks }) => {
                let (start, end) = handles::line_ends(frame);
                let other = if *is_end { start } else { end };
                let mut to = to;
                if modifiers.shift {
                    to = handles::straightened(other, to);
                } else {
                    // The other end is one more thing to be level with.
                    let mut marks = marks.clone();
                    marks.add(other);
                    let ((dx, dy), guides) = marks.snap(&[to.0], &[to.1], reach);
                    to = (to.0 + dx, to.1 + dy);
                    self.guides = guides;
                }
                let (start, end) = if *is_end { (start, to) } else { (to, end) };
                document.drag(|deck, slide| {
                    deck.set_frame(slide, *id, handles::line_between(start, end));
                });
            }
            Some(Drag::Knob { id, frame, preset, adjust, knob }) => {
                let Some(back) = frame.transform().invert() else { return };
                let inside = map(back, to);
                let values =
                    shapes::drag_knob(preset, adjust, (frame.w, frame.h), *knob, inside);
                document.drag(|deck, slide| deck.set_adjust(slide, *id, &values));
            }
            Some(Drag::Column { id, column, left }) => {
                let width = (to.0 - *left).max(8.0);
                document.drag(|deck, slide| deck.set_column_width(slide, *id, *column, width));
            }
        }
    }

    // ---- Keys ----

    fn keys(&mut self, ui: &egui::Ui, document: &mut Document, actions: &mut Vec<Action>) {
        let (events, now) = ui.input(|i| (i.events.clone(), i.time));
        for event in events {
            if let Event::Key { key: Key::Escape, pressed: true, .. } = event
                && self.drag.take().is_some()
            {
                self.guides.clear();
                document.cancel_change();
                continue;
            }
            if let Event::Key { key: Key::Escape, pressed: true, .. } = event
                && self.brush.take().is_some()
            {
                continue;
            }
            // Typing begins as soon as somebody types, without a double click.
            let is_text = match &event {
                Event::Text(text) => !text.trim().is_empty(),
                Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text)) => !text.is_empty(),
                _ => false,
            };
            if is_text && document.typing().is_none()
                && let Some(shape) = document.single().filter(|s| s.takes_text())
            {
                document.start_typing(Target { shape: shape.id, cell: None }, None);
            }
            let is_change = if document.typing().is_some() {
                type_event(document, &event, actions)
            } else {
                shape_event(document, &event, actions)
            };
            if is_change {
                self.last_key = now;
            }
        }
    }

    /// Tells the system where letters appear, so that the window of an input method opens there.
    fn tell_input_method(&self, ui: &egui::Ui, document: &Document, view: View) {
        let cursor = match document.typing() {
            Some(typing) => {
                let Some(laid) = document.laid(typing.target) else { return };
                let Some(corners) = laid.layout.cursor(typing.cursor) else { return };
                Rect::from_points(&corners.map(|c| on_screen(view, laid.at, c)))
            }
            None => {
                let Some(shape) = document.single().filter(|s| s.takes_text()) else { return };
                let Some(place) = document.scene().place(shape.id) else { return };
                Rect::from_center_size(view.to_screen(place.center()), vec2(1.0, 20.0))
            }
        };
        ui.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: cursor.expand(4.0),
                cursor_rect: cursor,
                should_interrupt_composition: false,
            });
        });
    }

    // ---- Painting ----

    fn paint(
        &mut self,
        ui: &egui::Ui,
        document: &Document,
        pictures: &mut Pictures,
        t: &'static Text,
        view: View,
    ) {
        let area = ui.max_rect();
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0, theme::TABLE);
        if !document.has_slide() {
            let font = theme::regular(17.0);
            painter.text(area.center(), Align2::CENTER_CENTER, t.no_slides, font, theme::INK_SOFT);
            return;
        }
        let width = (view.rect.width() * ui.pixels_per_point()).round().min(4096.0) as u32;
        let typing = document.typing().filter(|t| t.target.cell.is_none()).map(|t| t.target.shape);
        let prompts = Some((t.prompts, typing));
        match pictures.get(Place::Stage, &document.deck, document.slide(), width, prompts) {
            Some(picture) => {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(picture, view.rect, all, Color32::WHITE);
                pictures.play(&painter, Place::Stage, &document.deck, document.slide(), view.rect);
            }
            None => {
                painter.rect_filled(view.rect, 0, Color32::WHITE);
            }
        }
        painter.rect_stroke(view.rect, 0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);

        for guide in &self.guides {
            let stroke = Stroke::new(1.0, theme::PENCIL);
            if guide.is_upright {
                let x = view.to_screen((guide.at, 0.0)).x;
                painter.vline(x, view.rect.expand(OVERHANG).y_range(), stroke);
            } else {
                let y = view.to_screen((0.0, guide.at)).y;
                painter.hline(view.rect.expand(OVERHANG).x_range(), y, stroke);
            }
        }
        self.paint_selection(&painter, document, view);
        paint_typing(ui, &painter, document, view, self.last_key.max(self.typing_since));
        if let Some(Drag::Choose { from, to }) = &self.drag {
            let rect = Rect::from_two_pos(view.to_screen(*from), view.to_screen(*to));
            painter.rect_filled(rect, 0, theme::PENCIL.gamma_multiply(0.08));
            painter.rect_stroke(rect, 0, Stroke::new(1.0, theme::PENCIL), StrokeKind::Inside);
        }
    }

    fn paint_selection(&self, painter: &egui::Painter, document: &Document, view: View) {
        let stroke = Stroke::new(1.5, theme::PENCIL);
        let is_single = document.selected().len() == 1;
        // Things in a group show where the group is, too.
        if let Some(shape) = document.single() {
            let path = document.scene().path(shape.id);
            for group in &path[..path.len() - 1] {
                if let Some(frame) = document.scene().place(group.id) {
                    paint_frame(painter, view, &frame, Stroke::new(1.0, theme::PENCIL), true);
                }
            }
        }
        for (id, frame) in document.places() {
            let Some(shape) = document.scene().shape(id) else { continue };
            if shape.is_line() {
                if !is_single {
                    let (start, end) = handles::line_ends(&frame);
                    painter.line_segment([view.to_screen(start), view.to_screen(end)], stroke);
                }
            } else {
                paint_frame(painter, view, &frame, stroke, document.typing().is_some());
            }
        }
        // While something is being dragged, handles only get in the way.
        if self.drag.is_some() {
            return;
        }
        let Some((shape, frame)) = single_place(document) else { return };
        // The one under the mouse is filled, to say that it can be pulled.
        let fill = |hit: Hit, usual: Color32| if self.hot == hit { theme::PENCIL } else { usual };
        let dot = |at: Pos2, radius: f32, hit: Hit| {
            painter.circle(at, radius, fill(hit, Color32::WHITE), Stroke::new(1.5, theme::PENCIL));
        };
        if shape.is_line() {
            let (start, end) = handles::line_ends(&frame);
            dot(view.to_screen(start), 5.5, Hit::End(false));
            dot(view.to_screen(end), 5.5, Hit::End(true));
        } else {
            if can_turn(shape) {
                let top = view.to_screen(handles::handle_place(&frame, (0, -1)));
                let at = turn_place(view, &frame);
                painter.line_segment([top, at], Stroke::new(1.0, theme::PENCIL));
                dot(at, 6.0, Hit::Turn);
            }
            for handle in shown_handles(&frame, view) {
                let at = view.to_screen(handles::handle_place(&frame, handle));
                let square = Rect::from_center_size(at, Vec2::splat(9.0));
                let fill = fill(Hit::Handle(handle), Color32::WHITE);
                painter.rect(square, 2, fill, Stroke::new(1.5, theme::PENCIL), StrokeKind::Middle);
            }
        }
        for (index, at) in knob_places(shape, &frame, view).into_iter().enumerate() {
            let corner = |x, y| at + vec2(x, y) * 6.0;
            let points = vec![corner(0.0, -1.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(-1.0, 0.0)];
            let fill = fill(Hit::Knob(index), Color32::from_rgb(0xFF, 0xD2, 0x4D));
            painter.add(egui::Shape::convex_polygon(points, fill, Stroke::new(1.0, theme::INK)));
        }
    }
}

// ---- What is where ----

fn map(transform: Transform, (x, y): Point) -> Point {
    let mut point = tiny_skia::Point::from_xy(x as f32, y as f32);
    transform.map_point(&mut point);
    (point.x as f64, point.y as f64)
}

fn on_screen(view: View, at: Transform, (x, y): (f32, f32)) -> Pos2 {
    view.to_screen(map(at, (x as f64, y as f64)))
}

fn single_place(document: &Document) -> Option<(&Shape, Frame)> {
    let shape = document.single()?;
    Some((shape, document.scene().place(shape.id)?))
}

fn bounds(frames: impl Iterator<Item = Frame>) -> [f64; 4] {
    frames.map(|f| f.bounds()).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |a, b| {
        [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
    })
}

/// What the selected things can be lined up with.
fn marks(document: &Document) -> Marks {
    let is_moving = |shape: &Shape| {
        document.selected().iter().any(|id| {
            document.scene().path(*id).first().is_some_and(|outer| outer.id == shape.id)
        })
    };
    let shapes = document.scene().shapes.iter();
    let others = shapes.filter(|s| !s.is_fixed && !is_moving(s)).map(|s| s.frame);
    Marks::new(document.deck.size, others)
}

/// Tables and charts stay upright.
fn can_turn(shape: &Shape) -> bool {
    matches!(shape.body, Body::Shape | Body::Picture(..) | Body::Group(_))
}

fn turn_place(view: View, frame: &Frame) -> Pos2 {
    let (sin, cos) = (frame.turn as f32).to_radians().sin_cos();
    view.to_screen(handles::handle_place(frame, (0, -1))) + vec2(sin, -cos) * TURN_REACH
}

/// Small things have no handles in the middle of their sides, as those would cover them.
fn shown_handles(frame: &Frame, view: View) -> impl Iterator<Item = (i8, i8)> {
    let (w, h) = (frame.w as f32 * view.scale, frame.h as f32 * view.scale);
    HANDLES.into_iter().filter(move |(x, y)| match (x, y) {
        (0, _) => w > 28.0,
        (_, 0) => h > 28.0,
        _ => true,
    })
}

fn knob_places(shape: &Shape, frame: &Frame, view: View) -> Vec<Pos2> {
    if shape.preset.is_none() || !matches!(shape.body, Body::Shape | Body::Line) {
        return Vec::new();
    }
    let at = frame.transform();
    shape.geometry.knobs.iter().map(|k| view.to_screen(map(at, (k.x, k.y)))).collect()
}

/// Whether a point is inside of a frame, after this has grown on all sides.
fn is_in(frame: &Frame, edge: f64, point: Point) -> bool {
    let (w, h) = (frame.w + 2.0 * edge, frame.h + 2.0 * edge);
    Frame { x: frame.x - edge, y: frame.y - edge, w, h, ..*frame }.contains(point.0, point.1)
}

/// Empty places on the slide always show a frame.
fn is_empty_place(shape: &Shape) -> bool {
    shape.is_empty_placeholder() || shape.is_empty_text_box()
}

fn hit(document: &Document, view: View, at: Pos2) -> Hit {
    let point = view.to_slide(at);
    let edge = view.reach() * 0.5;
    if let Some((shape, frame)) = single_place(document) {
        let is_near = |place: Pos2| place.distance(at) <= REACH + 2.0;
        if let Some(knob) = knob_places(shape, &frame, view).into_iter().position(is_near) {
            return Hit::Knob(knob);
        }
        if shape.is_line() {
            let (start, end) = handles::line_ends(&frame);
            if is_near(view.to_screen(end)) {
                return Hit::End(true);
            }
            if is_near(view.to_screen(start)) {
                return Hit::End(false);
            }
        } else {
            if can_turn(shape) && is_near(turn_place(view, &frame)) {
                return Hit::Turn;
            }
            // Several can be within reach, so take the closest one.
            let place = |handle: &(i8, i8)| view.to_screen(handles::handle_place(&frame, *handle));
            let far = |handle: &(i8, i8)| place(handle).distance(at);
            let closest = shown_handles(&frame, view).min_by(|a, b| far(a).total_cmp(&far(b)));
            if let Some(handle) = closest.filter(|handle| is_near(place(handle))) {
                return Hit::Handle(handle);
            }
            if let Body::Table(table) = &shape.body
                && frame.contains(point.0, point.1)
            {
                let columns = TableGrid::new(table, frame.w).columns;
                let is_edge = |x: &f32| (*x as f64 + frame.x - point.0).abs() < view.reach() * 0.6;
                if let Some(column) = columns[1..].iter().position(is_edge) {
                    return Hit::Column(column);
                }
            }
        }
        // The frame moves the thing, also where something else lies on top of it.
        if !shape.is_line() && is_in(&frame, edge, point) && !is_in(&frame, -edge, point) {
            return Hit::Frame(shape.id);
        }
        if let Some(typing) = document.typing() {
            let is_text = match typing.target.cell {
                Some(cell) => cell_at(shape, &frame, point) == Some(cell),
                None => is_in(&frame, -edge, point),
            };
            if is_text {
                return Hit::Text;
            }
        }
    }
    let Some(id) = shape_at(document, point, view.reach()) else { return Hit::Nothing };
    let place = document.scene().shapes.iter().find(|shape| shape.id == id && is_empty_place(shape));
    if place.is_some_and(|shape| !is_in(&shape.frame, -edge, point)) { Hit::Frame(id) } else { Hit::Shape(id) }
}

/// The text at a point, also in things that belong to a group.
fn text_at(document: &Document, point: Point, reach: f64) -> Option<Target> {
    let scene = document.scene();
    let mut id = shape_at(document, point, reach)?;
    while let Body::Group(shapes) = &scene.shape(id)?.body {
        id = find(shapes, scene.place(id)?.transform(), point, reach)?.id;
    }
    let cell = cell_at(scene.shape(id)?, &scene.place(id)?, point);
    let target = Target { shape: id, cell };
    document.words(target).filter(|words| !words.is_empty()).map(|_| target)
}

/// The thing at a point. Things in a group count as one, unless one of them is selected.
fn shape_at(document: &Document, point: Point, reach: f64) -> Option<u32> {
    let scene = document.scene();
    if let Some(shape) = document.single() {
        let path = scene.path(shape.id);
        if let Some(group) = path.len().checked_sub(2).map(|i| path[i])
            && let Some(at) = scene.place(group.id).map(|f| f.transform())
            && let Some(child) = find(group.children(), at, point, reach)
        {
            return Some(child.id);
        }
    }
    let top = find(&scene.shapes, Transform::identity(), point, reach)?;
    let is_shown = document.selected().contains(&top.id) || is_empty_place(top);
    let video = if is_shown { None } else { video_at(document, point, reach) };
    Some(video.unwrap_or(top.id))
}

/// The video that can be seen at a point. Text boxes can be much wider than their text, and where
/// they have no letters, a click is for the video behind them.
fn video_at(document: &Document, point: Point, reach: f64) -> Option<u32> {
    let scene = document.scene();
    let (id, _) = scene.media_at(point.0, point.1)?;
    let outer = scene.path(id).first()?.id;
    let is_clear = |shape: &Shape| {
        let is_only_text = matches!(shape.body, Body::Shape) && shape.fill == Fill::None && shape.line.is_none();
        !is_at(shape, Transform::identity(), point, reach, true)
            || is_only_text && !is_empty_place(shape) && !document.has_letters_at(shape.id, point, reach)
    };
    let mut above = scene.shapes.iter().rev().take_while(|shape| shape.id != outer);
    above.all(|shape| shape.is_fixed || is_clear(shape)).then_some(outer)
}

fn find(shapes: &[Shape], at: Transform, point: Point, reach: f64) -> Option<&Shape> {
    let usable = || shapes.iter().rev().filter(|s| !s.is_fixed && s.id != 0);
    // Things in a group show no frame when they are empty.
    let is_on_frame = |shape: &Shape| at.is_identity() && is_empty_place(shape) && is_in(&shape.frame, reach, point);
    // First what can be seen, and then shapes without a fill, so that these do not hide what is
    // behind. Places for text always count as something that can be seen.
    usable()
        .find(|shape| is_at(shape, at, point, reach, true) || is_on_frame(shape))
        .or_else(|| usable().find(|shape| is_at(shape, at, point, reach, false)))
}

fn is_at(shape: &Shape, at: Transform, point: Point, reach: f64, is_solid: bool) -> bool {
    let at = at.pre_concat(shape.frame.transform());
    if let Body::Group(shapes) = &shape.body {
        return shapes.iter().any(|shape| is_at(shape, at, point, reach, is_solid));
    }
    // Something flat has no inside, so its transform still works, but only for its line.
    let Some(back) = at.invert() else { return false };
    let (x, y) = map(back, point);
    let is_inside = (0.0..=shape.frame.w).contains(&x) && (0.0..=shape.frame.h).contains(&y);
    let is_on_line = || {
        let width = shape.line.as_ref().map_or(0.0, |line| line.width / 2.0);
        handles::distance(&shape.geometry, (x, y)) <= reach + width
    };
    match &shape.body {
        Body::Line => is_on_line(),
        Body::Shape if is_solid => {
            let has_words = shape.words.as_ref().is_some_and(|w| !w.is_empty());
            let is_for_text = has_words || shape.is_text_box || shape.placeholder.is_some();
            is_inside && (shape.fill != Fill::None || is_for_text) || shape.line.is_some() && is_on_line()
        }
        _ => is_inside,
    }
}

fn cell_at(shape: &Shape, frame: &Frame, point: Point) -> Option<(usize, usize)> {
    let Body::Table(table) = &shape.body else { return None };
    let grid = TableGrid::new(table, frame.w);
    let (x, y) = ((point.0 - frame.x) as f32, (point.1 - frame.y) as f32);
    for (row, cells) in table.rows.iter().enumerate() {
        for (column, cell) in cells.cells.iter().enumerate().filter(|(_, c)| !c.is_covered) {
            let area = grid.area(column, row, cell.span);
            if (area.x..=area.x + area.w).contains(&x) && (area.y..=area.y + area.h).contains(&y) {
                return Some((row, column));
            }
        }
    }
    None
}

/// A bent arrow with two tips around the dot for turning.
fn paint_turn_pointer(painter: &egui::Painter, at: Pos2, turn: f32) {
    const RADIUS: f32 = 13.5;
    const BEND: f32 = 0.8;
    let place = |angle: f32| at + Vec2::angled(turn + angle - std::f32::consts::FRAC_PI_2) * RADIUS;
    let shaft: Vec<Pos2> = (-10..=10).map(|step| place(step as f32 / 10.0 * BEND)).collect();
    let tips = [-1.0, 1.0].map(|side| {
        let (from, to) = (place(side * BEND), place(side * (BEND + 0.42)));
        let across = (to - from).normalized().rot90() * 3.6;
        vec![to, from + across, from - across]
    });
    // White around it keeps it visible on every color.
    for (color, edge) in [(Color32::WHITE, 1.2), (theme::INK, 0.0)] {
        painter.add(egui::Shape::line(shaft.clone(), Stroke::new(2.0 + 2.0 * edge, color)));
        for tip in &tips {
            painter.add(egui::Shape::convex_polygon(tip.clone(), color, Stroke::new(2.0 * edge, color)));
        }
    }
}

fn cursor(document: &Document, hit: Hit) -> CursorIcon {
    match hit {
        Hit::Nothing => CursorIcon::Default,
        Hit::Shape(_) | Hit::Frame(_) => CursorIcon::Move,
        Hit::Text => CursorIcon::Text,
        // This one is painted.
        Hit::Turn => CursorIcon::None,
        Hit::End(_) | Hit::Knob(_) => CursorIcon::Crosshair,
        Hit::Column(_) => CursorIcon::ResizeHorizontal,
        Hit::Handle((x, y)) => {
            let turn = single_place(document).map_or(0.0, |(_, frame)| frame.turn);
            let angle = (y as f64).atan2(x as f64).to_degrees() + turn;
            match (angle.rem_euclid(180.0) / 45.0).round() as i32 % 4 {
                0 => CursorIcon::ResizeHorizontal,
                1 => CursorIcon::ResizeNwSe,
                2 => CursorIcon::ResizeVertical,
                _ => CursorIcon::ResizeNeSw,
            }
        }
    }
}

// ---- What happens ----

fn click(document: &mut Document, hit: Hit, point: Point, modifiers: Modifiers, actions: &mut Vec<Action>) {
    let id = match hit {
        Hit::Shape(id) | Hit::Frame(id) => id,
        Hit::Nothing if !modifiers.shift => return document.select(None),
        _ => return,
    };
    if modifiers.shift || modifiers.command {
        return document.toggle(id);
    }
    // The frame stands for the whole thing, so a click there never leads into its text.
    if matches!(hit, Hit::Frame(_)) {
        return document.select(Some(id));
    }
    let Some(shape) = document.scene().shape(id) else { return };
    let was_selected = document.selected() == [id];
    if shape.is_empty_placeholder() {
        if matches!(shape.placeholder.as_deref(), Some("pic" | "media")) {
            document.select(Some(id));
            actions.push(Action::PickPicture(id));
        } else {
            document.start_typing(Target { shape: id, cell: None }, Some(point));
        }
        return;
    }
    if !was_selected {
        return document.select(Some(id));
    }
    // A click on something that is selected already goes one step further into it.
    match &shape.body {
        Body::Group(shapes) => {
            let at = document.scene().place(id).map(|f| f.transform()).unwrap_or_default();
            if let Some(child) = find(shapes, at, point, 3.0).map(|s| s.id) {
                document.select(Some(child));
            }
        }
        Body::Table(_) => {
            let cell = document.scene().place(id).and_then(|frame| cell_at(shape, &frame, point));
            if cell.is_some() {
                document.start_typing(Target { shape: id, cell }, Some(point));
            }
        }
        _ if shape.takes_text() => document.start_typing(Target { shape: id, cell: None }, Some(point)),
        _ => {}
    }
}

/// Begins to drag one of the handles.
fn start_pull(document: &Document, hit: Hit) -> Option<Drag> {
    let (shape, frame) = single_place(document)?;
    let id = shape.id;
    Some(match hit {
        Hit::Handle(handle) => Drag::Size { id, frame, handle, marks: marks(document) },
        Hit::Turn => Drag::Turn { id, frame },
        Hit::End(is_end) => Drag::End { id, frame, is_end, marks: marks(document) },
        Hit::Knob(knob) => {
            let (preset, adjust) = (shape.preset.clone()?, shape.adjust.clone());
            Drag::Knob { id, frame, preset, adjust, knob }
        }
        Hit::Column(column) => {
            let Body::Table(table) = &shape.body else { return None };
            let left = frame.x + TableGrid::new(table, frame.w).columns[column] as f64;
            Drag::Column { id, column, left }
        }
        Hit::Nothing | Hit::Shape(_) | Hit::Frame(_) | Hit::Text => return None,
    })
}

/// A key while the cursor is in a text. Returns whether it may have changed something.
fn type_event(document: &mut Document, event: &Event, actions: &mut Vec<Action>) -> bool {
    let is_composing = document.typing().is_some_and(|t| t.composing.is_some());
    match event {
        Event::Ime(ImeEvent::Preedit { text, .. }) if text != "\n" && text != "\r" => {
            document.compose(text);
            true
        }
        Event::Ime(ImeEvent::Commit(text)) if text != "\n" && text != "\r" => {
            document.commit(text);
            true
        }
        // While an input method is at work, all other keys belong to it.
        _ if is_composing => false,
        Event::Text(text) if text != "\n" && text != "\r" => {
            document.insert(text);
            true
        }
        Event::Key { key, pressed: true, modifiers, .. } => {
            let by_word = modifiers.ctrl || modifiers.alt;
            let step = match key {
                Key::ArrowLeft if by_word => Step::WordLeft,
                Key::ArrowRight if by_word => Step::WordRight,
                Key::ArrowLeft => Step::Left,
                Key::ArrowRight => Step::Right,
                Key::ArrowUp => Step::Up,
                Key::ArrowDown => Step::Down,
                Key::Home if !modifiers.command => Step::LineStart,
                Key::End if !modifiers.command => Step::LineEnd,
                Key::Home | Key::End => {
                    document.go_to_end(*key == Key::Home, modifiers.shift);
                    return false;
                }
                _ => return type_key(document, *key, *modifiers, actions),
            };
            document.step(step, modifiers.shift);
            false
        }
        _ => false,
    }
}

fn type_key(document: &mut Document, key: Key, modifiers: Modifiers, actions: &mut Vec<Action>) -> bool {
    match key {
        Key::Backspace => document.erase(if modifiers.command { Step::WordLeft } else { Step::Left }),
        Key::Delete => document.erase(if modifiers.command { Step::WordRight } else { Step::Right }),
        Key::Enter => document.insert(if modifiers.shift { "\u{b}" } else { "\n" }),
        Key::Tab if document.cell().is_some() => document.next_cell(modifiers.shift),
        Key::Tab => {
            let Some((from, to)) = document.typing().map(|t| t.range()) else { return false };
            if modifiers.shift {
                document.change_paragraphs(ParagraphChange::Level(-1));
            } else if from.at == 0 || from.paragraph != to.paragraph {
                document.change_paragraphs(ParagraphChange::Level(1));
            } else {
                document.insert("\t");
            }
        }
        Key::A if modifiers.command => {
            document.select_all();
            return false;
        }
        Key::Escape => {
            document.stop_typing();
            return false;
        }
        Key::PageUp | Key::PageDown => {
            actions.push(Action::Go(if key == Key::PageUp { -1 } else { 1 }));
            return false;
        }
        _ => return false,
    }
    true
}

/// A key while things are selected, or nothing at all.
fn shape_event(document: &mut Document, event: &Event, actions: &mut Vec<Action>) -> bool {
    let Event::Key { key, pressed: true, modifiers, .. } = event else { return false };
    let has_selection = !document.selected().is_empty();
    let far = if modifiers.shift { 10.0 } else { 1.0 };
    let (dx, dy) = match key {
        Key::ArrowLeft => (-far, 0.0),
        Key::ArrowRight => (far, 0.0),
        Key::ArrowUp => (0.0, -far),
        Key::ArrowDown => (0.0, far),
        _ => (0.0, 0.0),
    };
    if (dx, dy) != (0.0, 0.0) {
        if has_selection {
            document.nudge(dx, dy);
        } else {
            actions.push(Action::Go(if dx + dy < 0.0 { -1 } else { 1 }));
        }
        return has_selection;
    }
    match key {
        Key::Delete | Key::Backspace if has_selection => document.delete(),
        Key::Escape => document.select(None),
        Key::A if modifiers.command => document.select_all(),
        Key::Enter | Key::F2 => {
            if let Some(shape) = document.single() {
                let is_table = matches!(shape.body, Body::Table(_));
                let target = Target { shape: shape.id, cell: is_table.then_some((0, 0)) };
                document.start_typing(target, None);
            }
        }
        Key::Tab if has_selection => {
            let shapes = document.scene().shapes.iter().filter(|s| !s.is_fixed && s.id != 0);
            let ids: Vec<u32> = shapes.map(|s| s.id).collect();
            let here = ids.iter().position(|id| document.selected().contains(id)).unwrap_or(0);
            let step = if modifiers.shift { ids.len().max(1) - 1 } else { 1 };
            if let Some(next) = ids.get((here + step) % ids.len().max(1)) {
                document.select(Some(*next));
            }
        }
        Key::PageUp => actions.push(Action::Go(-1)),
        Key::PageDown => actions.push(Action::Go(1)),
        Key::Home => actions.push(Action::Go(i32::MIN / 2)),
        Key::End => actions.push(Action::Go(i32::MAX / 2)),
        _ => {}
    }
    false
}

fn context_menu(response: &egui::Response, document: &mut Document, t: &Text, actions: &mut Vec<Action>) {
    response.context_menu(|ui| {
        ui.set_min_width(190.0);
        let has_selection = !document.selected().is_empty();
        let item = |ui: &mut egui::Ui, on: bool, symbol: &str, name: &str, keys: &str| {
            let text = format!("{symbol}   {name}");
            let button = egui::Button::new(text).shortcut_text(keys).frame(false);
            ui.add_enabled(on, button).clicked()
        };
        if item(ui, has_selection, icon::SCISSORS, t.cut, "Ctrl+X") {
            actions.push(Action::Cut);
        }
        if item(ui, has_selection, icon::COPY, t.copy, "Ctrl+C") {
            actions.push(Action::Copy);
        }
        if item(ui, true, icon::CLIPBOARD, t.paste, "Ctrl+V") {
            actions.push(Action::Paste);
        }
        if document.typing().is_some() {
            if item(ui, true, icon::SELECTION_ALL, t.select_all, "Ctrl+A") {
                document.select_all();
            }
            return;
        }
        if item(ui, has_selection, icon::COPY_SIMPLE, t.duplicate, "Ctrl+D") {
            document.duplicate();
        }
        if item(ui, has_selection, icon::TRASH, t.delete, "Delete") {
            document.delete();
        }
        ui.separator();
        for (order, symbol, name) in orders(t) {
            if item(ui, has_selection, symbol, name, "") {
                document.set_order(order);
            }
        }
        ui.separator();
        if item(ui, document.selected().len() > 1, icon::BOUNDING_BOX, t.group, "Ctrl+G") {
            document.group();
        }
        let is_group = document.single().is_some_and(|s| matches!(s.body, Body::Group(_)));
        if item(ui, is_group, icon::SELECTION_SLASH, t.ungroup, "Ctrl+Shift+G") {
            document.ungroup();
        }
    });
}

pub fn orders(t: &Text) -> [(Order, &'static str, &'static str); 4] {
    [
        (Order::Front, icon::ARROW_LINE_UP, t.to_front),
        (Order::Forward, icon::ARROW_UP, t.forward),
        (Order::Backward, icon::ARROW_DOWN, t.backward),
        (Order::Back, icon::ARROW_LINE_DOWN, t.to_back),
    ]
}

// ---- Painting ----

fn paint_frame(painter: &egui::Painter, view: View, frame: &Frame, stroke: Stroke, is_dashed: bool) {
    let corners = frame.corners().map(|corner| view.to_screen(corner));
    if is_dashed {
        let around = [corners[0], corners[1], corners[2], corners[3], corners[0]];
        painter.extend(egui::Shape::dashed_line(&around, stroke, 5.0, 4.0));
    } else {
        painter.add(egui::Shape::closed_line(corners.to_vec(), stroke));
    }
}

fn paint_typing(ui: &egui::Ui, painter: &egui::Painter, document: &Document, view: View, since: f64) {
    let Some(typing) = document.typing() else { return };
    let Some(laid) = document.laid(typing.target) else { return };
    let (from, to) = typing.range();
    if from != to {
        for area in laid.layout.selection(from, to) {
            let corners = area.map(|corner| on_screen(view, laid.at, corner));
            let fill = theme::PENCIL.gamma_multiply(0.22);
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), fill, Stroke::NONE));
        }
    }
    if let Some((from, to)) = typing.composing {
        for area in laid.layout.selection(from, to) {
            let below = [area[3], area[2]].map(|corner| on_screen(view, laid.at, corner));
            painter.line_segment(below, Stroke::new(1.5, theme::PENCIL));
        }
    }
    // Steady while typing, and blinking after that.
    let blink = ui.input(|i| i.time) - since;
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    if (blink * 2.0) as i64 % 2 == 0
        && let Some(cursor) = laid.layout.cursor(typing.cursor)
    {
        let [top, _, _, bottom] = cursor.map(|corner| on_screen(view, laid.at, corner));
        // White around it keeps it visible on every color.
        painter.line_segment([top, bottom], Stroke::new(3.5, Color32::from_white_alpha(180)));
        painter.line_segment([top, bottom], Stroke::new(1.75, theme::PENCIL_HOVER));
    }
}
