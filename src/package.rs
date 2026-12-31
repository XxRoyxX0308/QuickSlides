//! A PowerPoint file is a zip archive with many small files, called parts, that refer to each
//! other. Parts that nobody changes are written back byte for byte.

use crate::xml::{self, Element};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use zip::write::SimpleFileOptions;

const TYPES: &str = "[Content_Types].xml";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
/// No real part is larger, but a harmful file could claim to be.
const MAX_PART: u64 = 2 << 30;

/// Why a file could not be opened.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// It is locked with a password.
    Locked,
    /// It is not a presentation, or not one that can be read.
    Unknown,
    Damaged(String),
}

pub fn damaged(error: impl std::fmt::Display) -> Problem {
    Problem::Damaged(error.to_string())
}

#[derive(Clone, Debug)]
enum Part {
    Bytes(Arc<[u8]>),
    /// The bytes are there until the tree is changed.
    Xml { tree: Arc<Element>, bytes: Option<Arc<[u8]>> },
}

/// Cloning is cheap, as all parts are shared. That makes undo simple.
#[derive(Clone, Debug, Default)]
pub struct Package {
    parts: BTreeMap<String, Part>,
}

/// A reference from one part to another part, or to something outside the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Rel {
    pub id: String,
    /// The last word of its type, such as `slideLayout`.
    pub kind: String,
    /// The whole type.
    pub address: String,
    /// The name of a part, or an address if it is outside.
    pub target: String,
    pub is_outside: bool,
}

impl PartialEq for Package {
    fn eq(&self, other: &Package) -> bool {
        let same = |a: &Part, b: &Part| match (a, b) {
            (Part::Bytes(a), Part::Bytes(b)) => Arc::ptr_eq(a, b) || a == b,
            (Part::Xml { tree: a, .. }, Part::Xml { tree: b, .. }) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        };
        self.parts.len() == other.parts.len()
            && self.parts.iter().zip(&other.parts).all(|(a, b)| a.0 == b.0 && same(a.1, b.1))
    }
}

impl Package {
    pub fn read(bytes: &[u8]) -> Result<Package, Problem> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
        let mut files = Vec::new();
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(damaged)?;
            if file.is_dir() {
                continue;
            }
            let name = file.name().map_err(damaged)?.replace('\\', "/").trim_start_matches('/').to_owned();
            let mut bytes = Vec::new();
            file.take(MAX_PART).read_to_end(&mut bytes).map_err(damaged)?;
            files.push((name, bytes));
        }
        let parts = files.into_par_iter().map(|(name, bytes)| {
            let is_xml = [".xml", ".rels", ".vml"].iter().any(|end| name.ends_with(end));
            let bytes: Arc<[u8]> = bytes.into();
            // A broken part that nothing needs is no reason to refuse the whole file.
            let part = match is_xml.then(|| xml::parse(&bytes)) {
                Some(Ok(tree)) => Part::Xml { tree: tree.into(), bytes: Some(bytes) },
                _ => Part::Bytes(bytes),
            };
            (name, part)
        });
        let package = Package { parts: parts.collect() };
        if package.xml(TYPES).is_none() {
            return Err(Problem::Unknown);
        }
        Ok(package)
    }

    pub fn write(&self) -> Result<Vec<u8>, String> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let used = self.used();
        let kept = |name: &str| !name.starts_with("ppt/") || used.contains(name);
        let mut types = self.xml(TYPES).cloned().unwrap_or_else(empty_types);
        types.children.retain(|node| match node {
            xml::Node::Element(e) => e.attr("PartName").is_none_or(|name| {
                let name = name.trim_start_matches('/');
                self.parts.contains_key(name) && kept(name)
            }),
            xml::Node::Text(_) => true,
        });
        let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
            // Pictures and videos are compressed already.
            let packed = ["png", "jpg", "jpeg", "gif", "mp4", "m4v", "mp3", "m4a", "wmv"];
            let method = if packed.contains(&extension(name).as_str()) {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            };
            let options = SimpleFileOptions::default()
                .compression_method(method)
                .large_file(bytes.len() as u64 >= u32::MAX as u64);
            zip.start_file(name, options).map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())
        };
        // Some programs want to see this one first.
        add(TYPES, &types.to_bytes())?;
        for (name, part) in self.parts.iter().filter(|(name, _)| *name != TYPES && kept(name)) {
            match part {
                Part::Bytes(bytes) | Part::Xml { bytes: Some(bytes), .. } => add(name, bytes)?,
                Part::Xml { tree, .. } => add(name, &tree.to_bytes())?,
            }
        }
        Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
    }

    /// Parts that can be reached from the start, and the lists of what they refer to.
    fn used(&self) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        let mut open = vec![String::new()];
        while let Some(part) = open.pop() {
            for rel in self.rels(&part).into_iter().filter(|rel| !rel.is_outside) {
                if used.insert(rel.target.clone()) {
                    used.insert(rels_name(&rel.target));
                    open.push(rel.target);
                }
            }
        }
        used
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.keys().map(String::as_str)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.parts.contains_key(name)
    }

    pub fn xml(&self, name: &str) -> Option<&Element> {
        match self.parts.get(name)? {
            Part::Xml { tree, .. } => Some(tree),
            Part::Bytes(_) => None,
        }
    }

    /// Shared, and the same one until the part changes.
    pub fn tree(&self, name: &str) -> Option<&Arc<Element>> {
        match self.parts.get(name)? {
            Part::Xml { tree, .. } => Some(tree),
            Part::Bytes(_) => None,
        }
    }

    pub fn rels_tree(&self, name: &str) -> Option<&Arc<Element>> {
        self.tree(&rels_name(name))
    }

    pub fn xml_mut(&mut self, name: &str) -> Option<&mut Element> {
        match self.parts.get_mut(name)? {
            Part::Xml { tree, bytes } => {
                *bytes = None;
                Some(Arc::make_mut(tree))
            }
            Part::Bytes(_) => None,
        }
    }

    pub fn bytes(&self, name: &str) -> Option<Arc<[u8]>> {
        match self.parts.get(name)? {
            Part::Bytes(bytes) | Part::Xml { bytes: Some(bytes), .. } => Some(bytes.clone()),
            Part::Xml { tree, .. } => Some(tree.to_bytes().into()),
        }
    }

    /// Adds or replaces a part.
    pub fn insert_xml(&mut self, name: &str, tree: Element, content_type: &str) {
        self.parts.insert(name.to_owned(), Part::Xml { tree: tree.into(), bytes: None });
        self.set_type(name, content_type);
    }

    /// Adds a part with bytes, such as a picture. The type goes by the ending of the name.
    pub fn insert_bytes(&mut self, name: &str, bytes: Vec<u8>, content_type: &str) {
        self.parts.insert(name.to_owned(), Part::Bytes(bytes.into()));
        let ending = extension(name);
        let types = self.types();
        let known = types
            .all("Default")
            .any(|e| e.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case(&ending)));
        if !known {
            let entry = Element::new("Default")
                .with("Extension", &ending)
                .with("ContentType", content_type);
            types.children.insert(0, xml::Node::Element(entry));
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.parts.remove(name);
        self.parts.remove(&rels_name(name));
        let path = format!("/{name}");
        self.types().children.retain(
            |node| !matches!(node, xml::Node::Element(e) if e.attr("PartName") == Some(&path)),
        );
    }

    fn types(&mut self) -> &mut Element {
        let part = self.parts.entry(TYPES.to_owned());
        part.or_insert_with(|| Part::Xml { tree: empty_types().into(), bytes: None });
        self.xml_mut(TYPES).expect("was just added")
    }

    pub fn content_type(&self, name: &str) -> Option<&str> {
        let types = self.xml(TYPES)?;
        let path = format!("/{name}");
        let by_name = types
            .all("Override")
            .find(|e| e.attr("PartName").is_some_and(|n| n.eq_ignore_ascii_case(&path)));
        let ending = extension(name);
        let by_ending = || {
            types
                .all("Default")
                .find(|e| e.attr("Extension").is_some_and(|x| x.eq_ignore_ascii_case(&ending)))
        };
        by_name.or_else(by_ending)?.attr("ContentType")
    }

    pub fn set_type(&mut self, name: &str, content_type: &str) {
        let path = format!("/{name}");
        let types = self.types();
        let old = types.elements_mut().find(|e| e.attr("PartName") == Some(&path));
        match old {
            Some(entry) => entry.set("ContentType", content_type),
            None => types.push(
                Element::new("Override").with("PartName", path).with("ContentType", content_type),
            ),
        }
    }

    /// What a part refers to. The empty name stands for the whole file.
    pub fn rels(&self, part: &str) -> Vec<Rel> {
        let Some(list) = self.xml(&rels_name(part)) else { return Vec::new() };
        let read = |e: &Element| {
            let is_outside = e.attr("TargetMode") == Some("External");
            let (target, address) = (e.attr("Target")?, e.attr("Type")?);
            Some(Rel {
                id: e.attr("Id")?.to_owned(),
                kind: address.rsplit('/').next()?.to_owned(),
                address: address.to_owned(),
                target: if is_outside { target.to_owned() } else { self.find(part, target) },
                is_outside,
            })
        };
        list.elements().filter_map(read).collect()
    }

    /// The part that a reference means. A few programs get upper and lower case wrong.
    fn find(&self, from: &str, target: &str) -> String {
        let name = resolve(from, target);
        if self.parts.contains_key(&name) {
            return name;
        }
        let same = self.parts.keys().find(|key| key.eq_ignore_ascii_case(&name));
        same.cloned().unwrap_or(name)
    }

    pub fn rel(&self, part: &str, id: &str) -> Option<Rel> {
        self.rels(part).into_iter().find(|rel| rel.id == id)
    }

    /// The first part of this kind that a part refers to.
    pub fn related(&self, part: &str, kind: &str) -> Option<String> {
        let is_it = |rel: &Rel| rel.kind == kind && !rel.is_outside;
        self.rels(part).into_iter().find(is_it).map(|rel| rel.target)
    }

    /// Refers to a part, and returns the new id. A reference that is there already is used again.
    pub fn relate(&mut self, part: &str, kind: &str, target: &str) -> String {
        let word = kind.rsplit('/').next().unwrap_or(kind);
        let known = |rel: &Rel| rel.kind == word && rel.target == target && !rel.is_outside;
        if let Some(rel) = self.rels(part).into_iter().find(known) {
            return rel.id;
        }
        self.add_rel(part, kind, &relative(part, target), false)
    }

    /// Refers to an address on the internet, and returns the new id or the one that it has already.
    pub fn relate_outside(&mut self, part: &str, kind: &str, address: &str) -> String {
        let word = kind.rsplit('/').next().unwrap_or(kind);
        let known = |rel: &Rel| rel.kind == word && rel.target == address && rel.is_outside;
        if let Some(rel) = self.rels(part).into_iter().find(known) {
            return rel.id;
        }
        self.add_rel(part, kind, address, true)
    }

    fn add_rel(&mut self, part: &str, kind: &str, target: &str, is_outside: bool) -> String {
        let taken: Vec<String> = self.rels(part).into_iter().map(|rel| rel.id).collect();
        let id = (1..).map(|n| format!("rId{n}")).find(|id| !taken.contains(id)).unwrap();
        let kind = if kind.contains('/') { kind.to_owned() } else { format!("{REL}{kind}") };
        self.write_rel(part, &id, &kind, target, is_outside);
        id
    }

    fn write_rel(&mut self, part: &str, id: &str, kind: &str, target: &str, is_outside: bool) {
        let mut rel = Element::new("Relationship")
            .with("Id", id)
            .with("Type", kind)
            .with("Target", target);
        if is_outside {
            rel.set("TargetMode", "External");
        }
        let empty = || {
            let tree = Element::new("Relationships")
                .with("xmlns", "http://schemas.openxmlformats.org/package/2006/relationships");
            Part::Xml { tree: tree.into(), bytes: None }
        };
        let name = rels_name(part);
        self.parts.entry(name.clone()).or_insert_with(empty);
        if let Some(list) = self.xml_mut(&name) {
            list.push(rel);
        }
    }

    /// Lets a reference go to another part.
    pub fn redirect(&mut self, part: &str, id: &str, target: &str) {
        let target = relative(part, target);
        let list = self.xml_mut(&rels_name(part));
        if let Some(rel) = list.and_then(|l| l.elements_mut().find(|e| e.attr("Id") == Some(id))) {
            rel.set("Target", target);
        }
    }

    /// Lets a reference to the internet go to another address.
    pub fn readdress(&mut self, part: &str, id: &str, address: &str) {
        let list = self.xml_mut(&rels_name(part));
        if let Some(rel) = list.and_then(|l| l.elements_mut().find(|e| e.attr("Id") == Some(id))) {
            rel.set("Target", address);
        }
    }

    pub fn remove_rel(&mut self, part: &str, id: &str) {
        if let Some(list) = self.xml_mut(&rels_name(part)) {
            list.children
                .retain(|node| !matches!(node, xml::Node::Element(e) if e.attr("Id") == Some(id)));
        }
    }

    /// Changes a part, and forgets the references that it does not need any more.
    pub fn trim(&mut self, name: &str, change: impl FnOnce(&mut Element)) {
        let ids = |root: &Element| {
            let mut ids = BTreeSet::new();
            root.walk(&mut |e| {
                let own = e.attrs.iter().filter(|(name, _)| name.starts_with("r:"));
                ids.extend(own.map(|(_, id)| id.clone()));
            });
            ids
        };
        let Some(root) = self.xml_mut(name) else { return };
        let before = ids(root);
        change(root);
        let after = ids(root);
        before.difference(&after).for_each(|id| self.remove_rel(name, id));
    }

    /// Removes everything that refers to a slide, such as links on other slides.
    pub fn forget_slide(&mut self, slide: &str) {
        let names: Vec<String> = self.parts.keys().cloned().collect();
        for name in names {
            for rel in self.rels(&name) {
                if rel.kind == "slide" && rel.target == slide && !rel.is_outside {
                    self.xml_mut(&name).into_iter().for_each(|root| drop_links(root, &rel.id));
                    self.remove_rel(&name, &rel.id);
                }
            }
        }
    }

    /// Whether a link to a slide of that file works in this one.
    pub fn has_slide_of(&self, from: &Package, slide: &str) -> bool {
        // Themes never change, so copies of the same file still have the same ones.
        let is_same = |name: &String| {
            let trees = self.tree(name).zip(from.tree(name));
            name.contains("/theme/") && trees.is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        };
        self.contains(slide) && self.parts.keys().any(is_same)
    }

    /// Copies a part from another file, or from this one, with everything that belongs to it
    /// alone. Pictures and layouts are shared instead. Returns the name of the copy.
    pub fn adopt(&mut self, from: &Package, name: &str) -> Option<String> {
        self.adopt_with(from, name, &mut BTreeMap::new())
    }

    fn adopt_with(
        &mut self,
        from: &Package,
        name: &str,
        done: &mut BTreeMap<String, String>,
    ) -> Option<String> {
        if let Some(copy) = done.get(name) {
            return Some(copy.clone());
        }
        let part = from.parts.get(name)?.clone();
        if let Part::Bytes(bytes) = &part {
            // The same picture or video is only kept once.
            let is_same = |other: &Part| matches!(other, Part::Bytes(b) if Arc::ptr_eq(b, bytes) || b == bytes);
            let same = self.parts.iter().find(|(key, other)| extension(key) == extension(name) && is_same(other));
            if let Some((key, _)) = same.filter(|_| name.contains("/media/")) {
                return Some(key.clone());
            }
        }
        let file = split(name).1;
        let stem = file.split('.').next().unwrap_or(file).trim_end_matches(|c: char| c.is_ascii_digit());
        let folder = split(name).0;
        let copy = self.free_name(&format!("{folder}/{stem}"), &format!(".{}", extension(name)));
        self.parts.insert(copy.clone(), part.clone());
        done.insert(name.to_owned(), copy.clone());
        if let Some(content_type) = from.content_type(name).map(str::to_owned) {
            match part {
                Part::Xml { .. } => self.set_type(&copy, &content_type),
                Part::Bytes(bytes) => self.insert_bytes(&copy, bytes.to_vec(), &content_type),
            }
        }
        for rel in from.rels(name) {
            let is_link = rel.kind == "slide" && !done.contains_key(&rel.target);
            if is_link && !self.has_slide_of(from, &rel.target) {
                self.xml_mut(&copy).into_iter().for_each(|root| drop_links(root, &rel.id));
                continue;
            }
            // Comments belong to the original.
            if rel.kind == "comments" {
                continue;
            }
            let target = if rel.is_outside {
                rel.target
            } else if is_link || self.is_shared(from, &rel) {
                relative(&copy, &rel.target)
            } else {
                relative(&copy, &self.adopt_with(from, &rel.target, done)?)
            };
            self.write_rel(&copy, &rel.id, &rel.address, &target, rel.is_outside);
        }
        Some(copy)
    }

    /// Slides of one file have these in common.
    fn is_shared(&self, from: &Package, rel: &Rel) -> bool {
        let kinds = ["slideLayout", "slideMaster", "notesMaster", "theme", "image", "media", "video", "audio"];
        let same = |a: &Part, b: &Part| match (a, b) {
            (Part::Bytes(a), Part::Bytes(b)) => Arc::ptr_eq(a, b),
            (Part::Xml { tree: a, .. }, Part::Xml { tree: b, .. }) => Arc::ptr_eq(a, b),
            _ => false,
        };
        let parts = self.parts.get(&rel.target).zip(from.parts.get(&rel.target));
        kinds.contains(&rel.kind.as_str()) && parts.is_some_and(|(a, b)| same(a, b))
    }

    /// A name that is not taken, such as `ppt/slides/slide7.xml`.
    pub fn free_name(&self, start: &str, end: &str) -> String {
        let taken = |name: &String| self.parts.keys().any(|key| key.eq_ignore_ascii_case(name));
        (1..).map(|n| format!("{start}{n}{end}")).find(|name| !taken(name)).unwrap()
    }
}

/// Removes the links that use a reference.
pub fn drop_links(root: &mut Element, id: &str) {
    root.walk_mut(&mut |e| {
        e.children.retain(|node| {
            let xml::Node::Element(link) = node else { return true };
            let is_link = matches!(link.local(), "hlinkClick" | "hlinkMouseOver" | "hlinkHover");
            !(is_link && link.attr("r:id") == Some(id))
        });
    });
}

fn empty_types() -> Element {
    Element::new("Types")
        .with("xmlns", "http://schemas.openxmlformats.org/package/2006/content-types")
        .add(
            Element::new("Default")
                .with("Extension", "rels")
                .with("ContentType", "application/vnd.openxmlformats-package.relationships+xml"),
        )
        .add(
            Element::new("Default")
                .with("Extension", "xml")
                .with("ContentType", "application/xml"),
        )
}

pub fn extension(name: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.rsplit_once('.').map_or(String::new(), |(_, ending)| ending.to_ascii_lowercase())
}

fn split(part: &str) -> (&str, &str) {
    part.rsplit_once('/').unwrap_or(("", part))
}

fn rels_name(part: &str) -> String {
    match split(part) {
        ("", file) => format!("_rels/{file}.rels"),
        (folder, file) => format!("{folder}/_rels/{file}.rels"),
    }
}

/// `../media/a.png`, seen from `ppt/slides/slide1.xml`, is `ppt/media/a.png`.
fn resolve(from: &str, target: &str) -> String {
    let target = unquote(target.split('#').next().unwrap_or(target)).replace('\\', "/");
    let mut folders: Vec<&str> = Vec::new();
    if !target.starts_with('/') {
        folders.extend(split(from).0.split('/').filter(|f| !f.is_empty()));
    }
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                folders.pop();
            }
            step => folders.push(step),
        }
    }
    folders.join("/")
}

/// The opposite of [`resolve`].
fn relative(from: &str, target: &str) -> String {
    let from: Vec<&str> = split(from).0.split('/').filter(|f| !f.is_empty()).collect();
    let to: Vec<&str> = target.split('/').collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count().min(to.len() - 1);
    let up = std::iter::repeat_n("..", from.len() - shared);
    up.chain(to[shared..].iter().copied()).collect::<Vec<_>>().join("/")
}

/// Turns `%20` into a space.
fn unquote(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let code = text.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match code.filter(|_| bytes[i] == b'%') {
            Some(code) => {
                out.push(code);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_go_both_ways() {
        let slide = "ppt/slides/slide1.xml";
        for (target, part) in [
            ("../media/a.png", "ppt/media/a.png"),
            ("slide2.xml", "ppt/slides/slide2.xml"),
            ("../../docProps/app.xml", "docProps/app.xml"),
        ] {
            assert_eq!(resolve(slide, target), part);
            assert_eq!(relative(slide, part), target);
        }
        assert_eq!(resolve(slide, "/ppt/media/my%20photo.png"), "ppt/media/my photo.png");
        assert_eq!(relative("", "ppt/presentation.xml"), "ppt/presentation.xml");
        assert_eq!(resolve("", "ppt/presentation.xml"), "ppt/presentation.xml");
        assert_eq!(rels_name(slide), "ppt/slides/_rels/slide1.xml.rels");
        assert_eq!(rels_name(""), "_rels/.rels");
    }

    #[test]
    fn unused_parts_are_left_out() {
        let mut package = Package::default();
        let kind = "application/xml";
        for name in ["ppt/a.xml", "ppt/b.xml", "ppt/lost.xml", "other/kept.xml"] {
            package.insert_xml(name, Element::new("x"), kind);
        }
        package.relate("", "officeDocument", "ppt/a.xml");
        let id = package.relate("ppt/a.xml", "slide", "ppt/b.xml");
        assert_eq!(package.relate("ppt/a.xml", "slide", "ppt/b.xml"), id);
        package.relate_outside("ppt/b.xml", "hyperlink", "https://example.com/?a=1&b=2");
        let copy = Package::read(&package.write().unwrap()).unwrap();
        assert!(copy.contains("ppt/b.xml") && copy.contains("other/kept.xml"));
        assert!(!copy.contains("ppt/lost.xml"));
        assert_eq!(copy.related("ppt/a.xml", "slide").as_deref(), Some("ppt/b.xml"));
        assert_eq!(copy.rels("ppt/b.xml")[0].target, "https://example.com/?a=1&b=2");
        assert_eq!(copy.content_type("ppt/b.xml"), Some(kind));
        assert_eq!(copy.free_name("ppt/", ".xml"), "ppt/1.xml");
    }
}
