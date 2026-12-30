//! The main window: puts the parts together and carries out what the user asks for.

use crate::blank::{self, DESIGNS};
use crate::clipboard::{self, Copied, Wish};
use crate::document::Document;
use crate::edit::{Clip, Target};
use crate::export::{self, Format};
use crate::images::{self, Import};
use crate::inspector::{self, Inspector, Request};
use crate::job::{Failure, Job};
use crate::lang::{Lang, Text};
use crate::open::{self, Opened};
use crate::media;
use crate::package::Problem;
use crate::pictures::{Pictures, Place};
use crate::player::{self, Player};
use crate::scene::Body;
use crate::show::Show;
use crate::stage::{self, SHAPES, Stage};
use crate::store::{Settings, Store};
use crate::strip::{self, Strip};
use crate::text::Spot;
use crate::theme::{self, named, named_with};
use crate::typing::{self, LetterChange};
use crate::words::Style;
use crate::{handles, render, shapes};
use eframe::egui::{
    self, Align, Align2, Button, Color32, Event, Key, Layout, Modifiers, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, UiBuilder, Vec2, ViewportCommand, pos2, vec2,
};
use egui_phosphor::regular as icon;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const PICTURE_TYPES: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"];
/// The largest table in the menu.
const TABLE: (usize, usize) = (8, 6);

/// What a chosen picture is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Purpose {
    Add,
    /// Takes the place of an empty placeholder.
    Fill(u32),
    Replace(u32),
}

/// What comes after the open presentation is saved or given up.
#[derive(Clone, Debug, PartialEq)]
enum Next {
    Nothing,
    Close,
    PickFile,
    Open(PathBuf),
    /// Start a new presentation with this design.
    New(usize),
    /// Back to the first screen.
    Welcome,
}

/// Results from background threads.
enum Message {
    PickedFile(Option<PathBuf>),
    Opened(PathBuf, Result<Opened, Problem>),
    PickedPicture(Purpose, Option<PathBuf>),
    SaveTo(Option<PathBuf>, Next),
    ExportTo(Format, Option<PathBuf>),
    /// The presentation with this number uses fonts that are not there.
    MissingFonts(u64, Vec<String>),
}

enum Dialog {
    None,
    Unsaved(Next),
    ExportSetup(Format),
    Exporting(Job<PathBuf>),
    ExportDone(PathBuf),
    ExportFailed(String),
}

struct Toast {
    text: String,
    is_alert: bool,
    until: Instant,
}

pub struct QuickSlides {
    ctx: egui::Context,
    store: Option<Store>,
    settings: Settings,
    document: Option<Document>,
    /// Counts the opened presentations.
    opened: u64,
    pictures: Pictures,
    /// Examples for the first screen.
    designs: Vec<crate::deck::Deck>,
    stage: Stage,
    strip: Strip,
    inspector: Inspector,
    show: Option<Show>,
    player: Player,
    /// Copied things, and the text that stands for them outside of this window.
    clip: Option<(Clip, String)>,
    /// Files that were copied in the Explorer and are about to be pasted.
    copied_files: Vec<PathBuf>,
    /// The copied look of text.
    look: Option<Style>,
    dialog: Dialog,
    toast: Option<Toast>,
    is_file_dialog_open: bool,
    is_opening: bool,
    may_close: bool,
    title: String,
    messages: (Sender<Message>, Receiver<Message>),
}

impl QuickSlides {
    pub fn new(ctx: &egui::Context, store: Option<Store>) -> QuickSlides {
        theme::apply(ctx);
        let window = ctx.clone();
        media::on_change(move || window.request_repaint());
        let settings = store.as_ref().map(Store::load).unwrap_or_default();
        QuickSlides {
            ctx: ctx.clone(),
            store,
            settings,
            document: None,
            opened: 0,
            pictures: Pictures::new(ctx),
            designs: Vec::new(),
            stage: Stage::default(),
            strip: Strip::default(),
            inspector: Inspector::default(),
            show: None,
            player: Player::default(),
            clip: None,
            copied_files: Vec::new(),
            look: None,
            dialog: Dialog::None,
            toast: None,
            is_file_dialog_open: false,
            is_opening: false,
            may_close: false,
            title: String::new(),
            messages: channel(),
        }
    }

    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    pub fn document_mut(&mut self) -> Option<&mut Document> {
        self.document.as_mut()
    }

    /// Where the slide is on screen.
    pub fn frame(&self) -> Rect {
        self.stage.frame
    }

    /// True when nothing is going on in the background. Used by tests.
    pub fn is_idle(&mut self) -> bool {
        !self.is_opening && self.pictures.is_idle()
    }

    fn text(&self) -> &'static Text {
        self.settings.lang.text()
    }

    pub fn set_language(&mut self, lang: Lang) {
        self.settings.lang = lang;
        self.designs.clear();
        self.save_settings();
    }

    fn save_settings(&self) {
        if let Some(store) = &self.store {
            let _ = store.save(&self.settings);
        }
    }

    // ---- Files ----

    /// Does something that ends the work on the open presentation, after asking about changes.
    fn leave(&mut self, next: Next) {
        if let Some(document) = &mut self.document {
            document.stop_typing();
            document.finish_change();
        }
        if self.document.as_ref().is_some_and(Document::is_changed) {
            self.dialog = Dialog::Unsaved(next);
        } else {
            self.go_on(next);
        }
    }

    fn go_on(&mut self, next: Next) {
        match next {
            Next::Nothing => {}
            Next::Close => {
                self.may_close = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Next::PickFile => self.pick_file(),
            Next::Open(path) => self.open(path),
            Next::New(design) => {
                let name = self.text().untitled.to_owned();
                self.start(Document::new(blank::new(&DESIGNS[design]), None, name));
            }
            Next::Welcome => {
                self.document = None;
                self.pictures.clear();
            }
        }
    }

    /// Runs a file dialog without stopping the window.
    fn dialog_thread(&mut self, ask: impl FnOnce(rfd::FileDialog) -> Message + Send + 'static) {
        if std::mem::replace(&mut self.is_file_dialog_open, true) {
            return;
        }
        let (sender, ctx) = (self.messages.0.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(ask(rfd::FileDialog::new()));
            ctx.request_repaint();
        });
    }

    fn pick_file(&mut self) {
        let t = self.text();
        self.dialog_thread(|dialog| {
            let dialog = dialog.add_filter(t.presentations, &open::ENDINGS);
            Message::PickedFile(dialog.pick_file())
        });
    }

    fn pick_picture(&mut self, purpose: Purpose) {
        let t = self.text();
        self.dialog_thread(move |dialog| {
            let dialog = dialog.add_filter(t.pictures, PICTURE_TYPES);
            Message::PickedPicture(purpose, dialog.pick_file())
        });
    }

    /// Opens a file in the background.
    pub fn open(&mut self, path: PathBuf) {
        self.is_opening = true;
        let (sender, ctx) = (self.messages.0.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            // A strange file must not take the program down.
            let read = std::panic::AssertUnwindSafe(|| open::read(&path));
            let result = std::panic::catch_unwind(read).unwrap_or(Err(Problem::Unknown));
            let _ = sender.send(Message::Opened(path, result));
            ctx.request_repaint();
        });
    }

    fn start(&mut self, document: Document) {
        self.pictures.clear();
        self.stage = Stage::default();
        self.strip = Strip::default();
        self.opened += 1;
        let (deck, number) = (document.deck.clone(), self.opened);
        self.document = Some(document);
        let (sender, ctx) = (self.messages.0.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let missing = missing_fonts(&deck);
            if !missing.is_empty() {
                let _ = sender.send(Message::MissingFonts(number, missing));
                ctx.request_repaint();
            }
            // A file that is saved gets them, so do not wait until somebody looks at them.
            crate::media::load_covers(&deck);
        });
    }

    fn finish_open(&mut self, path: PathBuf, result: Result<Opened, Problem>) {
        self.is_opening = false;
        let t = self.text();
        let name = file_name(&path);
        match result {
            Ok(Opened { deck, is_converted }) => {
                self.settings.remember(&path);
                self.save_settings();
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                self.start(Document::new(deck, (!is_converted).then_some(path), stem));
                if is_converted {
                    self.notify(t.is_converted.to_owned());
                }
            }
            Err(problem) => {
                self.settings.recent.retain(|known| *known != path || path.exists());
                let is_keynote = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("key"));
                let text = match problem {
                    _ if is_keynote => t.is_keynote.to_owned(),
                    Problem::Locked => t.is_locked.replace("{name}", &name),
                    Problem::Unknown => t.is_unknown.replace("{name}", &name),
                    Problem::Damaged(error) => {
                        t.cannot_open.replace("{name}", &name).replace("{error}", &error)
                    }
                };
                self.alert(text);
            }
        }
    }

    /// Saves in the same place, or asks for one.
    fn save_then(&mut self, next: Next) {
        match self.document.as_ref().map(|document| document.path.clone()) {
            Some(Some(path)) => self.save_to(path, next),
            Some(None) => self.save_as(next),
            None => {}
        }
    }

    fn save_as(&mut self, next: Next) {
        let Some(document) = &self.document else { return };
        let (t, path) = (self.text(), document.path.clone());
        let ending = path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase());
        // A file with macros must keep its kind, or PowerPoint does not open it.
        let ending = ending.filter(|e| e.ends_with('m')).unwrap_or("pptx".to_owned());
        let name = format!("{}.{ending}", document.name);
        self.dialog_thread(move |dialog| {
            let mut dialog = dialog.add_filter(t.presentations, &[ending]).set_file_name(name);
            if let Some(folder) = path.as_ref().and_then(|p| p.parent()) {
                dialog = dialog.set_directory(folder);
            }
            Message::SaveTo(dialog.save_file(), next)
        });
    }

    fn save_to(&mut self, path: PathBuf, next: Next) {
        let t = self.text();
        let Some(document) = &mut self.document else { return };
        document.finish_change();
        let mut deck = document.deck.clone();
        if let Some(ending) = path.extension() {
            deck.set_ending(&ending.to_string_lossy().to_lowercase());
        }
        let saved = deck
            .write()
            .and_then(|bytes| export::save(&path, &bytes).map_err(|error| error.to_string()));
        match saved {
            Ok(()) => {
                let kept = document.deck.clone();
                document.mark_saved(kept);
                document.name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                document.path = Some(path.clone());
                self.settings.remember(&path);
                self.save_settings();
                self.notify(t.saved.to_owned());
                self.go_on(next);
            }
            Err(error) => self.alert(t.cannot_save.replace("{error}", &error)),
        }
    }

    fn export(&mut self, format: Format) {
        let Some(document) = &self.document else { return };
        let (t, name) = (self.text(), document.name.clone());
        let folder = document.path.as_ref().and_then(|p| p.parent()).map(Path::to_owned);
        self.dialog_thread(move |mut dialog| {
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            let path = match format {
                Format::Pdf => dialog
                    .add_filter(t.format_names[0], &["pdf"])
                    .set_file_name(format!("{name}.pdf"))
                    .save_file(),
                _ => dialog.pick_folder(),
            };
            Message::ExportTo(format, path)
        });
    }

    pub fn export_to(&mut self, format: Format, path: PathBuf) {
        let Some(document) = &self.document else { return };
        let (deck, name) = (document.deck.clone(), document.name.clone());
        let job = Job::start(move |shared| match format {
            Format::Pdf => export::to_pdf(&deck, &path, shared),
            _ => export::to_pictures(&deck, format, &path, &name, shared),
        });
        self.dialog = Dialog::Exporting(job);
    }

    // ---- Pictures and the clipboard ----

    fn add_picture_file(&mut self, purpose: Purpose, path: &Path, at: Option<(f64, f64)>) {
        let import = std::fs::read(path).ok().and_then(images::import);
        match import {
            Some(import) => self.add_picture(purpose, &import, at),
            None => {
                let text = self.text().not_a_picture.replace("{name}", &file_name(path));
                self.alert(text);
            }
        }
    }

    fn add_picture(&mut self, purpose: Purpose, import: &Import, at: Option<(f64, f64)>) {
        let Some(document) = &mut self.document else { return };
        match purpose {
            Purpose::Add => document.add_picture(import, at, None),
            Purpose::Fill(id) => document.add_picture(import, None, Some(id)),
            Purpose::Replace(id) => {
                document.edit(|deck, slide| deck.replace_picture(slide, id, import));
            }
        }
    }

    fn copy(&mut self) {
        let Some(document) = &self.document else { return };
        if document.typing().is_some() {
            if let Some(text) = document.selected_text() {
                self.ctx.copy_text(text);
            }
            return;
        }
        let Some(clip) = document.copy() else { return };
        // Other programs get the text. It also tells whether these things were copied last.
        let words = document.selected_shapes().map(|shape| {
            let text = shape.words.as_ref().map(|w| w.text()).unwrap_or_default();
            if text.trim().is_empty() { shape.name.clone() } else { text }
        });
        let text = words.collect::<Vec<_>>().join("\n");
        let text = if text.is_empty() { "QuickSlides".to_owned() } else { text };
        self.ctx.copy_text(text.clone());
        self.clip = Some((clip, text));
    }

    fn cut(&mut self) {
        self.copy();
        let Some(document) = &mut self.document else { return };
        if document.typing().is_none_or(|t| t.is_selecting()) {
            document.delete();
        }
    }

    fn paste(&mut self, text: &str) {
        let Some(document) = &mut self.document else { return };
        // Windows may have changed the line breaks.
        let plain = |text: &str| text.replace("\r\n", "\n");
        let clip = self.clip.as_ref().filter(|(_, known)| plain(known) == plain(text));
        if document.typing().is_some() {
            document.insert(text);
        } else if let Some((clip, _)) = clip {
            document.paste(clip);
        } else if !text.trim().is_empty() {
            document.add_text();
            document.insert(text.trim_end());
            document.stop_typing();
        }
    }

    fn paste_picture(&mut self, picture: &egui::ColorImage) {
        let [width, height] = picture.resolution();
        let pixels: Vec<u8> = picture.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
        let image = image::RgbaImage::from_raw(width as u32, height as u32, pixels);
        let mut bytes = Vec::new();
        let written = image.map(|image| {
            image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        });
        if let Some(Ok(())) = written
            && let Some(import) = images::import(bytes)
        {
            self.add_picture(Purpose::Add, &import, None);
        }
    }

    /// Puts something on the slide that another program has copied.
    fn paste_copied(&mut self, copied: Copied) {
        match copied {
            Copied::Text(text) => self.paste(&text),
            Copied::Picture(picture) => self.paste_picture(&picture),
            Copied::Files(files) => {
                files.iter().for_each(|file| self.add_picture_file(Purpose::Add, file, None));
            }
        }
    }

    /// Remembers the look of the text at the cursor or in what is selected.
    fn copy_look(&mut self) {
        let look = self.document.as_ref().and_then(Document::look);
        self.look = look.map(|(_, style, _)| style).or(self.look.take());
    }

    fn clipboard(&mut self, ui: &egui::Ui) {
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                Event::Copy => self.copy(),
                Event::Cut => self.cut(),
                Event::Paste(text) => self.paste(&text),
                Event::PasteImage(picture) => self.paste_picture(&picture),
                _ => {}
            }
        }
        for file in std::mem::take(&mut self.copied_files) {
            self.add_picture_file(Purpose::Add, &file, None);
        }
    }

    // ---- Messages ----

    fn receive_messages(&mut self) {
        while let Ok(message) = self.messages.1.try_recv() {
            let is_answer = !matches!(message, Message::Opened(..) | Message::MissingFonts(..));
            if is_answer {
                self.is_file_dialog_open = false;
            }
            match message {
                Message::PickedFile(path) => path.into_iter().for_each(|path| self.open(path)),
                Message::Opened(path, result) => self.finish_open(path, result),
                Message::PickedPicture(purpose, path) => {
                    if let Some(path) = path {
                        self.add_picture_file(purpose, &path, None);
                    }
                }
                Message::SaveTo(path, next) => {
                    if let Some(path) = path {
                        self.save_to(path, next);
                    }
                }
                Message::ExportTo(format, path) => {
                    self.dialog = Dialog::None;
                    if let Some(path) = path {
                        self.export_to(format, path);
                    }
                }
                Message::MissingFonts(number, names) => {
                    // More important messages stay.
                    if number == self.opened && self.toast.is_none() {
                        let names = names.join(", ");
                        self.notify(self.text().missing_fonts.replace("{fonts}", &names));
                    }
                }
            }
        }
    }

    fn notify(&mut self, text: String) {
        // Long messages take longer to read.
        let time = Duration::from_millis(2500 + 45 * text.chars().count() as u64);
        self.toast = Some(Toast { text, is_alert: false, until: Instant::now() + time });
    }

    fn alert(&mut self, text: String) {
        let time = Duration::from_millis(6000 + 45 * text.chars().count() as u64);
        self.toast = Some(Toast { text, is_alert: true, until: Instant::now() + time });
    }

    // ---- The window ----

    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.receive_messages();
        self.set_title();
        if let (Some(show), Some(document)) = (&mut self.show, &mut self.document) {
            let t = self.settings.lang.text();
            let is_running =
                show.show(ui, &document.deck, &mut self.pictures, &mut self.player, t);
            for key in self.player.finish_frame(ui.ctx(), Some(&document.deck.package)) {
                show.go(if key == Key::PageUp { -1 } else { 1 });
            }
            if !is_running {
                self.player.stop();
                // Go on working where the presentation ended.
                if let Some(slide) = show.slide() {
                    document.go_to(slide);
                }
                self.show = None;
                self.pictures.keep_shown(&[]);
            }
            return;
        }
        if matches!(self.dialog, Dialog::None) {
            self.shortcuts(ui);
            self.dropped_files(ui);
        }
        if self.document.is_some() {
            self.editor(ui);
        } else {
            self.welcome_screen(ui);
        }
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            self.drop_overlay(ui);
        }
        self.dialogs(ui);
        self.show_toast(ui);
        self.finish_change(ui);
        self.guard_close(ui);
        self.player.finish_frame(ui.ctx(), self.document.as_ref().map(|d| &d.deck.package));
    }

    /// Plays the video or sound of a shape in the editor.
    fn play(&mut self, id: u32) {
        let Some(document) = &self.document else { return };
        let Some(Body::Picture(_, Some(media))) = document.scene().shape(id).map(|s| &s.body) else { return };
        let place = player::Place { slide: document.deck.id(document.slide()), shape: id };
        self.player.start(&self.ctx, &document.deck.package, place, media);
    }

    /// Letting go of the mouse, leaving a text box or a pause in typing completes a change.
    fn finish_change(&mut self, ui: &egui::Ui) {
        let (is_down, now) = ui.input(|i| (i.pointer.any_down(), i.time));
        let is_busy = is_down || ui.ctx().text_edit_focused() || self.stage.is_in_burst(now);
        if let Some(document) = &mut self.document
            && !is_busy
            && document.typing().is_none_or(|t| t.composing.is_none())
        {
            document.finish_change();
        }
    }

    fn set_title(&mut self) {
        let title = match &self.document {
            Some(document) => {
                let mark = if document.is_changed() { "*" } else { "" };
                format!("{}{mark} - QuickSlides", document.name)
            }
            None => "QuickSlides".to_owned(),
        };
        if title != self.title {
            self.ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn dropped_files(&mut self, ui: &egui::Ui) {
        let dropped: Vec<PathBuf> =
            ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        let at = ui.input(|i| i.pointer.latest_pos()).and_then(|at| self.stage.to_slide(at));
        for path in dropped {
            let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if PICTURE_TYPES.contains(&ending.as_str()) && self.document.is_some() {
                self.add_picture_file(Purpose::Add, &path, at);
            } else {
                self.leave(Next::Open(path));
                return;
            }
        }
    }

    fn shortcuts(&mut self, ui: &egui::Ui) {
        const SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
        const CTRL: Modifiers = Modifiers::COMMAND;
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        if pressed(CTRL, Key::O) {
            self.leave(Next::PickFile);
        }
        if self.document.is_none() {
            return;
        }
        if pressed(SHIFT, Key::S) {
            self.save_as(Next::Nothing);
        }
        if pressed(CTRL, Key::S) {
            self.save_then(Next::Nothing);
        }
        if pressed(CTRL, Key::N) {
            self.leave(Next::Welcome);
        }
        if pressed(CTRL, Key::E) {
            self.open_export();
        }
        // Shift comes first, as the key alone counts with Shift, too.
        if pressed(Modifiers::SHIFT, Key::F5) {
            self.present(false);
        }
        if pressed(Modifiers::NONE, Key::F5) {
            self.present(true);
        }
        // Text boxes have their own undo and clipboard.
        if ui.ctx().text_edit_focused() {
            return;
        }
        self.clipboard(ui);
        if pressed(SHIFT, Key::C) {
            self.copy_look();
        }
        let Some(document) = &mut self.document else { return };
        if pressed(SHIFT, Key::V)
            && let Some(look) = &self.look
        {
            document.change_letters(LetterChange::Look(Box::new(look.clone())));
        }
        if pressed(CTRL, Key::K) {
            self.inspector.opens_link = document.has_text();
        }
        if pressed(SHIFT, Key::Z) || pressed(CTRL, Key::Y) {
            document.redo();
        }
        if pressed(CTRL, Key::Z) {
            document.undo();
        }
        if pressed(CTRL, Key::M) {
            document.add_slide(None);
        }
        if pressed(CTRL, Key::D) {
            if document.selected().is_empty() {
                document.duplicate_slide();
            } else {
                document.duplicate();
            }
        }
        if pressed(SHIFT, Key::G) {
            document.ungroup();
        }
        if pressed(CTRL, Key::G) {
            document.group();
        }
        let look = [Key::B, Key::I, Key::U].map(|key| pressed(CTRL, key));
        if look.contains(&true)
            && let Some((_, style, _)) = document.look()
        {
            if look[0] {
                document.change_letters(LetterChange::Bold(!style.bold));
            }
            if look[1] {
                document.change_letters(LetterChange::Italic(!style.italic));
            }
            if look[2] {
                document.change_letters(LetterChange::Underline(!style.underline));
            }
        }
    }

    pub fn present(&mut self, from_start: bool) {
        let Some(document) = &mut self.document else { return };
        if !document.has_slide() {
            return;
        }
        document.stop_typing();
        document.finish_change();
        let slide = if from_start { 0 } else { document.slide() };
        self.show = Some(Show::start(&self.ctx, &document.deck, slide));
    }

    fn open_export(&mut self) {
        if let Some(document) = self.document.as_mut().filter(|d| d.has_slide()) {
            document.stop_typing();
            document.finish_change();
            self.dialog = Dialog::ExportSetup(Format::Pdf);
        }
    }

    // ---- First screen ----

    fn welcome_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0, theme::TABLE);
        let corner = UiBuilder::new().max_rect(area.shrink(14.0)).layout(Layout::right_to_left(Align::Min));
        self.language_menu(&mut ui.new_child(corner));
        if self.designs.is_empty() {
            self.designs = examples(t);
        }

        let recent: Vec<PathBuf> =
            self.settings.recent.iter().filter(|path| path.exists()).take(5).cloned().collect();
        let width = 760.0_f32.min(area.width() - 60.0);
        let height = 500.0 + if recent.is_empty() { 0.0 } else { 40.0 + 34.0 * recent.len() as f32 };
        let top = (area.center().y - height / 2.0).max(area.top() + 50.0);
        let sheet = Rect::from_min_max(
            pos2(area.center().x - width / 2.0, top),
            pos2(area.center().x + width / 2.0, area.bottom()),
        );
        let mut next = None;
        let mut ui = ui.new_child(UiBuilder::new().max_rect(sheet).layout(Layout::top_down(Align::Min)));
        ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
            ui.label(RichText::new(t.welcome).font(theme::bold(30.0)).color(theme::INK));
            ui.label(RichText::new(t.welcome_hint).color(theme::INK_SOFT));
            ui.add_space(8.0);
            if self.is_opening {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t.reading);
                });
            } else {
                let button = theme::primary_button(ui, format!("{}  {}", icon::FOLDER_OPEN, t.choose_file));
                if button.on_hover_text("Ctrl+O").clicked() {
                    next = Some(Next::PickFile);
                }
            }
            if !recent.is_empty() {
                ui.add_space(16.0);
                ui.label(RichText::new(t.recent).font(theme::bold(15.0)).color(theme::INK));
                for path in &recent {
                    if recent_file(ui, path) {
                        next = Some(Next::Open(path.clone()));
                    }
                }
            }
            ui.add_space(20.0);
            ui.label(RichText::new(t.start_new).font(theme::bold(15.0)).color(theme::INK));
            ui.add_space(2.0);
            if let Some(design) = self.design_cards(ui) {
                next = Some(Next::New(design));
            }
            ui.add_space(20.0);
        });
        if let Some(next) = next.filter(|_| !self.is_opening) {
            self.go_on(next);
        }
    }

    /// The designs for new presentations, each as a slide.
    fn design_cards(&mut self, ui: &mut egui::Ui) -> Option<usize> {
        const COLUMNS: usize = 3;
        const SPACE: f32 = 18.0;
        let t = self.text();
        let mut chosen = None;
        let width = (ui.available_width() - 14.0 - SPACE * (COLUMNS - 1) as f32) / COLUMNS as f32;
        let picture = vec2(width - 14.0, (width - 14.0) * 9.0 / 16.0);
        ui.spacing_mut().item_spacing = Vec2::splat(SPACE);
        for row in 0..DESIGNS.len().div_ceil(COLUMNS) {
            ui.horizontal(|ui| {
                for index in row * COLUMNS..((row + 1) * COLUMNS).min(DESIGNS.len()) {
                    let size = vec2(width, picture.y + 14.0);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let response = named(response, t.design_names[index]);
                    theme::paint_mount(ui.painter(), rect, 6);
                    let area = Rect::from_min_size(rect.min + vec2(7.0, 7.0), picture);
                    let pixels = (picture.x * ui.pixels_per_point()).round() as u32;
                    let place = Place::Design(index as u32);
                    let deck = &self.designs[index];
                    if let Some(texture) = self.pictures.get(place, deck, 0, pixels, None) {
                        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        ui.painter().image(texture, area, all, Color32::WHITE);
                    }
                    ui.painter().rect_stroke(area, 0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);
                    if response.hovered() || response.has_focus() {
                        let stroke = Stroke::new(2.5, theme::PENCIL);
                        ui.painter().rect_stroke(rect, 6, stroke, StrokeKind::Outside);
                    }
                    if response.clicked() {
                        chosen = Some(index);
                    }
                }
            });
        }
        chosen
    }

    fn language_menu(&mut self, ui: &mut egui::Ui) {
        let label = format!("{}  {}", icon::GLOBE, self.settings.lang.name());
        let mut chosen = self.settings.lang;
        let menu = egui::ComboBox::from_id_salt("language").selected_text(label).width(60.0);
        let menu = menu.show_ui(ui, |ui| {
            for lang in Lang::ALL {
                ui.selectable_value(&mut chosen, lang, lang.name());
            }
        });
        menu.response.on_hover_text(self.text().language);
        if chosen != self.settings.lang {
            self.set_language(chosen);
        }
    }

    // ---- Editor ----

    fn editor(&mut self, ui: &mut egui::Ui) {
        let bar = |x, y| egui::Frame::new().fill(theme::MOUNT).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::top("top").frame(bar(12, 8)).show(ui, |ui| self.top_bar(ui));
        let shade = egui::Frame::new().fill(theme::TABLE).inner_margin(egui::Margin::symmetric(12, 10));
        egui::Panel::left("strip")
            .frame(shade)
            .resizable(false)
            .exact_size(strip::WIDTH)
            .show(ui, |ui| self.strip(ui));
        egui::Panel::right("inspector")
            .frame(bar(14, 12))
            .resizable(false)
            .exact_size(inspector::WIDTH)
            .show(ui, |ui| self.inspector(ui));
        egui::Panel::bottom("controls")
            .frame(bar(12, 6))
            .show(ui, |ui| self.controls(ui));
        if self.settings.shows_notes {
            egui::Panel::bottom("notes")
                .frame(bar(12, 8))
                .show_separator_line(false)
                .resizable(true)
                .size_range(56.0..=320.0)
                .default_size(84.0)
                .show(ui, |ui| self.notes(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::TABLE))
            .show(ui, |ui| self.stage(ui));
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            self.file_menu(ui);
            let Some(document) = &self.document else { return };
            let (is_changed, can_undo, can_redo) =
                (document.is_changed() || document.path.is_none(), document.can_undo(), document.can_redo());
            let button = |symbol| Button::new(RichText::new(symbol).size(17.0)).min_size(vec2(34.0, 32.0));
            let save = ui.add_enabled(is_changed, button(icon::FLOPPY_DISK));
            if named_with(save, t.save, &format!("{}  (Ctrl+S)", t.save)).clicked() {
                self.save_then(Next::Nothing);
            }
            let undo = ui.add_enabled(can_undo, button(icon::ARROW_U_UP_LEFT));
            if named_with(undo, t.undo, &format!("{}  (Ctrl+Z)", t.undo)).clicked()
                && let Some(document) = &mut self.document
            {
                document.undo();
            }
            let redo = ui.add_enabled(can_redo, button(icon::ARROW_U_UP_RIGHT));
            if named_with(redo, t.redo, &format!("{}  (Ctrl+Y)", t.redo)).clicked()
                && let Some(document) = &mut self.document
            {
                document.redo();
            }
            ui.separator();
            self.add_buttons(ui);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let present = theme::primary_button(ui, format!("{}  {}", icon::PLAY, t.present));
                if present.on_hover_text("F5").clicked() {
                    self.present(false);
                }
                let export = Button::new(format!("{}  {}", icon::EXPORT, t.export)).min_size(vec2(0.0, 32.0));
                if ui.add(export).on_hover_text("Ctrl+E").clicked() {
                    self.open_export();
                }
                self.language_menu(ui);
                if self.is_opening {
                    ui.spinner().on_hover_text(t.reading);
                }
            });
        });
    }

    fn file_menu(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let button = Button::new(format!("{}  {}", t.file, icon::CARET_DOWN)).min_size(vec2(0.0, 32.0));
        let mut next = None;
        let (mut save, mut save_as, mut export) = (false, false, false);
        egui::Popup::menu(&ui.add(button)).show(|ui| {
            ui.set_min_width(230.0);
            let item = |ui: &mut egui::Ui, symbol: &str, name: &str, keys: &str| {
                let text = format!("{symbol}   {name}");
                ui.add(Button::new(text).shortcut_text(keys).frame(false)).clicked()
            };
            if item(ui, icon::FILE_PLUS, t.new, "Ctrl+N") {
                next = Some(Next::Welcome);
            }
            if item(ui, icon::FOLDER_OPEN, t.open, "Ctrl+O") {
                next = Some(Next::PickFile);
            }
            save = item(ui, icon::FLOPPY_DISK, t.save, "Ctrl+S");
            save_as = item(ui, icon::FLOPPY_DISK_BACK, t.save_as, "Ctrl+Shift+S");
            export = item(ui, icon::EXPORT, t.export, "Ctrl+E");
            let own = self.document.as_ref().and_then(|d| d.path.as_ref());
            let recent: Vec<&PathBuf> =
                self.settings.recent.iter().filter(|p| Some(*p) != own && p.exists()).take(5).collect();
            if !recent.is_empty() {
                ui.separator();
                ui.label(RichText::new(t.recent).small().color(theme::INK_SOFT));
                for path in recent {
                    let button = Button::new(file_name(path)).frame(false).truncate();
                    if ui.add(button).on_hover_text(path.to_string_lossy()).clicked() {
                        next = Some(Next::Open(path.clone()));
                    }
                }
            }
        });
        if save {
            self.save_then(Next::Nothing);
        }
        if save_as {
            self.save_as(Next::Nothing);
        }
        if export {
            self.open_export();
        }
        if let Some(next) = next {
            self.leave(next);
        }
    }

    fn add_buttons(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let button = |symbol: &str, name: &str| {
            Button::new(format!("{symbol}  {name}")).min_size(vec2(0.0, 32.0))
        };
        if ui.add(button(icon::TEXT_T, t.add_text)).clicked()
            && let Some(document) = &mut self.document
        {
            document.add_text();
        }
        if ui.add(button(icon::IMAGE, t.add_picture)).clicked() {
            self.pick_picture(Purpose::Add);
        }
        let Some(document) = &mut self.document else { return };
        let shape = ui.add(button(icon::SHAPES, t.add_shape));
        egui::Popup::menu(&shape).show(|ui| shape_menu(ui, document, t));
        let table = ui.add(button(icon::TABLE, t.add_table));
        egui::Popup::menu(&table).show(|ui| {
            if let Some((columns, rows)) = table_menu(ui, t) {
                document.add_table(columns, rows);
                ui.close();
            }
        });
    }

    fn strip(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let Some(document) = &mut self.document else { return };
        for action in self.strip.show(ui, document, &mut self.pictures, t) {
            match action {
                strip::Action::Go(slide) => {
                    document.stop_typing();
                    document.go_to(slide);
                    document.select(None);
                }
                strip::Action::Add(layout) => document.add_slide(layout.as_deref()),
                strip::Action::Duplicate => document.duplicate_slide(),
                strip::Action::Delete => document.remove_slide(),
                strip::Action::SetHidden(on) => {
                    document.edit(|deck, slide| deck.set_hidden(slide, on));
                }
                strip::Action::Move { from, to } => document.move_slide(from, to),
            }
        }
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let Some(document) = &mut self.document else { return };
        match self.inspector.show(ui, document, t, self.stage.brush.is_some()) {
            Some(Request::ReplacePicture(id)) => self.pick_picture(Purpose::Replace(id)),
            Some(Request::Play(id)) => self.play(id),
            Some(Request::CopyLook) if self.stage.brush.take().is_none() => {
                self.copy_look();
                self.stage.brush = self.look.clone().map(Box::new);
            }
            Some(Request::CopyLook) | None => {}
        }
    }

    fn stage(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let is_active = matches!(self.dialog, Dialog::None);
        let area = ui.max_rect();
        let Some(document) = &mut self.document else { return };
        // The keyboard is not always with the video, such as after a look at another program.
        if self.player.is_playing() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.player.stop();
        }
        let actions = self.stage.show(ui, document, &mut self.pictures, t, is_active);
        // A click next to a video ends it, so that it never covers a menu.
        if !is_active || ui.input(|i| i.pointer.any_pressed()) {
            self.player.stop();
        }
        if self.player.is_playing() && document.has_slide() {
            let slide = document.deck.id(document.slide());
            self.player.show(ui, slide, document.scene(), self.stage.frame, area);
        }
        for action in actions {
            let Some(document) = &mut self.document else { return };
            match action {
                stage::Action::Go(step) => {
                    let last = document.deck.len().max(1) as i64 - 1;
                    let slide = (document.slide() as i64 + step as i64).clamp(0, last);
                    document.go_to(slide as usize);
                }
                stage::Action::Cut => self.cut(),
                stage::Action::Copy => self.copy(),
                stage::Action::Paste => clipboard::read().into_iter().for_each(|c| self.paste_copied(c)),
                stage::Action::PickPicture(id) => self.pick_picture(Purpose::Fill(id)),
                stage::Action::Play(id) => self.play(id),
            }
        }
    }

    fn notes(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        let Some(document) = self.document.as_mut().filter(|d| d.has_slide()) else { return };
        let slide = document.slide();
        let mut notes = document.deck.notes(slide);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let edit = egui::TextEdit::multiline(&mut notes)
                .id_salt(("notes", document.deck.id(slide)))
                .hint_text(t.notes_hint)
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .desired_rows(3);
            if ui.add(edit).changed() {
                document.change(|deck, slide| deck.set_notes(slide, &notes));
            }
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        let t = self.text();
        ui.horizontal(|ui| {
            let notes = format!("{}  {}", icon::NOTE_PENCIL, t.notes);
            if theme::toggle(ui, self.settings.shows_notes, notes).clicked() {
                self.settings.shows_notes ^= true;
                self.save_settings();
            }
            if let Some(document) = self.document.as_ref().filter(|d| d.has_slide()) {
                let place = format!("{} / {}", document.slide() + 1, document.deck.len());
                ui.add_space(6.0);
                ui.label(RichText::new(place).color(theme::INK_SOFT));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let size = 16.0;
                let larger = ui.button(RichText::new(icon::MAGNIFYING_GLASS_PLUS).size(size));
                if named(larger, t.larger).clicked() {
                    self.stage.zoom_by(1.25);
                }
                if theme::toggle(ui, self.stage.is_fitted(), t.zoom_fit).clicked() {
                    self.stage.show_all();
                }
                let smaller = ui.button(RichText::new(icon::MAGNIFYING_GLASS_MINUS).size(size));
                if named(smaller, t.smaller).clicked() {
                    self.stage.zoom_by(0.8);
                }
            });
        });
    }

    // ---- Above everything else ----

    fn drop_overlay(&self, ui: &egui::Ui) {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop overlay"));
        let painter = ui.ctx().layer_painter(layer);
        let area = ui.max_rect();
        painter.rect_filled(area, 0, theme::MOUNT.gamma_multiply(0.9));
        painter.rect_stroke(area.shrink(10.0), 10, Stroke::new(3.0, theme::PENCIL), StrokeKind::Inside);
        let text = self.text().drop_to_open;
        painter.text(area.center(), Align2::CENTER_CENTER, text, theme::bold(28.0), theme::PENCIL);
    }

    fn show_toast(&mut self, ui: &egui::Ui) {
        let Some(toast) = &self.toast else { return };
        let left = toast.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(left);
        let (symbol, ink, fill) = match toast.is_alert {
            true => (icon::WARNING, theme::ALERT, theme::ALERT_FILL),
            false => (icon::INFO, theme::INK, theme::MOUNT),
        };
        let response = egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Tooltip)
            .sense(Sense::click())
            .anchor(Align2::CENTER_TOP, vec2(0.0, 60.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, ink.gamma_multiply(0.5)))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(16, 11))
                    .shadow(egui::Shadow { offset: [0, 3], blur: 14, spread: 0, color: Color32::from_black_alpha(40) })
                    .show(ui, |ui| {
                        ui.set_max_width(620.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(symbol).size(18.0).color(ink));
                            ui.add(egui::Label::new(RichText::new(&toast.text).color(theme::INK)).wrap());
                        });
                    });
            })
            .response;
        if response.clicked() {
            self.toast = None;
        }
    }

    fn dialogs(&mut self, ui: &egui::Ui) {
        if let Dialog::Exporting(job) = &self.dialog {
            match job.take_outcome() {
                Some(Ok(path)) => self.dialog = Dialog::ExportDone(path),
                Some(Err(Failure::Cancelled)) => self.dialog = Dialog::None,
                Some(Err(Failure::Other(error))) => self.dialog = Dialog::ExportFailed(error),
                None => ui.ctx().request_repaint_after(Duration::from_millis(100)),
            }
        }
        if matches!(self.dialog, Dialog::None) {
            return;
        }
        let t = self.text();
        let frame = egui::Frame::new()
            .fill(theme::MOUNT)
            .stroke(Stroke::new(1.0, theme::LINE))
            .corner_radius(12)
            .inner_margin(24);
        let modal = egui::Modal::new(egui::Id::unique("dialog"))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(90));
        let mut dialog = std::mem::replace(&mut self.dialog, Dialog::None);
        let mut is_closed = false;
        let (mut save, mut give_up, mut place) = (None, None, None);
        let response = modal.show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 12.0;
            match &mut dialog {
                Dialog::None => {}
                Dialog::Unsaved(next) => {
                    ui.heading(t.unsaved_title);
                    let name = self.document.as_ref().map(|d| d.name.as_str()).unwrap_or_default();
                    let text = RichText::new(t.unsaved_body.replace("{name}", name));
                    ui.add(egui::Label::new(text.color(theme::INK_SOFT)).wrap());
                    ui.add_space(4.0);
                    theme::buttons(ui, |ui| {
                        if theme::primary_button(ui, t.save).clicked() {
                            save = Some(next.clone());
                        }
                        if ui.button(t.dont_save).clicked() {
                            give_up = Some(next.clone());
                        }
                        is_closed |= ui.button(t.cancel).clicked();
                    });
                }
                Dialog::ExportSetup(format) => {
                    ui.heading(t.export_title);
                    for (option, name) in Format::ALL.into_iter().zip(t.format_names) {
                        let is_chosen = *format == option;
                        let mark = if is_chosen { icon::RADIO_BUTTON } else { icon::CIRCLE };
                        let edge = if is_chosen { theme::PENCIL } else { theme::LINE };
                        let row = Button::new(format!("{mark}  {name}"))
                            .stroke(Stroke::new(1.5, edge))
                            .right_text("")
                            .min_size(vec2(ui.available_width(), 42.0));
                        if ui.add(row).clicked() {
                            *format = option;
                        }
                    }
                    ui.label(RichText::new(t.hidden_left_out).color(theme::INK_SOFT));
                    ui.add_space(4.0);
                    theme::buttons(ui, |ui| {
                        if theme::primary_button(ui, t.choose_place).clicked() {
                            place = Some(*format);
                        }
                        is_closed |= ui.button(t.cancel).clicked();
                    });
                }
                Dialog::Exporting(job) => {
                    ui.heading(t.exporting);
                    theme::progress_bar(ui, job.progress(), |_| {});
                    theme::buttons(ui, |ui| {
                        if ui.button(t.cancel).clicked() {
                            job.cancel();
                        }
                    });
                }
                Dialog::ExportDone(path) => {
                    ui.heading(format!("{}  {}", icon::CHECK_CIRCLE, t.export_done));
                    let text = RichText::new(path.to_string_lossy()).color(theme::INK_SOFT);
                    ui.add(egui::Label::new(text).wrap());
                    theme::buttons(ui, |ui| {
                        if theme::primary_button(ui, t.open_result).clicked() {
                            let _ = opener::open(&*path);
                        }
                        if ui.button(t.open_folder).clicked() {
                            let _ = opener::reveal(&*path);
                        }
                        is_closed |= ui.button(t.close).clicked();
                    });
                }
                Dialog::ExportFailed(error) => {
                    ui.heading(RichText::new(t.export_failed).color(theme::ALERT));
                    ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        ui.add(egui::Label::new(error.as_str()).selectable(true).wrap());
                    });
                    theme::buttons(ui, |ui| is_closed |= theme::primary_button(ui, t.back).clicked());
                }
            }
        });
        is_closed |= response.should_close() && !matches!(dialog, Dialog::Exporting(_));
        if !is_closed && save.is_none() && give_up.is_none() {
            self.dialog = dialog;
        }
        if let Some(next) = save {
            self.save_then(next);
        }
        if let Some(next) = give_up {
            self.go_on(next);
        }
        if let Some(format) = place {
            self.export(format);
        }
    }

    fn guard_close(&mut self, ui: &egui::Ui) {
        let is_closing = ui.input(|i| i.viewport().close_requested());
        if is_closing && !self.may_close {
            let is_changed = self.document.as_mut().is_some_and(|document| {
                document.stop_typing();
                document.finish_change();
                document.is_changed()
            });
            if is_changed || matches!(self.dialog, Dialog::Exporting(_)) {
                ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
                if matches!(self.dialog, Dialog::None) {
                    self.dialog = Dialog::Unsaved(Next::Close);
                }
            }
        }
    }
}

impl eframe::App for QuickSlides {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.player.set_window(frame);
        self.draw(ui);
    }

    /// Turns keys into what they do with the clipboard. This could happen before they get here, but
    /// not with files.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.copied_files.clear();
        let events = std::mem::take(&mut input.events).into_iter();
        let events = events.filter_map(|event| match clipboard::wish(&event) {
            None => Some(event),
            Some(Wish::Cut) => Some(Event::Cut),
            Some(Wish::Copy) => Some(Event::Copy),
            Some(Wish::Paste) => match clipboard::read()? {
                Copied::Text(text) => Some(Event::Paste(text.replace("\r\n", "\n"))),
                Copied::Picture(picture) => Some(Event::PasteImage(picture.into())),
                Copied::Files(files) => {
                    self.copied_files = files;
                    None
                }
            },
        });
        input.events = events.collect();
    }

    /// Opens links with the program that Windows has for them.
    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        output.platform_output.commands.retain(|command| {
            let egui::OutputCommand::OpenUrl(link) = command else { return true };
            let _ = opener::open(&link.url);
            false
        });
    }
}

// ---- Small parts ----

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A line with a file that was open before. Returns whether it was clicked.
fn recent_file(ui: &mut egui::Ui, path: &Path) -> bool {
    let folder = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let name = RichText::new(format!("{}  {}", icon::PRESENTATION, file_name(path))).color(theme::INK);
    let button = Button::new(name)
        .fill(theme::MOUNT)
        .right_text(RichText::new(crate::store::short_path(&folder, 48)).color(theme::INK_SOFT).small())
        .truncate()
        .min_size(vec2(ui.available_width() - 14.0, 30.0));
    ui.add(button).on_hover_text(path.to_string_lossy()).clicked()
}

/// A slide in each design that says its name.
fn examples(t: &Text) -> Vec<crate::deck::Deck> {
    let designs = DESIGNS.iter().zip(t.design_names);
    let decks = designs.map(|(design, name)| {
        let mut deck = blank::new(design);
        let title = deck.scene(0).shapes.iter().find(|s| s.takes_text()).map(|s| s.id);
        if let Some(shape) = title {
            let target = Target { shape, cell: None };
            deck.change_text(0, target, |body| typing::insert(body, Spot::default(), name));
        }
        deck
    });
    decks.collect()
}

/// The fonts of a presentation that are not on this computer.
fn missing_fonts(deck: &crate::deck::Deck) -> Vec<String> {
    let mut names = BTreeSet::new();
    for slide in 0..deck.len() {
        let scene = deck.scene(slide);
        render::for_each_words(&scene, &mut |words| {
            let pieces = words.paragraphs.iter().flat_map(|p| &p.pieces);
            for piece in pieces.filter(|p| !p.text.trim().is_empty()) {
                names.extend(piece.style.latin.clone());
            }
        });
    }
    names.into_iter().filter(|name| !crate::text::has_font(name)).collect()
}

/// Draws the outline of a shape into a button.
fn paint_shape(painter: &egui::Painter, area: Rect, name: &str, color: Color32) {
    let geometry = shapes::preset(name, &[], area.width() as f64, area.height() as f64);
    for piece in handles::pieces(&geometry) {
        let points = piece.iter().map(|(x, y)| area.min + vec2(*x as f32, *y as f32)).collect();
        painter.add(egui::Shape::line(points, Stroke::new(1.5, color)));
    }
}

fn shape_menu(ui: &mut egui::Ui, document: &mut Document, t: &'static Text) {
    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
    let cell = |ui: &mut egui::Ui, name: &str, size: Vec2| {
        let response = named(ui.add(Button::new("").min_size(vec2(44.0, 40.0)).frame_when_inactive(false)), name);
        (Rect::from_center_size(response.rect.center(), size), response)
    };
    ui.horizontal(|ui| {
        for (tips, name) in t.line_names.into_iter().enumerate() {
            let (area, response) = cell(ui, name, vec2(26.0, 16.0));
            let stroke = Stroke::new(1.5, theme::INK);
            let (from, to) = (area.left_bottom(), area.right_top());
            ui.painter().line_segment([from, to], stroke);
            let tip = |at: egui::Pos2, away: egui::Pos2| {
                let back = (away - at).normalized() * 7.0;
                for angle in [0.5, -0.5] {
                    let side = egui::emath::Rot2::from_angle(angle) * back;
                    ui.painter().line_segment([at, at + side], stroke);
                }
            };
            if tips > 0 {
                tip(to, from);
            }
            if tips > 1 {
                tip(from, to);
            }
            if response.clicked() {
                document.add_line(tips);
                ui.close();
            }
        }
    });
    ui.separator();
    for (row, presets) in SHAPES.chunks(6).enumerate() {
        ui.horizontal(|ui| {
            for (column, preset) in presets.iter().enumerate() {
                let size = match *preset {
                    "upArrow" | "downArrow" | "can" => vec2(16.0, 24.0),
                    "ellipse" | "triangle" | "diamond" | "plus" | "star5" | "heart" | "donut"
                    | "lightningBolt" | "hexagon" => vec2(24.0, 24.0),
                    _ => vec2(28.0, 19.0),
                };
                let (area, response) = cell(ui, t.shape_names[row * 6 + column], size);
                paint_shape(ui.painter(), area, preset, theme::INK);
                if response.clicked() {
                    document.add_shape(preset);
                    ui.close();
                }
            }
        });
    }
}

/// A grid to choose the size of a new table from. Returns columns and rows after a click.
fn table_menu(ui: &mut egui::Ui, t: &'static Text) -> Option<(usize, usize)> {
    const CELL: f32 = 24.0;
    let size = vec2(TABLE.0 as f32, TABLE.1 as f32) * CELL;
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t.add_table));
    let at = response.hover_pos().or(response.interact_pointer_pos());
    let chosen = at.map(|at| {
        let place = (at - area.min) / CELL;
        let count = |v: f32, most: usize| (v.floor().max(0.0) as usize + 1).min(most);
        (count(place.x, TABLE.0), count(place.y, TABLE.1))
    });
    for x in 0..TABLE.0 {
        for y in 0..TABLE.1 {
            let corner = area.min + vec2(x as f32, y as f32) * CELL;
            let rect = Rect::from_min_size(corner, Vec2::splat(CELL)).shrink(1.5);
            let is_in = chosen.is_some_and(|(columns, rows)| x < columns && y < rows);
            let (fill, edge) = match is_in {
                true => (theme::PENCIL_WASH, theme::PENCIL),
                false => (Color32::WHITE, theme::LINE),
            };
            ui.painter().rect(rect, 2, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
        }
    }
    let (columns, rows) = chosen.unwrap_or((0, 0));
    let size = t.table_size.replace("{columns}", &columns.to_string()).replace("{rows}", &rows.to_string());
    ui.label(RichText::new(if chosen.is_some() { size } else { t.add_table.to_owned() }).color(theme::INK_SOFT));
    chosen.filter(|_| response.clicked())
}

/// The picture for the title bar and the taskbar.
pub fn icon(size: u32) -> egui::IconData {
    let pixels = crate::icon::draw(size);
    egui::IconData { rgba: pixels, width: size, height: size }
}
