//! Changes presentations, saves them, opens them again, and looks at the pixels.
//! Set QUICKSLIDES_FILES to a folder to keep the files, for a look with other programs.

mod common;

use common::{add_video, film, frame, new_deck, picture, reopen, two_colors};
use quickslides::blank::{self, DESIGNS};
use quickslides::canvas::{Area, Canvas, Letters, Paint};
use quickslides::colors::Color;
use quickslides::deck::{Deck, History};
use quickslides::edit::{LineChange, Order, Target};
use quickslides::images::Image;
use quickslides::media::{self, Media};
use quickslides::package::Package;
use quickslides::render;
use quickslides::scene::{Body, Frame};
use quickslides::style::{Fill, Tip};
use quickslides::text::Spot;
use quickslides::typing::{self, LetterChange, List, ParagraphChange};
use quickslides::words::{Align, Anchor, Fit, Maker, Style};
use quickslides::xml::{Element, Node, build};
use std::sync::Arc;
use tiny_skia::Transform;

fn keep(deck: &Deck, name: &str) {
    if let Some(folder) = std::env::var_os("QUICKSLIDES_FILES") {
        let path = std::path::Path::new(&folder).join(name).with_extension("pptx");
        std::fs::write(path, deck.write().unwrap()).unwrap();
    }
}

fn shape(id: u32) -> Target {
    Target { shape: id, cell: None }
}

fn write(deck: &mut Deck, slide: usize, target: Target, text: &str) {
    deck.change_text(slide, target, |body| typing::insert(body, Spot::default(), text)).unwrap();
}

fn text(deck: &Deck, slide: usize, id: u32) -> String {
    deck.scene(slide).shape(id).unwrap().words.as_ref().unwrap().text()
}

/// The color of a pixel at a place in points.
fn pixel(deck: &Deck, slide: usize, x: f64, y: f64) -> Color {
    let pixels = render::picture(&deck.package, &deck.scene(slide), deck.size.0 as u32);
    let p = pixels.pixel(x as u32, y as u32).unwrap().demultiply();
    Color::rgb(p.red(), p.green(), p.blue())
}

fn about(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

const RED: Color = Color::rgb(200, 30, 30);

#[test]
fn slides_have_a_sensible_size() {
    let mut deck = new_deck();
    let main = deck.main().to_owned();
    let size = build(r#"<p:sldSz cx="1" cy="999999999999999"/>"#);
    *deck.package.xml_mut(&main).unwrap().child_mut("p:sldSz").unwrap() = size;
    assert_eq!(reopen(&deck).size, (72.0, 4032.0));
}

#[test]
fn new_presentations_have_all_layouts() {
    for design in &DESIGNS {
        let mut deck = blank::new(design);
        assert_eq!((deck.len(), deck.size), (1, (960.0, 540.0)));
        let layouts = deck.layouts(Some(0));
        assert_eq!(layouts.len(), 6);
        for (part, _) in &layouts {
            let after = deck.len() - 1;
            deck.add_slide(Some(after), part);
        }
        let deck = reopen(&deck);
        assert_eq!(deck.len(), 7);
        // Empty placeholders are there, but they are not drawn.
        let scene = deck.scene(0);
        assert!(scene.shapes.iter().all(|s| s.is_empty_placeholder()), "{}", design.name);
        assert_eq!(scene.shapes[0].placeholder.as_deref(), Some("ctrTitle"));
        let words = scene.shapes[0].words.as_ref().unwrap();
        assert_eq!(words.paragraphs[0].end.size, 60.0);
        let paper = Color::from_hex(if design.is_dark { design.dark } else { design.light }).unwrap();
        assert_eq!(pixel(&deck, 2, 480.0, 270.0), paper, "{}", design.name);
        keep(&deck, &format!("design-{}", design.name));
    }
}

#[test]
fn slides_can_be_added_copied_moved_and_removed() {
    let mut deck = new_deck();
    let layout = deck.next_layout(Some(0)).unwrap();
    for name in ["one", "two", "three"] {
        let index = deck.add_slide(Some(deck.len() - 1), &layout);
        let title = deck.scene(index).shapes[0].id;
        write(&mut deck, index, shape(title), name);
    }
    let titles = |deck: &Deck| -> Vec<String> {
        (0..deck.len()).map(|i| deck.scene(i).shapes[0].words.as_ref().unwrap().text()).collect()
    };
    assert_eq!(titles(&deck), ["", "one", "two", "three"]);
    deck.move_slide(3, 1);
    assert_eq!(titles(&deck), ["", "three", "one", "two"]);
    deck.move_slide(1, 3);
    let copy = deck.duplicate_slide(1);
    assert_eq!(copy, 2);
    let title = deck.scene(copy).shapes[0].id;
    write(&mut deck, copy, shape(title), "not ");
    deck.remove_slide(0);
    let deck = reopen(&deck);
    assert_eq!(titles(&deck), ["one", "not one", "two", "three"]);
    let slides = deck.package.names().filter(|n| n.starts_with("ppt/slides/slide")).count();
    assert_eq!(slides, 4, "removed slides are not in the file any more");
    keep(&deck, "slides");
}

#[test]
fn sections_list_every_slide_once() {
    let mut deck = new_deck();
    let layout = deck.next_layout(Some(0)).unwrap();
    (0..3).for_each(|i| _ = deck.add_slide(Some(i), &layout));
    let ids: Vec<u32> = (0..4).map(|i| deck.id(i)).collect();
    let section = |name: &str, ids: &[u32]| {
        let ids: String = ids.iter().map(|id| format!(r#"<p14:sldId id="{id}"/>"#)).collect();
        format!(r#"<p14:section name="{name}" id="{{00000000-0000-0000-0000-000000000000}}"><p14:sldIdLst>{ids}</p14:sldIdLst></p14:section>"#)
    };
    let list = format!(
        r#"<p:extLst><p:ext uri="{{521415D9-36F7-43E2-AB2F-B90AF26B5E84}}"><p14:sectionLst xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main">{}{}</p14:sectionLst></p:ext></p:extLst>"#,
        section("A", &ids[..2]),
        section("B", &ids[2..])
    );
    let main = deck.main().to_owned();
    deck.package.xml_mut(&main).unwrap().push(build(&list));
    let sections = |deck: &Deck| -> Vec<Vec<u32>> {
        let list = deck.package.xml(deck.main()).unwrap().find("sectionLst").unwrap().clone();
        let ids = |s: &Element| {
            s.find("sldIdLst").unwrap().elements().map(|e| e.number("id").unwrap() as u32).collect()
        };
        list.elements().map(ids).collect()
    };
    let new = deck.duplicate_slide(1);
    let new = deck.id(new);
    assert_eq!(sections(&deck), [vec![ids[0], ids[1], new], vec![ids[2], ids[3]]]);
    deck.move_slide(4, 0);
    assert_eq!(sections(&deck), [vec![ids[3], ids[0], ids[1], new], vec![ids[2]]]);
    deck.remove_slide(4);
    assert_eq!(sections(&deck), [vec![ids[3], ids[0], ids[1], new], vec![]]);
    keep(&deck, "sections");
}

#[test]
fn shapes_are_drawn_where_they_are_put() {
    let mut deck = new_deck();
    let id = deck.add_shape(0, "ellipse", frame(100.0, 100.0, 200.0, 100.0));
    deck.set_fill(0, id, Some(RED));
    deck.set_line(0, id, LineChange::Color(Some(Color::BLACK)));
    deck.set_line(0, id, LineChange::Width(10.0));
    deck.set_line(0, id, LineChange::Dash("dash"));
    let deck = &mut reopen(&deck);
    assert_eq!(pixel(deck, 0, 200.0, 150.0), RED);
    assert_eq!(pixel(deck, 0, 105.0, 105.0), Color::WHITE);
    let line = deck.scene(0).shape(id).unwrap().line.clone().unwrap();
    assert_eq!((line.width, line.dash.len()), (10.0, 2));

    let turned = Frame { turn: 90.0, ..frame(400.0, 100.0, 200.0, 100.0) };
    deck.set_frame(0, id, turned);
    assert_eq!(deck.scene(0).place(id), Some(turned));
    assert_eq!(pixel(deck, 0, 500.0, 70.0), RED, "it is upright now");
    deck.set_fill(0, id, None);
    assert_eq!(deck.scene(0).shape(id).unwrap().fill, Fill::None);
    keep(deck, "shapes");
}

#[test]
fn shapes_change_their_order() {
    let mut deck = new_deck();
    let ids: Vec<u32> =
        (0..3).map(|_| deck.add_shape(0, "rect", frame(10.0, 10.0, 50.0, 50.0))).collect();
    let order = |deck: &Deck| -> Vec<usize> {
        let scene = deck.scene(0);
        scene.shapes.iter().filter_map(|s| ids.iter().position(|id| *id == s.id)).collect()
    };
    deck.set_order(0, ids[0], Order::Front);
    assert_eq!(order(&deck), [1, 2, 0]);
    deck.set_order(0, ids[0], Order::Backward);
    assert_eq!(order(&deck), [1, 0, 2]);
    deck.set_order(0, ids[1], Order::Forward);
    assert_eq!(order(&deck), [0, 1, 2]);
    deck.set_order(0, ids[2], Order::Back);
    assert_eq!(order(&deck), [2, 0, 1]);
    assert_eq!(deck.scene(0).shapes[0].id, ids[2], "behind the placeholders, too");
    deck.remove_shapes(0, &ids[..2]);
    assert_eq!(order(&deck), [2]);
}

#[test]
fn text_boxes_grow_with_their_text() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(100.0, 100.0, 200.0, 30.0), 20.0);
    write(&mut deck, 0, shape(id), "One line");
    let one = deck.scene(0).place(id).unwrap();
    write(&mut deck, 0, shape(id), "Many words that do not fit into a single line any more, so there are more. ");
    let many = deck.scene(0).place(id).unwrap();
    assert!(many.h > one.h * 3.0 && about(many.y, 100.0) && about(many.w, 200.0), "{one:?} {many:?}");
    deck.set_anchor(0, shape(id), Anchor::Bottom);
    let bottom = many.y + many.h;
    deck.change_text(0, shape(id), |body| typing::remove(body, Spot::default(), Spot::new(0, 60)));
    let less = deck.scene(0).place(id).unwrap();
    assert!(less.h < many.h && about(less.y + less.h, bottom), "{less:?}");
    keep(&deck, "text");
}

#[test]
fn letters_shrink_to_fit_a_placeholder() {
    let mut deck = new_deck();
    let layout = deck.next_layout(Some(0)).unwrap();
    let slide = deck.add_slide(Some(0), &layout);
    let id = deck.scene(slide).shapes[1].id;
    let fit = |deck: &Deck| deck.scene(slide).shape(id).unwrap().words.as_ref().unwrap().fit;
    write(&mut deck, slide, shape(id), "Short");
    assert_eq!(fit(&deck), Fit::Shrink { size: 1.0, spacing: 1.0 });
    let long = "A point that needs a little more space than one line has to offer here\n".repeat(12);
    write(&mut deck, slide, shape(id), &long);
    let Fit::Shrink { size, .. } = fit(&deck) else { panic!("it does not shrink") };
    assert!((0.4..0.9).contains(&size), "{size}");
    keep(&deck, "shrink");
    deck.change_text(slide, shape(id), |body| {
        typing::remove(body, Spot::default(), Spot::new(12, 0));
    });
    assert_eq!(fit(&deck), Fit::Shrink { size: 1.0, spacing: 1.0 });
}

#[test]
fn text_can_be_formatted() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 50.0, 500.0, 30.0), 20.0);
    write(&mut deck, 0, shape(id), "Plain and bold\n\u{7E41}\u{9AD4}\u{4E2D}\u{6587}");
    deck.change_text(0, shape(id), |body| {
        let range = Some((Spot::new(0, 10), Spot::new(0, 14)));
        typing::change_letters(body, range, &LetterChange::Bold(true));
        typing::change_letters(body, None, &LetterChange::Color(RED));
        typing::change_letters(body, None, &LetterChange::Font("Georgia".to_owned()));
        typing::change_paragraphs(body, 1, 1, ParagraphChange::List(List::Numbers));
        typing::change_paragraphs(body, 0, 0, ParagraphChange::Align(Align::Center));
        typing::change_paragraphs(body, 0, 1, ParagraphChange::LineSpacing(1.5));
    });
    let deck = reopen(&deck);
    let scene = deck.scene(0);
    let words = scene.shape(id).unwrap().words.as_ref().unwrap();
    let pieces: Vec<_> =
        words.paragraphs[0].pieces.iter().map(|p| (p.text.as_str(), p.style.bold)).collect();
    assert_eq!(pieces, [("Plain and ", false), ("bold", true)]);
    assert_eq!(words.paragraphs[0].align, Align::Center);
    assert!(words.paragraphs.iter().flat_map(|p| &p.pieces).all(|p| p.style.color == RED));
    assert_eq!(words.paragraphs[1].left, 27.0);
    keep(&deck, "format");
}

#[test]
fn pictures_can_be_added_cropped_and_replaced() {
    let mut deck = new_deck();
    let id = deck.add_picture(0, &picture(200, 100), frame(100.0, 100.0, 200.0, 100.0));
    let same = deck.add_picture(0, &picture(200, 100), frame(600.0, 300.0, 200.0, 100.0));
    assert_eq!(deck.package.names().filter(|n| n.contains("media")).count(), 1);
    let (left, right) = (pixel(&deck, 0, 120.0, 150.0), pixel(&deck, 0, 280.0, 150.0));
    assert!(left.r > 200 && right.b > 200, "{left:?} {right:?}");
    // Without its left half, only the other color is there.
    deck.set_crop(0, id, [0.5, 0.0, 0.0, 0.0]);
    assert!(pixel(&deck, 0, 120.0, 150.0).b > 200);
    // A tall picture in a wide place loses its top and bottom.
    deck.replace_picture(0, id, &picture(100, 200));
    let Body::Picture(shown, _) = &deck.scene(0).shape(id).unwrap().body.clone() else { panic!() };
    assert!(about(shown.crop[1], 0.375) && about(shown.crop[0], 0.0), "{:?}", shown.crop);
    deck.set_description(0, id, "Two \"colors\"");
    let deck = reopen(&deck);
    assert_eq!(deck.description(0, id), "Two \"colors\"");
    assert_eq!(deck.description(0, same), "");
    assert_eq!(deck.package.names().filter(|n| n.contains("media")).count(), 2);
    keep(&deck, "pictures");
}

#[test]
fn some_pictures_move() {
    let mut deck = new_deck();
    let new = film(&[[250, 0, 0], [0, 0, 250]]);
    let id = deck.add_picture(0, &new, frame(100.0, 100.0, 200.0, 100.0));
    deck.set_frame(0, id, Frame { turn: 30.0, ..frame(100.0, 100.0, 200.0, 100.0) });
    let deck = &mut reopen(&deck);
    // All frames are still in the file.
    let media = deck.package.names().find(|name| name.ends_with(".gif")).unwrap().to_owned();
    assert_eq!(deck.package.bytes(&media).unwrap()[..], new.bytes);

    let draw = |deck: &Deck, time, part| {
        render::View { width: 480, time, part, ..Default::default() }.picture(&deck.package, &deck.scene(0))
    };
    let (first, moving) = draw(deck, 0, None);
    let (second, _) = draw(deck, 150, None);
    let color = |pixels: &tiny_skia::Pixmap| pixels.pixel(100, 75).unwrap().demultiply();
    assert!(color(&first).red() > 200 && color(&second).blue() > 200);
    assert_eq!(first.data(), draw(deck, 200, None).0.data());
    // Only a part of the slide is drawn again, and it fits in exactly.
    let [moving] = &moving[..] else { panic!("{moving:?}") };
    let area = moving.place.round_out().unwrap();
    assert!(area.width() < 130 && area.height() < 100, "{area:?}");
    let part = [area.x() as u32, area.y() as u32, area.width(), area.height()];
    let (again, _) = draw(deck, 150, Some(part));
    for y in 0..first.height() {
        for x in 0..first.width() {
            let (left, top) = (x.wrapping_sub(part[0]), y.wrapping_sub(part[1]));
            let new = if left < part[2] && top < part[3] { again.pixel(left, top) } else { first.pixel(x, y) };
            assert_eq!(new, second.pixel(x, y), "{x} {y}");
        }
    }
    // Nothing moves where nothing can be seen.
    deck.set_crop(0, id, [1.3, 0.0, -1.3, 0.0]);
    assert!(draw(deck, 0, None).1.is_empty());
}

#[test]
fn groups_keep_everything_in_place() {
    let mut deck = new_deck();
    let a = deck.add_shape(0, "rect", frame(100.0, 100.0, 100.0, 50.0));
    let b = deck.add_shape(0, "rect", Frame { turn: 30.0, ..frame(300.0, 200.0, 80.0, 40.0) });
    let places = |deck: &Deck| [a, b].map(|id| deck.scene(0).place(id).unwrap());
    let before = places(&deck);
    let group = deck.group(0, &[a, b]).unwrap();
    let same = |x: [Frame; 2], y: [Frame; 2]| {
        x.iter().zip(&y).all(|(x, y)| {
            about(x.x, y.x) && about(x.y, y.y) && about(x.w, y.w) && about(x.h, y.h) && about(x.turn, y.turn)
        })
    };
    assert!(same(places(&deck), before), "{:?}", places(&deck));
    // Move, enlarge and turn the group, and what is in it goes along.
    let own = deck.scene(0).place(group).unwrap();
    let changed = Frame { x: own.x + 50.0, w: own.w * 2.0, h: own.h * 2.0, turn: 90.0, ..own };
    deck.set_frame(0, group, changed);
    let inside = places(&deck);
    assert!(about(inside[0].w, 200.0) && about(inside[0].turn, 90.0), "{inside:?}");
    // Move only one of them, by its place on the slide.
    let wanted = Frame { x: 400.0, y: 300.0, ..inside[1] };
    deck.set_frame(0, b, wanted);
    let moved = places(&deck);
    assert!(same(moved, [inside[0], wanted]), "{moved:?}");
    keep(&deck, "group");
    assert_eq!(deck.ungroup(0, group), [a, b]);
    assert!(same(places(&deck), moved), "{:?}", places(&deck));
    assert!(deck.scene(0).shape(group).is_none());
    // A group that has lost everything goes away.
    let group = deck.group(0, &[a, b]).unwrap();
    deck.remove_shapes(0, &[a, b]);
    assert!(deck.scene(0).shape(group).is_none());
}

#[test]
fn copies_take_their_pictures_along() {
    let mut deck = new_deck();
    let id = deck.add_picture(0, &picture(60, 60), frame(100.0, 100.0, 60.0, 60.0));
    let line = deck.add_line(0, frame(10.0, 10.0, 50.0, 50.0), Tip::Triangle);
    let clip = deck.copy(0, &[line, id]);
    let new = deck.paste(0, &clip, 20.0);
    assert_eq!(new.len(), 2);
    assert_eq!(deck.scene(0).place(new[0]).unwrap(), frame(120.0, 120.0, 60.0, 60.0));
    // Into another presentation.
    let mut other = blank::new(&DESIGNS[1]);
    let new = other.paste(0, &clip, 0.0);
    let other = reopen(&other);
    assert!(pixel(&other, 0, 110.0, 130.0).r > 200);
    assert!(matches!(other.scene(0).shape(new[1]).unwrap().body, Body::Line));
    keep(&other, "paste");
}

#[test]
fn tables_change_their_size() {
    let mut deck = new_deck();
    let id = deck.add_table(0, 3, 2, frame(100.0, 100.0, 300.0, 60.0));
    let cell = |row, column| Target { shape: id, cell: Some((row, column)) };
    write(&mut deck, 0, cell(0, 0), "Name");
    write(&mut deck, 0, cell(1, 2), "This text needs more than one line in its narrow cell");
    let size = |deck: &Deck| {
        let place = deck.scene(0).place(id).unwrap();
        let scene = deck.scene(0);
        let Body::Table(table) = &scene.shape(id).unwrap().body else { panic!("no table") };
        (table.columns.len(), table.rows.len(), place)
    };
    let (_, _, place) = size(&deck);
    assert!(place.h > 100.0, "the row has grown: {place:?}");
    deck.insert_row(0, id, 1);
    deck.insert_column(0, id, 3);
    let (columns, rows, place) = size(&deck);
    assert_eq!((columns, rows), (4, 3));
    assert!(about(place.w, 400.0));
    let words = |deck: &Deck, row: usize, column: usize| {
        let scene = deck.scene(0);
        let Body::Table(table) = &scene.shape(id).unwrap().body else { panic!("no table") };
        table.rows[row].cells[column].words.text()
    };
    assert_eq!(words(&deck, 0, 0), "Name");
    assert!(words(&deck, 1, 2).is_empty() && words(&deck, 2, 2).starts_with("This"));
    deck.set_cell_fill(0, id, (1, 1), Some(RED));
    keep(&deck, "table");
    assert_eq!(pixel(&deck, 0, 250.0, 100.0 + 45.0), RED);
    deck.set_frame(0, id, Frame { w: 800.0, ..place });
    assert!(about(size(&deck).2.w, 800.0));
    deck.remove_row(0, id, 1);
    deck.remove_column(0, id, 0);
    let (columns, rows, _) = size(&deck);
    assert_eq!((columns, rows), (3, 2));
    assert!(words(&deck, 1, 1).starts_with("This"));
}

#[test]
fn merged_cells_survive_new_and_removed_rows() {
    let mut deck = new_deck();
    let id = deck.add_table(0, 3, 3, frame(100.0, 100.0, 300.0, 90.0));
    let part = deck.part(0).to_owned();
    // The first column is one high cell, and the last row one wide cell next to it.
    deck.package.xml_mut(&part).unwrap().walk_mut(&mut |e| {
        if e.name == "a:tbl" {
            for (y, row) in e.elements_mut().filter(|e| e.name == "a:tr").enumerate() {
                for (x, cell) in row.elements_mut().enumerate() {
                    match (x, y) {
                        (0, 0) => cell.set("rowSpan", 3),
                        (0, _) => cell.set("vMerge", 1),
                        (1, 2) => cell.set("gridSpan", 2),
                        (2, 2) => cell.set("hMerge", 1),
                        _ => {}
                    }
                }
            }
        }
    });
    let spans = |deck: &Deck| -> Vec<Vec<(usize, usize, bool)>> {
        let scene = deck.scene(0);
        let Body::Table(table) = &scene.shape(id).unwrap().body else { panic!("no table") };
        let row = |r: &quickslides::table::Row| r.cells.iter().map(|c| (c.span.0, c.span.1, c.is_covered)).collect();
        table.rows.iter().map(row).collect()
    };
    deck.insert_row(0, id, 1);
    assert_eq!(spans(&deck)[0][0], (1, 4, false));
    assert!(spans(&deck)[1][0].2);
    deck.insert_column(0, id, 2);
    assert_eq!(spans(&deck)[3][1..], [(3, 1, false), (1, 1, true), (1, 1, true)]);
    keep(&deck, "merged");
    deck.remove_row(0, id, 0);
    assert_eq!(spans(&deck)[0][0], (1, 3, false));
    deck.remove_column(0, id, 1);
    assert_eq!(spans(&deck)[2][1], (2, 1, false));
    deck.remove_row(0, id, 1);
    deck.remove_row(0, id, 1);
    assert_eq!(spans(&deck), [vec![(1, 1, false); 3]]);
    deck.remove_row(0, id, 0);
    assert_eq!(spans(&deck).len(), 1, "the last row stays");
}

#[test]
fn notes_are_kept_with_their_slide() {
    let mut deck = new_deck();
    assert_eq!(deck.notes(0), "");
    deck.set_notes(0, "Say hello\n\nand smile");
    let copy = deck.duplicate_slide(0);
    deck.set_notes(copy, "Something else");
    let deck = reopen(&deck);
    assert_eq!(deck.notes(0), "Say hello\n\nand smile");
    assert_eq!(deck.notes(1), "Something else");
    keep(&deck, "notes");
}

#[test]
fn layouts_and_backgrounds_can_be_changed() {
    let mut deck = new_deck();
    let title = deck.scene(0).shapes[0].id;
    write(&mut deck, 0, shape(title), "My title");
    let layouts = deck.layouts(Some(0));
    deck.set_layout(0, &layouts[2].0);
    let scene = deck.scene(0);
    let kinds: Vec<_> = scene.shapes.iter().map(|s| s.placeholder.clone().unwrap()).collect();
    assert_eq!(kinds[0], "title");
    assert_eq!(kinds.len(), 3, "a title and two contents: {kinds:?}");
    assert_eq!(text(&deck, 0, title), "My title");
    deck.set_background(0, Some(RED));
    assert_eq!(pixel(&deck, 0, 5.0, 5.0), RED);
    keep(&deck, "layout");
    deck.set_background(0, None);
    assert_eq!(pixel(&deck, 0, 5.0, 5.0), Color::WHITE);
    deck.set_hidden(0, true);
    assert!(reopen(&deck).is_hidden(0));
}

#[test]
fn links_to_slides_never_break() {
    let mut deck = new_deck();
    let layout = deck.layouts(Some(0))[0].0.clone();
    deck.add_slide(Some(0), &layout);
    let target = deck.part(1).to_owned();
    let id = deck.add_shape(0, "rect", frame(10.0, 10.0, 50.0, 50.0));
    let part = deck.part(0).to_owned();
    let rel = deck.package.relate(&part, "slide", &target);
    let link = format!(r#"<a:hlinkClick r:id="{rel}" action="ppaction://hlinksldjump"/>"#);
    deck.root_mut(0).walk_mut(&mut |e| {
        if e.name == "p:cNvPr" && e.number("id") == Some(id as f64) {
            e.push(build(&link));
        }
    });
    let slides = |deck: &Deck| deck.package.names().filter(|n| n.starts_with("ppt/slides/s")).count();
    let links = |deck: &Deck, slide: usize| {
        let mut links = 0;
        deck.root(slide).walk(&mut |e| links += (e.local() == "hlinkClick") as usize);
        let rels = deck.package.rels(deck.part(slide));
        assert_eq!(rels.iter().filter(|rel| rel.kind == "slide").count(), links.min(1));
        links
    };

    // Copies lead to the same slide, and not to a copy of it.
    let clip = deck.copy(0, &[id]);
    deck.paste(0, &clip, 5.0);
    assert_eq!((links(&deck, 0), slides(&deck)), (2, 2));
    let copy = deck.duplicate_slide(0);
    assert_eq!((links(&deck, copy), slides(&deck)), (2, 3));
    assert_eq!(deck.package.related(deck.part(copy), "slide"), Some(target.clone()));
    // Another presentation does not have this slide.
    let mut other = new_deck();
    other.paste(0, &clip, 5.0);
    assert_eq!((links(&other, 0), slides(&other)), (0, 1));

    let index = (0..deck.len()).find(|&slide| deck.part(slide) == target).unwrap();
    deck.remove_slide(index);
    assert_eq!((deck.len(), links(&deck, 0), links(&deck, 1)), (2, 0, 0));
    assert_eq!(reopen(&deck).scene(0).shapes.len(), deck.scene(0).shapes.len());
}

#[test]
fn animations_go_away_with_their_shape() {
    let mut deck = new_deck();
    let ids = [0, 1].map(|_| deck.add_shape(0, "rect", frame(10.0, 10.0, 50.0, 50.0)));
    let step = |id: u32, n: u32| {
        format!(
            r#"<p:par><p:cTn id="{n}0" fill="hold"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="{n}1" fill="hold"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:par><p:cTn id="{n}2" presetID="1" presetClass="entr" presetSubtype="0" fill="hold" nodeType="clickEffect"><p:stCondLst><p:cond delay="0"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id="{n}3" dur="1" fill="hold"/><p:tgtEl><p:spTgt spid="{id}"/></p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"#
        )
    };
    let timing = build(&format!(
        r#"<p:timing><p:tnLst><p:par><p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst><p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq"><p:childTnLst>{}{}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt="onPrev" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt="onNext" delay="0"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid="{}" grpId="0" animBg="1"/></p:bldLst></p:timing>"#,
        step(ids[0], 1),
        step(ids[1], 2),
        ids[1],
    ));
    deck.root_mut(0).push(timing);
    let steps = |deck: &Deck| {
        let mut ids = Vec::new();
        deck.root(0).walk(&mut |e| {
            if e.name == "p:spTgt" {
                ids.push(e.number("spid").unwrap() as u32);
            }
        });
        ids
    };
    deck.remove_shapes(0, &ids[1..]);
    assert_eq!(steps(&deck), ids[..1]);
    assert!(deck.root(0).find("bldLst").is_none());
    keep(&deck, "animation");
    deck.remove_shapes(0, &ids[..1]);
    assert!(deck.root(0).child("p:timing").is_none());
}

#[test]
fn undo_goes_back_step_by_step() {
    let mut deck = new_deck();
    let mut history = History::default();
    let first = deck.clone();
    history.record(deck.clone());
    let id = deck.add_shape(0, "rect", frame(0.0, 0.0, 10.0, 10.0));
    let second = deck.clone();
    history.record(deck.clone());
    deck.remove_shapes(0, &[id]);
    assert_eq!(deck.scene(0).shapes.len(), 2);
    assert!(history.undo(&mut deck) && deck == second);
    assert!(history.undo(&mut deck) && deck == first && !history.can_undo());
    assert!(history.redo(&mut deck) && deck == second);
    assert!(first != second);
}

#[test]
fn saving_changes_nothing_else() {
    let mut deck = new_deck();
    deck.add_slide(Some(0), &deck.next_layout(Some(0)).unwrap());
    let before = reopen(&deck);
    let mut after = reopen(&deck);
    after.add_shape(1, "rect", frame(0.0, 0.0, 10.0, 10.0));
    let after = reopen(&after);
    let changed: Vec<&str> =
        before.package.names().filter(|n| before.package.bytes(n) != after.package.bytes(n)).collect();
    assert_eq!(changed, [before.part(1)]);
}

#[test]
fn formulas_stay_as_powerpoint_writes_them() {
    let mut deck = new_deck();
    let text = |more: &str| format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="50" name="Text"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{RECTANGLE}</p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Same text</a:t></a:r>{more}</a:p></p:txBody></p:sp>"#
    );
    // The name is explained further out in some files, and next to the version in others.
    let name = r#"xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main""#;
    for (outer, inner) in [(name, ""), ("", name)] {
        let formula = text(r#"<a14:m><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"/></a14:m>"#);
        let versions = format!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" {outer}><mc:Choice {inner} Requires="a14">{formula}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
            text("")
        );
        let tree = deck.root_mut(0).at_mut(&["p:cSld", "p:spTree"]).unwrap();
        tree.children.extend(quickslides::xml::build(&format!("<p:spTree>{versions}</p:spTree>")).children);
        let again = reopen(&reopen(&deck));
        assert_eq!(again.root(0).to_bytes(), reopen(&deck).root(0).to_bytes());
        let tree = again.root(0).at(&["p:cSld", "p:spTree"]).unwrap();
        let kept = tree.elements().rfind(|e| e.name == "mc:AlternateContent").unwrap();
        assert_eq!(kept.to_bytes(), quickslides::xml::build(&versions).to_bytes());
        deck = new_deck();
    }
}

#[test]
fn turned_texts_and_formulas_lie_on_tables_in_google_slides() {
    let mut deck = new_deck();
    let part = deck.part(0).to_owned();
    let id = deck.add_table(0, 2, 2, frame(100.0, 100.0, 200.0, 120.0));
    for (column, text) in ["Turned", "Usual"].into_iter().enumerate() {
        write(&mut deck, 0, Target { shape: id, cell: Some((0, column)) }, text);
    }
    let before = deck.package.rels(&part).len();
    let file = picture(40, 40);
    let name = deck.add_media(&file.bytes, "png", "image/png");
    let rel = deck.package.relate(&part, "image", &name);
    let mut cells = 0;
    quickslides::edit::shape_mut(deck.root_mut(0), id).unwrap().walk_mut(&mut |e| {
        if e.name == "a:tcPr" {
            cells += 1;
            match cells {
                1 => e.set("vert", "vert270"),
                4 => e.children = build(&format!(r#"<a:tcPr><a:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect l="-100000"/></a:stretch></a:blipFill></a:tcPr>"#)).children,
                _ => {}
            }
        }
    });
    let is_right = |group: &Element| {
        let kinds: Vec<&str> = group.elements().skip(2).map(|e| e.name.as_str()).collect();
        assert_eq!(kinds, ["p:graphicFrame", "p:pic", "p:sp"]);
        let [table, picture, text] = [2, 3, 4].map(|at| group.elements().nth(at).unwrap());
        assert!(table.find("blip").is_none() && picture.find("blip").is_some());
        let mut words = String::new();
        table.walk(&mut |e| words += &e.text());
        assert!(words.contains("Usual") && !words.contains("Turned"));
        assert_eq!(text.find("bodyPr").unwrap().attr("vert"), Some("vert270"));
    };
    let last = |deck: &Deck| {
        let package = Package::read(&deck.write().unwrap()).unwrap();
        let tree = package.xml(&part).unwrap().at(&["p:cSld", "p:spTree"]).unwrap().clone();
        tree.elements().next_back().unwrap().clone()
    };
    is_right(last(&deck).at(&["mc:Fallback", "p:grpSp"]).unwrap());
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    assert_eq!(reopen(&deck).package.rels(&part).len(), before + 1);
    keep(&deck, "google-cells");

    // PowerPoint puts formulas into such pictures, in a version for older programs. This one stays, too.
    let tree = deck.root_mut(0).at_mut(&["p:cSld", "p:spTree"]).unwrap();
    let Some(Node::Element(table)) = tree.children.pop() else { panic!() };
    let mut versions = build(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14"><p:sp><a14:m/></p:sp></mc:Choice><mc:Fallback/></mc:AlternateContent>"#,
    );
    versions.child_mut("mc:Fallback").unwrap().push(table);
    tree.push(versions);
    let written = last(&deck);
    let kinds: Vec<&str> = written.elements().filter_map(|e| e.attr("Requires")).collect();
    assert_eq!(kinds, ["canva", "a14", "older"]);
    is_right(written.at(&["mc:Fallback", "p:grpSp"]).unwrap());
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    assert_eq!(reopen(&deck).package.rels(&part).len(), before + 1);
}

/// Takes note of the areas that are filled with a color.
struct Fills(Color, Vec<tiny_skia::Rect>);

impl Canvas for Fills {
    fn fill(&mut self, path: &tiny_skia::Path, paint: &Paint, _: tiny_skia::FillRule, _: Transform) {
        if *paint == Paint::Solid(self.0) {
            self.1.push(path.bounds());
        }
    }
    fn stroke(&mut self, _: &tiny_skia::Path, _: &Paint, _: &tiny_skia::Stroke, _: Transform) {}
    fn image(&mut self, _: &Arc<Image>, _: Area, _: Transform) {}
    fn letters(&mut self, _: &Letters, _: Transform) {}
    fn clip(&mut self, _: &tiny_skia::Path, _: tiny_skia::FillRule, _: Transform) {}
    fn unclip(&mut self) {}
}

#[test]
fn lines_and_highlights_are_the_same_for_all_letters() {
    // The areas in a color, as their distance from the baseline of one line, and their height.
    let fills = |text: &str, change: &dyn Fn(&mut Element), color: Color| {
        let mut deck = new_deck();
        let id = deck.add_text(0, frame(50.0, 50.0, 800.0, 40.0), 24.0);
        write(&mut deck, 0, shape(id), text);
        deck.change_text(0, shape(id), change);
        let mut fills = Fills(color, Vec::new());
        render::draw(&deck.package, &deck.scene(0), &mut fills, Transform::identity());
        fills.1
    };
    let yellow = Color::rgb(255, 255, 0);
    let marked = |body: &mut Element| {
        typing::change_letters(body, None, &LetterChange::Color(RED));
        typing::change_letters(body, None, &LetterChange::Underline(true));
        typing::change_letters(body, None, &LetterChange::Highlight(Some(yellow)));
    };
    let mixed = "Latin \u{4E2D}\u{6587} \u{3042} Latin";
    for color in [RED, yellow] {
        let [both] = fills(mixed, &marked, color)[..] else { panic!("one bar goes across all letters") };
        let heights = ["Latin", "\u{4E2D}\u{6587}"].map(|text| {
            let [own] = fills(text, &marked, color)[..] else { panic!("one bar") };
            own.height()
        });
        assert!(heights.iter().all(|height| (height - both.height()).abs() < 0.01), "{heights:?} {both:?}");
    }
    // Larger letters in between lower the line for their neighbors, and make all highlights higher.
    let larger = |body: &mut Element| {
        marked(body);
        let range = Some((Spot::new(0, 6), Spot::new(0, 12)));
        typing::change_letters(body, range, &LetterChange::Size(48.0));
        typing::change_letters(body, Some((Spot::new(0, 13), Spot::new(0, 16))), &LetterChange::Highlight(None));
    };
    let lines = fills(mixed, &larger, RED);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let highlights = fills(mixed, &larger, yellow);
    let [first, second] = highlights[..] else { panic!("{highlights:?}") };
    assert_eq!((first.top(), first.bottom()), (second.top(), second.bottom()));
}

#[test]
fn videos_have_a_cover() {
    const ADDRESS: &str = "https://www.youtube.com/watch?v=test_engine";
    let mut deck = new_deck();
    media::add_cover("test_engine", two_colors(160, 90, [[200, 30, 30], [30, 30, 200]]).bytes);
    let id = add_video(&mut deck, 0, ADDRESS, frame(100.0, 100.0, 320.0, 180.0));
    let color = |deck: &Deck, x| pixel(deck, 0, x, 120.0);
    assert_eq!((color(&deck, 110.0), color(&deck, 410.0)), (RED, Color::rgb(30, 30, 200)));
    let scene = deck.scene(0);
    let web = Media::Web(ADDRESS.to_owned());
    assert_eq!(scene.media_at(110.0, 110.0), Some((id, &web)));
    assert_eq!(scene.media_at(90.0, 110.0), None);
    // The cover is not stretched. In a square, its sides are missing.
    deck.set_frame(0, id, frame(100.0, 100.0, 180.0, 180.0));
    assert_eq!((color(&deck, 188.0), color(&deck, 192.0)), (RED, Color::rgb(30, 30, 200)));
    // A file that is saved has the cover, so that others can see it, too.
    let saved = reopen(&deck);
    assert_eq!((color(&saved, 188.0), color(&saved, 192.0)), (RED, Color::rgb(30, 30, 200)));
    let scene = saved.scene(0);
    let Body::Picture(shown, Some(media)) = &scene.shape(id).unwrap().body else { panic!("a video") };
    assert!(!media::has_no_cover(&saved.package, &shown.part) && media.youtube() == web.youtube());
    // PowerPoint only plays the page that has nothing but the video.
    assert_eq!(*media, Media::Web("https://www.youtube.com/embed/test_engine".to_owned()));
    // Google Slides knows no videos in files, so it gets a picture with a link.
    let package = Package::read(&deck.write().unwrap()).unwrap();
    let versions = package.xml(deck.part(0)).unwrap().find("AlternateContent").unwrap();
    let pictures: Vec<&Element> = versions.elements().map(|e| e.child("p:pic").unwrap()).collect();
    let [canva, first, second] = pictures[..] else { panic!("{versions:?}") };
    assert!(first.find("videoFile").is_some() && first.find("hlinkClick").is_none());
    assert!(second.find("videoFile").is_none() && canva.to_bytes() == second.to_bytes());
    let link = second.find("hlinkClick").and_then(|link| link.attr("r:id")).unwrap();
    assert_eq!(package.rel(deck.part(0), link).unwrap().target, ADDRESS);
    // Here, the file has the gray picture as before, and a picture that somebody chose stays.
    let part = deck.package.names().find(|name| name.starts_with("ppt/media/")).unwrap().to_owned();
    assert_eq!(deck.package.bytes(&part).unwrap()[..], two_colors(64, 36, [[201; 3]; 2]).bytes);
    deck.package.insert_bytes(&part, picture(64, 36).bytes, "image/png");
    assert_eq!(color(&deck, 110.0), Color::rgb(220, 40, 40));

    // A video in the file, as PowerPoint writes it.
    let slide = deck.part(0).to_owned();
    deck.package.insert_bytes("ppt/media/media1.mp4", vec![1, 2, 3], "video/mp4");
    let rel = deck.package.relate(&slide, "http://schemas.microsoft.com/office/2007/relationships/media", "ppt/media/media1.mp4");
    let more = format!(r#"<p:extLst><p:ext uri="{{x}}"><p14:media r:embed="{rel}"/></p:ext></p:extLst>"#);
    deck.package.xml_mut(&slide).unwrap().walk_mut(&mut |e| {
        if e.name == "p:nvPr" && e.child("a:videoFile").is_some() {
            e.push(build(&more));
        }
    });
    let scene = reopen(&deck).scene(0);
    let (_, media) = scene.media_at(110.0, 110.0).unwrap();
    assert_eq!(*media, Media::Part("ppt/media/media1.mp4".to_owned()));
    assert!(media.plays_here() && !media.is_sound());
}

#[test]
fn files_from_canva_look_like_there() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 40.0), 36.0);
    let line = r#"<a:p><a:pPr><a:lnSpc><a:spcPts val="5040"/></a:lnSpc></a:pPr><a:r><a:rPr sz="3600"><a:latin typeface="Arial"/></a:rPr><a:t>Tuba</a:t></a:r></a:p>"#;
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        body.children.extend(build(&format!("<a:txBody>{line}{line}</a:txBody>")).children);
    });
    let outline = deck.add_shape(0, "rect", frame(500.0, 100.0, 200.0, 100.0));
    deck.set_line(0, outline, LineChange::Color(Some(RED)));
    deck.set_line(0, outline, LineChange::Width(10.0));
    deck.set_fill(0, outline, None);
    let path = r#"<a:custGeom><a:pathLst><a:path w="2" h="1"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="2" y="0"/></a:lnTo><a:lnTo><a:pt x="2" y="1"/></a:lnTo><a:lnTo><a:pt x="0" y="1"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>"#;
    let part = deck.part(0).to_owned();
    deck.package.xml_mut(&part).unwrap().walk_mut(&mut |e| {
        if e.attr("prst") == Some("rect") && e.name == "a:prstGeom" && e.child("a:avLst").is_some() {
            *e = build(path);
        }
    });
    let step = |deck: &Deck| {
        let mut lines = Lines(Vec::new());
        render::draw(&deck.package, &reopen(deck).scene(0), &mut lines, Transform::identity());
        assert_eq!(lines.0.len(), 2, "{:?}", lines.0);
        lines.0[1].0 - lines.0[0].0
    };
    // PowerPoint has only whole points for lines. Those of a shape go around both sides of its edge.
    assert!((step(&deck) - 50.0).abs() < 0.01);
    assert_eq!((pixel(&deck, 0, 497.0, 150.0), pixel(&deck, 0, 503.0, 150.0)), (RED, RED));

    let notes = r#"<Properties><property name="Producer"><vt:lpwstr>Canva</vt:lpwstr></property></Properties>"#;
    deck.package.insert_xml("docProps/custom.xml", build(notes), "application/vnd.openxmlformats-officedocument.custom-properties+xml");
    deck.package.relate("", "custom-properties", "docProps/custom.xml");
    // Older files have only the name of the design.
    let mut older = deck.clone();
    older.package.remove("docProps/custom.xml");
    assert!((step(&older) - 50.0).abs() < 0.01);
    let notes = r#"<cp:coreProperties><dc:identifier>DAG1a2B3c4D</dc:identifier></cp:coreProperties>"#;
    older.package.insert_xml("docProps/core.xml", build(notes), "application/vnd.openxmlformats-package.core-properties+xml");
    older.package.relate("", "metadata/core-properties", "docProps/core.xml");
    assert!((step(&older) - 50.25).abs() < 0.01);
    // PowerPoint keeps this when it saves the file, and notes who has done so.
    let notes = r#"<cp:coreProperties><dc:identifier>DAG1a2B3c4D</dc:identifier><cp:lastModifiedBy>A</cp:lastModifiedBy></cp:coreProperties>"#;
    older.package.insert_xml("docProps/core.xml", build(notes), "application/vnd.openxmlformats-package.core-properties+xml");
    assert!((step(&older) - 50.0).abs() < 0.01);
    // There, a line has only whole pixels, which are 67 here, and outlines stay inside.
    assert!((step(&deck) - 50.25).abs() < 0.01);
    assert_eq!((pixel(&deck, 0, 497.0, 150.0), pixel(&deck, 0, 507.0, 150.0)), (Color::WHITE, RED));
}

#[test]
fn links_look_like_the_file_says() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 50.0, 800.0, 40.0), 24.0);
    let part = deck.part(0).to_owned();
    let rel = deck.package.relate_outside(&part, "hyperlink", "https://example.com/");
    assert_eq!(deck.package.relate_outside(&part, "hyperlink", "https://example.com/"), rel);
    let plain = format!(r#"<a:hlinkClick r:id="{rel}"/>"#);
    let mut kept = build(&plain);
    typing::keep_color(&mut kept);
    let red = typing::solid_fill(RED);
    let styles = [
        // Links from PowerPoint, which look like the design says.
        build("<a:rPr/>").add(build(&plain)),
        // Links with a look of their own.
        build("<a:rPr/>").add(red.clone()).add(build(&plain)),
        build(r#"<a:rPr u="sng"/>"#).add(red.clone()).add(build(&plain)),
        build(r#"<a:rPr u="none"/>"#).add(build(&plain)),
        build("<a:rPr/>").add(red).add(kept.clone()),
        build(r#"<a:rPr u="none"/>"#).add(kept),
    ];
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        let mut paragraph = Element::new("a:p");
        for style in styles {
            paragraph.push(Element::new("a:r").add(style).add(Element::new("a:t").with_text("x")));
            paragraph.push(Element::new("a:r").add(Element::new("a:t").with_text(" ")));
        }
        body.push(paragraph);
    });
    let scene = reopen(&deck).scene(0);
    let pieces = &scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces;
    let (ink, blue) = (pieces[1].style.color, pieces[0].style.color);
    assert!(ink != blue);
    let looks: Vec<_> =
        pieces.iter().filter(|p| p.style.link.is_some()).map(|p| (p.style.color, p.style.underline)).collect();
    assert_eq!(looks, [(blue, true), (RED, false), (RED, true), (blue, false), (RED, true), (ink, false)]);

    // PowerPoint shows links in the color of the design if they do not say that theirs counts.
    let notes = "<Properties><Application>Microsoft Office PowerPoint</Application></Properties>";
    deck.package.xml_mut("docProps/app.xml").into_iter().for_each(|e| *e = build(notes));
    let scene = reopen(&deck).scene(0);
    let pieces = &scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces;
    let looks: Vec<_> =
        pieces.iter().filter(|p| p.style.link.is_some()).map(|p| (p.style.color, p.style.underline)).collect();
    assert_eq!(looks, [(blue, true), (blue, true), (blue, true), (blue, false), (RED, true), (ink, false)]);
    keep(&deck, "links");
}

/// Takes note of the letters of each line and where its baseline is.
struct Lines(Vec<(f32, String)>);

impl Canvas for Lines {
    fn fill(&mut self, _: &tiny_skia::Path, _: &Paint, _: tiny_skia::FillRule, _: Transform) {}
    fn stroke(&mut self, _: &tiny_skia::Path, _: &Paint, _: &tiny_skia::Stroke, _: Transform) {}
    fn image(&mut self, _: &Arc<Image>, _: Area, _: Transform) {}
    fn letters(&mut self, letters: &Letters, at: Transform) {
        let (Some(first), Some(last)) = (letters.glyphs.first(), letters.glyphs.last()) else { return };
        let text = letters.text[first.range.start..last.range.end].trim();
        let y = first.y + at.ty;
        match self.0.last_mut().filter(|line| line.0 == y) {
            Some(line) => line.1.push_str(text),
            None => self.0.push((y, text.to_owned())),
        }
    }
    fn clip(&mut self, _: &tiny_skia::Path, _: tiny_skia::FillRule, _: Transform) {}
    fn unclip(&mut self) {}
}

#[test]
fn files_from_google_look_like_there() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 200.0, 40.0), 28.0);
    let part = deck.part(0).to_owned();
    let rel = deck.package.relate_outside(&part, "hyperlink", "https://example.com/");
    // The first paragraph has space above it.
    let text = format!(
        r#"<a:p><a:pPr><a:lnSpc><a:spcPct val="115000"/></a:lnSpc><a:spcBef><a:spcPts val="900"/></a:spcBef></a:pPr><a:r><a:rPr sz="2800"><a:latin typeface="Arial"/></a:rPr><a:t>aaaaaa?aaaaaaaa</a:t></a:r></a:p><a:p><a:pPr><a:spcBef><a:spcPts val="1000"/></a:spcBef></a:pPr><a:r><a:rPr sz="2800"><a:uFill><a:noFill/></a:uFill><a:latin typeface="Times New Roman"/><a:hlinkClick r:id="{rel}"/></a:rPr><a:t>b&#x4E2D;</a:t></a:r></a:p>"#,
    );
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        let paragraphs = build(&format!("<a:txBody>{text}</a:txBody>"));
        body.children.extend(paragraphs.children);
    });
    let lines = |deck: &Deck| {
        let mut lines = Lines(Vec::new());
        render::draw(&deck.package, &reopen(deck).scene(0), &mut lines, Transform::identity());
        lines.0
    };
    let usual = lines(&deck);

    // Files from Google Slides have these names, and do not say which program they come from.
    let master = deck.package.names().find(|name| name.ends_with("slideMaster1.xml")).unwrap().to_owned();
    let tree = deck.package.xml_mut(&master).unwrap().child_mut("p:cSld").unwrap();
    let named = r#"<p:sp><p:nvSpPr><p:cNvPr id="99" name="Google Shape;6;p1"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>"#;
    tree.child_mut("p:spTree").unwrap().push(build(named));
    assert_eq!(lines(&deck), usual);
    let app = deck.package.rels("").into_iter().find(|rel| rel.kind == "extended-properties").unwrap();
    deck.package.remove_rel("", &app.id);
    let google = lines(&deck);
    assert!(google[0].1.starts_with("aaaaaa?aaa"), "{google:?}");
    // The box has a margin of 3.6 points at the top. A line has 28 * 1.2 * 1.15 points, which are 52
    // pixels or 39 points, and another one without more space has 45 pixels. All fonts are the same.
    let top = 100.0 + 3.6 + 9.0 + 28.0 * 0.96;
    let wanted = [top, top + 39.0, top + 2.0 * 39.0 + 9.75];
    assert_eq!(google.len(), 3);
    for ((y, text), wanted) in google.iter().zip(wanted) {
        assert!((y - wanted).abs() < 0.02, "{text} is at {y} and not at {wanted}");
    }
    // The link looks like other text, as the file says nothing else about it.
    let scene = deck.scene(0);
    let paragraphs = &scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs;
    let (plain, link) = (&paragraphs[0].pieces[0].style, &paragraphs[1].pieces[0].style);
    assert_eq!((link.color, link.underline), (plain.color, false));
    // It can get a line below it, and new links have the color for links.
    deck.change_text(0, shape(id), |body| {
        typing::change_letters(body, None, &LetterChange::Underline(true));
        let first = Some((Spot::new(0, 0), Spot::new(0, 3)));
        typing::change_letters(body, first, &LetterChange::Link(Some(rel.clone())));
    });
    let scene = deck.scene(0);
    let paragraphs = &scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs;
    assert!(paragraphs[1].pieces[0].style.underline);
    let (new, old) = (&paragraphs[0].pieces[0].style, &paragraphs[0].pieces[1].style);
    assert!(new.link.is_some() && new.underline && new.color != old.color);
    keep(&deck, "google");
}

/// The only version of a shape that Google Slides looks at, out of a file that was saved.
fn for_google(deck: &Deck, id: u32) -> Element {
    let package = Package::read(&deck.write().unwrap()).unwrap();
    let mut found = None;
    package.xml(deck.part(0)).unwrap().walk(&mut |e| {
        let own = |e: &Element| e.name == "p:sp" && e.find("cNvPr").and_then(|c| c.attr("id")) == Some(&id.to_string());
        // The last version is the one for programs that do not know everything.
        if own(e) {
            found = Some(e.clone());
        }
    });
    found.unwrap()
}

#[test]
fn files_go_back_to_google_as_they_were() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 40.0), 28.0);
    let part = deck.part(0).to_owned();
    let rel = deck.package.relate_outside(&part, "hyperlink", "https://example.com/");
    let text = format!(
        r#"<a:p><a:pPr><a:lnSpc><a:spcPct val="115000"/></a:lnSpc><a:spcBef><a:spcPts val="1000"/></a:spcBef><a:spcAft><a:spcPts val="1600"/></a:spcAft></a:pPr><a:r><a:rPr sz="2800"><a:uFill><a:noFill/></a:uFill><a:hlinkClick r:id="{rel}"/></a:rPr><a:t>Hello</a:t></a:r></a:p><a:p><a:r><a:rPr sz="2000"/><a:t>you</a:t></a:r></a:p>"#,
    );
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        body.children.extend(build(&format!("<a:txBody>{text}</a:txBody>")).children);
    });
    // Files of other programs get versions, but what is there stays the same.
    let app = deck.package.rels("").into_iter().find(|rel| rel.kind == "extended-properties").unwrap();
    deck.package.remove_rel("", &app.id);
    let mut deck = Deck::new(deck.package).unwrap();
    let slide = |deck: &Deck| Package::read(&deck.write().unwrap()).unwrap().xml(&part).unwrap().to_bytes();
    assert_ne!(slide(&deck), deck.root(0).to_bytes());
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());

    let master = deck.package.names().find(|name| name.ends_with("slideMaster1.xml")).unwrap().to_owned();
    let tree = deck.package.xml_mut(&master).unwrap().child_mut("p:cSld").unwrap();
    let named = r#"<p:sp><p:nvSpPr><p:cNvPr id="99" name="Google Shape;6;p1"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>"#;
    tree.child_mut("p:spTree").unwrap().push(build(named));
    let saved = for_google(&deck, id);
    let body = saved.child("p:txBody").unwrap();
    let first = body.child("a:p").unwrap().child("a:pPr").unwrap();
    let value = |path: [&str; 2]| first.at(&path).unwrap().attr("val").unwrap().to_owned();
    // A line of 38.64 points has 52 pixels, which are 39 points. 16 points are 21 whole pixels.
    assert_eq!(value(["a:lnSpc", "a:spcPct"]), "116071");
    assert_eq!(value(["a:spcAft", "a:spcPts"]), "1575");
    // The space above the first paragraph is 13 pixels, and goes to the 3.6 points at the edge.
    assert_eq!(value(["a:spcBef", "a:spcPts"]), "0");
    assert_eq!(body.child("a:bodyPr").unwrap().number("tIns"), Some((3.6 + 9.75) * 12700.0));

    // The link has the color of the text, and the slide says so in the only way that works.
    let map = |deck: &Deck| {
        let package = Package::read(&deck.write().unwrap()).unwrap();
        let map = package.xml(deck.part(0)).unwrap().at(&["p:clrMapOvr", "a:overrideClrMapping"]).cloned();
        map.map(|map| (map.attr("hlink").unwrap().to_owned(), map.attr("tx1").unwrap().to_owned()))
    };
    assert_eq!(map(&deck), Some(("dk1".to_owned(), "dk1".to_owned())));
    // It looks the same after opening it here, and nothing piles up.
    let again = reopen(&deck);
    let lines = |deck: &Deck| {
        let mut lines = Lines(Vec::new());
        render::draw(&deck.package, &deck.scene(0), &mut lines, Transform::identity());
        lines.0
    };
    assert_eq!(lines(&deck), lines(&again));
    assert_eq!(slide(&deck), slide(&again));
    deck.change_text(0, shape(id), |body| typing::change_letters(body, None, &LetterChange::Color(RED)));
    assert_eq!(map(&deck), None);
}

#[test]
fn versions_for_other_programs_keep_what_is_there() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 40.0), 20.0);
    write(&mut deck, 0, shape(id), "Hello");
    let part = deck.part(0).to_owned();
    let versions = |file: &[u8]| {
        let mut count = 0;
        let package = Package::read(file).unwrap();
        package.xml(&part).unwrap().walk(&mut |e| count += (e.name == "mc:Choice") as usize);
        count
    };
    // A gray picture gets a new file for Canva and Google Slides.
    let picture = deck.add_picture(0, &picture(40, 40), frame(50.0, 200.0, 40.0, 40.0));
    let gray = build(r#"<a:blip><a:grayscl/></a:blip>"#).children;
    let node = quickslides::edit::shape_mut(deck.root_mut(0), picture).unwrap();
    node.at_mut(&["p:blipFill", "a:blip"]).unwrap().children.extend(gray);
    let files = |deck: &Deck| deck.package.rels(&part).len();

    // One for Canva and one for PowerPoint. Google Slides takes what is left.
    let file = deck.write().unwrap();
    assert_eq!(versions(&file), 4);
    assert_eq!(Package::read(&file).unwrap().rels(&part).len(), files(&deck) + 1);
    let copy = Deck::new(Package::read(&file).unwrap()).unwrap();
    assert_eq!(copy.root(0).to_bytes(), deck.root(0).to_bytes());
    assert_eq!(files(&copy), files(&deck));
    assert_eq!(versions(&copy.write().unwrap()), 4);
}

/// Puts shapes on the first slide as they are in files.
fn insert(deck: &mut Deck, shapes: &str) {
    let tree = deck.root_mut(0).at_mut(&["p:cSld", "p:spTree"]).unwrap();
    tree.children.extend(build(&format!("<p:spTree>{shapes}</p:spTree>")).children);
}

/// A shape 200 points wide and 100 points high.
fn box_at(id: u32, x: i64, look: &str, text: &str) -> String {
    let (x, y, w, h) = (x * 12_700, 100 * 12_700, 200 * 12_700, 100 * 12_700);
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Box"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>{look}</p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p>{text}</a:p></p:txBody></p:sp>"#
    )
}

const RECTANGLE: &str = r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#;

#[test]
fn copies_for_other_programs_have_only_what_those_know() {
    let mut deck = new_deck();
    let part = deck.part(0).to_owned();
    let icon = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#C81E1E"/></svg>"##;
    let icon = deck.add_media(icon.as_bytes(), "svg", "image/svg+xml");
    let icon = deck.package.relate(&part, "image", &icon);
    let link = deck.package.relate_outside(&part, "hyperlink", "https://example.com/");
    // A shape without a form, an icon without a picture, and a table whose style is not in the file.
    let hollow = r#"<a:rPr><a:ln w="12700"><a:solidFill><a:srgbClr val="C81E1E"/></a:solidFill></a:ln><a:noFill/></a:rPr>"#;
    let text = format!(
        r#"<a:r>{hollow}<a:t>Hollow</a:t></a:r><a:r><a:rPr><a:hlinkClick r:id="{link}"/></a:rPr><a:t>link</a:t></a:r>"#
    );
    insert(&mut deck, &box_at(50, 20, "", &text));
    insert(&mut deck, &format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="51" name="Icon"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip><a:extLst><a:ext uri="{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}"><asvg:svgBlip xmlns:asvg="http://schemas.microsoft.com/office/drawing/2016/SVG/main" r:embed="{icon}"/></a:ext></a:extLst></a:blip><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="3810000" y="1270000"/><a:ext cx="1270000" cy="1270000"/></a:xfrm>{RECTANGLE}</p:spPr></p:pic>"#
    ));
    let table = deck.add_table(0, 2, 2, frame(20.0, 300.0, 200.0, 60.0));
    let grid = "{5940675A-B579-460E-94D1-54222C63F5DA}";
    deck.root_mut(0).walk_mut(&mut |e| {
        if e.name == "a:tableStyleId" {
            *e = Element::new("a:tableStyleId").with_text(grid);
        }
    });
    let app = "<Properties><Application>Microsoft Office PowerPoint</Application></Properties>";
    deck.package.xml_mut("docProps/app.xml").into_iter().for_each(|e| *e = build(app));
    let deck = Deck::new(deck.package).unwrap();
    assert!(deck.scene(0).shape(table).is_some());
    assert_eq!(pixel(&deck, 0, 350.0, 150.0), RED);

    // Such a copy stays one when it is opened.
    let deck = Deck::new(Package::read(&deck.write().unwrap()).unwrap()).unwrap();
    let copy = &deck.package;
    let mut pictures = Vec::new();
    copy.xml(&part).unwrap().walk(&mut |e| pictures.extend((e.name == "a:blip").then(|| e.attr("r:embed"))));
    let picture = copy.rel(&part, pictures[0].unwrap()).unwrap().target;
    assert!(picture.ends_with(".png") && copy.contains(&picture), "{picture}");
    let styles = copy.xml("ppt/tableStyles.xml").unwrap();
    assert!(styles.all("a:tblStyle").any(|style| style.attr("styleId") == Some(grid)));

    let saved = for_google(&deck, 50);
    assert!(saved.at(&["p:spPr", "a:prstGeom"]).is_some());
    let mut colors = Vec::new();
    saved.walk(&mut |e| {
        if e.name == "a:rPr" {
            assert!(e.child("a:ln").is_none() && e.child("a:noFill").is_none());
            colors.extend(e.at(&["a:solidFill", "a:srgbClr"]).and_then(|c| c.attr("val")).map(str::to_owned));
        }
    });
    let blue = deck.scene(0).palette.named("hlink").unwrap();
    assert_eq!(colors, ["C81E1E".to_owned(), blue.hex()]);
}

#[test]
fn files_from_powerpoint_look_like_there() {
    let mut deck = new_deck();
    let app = "<Properties><Application>Microsoft Office PowerPoint</Application></Properties>";
    deck.package.xml_mut("docProps/app.xml").into_iter().for_each(|e| *e = build(app));
    let letters = r#"<a:rPr sz="2000"><a:latin typeface="Arial"/></a:rPr><a:t>a a a a a a a a a a a</a:t>"#;
    // Room at the right of a paragraph makes its lines shorter.
    insert(&mut deck, &box_at(50, 20, RECTANGLE, &format!("<a:r>{letters}</a:r>")));
    insert(&mut deck, &box_at(51, 230, RECTANGLE, &format!(r#"<a:pPr marR="1270000"/><a:r>{letters}</a:r>"#)));
    // A line break in large letters does not make the line before it higher.
    let small = r#"<a:rPr sz="1000"/><a:t>x</a:t>"#;
    let text = |size: u32| format!(r#"<a:r>{small}</a:r><a:br><a:rPr sz="{size}"/></a:br><a:r>{small}</a:r>"#);
    insert(&mut deck, &box_at(52, 440, RECTANGLE, &text(1000)));
    insert(&mut deck, &box_at(53, 650, RECTANGLE, &text(6000)));
    // This shape looks like the background, and covers what is below it.
    let red = r#"<a:solidFill><a:srgbClr val="C81E1E"/></a:solidFill>"#;
    insert(&mut deck, &box_at(54, 20, &format!("{RECTANGLE}{red}"), ""));
    let covers = box_at(55, 120, RECTANGLE, "").replace("<p:sp>", r#"<p:sp useBgFill="1">"#);
    insert(&mut deck, &covers);
    deck.set_background(0, Some(Color::rgb(10, 200, 30)));
    let deck = reopen(&deck);
    let scene = deck.scene(0);
    let height = |id: u32| {
        let shape = scene.shape(id).unwrap();
        quickslides::text::TextLayout::new(shape.words.as_ref().unwrap(), shape.frame.w, shape.frame.h).height
    };
    assert!(height(51) > height(50) * 1.8, "{} {}", height(50), height(51));
    assert!(about(height(52), height(53)), "{} {}", height(52), height(53));
    assert_eq!(pixel(&deck, 0, 50.0, 190.0), RED);
    assert_eq!(pixel(&deck, 0, 200.0, 190.0), Color::rgb(10, 200, 30));

    // Lines end at the same words without this font, because the widths of its letters are known.
    let style = &scene.shape(50).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[0].style;
    let style = Style { latin: Some("Aptos".to_owned()), ..style.clone() };
    let width = quickslides::text::width_in(Maker::PowerPoint, "Hello", &style, false);
    assert!((width - 46.1).abs() < 0.3, "{width}");
}

#[test]
fn colors_and_turned_text_are_like_in_powerpoint() {
    let mut deck = new_deck();
    let app = "<Properties><Application>Microsoft Office PowerPoint</Application></Properties>";
    deck.package.xml_mut("docProps/app.xml").into_iter().for_each(|e| *e = build(app));
    let colors = |colors: &[&str], form: &str| {
        let stop = |(i, color): (usize, &&str)| {
            let place = i * 100_000 / (colors.len() - 1);
            format!(r#"<a:gs pos="{place}"><a:srgbClr val="{color}"/></a:gs>"#)
        };
        let stops: String = colors.iter().enumerate().map(stop).collect();
        format!("{RECTANGLE}<a:gradFill><a:gsLst>{stops}</a:gsLst>{form}</a:gradFill>")
    };
    let line = r#"<a:lin ang="0" scaled="0"/>"#;
    let circle = r#"<a:path path="circle"><a:fillToRect l="50000" t="50000" r="50000" b="50000"/></a:path>"#;
    insert(&mut deck, &box_at(50, 20, &colors(&["0000FF", "FFFF00"], line), "<a:r><a:t>x</a:t></a:r>"));
    insert(&mut deck, &box_at(51, 230, &colors(&["0000FF", "808080", "FFFF00"], line), ""));
    insert(&mut deck, &box_at(52, 440, &colors(&["0000FF", "808080", "FFFF00"], circle), ""));
    let turned = box_at(53, 650, RECTANGLE, "<a:r><a:t>Turned</a:t></a:r>");
    insert(&mut deck, &turned.replace("<a:bodyPr/>", r#"<a:bodyPr vert="vert270"><a:prstTxWarp prst="textArchUp"/></a:bodyPr>"#));
    // A table that says nothing about its look has lines.
    let cell = |more: &str| format!("<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Cell</a:t></a:r></a:p></a:txBody><a:tcPr{more}/></a:tc>");
    let cells = cell("") + &cell(r#" vert="vert""#);
    insert(&mut deck, &format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="54" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="1270000" y="3810000"/><a:ext cx="2540000" cy="508000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="1270000"/><a:gridCol w="1270000"/></a:tblGrid><a:tr h="508000">{cells}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
    ));
    let deck = reopen(&deck);

    // Two colors get brighter between them, three do not.
    let is_gray = |color: Color, value: u8| [color.r, color.g, color.b].iter().all(|c| c.abs_diff(value) < 6);
    let (two, three) = (pixel(&deck, 0, 120.0, 180.0), pixel(&deck, 0, 330.0, 180.0));
    assert!(is_gray(two, 188) && is_gray(three, 128), "{two:?} {three:?}");
    let (across, down) = (pixel(&deck, 0, 540.0 + 40.0, 150.0), pixel(&deck, 0, 540.0, 150.0 + 40.0));
    assert!(across.r.abs_diff(down.r) < 6 && across.r > 60, "{across:?} {down:?}");
    assert_eq!([100.0, 200.0, 300.0].map(|x| pixel(&deck, 0, x, 320.0).is_light()), [false; 3]);

    // The space around text belongs to the sides of its shape, not to its lines.
    let scene = deck.scene(0);
    let words = scene.shape(53).unwrap().words.as_ref().unwrap();
    assert_eq!((words.insets, words.insets_along()), ([7.2, 3.6, 7.2, 3.6], [3.6, 7.2, 3.6, 7.2]));
    let quickslides::scene::Body::Table(table) = &scene.shape(54).unwrap().body else { panic!() };
    assert_eq!(table.rows[0].cells[1].words.direction, quickslides::words::Direction::Down);

    // Google Slides knows neither, so it gets more colors, and text that already stands right.
    let copy = Deck::new(Package::read(&deck.write().unwrap()).unwrap()).unwrap();
    assert!(for_google(&copy, 50).at(&["p:spPr", "a:gradFill", "a:gsLst"]).unwrap().elements().count() > 8);
    let turned = for_google(&copy, 53);
    let frame = turned.at(&["p:txBody", "a:bodyPr"]).unwrap();
    assert!(frame.child("a:prstTxWarp").is_none());
    assert_eq!((frame.attr("lIns"), frame.attr("tIns")), (Some("45720"), Some("91440")));
    let colors = |deck: &Deck| deck.scene(0).shape(50).unwrap().fill.clone();
    assert_eq!(colors(&copy), colors(&deck));
}

#[test]
fn google_gets_fonts_and_lines_that_it_knows() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 100.0), 20.0);
    let plain = deck.add_text(0, frame(50.0, 300.0, 400.0, 40.0), 20.0);
    write(&mut deck, 0, shape(plain), "Plain");
    let text = r#"<a:p><a:pPr><a:lnSpc><a:spcPts val="3000"/></a:lnSpc></a:pPr><a:r><a:rPr sz="2000" b="1"><a:latin typeface="Source Sans Pro Black"/></a:rPr><a:t>One</a:t></a:r><a:br/><a:r><a:rPr sz="2000"><a:latin typeface="Selawik Semibold"/></a:rPr><a:t>two</a:t></a:r></a:p>"#;
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        body.children.extend(build(&format!("<a:txBody>{text}</a:txBody>")).children);
    });
    let saved = for_google(&deck, id);
    let paragraph = saved.find("a:p").or_else(|| saved.find("p")).unwrap();
    // 30 points are 1.25 times the usual height, and Google Slides would make 36 points of it.
    assert_eq!(paragraph.at(&["a:pPr", "a:lnSpc", "a:spcPct"]).unwrap().attr("val"), Some("125000"));
    let runs: Vec<&Element> = paragraph.all("a:r").filter_map(|r| r.child("a:rPr")).collect();
    let font = |run: &Element| run.child("a:latin").unwrap().attr("typeface").unwrap().to_owned();
    assert_eq!((font(runs[0]), font(runs[1])), ("Source Sans 3 Black".to_owned(), "Noto Sans SemiBold".to_owned()));
    // Bold would be less than black. The letters of the other font are wider, so they are closer
    // together, and the text is just as wide.
    assert_eq!((runs[0].attr("b"), runs[0].attr("spc")), (Some("0"), None));
    let own = deck.scene(0).shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[2].style.clone();
    let width = |font: &str, spacing: f64| {
        quickslides::text::width("two", &Style { latin: Some(font.to_owned()), spacing, ..own.clone() }, true)
    };
    let spacing = runs[1].number("spc").unwrap() / 100.0;
    assert!(spacing < -0.3, "{spacing}");
    let widths = format!("{} SemiBold", quickslides::text::SANS_WIDTHS);
    assert!((width("Selawik Semibold", 0.0) - width(&widths, spacing)).abs() < 0.05);

    // The box is wide enough for these letters, and grows to both sides when it is not.
    let width = |deck: &Deck| {
        let saved = for_google(deck, id);
        let place = saved.at(&["p:spPr", "a:xfrm"]).unwrap();
        let (off, ext) = (place.child("a:off").unwrap(), place.child("a:ext").unwrap());
        (off.number("x").unwrap() / 12700.0, ext.number("cx").unwrap() / 12700.0)
    };
    assert_eq!(width(&deck), (50.0, 400.0));
    let mut narrow = deck.clone();
    narrow.change_text(0, shape(id), |body| {
        typing::change_paragraphs(body, 0, 0, typing::ParagraphChange::Align(Align::Center));
        body.child_mut("a:bodyPr").unwrap().children.clear();
    });
    let lines = |deck: &Deck| {
        let scene = deck.scene(0);
        let found = scene.shape(id).unwrap();
        let layout = render::lay_out(found.words.as_ref().unwrap(), found.text_area);
        (layout.width, layout.baselines(0).count())
    };
    let tight = lines(&narrow).0 + 15.0;
    narrow.set_frame(0, id, frame(50.0, 100.0, tight, 100.0));
    assert_eq!(lines(&narrow).1, 2);
    let (x, w) = width(&narrow);
    assert!(w > tight && about(x + w / 2.0, 50.0 + tight / 2.0), "{x} {w}");

    // Other programs see what is here, and there is only one version once the file is open.
    assert!(for_google(&deck, plain).find("spcPct").is_some());
    let package = Package::read(&deck.write().unwrap()).unwrap();
    let mut versions = 0;
    package.xml(deck.part(0)).unwrap().walk(&mut |e| versions += (e.attr("Requires") == Some("a14")) as usize);
    assert_eq!(versions, 2);
    let again = reopen(&deck);
    assert_eq!(again.root(0).to_bytes(), deck.root(0).to_bytes());
    assert!(again.scene(0).shape(id).unwrap().takes_text());
    keep(&deck, "google-fonts");
}

#[test]
fn lines_and_arrows_stay_the_same_in_google() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 100.0), 20.0);
    write(&mut deck, 0, shape(id), "Wide words");
    let words = deck.scene(0).shape(id).unwrap().words.clone().unwrap();
    let width = |text: &str| quickslides::text::width(text, &words.paragraphs[0].pieces[0].style, true);
    // The second word nearly fits into the first line, and Google Slides might put it there.
    let room = width("Wide words") - 0.2;
    deck.set_frame(0, id, frame(50.0, 100.0, room + words.insets[0] + words.insets[2], 100.0));
    let runs = |deck: &Deck| -> Vec<(String, Option<f64>)> {
        let saved = for_google(deck, id);
        let runs = saved.child("p:txBody").unwrap().child("a:p").unwrap().all("a:r");
        runs.map(|run| (run.child("a:t").unwrap().text(), run.child("a:rPr").and_then(|e| e.number("spc")))).collect()
    };
    let saved = runs(&deck);
    let texts: Vec<&str> = saved.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(texts, ["Wide", " ", "words"]);
    // Nobody sees how wide the space at the end is, but nothing fits next to it.
    let space = saved[1].1.unwrap() / 100.0;
    assert!(width("Wide ") + space + width("words") > room + 5.0, "{space}");
    assert_eq!((saved[0].1.unwrap_or(0.0), saved[2].1.unwrap_or(0.0)), (0.0, 0.0));
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());

    // A text that nobody sees has only one version, whatever its lines are like.
    let blank = deck.add_text(0, frame(50.0, 300.0, 400.0, 100.0), 20.0);
    let line = r#"<a:p><a:pPr><a:lnSpc><a:spcPts val="3000"/></a:lnSpc></a:pPr><a:r><a:rPr sz="2000"/><a:t> </a:t></a:r></a:p>"#;
    deck.change_text(0, shape(blank), |body| {
        body.remove("a:p");
        body.push(build(line));
    });
    // Arrows at the start or at the end of a line.
    deck.add_line(0, frame(500.0, 100.0, 100.0, 0.0), Tip::Arrow);
    let line = deck.add_line(0, frame(500.0, 200.0, 100.0, 0.0), Tip::None);
    deck.set_line(0, line, LineChange::Start(Tip::Arrow));
    let package = Package::read(&deck.write().unwrap()).unwrap();
    let mut versions = 0;
    package.xml(deck.part(0)).unwrap().walk(&mut |e| versions += (e.attr("Requires") == Some("a14")) as usize);
    assert_eq!(versions, 3);
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "google-lines");
}

#[test]
fn files_from_canva_look_the_same_in_google() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 170.0, 200.0), 36.0);
    let paragraph = |inside: &str| {
        format!(r#"<a:p><a:pPr algn="ctr"><a:lnSpc><a:spcPts val="5040"/></a:lnSpc></a:pPr>{inside}</a:p>"#)
    };
    let run = |text: &str, more: &str| {
        let font = "Selawik";
        format!(r#"<a:r><a:rPr sz="3600" b="1"{more}><a:latin typeface="{font}"/><a:ea typeface="{font}"/></a:rPr><a:t>{text}</a:t></a:r>"#)
    };
    // The second letter is a Chinese one, and after it are two signs that share their room.
    let text = [
        paragraph(&run("A\u{865F}\u{300D}\u{3002}", "")),
        paragraph(""),
        paragraph(&run("ab", r#" spc="500""#)),
    ];
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        body.children.extend(build(&format!("<a:txBody>{}</a:txBody>", text.concat())).children);
    });
    let notes = r#"<Properties><property name="Producer"><vt:lpwstr>Canva</vt:lpwstr></property></Properties>"#;
    deck.package.insert_xml("docProps/custom.xml", build(notes), "application/vnd.openxmlformats-officedocument.custom-properties+xml");
    deck.package.relate("", "custom-properties", "docProps/custom.xml");
    let deck = reopen(&deck);

    let saved = for_google(&deck, id);
    let paragraphs: Vec<&Element> = saved.child("p:txBody").unwrap().all("a:p").collect();
    let runs = |paragraph: &Element| -> Vec<(String, String, Option<String>)> {
        let run = |run: &Element| {
            let style = run.child("a:rPr").unwrap();
            let [latin, asian] = ["a:latin", "a:ea"].map(|name| style.child(name).unwrap().attr("typeface").unwrap());
            assert_eq!(latin, asian);
            (run.child("a:t").unwrap().text(), latin.to_owned(), style.attr("spc").map(str::to_owned))
        };
        paragraph.all("a:r").map(run).collect()
    };
    let part = |text: &str, font: &str, space: Option<&str>| (text.to_owned(), font.to_owned(), space.map(str::to_owned));
    const CHINESE: &str = "Noto Sans SC";
    // A letter of the other font has as much room as the one here.
    let own = deck.scene(0).shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[0].style.clone();
    let space = |letter: &str, usual: f64| {
        let other = Style { latin: Some(quickslides::text::SANS_WIDTHS.to_owned()), ..own.clone() };
        let more = quickslides::text::width(letter, &own, true) - quickslides::text::width(letter, &other, true);
        assert!(more.abs() > 0.01);
        ((usual + more) * 100.0).round().to_string()
    };
    assert_eq!(runs(paragraphs[0]), [
        part("A", "Noto Sans", Some(&space("A", 0.0))),
        part("\u{865F}", CHINESE, None),
        part("\u{300D}", CHINESE, Some("-1800")),
        part("\u{3002}", CHINESE, None),
    ]);
    // The space after the last letter would move the line to the left.
    assert_eq!(runs(paragraphs[2]), [
        part("a", "Noto Sans", Some(&space("a", 5.0))),
        part("b", "Noto Sans", Some(&space("b", 0.0))),
    ]);
    // All lines are just as high, which are 67 pixels, and nothing is between them.
    for paragraph in &paragraphs {
        let value = |path: [&str; 2]| paragraph.child("a:pPr").unwrap().at(&path).unwrap().attr("val");
        assert_eq!(value(["a:lnSpc", "a:spcPct"]), Some("116319"));
        assert_eq!(value(["a:spcBef", "a:spcPts"]), Some("0"));
    }
    assert_eq!(paragraphs[1].child("a:endParaRPr").unwrap().attr("sz"), Some("3600"));
    // It is all as before when it is open here again.
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "google-canva");
}

/// The version of a text that is only for Canva.
fn for_canva(deck: &Deck, id: u32) -> Element {
    let package = Package::read(&deck.write().unwrap()).unwrap();
    let mut found = None;
    package.xml(deck.part(0)).unwrap().walk(&mut |e| {
        let shape = e.elements().next().filter(|_| e.attr("Requires") == Some("canva"));
        let is_it = |e: &&Element| e.find("cNvPr").and_then(|c| c.attr("id")) == Some(&id.to_string());
        found = found.take().or(shape.filter(is_it).cloned());
    });
    found.unwrap()
}

#[test]
fn canva_gets_texts_that_it_puts_in_the_same_place() {
    // This page is one and a half times as large in Canva, but not the edges of text.
    const SCALE: f64 = 1.5;
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 400.0, 100.0), 30.0);
    let line = |inside: &str, style: &str| format!("<a:p><a:pPr {style}>{inside}</a:pPr><a:r><a:rPr sz=\"3000\"/><a:t>Some words</a:t></a:r></a:p>");
    let set = |deck: &mut Deck, text: String| {
        deck.change_text(0, shape(id), |body| {
            body.remove("a:p");
            body.children.extend(build(&format!("<a:txBody>{text}</a:txBody>")).children);
            let place = body.child_mut("a:bodyPr").unwrap();
            [("lIns", 91440), ("tIns", 254000), ("rIns", 91440)].into_iter().for_each(|(name, inset)| place.set(name, inset));
        });
    };
    let gap = r#"<a:lnSpc><a:spcPct val="150000"/></a:lnSpc><a:spcAft><a:spcPts val="1000"/></a:spcAft>"#;
    set(&mut deck, line(gap, "") + &line(gap, ""));
    let version = for_canva(&deck, id);
    let inset = |version: &Element, name: &str| version.child("p:txBody").unwrap().child("a:bodyPr").unwrap().number(name).unwrap() / 12700.0;
    assert!(about(inset(&version, "lIns"), 7.2 * SCALE) && about(inset(&version, "rIns"), 7.2 * SCALE));

    // Canva puts the first baseline where a line of the usual height would have it.
    let scene = deck.scene(0);
    let words = scene.shape(id).unwrap().words.clone().unwrap();
    let layout = render::lay_out(&words, [0.0, 0.0, 400.0, 100.0]);
    let own: Vec<f64> = (0..2).map(|index| layout.baselines(index).next().unwrap().0).collect();
    let second = version.child("p:txBody").unwrap().all("a:p").nth(1).unwrap().child("a:pPr").unwrap().clone();
    let value = |path: [&str; 2]| second.at(&path).unwrap().number("val").unwrap();
    // All of this is in points on the page here. The middle of the first line stays when lines are higher.
    let height = value(["a:lnSpc", "a:spcPct"]) / 1e5 * 36.0;
    let reach = quickslides::text::reach_of(&words.paragraphs[0].pieces[0].style);
    let baseline = quickslides::text::canva_baseline((height * SCALE) as f32, (30.0 * SCALE) as f32, reach) as f64 / SCALE;
    let first = inset(&version, "tIns") / SCALE + (36.0 - height) / 2.0 + baseline;
    assert!((first - own[0]).abs() < 0.01, "{first} is not {}", own[0]);
    // A gap has whole pixels.
    let next = first + height + value(["a:spcBef", "a:spcPts"]) / 100.0;
    assert!((next - own[1]).abs() < 0.3, "{next} is not {}", own[1]);

    // A list begins further to the left there, and its text is where it is here.
    let list = r#"<a:buFont typeface="Arial"/><a:buChar char="&#8226;"/>"#;
    set(&mut deck, line(list, r#"marL="285750" indent="-285750""#));
    let version = for_canva(&deck, id);
    let place = version.find("a:pPr").or_else(|| version.find("pPr")).unwrap();
    let start = place.number("marL").unwrap() + place.number("indent").unwrap();
    let x = version.find("off").unwrap().number("x").unwrap();
    let text = (x + start) / 12700.0 + inset(&version, "lIns") / SCALE + 0.95 * 30.0 * SCALE;
    assert!((text - (50.0 + 7.2 + 22.5)).abs() < 0.1, "{text}");

    // Without a bullet it does not move the text at all, so the box has to begin where the first line does.
    set(&mut deck, line("<a:buNone/>", r#"marL="685800" indent="-228600""#));
    let version = for_canva(&deck, id);
    let text = version.find("off").unwrap().number("x").unwrap() / 12700.0 + inset(&version, "lIns") / SCALE;
    assert!((text - (50.0 + 7.2 + 54.0 - 18.0)).abs() < 0.1, "{text}");

    // Nothing of this is left when the file is open again.
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "canva");
}

#[test]
fn canva_gets_letters_and_lines_that_end_in_the_same_place() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 600.0, 100.0), 40.0);
    let set = |deck: &mut Deck, text: &str, align: &str| {
        let text = format!(r#"<a:p><a:pPr algn="{align}"/><a:r><a:rPr sz="4000"><a:latin typeface="Arial"/></a:rPr><a:t>{text}</a:t></a:r></a:p>"#);
        deck.change_text(0, shape(id), |body| {
            body.remove("a:p");
            body.push(build(&text));
        });
    };
    let runs = |deck: &Deck| -> Vec<(String, Option<f64>)> {
        let version = for_canva(deck, id);
        let runs = version.child("p:txBody").unwrap().child("a:p").unwrap().elements().filter(|e| e.name != "a:pPr");
        let text = |e: &Element| e.child("a:t").map_or("/".to_owned(), Element::text);
        runs.map(|e| (text(e), e.child("a:rPr").and_then(|style| style.number("spc")))).collect()
    };
    // It has no kerning, but one space for all letters. Spaces at the end would move the text to the
    // left.
    set(&mut deck, "ATo  ", "ctr");
    let style = deck.scene(0).shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[0].style.clone();
    let width = |text: &str, kerning: bool| quickslides::text::width(text, &style, kerning);
    let own = quickslides::text::width_in(Maker::PowerPoint, "ATo", &style, true);
    let more = own - width("ATo", false);
    assert!(more < -2.0);
    assert_eq!(runs(&deck), [("ATo".to_owned(), Some((more / 2.0 * 100.0).round()))]);

    // It takes the size and the font of most letters for all of a line. So letters of another size get
    // a box of their own right there, and all get the same font.
    let two = r#"<a:p><a:r><a:rPr sz="4000"/><a:t>nnn</a:t></a:r><a:r><a:rPr sz="2000"/><a:t>nnn</a:t></a:r><a:r><a:rPr sz="2000"><a:latin typeface="Georgia"/></a:rPr><a:t>n</a:t></a:r></a:p>"#;
    deck.change_text(0, shape(id), |body| {
        body.remove("a:p");
        body.push(build(two));
    });
    let mut boxes = Vec::new();
    for_canva(&deck, id + 1_000_000).walk(&mut |e| boxes.extend((e.name == "p:sp").then(|| e.clone())));
    let place = |e: &Element| e.find("off").unwrap().number("x").unwrap() / 12700.0;
    let text = |e: &Element| {
        let mut text = String::new();
        e.walk(&mut |e| text.extend((e.name == "a:t").then(|| e.text())));
        text
    };
    assert_eq!(boxes.iter().map(text).collect::<Vec<String>>(), ["nnn", "nnnn"]);
    let large = deck.scene(0).shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[0].style.clone();
    let wide = quickslides::text::width("nnn", &large, true);
    assert!((place(&boxes[1]) - place(&boxes[0]) - wide).abs() < 0.1);
    let mut fonts = Vec::new();
    boxes[1].walk(&mut |e| fonts.extend((e.name == "a:latin").then(|| e.attr("typeface").unwrap().to_owned())));
    assert!(!fonts.contains(&"Georgia".to_owned()), "{fonts:?}");

    // Google Slides does not end a line at a hyphen, but browsers do.
    let named = r#"<p:sp><p:nvSpPr><p:cNvPr id="99" name="Google Shape;6;p1"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/></p:sp>"#;
    let master = "ppt/slideMasters/slideMaster1.xml";
    deck.package.xml_mut(master).unwrap().at_mut(&["p:cSld", "p:spTree"]).unwrap().push(build(named));
    let app = deck.package.rels("").into_iter().find(|rel| rel.kind == "extended-properties").unwrap();
    deck.package.remove_rel("", &app.id);
    set(&mut deck, "nnn nnn-nnn", "l");
    deck.set_frame(0, id, frame(50.0, 100.0, width("nnn nnn-n", true) + 14.4, 100.0));
    let texts: Vec<String> = runs(&deck).into_iter().map(|(text, _)| text).collect();
    assert_eq!(texts.concat(), "nnn /nnn-nnn");
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
}

#[test]
fn text_in_shapes_gets_its_own_box_in_canva() {
    let mut deck = new_deck();
    let id = deck.add_shape(0, "ellipse", frame(100.0, 100.0, 200.0, 100.0));
    write(&mut deck, 0, shape(id), "Round");
    let scene = deck.scene(0);
    let [left, top, right, _] = scene.shape(id).unwrap().text_area;
    // The group has a number of its own.
    let group = for_canva(&deck, id + 1_000_000);
    assert_eq!(group.name, "p:grpSp");
    let shapes: Vec<&Element> = group.all("p:sp").collect();
    let [outside, inside] = shapes[..] else { panic!("{group:?}") };
    let has_outline = |e: &Element, name: &str| e.at(&["p:spPr", "a:prstGeom"]).unwrap().attr("prst") == Some(name);
    assert!(has_outline(outside, "ellipse") && outside.child("p:txBody").is_none());
    assert!(has_outline(inside, "rect") && inside.at(&["p:spPr", "a:noFill"]).is_some());
    let place = quickslides::scene::read_frame(inside.at(&["p:spPr", "a:xfrm"]).unwrap());
    assert!(about(place.x, 100.0 + left) && about(place.w, right - left) && place.y <= 100.0 + top + 0.1);
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "canva-shapes");
}

#[test]
fn canva_gets_simple_shapes_for_what_it_does_not_know() {
    let mut deck = new_deck();
    // It would draw a line from corner to corner of a box that is as high as the line. So the line and
    // its tip become shapes, and their group gets a number of its own.
    let line = deck.add_line(0, frame(100.0, 100.0, 200.0, 0.0), Tip::Arrow);
    let forms = for_canva(&deck, line + 1_000_000);
    let mut count = 0;
    forms.walk(&mut |e| {
        assert!(e.name != "p:cxnSp" && e.name != "a:prstGeom");
        count += (e.name == "a:custGeom") as usize;
    });
    assert_eq!(count, 2);

    // Signs that it does not have get a box of their own.
    let list = |sign: &str| format!(
        r#"<a:p><a:pPr marL="228600" indent="-228600"><a:buFont typeface="{}"/><a:buChar char="{sign}"/></a:pPr><a:r><a:rPr sz="2000"/><a:t>First</a:t></a:r></a:p>"#,
        if sign.is_ascii() { "Wingdings" } else { "Arial" }
    );
    let id = deck.add_text(0, frame(50.0, 200.0, 400.0, 60.0), 20.0);
    let texts = |deck: &mut Deck, sign: &str| -> Vec<String> {
        deck.change_text(0, shape(id), |body| {
            body.remove("a:p");
            body.push(build(&list(sign)));
        });
        let id = if sign == "\u{2022}" { id } else { id + 1_000_000 };
        let mut texts = Vec::new();
        for_canva(deck, id).walk(&mut |e| texts.extend((e.name == "a:t").then(|| e.text())));
        texts
    };
    assert_eq!(texts(&mut deck, "\u{2022}"), ["First"]);
    assert_eq!(texts(&mut deck, "\u{2013}"), ["First", "\u{2013}"]);
    // A sign that only fonts for signs have is drawn.
    assert_eq!(texts(&mut deck, "v"), ["First"]);
    assert!(for_canva(&deck, id + 1_000_000).find("custGeom").is_some());

    // It gives all parts of a shape the same color.
    let can = deck.add_shape(0, "can", frame(500.0, 100.0, 100.0, 100.0));
    let mut fills = Vec::new();
    for_canva(&deck, can + 1_000_000).walk(&mut |e| {
        assert_ne!(e.name, "a:prstGeom");
        fills.extend(e.child("a:custGeom").and(e.child("a:solidFill")).map(|fill| fill.elements().next().unwrap().attr("val").unwrap().to_owned()));
    });
    assert!(fills.len() == 2 && fills[0] != fills[1], "{fills:?}");

    // It has no columns. Nor does it know how the colors of diagrams are meant.
    let id = deck.add_text(0, frame(50.0, 300.0, 400.0, 30.0), 20.0);
    deck.change_text(0, shape(id), |body| {
        body.child_mut("a:bodyPr").unwrap().set("numCol", 2);
        body.remove("a:p");
        let color = r#"<a:solidFill><a:schemeClr val="accent1"><a:hueOff val="5400000"/></a:schemeClr></a:solidFill>"#;
        ["Left", "Right"].iter().for_each(|text| body.push(build(&format!(r#"<a:p><a:r><a:rPr sz="2000">{color}</a:rPr><a:t>{text}</a:t></a:r></a:p>"#))));
    });
    let version = for_canva(&deck, id + 1_000_000);
    let mut places = Vec::new();
    version.walk(&mut |e| {
        assert_ne!(e.name, "a:hueOff");
        places.extend((e.name == "p:sp").then(|| e.find("off").unwrap().number("x").unwrap() / 12700.0));
    });
    assert!((places[1] - places[0] - (400.0 - 14.4) / 2.0).abs() < 0.1, "{places:?}");
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "canva-lines");
}

#[test]
fn canva_gets_tables_that_say_everything() {
    let mut deck = new_deck();
    let id = deck.add_table(0, 2, 2, frame(100.0, 100.0, 400.0, 60.0));
    write(&mut deck, 0, Target { shape: id, cell: Some((1, 0)) }, "Cell");
    let version = for_canva(&deck, id);
    let mut cells = Vec::new();
    version.walk(&mut |e| cells.extend((e.name == "a:tc").then(|| e.clone())));
    assert_eq!(cells.len(), 4);
    let sides = ["marL", "marR", "marT", "marB"];
    let edge = cells[0].child("a:tcPr").unwrap().number("marL").unwrap();
    for cell in &cells {
        let look = cell.child("a:tcPr").unwrap();
        // It has one distance for all sides of all cells, and draws black lines where nothing is said.
        assert!(sides.iter().all(|side| look.number(side) == Some(edge)));
        assert!(["a:lnL", "a:lnR", "a:lnT", "a:lnB"].iter().all(|line| look.child(line).unwrap().number("w").is_some()));
        assert!(look.child("a:solidFill").is_some());
    }
    // There is less room between the text and the borders than here, or the row would get higher.
    let edge = edge / 12700.0 / 1.5;
    assert!(edge * 2.0 + 18.0 * 1.2 <= 30.0 && edge < 7.0, "{edge}");
    // So spaces that are as wide in all fonts move the text to where it is here.
    let mut paragraphs = cells[2].child("a:txBody").unwrap().all("a:p");
    let texts: Vec<Element> = paragraphs.find(|e| e.all("a:r").count() > 1).unwrap().all("a:r").cloned().collect();
    let [space, text] = &texts[..] else { panic!("{texts:?}") };
    let share = |letter: char| match letter {
        '\u{2003}' => 1.0,
        '\u{2002}' => 0.5,
        '\u{2004}' => 1.0 / 3.0,
        '\u{2005}' => 0.25,
        '\u{2006}' => 1.0 / 6.0,
        '\u{2009}' => 0.2,
        '\u{200A}' => 0.1,
        other => panic!("{other:?}"),
    };
    let wide: f64 = space.child("a:t").unwrap().text().chars().map(share).sum::<f64>() * 18.0;
    assert!((edge + wide - 7.2).abs() < 1.0, "{edge} and {wide}");
    assert_eq!(text.child("a:t").unwrap().text(), "Cell");
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
    keep(&deck, "canva-table");
}

#[test]
fn canva_gets_the_size_of_boxes_and_empty_lines() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 300.0, 40.0), 30.0);
    let set = |deck: &mut Deck, wrap: &str, text: &str| {
        deck.change_text(0, shape(id), |body| {
            body.remove("a:p");
            body.children.extend(build(&format!("<a:txBody>{text}</a:txBody>")).children);
            body.child_mut("a:bodyPr").unwrap().set("wrap", wrap);
        });
    };
    // PowerPoint moves some letters closer together, also in boxes that are as wide as their text.
    let line = r#"<a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="3000" kern="1200"><a:latin typeface="Arial"/></a:rPr><a:t>AVAVAVAVAV</a:t></a:r></a:p>"#;
    set(&mut deck, "none", line);
    if quickslides::text::has_font("Arial") {
        let style = for_canva(&deck, id).find("rPr").unwrap().clone();
        assert!(style.number("spc").unwrap() < -50.0, "{style:?}");
    }
    // Two lines and an empty one are in a box that is only as high as one.
    let many = r#"<a:p><a:r><a:rPr sz="3000"/><a:t>Many words that need two lines here</a:t></a:r></a:p><a:p><a:endParaRPr/></a:p><a:p><a:r><a:rPr sz="3000"/><a:t>End</a:t></a:r></a:p>"#;
    set(&mut deck, "square", many);
    let version = for_canva(&deck, id);
    let height = version.at(&["p:spPr", "a:xfrm", "a:ext"]).unwrap().number("cy").unwrap() / 12_700.0;
    assert!(height > 30.0 * 1.2 * 3.0, "{height}");
    let paragraphs: Vec<&Element> = version.child("p:txBody").unwrap().all("a:p").collect();
    let scene = deck.scene(0);
    let own = &scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs[1].end;
    assert_eq!(paragraphs[1].child("a:endParaRPr").unwrap().number("sz"), Some(own.size * 100.0));
    // Some letters become others, which can be longer.
    set(&mut deck, "none", "<a:p><a:r><a:rPr sz=\"3000\" cap=\"all\"/><a:t>Stra\u{DF}e \u{149}</a:t></a:r></a:p>");
    for_canva(&deck, id);
}

#[test]
fn canva_gets_other_fonts_for_cambria() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 100.0, 300.0, 90.0), 30.0);
    let mut font = |text: &str| {
        let line = format!("<a:p><a:r><a:rPr sz=\"2000\"><a:latin typeface=\"Cambria\"/></a:rPr><a:t>{text}</a:t></a:r></a:p>");
        deck.change_text(0, shape(id), |body| {
            body.remove("a:p");
            body.children.push(Node::Element(build(&line)));
        });
        for_canva(&deck, id).find("latin").unwrap().attr("typeface").unwrap().to_owned()
    };
    assert_eq!(font("Usual letters"), "Caladea");
    assert_eq!(font("2\u{3B1}, more"), "Caladea");
    // That one has no such letters.
    assert_eq!(font("\u{41F}\u{440}\u{438}\u{43C}\u{435}\u{440} 1"), "Times New Roman");
    // The lines are where that font puts them, not where this computer would.
    let own = deck.scene(0).shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].end.clone();
    let look = Style { latin: Some("Cambria".to_owned()), ..own };
    assert_eq!(quickslides::canva_text::reach_there(&look), (0.9, 0.25));
}

#[test]
fn greek_rows_do_not_grow_in_canva() {
    // These letters only just fit, and Canva takes them for wider ones.
    let text = "\u{3C0}\u{3B5}\u{3C1}\u{3B9}\u{3C3}\u{3C3}\u{3CC}\u{3C4}\u{3B5}\u{3C1}\u{3B5}\u{3C2} \u{3BB}\u{3AD}\u{3BE}\u{3B5}\u{3B9}\u{3C2}";
    let mut deck = new_deck();
    let other = deck.add_text(0, frame(0.0, 0.0, 100.0, 50.0), 18.0);
    let own = deck.scene(0).shape(other).unwrap().words.as_ref().unwrap().paragraphs[0].end.clone();
    // The first row is bold.
    let look = Style { latin: Some("Arial".to_owned()), bold: true, ..own };
    let wide = quickslides::text::width(text, &look, true) + 7.2 * 2.0 + 3.0;
    let id = deck.add_table(0, 1, 1, frame(100.0, 100.0, wide, 30.0));
    let cell = Target { shape: id, cell: Some((0, 0)) };
    write(&mut deck, 0, cell, text);
    deck.change_text(0, cell, |body| body.walk_mut(&mut |e| {
        if e.name == "a:rPr" {
            e.children = build("<a:rPr><a:latin typeface=\"Arial\"/></a:rPr>").children;
        }
    }));
    let mut inside = String::new();
    for_canva(&deck, id + 1_000_000).find("tbl").unwrap().walk(&mut |e| inside += &e.text());
    assert!(!inside.contains(text), "{inside}");
}

#[test]
fn rows_do_not_grow_in_canva() {
    if !quickslides::text::has_font("Calibri") {
        return;
    }
    // This only just fits into its cell. Canva would think that it needs a second line.
    let mut deck = new_deck();
    let other = deck.add_text(0, frame(0.0, 0.0, 100.0, 50.0), 18.0);
    let own = deck.scene(0).shape(other).unwrap().words.as_ref().unwrap().paragraphs[0].end.clone();
    let look = Style { latin: Some("Calibri".to_owned()), ..own };
    let wide = quickslides::text::width("Illuminated windows", &look, true) + 7.2 * 2.0 + 1.0;
    let id = deck.add_table(0, 1, 3, frame(100.0, 100.0, wide, 90.0));
    for (row, text) in ["One", "Illuminated windows", "Up"].into_iter().enumerate() {
        let cell = Target { shape: id, cell: Some((row, 0)) };
        write(&mut deck, 0, cell, text);
        deck.change_text(0, cell, |body| body.walk_mut(&mut |e| {
            if e.name == "a:rPr" {
                e.children = build("<a:rPr><a:latin typeface=\"Calibri\"/></a:rPr>").children;
            }
        }));
    }
    let mut row = 0;
    deck.root_mut(0).walk_mut(&mut |e| {
        if e.name == "a:tcPr" {
            row += 1;
            if row == 3 { e.set("vert", "vert270") }
        }
    });
    let all = |version: &Element, name: &str| {
        let mut all = Vec::new();
        version.walk(&mut |e| all.extend((e.name == name).then(|| e.clone())));
        all
    };
    let text = |e: &Element| {
        let mut text = String::new();
        e.walk(&mut |e| text += &e.text());
        text
    };
    let version = for_canva(&deck, id + 1_000_000);
    // So the text lies on the table, and so does one that is turned.
    let table = &all(&version, "a:tbl")[0];
    let inside = text(table);
    assert!(inside.contains("One") && !inside.contains("windows") && !inside.contains("Up"));
    let heights: Vec<f64> = table.all("a:tr").map(|row| row.number("h").unwrap()).collect();
    assert!(heights.len() == 3 && heights.iter().all(|height| (height - heights[0]).abs() < 2.0));
    let [first, second] = &all(&version, "p:sp")[..] else { panic!() };
    let turn = |shape: &Element| shape.at(&["p:spPr", "a:xfrm"]).unwrap().number("rot").unwrap_or(0.0);
    let (turned, windows) = if turn(first) == 0.0 { (second, first) } else { (first, second) };
    assert!(text(windows).contains("Illuminated windows") && text(turned).contains("Up"));
    assert_eq!(turn(turned), 270.0 * 60000.0);
    // It is where the second row is.
    let place = windows.at(&["p:spPr", "a:xfrm", "a:off"]).unwrap().number("y").unwrap() / 12700.0;
    assert!((125.0..165.0).contains(&place), "{place}");
    keep(&deck, "canva-rows");

    // The same is true for the table that PowerPoint adds to one with formulas.
    let tree = deck.root_mut(0).at_mut(&["p:cSld", "p:spTree"]).unwrap();
    let Some(Node::Element(table)) = tree.children.pop() else { panic!() };
    let formula = r#"<a14:m><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"/></a14:m>"#;
    let text = String::from_utf8(table.to_bytes()).unwrap();
    let newer = text.split_once("?>").unwrap().1.replacen("</a:p>", &format!("{formula}</a:p>"), 1);
    let mut versions = build(&format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main"><mc:Choice Requires="a14">{newer}</mc:Choice><mc:Fallback/></mc:AlternateContent>"#
    ));
    versions.child_mut("mc:Fallback").unwrap().push(table);
    tree.push(versions);
    assert_eq!(for_canva(&deck, id + 1_000_000).to_bytes(), version.to_bytes());
}

/// A diagram with one shape that stands on its head, while its text does not.
fn add_diagram(deck: &mut Deck) {
    const KIND: &str = "application/vnd.openxmlformats-officedocument.drawingml.diagram";
    let part = deck.part(0).to_owned();
    let drawing = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="{1}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm rot="10800000"><a:off x="0" y="0"/><a:ext cx="2540000" cy="1270000"/></a:xfrm><a:prstGeom prst="homePlate"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="C81E1E"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr lIns="0" rIns="0"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" sz="1800"/><a:t>Step</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm rot="10800000"><a:off x="635000" y="0"/><a:ext cx="1905000" cy="1270000"/></dsp:txXfrm></dsp:sp></dsp:spTree></dsp:drawing>"#;
    let data = |id: &str| format!(
        r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst/><dgm:extLst><a:ext uri="{{C62137D5-CB1D-491B-B009-E17868A290BF}}"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="{id}" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></dgm:extLst></dgm:dataModel>"#
    );
    deck.package.insert_xml("ppt/diagrams/drawing1.xml", build(drawing), "application/vnd.ms-office.drawingml.diagramDrawing+xml");
    let id = deck.package.relate(&part, "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing", "ppt/diagrams/drawing1.xml");
    deck.package.insert_xml("ppt/diagrams/data1.xml", build(&data(&id)), &format!("{KIND}Data+xml"));
    let id = deck.package.relate(&part, "diagramData", "ppt/diagrams/data1.xml");
    insert(deck, &format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="70" name="Diagram"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="1270000" y="1270000"/><a:ext cx="2540000" cy="1270000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="{id}"/></a:graphicData></a:graphic></p:graphicFrame>"#
    ));
}

#[test]
fn canva_gets_diagrams_as_shapes() {
    let mut deck = new_deck();
    add_diagram(&mut deck);
    // The tip is at the left, and the text next to it.
    assert_eq!(pixel(&deck, 0, 280.0, 105.0), RED);
    assert_ne!(pixel(&deck, 0, 105.0, 105.0), RED);
    let scene = deck.scene(0);
    let [inner] = scene.shape(70).unwrap().children() else { panic!() };
    let mut start = tiny_skia::Point::zero();
    render::text_transform(inner).map_point(&mut start);
    assert!(about(start.x.into(), 50.0) && about(start.y.into(), 0.0), "{start:?}");

    let group = for_canva(&deck, 70);
    assert_eq!(group.name, "p:grpSp");
    let mut names = Vec::new();
    group.walk(&mut |e| names.push(e.name.clone()));
    assert!(!names.iter().any(|name| name.starts_with("dsp:")) && names.iter().any(|name| name == "a:t"));
    assert_eq!(reopen(&deck).root(0).to_bytes(), deck.root(0).to_bytes());
}

#[test]
fn letters_become_links() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(50.0, 50.0, 800.0, 40.0), 24.0);
    write(&mut deck, 0, shape(id), "see here now");
    let part = deck.part(0).to_owned();
    let rel = deck.package.relate_outside(&part, "hyperlink", "https://example.com/?a=1&b=2");
    let here = Some((Spot::new(0, 4), Spot::new(0, 8)));
    let change = |deck: &mut Deck, change: LetterChange| {
        deck.change_text(0, shape(id), |body| typing::change_letters(body, here, &change)).unwrap();
    };
    change(&mut deck, LetterChange::Link(Some(rel.clone())));
    let pieces = |deck: &Deck| {
        let scene = reopen(deck).scene(0);
        scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces.clone()
    };
    let linked = pieces(&deck);
    assert_eq!(linked[1].text, "here");
    assert_eq!(linked[1].style.link.as_deref(), Some("https://example.com/?a=1&b=2"));
    assert!(linked[1].style.underline && linked[1].style.color != linked[0].style.color);

    // The place can be found on the slide, also where things are turned.
    for turn in [0.0, 90.0] {
        deck.set_frame(0, id, Frame { turn, ..frame(50.0, 200.0, 800.0, 40.0) });
        let scene = deck.scene(0);
        let links = render::links(&scene);
        let place = scene.place(id).unwrap();
        let all = (0..=80).map(|i| {
            let along = i as f64 / 80.0 * place.w - place.w / 2.0;
            let (x, y) = place.center();
            if turn == 0.0 { (x + along, y) } else { (x, y + along) }
        });
        let hits: Vec<bool> = all.map(|(x, y)| links.at(x as f32, y as f32).is_some()).collect();
        assert!(!hits[0] && !hits[80] && hits.contains(&true), "{turn}: {hits:?}");
    }

    // Other colors stay in other programs, too, and typing goes on behind the link without it.
    change(&mut deck, LetterChange::Color(RED));
    assert_eq!(pieces(&deck)[1].style.color, RED);
    assert!(deck.root(0).find("hlinkClr").is_some());
    deck.change_text(0, shape(id), |body| typing::insert(body, Spot::new(0, 8), "!"));
    let after = &pieces(&deck)[2];
    assert_eq!((after.text.as_str(), after.style.link.is_none(), after.style.underline), ("!", true, false));
    keep(&deck, "letters_link");
    change(&mut deck, LetterChange::Link(None));
    assert!(pieces(&deck).iter().all(|p| p.style.link.is_none() && !p.style.underline));
}

#[test]
fn the_look_of_letters_can_be_copied() {
    let mut deck = new_deck();
    let ids = [100.0, 300.0].map(|y| deck.add_text(0, frame(50.0, y, 800.0, 40.0), 24.0));
    ids.iter().for_each(|id| write(&mut deck, 0, shape(*id), "one two"));
    let style = |deck: &Deck, id: u32, piece: usize| {
        let scene = deck.scene(0);
        scene.shape(id).unwrap().words.as_ref().unwrap().paragraphs[0].pieces[piece].style.clone()
    };
    for change in [
        LetterChange::Bold(true),
        LetterChange::Size(40.0),
        LetterChange::Color(RED),
        LetterChange::Highlight(Some(Color::WHITE)),
        LetterChange::Font("Consolas".to_owned()),
    ] {
        deck.change_text(0, shape(ids[0]), |body| typing::change_letters(body, None, &change));
    }
    let (look, before) = (style(&deck, ids[0], 0), style(&deck, ids[1], 0));
    let change = LetterChange::Look(Box::new(look.clone()));
    let range = Some((Spot::new(0, 4), Spot::new(0, 7)));
    deck.change_text(0, shape(ids[1]), |body| typing::change_letters(body, range, &change));
    let deck = reopen(&deck);
    assert_eq!((style(&deck, ids[1], 0), style(&deck, ids[1], 1)), (before, look));
    keep(&deck, "looks");
}

#[test]
fn text_boxes_can_have_any_size() {
    let mut deck = new_deck();
    let id = deck.add_text(0, frame(100.0, 100.0, 400.0, 40.0), 24.0);
    write(&mut deck, 0, shape(id), "Some words that need more than one line in a narrow box");
    let place = |deck: &Deck| deck.scene(0).place(id).unwrap();
    let old = place(&deck);
    // No smaller than the text, but as large as anybody likes.
    deck.resize(0, id, Frame { h: 10.0, ..old });
    assert!(about(place(&deck).h, old.h));
    deck.resize(0, id, Frame { w: 150.0, ..old });
    let narrow = place(&deck);
    assert!(about(narrow.w, 150.0) && narrow.h > old.h + 20.0, "{narrow:?}");
    deck.resize(0, id, Frame { w: 300.0, h: 260.0, ..old });
    let deck = reopen(&deck);
    assert!(about(place(&deck).w, 300.0) && about(place(&deck).h, 260.0), "{:?}", place(&deck));
    keep(&deck, "size");
}
