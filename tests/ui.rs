//! Drives the real window contents with simulated mouse and keyboard, off screen.
//! Set QUICKSLIDES_SHOTS to a folder to also save screenshots.

mod common;

use common::folder;
use eframe::egui::{Event, ImeEvent, Key, Modifiers, PointerButton, Pos2, Role, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use quickslides::app::QuickSlides;
use quickslides::document::Document;
use quickslides::export::Format;
use quickslides::lang::Lang;
use quickslides::scene::{Body, Frame};
use quickslides::store::Store;
use quickslides::style::Fill;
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
        let mut harness = Harness::builder().with_size(SIZE).wgpu().build_ui_state(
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
