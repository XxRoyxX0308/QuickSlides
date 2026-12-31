//! Fills, lines and shadows, with what they take over from the theme.

use crate::colors::{Color, Palette, share};
use crate::images;
use crate::package::{Package, Rel};
use crate::shapes::{ANGLE, EMU};
use crate::xml::Element;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Fill {
    #[default]
    None,
    Solid(Color),
    Gradient(Gradient),
    Picture(Box<Picture>),
    Pattern { name: String, front: Color, back: Color },
    /// What the background of the slide has at this place.
    Background,
}

impl Fill {
    /// One color that comes close, for things that can only have one.
    pub fn color(&self) -> Option<Color> {
        match self {
            Fill::Solid(color) => Some(*color),
            Fill::Gradient(gradient) => {
                let (first, last) = (gradient.stops.first()?, gradient.stops.last()?);
                Some(first.1.mix(last.1, 0.5))
            }
            Fill::Pattern { front, back, .. } => Some(front.mix(*back, 0.5)),
            Fill::None | Fill::Picture(_) | Fill::Background => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// Places from 0 to 1, in order.
    pub stops: Vec<(f32, Color)>,
    pub form: GradientForm,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientForm {
    /// The direction in degrees. If it is scaled, it follows the form of the shape.
    Line { angle: f64, is_scaled: bool },
    /// Begins in the middle of this part of the shape: left, top, right, bottom from 0 to 1.
    Round([f64; 4]),
    /// The same, but it stays a circle in shapes that are not as high as they are wide.
    Circle([f64; 4]),
}

/// A picture, and how it lies in its shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// The name of the part with the picture.
    pub part: String,
    /// What is cut off at the left, top, right and bottom, as shares.
    pub crop: [f64; 4],
    /// The distances to the edges of the shape, as shares.
    pub inset: [f64; 4],
    pub tile: Option<Tile>,
    pub effects: Effects,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    /// In points.
    pub offset: (f64, f64),
    pub scale: (f64, f64),
    /// Where the first one stands: at the left and top for 0, and at the right and bottom for 1.
    pub place: (f32, f32),
}

/// Changes to the colors of a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    pub opacity: f32,
    pub is_gray: bool,
    /// From -1 to 1.
    pub brightness: f32,
    pub contrast: f32,
    /// Black and white become these.
    pub duotone: Option<(Color, Color)>,
    /// This color becomes another one, mostly an invisible one.
    pub replace: Option<(Color, Color)>,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects {
            opacity: 1.0,
            is_gray: false,
            brightness: 0.0,
            contrast: 0.0,
            duotone: None,
            replace: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// In points.
    pub width: f64,
    pub fill: Fill,
    /// Lengths of dashes and gaps, as multiples of the width.
    pub dash: Vec<f32>,
    pub cap: Cap,
    pub join: Join,
    pub start: LineEnd,
    pub end: LineEnd,
    /// All of it lies within the shape, and not half of it. This counts for round ends, too.
    pub is_inside: bool,
}

impl Line {
    /// Makes the tips larger, as PowerPoint also draws an outline around those of lines that say that
    /// their corners are sharp.
    pub fn outline_tips(&mut self) {
        for end in [&mut self.start, &mut self.end] {
            if end.tip == Tip::Triangle {
                (end.width, end.length) = (end.width * 4.75 / 3.0, end.length * 6.5 / 3.0);
            }
        }
    }

    pub fn solid(width: f64, color: Color) -> Line {
        Line {
            width,
            fill: Fill::Solid(color),
            dash: Vec::new(),
            cap: Cap::Flat,
            join: Join::Round,
            start: LineEnd::default(),
            end: LineEnd::default(),
            is_inside: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cap {
    Flat,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    Round,
    Bevel,
    Miter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tip {
    #[default]
    None,
    Triangle,
    Stealth,
    Diamond,
    Oval,
    Arrow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineEnd {
    pub tip: Tip,
    /// As multiples of the width of the line.
    pub width: f64,
    pub length: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    /// In points.
    pub blur: f64,
    pub offset: (f64, f64),
}

/// In how many steps two colors blend.
const BLEND: usize = 12;

/// Everything that decides what the names in one part mean: its colors, its references, and
/// the theme.
#[derive(Clone)]
pub struct Look<'a> {
    pub package: &'a Package,
    pub theme: Option<&'a Element>,
    pub palette: Palette,
    pub rels: Arc<Vec<Rel>>,
    /// Whether two colors blend into each other as in PowerPoint.
    pub blends: bool,
}

impl<'a> Look<'a> {
    pub fn with_placeholder(&self, color: Option<Color>) -> Look<'a> {
        Look { palette: self.palette.with_placeholder(color), ..self.clone() }
    }

    pub fn rel(&self, id: &str) -> Option<&Rel> {
        self.rels.iter().find(|rel| rel.id == id)
    }

    /// An entry from a list of styles in the theme, counted from 1.
    fn style(&self, list: &str, index: usize) -> Option<&'a Element> {
        let format = self.theme?.at(&["a:themeElements", "a:fmtScheme"])?;
        format.child(list)?.elements().nth(index.checked_sub(1)?)
    }

    /// The fill that a reference such as `a:fillRef` or `p:bgRef` stands for.
    pub fn fill_of_ref(&self, reference: &Element) -> Fill {
        let index = reference.number("idx").unwrap_or(0.0) as usize;
        let look = self.with_placeholder(self.palette.color_in(reference));
        let style = match index {
            0 | 1000 => None,
            1001.. => self.style("a:bgFillStyleLst", index - 1000),
            _ => self.style("a:fillStyleLst", index),
        };
        style.and_then(|e| look.fill(e)).unwrap_or_default()
    }

    /// The color and the width of the lines around letters.
    pub fn outline_of(&self, letters: &Element) -> Option<(Color, f64)> {
        let line = letters.child("a:ln")?;
        Some((self.fill_in(line)?.color()?, line.number("w").unwrap_or(9_525.0) / EMU))
    }

    /// The fill among the children of an element such as `p:spPr`, if it says anything.
    pub fn fill_in(&self, parent: &Element) -> Option<Fill> {
        parent.elements().find_map(|e| self.fill(e))
    }

    /// Reads a fill such as `a:solidFill`.
    pub fn fill(&self, e: &Element) -> Option<Fill> {
        match e.local() {
            "noFill" => Some(Fill::None),
            "solidFill" => Some(self.palette.color_in(e).map_or(Fill::None, Fill::Solid)),
            "gradFill" => Some(self.gradient(e).unwrap_or_default()),
            "blipFill" => Some(match self.picture(e) {
                Some(picture) => Fill::Picture(Box::new(picture)),
                None => Fill::None,
            }),
            "pattFill" => {
                let color = |name| e.child(name).and_then(|c| self.palette.color_in(c));
                Some(Fill::Pattern {
                    name: e.attr("prst").unwrap_or_default().to_owned(),
                    front: color("a:fgClr").unwrap_or(Color::BLACK),
                    back: color("a:bgClr").unwrap_or(Color::WHITE),
                })
            }
            _ => None,
        }
    }

    fn gradient(&self, e: &Element) -> Option<Fill> {
        let mut stops: Vec<(f32, Color)> = e
            .child("a:gsLst")?
            .elements()
            .filter_map(|stop| {
                let place = stop.attr("pos").and_then(share)?.clamp(0.0, 1.0) as f32;
                Some((place, self.palette.color_in(stop)?))
            })
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.len() < 2 {
            return stops.first().map(|stop| Fill::Solid(stop.1));
        }
        // PowerPoint mixes two colors like light, and begins and ends slowly. With more colors it does
        // what everybody does.
        if let ([(start, from), (end, to)], true) = (&stops[..], self.blends) {
            let steps = (0..=BLEND).map(|step| {
                let part = step as f32 / BLEND as f32;
                (start + (end - start) * part, from.blend(*to, part * part * (3.0 - 2.0 * part)))
            });
            stops = steps.collect();
        }
        let form = match (e.child("a:path"), e.child("a:lin")) {
            (Some(path), _) => {
                let middle = path.child("a:fillToRect").map_or([0.5; 4], sides);
                let middle = [middle[0], middle[1], 1.0 - middle[2], 1.0 - middle[3]];
                if path.attr("path") == Some("circle") { GradientForm::Circle(middle) } else { GradientForm::Round(middle) }
            }
            (None, line) => GradientForm::Line {
                angle: line.and_then(|l| l.number("ang")).unwrap_or(0.0) / ANGLE,
                is_scaled: line.and_then(|l| l.flag("scaled")).unwrap_or(false),
            },
        };
        Some(Fill::Gradient(Gradient { stops, form }))
    }

    /// Reads `a:blipFill` or `p:blipFill`.
    pub fn picture(&self, e: &Element) -> Option<Picture> {
        let blip = e.child("a:blip")?;
        // Icons are drawings, with a picture for old programs. New files leave that one out.
        let drawing = blip.find("svgBlip").and_then(|e| self.rel(e.attr("r:embed")?));
        let opens = |part: &str| self.package.bytes(part).is_some_and(|file| images::open(&file, &Effects::default()).is_some());
        let drawing = drawing.filter(|rel| !rel.is_outside && opens(&rel.target));
        let usual = || self.rel(blip.attr("r:embed").or_else(|| blip.attr("r:link"))?);
        let rel = drawing.or_else(usual).filter(|rel| !rel.is_outside)?;
        let tile = e.child("a:tile").map(|tile| {
            let length = |name| tile.number(name).unwrap_or(0.0) / EMU;
            let scale = |name| tile.attr(name).and_then(share).filter(|s| *s > 0.0).unwrap_or(1.0);
            let place = tile.attr("algn").unwrap_or("tl");
            let place = |low: char, high: char| match place {
                "ctr" => 0.5,
                _ if place.contains(low) => 0.0,
                _ if place.contains(high) => 1.0,
                _ => 0.5,
            };
            Tile {
                offset: (length("tx"), length("ty")),
                scale: (scale("sx"), scale("sy")),
                place: (place('l', 'r'), place('t', 'b')),
            }
        });
        Some(Picture {
            part: rel.target.clone(),
            crop: e.child("a:srcRect").map_or([0.0; 4], sides),
            inset: e.at(&["a:stretch", "a:fillRect"]).map_or([0.0; 4], sides),
            tile,
            effects: self.effects(blip),
        })
    }

    fn effects(&self, blip: &Element) -> Effects {
        let mut effects = Effects::default();
        for e in blip.elements() {
            let part = |name| e.attr(name).and_then(share).unwrap_or(0.0) as f32;
            match e.local() {
                "alphaModFix" => effects.opacity = e.attr("amt").and_then(share).unwrap_or(1.0) as f32,
                "grayscl" => effects.is_gray = true,
                "lum" => (effects.brightness, effects.contrast) = (part("bright"), part("contrast")),
                "duotone" => {
                    let mut colors = e.elements().filter_map(|c| self.palette.color(c));
                    effects.duotone = colors.next().zip(colors.next());
                }
                "clrChange" => {
                    let color = |name| self.palette.color_in(e.child(name)?);
                    effects.replace = color("a:clrFrom").zip(color("a:clrTo"));
                }
                _ => {}
            }
        }
        effects
    }

    /// Puts a line together from several `a:ln`, the most important one first, and the
    /// `a:lnRef` of the shape.
    pub fn line(&self, layers: &[&Element], reference: Option<&Element>) -> Option<Line> {
        let index = reference.and_then(|r| r.number("idx")).unwrap_or(0.0) as usize;
        let theme = self.style("a:lnStyleLst", index);
        let theme_look = self.with_placeholder(reference.and_then(|r| self.palette.color_in(r)));
        let layers = || layers.iter().copied().map(|l| (l, self)).chain(theme.map(|l| (l, &theme_look)));

        let fill = layers().find_map(|(line, look)| look.fill_in(line)).unwrap_or_default();
        if fill == Fill::None {
            return None;
        }
        let find = |name: &'static str| layers().find_map(|(line, _)| line.child(name));
        let dash = layers().find_map(|(line, _)| {
            line.elements().find(|e| matches!(e.local(), "prstDash" | "custDash"))
        });
        let join = layers().find_map(|(line, _)| {
            line.elements().find_map(|e| match e.local() {
                "round" => Some(Join::Round),
                "bevel" => Some(Join::Bevel),
                "miter" => Some(Join::Miter),
                _ => None,
            })
        });
        let cap = match layers().find_map(|(line, _)| line.attr("cap")) {
            Some("rnd") => Cap::Round,
            Some("sq") => Cap::Square,
            _ => Cap::Flat,
        };
        let width = layers().find_map(|(line, _)| line.number("w")).unwrap_or(9525.0) / EMU;
        Some(Line {
            // The thinnest line is still visible.
            width: width.clamp(0.25, 1584.0),
            fill,
            dash: dash.map(dashes).unwrap_or_default(),
            cap,
            join: join.unwrap_or(Join::Round),
            start: find("a:headEnd").map(line_end).unwrap_or_default(),
            end: find("a:tailEnd").map(line_end).unwrap_or_default(),
            is_inside: false,
        })
    }

    /// The shadow among the effects of a shape, or of the theme.
    pub fn shadow(&self, properties: &[&Element], reference: Option<&Element>) -> Option<Shadow> {
        if let Some(own) = properties.iter().find_map(|p| p.child("a:effectLst")) {
            return self.read_shadow(own);
        }
        let reference = reference?;
        let style = self.style("a:effectStyleLst", reference.number("idx")? as usize)?;
        let look = self.with_placeholder(self.palette.color_in(reference));
        look.read_shadow(style.child("a:effectLst")?)
    }

    fn read_shadow(&self, effects: &Element) -> Option<Shadow> {
        let e = effects.child("a:outerShdw")?;
        let angle = (e.number("dir").unwrap_or(0.0) / ANGLE).to_radians();
        let distance = e.number("dist").unwrap_or(0.0) / EMU;
        Some(Shadow {
            color: self.palette.color_in(e)?,
            blur: (e.number("blurRad").unwrap_or(0.0) / EMU).clamp(0.0, 200.0),
            offset: (distance * angle.cos(), distance * angle.sin()),
        })
    }

    /// The font that a name such as `+mn-lt` stands for. For Asian text, the theme can have
    /// another font for each language.
    pub fn font(&self, name: &str, language: Option<&str>) -> Option<String> {
        let Some(role) = name.strip_prefix('+') else {
            return (!name.is_empty()).then(|| name.to_owned());
        };
        let (group, script) = role.split_once('-')?;
        let group = if group == "mj" { "a:majorFont" } else { "a:minorFont" };
        let fonts = self.theme?.at(&["a:themeElements", "a:fontScheme", group])?;
        let kind = match script {
            "ea" => "a:ea",
            "cs" => "a:cs",
            _ => "a:latin",
        };
        let own = fonts.child(kind).and_then(|e| e.attr("typeface")).filter(|f| !f.is_empty());
        let by_language = || {
            let script = match language? {
                l if l.starts_with("zh-TW") || l.starts_with("zh-HK") => "Hant",
                l if l.starts_with("zh") => "Hans",
                l if l.starts_with("ja") => "Jpan",
                l if l.starts_with("ko") => "Hang",
                _ => return None,
            };
            let mut fonts = fonts.all("a:font");
            fonts.find(|e| e.attr("script") == Some(script))?.attr("typeface")
        };
        own.or_else(|| by_language().filter(|_| kind == "a:ea")).map(str::to_owned)
    }
}

/// Left, top, right and bottom as shares.
fn sides(e: &Element) -> [f64; 4] {
    ["l", "t", "r", "b"].map(|side| e.attr(side).and_then(share).unwrap_or(0.0))
}

fn dashes(e: &Element) -> Vec<f32> {
    if e.local() == "custDash" {
        let part = |ds: &Element, name| ds.attr(name).and_then(share).unwrap_or(1.0).max(0.01) as f32;
        return e.elements().flat_map(|ds| [part(ds, "d"), part(ds, "sp")]).collect();
    }
    let dashes: &[f32] = match e.attr("val").unwrap_or_default() {
        "dot" => &[1.0, 3.0],
        "sysDot" => &[1.0, 1.0],
        "dash" => &[4.0, 3.0],
        "sysDash" => &[3.0, 1.0],
        "lgDash" => &[8.0, 3.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "sysDashDot" => &[3.0, 1.0, 1.0, 1.0],
        "sysDashDotDot" => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        _ => &[],
    };
    dashes.to_vec()
}

fn line_end(e: &Element) -> LineEnd {
    let size = |name| match e.attr(name) {
        Some("sm") => 2.0,
        Some("lg") => 5.0,
        _ => 3.0,
    };
    let tip = match e.attr("type") {
        Some("triangle") => Tip::Triangle,
        Some("stealth") => Tip::Stealth,
        Some("diamond") => Tip::Diamond,
        Some("oval") => Tip::Oval,
        Some("arrow") => Tip::Arrow,
        _ => Tip::None,
    };
    LineEnd { tip, width: size("w"), length: size("len") }
}
