//! Changes to the things on a slide.

use crate::colors::Color;
use crate::deck::{Deck, free_id, set_id};
use crate::images::Import;
use crate::package::{Package, drop_links};
use crate::render;
use crate::scene::{self, Body, Frame, Shape};
use crate::shapes::{ANGLE, EMU};
use crate::style::Tip;
use crate::text::{Spot, TextLayout};
use crate::typing;
use crate::words::{Anchor, Fit, Words};
use crate::xml::{Element, Node, build};

/// What `p:spPr` contains, in this order.
pub const SHAPE_ORDER: [&str; 14] = [
    "a:xfrm", "a:custGeom", "a:prstGeom", "a:noFill", "a:solidFill", "a:gradFill", "a:blipFill",
    "a:pattFill", "a:grpFill", "a:ln", "a:effectLst", "a:effectDag", "a:scene3d", "a:sp3d",
];
pub const LINE_ORDER: [&str; 11] = [
    "a:noFill", "a:solidFill", "a:gradFill", "a:pattFill", "a:prstDash", "a:custDash", "a:round",
    "a:bevel", "a:miter", "a:headEnd", "a:tailEnd",
];
const FILLS: [&str; 6] =
    ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill"];
const CELL_ORDER: [&str; 12] = [
    "a:lnL", "a:lnR", "a:lnT", "a:lnB", "a:lnTlToBr", "a:lnBlToTr", "a:cell3D", "a:noFill",
    "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill",
];

/// What `a:bodyPr` contains. There is only one of the three kinds of fitting.
const FIT_ORDER: [&str; 7] = [
    "a:prstTxWarp", "a:noAutofit", "a:normAutofit", "a:spAutoFit", "a:scene3d", "a:sp3d", "a:extLst",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

/// Something to change about the line of a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineChange {
    /// `None` for no line at all.
    Color(Option<Color>),
    /// In points.
    Width(f64),
    /// The name of a kind of dashes, such as `dash` or `solid`.
    Dash(&'static str),
    Start(Tip),
    End(Tip),
}

/// Text on a slide: in a shape, or in the cell of a table with this row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub shape: u32,
    pub cell: Option<(usize, usize)>,
}

/// Copied shapes, together with the file they come from.
#[derive(Clone)]
pub struct Clip {
    package: Package,
    part: String,
    shapes: Vec<Element>,
    /// The slide they come from, so that a copy on the same one can lie next to them.
    pub slide: u32,
}

fn is_shape(e: &Element) -> bool {
    matches!(e.local(), "sp" | "cxnSp" | "pic" | "graphicFrame" | "grpSp" | "contentPart")
}

fn id_of(e: &Element) -> Option<u32> {
    scene::identity(e)?.number("id").map(|id| id as u32)
}

/// Whether the element is the shape, or a wrapper with versions of it.
fn holds(node: &Node, id: u32) -> bool {
    match node {
        Node::Element(e) if e.local() == "AlternateContent" => {
            e.elements().any(|version| version.children.iter().any(|node| holds(node, id)))
        }
        Node::Element(e) => is_shape(e) && id_of(e) == Some(id),
        Node::Text(_) => false,
    }
}

/// The group that a shape is in, and its place there.
fn parent_of(tree: &mut Element, id: u32) -> Option<(&mut Element, usize)> {
    if let Some(index) = tree.children.iter().position(|node| holds(node, id)) {
        return Some((tree, index));
    }
    tree.elements_mut().filter(|e| e.local() == "grpSp").find_map(|group| parent_of(group, id))
}

/// A shape on a slide, if the file has only one version of it.
pub fn shape_mut(slide: &mut Element, id: u32) -> Option<&mut Element> {
    let (parent, index) = parent_of(slide.at_mut(&["p:cSld", "p:spTree"])?, id)?;
    match &mut parent.children[index] {
        Node::Element(shape) if is_shape(shape) => Some(shape),
        _ => None,
    }
}

/// The same shape, or what holds its versions.
pub fn place_mut(slide: &mut Element, id: u32) -> Option<&mut Element> {
    let (parent, index) = parent_of(slide.at_mut(&["p:cSld", "p:spTree"])?, id)?;
    match &mut parent.children[index] {
        Node::Element(place) => Some(place),
        Node::Text(_) => None,
    }
}

/// The text body of a shape, or of a cell in it.
pub fn text_body_mut(shape: &mut Element, cell: Option<(usize, usize)>) -> Option<&mut Element> {
    if cell.is_none() {
        return shape.elements_mut().find(|e| e.local() == "txBody");
    }
    cell_mut(shape, cell)?.child_mut("a:txBody")
}

/// A cell of a table, by its row and its column.
pub fn cell_mut(shape: &mut Element, cell: Option<(usize, usize)>) -> Option<&mut Element> {
    let (row, column) = cell?;
    let table = shape.at_mut(&["a:graphic", "a:graphicData", "a:tbl"])?;
    let row = table.elements_mut().filter(|e| e.name == "a:tr").nth(row)?;
    row.elements_mut().filter(|e| e.name == "a:tc").nth(column)
}

fn emu(points: f64) -> i64 {
    (points * EMU).round() as i64
}

/// Writes a frame into `a:xfrm` or `p:xfrm`, and leaves what else is in there.
pub fn write_frame(xfrm: &mut Element, frame: &Frame) {
    let mut flag = |name: &str, on: bool| if on { xfrm.set(name, 1) } else { xfrm.unset(name) };
    flag("flipH", frame.flip_h);
    flag("flipV", frame.flip_v);
    let turn = (frame.turn.rem_euclid(360.0) * ANGLE).round() as i64;
    if turn == 0 { xfrm.unset("rot") } else { xfrm.set("rot", turn) }
    let order = ["a:off", "a:ext", "a:chOff", "a:chExt"];
    let off = xfrm.need("a:off", &order);
    off.set("x", emu(frame.x));
    off.set("y", emu(frame.y));
    let ext = xfrm.need("a:ext", &order);
    ext.set("cx", emu(frame.w).max(0));
    ext.set("cy", emu(frame.h).max(0));
}

impl Deck {
    fn tree_mut(&mut self, slide: usize) -> Option<&mut Element> {
        self.root_mut(slide).at_mut(&["p:cSld", "p:spTree"])
    }

    /// Changes a shape, in all versions of it that the file has.
    fn change(&mut self, slide: usize, id: u32, mut change: impl FnMut(&mut Element)) {
        let Some(tree) = self.tree_mut(slide) else { return };
        tree.walk_mut(&mut |e| {
            if is_shape(e) && id_of(e) == Some(id) {
                change(e);
            }
        });
    }

    fn change_properties(&mut self, slide: usize, id: u32, mut change: impl FnMut(&mut Element)) {
        self.change(slide, id, |e| {
            if let Some(properties) = e.elements_mut().find(|p| p.local() == "spPr") {
                change(properties);
            }
        });
    }

    // ---- Place and order ----

    /// Moves, resizes or turns a shape. The frame is the one on the slide, even for shapes in a
    /// group.
    pub fn set_frame(&mut self, slide: usize, id: u32, frame: Frame) {
        let scene = self.scene(slide);
        let path = scene.path(id);
        let Some((shape, groups)) = path.split_last() else { return };
        let inner = groups.iter().fold(frame, |frame, group| group.frame.inside(&frame));
        let frame = shape.unit.write(inner);
        let before = shape.unit.write(shape.frame);
        self.change(slide, id, |e| match e.local() {
            "graphicFrame" => {
                write_frame(e.need("p:xfrm", &["p:nvGraphicFramePr", "p:xfrm", "a:graphic"]), &frame);
                if let Some(table) = e.at_mut(&["a:graphic", "a:graphicData", "a:tbl"]) {
                    stretch_table(table, frame.w / before.w.max(1.0), frame.h / before.h.max(1.0));
                }
            }
            _ => {
                let own = e.elements_mut().find(|p| matches!(p.local(), "spPr" | "grpSpPr"));
                let Some(xfrm) = own.map(|p| p.need("a:xfrm", &SHAPE_ORDER)) else { return };
                write_frame(xfrm, &frame);
                if e.local() == "grpSp"
                    && let Some(xfrm) = e.at_mut(&["p:grpSpPr", "a:xfrm"])
                    && xfrm.child("a:chExt").is_none()
                {
                    // Without these, the things inside would not move along.
                    xfrm.push(Element::new("a:chOff").with("x", emu(before.x)).with("y", emu(before.y)));
                    xfrm.push(Element::new("a:chExt").with("cx", emu(before.w)).with("cy", emu(before.h)));
                }
            }
        });
    }

    /// Gives a shape another size. Text boxes are usually as high as their text, but this ends once
    /// somebody pulls them further.
    pub fn resize(&mut self, slide: usize, id: u32, frame: Frame) {
        let scene = self.scene(slide);
        let (Some(shape), Some(old)) = (scene.shape(id), scene.place(id)) else { return };
        let is_new = |old: f64, new: f64| (old - new).abs() > 0.1;
        let words = shape.words.as_ref().filter(|words| words.fit == Fit::Grow);
        if words.is_some_and(|words| !words.wraps) && is_new(old.w, frame.w) {
            // Now there is a width at which lines have to break.
            self.change_body(slide, id, |body| body.set("wrap", "square"));
        }
        self.set_frame(slide, id, frame);
        self.fit_text(slide, id);
        let fitted = if words.is_some() { self.scene(slide).place(id) } else { None };
        let is_larger = |fitted: Frame| {
            is_new(old.h, frame.h) && frame.h > fitted.h + 0.5
                || is_new(old.w, frame.w) && frame.w > fitted.w + 0.5
        };
        if fitted.is_some_and(is_larger) {
            self.change_body(slide, id, |body| {
                body.remove("a:spAutoFit");
                body.put(Element::new("a:noAutofit"), &FIT_ORDER);
            });
            self.set_frame(slide, id, frame);
        }
    }

    /// Changes how the text of a shape lies in it.
    fn change_body(&mut self, slide: usize, id: u32, mut change: impl FnMut(&mut Element)) {
        self.change(slide, id, |e| {
            let body = e.elements_mut().find(|c| c.local() == "txBody");
            if let Some(body) = body {
                change(body.need("a:bodyPr", &["a:bodyPr", "a:lstStyle", "a:p"]));
            }
        });
    }

    pub fn set_order(&mut self, slide: usize, id: u32, order: Order) {
        let Some((parent, index)) = self.tree_mut(slide).and_then(|t| parent_of(t, id)) else { return };
        let node = parent.children.remove(index);
        let is_place = |n: &Node| {
            matches!(n, Node::Element(e) if is_shape(e) || e.local() == "AlternateContent")
        };
        let places: Vec<usize> =
            (0..parent.children.len()).filter(|&i| is_place(&parent.children[i])).collect();
        let before = places.iter().filter(|&&i| i < index).count();
        let wanted = match order {
            Order::Front => places.len(),
            Order::Forward => (before + 1).min(places.len()),
            Order::Backward => before.saturating_sub(1),
            Order::Back => 0,
        };
        // Behind the last shape, but before anything that must come at the end.
        let end = places.last().map_or(index, |last| last + 1);
        let index = places.get(wanted).copied().unwrap_or(end);
        parent.children.insert(index, node);
    }

    pub fn remove_shapes(&mut self, slide: usize, ids: &[u32]) {
        for &id in ids {
            if let Some((parent, index)) = self.tree_mut(slide).and_then(|tree| parent_of(tree, id)) {
                parent.children.remove(index);
            }
        }
        if let Some(tree) = self.tree_mut(slide) {
            remove_empty_groups(tree);
            tree.walk_mut(&mut |e| {
                // Connectors let go of what is not there any more.
                let is_lost = |n: &Node| {
                    matches!(n, Node::Element(c) if matches!(c.local(), "stCxn" | "endCxn")
                        && c.number("id").is_some_and(|id| ids.contains(&(id as u32))))
                };
                e.children.retain(|node| !is_lost(node));
            });
        }
        self.forget_animations(slide);
    }

    /// Removes animations of shapes and paragraphs that do not exist any more. PowerPoint would
    /// offer to repair the file otherwise.
    fn forget_animations(&mut self, slide: usize) {
        let mut known: Vec<(u32, usize)> = Vec::new();
        self.root(slide).walk(&mut |e| {
            if let Some(id) = id_of(e).filter(|_| is_shape(e)) {
                let body = e.elements().find(|c| c.local() == "txBody");
                known.push((id, body.map_or(0, |b| b.all("a:p").count())));
            }
        });
        if self.root(slide).child("p:timing").is_none() {
            return;
        }
        let is_known = |target: &Element| {
            let id = target.number("spid").unwrap_or(-1.0) as i64;
            let Some((_, paragraphs)) = known.iter().find(|k| k.0 as i64 == id) else { return false };
            let range = target.at(&["p:txEl", "p:pRg"]);
            range.and_then(|r| r.number("end")).is_none_or(|end| (end as usize) < *paragraphs)
        };
        let root = self.root_mut(slide);
        let Some(timing) = root.child_mut("p:timing") else { return };
        prune_animations(timing, &is_known);
        if timing.find("childTnLst").is_none_or(|list| list.find("par").is_none() && list.find("video").is_none() && list.find("audio").is_none()) {
            root.remove("p:timing");
        }
    }

    // ---- Look ----

    pub fn set_fill(&mut self, slide: usize, id: u32, color: Option<Color>) {
        self.change_properties(slide, id, |properties| {
            properties.remove_any(&FILLS);
            let fill = color.map_or(Element::new("a:noFill"), typing::solid_fill);
            properties.put(fill, &SHAPE_ORDER);
        });
        // The shape could have looked like the background.
        if let Some(shape) = shape_mut(self.root_mut(slide), id) {
            shape.unset("useBgFill");
        }
    }

    pub fn set_line(&mut self, slide: usize, id: u32, change: LineChange) {
        self.change_properties(slide, id, |properties| {
            let line = properties.need("a:ln", &SHAPE_ORDER);
            match change {
                LineChange::Color(color) => {
                    line.remove_any(&FILLS);
                    let fill = color.map_or(Element::new("a:noFill"), typing::solid_fill);
                    line.put(fill, &LINE_ORDER);
                }
                LineChange::Width(width) => line.set("w", emu(width.clamp(0.25, 200.0))),
                LineChange::Dash(kind) => {
                    line.remove("a:custDash");
                    line.put(Element::new("a:prstDash").with("val", kind), &LINE_ORDER);
                }
                LineChange::Start(tip) => line.put(line_end("a:headEnd", tip), &LINE_ORDER),
                LineChange::End(tip) => line.put(line_end("a:tailEnd", tip), &LINE_ORDER),
            }
        });
    }

    /// Sets how round corners are, how long the head of an arrow is, and the like.
    pub fn set_adjust(&mut self, slide: usize, id: u32, values: &[(String, f64)]) {
        self.change_properties(slide, id, |properties| {
            let Some(geometry) = properties.child_mut("a:prstGeom") else { return };
            let mut list = Element::new("a:avLst");
            for (name, value) in values {
                let formula = format!("val {}", value.round() as i64);
                list.push(Element::new("a:gd").with("name", name).with("fmla", formula));
            }
            geometry.children = vec![Node::Element(list)];
        });
    }

    /// Cuts off the edges of a picture: left, top, right and bottom as shares.
    pub fn set_crop(&mut self, slide: usize, id: u32, crop: [f64; 4]) {
        self.change(slide, id, |e| {
            let Some(fill) = e.elements_mut().find(|c| c.local() == "blipFill") else { return };
            let mut rect = Element::new("a:srcRect");
            for (side, share) in ["l", "t", "r", "b"].into_iter().zip(crop) {
                if share.abs() > 1e-5 {
                    rect.set(side, (share * 100_000.0).round() as i64);
                }
            }
            fill.put(rect, &["a:blip", "a:srcRect", "a:tile", "a:stretch"]);
        });
    }

    /// Shows another picture in the same place. It is cut so that it is not stretched.
    pub fn replace_picture(&mut self, slide: usize, id: u32, new: &Import) {
        let Some(frame) = self.scene(slide).place(id) else { return };
        let rel = self.picture_rel(slide, new);
        self.change(slide, id, |e| {
            let Some(blip) = e.elements_mut().find(|c| c.local() == "blipFill") else { return };
            if let Some(blip) = blip.child_mut("a:blip") {
                blip.set("r:embed", &rel);
                blip.unset("r:link");
                // These can hold another version of the old picture.
                blip.remove("a:extLst");
            }
        });
        let shape = frame.w / frame.h.max(0.01);
        let own = new.width as f64 / new.height.max(1) as f64;
        let crop = if own > shape {
            let side = (1.0 - shape / own) / 2.0;
            [side, 0.0, side, 0.0]
        } else {
            let side = (1.0 - own / shape) / 2.0;
            [0.0, side, 0.0, side]
        };
        self.set_crop(slide, id, crop);
    }

    fn picture_rel(&mut self, slide: usize, new: &Import) -> String {
        let media = self.add_media(&new.bytes, new.ending, new.content_type);
        let part = self.part(slide).to_owned();
        self.package.relate(&part, "image", &media)
    }

    /// The text that stands for a picture when it cannot be seen.
    pub fn set_description(&mut self, slide: usize, id: u32, text: &str) {
        self.change(slide, id, |e| {
            let about = e.elements_mut().find(|c| c.local().starts_with("nv"));
            let identity = about.and_then(|a| a.elements_mut().find(|c| c.local() == "cNvPr"));
            if let Some(identity) = identity {
                if text.is_empty() { identity.unset("descr") } else { identity.set("descr", text) }
            }
        });
    }

    pub fn description(&self, slide: usize, id: u32) -> String {
        let mut text = String::new();
        self.root(slide).walk(&mut |e| {
            if is_shape(e) && id_of(e) == Some(id) {
                let own = scene::identity(e).and_then(|i| i.attr("descr"));
                text = own.unwrap_or_default().to_owned();
            }
        });
        text
    }

    // ---- New things ----

    fn add(&mut self, slide: usize, mut shape: Element, frame: Frame) -> u32 {
        if let Some(properties) = shape.elements_mut().find(|e| e.local() == "spPr") {
            write_frame(properties.need("a:xfrm", &SHAPE_ORDER), &frame);
        } else if shape.local() == "graphicFrame" {
            write_frame(shape.need("p:xfrm", &["p:nvGraphicFramePr", "p:xfrm", "a:graphic"]), &frame);
        }
        let Some(tree) = self.tree_mut(slide) else { return 0 };
        let id = free_id(tree);
        set_id(&mut shape, id);
        push_shape(tree, Node::Element(shape));
        id
    }

    pub fn add_text(&mut self, slide: usize, frame: Frame, size: f64) -> u32 {
        let shape = build(&format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="0" name="Text"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" rtlCol="0"><a:spAutoFit/></a:bodyPr><a:lstStyle/><a:p><a:endParaRPr sz="{}"/></a:p></p:txBody></p:sp>"#,
            (size * 100.0) as i64
        ));
        let id = self.add(slide, shape, frame);
        self.fit_text(slide, id);
        id
    }

    /// Adds a shape by the name that PowerPoint has for it.
    pub fn add_shape(&mut self, slide: usize, preset: &str, frame: Frame) -> u32 {
        let shape = build(&format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="0" name="Shape"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:prstGeom prst="{preset}"><a:avLst/></a:prstGeom></p:spPr><p:style><a:lnRef idx="0"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></p:style><p:txBody><a:bodyPr rtlCol="0" anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/></a:p></p:txBody></p:sp>"#
        ));
        self.add(slide, shape, frame)
    }

    pub fn add_line(&mut self, slide: usize, frame: Frame, end: Tip) -> u32 {
        let mut shape = build(
            r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="0" name="Line"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln w="28575"/></p:spPr><p:style><a:lnRef idx="1"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="tx1"/></a:fontRef></p:style></p:cxnSp>"#,
        );
        if end != Tip::None && let Some(line) = shape.at_mut(&["p:spPr", "a:ln"]) {
            line.put(line_end("a:tailEnd", end), &LINE_ORDER);
        }
        self.add(slide, shape, frame)
    }

    pub fn add_picture(&mut self, slide: usize, new: &Import, frame: Frame) -> u32 {
        let rel = self.picture_rel(slide, new);
        let shape = build(&format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="0" name="Picture"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#
        ));
        self.add(slide, shape, frame)
    }

    pub fn add_table(&mut self, slide: usize, columns: usize, rows: usize, frame: Frame) -> u32 {
        let mut table = build(&format!(
            r#"<a:tbl><a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{}</a:tableStyleId></a:tblPr><a:tblGrid/></a:tbl>"#,
            crate::table::USUAL_STYLE
        ));
        let width = emu(frame.w / columns.max(1) as f64);
        if let Some(grid) = table.child_mut("a:tblGrid") {
            for _ in 0..columns {
                grid.push(Element::new("a:gridCol").with("w", width));
            }
        }
        for _ in 0..rows {
            let mut row = Element::new("a:tr").with("h", emu(frame.h / rows.max(1) as f64));
            (0..columns).for_each(|_| row.push(empty_cell()));
            table.push(row);
        }
        let data = Element::new("a:graphicData")
            .with("uri", "http://schemas.openxmlformats.org/drawingml/2006/table")
            .add(table);
        let shape = build(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="0" name="Table"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr></p:graphicFrame>"#,
        )
        .add(Element::new("a:graphic").add(data));
        self.add(slide, shape, frame)
    }

    // ---- Copies and groups ----

    pub fn copy(&self, slide: usize, ids: &[u32]) -> Clip {
        let scene = self.scene(slide);
        let mut root = self.root(slide).clone();
        let mut shapes = Vec::new();
        if let Some(tree) = root.at_mut(&["p:cSld", "p:spTree"]) {
            // In the order in which they lie on the slide.
            let mut order: Vec<u32> = Vec::new();
            tree.walk(&mut |e| order.extend(id_of(e).filter(|id| is_shape(e) && ids.contains(id))));
            order.dedup();
            for id in order {
                let Some((parent, index)) = parent_of(tree, id) else { continue };
                let Node::Element(mut e) = parent.children[index].clone() else { continue };
                // Write down the place, as the copy may end up without its placeholder or group.
                if let Some(frame) = scene.place(id) {
                    e.walk_mut(&mut |e| {
                        if !is_shape(e) || id_of(e) != Some(id) {
                            return;
                        }
                        let own = e.elements_mut().find(|p| matches!(p.local(), "spPr" | "grpSpPr"));
                        if let Some(own) = own {
                            write_frame(own.need("a:xfrm", &SHAPE_ORDER), &frame);
                        }
                    });
                }
                shapes.push(e);
            }
        }
        Clip {
            package: self.package.clone(),
            part: self.part(slide).to_owned(),
            shapes,
            slide: self.id(slide),
        }
    }

    /// Puts copies on a slide, moved by some points, and returns their ids.
    pub fn paste(&mut self, slide: usize, clip: &Clip, moved: f64) -> Vec<u32> {
        let part = self.part(slide).to_owned();
        let rels = clip.package.rels(&clip.part);
        let mut new_ids = Vec::new();
        for shape in &clip.shapes {
            let mut shape = shape.clone();
            for rel in rels.iter().filter(|rel| rel.kind == "slide") {
                if !self.package.has_slide_of(&clip.package, &rel.target) {
                    drop_links(&mut shape, &rel.id);
                }
            }
            // Take along what the shape refers to, such as pictures and charts.
            shape.walk_mut(&mut |e| {
                for (name, value) in &mut e.attrs {
                    if !name.starts_with("r:") {
                        continue;
                    }
                    let Some(rel) = rels.iter().find(|rel| rel.id == *value) else { continue };
                    *value = if rel.is_outside {
                        self.package.relate_outside(&part, &rel.address, &rel.target)
                    } else if rel.kind == "slide" {
                        self.package.relate(&part, &rel.address, &rel.target)
                    } else {
                        let Some(copy) = self.package.adopt(&clip.package, &rel.target) else { continue };
                        self.package.relate(&part, &rel.address, &copy)
                    };
                }
            });
            let Some(tree) = self.tree_mut(slide) else { continue };
            let mut next = free_id(tree);
            let mut renamed: Vec<(u32, u32)> = Vec::new();
            let mut first = None;
            shape.walk_mut(&mut |e| {
                let Some(old) = id_of(e).filter(|_| is_shape(e)) else { return };
                let known = renamed.iter().find(|r| r.0 == old).map(|r| r.1);
                let new = known.unwrap_or(next);
                if known.is_none() {
                    renamed.push((old, new));
                    next += 1;
                }
                set_id(e, new);
                if *first.get_or_insert(new) == new && moved != 0.0 {
                    let xfrm = e.elements_mut().find_map(|p| match p.local() {
                        "xfrm" => Some(p),
                        "spPr" | "grpSpPr" => p.child_mut("a:xfrm"),
                        _ => None,
                    });
                    if let Some(off) = xfrm.and_then(|x| x.child_mut("a:off")) {
                        for side in ["x", "y"] {
                            let place = off.number(side).unwrap_or(0.0) + moved * EMU;
                            off.set(side, place.round() as i64);
                        }
                    }
                }
            });
            // Connectors inside a copied group hold on to the copies.
            shape.walk_mut(&mut |e| {
                if matches!(e.local(), "stCxn" | "endCxn") {
                    let id = e.number("id").unwrap_or(0.0) as u32;
                    if let Some((_, new)) = renamed.iter().find(|r| r.0 == id) {
                        e.set("id", new);
                    }
                }
            });
            push_shape(tree, Node::Element(shape));
            new_ids.extend(first);
        }
        new_ids
    }

    /// Joins shapes that are not in a group yet, and returns the id of the group.
    pub fn group(&mut self, slide: usize, ids: &[u32]) -> Option<u32> {
        let scene = self.scene(slide);
        let mut area = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for &id in ids {
            // Only shapes that lie directly on the slide.
            let [shape] = scene.path(id)[..] else { return None };
            let [left, top, right, bottom] = shape.frame.bounds();
            area = [area[0].min(left), area[1].min(top), area[2].max(right), area[3].max(bottom)];
        }
        if ids.len() < 2 {
            return None;
        }
        let tree = self.tree_mut(slide)?;
        let id = free_id(tree);
        let highest = tree.children.iter().rposition(|node| ids.iter().any(|&id| holds(node, id)))?;
        let (inside, mut rest): (Vec<Node>, Vec<Node>) = std::mem::take(&mut tree.children)
            .into_iter()
            .partition(|node| ids.iter().any(|&id| holds(node, id)));
        let mut group = build(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="0" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm/></p:grpSpPr></p:grpSp>"#,
        );
        set_id(&mut group, id);
        let [x, y, right, bottom] = area;
        let frame = Frame { x, y, w: right - x, h: bottom - y, ..Frame::default() };
        if let Some(xfrm) = group.at_mut(&["p:grpSpPr", "a:xfrm"]) {
            write_frame(xfrm, &frame);
            xfrm.push(Element::new("a:chOff").with("x", emu(x)).with("y", emu(y)));
            xfrm.push(Element::new("a:chExt").with("cx", emu(frame.w)).with("cy", emu(frame.h)));
        }
        let index = highest + 1 - inside.len();
        group.children.extend(inside);
        rest.insert(index, Node::Element(group));
        tree.children = rest;
        Some(id)
    }

    /// Takes a group apart, and returns the shapes that were in it.
    pub fn ungroup(&mut self, slide: usize, id: u32) -> Vec<u32> {
        let scene = self.scene(slide);
        let Some(group) = scene.shape(id) else { return Vec::new() };
        let places: Vec<(u32, Frame)> =
            group.children().iter().map(|shape| (shape.id, group.frame.outside(&shape.frame))).collect();
        let unit = group.unit;
        let Some((parent, index)) = self.tree_mut(slide).and_then(|t| parent_of(t, id)) else {
            return Vec::new();
        };
        let Node::Element(group) = parent.children.remove(index) else { return Vec::new() };
        let is_inside = |n: &Node| {
            matches!(n, Node::Element(e) if is_shape(e) || e.local() == "AlternateContent")
        };
        let inside: Vec<Node> = group.children.into_iter().filter(is_inside).collect();
        parent.children.splice(index..index, inside);
        for (id, place) in &places {
            let frame = unit.write(*place);
            self.change(slide, *id, |e| {
                let xfrm = match e.local() {
                    "graphicFrame" => e.child_mut("p:xfrm"),
                    _ => e
                        .elements_mut()
                        .find(|p| matches!(p.local(), "spPr" | "grpSpPr"))
                        .map(|p| p.need("a:xfrm", &SHAPE_ORDER)),
                };
                if let Some(xfrm) = xfrm {
                    write_frame(xfrm, &frame);
                }
            });
        }
        self.forget_animations(slide);
        places.into_iter().map(|p| p.0).collect()
    }

    // ---- Text ----

    /// Changes the text of a shape or cell, and then fits it into its place again.
    pub fn change_text<T>(
        &mut self,
        slide: usize,
        target: Target,
        change: impl FnOnce(&mut Element) -> T,
    ) -> Option<T> {
        let tree = self.tree_mut(slide)?;
        let (parent, index) = parent_of(tree, target.shape)?;
        let Node::Element(shape) = &mut parent.children[index] else { return None };
        let body = match target.cell {
            None => {
                if shape.elements().all(|e| e.local() != "txBody") {
                    let body = build(
                        r#"<p:txBody><a:bodyPr rtlCol="0" anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/></a:p></p:txBody>"#,
                    );
                    shape.put(body, &["p:nvSpPr", "p:spPr", "p:style", "p:txBody"]);
                }
                shape.elements_mut().find(|e| e.local() == "txBody")?
            }
            Some((row, column)) => {
                let table = shape.at_mut(&["a:graphic", "a:graphicData", "a:tbl"])?;
                let row = table.elements_mut().filter(|e| e.name == "a:tr").nth(row)?;
                let cell = row.elements_mut().filter(|e| e.name == "a:tc").nth(column)?;
                if cell.child("a:txBody").is_none() {
                    let body = build("<a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody>");
                    cell.put(body, &["a:txBody", "a:tcPr"]);
                }
                cell.child_mut("a:txBody")?
            }
        };
        let paragraphs = body.all("a:p").count();
        typing::prepare(body, slide + 1);
        let result = change(body);
        let is_shorter = body.all("a:p").count() < paragraphs;
        self.fit_text(slide, target.shape);
        if is_shorter {
            self.forget_animations(slide);
        }
        Some(result)
    }

    /// The text body of a shape or cell.
    pub fn text_body(&self, slide: usize, target: Target) -> Option<&Element> {
        fn search(tree: &Element, id: u32) -> Option<&Element> {
            tree.elements().find_map(|e| match e.local() {
                _ if is_shape(e) && id_of(e) == Some(id) => Some(e),
                "grpSp" => search(e, id),
                _ => None,
            })
        }
        let shape = search(self.root(slide).at(&["p:cSld", "p:spTree"])?, target.shape)?;
        match target.cell {
            None => shape.elements().find(|e| e.local() == "txBody"),
            Some((row, column)) => {
                let table = shape.at(&["a:graphic", "a:graphicData", "a:tbl"])?;
                table.all("a:tr").nth(row)?.all("a:tc").nth(column)?.child("a:txBody")
            }
        }
    }

    pub fn set_anchor(&mut self, slide: usize, target: Target, anchor: Anchor) {
        let value = match anchor {
            Anchor::Top => "t",
            Anchor::Middle => "ctr",
            Anchor::Bottom => "b",
        };
        if let Some((row, column)) = target.cell {
            self.change_cell(slide, target.shape, row, column, |properties| properties.set("anchor", value));
            return;
        }
        self.change_text(slide, target, |body| {
            body.need("a:bodyPr", &["a:bodyPr", "a:lstStyle", "a:p"]).set("anchor", value);
        });
    }

    /// Lets the letters shrink in all shapes that do this for much text.
    pub fn shrink_texts(&mut self, slide: usize) {
        let scene = self.scene(slide);
        let shrinks = |shape: &&Shape| {
            shape.words.as_ref().is_some_and(|w| !w.is_empty() && matches!(w.fit, Fit::Shrink { .. }))
        };
        let ids: Vec<u32> = scene.shapes.iter().filter(shrinks).map(|shape| shape.id).collect();
        for id in ids {
            self.fit_text(slide, id);
        }
    }

    /// Lets a shape grow, or its letters shrink, if that is how it deals with much text.
    pub fn fit_text(&mut self, slide: usize, id: u32) {
        let scene = self.scene(slide);
        let (Some(shape), Some(place)) = (scene.shape(id), scene.place(id)) else { return };
        if let Body::Table(table) = &shape.body {
            // The rows have grown already, and the frame follows.
            let height = render::TableGrid::new(table, shape.frame.w).height();
            if (height - shape.frame.h).abs() > 0.1 {
                let frame = Frame { h: height, ..place };
                let rows: Vec<f64> = table.rows.iter().map(|r| r.height).collect();
                self.set_frame(slide, id, frame);
                self.set_row_heights(slide, id, &rows);
            }
            return;
        }
        let Some(words) = &shape.words else { return };
        match words.fit {
            Fit::None => {}
            Fit::Grow => {
                let frame = grown(shape, words, place);
                if (frame.h - place.h).abs() > 0.1 || (frame.w - place.w).abs() > 0.1 {
                    self.set_frame(slide, id, frame);
                }
            }
            Fit::Shrink { size, spacing } => {
                let (new_size, new_spacing) = shrunk(shape, words);
                if (new_size, new_spacing) == (size, spacing) {
                    return;
                }
                self.change_body(slide, id, |body| {
                    let mut fit = Element::new("a:normAutofit");
                    if new_size < 1.0 {
                        fit.set("fontScale", (new_size * 100_000.0).round() as i64);
                    }
                    if new_spacing < 1.0 {
                        fit.set("lnSpcReduction", ((1.0 - new_spacing) * 100_000.0).round() as i64);
                    }
                    body.remove_any(&["a:noAutofit", "a:spAutoFit"]);
                    body.put(fit, &FIT_ORDER);
                });
            }
        }
    }

    // ---- Tables ----

    fn change_table(&mut self, slide: usize, id: u32, change: impl FnOnce(&mut Element)) {
        let tree = self.tree_mut(slide);
        let Some((parent, index)) = tree.and_then(|tree| parent_of(tree, id)) else { return };
        if let Node::Element(e) = &mut parent.children[index]
            && let Some(table) = e.at_mut(&["a:graphic", "a:graphicData", "a:tbl"])
        {
            change(table);
        }
    }

    fn change_cell(&mut self, slide: usize, id: u32, row: usize, column: usize, change: impl FnOnce(&mut Element)) {
        self.change_table(slide, id, |table| {
            let row = table.elements_mut().filter(|e| e.name == "a:tr").nth(row);
            let cell = row.and_then(|r| r.elements_mut().filter(|e| e.name == "a:tc").nth(column));
            if let Some(cell) = cell {
                change(cell.need("a:tcPr", &["a:txBody", "a:tcPr", "a:extLst"]));
            }
        });
    }

    pub fn set_cell_fill(&mut self, slide: usize, id: u32, cell: (usize, usize), color: Option<Color>) {
        self.change_cell(slide, id, cell.0, cell.1, |properties| {
            properties.remove_any(&FILLS);
            let fill = color.map_or(Element::new("a:noFill"), typing::solid_fill);
            properties.put(fill, &CELL_ORDER);
        });
    }

    fn set_row_heights(&mut self, slide: usize, id: u32, heights: &[f64]) {
        self.change_table(slide, id, |table| {
            let rows = table.elements_mut().filter(|e| e.name == "a:tr");
            rows.zip(heights).for_each(|(row, height)| row.set("h", emu(*height)));
        });
    }

    /// Makes one column wider or narrower. The others keep their width.
    pub fn set_column_width(&mut self, slide: usize, id: u32, column: usize, width: f64) {
        self.change_table(slide, id, |table| {
            let grid = table.child_mut("a:tblGrid");
            let column = grid.and_then(|g| g.elements_mut().filter(|e| e.name == "a:gridCol").nth(column));
            if let Some(column) = column {
                column.set("w", emu(width.max(8.0)));
            }
        });
        self.follow_table(slide, id);
    }

    /// Sets the frame to the size that the columns and rows add up to.
    fn follow_table(&mut self, slide: usize, id: u32) {
        let scene = self.scene(slide);
        let Some(Body::Table(table)) = scene.shape(id).map(|s| &s.body) else { return };
        let (w, h) = (table.columns.iter().sum(), render::TableGrid::new(table, 0.0).height());
        self.change(slide, id, |e| {
            if let Some(ext) = e.at_mut(&["p:xfrm", "a:ext"]) {
                ext.set("cx", emu(w));
                ext.set("cy", emu(h));
            }
        });
    }

    /// Adds an empty row before the one with this index.
    pub fn insert_row(&mut self, slide: usize, id: u32, at: usize) {
        self.change_table(slide, id, |table| {
            let mut rows: Vec<&mut Element> = table.elements_mut().filter(|e| e.name == "a:tr").collect();
            let Some(model) = rows.get(at.min(rows.len().max(1) - 1)) else { return };
            let mut new = Element::new("a:tr").with("h", model.attr("h").unwrap_or("370840"));
            let next = rows.get(at).map(|row| (**row).clone());
            let models: Vec<Element> = model.all("a:tc").cloned().collect();
            for (column, model) in models.iter().enumerate() {
                let mut cell = cell_like(model);
                for name in ["gridSpan", "hMerge"] {
                    if let Some(value) = model.attr(name) {
                        cell.set(name, value);
                    }
                }
                // In the middle of a high cell, the new one becomes part of that.
                let below = next.as_ref().and_then(|row| row.all("a:tc").nth(column));
                if below.is_some_and(|cell| cell.flag("vMerge") == Some(true)) {
                    cell.set("vMerge", 1);
                    let top = rows[..at].iter_mut().rev().find_map(|row| {
                        let cell = row.elements_mut().filter(|e| e.name == "a:tc").nth(column)?;
                        cell.attr("rowSpan").is_some().then_some(cell)
                    });
                    if let Some(top) = top {
                        top.set("rowSpan", top.number("rowSpan").unwrap_or(1.0) as usize + 1);
                    }
                }
                new.push(cell);
            }
            insert_nth(table, "a:tr", at, new);
        });
        self.follow_table(slide, id);
    }

    pub fn insert_column(&mut self, slide: usize, id: u32, at: usize) {
        self.change_table(slide, id, |table| {
            if let Some(grid) = table.child_mut("a:tblGrid") {
                let count = grid.all("a:gridCol").count();
                let model = grid.all("a:gridCol").nth(at.min(count.max(1) - 1));
                let width = model.and_then(|c| c.attr("w")).unwrap_or("914400").to_owned();
                insert_nth(grid, "a:gridCol", at, Element::new("a:gridCol").with("w", width));
            }
            for row in table.elements_mut().filter(|e| e.name == "a:tr") {
                let count = row.all("a:tc").count();
                let Some(model) = row.all("a:tc").nth(at.min(count.max(1) - 1)) else { continue };
                let mut cell = cell_like(model);
                for name in ["rowSpan", "vMerge"] {
                    if let Some(value) = model.attr(name) {
                        cell.set(name, value);
                    }
                }
                let next = row.all("a:tc").nth(at);
                if next.is_some_and(|cell| cell.flag("hMerge") == Some(true)) {
                    cell.set("hMerge", 1);
                    let mut before: Vec<_> = row.elements_mut().filter(|e| e.name == "a:tc").take(at).collect();
                    let left = before.iter_mut().rev().find(|c| c.attr("gridSpan").is_some());
                    if let Some(left) = left {
                        left.set("gridSpan", left.number("gridSpan").unwrap_or(1.0) as usize + 1);
                    }
                }
                insert_nth(row, "a:tc", at, cell);
            }
        });
        self.follow_table(slide, id);
    }

    /// Removes a row. The last one stays.
    pub fn remove_row(&mut self, slide: usize, id: u32, at: usize) {
        self.change_table(slide, id, |table| {
            let mut rows: Vec<&mut Element> = table.elements_mut().filter(|e| e.name == "a:tr").collect();
            if rows.len() < 2 || at >= rows.len() {
                return;
            }
            let gone: Vec<Element> = rows[at].all("a:tc").cloned().collect();
            for (column, cell) in gone.iter().enumerate() {
                let span = cell.number("rowSpan").unwrap_or(1.0) as usize;
                if span > 1 {
                    // The next cell below takes over.
                    let next = rows.get_mut(at + 1);
                    let next = next.and_then(|r| r.elements_mut().filter(|e| e.name == "a:tc").nth(column));
                    if let Some(next) = next {
                        next.unset("vMerge");
                        next.children = cell.children.clone();
                        if span > 2 { next.set("rowSpan", span - 1) } else { next.unset("rowSpan") }
                    }
                } else if cell.flag("vMerge") == Some(true) {
                    shorten(&mut rows[..at], column, "rowSpan");
                }
            }
            remove_nth(table, "a:tr", at);
        });
        self.follow_table(slide, id);
    }

    pub fn remove_column(&mut self, slide: usize, id: u32, at: usize) {
        self.change_table(slide, id, |table| {
            let count = table.child("a:tblGrid").map_or(0, |g| g.all("a:gridCol").count());
            if count < 2 || at >= count {
                return;
            }
            if let Some(grid) = table.child_mut("a:tblGrid") {
                remove_nth(grid, "a:gridCol", at);
            }
            for row in table.elements_mut().filter(|e| e.name == "a:tr") {
                let Some(gone) = row.all("a:tc").nth(at).cloned() else { continue };
                let span = gone.number("gridSpan").unwrap_or(1.0) as usize;
                let mut cells: Vec<_> = row.elements_mut().filter(|e| e.name == "a:tc").collect();
                if span > 1 {
                    if let Some(next) = cells.get_mut(at + 1) {
                        next.unset("hMerge");
                        next.children = gone.children.clone();
                        if span > 2 { next.set("gridSpan", span - 1) } else { next.unset("gridSpan") }
                    }
                } else if gone.flag("hMerge") == Some(true) {
                    let left = cells[..at].iter_mut().rev().find(|c| c.attr("gridSpan").is_some());
                    if let Some(left) = left {
                        let span = left.number("gridSpan").unwrap_or(2.0) as usize - 1;
                        if span > 1 { left.set("gridSpan", span) } else { left.unset("gridSpan") }
                    }
                }
                remove_nth(row, "a:tc", at);
            }
        });
        self.follow_table(slide, id);
    }
}

/// The cell above that covers this column gets one row shorter.
fn shorten(rows: &mut [&mut Element], column: usize, name: &str) {
    for row in rows.iter_mut().rev() {
        let cell = row.elements_mut().filter(|e| e.name == "a:tc").nth(column);
        if let Some(cell) = cell.filter(|c| c.attr(name).is_some()) {
            let span = (cell.number(name).unwrap_or(2.0) as usize).max(2) - 1;
            if span > 1 { cell.set(name, span) } else { cell.unset(name) }
            return;
        }
    }
}

/// Puts a shape on top of the others, but before notes of other programs, which come last.
fn push_shape(tree: &mut Element, shape: Node) {
    let end = tree.children.iter().position(|n| matches!(n, Node::Element(e) if e.local() == "extLst"));
    let index = end.unwrap_or(tree.children.len());
    tree.children.insert(index, shape);
}

fn insert_nth(parent: &mut Element, name: &str, at: usize, new: Element) {
    let is_it = |node: &Node| matches!(node, Node::Element(e) if e.name == name);
    let places: Vec<usize> =
        (0..parent.children.len()).filter(|&i| is_it(&parent.children[i])).collect();
    let end = places.last().map_or(parent.children.len(), |last| last + 1);
    parent.children.insert(places.get(at).copied().unwrap_or(end), Node::Element(new));
}

fn remove_nth(parent: &mut Element, name: &str, at: usize) {
    let is_it = |node: &Node| matches!(node, Node::Element(e) if e.name == name);
    let place = (0..parent.children.len()).filter(|&i| is_it(&parent.children[i])).nth(at);
    if let Some(place) = place {
        parent.children.remove(place);
    }
}

fn empty_cell() -> Element {
    build("<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc>")
}

/// An empty cell with the look of another one.
fn cell_like(model: &Element) -> Element {
    let mut cell = empty_cell();
    if let Some(properties) = model.child("a:tcPr") {
        cell.put(properties.clone(), &["a:txBody", "a:tcPr"]);
    }
    let first = model.at(&["a:txBody", "a:p"]);
    let style = first.and_then(|p| {
        let run = p.elements().find_map(|r| r.child("a:rPr"));
        run.or_else(|| p.child("a:endParaRPr"))
    });
    if let Some(p) = cell.at_mut(&["a:txBody", "a:p"]) {
        p.children.extend(first.and_then(|f| f.child("a:pPr")).cloned().map(Node::Element));
        let end = style.map(|s| Element { name: "a:endParaRPr".to_owned(), ..s.clone() });
        p.children.extend(end.map(Node::Element));
    }
    cell
}

fn stretch_table(table: &mut Element, across: f64, down: f64) {
    let stretch = |e: &mut Element, name: &str, by: f64| {
        if let Some(length) = e.number(name).filter(|_| (by - 1.0).abs() > 1e-6 && by > 0.0) {
            e.set(name, (length * by).round() as i64);
        }
    };
    if let Some(grid) = table.child_mut("a:tblGrid") {
        grid.elements_mut().for_each(|column| stretch(column, "w", across));
    }
    table.elements_mut().filter(|e| e.name == "a:tr").for_each(|row| stretch(row, "h", down));
}

fn remove_empty_groups(tree: &mut Element) {
    for e in tree.elements_mut().filter(|e| e.local() == "grpSp") {
        remove_empty_groups(e);
    }
    let is_empty = |e: &Element| {
        e.local() == "grpSp" && !e.elements().any(|c| is_shape(c) || c.local() == "AlternateContent")
    };
    tree.children.retain(|node| !matches!(node, Node::Element(e) if is_empty(e)));
}

pub fn line_end(name: &str, tip: Tip) -> Element {
    let kind = match tip {
        Tip::None => "none",
        Tip::Triangle => "triangle",
        Tip::Stealth => "stealth",
        Tip::Diamond => "diamond",
        Tip::Oval => "oval",
        Tip::Arrow => "arrow",
    };
    Element::new(name).with("type", kind)
}

/// Removes whatever acts on something unknown, and the steps that are empty after that.
fn prune_animations(e: &mut Element, is_known: &dyn Fn(&Element) -> bool) {
    let has_lost = |child: &Element| {
        let target = match child.local() {
            // Lists by paragraph.
            "bldP" | "bldGraphic" | "bldDgm" | "bldOleChart" => Some(child),
            "video" | "audio" => child.find("spTgt"),
            // Sequences that start with a click on a shape.
            "seq" => child.elements().find(|c| c.local() == "cTn").and_then(|c| c.find("stCondLst")?.find("spTgt")),
            "par" => None,
            _ => child.find("cBhvr").and_then(|b| b.find("spTgt")),
        };
        target.is_some_and(|target| !is_known(target))
    };
    e.children.retain(|node| !matches!(node, Node::Element(child) if has_lost(child)));
    for child in e.elements_mut() {
        prune_animations(child, is_known);
    }
    let is_empty = |child: &Element| {
        let is_step = matches!(child.local(), "par" | "seq");
        let time = child.elements().find(|c| c.local() == "cTn");
        let list = time.and_then(|t| t.elements().find(|c| c.local() == "childTnLst"));
        is_step && list.is_none_or(|list| list.elements().next().is_none())
            || child.local() == "bldLst" && child.elements().next().is_none()
    };
    e.children.retain(|node| !matches!(node, Node::Element(child) if is_empty(child)));
}

/// The frame of a shape that is exactly as large as its text needs.
fn grown(shape: &Shape, words: &Words, place: Frame) -> Frame {
    let [left, top, right, bottom] = shape.text_area;
    let layout = render::lay_out(words, shape.text_area);
    let [inset_left, inset_top, inset_right, inset_bottom] = words.insets_along();
    let own = layout.height + inset_top + inset_bottom;
    let wide = layout.width.ceil() + 1.0 + inset_left + inset_right;
    let is_across = words.direction == crate::words::Direction::Across;
    let (w, h) = if is_across { (wide, own) } else { (own, wide) };
    let mut frame = place;
    // Text that does not wrap decides about both sides.
    let (sets_w, sets_h) = (!words.wraps || !is_across, !words.wraps || is_across);
    if sets_w {
        let new = w + shape.frame.w - (right - left);
        let align = words.paragraphs.first().map(|p| p.align);
        frame.x += match align {
            Some(crate::words::Align::Center) => (place.w - new) / 2.0,
            Some(crate::words::Align::Right) => place.w - new,
            _ => 0.0,
        };
        frame.w = new;
    }
    if sets_h {
        let new = h + shape.frame.h - (bottom - top);
        frame.y += match words.anchor {
            Anchor::Top => 0.0,
            Anchor::Middle => (place.h - new) / 2.0,
            Anchor::Bottom => place.h - new,
        };
        frame.h = new;
    }
    frame
}

/// The largest letters that fit: the share of their size, and of the space between lines.
fn shrunk(shape: &Shape, words: &Words) -> (f64, f64) {
    // PowerPoint takes the same steps.
    const STEPS: [(f64, f64); 12] = [
        (1.0, 1.0), (1.0, 0.9), (0.925, 0.9), (0.85, 0.8), (0.775, 0.8), (0.7, 0.8), (0.625, 0.8),
        (0.55, 0.8), (0.475, 0.8), (0.4, 0.8), (0.325, 0.8), (0.25, 0.8),
    ];
    let [left, top, right, bottom] = shape.text_area;
    let (width, height) = (right - left, bottom - top);
    let is_across = words.direction == crate::words::Direction::Across;
    let [_, above, _, below] = words.insets_along();
    let room = if is_across { height } else { width } - above - below;
    let fits = |&(size, spacing): &(f64, f64)| {
        let words = Words { fit: Fit::Shrink { size, spacing }, ..words.clone() };
        TextLayout::new(&words, width, height).height <= room + 0.5
    };
    STEPS.into_iter().find(fits).unwrap_or(STEPS[STEPS.len() - 1])
}

/// The end of the text, for a cursor that comes from nowhere.
pub fn end_of(words: &Words) -> Spot {
    let last = words.paragraphs.len().max(1) - 1;
    Spot::new(last, words.paragraphs.last().map_or(0, |p| p.text().len()))
}
