//! Drives the real window contents with simulated mouse and keyboard, off screen.
//! Set QUICKSLIDES_SHOTS to a folder to also save screenshots.

mod common;

use common::{add_video, film, folder, frame, picture, two_colors};
use eframe::egui::{
    CursorIcon, Event, ImeEvent, Key, Modifiers, OutputCommand, PointerButton, Pos2, Role, Vec2, pos2,
    vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use quickslides::app::QuickSlides;
use quickslides::colors::Color;
use quickslides::document::Document;
use quickslides::edit::{LineChange, Target};
use quickslides::export::Format;
use quickslides::lang::Lang;
use quickslides::scene::{Body, Frame};
use quickslides::store::Store;
use quickslides::style::Fill;
use quickslides::typing::LetterChange;
use quickslides::words::{Align, Bullet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SIZE: Vec2 = vec2(1360.0, 860.0);

struct Window {
    harness: Harness<'static, Option<QuickSlides>>,
    dir: PathBuf,
}

impl Window {
    fn open(name: &str) -> Window {
        let dir = folder(name);
        let store_dir = dir.clone();
        let mut harness = Harness::builder().with_size(SIZE).with_render_cursor(false).wgpu().build_ui_state(
            move |ui, app: &mut Option<QuickSlides>| match app {
                Some(app) => app.draw(ui),
                // Fonts take effect on the next frame, so draw nothing on the first one.
                None => *app = Some(QuickSlides::new(ui.ctx(), Some(Store::new(store_dir.clone())))),
            },
            None,
        );
        harness.run_steps(3);
        Window { harness, dir }
    }

    /// A window with a new presentation in the first design.
    fn with_new(name: &str) -> Window {
        let mut window = Window::open(name);
        window.click("White");
        window
    }

    fn app(&mut self) -> &mut QuickSlides {
        self.harness.state_mut().as_mut().unwrap()
    }

    fn document(&mut self) -> &mut Document {
        self.app().document_mut().expect("a presentation is open")
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&mut Window) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(50), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(10));
            self.harness.step();
        }
        self.harness.run_steps(2);
    }

    fn settle(&mut self) {
        self.harness.run_steps(2);
        self.wait_for("pictures", |w| w.app().is_idle());
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.run_steps(3);
    }

    fn click(&mut self, name: &str) {
        self.harness.get_by_label(name).click();
        self.harness.run_steps(3);
    }

    /// The same for buttons whose names begin with an icon.
    fn press(&mut self, name: &str) {
        let ending = format!("  {name}");
        let is_it = |label: String| label == name || label.ends_with(&ending);
        {
            let mut all = self.harness.get_all_by_role(Role::Button);
            let found = all.find(|b| b.accesskit_node().label().is_some_and(is_it));
            found.unwrap_or_else(|| panic!("no button {name}")).click();
        }
        self.harness.run_steps(3);
    }

    /// The first field for a number with this name.
    fn click_field(&mut self, name: &str) {
        {
            let mut all = self.harness.get_all_by_role(Role::SpinButton);
            let found = all.find(|f| f.accesskit_node().label().is_some_and(|label| label == name));
            found.unwrap_or_else(|| panic!("no field {name}")).click();
        }
        self.harness.run_steps(3);
    }

    fn write(&mut self, text: &str) {
        self.harness.event(Event::Text(text.to_owned()));
        self.harness.run_steps(2);
    }

    fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        let button = PointerButton::Primary;
        self.harness.event(Event::PointerButton { pos, button, pressed, modifiers });
        self.harness.step();
    }

    /// A place on the slide, in points, as a place in the window.
    fn at(&mut self, (x, y): (f64, f64)) -> Pos2 {
        let frame = self.app().frame();
        let width = self.document().deck.size.0;
        frame.min + vec2(x as f32, y as f32) * (frame.width() / width as f32)
    }

    fn click_at(&mut self, point: (f64, f64)) {
        let at = self.at(point);
        self.click_pos(at);
    }

    fn click_pos(&mut self, at: Pos2) {
        // Far enough apart that two clicks in a row are not a double click.
        self.harness.run_steps(30);
        self.harness.hover_at(at);
        self.harness.step();
        self.button(at, true, Modifiers::NONE);
        self.button(at, false, Modifiers::NONE);
        self.harness.run_steps(3);
    }

    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        let (from, to) = (self.at(from), self.at(to));
        self.drag_pos(from, to, Modifiers::NONE);
    }

    fn drag_pos(&mut self, from: Pos2, to: Pos2, modifiers: Modifiers) {
        self.harness.run_steps(30);
        self.harness.hover_at(from);
        self.harness.step();
        self.button(from, true, modifiers);
        for share in [0.3, 0.7, 1.0] {
            self.harness.hover_at(from + (to - from) * share);
            self.harness.step();
        }
        self.button(to, false, modifiers);
        self.harness.run_steps(3);
    }

    /// The color at a place of the window, with the mouse somewhere.
    fn color(&mut self, mouse: Pos2, at: Pos2) -> [u8; 3] {
        self.harness.hover_at(mouse);
        self.settle();
        let image = self.harness.render().expect("the window can be drawn");
        let at = at * self.harness.ctx.pixels_per_point();
        let [r, g, b, _] = image.get_pixel(at.x as u32, at.y as u32).0;
        [r, g, b]
    }

    fn selected(&mut self) -> quickslides::scene::Shape {
        self.document().single().expect("one thing is selected").clone()
    }

    fn place(&mut self) -> Frame {
        self.document().places()[0].1
    }

    /// The text of the selected shape.
    fn text(&mut self) -> String {
        self.selected().words.map(|words| words.text()).unwrap_or_default()
    }

    fn shot(&mut self, name: &str) {
        if let Some(dir) = std::env::var_os("QUICKSLIDES_SHOTS") {
            self.settle();
            let image = self.harness.render().expect("the window can be drawn");
            image.save(Path::new(&dir).join(name).with_extension("png")).unwrap();
        }
    }
}

#[test]
fn a_first_presentation() {
    let mut w = Window::open("first");
    w.shot("welcome");
    w.click("Harbor");
    // Empty places take text after one click.
    w.click_at((480.0, 250.0));
    w.write("Quick");
    w.write(" Slides");
    assert_eq!(w.text(), "Quick Slides");
    w.key(Modifiers::NONE, Key::Escape);
    w.key(Modifiers::NONE, Key::Escape);
    w.shot("title");

    w.press("New slide");
    assert_eq!(w.document().deck.len(), 2);
    w.click_at((480.0, 60.0));
    w.write("Why another one?");
    w.click_at((480.0, 300.0));
    w.write("Free and open");
    w.key(Modifiers::NONE, Key::Enter);
    w.write("Easy to use");
    w.key(Modifiers::NONE, Key::Enter);
    w.key(Modifiers::NONE, Key::Tab);
    w.write("One window");
    let shape = w.selected();
    let paragraphs = shape.words.unwrap().paragraphs;
    assert_eq!(paragraphs.iter().map(|p| p.level).collect::<Vec<_>>(), [0, 0, 1]);
    w.shot("typing");
}

#[test]
fn shapes_are_moved_and_changed() {
    let mut w = Window::with_new("shapes");
    w.press("New slide");
    w.press("Shape");
    w.shot("shape_menu");
    w.click("Rounded rectangle");
    let before = w.place();
    let (x, y) = before.center();
    w.drag((x, y), (x + 100.0, y + 90.0));
    let after = w.place();
    assert!((after.x - before.x - 100.0).abs() < 8.0, "{after:?}");
    assert!((after.y - before.y - 90.0).abs() < 8.0, "{after:?}");

    // The corner at the bottom right.
    let corner = (after.x + after.w, after.y + after.h);
    w.drag(corner, (corner.0 + 60.0, corner.1 + 30.0));
    let larger = w.place();
    assert!((larger.w - after.w - 60.0).abs() < 8.0, "{larger:?}");
    assert!((larger.x - after.x).abs() < 0.1);

    // The handle above it turns it.
    let top = (larger.center().0, larger.y - 26.0 * 960.0 / w.app().frame().width() as f64);
    w.drag(top, (larger.x + larger.w + 200.0, larger.center().1));
    assert!((w.place().turn - 90.0).abs() < 1.0, "{:?}", w.place());
    w.shot("shape");

    w.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(w.place().turn, 0.0);
    w.key(Modifiers::COMMAND, Key::Z);
    assert!((w.place().w - after.w).abs() < 0.1);
    w.key(Modifiers::COMMAND, Key::Y);
    assert!((w.place().w - larger.w).abs() < 0.1);

    // Typing goes into a shape without further ado.
    w.write("Hello");
    assert_eq!(w.text(), "Hello");
    w.key(Modifiers::NONE, Key::Escape);
    w.key(Modifiers::NONE, Key::Delete);
    assert!(w.document().selected().is_empty());
}

#[test]
fn text_is_edited_in_place() {
    let mut w = Window::with_new("text");
    w.press("Text");
    w.write("one two three");
    w.key(Modifiers::CTRL, Key::ArrowLeft);
    w.key(Modifiers::CTRL | Modifiers::SHIFT, Key::ArrowLeft);
    w.click("Bold");
    let words = w.selected().words.unwrap();
    let bold: String =
        words.paragraphs[0].pieces.iter().filter(|p| p.style.bold).map(|p| p.text.as_str()).collect();
    assert_eq!(bold, "two ");
    w.write("2 ");
    assert_eq!(w.text(), "one 2 three");
    w.key(Modifiers::NONE, Key::Backspace);
    w.key(Modifiers::NONE, Key::Backspace);
    assert_eq!(w.text(), "one three");
    w.key(Modifiers::COMMAND, Key::A);
    w.click("Center");
    assert_eq!(w.selected().words.unwrap().paragraphs[0].align, Align::Center);
    w.click("Bullets");
    assert!(matches!(w.selected().words.unwrap().paragraphs[0].bullet, Bullet::Sign(_)));
    w.shot("text");
}

#[test]
fn deleting_at_the_start_of_a_wrapped_line_takes_one_letter() {
    let mut w = Window::with_new("wrapped");
    w.press("New slide");
    w.click_at((480.0, 300.0));
    let long: Vec<char> = "\u{4E2D}\u{6587}\u{6BB5}\u{843D}".repeat(15).chars().collect();
    let text = |without: Option<usize>| {
        let letters = long.iter().enumerate().filter(|(index, _)| Some(*index) != without);
        format!("one\n{}", letters.map(|(_, letter)| letter).collect::<String>())
    };
    w.write("one");
    w.key(Modifiers::NONE, Key::Enter);
    w.write(&long.iter().collect::<String>());
    // From the end to the start, so also at the start of every line.
    for index in (0..long.len()).rev() {
        w.key(Modifiers::NONE, Key::Backspace);
        assert_eq!(w.text(), text(Some(index)));
        w.write(&long[index].to_string());
        assert_eq!(w.text(), text(None));
        w.key(Modifiers::NONE, Key::ArrowLeft);
        w.key(Modifiers::NONE, Key::Delete);
        assert_eq!(w.text(), text(Some(index)));
        w.write(&long[index].to_string());
        w.key(Modifiers::NONE, Key::ArrowLeft);
    }
}

#[test]
fn chinese_is_typed_with_an_input_method() {
    let mut w = Window::with_new("chinese");
    w.app().set_language(Lang::TraditionalChinese);
    w.click_at((480.0, 250.0));
    let preedit = |text: &str| {
        Event::Ime(ImeEvent::Preedit { text: text.to_owned(), active_range_chars: None })
    };
    w.harness.event(preedit("\u{3107}\u{3127}"));
    w.harness.run_steps(2);
    assert_eq!(w.text(), "\u{3107}\u{3127}");
    w.harness.event(preedit("\u{7C21}\u{5831}"));
    w.harness.run_steps(2);
    assert_eq!(w.text(), "\u{7C21}\u{5831}");
    w.shot("chinese");
    w.harness.event(Event::Ime(ImeEvent::Commit("\u{7C21}\u{5831}".to_owned())));
    w.harness.run_steps(2);
    w.write("!");
    assert_eq!(w.text(), "\u{7C21}\u{5831}!");
    // Giving up a word leaves nothing behind.
    w.harness.event(preedit("\u{3107}"));
    w.harness.run_steps(2);
    w.harness.event(preedit(""));
    w.harness.run_steps(2);
    assert_eq!(w.text(), "\u{7C21}\u{5831}!");
}

#[test]
fn tables_are_filled_with_tab() {
    let mut w = Window::with_new("tables");
    w.press("New slide");
    w.press("Table");
    let grid = w.harness.get_by_role_and_label(Role::Button, "Table").rect();
    w.click_pos(grid.min + vec2(2.5, 1.5) * 24.0);
    w.shot("table_new");
    w.key(Modifiers::NONE, Key::Enter);
    for text in ["Fruit", "Price", "Stock", "Apple", "3", "120"] {
        w.write(text);
        w.key(Modifiers::NONE, Key::Tab);
    }
    let cells = |w: &mut Window| match w.selected().body {
        Body::Table(table) => {
            let texts = |r: &quickslides::table::Row| r.cells.iter().map(|c| c.words.text()).collect();
            table.rows.iter().map(texts).collect::<Vec<Vec<String>>>()
        }
        _ => panic!("no table"),
    };
    // Tab in the last cell adds a row.
    assert_eq!(cells(&mut w), [["Fruit", "Price", "Stock"], ["Apple", "3", "120"], ["", "", ""]]);
    w.shot("table");
    w.click("Column: Add one after");
    assert_eq!(cells(&mut w)[0].len(), 4);
    w.click("Row: Delete");
    assert_eq!(cells(&mut w).len(), 2);
}

#[test]
fn slides_are_put_in_order() {
    let mut w = Window::with_new("order");
    for _ in 0..3 {
        w.press("New slide");
    }
    let ids = |w: &mut Window| {
        let deck = &w.document().deck;
        (0..deck.len()).map(|i| deck.id(i)).collect::<Vec<_>>()
    };
    let before = ids(&mut w);
    w.settle();
    let middle = |w: &Window, name: &str| w.harness.get_by_label(name).rect().center();
    let (from, to) = (middle(&w, "Slide 1"), middle(&w, "Slide 3") + vec2(0.0, 30.0));
    w.drag_pos(from, to, Modifiers::NONE);
    assert_eq!(ids(&mut w), [before[1], before[2], before[0], before[3]]);
    assert_eq!(w.document().slide(), 2);

    w.harness.get_by_label("Slide 2").click_secondary();
    w.harness.run_steps(3);
    w.shot("slide_menu");
    w.press("Hide when presenting");
    assert!(w.document().deck.is_hidden(1));
    w.key(Modifiers::COMMAND, Key::Z);
    assert!(!w.document().deck.is_hidden(1));
}

#[test]
fn things_are_copied_and_grouped() {
    let mut w = Window::with_new("copies");
    w.press("New slide");
    for name in ["Ellipse", "Star"] {
        w.press("Shape");
        w.click(name);
    }
    let star = w.selected().id;
    w.harness.event(Event::Copy);
    w.harness.run_steps(2);
    let copied = w.harness.output().platform_output.commands.iter().find_map(|command| match command {
        eframe::egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    let text = copied.unwrap_or_else(|| w.document().single().unwrap().name.clone());
    w.harness.event(Event::Paste(text));
    w.harness.run_steps(2);
    assert_ne!(w.selected().id, star);
    let count = |w: &mut Window| w.document().scene().shapes.iter().filter(|s| !s.is_fixed).count();
    let all = count(&mut w);

    w.key(Modifiers::COMMAND, Key::A);
    assert_eq!(w.document().selected().len(), all);
    w.key(Modifiers::COMMAND, Key::G);
    assert!(matches!(w.selected().body, Body::Group(_)));
    // The three things are one now, and the two empty places stay on their own.
    assert_eq!((all, count(&mut w)), (5, 3));
    w.shot("group");
    w.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::G);
    assert_eq!(w.document().selected().len(), 3);

    // Any other text becomes a text box.
    w.key(Modifiers::NONE, Key::Escape);
    w.harness.event(Event::Paste("From elsewhere".to_owned()));
    w.harness.run_steps(2);
    assert_eq!(w.text(), "From elsewhere");
}

#[test]
fn presenting_skips_hidden_slides() {
    let mut w = Window::with_new("present");
    w.press("New slide");
    w.press("New slide");
    w.document().edit(|deck, _| deck.set_hidden(1, true));
    w.key(Modifiers::NONE, Key::F5);
    w.settle();
    w.shot("show");
    w.key(Modifiers::NONE, Key::ArrowRight);
    w.key(Modifiers::NONE, Key::Escape);
    assert_eq!(w.document().slide(), 2);
}

#[test]
fn files_are_saved_and_exported() {
    let mut w = Window::with_new("files");
    w.click_at((480.0, 250.0));
    w.write("Saved");
    w.key(Modifiers::NONE, Key::Escape);
    let deck = w.document().deck.clone();
    let path = w.dir.join("talk.pptx");
    std::fs::write(&path, deck.package.write().unwrap()).unwrap();

    w.app().open(path.clone());
    w.wait_for("the file", |w| w.document().path.is_some());
    assert!(!w.document().is_changed());
    // The first click chooses the title, and the second one goes into its text.
    w.click_at((480.0, 250.0));
    w.click_at((480.0, 250.0));
    w.key(Modifiers::COMMAND, Key::A);
    w.write("Changed");
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.document().is_changed());
    w.key(Modifiers::COMMAND, Key::S);
    assert!(!w.document().is_changed());
    w.shot("saved");
    let saved = quickslides::open::read(&path).expect("the file can be opened").deck;
    let texts: Vec<String> =
        saved.scene(0).shapes.iter().filter_map(|s| s.words.as_ref()).map(|w| w.text()).collect();
    assert!(texts.contains(&"Changed".to_owned()), "{texts:?}");

    // Undo still works, and the file then differs again.
    w.key(Modifiers::COMMAND, Key::Z);
    assert!(w.document().is_changed());

    let pdf = w.dir.join("talk.pdf");
    w.app().export_to(Format::Pdf, pdf.clone());
    w.wait_for("the PDF", |_| pdf.exists());
    w.harness.run_steps(5);
    w.shot("exported");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));
    w.key(Modifiers::NONE, Key::Escape);
    w.key(Modifiers::COMMAND, Key::E);
    w.click_pos(pos2(680.0, 491.0));
    w.shot("export-online");
}

#[test]
fn changes_are_not_lost_by_accident() {
    let mut w = Window::with_new("guard");
    w.press("New slide");
    w.key(Modifiers::COMMAND, Key::N);
    w.shot("unsaved");
    w.press("Cancel");
    assert_eq!(w.document().deck.len(), 2);
    w.key(Modifiers::COMMAND, Key::N);
    w.press("Don't save");
    assert!(w.app().document().is_none());
}

#[test]
fn the_panel_changes_what_is_selected() {
    let mut w = Window::with_new("panel");
    w.shot("panel_slide");
    w.press("New slide");
    w.press("Shape");
    w.click("Cloud");
    w.press("Fill");
    w.shot("colors");
    w.click("#E4572E");
    assert_eq!(w.selected().fill.color().unwrap().hex(), "E4572E");
    w.press("Outline");
    w.press("None");
    assert!(w.selected().line.is_none_or(|line| line.fill == Fill::None));
    w.click("To the back");
    let id = w.selected().id;
    let shapes = w.document().scene().shapes.clone();
    assert_eq!(shapes.iter().find(|s| !s.is_fixed).unwrap().id, id);
    w.shot("panel_shape");
}

#[test]
fn a_look_at_something_does_not_change_it() {
    let mut w = Window::with_new("look_only");
    w.press("New slide");
    w.document().add_picture(&picture(200, 200), None, None);
    let id = w.selected().id;
    // Someone has moved the picture out of its frame, so there is nothing to see. The outline is
    // thicker than what can be chosen here.
    let crop = [1.31334, -0.0283, -1.31334, 0.0283];
    let before = w.document().edit(|deck, slide| {
        deck.set_crop(slide, id, crop);
        deck.set_line(slide, id, LineChange::Color(Some(Color::BLACK)));
        deck.set_line(slide, id, LineChange::Width(150.0));
        deck.set_frame(slide, id, Frame { x: 500.0, y: 200.0, w: 180.0, h: 180.0, ..Frame::default() });
        deck.clone()
    });
    w.document().mark_saved(before);
    w.document().select(None);
    w.click_at((590.0, 290.0));
    assert_eq!(w.selected().id, id);
    // Everything has room in the panel.
    let heading = w.harness.get_by_label("Size and place").rect();
    assert!(heading.left() > SIZE.x - quickslides::inspector::WIDTH, "{heading:?}");
    w.shot("look_only");
    // Going through the fields without typing anything.
    for name in ["Left", "Right", "Width", "From left", "Angle"] {
        w.click_field(name);
        w.key(Modifiers::NONE, Key::Enter);
    }
    assert!(!w.document().is_changed());
    assert_eq!(crop_of(&mut w), crop);

    // The other sides stay as they are when one is changed.
    w.click_field("Top");
    w.write("10");
    w.key(Modifiers::NONE, Key::Enter);
    assert_eq!(crop_of(&mut w), [crop[0], 0.1, crop[2], crop[3]]);
    w.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(crop_of(&mut w), crop);

    // All of it comes back, where the picture has been all the time.
    w.press("Show all of it");
    assert_eq!(crop_of(&mut w), [0.0; 4]);
    let place = w.place();
    assert!((place.x - (500.0 - 1.31334 * 180.0)).abs() < 0.1 && (place.w - 180.0).abs() < 0.1, "{place:?}");
    w.shot("whole_picture");
}

fn crop_of(w: &mut Window) -> [f64; 4] {
    let Body::Picture(picture, _) = w.selected().body else { panic!("not a picture") };
    picture.crop
}

#[test]
fn pictures_move_on_the_slide_and_while_presenting() {
    let mut w = Window::with_new("moving");
    w.press("New slide");
    w.document().add_picture(&film(&[[250, 0, 0], [0, 0, 250]]), None, None);
    let id = w.selected().id;
    let place = frame(300.0, 300.0, 200.0, 100.0);
    w.document().edit(|deck, slide| deck.set_frame(slide, id, place));
    w.document().select(None);
    let at = w.at(place.center());
    watch(&mut w, at);
    w.key(Modifiers::SHIFT, Key::F5);
    let scale = SIZE.x / 960.0;
    let at = pos2(400.0 * scale, (SIZE.y - 540.0 * scale) / 2.0 + 350.0 * scale);
    watch(&mut w, at);
}

/// There is no real window in the tests, so videos open in the browser instead.
#[test]
fn videos_play_after_a_click() {
    const ADDRESS: &str = "https://youtu.be/test_window";
    quickslides::media::add_cover("test_window", two_colors(160, 90, [[200, 30, 30]; 2]).bytes);
    let mut w = Window::with_new("video");
    w.press("New slide");
    let place = frame(300.0, 200.0, 320.0, 180.0);
    w.document().edit(|deck, slide| add_video(deck, slide, ADDRESS, place));
    w.settle();
    let opens = |w: &mut Window, click: &mut dyn FnMut(&mut Window)| {
        click(w);
        let commands = &w.harness.output().platform_output.commands;
        commands.iter().any(|c| matches!(c, OutputCommand::OpenUrl(url) if url.url == ADDRESS))
    };
    let at = w.at(place.center());
    let mut click = |w: &mut Window| {
        w.button(at, true, Modifiers::NONE);
        w.button(at, false, Modifiers::NONE);
    };
    // Time goes fast in the tests. The first click only selects it.
    w.harness.ctx.options_mut(|options| options.input_options.max_double_click_delay = 2.0);
    assert!(!opens(&mut w, &mut click));
    assert!(opens(&mut w, &mut click));
    w.harness.run_steps(2);
    w.shot("video");
    let play = |w: &mut Window| {
        w.harness.get_by_label_contains("  Play").click();
        w.harness.step();
    };
    assert!(opens(&mut w, &mut { play }));

    w.key(Modifiers::SHIFT, Key::F5);
    w.settle();
    let scale = SIZE.x / 960.0;
    let (x, y) = place.center();
    let at = pos2(x as f32 * scale, (SIZE.y - 540.0 * scale) / 2.0 + y as f32 * scale);
    w.harness.hover_at(at);
    w.harness.run_steps(2);
    assert_eq!(w.harness.output().platform_output.cursor_icon, CursorIcon::PointingHand);
    let mut click = |w: &mut Window| {
        w.button(at, true, Modifiers::NONE);
        w.button(at, false, Modifiers::NONE);
    };
    assert!(opens(&mut w, &mut click));
    // The slide is still there.
    w.key(Modifiers::NONE, Key::Escape);
    assert_eq!(w.document().slide(), 1);
}

/// Waits until a place has been red and blue, and red again.
fn watch(w: &mut Window, at: Pos2) {
    for channel in [0, 2, 0] {
        w.wait_for("the next color", |w| {
            let image = w.harness.render().expect("the window can be drawn");
            image.get_pixel(at.x as u32, at.y as u32).0[channel] > 200
                && image.get_pixel(at.x as u32, at.y as u32).0[2 - channel] < 50
        });
    }
}

#[test]
fn the_language_can_be_changed() {
    let mut w = Window::open("language");
    w.app().set_language(Lang::TraditionalChinese);
    w.harness.run_steps(3);
    w.shot("welcome_chinese");
    let name = Lang::TraditionalChinese.text().design_names[4];
    w.click(name);
    w.press(Lang::TraditionalChinese.text().new_slide);
    w.shot("chinese_editor");
    // The choice is remembered.
    assert_eq!(Store::new(w.dir.clone()).load().lang, Lang::TraditionalChinese);
}

#[test]
fn a_click_on_its_frame_selects_a_text_box() {
    let mut w = Window::with_new("frame");
    w.press("New slide");
    w.press("Text");
    let (text, place) = (w.selected().id, w.place());
    // Between the handles, where only the frame is.
    let sides = [(place.x + place.w * 0.25, place.y), (place.x + place.w * 0.7, place.y + place.h)];
    let is_typing = |w: &mut Window| w.document().typing().is_some();
    for side in sides {
        // From typing in it, and again, as this must not begin to type.
        w.document().start_typing(Target { shape: text, cell: None }, None);
        assert!(is_typing(&mut w));
        for _ in 0..2 {
            w.click_at(side);
            assert!(!is_typing(&mut w));
            assert_eq!(w.document().selected(), [text]);
        }
        w.shot("frame_selected");
        // The frame of dashes is there before anything is selected, too. It is thin, so that a
        // click close to it is enough.
        let above = if side.1 > place.y { 4.0 } else { -4.0 };
        for off in [0.0, above] {
            w.document().select(None);
            w.click_at((side.0, side.1 + off));
            assert!(!is_typing(&mut w));
            assert_eq!(w.document().selected(), [text], "{side:?} {off}");
        }
    }
    // Inside of it, typing goes on as before.
    w.click_at(place.center());
    assert!(is_typing(&mut w));
    w.write("Hello");
    assert_eq!(w.text(), "Hello");
    w.click_at(sides[0]);
    assert!(!is_typing(&mut w));
    w.key(Modifiers::NONE, Key::Delete);
    assert!(w.document().scene().shape(text).is_none());
}

#[test]
fn videos_can_be_reached_behind_text() {
    quickslides::media::add_cover("test_behind", two_colors(160, 90, [[200, 30, 30]; 2]).bytes);
    let mut w = Window::with_new("video_behind");
    w.press("New slide");
    let place = frame(300.0, 200.0, 320.0, 180.0);
    w.document().edit(|deck, slide| add_video(deck, slide, "https://youtu.be/test_behind", place));
    let video = w.document().scene().media()[0].0.id;
    // A text box over all of the video, with a word at its left side.
    w.press("Text");
    let text = w.selected().id;
    w.write("Word");
    let wide = frame(100.0, 210.0, 700.0, 160.0);
    w.document().edit(|deck, slide| deck.set_frame(slide, text, wide));
    let click = |w: &mut Window, at: (f64, f64)| {
        w.document().select(None);
        w.click_at(at);
        w.selected().id
    };
    assert_eq!(click(&mut w, place.center()), video);
    assert_eq!(click(&mut w, (120.0, 225.0)), text);
    // Where there is no video, the whole box is for the text.
    assert_eq!(click(&mut w, (700.0, 300.0)), text);
    // What is selected stays so, to be moved by any part of it.
    w.drag(place.center(), (place.center().0 + 100.0, place.center().1));
    assert_eq!(w.selected().id, text);
    assert!((w.place().x - 200.0).abs() < 8.0, "{:?}", w.place());
    // Something that can be seen does hide the video, and so does a new text box.
    w.document().add_shape("rect");
    let above = w.selected().id;
    w.document().edit(|deck, slide| deck.set_frame(slide, above, place));
    assert_eq!(click(&mut w, place.center()), above);
    w.document().select(Some(above));
    w.document().delete();
    w.press("Text");
    let new = w.selected().id;
    w.document().edit(|deck, slide| deck.set_frame(slide, new, place));
    assert_eq!(click(&mut w, place.center()), new);
}

#[test]
fn new_text_lies_in_front_of_everything() {
    let mut w = Window::with_new("front");
    w.press("New slide");
    // Something large that covers the whole slide, below the new text.
    w.document().add_shape("rect");
    let below = w.selected().id;
    w.document().edit(|deck, slide| {
        deck.set_frame(slide, below, Frame { x: 0.0, y: 0.0, w: 960.0, h: 540.0, ..Frame::default() });
    });
    w.press("Text");
    let text = w.selected().id;
    assert_ne!(text, below);
    assert_eq!(w.document().scene().shapes.last().unwrap().id, text);
    let old = w.place();

    // Even before anything is typed, its sides and its frame belong to it.
    let right = (old.x + old.w, old.center().1);
    w.drag(right, (right.0 - 120.0, right.1));
    assert_eq!(w.selected().id, text);
    assert!((w.place().w - old.w + 120.0).abs() < 8.0, "{:?}", w.place());
    let bottom = (w.place().center().0, old.y + old.h);
    w.drag(bottom, (bottom.0, bottom.1 + 90.0));
    let high = w.place();
    assert!((high.h - old.h - 90.0).abs() < 8.0, "{high:?}");
    w.drag((high.x + 60.0, high.y), (high.x + 100.0, high.y + 50.0));
    let moved = w.place();
    assert_eq!((w.selected().id, moved.h), (text, high.h));
    assert!((moved.x - high.x - 40.0).abs() < 8.0, "{moved:?}");

    // It can also be chosen again.
    w.key(Modifiers::NONE, Key::Escape);
    w.key(Modifiers::NONE, Key::Escape);
    assert!(w.document().selected().is_empty());
    w.shot("empty_text_box");
    w.click_at(moved.center());
    assert_eq!(w.selected().id, text);
    // What is moved to the back can no longer be reached there, and the other way around.
    w.click("To the back");
    w.key(Modifiers::NONE, Key::Escape);
    w.click_at(moved.center());
    assert_eq!(w.selected().id, below);
}

#[test]
fn handles_show_that_they_can_be_pulled() {
    let mut w = Window::with_new("handles");
    w.press("New slide");
    w.press("Shape");
    w.click("Rounded rectangle");
    let place = w.place();
    let corner = w.at((place.x + place.w, place.y + place.h));
    let top = w.at((place.center().0, place.y)) - vec2(0.0, 26.0);
    // Filled with the color of the frame while the mouse is there, and white otherwise.
    let away = pos2(corner.x + 150.0, corner.y + 60.0);
    let pencil = [0xC2, 0x33, 0x22];
    assert_eq!(w.color(away, corner), [255, 255, 255]);
    assert_eq!(w.color(corner, corner), pencil);
    assert_eq!(w.color(away, top), [255, 255, 255]);
    // The arrow for turning is bent around the dot.
    assert_eq!(w.color(top, top), pencil);
    assert_eq!(w.color(top, top - vec2(0.0, 13.5)), [0x1E, 0x23, 0x28]);
    assert_eq!(w.harness.output().platform_output.cursor_icon, CursorIcon::None);
    w.shot("turn");
    w.harness.hover_at(corner);
    w.harness.run_steps(2);
    assert_eq!(w.harness.output().platform_output.cursor_icon, CursorIcon::ResizeNwSe);
    w.shot("handle");
}

#[test]
fn looks_are_copied_to_other_text() {
    let mut w = Window::with_new("looks");
    w.press("New slide");
    let add = |w: &mut Window, text: &str, y: f64| {
        w.document().add_text();
        w.document().insert(text);
        w.document().stop_typing();
        let id = w.selected().id;
        w.document().edit(|deck, slide| {
            deck.set_frame(slide, id, Frame { x: 100.0, y, w: 500.0, h: 40.0, ..Frame::default() });
        });
        id
    };
    let ids = [("colorful", 60.0), ("one two", 180.0), ("three", 300.0)].map(|(text, y)| add(&mut w, text, y));
    w.document().select(Some(ids[0]));
    w.document().change_letters(LetterChange::Bold(true));
    w.document().change_letters(LetterChange::Size(40.0));
    w.harness.run_steps(2);
    let look = |w: &mut Window, id: u32| {
        let words = w.document().scene().shape(id).unwrap().words.clone().unwrap();
        let pieces = words.paragraphs[0].pieces.iter();
        pieces.map(|p| (p.text.clone(), p.style.bold, p.style.size)).collect::<Vec<_>>()
    };

    // With the brush, across some letters.
    w.click("Copy the look");
    let place = w.document().scene().place(ids[1]).unwrap();
    let y = place.center().1;
    let mouse = w.at((place.x + 30.0, y));
    w.harness.hover_at(mouse);
    w.shot("brush");
    w.drag((place.x + 4.0, y), (place.x + 40.0, y));
    let looks = look(&mut w, ids[1]);
    assert_eq!(looks.len(), 2, "{looks:?}");
    assert_eq!((looks[0].1, looks[0].2, looks[1].1, looks[1].2), (true, 40.0, false, 24.0));

    // It only works once. A click is for the whole text.
    assert_eq!(look(&mut w, ids[2]), [("three".to_owned(), false, 24.0)]);
    w.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C);
    w.click("Copy the look");
    let place = w.document().scene().place(ids[2]).unwrap();
    w.click_at((place.x + 20.0, place.center().1));
    assert_eq!(look(&mut w, ids[2]), [("three".to_owned(), true, 40.0)]);
    assert_eq!(w.document().selected(), [ids[2]]);

    // The same with keys, for the rest of the second text.
    w.document().select(Some(ids[1]));
    w.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::V);
    assert_eq!(look(&mut w, ids[1]), [("one two".to_owned(), true, 40.0)]);
    w.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(look(&mut w, ids[1]).len(), 2);
}

#[test]
fn links_open_while_presenting() {
    let mut w = Window::with_new("links");
    w.press("New slide");
    w.press("Text");
    w.write("our site");
    w.key(Modifiers::CTRL | Modifiers::SHIFT, Key::ArrowLeft);
    w.key(Modifiers::COMMAND, Key::K);
    w.write("example.com");
    w.shot("link");
    w.key(Modifiers::NONE, Key::Enter);
    let pieces = w.selected().words.unwrap().paragraphs[0].pieces.clone();
    let links: Vec<_> = pieces.iter().map(|p| (p.text.as_str(), p.style.link.as_deref())).collect();
    assert_eq!(links, [("our ", None), ("site", Some("https://example.com"))]);
    // The letters stay selected, and typing goes on in the text.
    assert_eq!(w.document().selected_text().as_deref(), Some("site"));
    w.key(Modifiers::NONE, Key::Escape);
    w.shot("linked");

    let target = quickslides::edit::Target { shape: w.selected().id, cell: None };
    let laid = w.document().laid(target);
    let place = w.place();
    let end = (place.x + 7.2 + laid.unwrap().layout.width - 8.0, place.center().1);
    let slide = w.document().slide();
    let opened = |w: &mut Window| {
        let commands = &w.harness.output().platform_output.commands;
        commands.iter().any(|c| matches!(c, OutputCommand::OpenUrl(url) if url.url == "https://example.com"))
    };

    // While editing, the address appears next to the mouse. The other letters have none.
    let shown = |w: &mut Window, at: Pos2| {
        w.harness.hover_at(at);
        w.harness.run_steps(3);
        w.harness.query_by_label_contains("https://example.com").is_some()
    };
    let (letters, link) = (w.at((place.x + 12.0, end.1)), w.at(end));
    assert!(!shown(&mut w, letters));
    assert!(shown(&mut w, link));
    w.shot("hover_link");
    w.harness.event(Event::ModifiersChanged(Modifiers::COMMAND));
    w.button(link, true, Modifiers::COMMAND);
    w.button(link, false, Modifiers::COMMAND);
    assert!(opened(&mut w));
    w.harness.event(Event::ModifiersChanged(Modifiers::NONE));

    w.key(Modifiers::SHIFT, Key::F5);
    w.settle();
    // The slide fills the window from side to side.
    let scale = SIZE.x / 960.0;
    let top = (SIZE.y - 540.0 * scale) / 2.0;
    let at = pos2(end.0 as f32 * scale, top + end.1 as f32 * scale);
    w.harness.hover_at(at);
    w.harness.run_steps(2);
    w.shot("show_link");
    assert_eq!(w.harness.output().platform_output.cursor_icon, CursorIcon::PointingHand);
    w.button(at, true, Modifiers::NONE);
    w.button(at, false, Modifiers::NONE);
    assert!(opened(&mut w));
    w.shot("show_link");
    w.key(Modifiers::NONE, Key::Escape);
    assert_eq!(w.document().slide(), slide);

    // The link can be taken away again with the cursor anywhere in it.
    w.click_at((end.0 - 4.0, end.1));
    w.click_at((end.0 - 4.0, end.1));
    w.key(Modifiers::COMMAND, Key::K);
    w.press("Remove link");
    let pieces = w.selected().words.unwrap().paragraphs[0].pieces.clone();
    assert!(pieces.iter().all(|p| p.style.link.is_none() && !p.style.underline));
}
