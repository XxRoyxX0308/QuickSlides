//! The list of slides at the left: small pictures in white mounts, to choose from and to put in
//! another order.

use crate::document::Document;
use crate::lang::Text;
use crate::pictures::{Pictures, Place};
use crate::theme;
use eframe::egui::{
    self, Align2, Button, Color32, Rect, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2,
};
use egui_phosphor::regular as icon;

pub const WIDTH: f32 = 204.0;
/// The white around a picture, and the wider part below it with the number.
const EDGE: f32 = 6.0;
const FOOT: f32 = 21.0;
const GAP: f32 = 10.0;

/// What a click asks the window to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Go(usize),
    /// Add a slide, with this layout or the most likely one.
    Add(Option<String>),
    Duplicate,
    Delete,
    SetHidden(bool),
    Move { from: usize, to: usize },
}

#[derive(Default)]
pub struct Strip {
    /// The slide that is being dragged, and the gap it is over.
    drag: Option<(usize, usize)>,
    /// The slide that was shown last, to scroll to it only once.
    shown: Option<u32>,
}

impl Strip {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        document: &Document,
        pictures: &mut Pictures,
        t: &'static Text,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        add_buttons(ui, document, t, &mut actions);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.slides(ui, document, pictures, t, &mut actions);
        });
        actions
    }

    fn slides(
        &mut self,
        ui: &mut egui::Ui,
        document: &Document,
        pictures: &mut Pictures,
        t: &'static Text,
        actions: &mut Vec<Action>,
    ) {
        let deck = &document.deck;
        ui.spacing_mut().item_spacing.y = GAP;
        // Room for the scroll bar.
        let width = ui.available_width() - 12.0;
        let picture = vec2(width - 2.0 * EDGE, 0.0);
        let picture = vec2(picture.x, picture.x * (deck.size.1 / deck.size.0) as f32);
        let mount = vec2(width, picture.y + EDGE + FOOT);
        let mut mounts = Vec::new();
        ui.add_space(2.0);
        for index in 0..deck.len() {
            let (_, rect) = ui.allocate_space(mount);
            mounts.push(rect);
            let id = ui.scope_id().with(("slide", deck.id(index)));
            let is_shown = index == document.slide();
            if is_shown && self.shown != Some(deck.id(index)) {
                self.shown = Some(deck.id(index));
                ui.scroll_to_rect(rect.expand(GAP), None);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let response = ui.interact(rect, id, Sense::click_and_drag());
            response.widget_info(|| {
                let name = format!("{} {}", t.slide, index + 1);
                egui::WidgetInfo::selected(egui::Role::Button, true, is_shown, name)
            });
            if response.clicked() || response.secondary_clicked() || response.drag_started() {
                actions.push(Action::Go(index));
            }
            if response.drag_started() {
                self.drag = Some((index, index));
            }

            let painter = ui.painter();
            theme::paint_mount(painter, rect, 5);
            let area = Rect::from_min_size(rect.min + vec2(EDGE, EDGE), picture);
            let pixels = (picture.x * ui.pixels_per_point()).round() as u32;
            let is_hidden = deck.is_hidden(index);
            let place = Place::Strip(deck.id(index));
            if let Some(texture) = pictures.get(place, deck, index, pixels, None) {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let tint = Color32::WHITE.gamma_multiply(if is_hidden { 0.35 } else { 1.0 });
                painter.image(texture, area, all, tint);
            }
            painter.rect_stroke(area, 0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
            let foot = pos2(rect.left() + EDGE + 2.0, rect.bottom() - FOOT / 2.0);
            let (font, ink) = match is_shown {
                true => (theme::bold(13.0), theme::PENCIL_HOVER),
                false => (theme::regular(12.5), theme::INK_SOFT),
            };
            painter.text(foot, Align2::LEFT_CENTER, index + 1, font, ink);
            if is_hidden {
                let corner = pos2(rect.right() - EDGE - 2.0, foot.y);
                let font = theme::regular(15.0);
                painter.text(corner, Align2::RIGHT_CENTER, icon::EYE_SLASH, font, theme::INK_SOFT);
            }
            if is_shown {
                let stroke = Stroke::new(2.5, theme::PENCIL);
                painter.rect_stroke(rect, 5, stroke, StrokeKind::Outside);
            } else if response.hovered() {
                let stroke = Stroke::new(1.0, theme::INK_SOFT);
                painter.rect_stroke(rect, 5, stroke, StrokeKind::Outside);
            }
            let response = if is_hidden { response.on_hover_text(t.is_hidden) } else { response };
            response.context_menu(|ui| menu(ui, is_hidden, t, actions));
        }
        ui.add_space(GAP);
        self.dragging(ui, &mounts, actions);
    }

    fn dragging(&mut self, ui: &egui::Ui, mounts: &[Rect], actions: &mut Vec<Action>) {
        let Some((from, gap)) = &mut self.drag else { return };
        if let Some(at) = ui.input(|i| i.pointer.interact_pos()) {
            *gap = mounts.iter().filter(|rect| rect.center().y < at.y).count();
            // Near the edges, the list scrolls along.
            let view = ui.clip_rect();
            let speed = if at.y < view.top() + 30.0 {
                6.0
            } else if at.y > view.bottom() - 30.0 {
                -6.0
            } else {
                0.0
            };
            if speed != 0.0 {
                ui.scroll_with_delta(vec2(0.0, speed));
                ui.ctx().request_repaint();
            }
        }
        // Taking the slide out moves everything behind it.
        let to = if *gap > *from { *gap - 1 } else { *gap };
        if to != *from {
            let y = match mounts.get(*gap) {
                Some(rect) => rect.top() - GAP / 2.0,
                None => mounts.last().map_or(0.0, |rect| rect.bottom() + GAP / 2.0),
            };
            let x = mounts.first().map_or(0.0..=0.0, |rect| rect.left()..=rect.right());
            ui.painter().hline(x, y, Stroke::new(3.0, theme::PENCIL));
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            if to != *from {
                actions.push(Action::Move { from: *from, to });
            }
            self.drag = None;
        }
    }
}

fn add_buttons(ui: &mut egui::Ui, document: &Document, t: &'static Text, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let width = ui.available_width() - 12.0;
        let add = Button::new(format!("{}  {}", icon::PLUS, t.new_slide));
        let add = ui.add(add.min_size(vec2(width - 36.0, 32.0)));
        if add.on_hover_text("Ctrl+M").clicked() {
            actions.push(Action::Add(None));
        }
        let more = ui.add(Button::new(icon::CARET_DOWN).min_size(vec2(32.0, 32.0)));
        let more = theme::named(more, t.new_slide_as);
        egui::Popup::menu(&more).show(|ui| {
            layouts(ui, document, None, t, |part| actions.push(Action::Add(Some(part))));
        });
    });
}

/// A list of layouts to choose from.
pub fn layouts(
    ui: &mut egui::Ui,
    document: &Document,
    chosen: Option<&str>,
    t: &'static Text,
    mut choose: impl FnMut(String),
) {
    ui.set_min_width(200.0);
    let slide = document.has_slide().then(|| document.slide());
    ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        for (part, name) in document.deck.layouts(slide) {
            let is_chosen = chosen == Some(part.as_str());
            if ui.selectable_label(is_chosen, t.layout_name(&name)).clicked() {
                choose(part);
                ui.close();
            }
        }
    });
}

fn menu(ui: &mut egui::Ui, is_hidden: bool, t: &'static Text, actions: &mut Vec<Action>) {
    ui.set_min_width(190.0);
    let item = |ui: &mut egui::Ui, symbol: &str, name: &str| {
        ui.add(Button::new(format!("{symbol}   {name}")).frame(false)).clicked()
    };
    if item(ui, icon::PLUS, t.new_slide) {
        actions.push(Action::Add(None));
    }
    if item(ui, icon::COPY_SIMPLE, t.duplicate) {
        actions.push(Action::Duplicate);
    }
    let (symbol, name) =
        if is_hidden { (icon::EYE, t.show_slide) } else { (icon::EYE_SLASH, t.hide_slide) };
    if item(ui, symbol, name) {
        actions.push(Action::SetHidden(!is_hidden));
    }
    ui.separator();
    if item(ui, icon::TRASH, t.delete) {
        actions.push(Action::Delete);
    }
}
