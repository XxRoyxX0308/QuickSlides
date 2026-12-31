//! A presentation: its slides, and everything that can be done with whole slides.

use crate::blank;
use crate::colors::Color;
use crate::package::{Package, Problem};
use crate::scene::{self, Scene};
use crate::shapes::EMU;
use crate::xml::{Element, Node, build};
use std::collections::HashSet;
use std::sync::Arc;

/// What `p:presentation` contains, in this order.
const PRESENTATION: [&str; 5] =
    ["p:sldMasterIdLst", "p:notesMasterIdLst", "p:handoutMasterIdLst", "p:sldIdLst", "p:sldSz"];
/// The shortest and the longest side of a slide that PowerPoint allows: 1 and 56 inches.
pub const SIDE: (f64, f64) = (72.0, 4032.0);
const SLIDE_TYPE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const NOTES_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml";
/// Placeholders at the bottom of slides, which most slides leave out.
const FOOTERS: [&str; 3] = ["dt", "ftr", "sldNum"];

/// Cloning is cheap, which is how undo works.
#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub package: Package,
    /// The name of the part that lists all slides.
    main: String,
    /// The size of all slides in points.
    pub size: (f64, f64),
    slides: Vec<Slide>,
}

#[derive(Clone, Debug, PartialEq)]
struct Slide {
    part: String,
    id: u32,
    rel: String,
}

impl Deck {
    pub fn new(package: Package) -> Result<Deck, Problem> {
        let main = package.related("", "officeDocument").ok_or(Problem::Unknown)?;
        let root = package.xml(&main).ok_or(Problem::Unknown)?;
        if root.name != "p:presentation" {
            return Err(Problem::Unknown);
        }
        let side = |name| root.child("p:sldSz").and_then(|s| s.number(name)).filter(|s| *s > 0.0);
        let (width, height) = (side("cx").unwrap_or(9_144_000.0), side("cy").unwrap_or(6_858_000.0));
        let size = ((width / EMU).clamp(SIDE.0, SIDE.1), (height / EMU).clamp(SIDE.0, SIDE.1));
        crate::embedded::load(&package, &main);
        if crate::scene::is_from_canva(&package) {
            crate::text::add_canva_font();
        }
        let mut deck = Deck { package, main, size, slides: Vec::new() };
        deck.find_slides();
        crate::canva::take_back(&mut deck);
        crate::google::take_back(&mut deck);
        deck.make_ids_unique();
        Ok(deck)
    }

    /// The presentation as a file. It also has what Google Slides and Canva need to show the same.
    pub fn write(&self) -> Result<Vec<u8>, String> {
        let mut deck = self.clone();
        crate::plain::prepare(&mut deck);
        let versions = crate::canva::versions(&mut deck);
        crate::google::prepare(&mut deck);
        crate::canva::add(&mut deck, versions);
        deck.package.write()
    }

    fn find_slides(&mut self) {
        let rels = self.package.rels(&self.main);
        let list = self.package.xml(&self.main).and_then(|root| root.child("p:sldIdLst"));
        let slides = list.into_iter().flat_map(Element::elements).filter_map(|entry| {
            let rel = rels.iter().find(|rel| Some(rel.id.as_str()) == entry.attr("r:id"))?;
            self.package.xml(&rel.target)?;
            let id = entry.number("id").unwrap_or(0.0) as u32;
            Some(Slide { part: rel.target.clone(), id, rel: rel.id.clone() })
        });
        self.slides = slides.collect();
    }

    /// Some programs give several shapes the same number, but changes need to know which one is
    /// meant.
    fn make_ids_unique(&mut self) {
        fn repeated(tree: &Element, seen: &mut HashSet<u32>) -> bool {
            tree.elements().any(|e| match e.local() {
                // Versions of the same shape share their number on purpose.
                "AlternateContent" => false,
                _ => {
                    let id = scene::identity(e).and_then(|i| i.number("id"));
                    id.is_some_and(|id| !seen.insert(id as u32)) || e.local() == "grpSp" && repeated(e, seen)
                }
            })
        }
        fn renumber(tree: &mut Element, seen: &mut HashSet<u32>, next: &mut u32) {
            for e in tree.elements_mut().filter(|e| e.local() != "AlternateContent") {
                let id = scene::identity(e).and_then(|i| i.number("id"));
                if id.is_some_and(|id| !seen.insert(id as u32)) {
                    set_id(e, *next);
                    *next += 1;
                }
                if e.local() == "grpSp" {
                    renumber(e, seen, next);
                }
            }
        }
        for index in 0..self.slides.len() {
            let path = ["p:cSld", "p:spTree"];
            let tree = self.root(index).at(&path);
            if tree.is_some_and(|tree| repeated(tree, &mut HashSet::new())) {
                let Some(tree) = self.root_mut(index).at_mut(&path) else { continue };
                let mut next = free_id(tree);
                renumber(tree, &mut HashSet::new(), &mut next);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.slides.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slides.is_empty()
    }

    /// The name of the part with a slide.
    pub fn part(&self, index: usize) -> &str {
        &self.slides[index].part
    }

    pub fn main(&self) -> &str {
        &self.main
    }

    /// A number that stays with a slide when others are moved, added or removed.
    pub fn id(&self, index: usize) -> u32 {
        self.slides[index].id
    }

    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.slides.iter().position(|slide| slide.id == id)
    }

    pub fn root(&self, index: usize) -> &Element {
        self.package.xml(self.part(index)).expect("only readable slides are listed")
    }

    pub fn root_mut(&mut self, index: usize) -> &mut Element {
        let part = &self.slides[index].part;
        self.package.xml_mut(part).expect("only readable slides are listed")
    }

    /// The slide and its list of references, which stay the same until one of them changes.
    pub fn trees(&self, index: usize) -> (Option<Arc<Element>>, Option<Arc<Element>>) {
        let part = self.part(index);
        (self.package.tree(part).cloned(), self.package.rels_tree(part).cloned())
    }

    pub fn scene(&self, index: usize) -> Scene {
        scene::read(&self.package, &self.main, self.part(index), index + 1, self.size)
    }

    /// What a new slide with this layout would look like.
    pub fn layout_scene(&self, layout: &str) -> Scene {
        scene::read(&self.package, &self.main, layout, 0, self.size)
    }

    pub fn is_hidden(&self, index: usize) -> bool {
        self.root(index).flag("show") == Some(false)
    }

    pub fn set_hidden(&mut self, index: usize, is_hidden: bool) {
        let root = self.root_mut(index);
        if is_hidden { root.set("show", 0) } else { root.unset("show") }
    }

    /// The layouts to choose from, with their names. With several masters, these are the ones
    /// that belong to the same master as the slide.
    pub fn layouts(&self, index: Option<usize>) -> Vec<(String, String)> {
        let master = index
            .and_then(|i| self.layout(i))
            .and_then(|layout| self.package.related(&layout, "slideMaster"))
            .or_else(|| self.package.related(&self.main, "slideMaster"));
        let Some(master) = master else { return Vec::new() };
        let rels = self.package.rels(&master);
        let list = self.package.xml(&master).and_then(|m| m.child("p:sldLayoutIdLst"));
        let ids = list.into_iter().flat_map(Element::elements).filter_map(|e| e.attr("r:id"));
        ids.filter_map(|id| {
            let part = rels.iter().find(|rel| rel.id == id)?.target.clone();
            let name = self.package.xml(&part)?.child("p:cSld")?.attr("name").unwrap_or_default();
            Some((part, name.to_owned()))
        })
        .collect()
    }

    pub fn layout(&self, index: usize) -> Option<String> {
        self.package.related(self.part(index), "slideLayout")
    }

    /// The layout that a new slide after this one most likely needs.
    pub fn next_layout(&self, after: Option<usize>) -> Option<String> {
        let layouts = self.layouts(after);
        let kind = |part: &str| self.package.xml(part).and_then(|l| l.attr("type")).unwrap_or("");
        let own = after.and_then(|i| self.layout(i));
        // After a title comes content. Otherwise go on with the same.
        let is_opening = own.as_deref().is_none_or(|l| matches!(kind(l), "title" | "secHead"));
        let content = layouts.iter().find(|l| matches!(kind(&l.0), "obj" | "tx"));
        match (own, is_opening) {
            (Some(own), false) => Some(own),
            (own, _) => content.or(layouts.get(1)).or(layouts.first()).map(|l| l.0.clone()).or(own),
        }
    }

    // ---- Whole slides ----

    /// Adds an empty slide and returns its place.
    pub fn add_slide(&mut self, after: Option<usize>, layout: &str) -> usize {
        let mut tree = build(&format!(
            r#"<p:spTree>{}</p:spTree>"#,
            r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#
        ));
        let mut shapes = self.placeholders(layout, false);
        // Slide numbers and footers go on if the slide before has them.
        if let Some(after) = after {
            let own = self.root(after).at(&["p:cSld", "p:spTree"]);
            let is_footer = |e: &&Element| {
                scene::placeholder(e).and_then(|ph| ph.attr("type")).is_some_and(|t| FOOTERS.contains(&t))
            };
            shapes.extend(own.into_iter().flat_map(Element::elements).filter(is_footer).cloned());
        }
        for (index, mut shape) in shapes.into_iter().enumerate() {
            set_id(&mut shape, index as u32 + 2);
            tree.push(shape);
        }
        let mut root = empty_part("p:sld");
        root.push(Element::new("p:cSld").add(tree));
        root.push(build("<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"));
        let part = self.package.free_name("ppt/slides/slide", ".xml");
        self.package.insert_xml(&part, root, SLIDE_TYPE);
        self.package.relate(&part, "slideLayout", layout);
        self.list(&part, after)
    }

    /// Empty copies of the placeholders of a layout.
    fn placeholders(&self, layout: &str, with_footers: bool) -> Vec<Element> {
        let tree = self.package.xml(layout).and_then(|l| l.at(&["p:cSld", "p:spTree"]));
        let mut shapes = Vec::new();
        for e in tree.into_iter().flat_map(Element::elements) {
            let Some(ph) = scene::placeholder(e) else { continue };
            if !with_footers && ph.attr("type").is_some_and(|t| FOOTERS.contains(&t)) {
                continue;
            }
            let name = scene::identity(e).and_then(|i| i.attr("name")).unwrap_or_default();
            let mut shape = build(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="0" name=""/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>"#,
            );
            if let Some(identity) = shape.at_mut(&["p:nvSpPr", "p:cNvPr"]) {
                identity.set("name", name);
            }
            if let Some(about) = shape.at_mut(&["p:nvSpPr", "p:nvPr"]) {
                let mut ph = ph.clone();
                ph.children.clear();
                ph.unset("hasCustomPrompt");
                about.push(ph);
            }
            shapes.push(shape);
        }
        shapes
    }

    /// Adds a part with a slide to the list of slides.
    fn list(&mut self, part: &str, after: Option<usize>) -> usize {
        let index = after.map_or(0, |after| (after + 1).min(self.slides.len()));
        let rel = self.package.relate(&self.main, "slide", part);
        // Smaller numbers are not allowed.
        let id = self.slides.iter().map(|s| s.id).max().unwrap_or(0).max(255) + 1;
        self.slides.insert(index, Slide { part: part.to_owned(), id, rel });
        self.write_slides(Some(id));
        index
    }

    /// Writes the list of slides. One of them can be new or have been moved.
    fn write_slides(&mut self, changed: Option<u32>) {
        let mut list = Element::new("p:sldIdLst");
        for slide in &self.slides {
            list.push(Element::new("p:sldId").with("id", slide.id).with("r:id", &slide.rel));
        }
        let ids: Vec<String> = self.slides.iter().map(|s| s.id.to_string()).collect();
        let Some(root) = self.package.xml_mut(&self.main) else { return };
        // Keep whatever other programs have noted about each slide.
        if let Some(old) = root.child("p:sldIdLst") {
            for entry in list.elements_mut() {
                if let Some(old) = old.elements().find(|o| o.attr("id") == entry.attr("id")) {
                    entry.children = old.children.clone();
                }
            }
        }
        root.put(list, &PRESENTATION);
        root.walk_mut(&mut |e| {
            if e.local() == "sectionLst" {
                sort_into_sections(e, &ids, changed.map(|id| id.to_string()));
            }
        });
    }

    pub fn duplicate_slide(&mut self, index: usize) -> usize {
        let from = self.package.clone();
        let old = self.part(index).to_owned();
        let Some(part) = self.package.adopt(&from, &old) else { return index };
        self.list(&part, Some(index))
    }

    pub fn remove_slide(&mut self, index: usize) {
        let slide = self.slides.remove(index);
        for rel in self.package.rels(&slide.part) {
            if matches!(rel.kind.as_str(), "notesSlide" | "comments") {
                self.package.remove(&rel.target);
            }
        }
        self.package.remove(&slide.part);
        self.package.forget_slide(&slide.part);
        self.write_slides(None);
        // Shows made of chosen slides must not mention it any more.
        if let Some(root) = self.package.xml_mut(&self.main) {
            for show in root.child_mut("p:custShowLst").into_iter().flat_map(Element::elements_mut) {
                if let Some(list) = show.child_mut("p:sldLst") {
                    list.children.retain(|node| {
                        !matches!(node, Node::Element(e) if e.attr("r:id") == Some(&slide.rel))
                    });
                }
            }
        }
    }

    /// Moves a slide so that it ends up at the place `to`.
    pub fn move_slide(&mut self, from: usize, to: usize) {
        if from == to || from >= self.slides.len() {
            return;
        }
        let slide = self.slides.remove(from);
        let id = slide.id;
        self.slides.insert(to.min(self.slides.len()), slide);
        self.write_slides(Some(id));
    }

    /// Changes the layout. Placeholders that are still empty are replaced by those of the new
    /// one, and everything else stays.
    pub fn set_layout(&mut self, index: usize, layout: &str) {
        let part = self.part(index).to_owned();
        let scene = self.scene(index);
        let wanted = self.placeholders(layout, false);
        let rels = self.package.rels(&part);
        let Some(rel) = rels.iter().find(|rel| rel.kind == "slideLayout") else { return };
        self.package.redirect(&part, &rel.id, layout);

        let Some(tree) = self.root_mut(index).at_mut(&["p:cSld", "p:spTree"]) else { return };
        let is_empty = |e: &Element| {
            let id = scene::identity(e).and_then(|i| i.number("id")).unwrap_or(0.0) as u32;
            scene.shape(id).is_some_and(|s| s.is_empty_placeholder())
        };
        tree.children.retain(|node| !matches!(node, Node::Element(e) if is_empty(e)));
        let general = |e: &Element| {
            let ph = scene::placeholder(e)?;
            Some(match ph.attr("type").unwrap_or("obj") {
                "title" | "ctrTitle" => "title".to_owned(),
                kind if FOOTERS.contains(&kind) => kind.to_owned(),
                _ => "body".to_owned(),
            })
        };
        // What is there takes the places of the new layout, one after the other.
        let mut open: Vec<Element> = wanted;
        for e in tree.elements_mut() {
            let Some(kind) = general(e) else { continue };
            let Some(place) = open.iter().position(|w| general(w).as_ref() == Some(&kind)) else { continue };
            let new = open.remove(place);
            let ph = scene::placeholder(&new).cloned();
            let about = e.elements_mut().find(|c| c.local().starts_with("nv"));
            if let (Some(ph), Some(about)) = (ph, about.and_then(|a| a.child_mut("p:nvPr"))) {
                about.put(ph, &["p:ph"]);
            }
        }
        for mut shape in open {
            set_id(&mut shape, free_id(tree));
            tree.push(shape);
        }
    }

    /// Paints the background of a slide, or gives it back the one of its layout.
    pub fn set_background(&mut self, index: usize, color: Option<Color>) {
        let Some(slide) = self.root_mut(index).child_mut("p:cSld") else { return };
        slide.remove("p:bg");
        if let Some(color) = color {
            let hex = color.hex();
            let bg = build(&format!(
                r#"<p:bg><p:bgPr><a:solidFill><a:srgbClr val="{hex}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"#
            ));
            slide.put(bg, &["p:bg", "p:spTree"]);
        }
    }

    // ---- Notes ----

    fn notes_body(root: &Element) -> Option<&Element> {
        let shapes = root.at(&["p:cSld", "p:spTree"])?.elements();
        shapes
            .filter(|e| scene::placeholder(e).is_some_and(|ph| ph.attr("type") == Some("body")))
            .find_map(|e| e.child("p:txBody"))
    }

    pub fn notes(&self, index: usize) -> String {
        let part = self.package.related(self.part(index), "notesSlide");
        let root = part.and_then(|part| self.package.xml(&part));
        let Some(body) = root.and_then(Deck::notes_body) else { return String::new() };
        let line = |p: &Element| -> String {
            let runs = p.elements().map(|r| match r.name.as_str() {
                "a:br" => "\n".to_owned(),
                _ => r.child("a:t").map(Element::text).unwrap_or_default(),
            });
            runs.collect()
        };
        body.all("a:p").map(line).collect::<Vec<_>>().join("\n")
    }

    pub fn set_notes(&mut self, index: usize, text: &str) {
        if self.notes(index) == text {
            return;
        }
        let part = match self.package.related(self.part(index), "notesSlide") {
            Some(part) => part,
            None => self.add_notes(index),
        };
        let Some(root) = self.package.xml_mut(&part) else { return };
        let Some(tree) = root.at_mut(&["p:cSld", "p:spTree"]) else { return };
        let is_body = |e: &&mut Element| {
            scene::placeholder(e).is_some_and(|ph| ph.attr("type") == Some("body"))
        };
        if let Some(body) = tree.elements_mut().filter(is_body).find_map(|e| e.child_mut("p:txBody")) {
            body.remove("a:p");
            for line in text.split('\n') {
                let mut p = Element::new("a:p");
                if !line.is_empty() {
                    p.push(Element::new("a:r").add(Element::new("a:t").with_text(line)));
                }
                body.push(p);
            }
        }
    }

    fn add_notes(&mut self, index: usize) -> String {
        let master = match self.package.related(&self.main, "notesMaster") {
            Some(master) => master,
            None => {
                let master = blank::add_notes_master(&mut self.package);
                let id = self.package.relate(&self.main, "notesMaster", &master);
                if let Some(root) = self.package.xml_mut(&self.main) {
                    let entry = Element::new("p:notesMasterId").with("r:id", id);
                    root.put(Element::new("p:notesMasterIdLst").add(entry), &PRESENTATION);
                }
                master
            }
        };
        let mut root = empty_part("p:notes");
        root.push(build(
            r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp></p:spTree></p:cSld>"#,
        ));
        root.push(build("<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"));
        let part = self.package.free_name("ppt/notesSlides/notesSlide", ".xml");
        self.package.insert_xml(&part, root, NOTES_TYPE);
        let slide = self.part(index).to_owned();
        self.package.relate(&part, "notesMaster", &master);
        self.package.relate(&part, "slide", &slide);
        self.package.relate(&slide, "notesSlide", &part);
        part
    }

    /// Adds a picture to the file, unless it is there already.
    pub fn add_media(&mut self, bytes: &[u8], ending: &str, content_type: &str) -> String {
        let known = self.package.names().filter(|n| n.starts_with("ppt/media/")).find(|name| {
            self.package.bytes(name).is_some_and(|b| *b == *bytes)
        });
        if let Some(name) = known {
            return name.to_owned();
        }
        let name = self.package.free_name("ppt/media/image", &format!(".{ending}"));
        self.package.insert_bytes(&name, bytes.to_vec(), content_type);
        name
    }

    /// Makes the file an ordinary presentation, and not a template or a show that starts by
    /// itself. The ending of its new name decides.
    pub fn set_ending(&mut self, ending: &str) {
        let has_macros = self.package.content_type(&self.main).is_some_and(|t| t.contains("macroEnabled"));
        let kind = match ending.to_ascii_lowercase().as_str() {
            "potx" => "openxmlformats-officedocument.presentationml.template",
            "ppsx" => "openxmlformats-officedocument.presentationml.slideshow",
            "pptm" => "ms-powerpoint.presentation.macroEnabled",
            "ppsm" => "ms-powerpoint.slideshow.macroEnabled",
            "potm" => "ms-powerpoint.template.macroEnabled",
            _ => "openxmlformats-officedocument.presentationml.presentation",
        };
        let is_mac = kind.contains("macroEnabled");
        self.package.set_type(&self.main, &format!("application/vnd.{kind}.main+xml"));
        // Macros are not allowed in a file whose name does not say so.
        if has_macros && !is_mac {
            for rel in self.package.rels(&self.main) {
                if rel.kind == "vbaProject" {
                    self.package.remove_rel(&self.main, &rel.id);
                    self.package.remove(&rel.target);
                }
            }
        }
    }
}

/// The start of a slide or something like it.
fn empty_part(name: &str) -> Element {
    Element::new(name)
        .with("xmlns:a", crate::xml::NS_A)
        .with("xmlns:r", crate::xml::NS_R)
        .with("xmlns:p", crate::xml::NS_P)
}

pub fn set_id(shape: &mut Element, id: u32) {
    let about = shape.elements_mut().find(|e| e.local().starts_with("nv"));
    let identity = about.and_then(|a| a.elements_mut().find(|e| e.local() == "cNvPr"));
    if let Some(identity) = identity {
        identity.set("id", id);
    }
}

/// A number that no shape below this element has.
pub fn free_id(tree: &Element) -> u32 {
    let mut highest = 1;
    tree.walk(&mut |e| {
        if e.local() == "cNvPr" {
            let id = e.number("id").unwrap_or(0.0) as u32;
            // Some programs use very large numbers.
            highest = highest.max(if id < u32::MAX / 4 { id } else { 0 });
        }
    });
    highest + 1
}

/// PowerPoint can group slides into sections, which must list every slide in order. A slide
/// that is new or moved joins the section of the slide before it.
fn sort_into_sections(sections: &mut Element, slides: &[String], changed: Option<String>) {
    let mut lists: Vec<Vec<String>> = Vec::new();
    for section in sections.elements() {
        let list = section.elements().find(|e| e.local() == "sldIdLst");
        let ids = list.into_iter().flat_map(Element::elements).filter_map(|e| e.attr("id"));
        lists.push(ids.map(str::to_owned).collect());
    }
    if lists.is_empty() {
        return;
    }
    let old = |id: &String| {
        let is_changed = changed.as_ref() == Some(id);
        lists.iter().position(|list| list.contains(id)).filter(|_| !is_changed)
    };
    let mut new: Vec<Vec<String>> = vec![Vec::new(); lists.len()];
    let mut current = slides.iter().find_map(old).unwrap_or(0);
    for id in slides {
        current = old(id).unwrap_or(current);
        new[current].push(id.clone());
    }
    for (section, ids) in sections.elements_mut().zip(new) {
        let list = section.elements_mut().find(|e| e.local() == "sldIdLst");
        let Some(list) = list else { continue };
        let name = list.name.replace("sldIdLst", "sldId");
        list.children = ids.iter().map(|id| Node::Element(Element::new(&name).with("id", id))).collect();
    }
}

/// Earlier and later versions of the presentation.
#[derive(Default)]
pub struct History {
    undo: Vec<Deck>,
    redo: Vec<Deck>,
}

impl History {
    /// Call with the state before a change.
    pub fn record(&mut self, before: Deck) {
        self.undo.push(before);
        self.redo.clear();
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, deck: &mut Deck) -> bool {
        History::step(&mut self.undo, &mut self.redo, deck)
    }

    pub fn redo(&mut self, deck: &mut Deck) -> bool {
        History::step(&mut self.redo, &mut self.undo, deck)
    }

    fn step(from: &mut Vec<Deck>, to: &mut Vec<Deck>, deck: &mut Deck) -> bool {
        let Some(other) = from.pop() else { return false };
        to.push(std::mem::replace(deck, other));
        true
    }
}
