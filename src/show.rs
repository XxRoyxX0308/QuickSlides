//! Presents the slides on the whole screen.

use crate::canvas::Links;
use crate::deck::Deck;
use crate::export;
use crate::lang::Text;
use crate::pictures::{Pictures, Place};
use crate::render;
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Key, Modifiers, OpenUrl, PointerButton, Rect, Sense,
    Vec2, ViewportCommand, pos2, vec2,
};

/// Seconds until the mouse disappears.
const POINTER_TIME: f32 = 2.0;

pub struct Show {
    /// The slides that are not hidden.
    slides: Vec<usize>,
    /// The place in `slides`. Behind the last one comes a black screen.
    at: usize,
    is_black: bool,
    /// Digits of a slide to go to with Enter.
    number: String,
    /// The links on the slide that is shown, and its place in the presentation.
    links: Option<(usize, Links)>,
}

impl Show {
    pub fn start(ctx: &egui::Context, deck: &Deck, slide: usize) -> Show {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        let mut slides = export::visible(deck);
        if deck.is_hidden(slide) && !slides.contains(&slide) {
            // Whoever starts from a hidden slide wants to see it.
            slides.push(slide);
            slides.sort_unstable();
        }
        let at = slides.iter().position(|s| *s >= slide).unwrap_or(0);
        Show { slides, at, is_black: false, number: String::new(), links: None }
    }

    /// The slide that is shown. `None` at the end.
    pub fn slide(&self) -> Option<usize> {
        self.slides.get(self.at).copied()
    }

    /// Shows the slide and reacts to keys. Returns false when the presentation is over.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        deck: &Deck,
        pictures: &mut Pictures,
        t: &'static Text,
    ) -> bool {
        let is_running = self.keys(ui);
        let area = ui.max_rect();
        let shape = (deck.size.0 / deck.size.1) as f32;
        let width = area.width().min(area.height() * shape);
        let frame = Rect::from_center_size(area.center(), vec2(width, width / shape));
        let response = ui.interact(area, egui::Id::unique("show"), Sense::click());
        // Where the mouse is, or was when it was clicked just now.
        let at = response.interact_pointer_pos().or(response.hover_pos());
        let link = at.and_then(|at| self.link(deck, (at - frame.min) / (width / deck.size.0 as f32)));
        if let Some(address) = link.as_ref().filter(|_| response.clicked_by(PointerButton::Primary)) {
            ui.ctx().open_url(OpenUrl::new_tab(address));
        } else if response.clicked_by(PointerButton::Primary) {
            if self.slide().is_none() {
                return self.end(ui);
            }
            self.go(1);
        }
        if response.clicked_by(PointerButton::Secondary) {
            self.go(-1);
        }
        if !is_running {
            return self.end(ui);
        }

        ui.painter().rect_filled(area, 0, Color32::BLACK);
        let pixels = (width * ui.pixels_per_point()).round() as u32;
        // The slides before and after this one are made ready, so that nobody has to wait.
        let near = [self.at, self.at + 1, self.at.wrapping_sub(1)];
        let near: Vec<usize> = near.iter().filter_map(|at| self.slides.get(*at).copied()).collect();
        pictures.keep_shown(&near.iter().map(|slide| deck.id(*slide)).collect::<Vec<_>>());
        for slide in near.into_iter().rev() {
            let picture = pictures.get(Place::Show(deck.id(slide)), deck, slide, pixels, None);
            if Some(slide) == self.slide()
                && !self.is_black
                && let Some(picture) = picture
            {
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(picture, frame, all, Color32::WHITE);
            }
        }
        if self.slide().is_none() {
            let at = pos2(area.center().x, area.top() + 40.0);
            let gray = Color32::from_gray(0x99);
            ui.painter().text(at, Align2::CENTER_CENTER, t.show_end, theme::regular(16.0), gray);
        }

        let still = ui.input(|i| i.pointer.time_since_last_movement());
        if still > POINTER_TIME {
            ui.ctx().set_cursor_icon(CursorIcon::None);
        } else {
            if link.is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let left = std::time::Duration::from_secs_f32(POINTER_TIME - still + 0.1);
            ui.ctx().request_repaint_after(left);
        }
        true
    }

    /// The address that a point of the slide leads to, if a browser or mail program can open it.
    fn link(&mut self, deck: &Deck, at: Vec2) -> Option<String> {
        let slide = self.slide().filter(|_| !self.is_black)?;
        if self.links.as_ref().is_none_or(|known| known.0 != slide) {
            self.links = Some((slide, render::links(&deck.scene(slide))));
        }
        let address = self.links.as_ref()?.1.at(at.x, at.y)?;
        // Anything else could be a program in a file from somebody else.
        let start = address.to_ascii_lowercase();
        let is_safe = ["https://", "http://", "mailto:"].iter().any(|kind| start.starts_with(kind));
        is_safe.then(|| address.to_owned())
    }

    fn end(&self, ui: &egui::Ui) -> bool {
        ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(false));
        false
    }

    fn go(&mut self, step: isize) {
        if std::mem::take(&mut self.is_black) {
            return;
        }
        self.at = self.at.saturating_add_signed(step).min(self.slides.len());
    }

    fn keys(&mut self, ui: &egui::Ui) -> bool {
        let events = ui.input(|i| i.events.clone());
        for event in events {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { continue };
            if modifiers != Modifiers::NONE && modifiers != Modifiers::SHIFT {
                continue;
            }
            match key {
                Key::Escape => return false,
                Key::Enter if !self.number.is_empty() => {
                    let number: usize = std::mem::take(&mut self.number).parse().unwrap_or(1);
                    let found = self.slides.iter().position(|slide| slide + 1 >= number);
                    self.at = found.unwrap_or(self.slides.len().max(1) - 1);
                    self.is_black = false;
                    continue;
                }
                Key::ArrowRight | Key::ArrowDown | Key::Space | Key::Enter | Key::PageDown | Key::N => {
                    self.go(1);
                }
                Key::ArrowLeft | Key::ArrowUp | Key::Backspace | Key::PageUp | Key::P => self.go(-1),
                Key::Home => self.at = 0,
                Key::End => self.at = self.slides.len().max(1) - 1,
                Key::B | Key::Period => self.is_black = !self.is_black,
                key => {
                    let name = key.name();
                    if name.len() == 1 && name.as_bytes()[0].is_ascii_digit() && self.number.len() < 5 {
                        self.number.push_str(name);
                    }
                    continue;
                }
            }
            self.number.clear();
        }
        true
    }
}
