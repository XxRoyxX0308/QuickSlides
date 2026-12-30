//! The panel at the right: everything about what is selected, or about the slide.

use crate::colors::Color;
use crate::document::Document;
use crate::edit::LineChange;
use crate::handles;
use crate::lang::Text;
use crate::scene::{Body, Frame, Shape};
use crate::stage::orders;
use crate::strip;
use crate::style::{Fill, Tip};
use crate::text;
use crate::theme::{self, named, toggle};
use crate::typing::{LetterChange, List, ParagraphChange};
use crate::words::{Align, Anchor, Bullet, Gap};
use eframe::egui::{
    self, Button, Color32, DragValue, PopupCloseBehavior, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, UiBuilder, vec2,
};
use egui_phosphor::regular as icon;
use std::ops::RangeInclusive;

pub const WIDTH: f32 = 292.0;
/// Points in a centimeter.
const CM: f64 = 72.0 / 2.54;
/// The sizes that the buttons next to the size go through.
const SIZES: [f64; 20] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 40.0, 44.0, 48.0,
    54.0, 60.0, 72.0, 96.0,
];
const LABEL: f32 = 92.0;

/// Something that only the window can do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    ReplacePicture(u32),
    /// Play the video or sound of a shape.
    Play(u32),
    /// Take the look of the text for the next one that is clicked, or give it up again.
    CopyLook,
}

#[derive(Default)]
pub struct Inspector {
    font_filter: String,
    /// The address that is being typed.
    address: String,
    /// Set to open the field for the address.
    pub opens_link: bool,
}

impl Inspector {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        document: &mut Document,
        t: &'static Text,
        has_look: bool,
    ) -> Option<Request> {
        let mut request = None;
        if !document.has_slide() {
            return None;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Room for the scroll bar.
            ui.set_max_width(WIDTH - 38.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            if document.selected().is_empty() {
                slide(ui, document, t);
                return;
            }
            let count = document.selected().len();
            if count > 1 {
                heading(ui, &t.several.replace("{count}", &count.to_string()));
            }
            request = note(ui, document, t);
            if document.has_text() && self.text(ui, document, t, has_look) {
                request = Some(Request::CopyLook);
            }
            table(ui, document, t);
            look(ui, document, t);
            request = picture(ui, document, t).or(request);
            place(ui, document, t);
        });
        self.opens_link = false;
        request
    }

    // ---- Text ----

    /// Returns whether the button for copying the look was clicked.
    fn text(&mut self, ui: &mut egui::Ui, document: &mut Document, t: &'static Text, has_look: bool) -> bool {
        let Some((paragraph, style, words)) = document.look() else { return false };
        let mut copies_look = false;
        heading(ui, t.text);
        let font = style.latin.clone().or(style.asian.clone()).unwrap_or_default();
        self.font(ui, document, &font, t);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let smaller = SIZES.iter().rev().find(|s| **s < style.size - 0.01).copied();
            let larger = SIZES.iter().find(|s| **s > style.size + 0.01).copied();
            let minus = ui.add(Button::new(icon::MINUS).min_size(vec2(30.0, 30.0)));
            if named(minus, t.smaller).clicked() {
                let size = smaller.unwrap_or((style.size - 1.0).max(1.0));
                document.change_letters(LetterChange::Size(size));
            }
            let mut size = style.size;
            let field = number(ui, t.size, 58.0, &mut size, 1.0..=1000.0, 1, |edit| edit.speed(0.3));
            if field.changed() {
                document.change_letters(LetterChange::Size(size));
            }
            let plus = ui.add(Button::new(icon::PLUS).min_size(vec2(30.0, 30.0)));
            if named(plus, t.larger).clicked() {
                let size = larger.unwrap_or(style.size + 12.0);
                document.change_letters(LetterChange::Size(size));
            }
            ui.add_space(8.0);
            let palette = document.scene().colors.clone();
            let button = ColorButton { icon: icon::TEXT_A_UNDERLINE, name: t.text_color, allows_none: false };
            if let Some(Some(color)) = button.show(ui, Some(style.color), &palette, t) {
                document.change_letters(LetterChange::Color(color));
            }
            let button = ColorButton { icon: icon::HIGHLIGHTER, name: t.highlight, allows_none: true };
            if let Some(color) = button.show(ui, style.highlight, &palette, t) {
                document.change_letters(LetterChange::Highlight(color));
            }
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let letters = [
                (icon::TEXT_B, t.bold, "Ctrl+B", style.bold, LetterChange::Bold(!style.bold)),
                (icon::TEXT_ITALIC, t.italic, "Ctrl+I", style.italic, LetterChange::Italic(!style.italic)),
                (
                    icon::TEXT_UNDERLINE,
                    t.underline,
                    "Ctrl+U",
                    style.underline,
                    LetterChange::Underline(!style.underline),
                ),
                (icon::TEXT_STRIKETHROUGH, t.strike, "", style.strike, LetterChange::Strike(!style.strike)),
            ];
            for (symbol, name, keys, is_on, change) in letters {
                let hint = if keys.is_empty() { name.to_owned() } else { format!("{name}  ({keys})") };
                if theme::named_with(toggle(ui, is_on, symbol), name, &hint).clicked() {
                    document.change_letters(change);
                }
            }
            ui.add_space(8.0);
            self.link(ui, document, style.link.as_deref(), t);
            let brush = toggle(ui, has_look, icon::PAINT_BRUSH);
            copies_look = theme::named_with(brush, t.copy_look, t.copy_look_hint).clicked();
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (symbol, name, align) in [
                (icon::TEXT_ALIGN_LEFT, t.align_left, Align::Left),
                (icon::TEXT_ALIGN_CENTER, t.align_center, Align::Center),
                (icon::TEXT_ALIGN_RIGHT, t.align_right, Align::Right),
                (icon::TEXT_ALIGN_JUSTIFY, t.align_both, Align::Justify),
            ] {
                if named(toggle(ui, paragraph.align == align, symbol), name).clicked() {
                    document.change_paragraphs(ParagraphChange::Align(align));
                }
            }
            ui.add_space(8.0);
            for (symbol, name, anchor) in [
                (icon::ALIGN_TOP, t.at_top, Anchor::Top),
                (icon::ALIGN_CENTER_VERTICAL, t.at_middle, Anchor::Middle),
                (icon::ALIGN_BOTTOM, t.at_bottom, Anchor::Bottom),
            ] {
                if named(toggle(ui, words.anchor == anchor, symbol), name).clicked() {
                    document.set_anchor(anchor);
                }
            }
        });

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let list = match paragraph.bullet {
                Bullet::None => List::None,
                Bullet::Sign(_) => List::Signs,
                Bullet::Number(..) => List::Numbers,
            };
            for (symbol, name, kind) in [
                (icon::LIST_BULLETS, t.bullets, List::Signs),
                (icon::LIST_NUMBERS, t.numbers, List::Numbers),
            ] {
                if named(toggle(ui, list == kind, symbol), name).clicked() {
                    let new = if list == kind { List::None } else { kind };
                    document.change_paragraphs(ParagraphChange::List(new));
                }
            }
            let up = Button::new(icon::TEXT_OUTDENT).min_size(vec2(30.0, 30.0));
            if named(ui.add_enabled(paragraph.level > 0, up), t.level_up).clicked() {
                document.change_paragraphs(ParagraphChange::Level(-1));
            }
            let down = Button::new(icon::TEXT_INDENT).min_size(vec2(30.0, 30.0));
            if named(ui.add_enabled(paragraph.level < 8, down), t.level_down).clicked() {
                document.change_paragraphs(ParagraphChange::Level(1));
            }
            ui.add_space(8.0);
            let mut share = match paragraph.line {
                Gap::Share(share) => share,
                Gap::Points(points) => points / (style.size * 1.2).max(1.0),
            };
            let field = number(ui, t.line_spacing, 68.0, &mut share, 0.5..=4.0, 2, |edit| {
                edit.speed(0.01).prefix(format!("{}  ", icon::ARROWS_VERTICAL))
            });
            if field.changed() {
                document.change_paragraphs(ParagraphChange::LineSpacing(share));
            }
        });
        gap(ui);
        copies_look
    }

    /// A button with a field for the address that the letters lead to.
    fn link(&mut self, ui: &mut egui::Ui, document: &mut Document, current: Option<&str>, t: &'static Text) {
        let button = toggle(ui, current.is_some(), icon::LINK);
        let button = theme::named_with(button, t.link, &format!("{}  (Ctrl+K)", t.link));
        if self.opens_link {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
        }
        let is_new = self.opens_link || button.clicked();
        if is_new {
            self.address = current.unwrap_or_default().to_owned();
        }
        let popup = egui::Popup::menu(&button)
            .width(WIDTH - 40.0)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        popup.show(|ui| {
            // Menus leave no room around the words of their buttons.
            ui.spacing_mut().button_padding = vec2(12.0, 5.0);
            let field = TextEdit::singleline(&mut self.address)
                .hint_text(t.address_hint)
                .margin(egui::Margin::symmetric(8, 6))
                .desired_width(f32::INFINITY);
            let field = ui.add(field);
            // The key ends here, as it would go on to the text otherwise.
            let enter = |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            let is_done = field.lost_focus() && ui.input_mut(enter);
            if is_new {
                field.request_focus();
            }
            ui.horizontal(|ui| {
                let has_address = !self.address.trim().is_empty();
                let apply = ui.add_enabled_ui(has_address, |ui| theme::primary_button(ui, t.apply)).inner;
                if has_address && (is_done || apply.clicked()) {
                    document.set_link(Some(&self.address));
                    ui.close();
                }
                if current.is_some() && ui.button(t.remove_link).clicked() {
                    document.set_link(None);
                    ui.close();
                }
            });
        });
    }

    fn font(&mut self, ui: &mut egui::Ui, document: &mut Document, current: &str, t: &'static Text) {
        let is_missing = !current.is_empty() && !text::has_font(current);
        let mut label = RichText::new(current);
        if is_missing {
            label = label.color(theme::ALERT);
        }
        let button = Button::new(label)
            .right_text(icon::CARET_DOWN)
            .truncate()
            .min_size(vec2(ui.available_width(), 32.0));
        let button = theme::named(ui.add(button), t.font);
        let popup = egui::Popup::menu(&button)
            .width(WIDTH - 40.0)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let was_open = popup.is_open();
        if button.clicked() && !was_open {
            self.font_filter.clear();
        }
        popup.show(|ui| {
            let filter = TextEdit::singleline(&mut self.font_filter)
                .hint_text(format!("{}  {}", icon::MAGNIFYING_GLASS, t.font))
                .desired_width(f32::INFINITY);
            let filter = ui.add(filter);
            if !was_open {
                filter.request_focus();
            }
            let wanted = self.font_filter.to_lowercase();
            let mut names = text::font_names();
            names.retain(|name| name.to_lowercase().contains(&wanted));
            let height = ui.spacing().interact_size.y;
            let rows = ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]);
            rows.show_rows(ui, height, names.len(), |ui, range| {
                for name in &names[range] {
                    let label = Button::selectable(name == current, name.as_str());
                    if ui.add(label.min_size(vec2(ui.available_width(), height))).clicked() {
                        document.change_letters(LetterChange::Font(name.clone()));
                        ui.close();
                    }
                }
            });
        });
    }
}

// ---- Building blocks ----

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::bold(15.0)).color(theme::INK));
}

fn soft(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(theme::INK_SOFT)).wrap());
}

/// The space between two parts of the panel.
fn gap(ui: &mut egui::Ui) {
    ui.add_space(6.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, theme::LINE));
    ui.add_space(6.0);
}

/// A label at the left, and what belongs to it at the right.
fn row<T>(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui) -> T) -> T {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(vec2(LABEL, 30.0), Sense::hover());
        let mut label = ui.new_child(
            UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        label.add(egui::Label::new(RichText::new(name).color(theme::INK_SOFT)).truncate());
        add(ui)
    })
    .inner
}

/// A field for a number. What the file says stays as it is until somebody changes it, even if it is
/// more or less than this program offers.
fn number(
    ui: &mut egui::Ui,
    name: &str,
    width: f32,
    value: &mut f64,
    range: RangeInclusive<f64>,
    decimals: usize,
    set_up: impl for<'a> FnOnce(DragValue<'a>) -> DragValue<'a>,
) -> egui::Response {
    let parts = 10f64.powi(decimals as i32);
    let mut shown = (*value * parts).round() / parts;
    let range = range.start().min(shown)..=range.end().max(shown);
    let edit = set_up(DragValue::new(&mut shown).range(range).max_decimals(decimals));
    let response = ui.add_sized(vec2(width, 30.0), edit);
    if response.changed() {
        *value = shown;
    }
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(name));
    response.on_hover_text(name)
}

fn to_screen(color: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, (color.a * 255.0).round() as u8)
}

/// A button that shows a color, and opens a choice of colors.
struct ColorButton {
    icon: &'static str,
    name: &'static str,
    allows_none: bool,
}

impl ColorButton {
    /// Returns the new color if there is one, which can also be no color.
    fn show(
        &self,
        ui: &mut egui::Ui,
        current: Option<Color>,
        palette: &[Color],
        t: &'static Text,
    ) -> Option<Option<Color>> {
        let size = vec2(if self.icon.is_empty() { 58.0 } else { 38.0 }, 30.0);
        let button = named(ui.add(Button::new("").min_size(size)), self.name);
        let area = button.rect.shrink(6.0);
        let painter = ui.painter();
        // With an icon, the color is a bar below it.
        let swatch = if self.icon.is_empty() { area } else { area.with_min_y(area.bottom() - 4.0) };
        match current {
            Some(color) => {
                painter.rect_filled(swatch, 2, to_screen(Color { a: 1.0, ..color }));
            }
            None => {
                painter.rect_filled(swatch, 2, Color32::WHITE);
                if self.icon.is_empty() {
                    let line = [area.left_bottom(), area.right_top()];
                    painter.line_segment(line, Stroke::new(1.5, theme::PENCIL));
                }
            }
        }
        painter.rect_stroke(swatch, 2, Stroke::new(1.0, theme::LINE), StrokeKind::Middle);
        if !self.icon.is_empty() {
            let at = area.center_top() + vec2(0.0, 5.0);
            painter.text(at, egui::Align2::CENTER_CENTER, self.icon, theme::regular(15.0), theme::INK);
        }
        let mut chosen = None;
        egui::Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            chosen = choice(ui, current, palette, self.allows_none, t);
        });
        chosen
    }
}

fn choice(
    ui: &mut egui::Ui,
    current: Option<Color>,
    palette: &[Color],
    allows_none: bool,
    t: &'static Text,
) -> Option<Option<Color>> {
    let mut chosen = None;
    ui.set_width(252.0);
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    if allows_none && ui.add(Button::new(t.no_color).min_size(vec2(252.0, 28.0))).clicked() {
        chosen = Some(None);
        ui.close();
    }
    ui.label(RichText::new(t.design_colors).small().color(theme::INK_SOFT));
    let white = |color: Color, share| color.mix(Color::WHITE, share);
    let black = |color: Color, share| color.mix(Color::BLACK, share);
    let shades: [&dyn Fn(Color) -> Color; 4] =
        [&|c| c, &|c| white(c, 0.65), &|c| white(c, 0.35), &|c| black(c, 0.3)];
    for shade in shades {
        ui.horizontal(|ui| {
            for color in palette {
                let color = Color { a: 1.0, ..shade(*color) };
                let (rect, response) = ui.allocate_exact_size(vec2(21.0, 21.0), Sense::click());
                let name = format!("#{}", color.hex());
                let response = named(response, &name);
                let is_current = current.is_some_and(|c| c.hex() == color.hex());
                let edge = if is_current || response.hovered() {
                    Stroke::new(2.0, theme::PENCIL)
                } else {
                    Stroke::new(1.0, theme::LINE)
                };
                ui.painter().rect(rect, 3, to_screen(color), edge, StrokeKind::Inside);
                if response.clicked() {
                    chosen = Some(Some(color));
                    ui.close();
                }
            }
        });
    }
    ui.add_space(4.0);
    ui.label(RichText::new(t.other_colors).small().color(theme::INK_SOFT));
    ui.spacing_mut().slider_width = 250.0;
    let mut color = to_screen(current.unwrap_or(Color::WHITE)).to_opaque();
    if egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::Opaque) {
        chosen = Some(Some(Color::rgb(color.r(), color.g(), color.b())));
    }
    chosen
}

// ---- Slide ----

fn slide(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) {
    heading(ui, t.slide);
    soft(ui, t.slide_hint);
    ui.add_space(4.0);
    let slide = document.slide();
    let current = document.deck.layout(slide);
    row(ui, t.layout, |ui| {
        let layouts = document.deck.layouts(Some(slide));
        let name = layouts.iter().find(|l| Some(&l.0) == current.as_ref());
        let name = name.map(|l| t.layout_name(&l.1)).unwrap_or_default();
        let button = Button::new(name)
            .right_text(icon::CARET_DOWN)
            .truncate()
            .min_size(vec2(ui.available_width(), 30.0));
        let mut chosen = None;
        egui::Popup::menu(&named(ui.add(button), t.layout)).show(|ui| {
            strip::layouts(ui, document, current.as_deref(), t, |part| chosen = Some(part));
        });
        if let Some(layout) = chosen {
            document.edit(|deck, slide| deck.set_layout(slide, &layout));
        }
    });
    row(ui, t.background, |ui| {
        let palette = document.scene().colors.clone();
        let color = document.scene().background.color();
        let button = ColorButton { icon: "", name: t.background, allows_none: false };
        if let Some(Some(color)) = button.show(ui, color, &palette, t) {
            document.change(|deck, slide| deck.set_background(slide, Some(color)));
        }
        let has_own = document.deck.root(slide).at(&["p:cSld", "p:bg"]).is_some();
        if has_own && ui.button(t.as_designed).clicked() {
            document.edit(|deck, slide| deck.set_background(slide, None));
        }
    });
    let mut is_hidden = document.deck.is_hidden(slide);
    if ui.checkbox(&mut is_hidden, t.hide_slide).changed() {
        document.edit(|deck, slide| deck.set_hidden(slide, is_hidden));
    }
}

/// Says why some things cannot be changed, and plays videos and sounds.
fn note(ui: &mut egui::Ui, document: &Document, t: &'static Text) -> Option<Request> {
    let shape = document.single()?;
    let mut request = None;
    let (name, text) = match &shape.body {
        Body::Chart(_) => (t.chart, t.chart_note),
        Body::Picture(_, Some(media)) if media.plays() => (t.media, t.media_note),
        Body::Picture(_, Some(_)) => (t.media, t.media_missing),
        Body::Unknown => (t.unknown, t.unknown_note),
        _ if shape.is_substitute => (t.unknown, t.unknown_note),
        _ => return None,
    };
    heading(ui, name);
    if text == t.media_note && ui.button(format!("{}  {}", icon::PLAY, t.play)).clicked() {
        request = Some(Request::Play(shape.id));
    }
    soft(ui, text);
    gap(ui);
    request
}

// ---- Shapes ----

fn look(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) {
    let has_look = |s: &&Shape| {
        matches!(s.body, Body::Shape | Body::Line | Body::Picture(_, None)) && !s.is_substitute
    };
    let ids: Vec<u32> = document.selected_shapes().filter(has_look).map(|s| s.id).collect();
    let Some(first) = ids.first().and_then(|id| document.scene().shape(*id)).cloned() else { return };
    let is_line = document.selected_shapes().filter(has_look).all(Shape::is_line);
    let is_picture = matches!(first.body, Body::Picture(..));
    if is_picture {
        // A picture has its own part below.
        heading(ui, t.outline);
    } else {
        heading(ui, if is_line { t.line } else { t.shape });
    }
    let palette = document.scene().colors.clone();
    if !is_line && !is_picture {
        row(ui, t.fill, |ui| {
            let button = ColorButton { icon: "", name: t.fill, allows_none: true };
            if let Some(color) = button.show(ui, first.fill.color(), &palette, t) {
                document.change(|deck, slide| {
                    ids.iter().for_each(|&id| deck.set_fill(slide, id, color));
                });
            }
        });
    }
    let change = |document: &mut Document, change: LineChange| {
        document.change(|deck, slide| ids.iter().for_each(|&id| deck.set_line(slide, id, change)));
    };
    let line = first.line.clone().filter(|line| line.fill != Fill::None);
    let color = line.as_ref().and_then(|line| line.fill.color());
    row(ui, if is_line { t.line } else { t.outline }, |ui| {
        let button = ColorButton { icon: "", name: t.outline, allows_none: !is_line };
        if let Some(color) = button.show(ui, color, &palette, t) {
            change(document, LineChange::Color(color));
            if line.is_none() && color.is_some() {
                change(document, LineChange::Width(1.5));
            }
        }
        let Some(line) = &line else { return };
        let mut width = line.width;
        let field = number(ui, t.width, 68.0, &mut width, 0.25..=100.0, 2, |edit| {
            edit.speed(0.1).suffix(" pt")
        });
        if field.changed() {
            change(document, LineChange::Width(width));
        }
    });
    if let Some(line) = &line {
        row(ui, "", |ui| {
            let kind = match line.dash[..] {
                [] => 0,
                [dash, ..] if dash > 1.5 => 1,
                _ => 2,
            };
            for (index, value) in ["solid", "dash", "sysDot"].into_iter().enumerate() {
                let button = toggle(ui, kind == index, "        ");
                let (rect, name) = (button.rect.shrink2(vec2(8.0, 0.0)), t.dash_names[index]);
                let ends = [rect.left_center(), rect.right_center()];
                let stroke = Stroke::new(2.0, theme::INK);
                match index {
                    0 => ui.painter().line_segment(ends, stroke),
                    1 => ui.painter().add(egui::Shape::Vec(egui::Shape::dashed_line(&ends, stroke, 7.0, 4.0))),
                    _ => ui.painter().add(egui::Shape::Vec(egui::Shape::dashed_line(&ends, stroke, 2.0, 3.0))),
                };
                if named(button, name).clicked() {
                    change(document, LineChange::Dash(value));
                }
            }
        });
        if is_line {
            row(ui, "", |ui| {
                let tip = |on: bool| if on { Tip::Triangle } else { Tip::None };
                let has_start = line.start.tip != Tip::None;
                if named(toggle(ui, has_start, icon::ARROW_LEFT), t.arrow_start).clicked() {
                    change(document, LineChange::Start(tip(!has_start)));
                }
                let has_end = line.end.tip != Tip::None;
                if named(toggle(ui, has_end, icon::ARROW_RIGHT), t.arrow_end).clicked() {
                    change(document, LineChange::End(tip(!has_end)));
                }
            });
        }
    }
    gap(ui);
}

// ---- Pictures ----

fn picture(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) -> Option<Request> {
    let shape = document.single()?;
    let Body::Picture(picture, media) = &shape.body else { return None };
    let (id, is_media, crop) = (shape.id, media.is_some(), picture.crop);
    let mut request = None;
    if !is_media {
        heading(ui, t.picture);
        if ui.button(format!("{}  {}", icon::IMAGE, t.replace)).clicked() {
            request = Some(Request::ReplacePicture(id));
        }
        let mut new = crop.map(|share| share * 100.0);
        let mut is_new = false;
        ui.label(RichText::new(t.crop).color(theme::INK_SOFT));
        for sides in [[0, 2], [1, 3]] {
            row(ui, &sides.map(|side| t.sides[side]).join(" / "), |ui| {
                for side in sides {
                    let field = number(ui, t.sides[side], 78.0, &mut new[side], 0.0..=95.0, 1, |edit| {
                        edit.speed(0.3).suffix("%")
                    });
                    is_new |= field.changed();
                }
            });
        }
        if crop.iter().any(|share| share.abs() > 0.001)
            && row(ui, "", |ui| ui.button(t.whole_picture).clicked())
        {
            (new, is_new) = ([0.0; 4], true);
        }
        if is_new {
            // The other sides stay exactly as they were.
            let new = [0, 1, 2, 3].map(|side| {
                if new[side] == crop[side] * 100.0 { crop[side] } else { new[side] / 100.0 }
            });
            let new = handles::limited_crop(new, crop);
            document.change(|deck, slide| {
                if let Some(frame) = deck.scene(slide).place(id) {
                    deck.set_crop(slide, id, new);
                    deck.set_frame(slide, id, handles::cropped(&frame, crop, new));
                }
            });
        }
    }
    ui.label(RichText::new(t.description).color(theme::INK_SOFT));
    let mut text = document.deck.description(document.slide(), id);
    let edit = TextEdit::multiline(&mut text)
        .hint_text(t.description_hint)
        .desired_rows(2)
        .desired_width(f32::INFINITY);
    if ui.add(edit).changed() {
        document.change(|deck, slide| deck.set_description(slide, id, &text));
    }
    gap(ui);
    request
}

// ---- Tables ----

fn table(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) {
    let Some(shape) = document.single() else { return };
    let Body::Table(table) = &shape.body else { return };
    heading(ui, t.table);
    let (columns, rows) = (table.columns.len(), table.rows.len());
    let Some((_, (y, x))) = document.cell() else {
        soft(ui, t.cell_hint);
        return gap(ui);
    };
    let fill = table.rows.get(y).and_then(|r| r.cells.get(x)).and_then(|c| c.fill.color());
    let buttons = |ui: &mut egui::Ui, before: &str, after: &str, name: &str, can_delete: bool| {
        let mut chosen = None;
        for (index, symbol, hint) in
            [(0, before, t.add_before), (1, after, t.add_after), (2, icon::TRASH, t.delete)]
        {
            let button = Button::new(symbol).min_size(vec2(36.0, 30.0));
            let button = ui.add_enabled(index < 2 || can_delete, button);
            if theme::named_with(button, &format!("{name}: {hint}"), hint).clicked() {
                chosen = Some(index);
            }
        }
        chosen
    };
    let chosen =
        row(ui, t.row, |ui| buttons(ui, icon::ROWS_PLUS_TOP, icon::ROWS_PLUS_BOTTOM, t.row, rows > 1));
    match chosen {
        Some(0) => document.change_grid((y, x), |deck, slide, id| deck.insert_row(slide, id, y)),
        Some(1) => document.change_grid((y + 1, x), |deck, slide, id| deck.insert_row(slide, id, y + 1)),
        Some(_) => document.change_grid((y, x), |deck, slide, id| deck.remove_row(slide, id, y)),
        None => {}
    }
    let chosen = row(ui, t.column, |ui| {
        buttons(ui, icon::COLUMNS_PLUS_LEFT, icon::COLUMNS_PLUS_RIGHT, t.column, columns > 1)
    });
    match chosen {
        Some(0) => document.change_grid((y, x), |deck, slide, id| deck.insert_column(slide, id, x)),
        Some(1) => document.change_grid((y, x + 1), |deck, slide, id| deck.insert_column(slide, id, x + 1)),
        Some(_) => document.change_grid((y, x), |deck, slide, id| deck.remove_column(slide, id, x)),
        None => {}
    }
    row(ui, t.cell_color, |ui| {
        let palette = document.scene().colors.clone();
        let button = ColorButton { icon: "", name: t.cell_color, allows_none: true };
        if let Some(color) = button.show(ui, fill, &palette, t) {
            document.set_cell_fill(color);
        }
    });
    gap(ui);
}

// ---- Place ----

fn place(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) {
    heading(ui, t.place);
    if let [(id, frame)] = document.places()[..] {
        let can_turn = document
            .single()
            .is_some_and(|s| matches!(s.body, Body::Shape | Body::Picture(..) | Body::Group(_)));
        let mut new = frame;
        let mut is_new = false;
        let mut value = |ui: &mut egui::Ui, value: &mut f64, name: &str, low: f64| {
            let mut cm = *value / CM;
            let field = number(ui, name, 84.0, &mut cm, low..=500.0, 2, |edit| {
                edit.speed(0.05).suffix(" cm")
            });
            if field.changed() {
                *value = cm * CM;
                is_new = true;
            }
        };
        row(ui, t.from_left, |ui| value(ui, &mut new.x, t.from_left, -500.0));
        row(ui, t.from_top, |ui| value(ui, &mut new.y, t.from_top, -500.0));
        row(ui, t.place_width, |ui| value(ui, &mut new.w, t.place_width, 0.0));
        row(ui, t.place_height, |ui| value(ui, &mut new.h, t.place_height, 0.0));
        if can_turn {
            row(ui, t.angle, |ui| {
                let field = number(ui, t.angle, 84.0, &mut new.turn, -360.0..=360.0, 1, |edit| {
                    edit.speed(0.5).suffix("°")
                });
                is_new |= field.changed();
            });
        }
        if is_new {
            let keeps_shape = document
                .single()
                .is_some_and(|s| matches!(s.body, Body::Picture(..) | Body::Group(_)));
            if keeps_shape {
                new = in_shape(&frame, new);
            }
            document.resize(id, new);
        }
    }
    row(ui, t.order, |ui| {
        for (order, symbol, name) in orders(t) {
            if named(ui.add(Button::new(symbol).min_size(vec2(32.0, 30.0))), name).clicked() {
                document.set_order(order);
            }
        }
    });
    let is_group = document.single().is_some_and(|s| matches!(s.body, Body::Group(_)));
    if document.selected().len() > 1
        && ui.button(format!("{}  {}", icon::BOUNDING_BOX, t.group)).on_hover_text("Ctrl+G").clicked()
    {
        document.group();
    }
    if is_group
        && ui
            .button(format!("{}  {}", icon::SELECTION_SLASH, t.ungroup))
            .on_hover_text("Ctrl+Shift+G")
            .clicked()
    {
        document.ungroup();
    }
    ui.add_space(8.0);
}

/// Lets the other side of a picture follow the one that was changed.
fn in_shape(old: &Frame, new: Frame) -> Frame {
    if new.w != old.w && old.w > 0.0 {
        Frame { h: old.h * new.w / old.w, ..new }
    } else if new.h != old.h && old.h > 0.0 {
        Frame { w: old.w * new.h / old.h, ..new }
    } else {
        new
    }
}
