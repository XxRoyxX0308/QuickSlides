//! Opens files from other programs, and saves slides as PDF files and pictures.

mod common;

use common::{folder, frame, new_deck, picture, reopen};
use quickslides::colors::Color;
use quickslides::deck::Deck;
use quickslides::export::{self, Format};
use quickslides::job::Shared;
use quickslides::open;
use quickslides::package::Problem;
use quickslides::render;
use quickslides::scene::{Body, Shape};
use quickslides::style::Fill;
use quickslides::words::{Bullet, Words};
use std::io::{Cursor, Write};

/// The color of a pixel at a place in points.
fn pixel(deck: &Deck, slide: usize, x: f64, y: f64) -> Color {
    let pixels = render::picture(&deck.package, &deck.scene(slide), deck.size.0 as u32);
    let p = pixels.pixel(x as u32, y as u32).unwrap().demultiply();
    Color::rgb(p.red(), p.green(), p.blue())
}

fn with_text<'a>(shapes: &'a [Shape], text: &str) -> (&'a Shape, &'a Words) {
    let words = shapes.iter().filter_map(|shape| Some((shape, shape.words.as_ref()?)));
    words.into_iter().find(|(_, words)| words.text() == text).unwrap_or_else(|| panic!("{text} is missing"))
}

// ---- OpenDocument ----

const NAMES: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
    xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
    xmlns:xlink="http://www.w3.org/1999/xlink"
    xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0"
    xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;

const STYLES: &str = r##"<office:styles>
    <draw:gradient draw:name="Fade" draw:style="linear" draw:start-color="#ff0000" draw:end-color="#0000ff" draw:angle="0deg"/>
    <style:style style:name="Main-background" style:family="presentation">
        <style:graphic-properties draw:fill="solid" draw:fill-color="#102040"/></style:style>
    <style:style style:name="Main-title" style:family="presentation">
        <style:graphic-properties draw:textarea-vertical-align="middle"/>
        <style:paragraph-properties fo:text-align="center"/>
        <style:text-properties fo:color="#ffcc00" fo:font-size="40pt" fo:font-family="Arial"/></style:style>
    <style:style style:name="Main-outline1" style:family="presentation">
        <style:text-properties style:use-window-font-color="true" fo:font-size="28pt" fo:font-family="Arial"/></style:style>
    <style:style style:name="Main-outline2" style:family="presentation" style:parent-style-name="Main-outline1">
        <style:text-properties fo:font-size="50%"/></style:style>
    </office:styles>
    <office:automatic-styles><style:page-layout style:name="PM1">
        <style:page-layout-properties fo:page-width="10in" fo:page-height="7.5in"/></style:page-layout></office:automatic-styles>
    <office:master-styles><style:master-page style:name="Main" style:page-layout-name="PM1">
        <draw:frame presentation:style-name="Main-title" presentation:class="title" svg:x="1in" svg:y="0.5in" svg:width="8in" svg:height="1in"><draw:text-box/></draw:frame>
        <draw:frame presentation:style-name="Main-outline1" presentation:class="outline" svg:x="1in" svg:y="2in" svg:width="8in" svg:height="3in"><draw:text-box/></draw:frame>
        <draw:frame presentation:class="graphic" svg:x="1in" svg:y="5in" svg:width="8in" svg:height="1in"><draw:text-box><text:p>Click to add a picture</text:p></draw:text-box></draw:frame>
        <draw:rect svg:x="0in" svg:y="7in" svg:width="10in" svg:height="0.5in" draw:style-name="none"><text:p/></draw:rect>
    </style:master-page></office:master-styles>"##;

const CONTENT: &str = r##"<office:automatic-styles>
    <style:style style:name="hidden" style:family="drawing-page"><style:drawing-page-properties presentation:visibility="hidden"/></style:style>
    <style:style style:name="fade" style:family="graphic"><style:graphic-properties draw:stroke="none" draw:fill="gradient" draw:fill-gradient-name="Fade"/></style:style>
    <style:style style:name="green" style:family="graphic"><style:graphic-properties draw:stroke="none" draw:fill="solid" draw:fill-color="#00aa00"/></style:style>
    <style:style style:name="wide" style:family="table-column"><style:table-column-properties style:column-width="1.5in"/></style:style>
    <style:style style:name="high" style:family="table-row"><style:table-row-properties style:row-height="0.5in"/></style:style>
    <style:style style:name="cell" style:family="table-cell"><style:graphic-properties draw:fill="solid" draw:fill-color="#ffffff"/></style:style>
    <style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold" fo:letter-spacing="-0.05in"/></style:style>
    <text:list-style style:name="L1">
        <text:list-level-style-bullet text:level="1" text:bullet-char="●"><style:list-level-properties text:min-label-width="0.25in"/>
            <style:text-properties fo:font-family="StarSymbol" fo:font-size="45%"/></text:list-level-style-bullet>
        <text:list-level-style-number text:level="2" style:num-format="1" style:num-suffix="."><style:list-level-properties text:space-before="0.25in" text:min-label-width="0.25in"/></text:list-level-style-number>
    </text:list-style></office:automatic-styles>
    <office:body><office:presentation>
    <draw:page draw:name="One" draw:master-page-name="Main">
        <draw:frame presentation:style-name="Main-title" presentation:class="title" svg:x="1in" svg:y="0.5in" svg:width="8in" svg:height="1in"><draw:text-box>
            <text:p>Hello <text:span text:style-name="T1">open</text:span><text:s text:c="2"/>world</text:p></draw:text-box></draw:frame>
        <draw:frame presentation:style-name="Main-outline1" presentation:class="outline" svg:x="1in" svg:y="2in" svg:width="4in" svg:height="2in"><draw:text-box>
            <text:list text:style-name="L1"><text:list-item><text:p>First</text:p>
                <text:list><text:list-item><text:p>Below</text:p></text:list-item></text:list></text:list-item></text:list></draw:text-box></draw:frame>
        <draw:rect draw:style-name="fade" svg:x="6in" svg:y="2in" svg:width="2in" svg:height="2in"><text:p/></draw:rect>
        <draw:custom-shape draw:style-name="green" svg:x="6in" svg:y="4.5in" svg:width="1in" svg:height="1in"><text:p/>
            <draw:enhanced-geometry svg:viewBox="0 0 100 100" draw:type="own" draw:modifiers="50" draw:enhanced-path="M 0 0 L ?half 0 ?half bottom 0 bottom Z N">
                <draw:equation draw:name="half" draw:formula="width*$0 /100"/></draw:enhanced-geometry></draw:custom-shape>
        <draw:frame svg:x="1in" svg:y="4.5in" svg:width="3in" svg:height="1in"><table:table>
            <table:table-column table:style-name="wide" table:number-columns-repeated="2"/>
            <table:table-row table:style-name="high"><table:table-cell table:style-name="cell" table:number-columns-spanned="2"><text:p>Both</text:p></table:table-cell><table:covered-table-cell/></table:table-row>
            <table:table-row table:style-name="high"><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row>
        </table:table></draw:frame>
        <draw:frame svg:x="8in" svg:y="4.5in" svg:width="1in" svg:height="1in"><draw:image xlink:href="Pictures/a.png"/></draw:frame>
        <presentation:notes><draw:frame presentation:class="notes"><draw:text-box><text:p>Say hello</text:p></draw:text-box></draw:frame></presentation:notes>
    </draw:page>
    <draw:page draw:name="Two" draw:master-page-name="Main" draw:style-name="hidden"/>
    </office:presentation></office:body>"##;

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        archive.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

fn open_document(manifest: &str) -> Vec<u8> {
    open_document_with(manifest, CONTENT)
}

fn open_document_with(manifest: &str, content: &str) -> Vec<u8> {
    let content = format!("<office:document-content {NAMES}>{content}</office:document-content>");
    let styles = format!("<office:document-styles {NAMES}>{STYLES}</office:document-styles>");
    zip(&[
        ("mimetype", b"application/vnd.oasis.opendocument.presentation"),
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
        ("Pictures/a.png", &picture(40, 40).bytes),
        ("META-INF/manifest.xml", manifest.as_bytes()),
    ])
}

#[test]
fn open_document_files_become_new_ones() {
    let opened = open::from_bytes(&open_document("")).unwrap();
    assert!(opened.is_converted);
    let deck = reopen(&opened.deck);
    assert_eq!((deck.len(), deck.size), (2, (720.0, 540.0)));
    assert!(!deck.is_hidden(0) && deck.is_hidden(1));
    assert_eq!(deck.notes(0), "Say hello");

    let scene = deck.scene(0);
    let (title, words) = with_text(&scene.shapes, "Hello open  world");
    assert_eq!((title.frame.x, title.frame.w), (72.0, 576.0));
    let first = &words.paragraphs[0].pieces;
    assert_eq!((first[0].style.size, first[0].style.bold), (40.0, false));
    assert_eq!(first[0].style.color, Color::rgb(0xFF, 0xCC, 0));
    assert!(first[1].style.bold);
    assert_eq!((first[0].style.spacing, first[1].style.spacing), (0.0, -3.6));
    // What a master says about pictures to add is not for the slides.
    let texts = scene.shapes.iter().filter_map(|shape| shape.words.as_ref());
    assert!(!texts.into_iter().any(|words| words.text().contains("Click")));

    // The background is dark, so the letters are white. The second level is half as large.
    let (_, words) = with_text(&scene.shapes, "First\nBelow");
    let [first, below] = &words.paragraphs[..] else { panic!("there are two paragraphs") };
    assert_eq!((first.pieces[0].style.size, first.pieces[0].style.color), (28.0, Color::WHITE));
    assert_eq!(below.pieces[0].style.size, 14.0);
    assert!(matches!(&first.bullet, Bullet::Sign(sign) if sign == "\u{2022}"), "{:?}", first.bullet);
    assert!(matches!(&below.bullet, Bullet::Number(..)), "{:?}", below.bullet);
    assert_eq!((below.left, below.indent), (36.0, -18.0));

    // The color changes from top to bottom.
    let (top, bottom) = (pixel(&deck, 0, 500.0, 148.0), pixel(&deck, 0, 500.0, 284.0));
    assert!(top.r > 230 && top.b < 25 && bottom.r < 25 && bottom.b > 230, "{top:?} {bottom:?}");
    // The formula says that only the left half is there.
    assert_eq!(pixel(&deck, 0, 450.0, 360.0), Color::rgb(0, 0xAA, 0));
    assert_eq!(pixel(&deck, 0, 490.0, 360.0), Color::rgb(0x10, 0x20, 0x40));
    // The picture has two halves.
    assert_eq!(pixel(&deck, 0, 590.0, 360.0), Color::rgb(220, 40, 40));

    let table = scene.shapes.iter().find_map(|shape| match &shape.body {
        Body::Table(table) => Some(table),
        _ => None,
    });
    let table = table.unwrap();
    assert_eq!((table.columns.as_slice(), table.rows.len()), (&[108.0, 108.0][..], 2));
    assert_eq!(table.rows[0].cells[0].span, (2, 1));
    assert_eq!(table.rows[0].cells[0].fill, Fill::Solid(Color::WHITE));
    // Black on white, although the slide is dark.
    assert_eq!(table.rows[0].cells[0].words.paragraphs[0].pieces[0].style.color, Color::BLACK);
}

/// A drawing as LibreOffice keeps it: a red box in the left half.
#[test]
fn links_in_open_documents_keep_their_look() {
    let link = |inside: &str| format!(r#"<text:a xlink:href="https://example.com/">{inside}</text:a>"#);
    let red = r##"<style:style style:name="red" style:family="text"><style:text-properties fo:color="#cc0000"
        style:text-underline-style="solid"/></style:style><text:list-style style:name="L1">"##;
    let content = CONTENT
        .replace("<text:p>First</text:p>", &format!("<text:p>{}</text:p>", link("First")))
        .replace("<text:p>Both</text:p>", &format!(r#"<text:p>{}</text:p>"#, link(r#"<text:span text:style-name="red">Both</text:span>"#)))
        .replace(r#"<text:list-style style:name="L1">"#, red);
    let deck = reopen(&open::from_bytes(&open_document_with("", &content)).unwrap().deck);
    let scene = deck.scene(0);
    let (_, words) = with_text(&scene.shapes, "First\nBelow");
    let first = &words.paragraphs[0].pieces[0].style;
    assert_eq!(first.link.as_deref(), Some("https://example.com/"));
    assert_eq!((first.color, first.underline), (Color::WHITE, false));
    let table = scene.shapes.iter().find_map(|s| match &s.body {
        Body::Table(table) => Some(table),
        _ => None,
    });
    let both = &table.unwrap().rows[0].cells[0].words.paragraphs[0].pieces[0].style;
    assert!(both.link.is_some() && both.underline);
    assert_eq!(both.color, Color::rgb(0xCC, 0, 0));
}

fn drawing() -> Vec<u8> {
    let part = |version: u16, data: &[u8]| {
        [&version.to_le_bytes()[..], &(data.len() as u32).to_le_bytes(), data].concat()
    };
    let numbers = |list: &[i32]| list.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let map = part(1, &[&0u16.to_le_bytes()[..], &numbers(&[0, 0, 1, 1, 1, 1]), &[1]].concat());
    let head = [&0u32.to_le_bytes()[..], &map, &numbers(&[2000, 1000, 3])].concat();
    let action = |kind: u16, data: &[u8]| [&kind.to_le_bytes()[..], &part(1, data)].concat();
    [
        b"VCLMTF".to_vec(),
        part(1, &head),
        action(132, &[0, 0, 0, 0, 0]),
        action(133, &[0, 0, 0xFF, 0, 1]),
        action(103, &numbers(&[0, 0, 1000, 1000])),
    ]
    .concat()
}

#[cfg(windows)]
#[test]
fn drawings_inside_of_open_documents_are_shown() {
    let page = r#"<office:body><office:presentation><draw:page draw:master-page-name="Main">
        <draw:frame svg:x="1in" svg:y="1in" svg:width="4in" svg:height="2in">
            <draw:object xlink:href="./Object 1"/><draw:image xlink:href="./ObjectReplacements/Object 1"/>
        </draw:frame></draw:page></office:presentation></office:body>"#;
    let content = format!("<office:document-content {NAMES}>{page}</office:document-content>");
    let file = zip(&[
        ("mimetype", b"application/vnd.oasis.opendocument.presentation"),
        ("content.xml", content.as_bytes()),
        ("ObjectReplacements/Object 1", &drawing()),
    ]);
    let deck = open::from_bytes(&file).unwrap().deck;
    let scale = deck.size.0 / deck.size.0.round();
    let at = |x: f64| pixel(&deck, 0, x * scale, 144.0);
    assert_eq!(at(140.0), Color::rgb(0xFF, 0, 0));
    assert_eq!(at(280.0), Color::WHITE);
}

// ---- PowerPoint 97 ----

fn record(kind: u16, instance: u16, data: &[u8]) -> Vec<u8> {
    // Records that contain others have a version of 15, which nobody needs here.
    let head = [(instance << 4).to_le_bytes(), kind.to_le_bytes()].concat();
    [&head[..], &(data.len() as u32).to_le_bytes(), data].concat()
}

fn words(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A shape with a place in 576ths of an inch, properties and records with its text.
fn old_shape(number: u16, place: [i16; 4], properties: &[(u16, u32)], more: &[u8]) -> Vec<u8> {
    let [left, top, right, bottom] = place;
    let place: Vec<u8> = [top, left, right, bottom].iter().flat_map(|v| v.to_le_bytes()).collect();
    let list: Vec<u8> = properties
        .iter()
        .flat_map(|(id, value)| [&id.to_le_bytes()[..], &value.to_le_bytes()].concat())
        .collect();
    let parts = [
        record(0xF00A, number, &words(&[1025, 0xA00])),
        record(0xF00B, properties.len() as u16, &list),
        record(0xF010, 0, &place),
        more.to_vec(),
    ];
    record(0xF004, 0, &parts.concat())
}

fn old_drawing(shapes: &[Vec<u8>]) -> Vec<u8> {
    let group = [vec![record(0xF004, 0, &[])], shapes.to_vec()].concat().concat();
    record(0x040C, 0, &record(0xF002, 0, &record(0xF003, 0, &group)))
}

fn old_file(is_locked: bool) -> Vec<u8> {
    let colors: Vec<u8> = [0xFFFFFFu32, 0, 0x808080, 0x0000AA, 0xBBE0E3, 0x333399, 0x009999, 0x99CC00]
        .iter()
        .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 0])
        .collect();
    let mut main = Vec::new();
    let mut places = Vec::new();
    let mut add = |record: Vec<u8>| {
        places.push(main.len() as u32);
        main.extend(record);
    };
    let place = |number: u32, id: u32| record(0x03F3, 0, &words(&[number, 0, 0, id, 0]));
    let mut document = record(0x03E9, 0, &[words(&[5760, 4320]), vec![0; 32]].concat());
    document.extend(record(0x0FF0, 1, &place(2, 0x8000_0000)));
    document.extend(record(0x0FF0, 0, &place(3, 256)));
    add(record(0x03E8, 0, &document));
    add(record(0x03F8, 0, &[record(0x07F0, 1, &colors), old_drawing(&[])].concat()));
    let text = |kind: u32, text: &str| {
        let letters: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        record(0xF00D, 0, &[record(0x0F9F, 0, &words(&[kind])), record(0x0FA0, 0, &letters)].concat())
    };
    let shapes = [
        old_shape(202, [576, 288, 5184, 1152], &[], &text(4, "Old \u{6A94}\u{6848}")),
        // A box with a fill of its own, as red, green and blue.
        old_shape(1, [576, 1728, 1728, 2880], &[(0x181, 0x00_00FF), (0x1BF, 0x10_0010)], &[]),
        old_shape(3, [2304, 1728, 3456, 2880], &[(0x181, 0x0800_0005), (0x1FF, 0x8_0000)], &[]),
    ];
    let atom = [words(&[0; 3]), words(&[0x8000_0000, 0]), vec![7, 0, 0, 0]].concat();
    add(record(0x03EE, 0, &[record(0x03EF, 0, &atom), old_drawing(&shapes)].concat()));
    let list = main.len() as u32;
    let lists = [vec![(3 << 20) | 1], places].concat();
    main.extend(record(0x1772, 0, &words(&lists)));
    let edit = main.len() as u32;
    main.extend(record(0x0FF5, 0, &words(&[256, 0, 0, list, 1, 4, 0])));

    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("PowerPoint Document").unwrap().write_all(&main).unwrap();
    let mark = if is_locked { 0xF3D1_C4DF } else { 0xE391_C05F };
    let user = record(0x0FF6, 0, &words(&[20, mark, edit, 0]));
    file.create_stream("Current User").unwrap().write_all(&user).unwrap();
    file.into_inner().into_inner()
}

#[test]
fn old_powerpoint_files_become_new_ones() {
    let opened = open::from_bytes(&old_file(false)).unwrap();
    assert!(opened.is_converted);
    let deck = reopen(&opened.deck);
    assert_eq!((deck.len(), deck.size), (1, (720.0, 540.0)));
    let scene = deck.scene(0);
    let (text, _) = with_text(&scene.shapes, "Old \u{6A94}\u{6848}");
    assert_eq!(text.frame, frame(72.0, 36.0, 576.0, 108.0));
    assert_eq!(pixel(&deck, 0, 144.0, 288.0), Color::rgb(0xFF, 0, 0));
    // This one has a color of the design.
    assert_eq!(pixel(&deck, 0, 360.0, 288.0), Color::rgb(0x33, 0x33, 0x99));
    assert_eq!(pixel(&deck, 0, 600.0, 400.0), Color::WHITE);
}

// ---- Files that cannot be opened ----

#[test]
fn problems_have_a_name() {
    let problem = |bytes: &[u8]| open::from_bytes(bytes).err().unwrap();
    assert!(matches!(problem(&old_file(true)), Problem::Locked));
    let mut wrapped = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    wrapped.create_stream("EncryptedPackage").unwrap().write_all(&[0; 64]).unwrap();
    assert!(matches!(problem(&wrapped.into_inner().into_inner()), Problem::Locked));
    let locked = open_document("<manifest><encryption-data/></manifest>");
    assert!(matches!(problem(&locked), Problem::Locked));

    let mut letter = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    letter.create_stream("WordDocument").unwrap().write_all(&[0; 64]).unwrap();
    assert!(matches!(problem(&letter.into_inner().into_inner()), Problem::Unknown));
    assert!(matches!(problem(&zip(&[("word/document.xml", b"<a/>")])), Problem::Unknown));
    assert!(!matches!(problem(b"just some text"), Problem::Locked));
}

#[test]
fn damaged_files_do_no_harm() {
    let files = [new_deck().package.write().unwrap(), old_file(false), open_document("")];
    for file in &files {
        for step in 0..60 {
            let mut broken = file.clone();
            // Always the same places, so that a problem can be found again.
            for part in 1..8 {
                let at = (step * 7919 + part * 104_729) % broken.len();
                broken[at] ^= (step * 31 + part) as u8;
            }
            let _ = open::from_bytes(&broken);
            let _ = open::from_bytes(&file[..file.len() * step / 60]);
        }
    }
}

// ---- Saving in other formats ----

#[test]
fn slides_are_saved_as_pictures() {
    let mut deck = new_deck();
    let layout = deck.layouts(Some(0))[0].0.clone();
    deck.add_slide(Some(0), &layout);
    deck.add_slide(Some(1), &layout);
    deck.set_background(2, Some(Color::rgb(0, 128, 0)));
    deck.set_hidden(1, true);
    let place = folder("pictures");
    for (format, ending) in [(Format::Png, "png"), (Format::Jpeg, "jpg")] {
        let made = export::to_pictures(&deck, format, &place, "talk", &Shared::default()).unwrap();
        // A second folder does not overwrite the first one.
        let name = made.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name, if ending == "png" { "talk" } else { "talk (2)" });
        let mut files: Vec<String> = std::fs::read_dir(&made)
            .unwrap()
            .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, [format!("talk-01.{ending}"), format!("talk-03.{ending}")]);
        let image = image::open(made.join(&files[1])).unwrap().into_rgb8();
        assert_eq!(image.dimensions(), (1920, 1080));
        let [r, g, b] = image.get_pixel(960, 540).0;
        assert!(r < 4 && g.abs_diff(128) < 4 && b < 4, "{r} {g} {b}");
    }
}
