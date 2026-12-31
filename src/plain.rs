//! What only PowerPoint knows, in a way that Google Slides and Canva know, too.

use crate::deck::Deck;
use crate::edit::SHAPE_ORDER;
use crate::images;
use crate::style::Effects;
use crate::table;
use crate::words::Maker;
use crate::xml::{self, Element};
use std::collections::{BTreeSet, HashMap};

/// Icons that are drawings become pictures this many pixels wide.
const ICON: f32 = 1024.0;

pub fn prepare(deck: &mut Deck) {
    // Files from Google Slides have nothing like that.
    if deck.is_empty() || deck.scene(0).maker == Maker::Google {
        return;
    }
    let is_drawn = |root: &Element| matches!(root.local(), "sld" | "sldLayout" | "sldMaster" | "drawing");
    let names = deck.package.names().filter(|name| deck.package.xml(name).is_some_and(is_drawn));
    let names: Vec<String> = names.map(str::to_owned).collect();
    let mut made = HashMap::new();
    for name in &names {
        add_forms(deck, name);
        add_pictures(deck, name, &mut made);
    }
    describe_tables(deck, &names);
}

/// PowerPoint takes a shape without a form for a rectangle, but Google Slides leaves it out.
fn add_forms(deck: &mut Deck, name: &str) {
    fn is_formless(e: &Element) -> bool {
        let is_inherited = || e.child("p:nvSpPr").and_then(|about| about.find("ph")).is_some();
        let has_form = |look: &Element| look.child("a:prstGeom").or_else(|| look.child("a:custGeom")).is_some();
        e.name == "p:sp" && e.child("p:spPr").is_some_and(|look| !has_form(look)) && !is_inherited()
    }
    let mut is_needed = false;
    deck.package.xml(name).into_iter().for_each(|root| root.walk(&mut |e| is_needed |= is_formless(e)));
    if !is_needed {
        return;
    }
    deck.package.xml_mut(name).into_iter().for_each(|root| {
        root.walk_mut(&mut |e| {
            if is_formless(e) && let Some(look) = e.child_mut("p:spPr") {
                look.put(xml::build(r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#), &SHAPE_ORDER);
            }
        });
    });
}

/// The id of a drawing without a picture, of which other programs show nothing.
fn only_drawing(blip: &Element) -> Option<&str> {
    let is_alone = blip.name == "a:blip" && blip.attr("r:embed").is_none();
    is_alone.then(|| blip.find("svgBlip")).flatten()?.attr("r:embed")
}

/// Makes the pictures that other programs need. Those that are there more than once stay one file.
fn add_pictures(deck: &mut Deck, name: &str, made: &mut HashMap<String, Option<String>>) {
    let mut wanted = BTreeSet::new();
    deck.package.xml(name).into_iter().for_each(|root| {
        root.walk(&mut |e| wanted.extend(only_drawing(e).map(str::to_owned)));
    });
    for id in wanted {
        let Some(rel) = deck.package.rel(name, &id).filter(|rel| !rel.is_outside) else { continue };
        let picture = made.entry(rel.target.clone()).or_insert_with(|| {
            let image = images::open(&deck.package.bytes(&rel.target)?, &Effects::default())?;
            Some(deck.add_media(&image.at_scale(ICON).encode_png().ok()?, "png", "image/png"))
        });
        let Some(picture) = picture else { continue };
        let new = deck.package.relate(name, "image", picture);
        let Some(root) = deck.package.xml_mut(name) else { continue };
        root.walk_mut(&mut |e| {
            if only_drawing(e) == Some(id.as_str()) {
                e.set("r:embed", &new);
            }
        });
    }
}

/// Some files only have the number of a table style, or not even that. PowerPoint knows what it looks
/// like.
fn describe_tables(deck: &mut Deck, names: &[String]) {
    let is_bare = |e: &Element| e.name == "a:tblPr" && e.child("a:tableStyleId").is_none();
    let is_from_powerpoint = deck.scene(0).maker == Maker::PowerPoint;
    for name in names.iter().filter(|_| is_from_powerpoint) {
        let mut is_needed = false;
        deck.package.xml(name).into_iter().for_each(|root| root.walk(&mut |e| is_needed |= is_bare(e)));
        let root = is_needed.then(|| deck.package.xml_mut(name)).flatten();
        root.into_iter().for_each(|root| {
            root.walk_mut(&mut |e| {
                if is_bare(e) {
                    e.push(Element::new("a:tableStyleId").with_text(table::GRID));
                }
            });
        });
    }
    let mut used = BTreeSet::new();
    for root in names.iter().filter_map(|name| deck.package.xml(name)) {
        root.walk(&mut |e| {
            if e.name == "a:tableStyleId" {
                used.insert(e.text().trim().to_owned());
            }
        });
    }
    let main = deck.main().to_owned();
    let known = deck.package.related(&main, "tableStyles");
    if let Some(root) = known.as_ref().and_then(|name| deck.package.xml(name)) {
        root.all("a:tblStyle").filter_map(|style| style.attr("styleId")).for_each(|id| {
            used.remove(id);
        });
    }
    let missing: Vec<Element> = used.iter().filter_map(|id| table::known_style(id)).collect();
    if missing.is_empty() {
        return;
    }
    let name = known.unwrap_or_else(|| {
        let name = "ppt/tableStyles.xml";
        let root = format!(
            r#"<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{}"/>"#,
            table::USUAL_STYLE,
        );
        let kind = "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";
        deck.package.insert_xml(name, xml::build(&root), kind);
        deck.package.relate(&main, "tableStyles", name);
        name.to_owned()
    });
    if let Some(root) = deck.package.xml_mut(&name) {
        missing.into_iter().for_each(|style| root.push(style));
    }
}
