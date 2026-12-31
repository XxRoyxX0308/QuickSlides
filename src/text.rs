//! Puts text into lines, and draws it. Also knows which letter is where, for typing.

use crate::canvas::{Area, Canvas, Glyph, Letters, Paint};
use crate::colors::Color;
use crate::widths::{Widths, widths};
use crate::words::{Align, Bullet, Caps, Direction, Fit, Gap, Maker, Paragraph, Style, Words};
use parley::fontique::{Blob, Collection, FontInfoOverride, FontWeight, FontWidth};
use parley::layout::{Alignment, AlignmentOptions, Cluster, IndentOptions, PositionedLayoutItem};
use parley::style::{FontFamily, FontFamilyName, FontStyle, LineHeight, OverflowWrap, StyleProperty};
use parley::style::{BaselineShift, VerticalAlign};
use parley::editing::{Cursor, Selection};
use parley::{Affinity, BaseDirection, FontContext, InlineBox, Language, Layout, LayoutContext, LineBreakContext};
use flate2::read::ZlibDecoder;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::os2::SelectionFlags;
use skrifa::raw::types::F2Dot14;
use skrifa::string::StringId;
use skrifa::MetadataProvider;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::ops::Range;
use std::sync::{Arc, Once, OnceLock};
use tiny_skia::{FillRule, PathBuilder, Transform};

/// Stands for a tab, whose width depends on what comes before it.
const TAB: char = '\u{FFFC}';

/// What letters are drawn with.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ink {
    color: Option<Color>,
    highlight: Option<Color>,
    link: Option<String>,
    /// How far they are above their place in the line.
    rise: f32,
    /// Their size without what is taken away for raised letters and small capitals.
    size: f32,
    /// They are bold, but their font has a weight of its own.
    fake_bold: bool,
    /// Only their outlines are drawn, this wide.
    hollow: Option<f32>,
    /// What is known about their font if another one stands in for it.
    widths: Option<&'static Widths>,
}

/// A place between two letters: the paragraph, and the bytes before it there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub paragraph: usize,
    pub at: usize,
}

impl Spot {
    pub fn new(paragraph: usize, at: usize) -> Spot {
        Spot { paragraph, at }
    }
}

/// Where the cursor can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
}

/// Text in lines. All places are in points from the top left corner of its shape, before the
/// text is turned.
pub struct TextLayout {
    blocks: Vec<Block>,
    /// The size of the lines together.
    pub width: f64,
    pub height: f64,
    /// Whether letters such as `Yo` are closer together.
    pub kerning: bool,
    direction: Direction,
    /// The size of the area for the text.
    area: (f64, f64),
    origin: (f64, f64),
}

/// The bullet of a paragraph.
pub struct Sign<'a> {
    pub text: &'a str,
    /// Where it begins.
    pub x: f64,
    /// How much further to the right than others the first line begins.
    pub more: f64,
}

/// A paragraph.
struct Block {
    layout: Layout<Ink>,
    text: Shown,
    x: f32,
    y: f32,
    /// How far lines are moved, for text in several columns.
    moved: Vec<(f32, f32)>,
    /// How far lines are moved to the right because of the spaces at their ends, and down because
    /// letters of different kinds make a line higher, although its height is fixed.
    shifts: Vec<(f32, f32)>,
    /// The height of each line, if it does not follow from the letters as usual.
    heights: Vec<f32>,
    /// How far the sign at the end of the paragraph reaches up and down, if it differs from the last
    /// letters. PowerPoint makes room for it.
    mark: Option<(f32, f32)>,
    bullet: Option<(Layout<Ink>, String, f32)>,
    /// A bullet that is a circle instead: its middle, seen from where the first line begins on the
    /// baseline, its width and its color.
    dot: Option<(f32, f32, f32, Color)>,
    line: Gap,
    maker: Maker,
    /// See [`TextLayout::spaces`].
    spaces: Vec<(Range<usize>, f32)>,
    /// How wide a line can be.
    room: Option<f32>,
    /// For [`canva_baseline`].
    reach: (f32, f32),
    /// How much lower the text of a box from Canva is than its lines say.
    down: f32,
}

/// The text as it is drawn. It can differ from what was typed, such as in capitals.
struct Shown {
    text: String,
    /// Pairs of places in the typed and in the shown text, if they are not the same.
    places: Vec<(usize, usize)>,
}

impl Shown {
    fn to_shown(&self, at: usize) -> usize {
        if self.places.is_empty() {
            return at.min(self.text.len());
        }
        let index = self.places.partition_point(|p| p.0 < at);
        self.places.get(index).map_or(self.text.len(), |p| p.1)
    }

    fn to_typed(&self, at: usize) -> usize {
        if self.places.is_empty() {
            return at;
        }
        let index = self.places.partition_point(|p| p.1 < at);
        self.places.get(index).or(self.places.last()).map_or(0, |p| p.0)
    }
}

struct Tools {
    fonts: FontContext,
    layouts: LayoutContext<Ink>,
}

fn with_tools<T>(work: impl FnOnce(&mut Tools) -> T) -> T {
    static FONTS: OnceLock<FontContext> = OnceLock::new();
    thread_local! {
        static TOOLS: RefCell<Option<Tools>> = const { RefCell::new(None) };
    }
    TOOLS.with_borrow_mut(|tools| {
        let tools = tools.get_or_insert_with(|| {
            let shared = FONTS.get_or_init(|| {
                let mut fonts = FontContext::new();
                for (name, files) in OWN_FONTS {
                    if fonts.collection.family_id(name).is_none() {
                        files.iter().for_each(|file| register(&mut fonts, name, Arc::new(*file)));
                    }
                }
                // All threads share what one of them has loaded.
                fonts.collection.make_shared();
                fonts.source_cache.make_shared();
                fonts
            });
            Tools { fonts: shared.clone(), layouts: LayoutContext::new() }
        });
        work(tools)
    })
}

/// The names of all fonts that text can have, from this computer and from presentations.
pub fn font_names() -> Vec<String> {
    with_tools(|tools| {
        let names = tools.fonts.collection.family_names();
        let mut names: Vec<String> =
            names.filter(|n| !n.starts_with(['@', '.'])).map(str::to_owned).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    })
}

/// Takes in a font from a file, for all texts from now on.
pub fn add_font(name: &str, file: Vec<u8>) {
    with_tools(|tools| register(&mut tools.fonts, name, Arc::new(file)));
}

/// Takes in the font that Canva uses for Chinese. It is large, so it is packed, and only files from
/// there need it.
pub fn add_canva_font() {
    static ADDED: Once = Once::new();
    ADDED.call_once(|| {
        let packed: &[u8] = include_bytes!("../assets/fonts/NotoSansSC.ttf.z");
        let mut file = Vec::new();
        if !has_font(CANVA_FONT) && ZlibDecoder::new(packed).read_to_end(&mut file).is_ok() {
            add_font(CANVA_FONT, file);
        }
    });
}

fn register(fonts: &mut FontContext, name: &str, file: Arc<dyn AsRef<[u8]> + Send + Sync>) {
    let info = FontInfoOverride { family_name: Some(name), ..FontInfoOverride::default() };
    fonts.collection.register_fonts(Blob::new(file), Some(info));
}

/// PowerPoint gets some fonts from the internet, and many of its templates have them. The makers of
/// these let everybody pass them on. The second one has all weights in one file.
const OWN_FONTS: [(&str, &[&[u8]]); 4] = [
    ("Selawik", &[
        include_bytes!("../assets/fonts/selawk.ttf"),
        include_bytes!("../assets/fonts/selawkl.ttf"),
        include_bytes!("../assets/fonts/selawksb.ttf"),
        include_bytes!("../assets/fonts/selawkb.ttf"),
    ]),
    ("Source Sans Pro", &[
        include_bytes!("../assets/fonts/SourceSansVariable-Roman.ttf"),
        include_bytes!("../assets/fonts/SourceSansVariable-Italic.ttf"),
    ]),
    (SERIF_WIDTHS, &[include_bytes!("../assets/fonts/widths-serif.ttf")]),
    (SANS_WIDTHS, &[include_bytes!("../assets/fonts/widths-sans.ttf")]),
];

/// These say how wide letters are in Merriweather and Noto Sans, which Google Slides has instead of
/// some other fonts. There is nothing to see in them, and the dot keeps them out of the list of fonts.
pub const SERIF_WIDTHS: &str = ".Merriweather widths";
pub const SANS_WIDTHS: &str = ".Noto Sans widths";

pub fn has_font(name: &str) -> bool {
    with_tools(|tools| find_font(&mut tools.fonts.collection, name).is_some())
}

/// How wide a text is in one line in a browser, with the spaces at its end. Kerning moves some
/// letters closer together, such as `Yo`.
pub fn width(text: &str, style: &Style, kerning: bool) -> f64 {
    let rules = Rules { kerning, ..USUAL };
    let space = |_| (style.spacing as f32, style.size as f32);
    with_tools(|tools| {
        let mut layout = set_line(tools, text, style, 1.0, rules);
        let is_known = layout.styles().iter().any(|style| style.brush.widths.is_some());
        if is_known { fitted(&mut layout, text, space, None).1 as f64 } else { layout.full_width() as f64 }
    })
}

/// The same in the program that a text comes from.
pub fn width_in(maker: Maker, text: &str, style: &Style, kerning: bool) -> f64 {
    if maker != Maker::PowerPoint {
        return width(text, style, kerning);
    }
    let rules = Rules { kerning: style.kerning, joins: false, ..USUAL };
    let space = |_| (style.spacing as f32, style.size as f32);
    with_tools(|tools| fitted(&mut set_line(tools, text, style, 1.0, rules), text, space, EIGHTH).1 as f64)
}

/// How text is set.
#[derive(Clone, Copy)]
struct Rules {
    maker: Maker,
    kerning: bool,
    /// Letters such as `ti` can become one sign.
    joins: bool,
    /// The text is in traditional Chinese, although its styles do not say so.
    is_traditional: bool,
}

const USUAL: Rules = Rules { maker: Maker::PowerPoint, kerning: true, joins: true, is_traditional: false };

/// Whether a font has a sign for a letter. Fonts that are not on this computer have none.
pub fn has_letter(font: &str, letter: char) -> bool {
    with_tools(|tools| {
        let name = find_font(&mut tools.fonts.collection, font)?.family;
        Some(has_sign(&mut tools.fonts, &name, letter))
    })
    .unwrap_or(false)
}

fn has_sign(fonts: &mut FontContext, family: &str, letter: char) -> bool {
    let mut find = || {
        let info = fonts.collection.family_by_name(family)?.default_font()?.clone();
        let file = info.load(Some(&mut fonts.source_cache))?;
        skrifa::FontRef::from_index(file.data(), info.index()).ok()?.charmap().map(letter)
    };
    find().is_some_and(|glyph| glyph.to_u32() != 0)
}

/// The font that PowerPoint takes a letter from if the font of the text does not have it.
pub fn spare_font(style: &Style, letter: char) -> Option<String> {
    with_tools(|tools| {
        let families = setting(&mut tools.fonts.collection, style, 1.0, USUAL).families;
        let mut names = families.into_iter().filter_map(|family| match family {
            FontFamilyName::Named(name) => Some(name),
            _ => None,
        });
        let index = names.clone().position(|name| has_sign(&mut tools.fonts, &name, letter))?;
        names.nth(index).filter(|_| index > 0).map(|name| name.into_owned())
    })
}

/// The English name of a font. Many have another one in the language of the computer.
pub fn english_name(font: &str) -> Option<String> {
    with_tools(|tools| Some(tools.fonts.collection.family_by_name(font)?.name().to_owned()))
}

struct Font {
    family: String,
    weight: Option<FontWeight>,
    width: Option<FontWidth>,
}

/// Takes a name such as `Calibri Light` apart, into a family and a weight.
fn with_weight(name: &str) -> Option<(&str, FontWeight)> {
    const ENDS: [(&str, f32); 9] = [
        (" ExtraLight", 200.0), (" Light", 300.0), (" Semilight", 350.0), (" Medium", 500.0),
        (" Semibold", 600.0), (" SemiBold", 600.0), (" Demi", 600.0), (" Black", 900.0),
        (" Heavy", 900.0),
    ];
    ENDS.iter().find_map(|(end, weight)| Some((name.strip_suffix(end)?, FontWeight::new(*weight))))
}

fn find_font(fonts: &mut Collection, name: &str) -> Option<Font> {
    let name = name.trim().trim_start_matches('@');
    if fonts.family_id(name).is_some() {
        return Some(Font { family: name.to_owned(), weight: None, width: None });
    }
    if let Some((family, weight)) = with_weight(name).filter(|found| fonts.family_id(found.0).is_some()) {
        return Some(Font { family: family.to_owned(), weight: Some(weight), width: None });
    }
    let family = name.strip_suffix(" Narrow").filter(|family| fonts.family_id(family).is_some())?;
    Some(Font { family: family.to_owned(), weight: None, width: Some(FontWidth::CONDENSED) })
}

/// A font that looks somewhat like one that is not on this computer, with letters that are about as
/// wide.
fn similar_font(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["aptos", "segoe", "open sans", "roboto", "lato", "google sans", "source sans", "inter"]) {
        "Segoe UI"
    } else if has(&["mono", "courier", "consol", "code"]) {
        "Consolas"
    } else if has(&["caladea"]) {
        "Cambria"
    } else if has(&["antiqua", "palatino"]) {
        "Palatino Linotype"
    } else if has(&["rockwell", "bookman", "schoolbook"]) {
        "Georgia"
    } else if has(&["serif", "times", "garamond", "roman", "georgia", "baskerville", "caslon", "didot", "playfair", "merriweather"])
        && !has(&["sans"])
    {
        "Times New Roman"
    } else {
        "Arial"
    }
}

/// Fonts for letters that the chosen font does not have.
const SPARE: [&str; 5] =
    ["Microsoft JhengHei", "Segoe UI", "Segoe UI Symbol", "Segoe UI Emoji", "Cambria Math"];

/// Everything that decides how one piece of text is set.
struct Setting {
    families: Vec<FontFamilyName<'static>>,
    weight: FontWeight,
    width: FontWidth,
    features: &'static str,
    /// Some fonts have other signs for each language, such as commas in the middle of their place.
    language: Option<String>,
    size: f32,
    shift: f32,
    rise: f32,
    /// The weight for Chinese, if the one above belongs to the name of the other font.
    chinese_weight: Option<FontWeight>,
    fake_bold: bool,
    widths: Option<&'static Widths>,
}

/// Fonts that browsers use for Chinese, Japanese and Korean before others. Windows brings them along
/// since 2025.
const NOTO: [(&str, &str); 4] = [
    ("ja", "Noto Sans JP"), ("ko", "Noto Sans KR"), ("zh-CN", "Noto Sans SC"),
    ("", "Noto Sans TC"),
];

fn setting(fonts: &mut Collection, style: &Style, scale: f64, rules: Rules) -> Setting {
    let mut families = Vec::new();
    let (mut weight, mut width, mut known) = (None, None, None);
    let named = |name: String| FontFamilyName::Named(name.into());
    for (index, name) in [&style.latin, &style.asian, &style.symbol].into_iter().enumerate() {
        let Some(name) = name else { continue };
        match find_font(fonts, name) {
            Some(font) => {
                if index == 0 {
                    (weight, width) = (font.weight, font.width);
                }
                families.push(named(font.family));
            }
            None if index == 0 => {
                weight = with_weight(name.trim()).map(|(_, weight)| weight);
                known = widths(name, style.bold, style.italic);
                families.push(FontFamilyName::named(similar_font(name)));
            }
            None => {}
        }
    }
    if families.is_empty() {
        families.push(FontFamilyName::named("Arial"));
    }
    let spare = match style.language.as_deref() {
        Some(l) if l.starts_with("ja") => Some("Yu Gothic"),
        Some(l) if l.starts_with("ko") => Some("Malgun Gothic"),
        Some(l) if l.starts_with("zh-CN") || l.starts_with("zh-SG") => Some("Microsoft YaHei"),
        _ => None,
    };
    let language = style.language.as_deref().unwrap_or_default();
    let noto = match rules.maker {
        Maker::PowerPoint => None,
        Maker::Google => NOTO.iter().find(|(start, _)| language.starts_with(start)).map(|(_, name)| *name),
        // This one for every language.
        Maker::Canva => Some(CANVA_FONT),
    };
    let spare = noto.into_iter().chain(spare).chain(SPARE);
    families.extend(spare.map(FontFamilyName::named));
    let raised = style.shift != 0.0;
    // PowerPoint does not make a line higher for raised letters.
    let is_free = rules.maker == Maker::PowerPoint;
    let size = style.size * scale * if !raised { 1.0 } else if is_free { 2.0 / 3.0 } else { 0.66 };
    let shift = (style.size * scale * style.shift) as f32;
    let usual_weight = if style.bold { FontWeight::BOLD } else { FontWeight::NORMAL };
    // In PowerPoint, a font such as `Calibri Light` stays what it is and gets thicker lines.
    let fake_bold = is_free && style.bold && weight.is_some_and(|weight| weight.value() < 550.0);
    Setting {
        families,
        // Bold letters of a font such as `Arial Black` are not less heavy than others.
        weight: match weight {
            Some(weight) if !style.bold || fake_bold || weight.value() > FontWeight::BOLD.value() => weight,
            _ => usual_weight,
        },
        chinese_weight: weight.filter(|_| is_free).map(|_| usual_weight),
        fake_bold,
        widths: known,
        width: width.unwrap_or(FontWidth::NORMAL),
        features: match (rules.kerning, rules.joins) {
            (true, true) => "",
            (false, true) => "'kern' 0",
            (true, false) => "'liga' 0, 'clig' 0",
            (false, false) => "'liga' 0, 'clig' 0, 'kern' 0",
        },
        language: if rules.is_traditional { Some("zh-TW".to_owned()) } else { style.language.clone() },
        size: size.max(0.5) as f32,
        shift: if is_free { 0.0 } else { shift },
        rise: if is_free { shift } else { 0.0 },
    }
}

/// The Chinese parts of a text.
fn chinese_parts(text: &str) -> Vec<Range<usize>> {
    let mut parts: Vec<Range<usize>> = Vec::new();
    for (at, letter) in text.char_indices().filter(|(_, letter)| is_chinese(*letter)) {
        let end = at + letter.len_utf8();
        match parts.last_mut().filter(|part| part.end == at) {
            Some(part) => part.end = end,
            None => parts.push(at..end),
        }
    }
    parts
}

fn properties(setting: &Setting, style: &Style, line: LineHeight, scale: f64) -> Vec<StyleProperty<'static, Ink>> {
    let ink = Ink {
        color: Some(style.color),
        highlight: style.highlight,
        link: style.link.clone(),
        rise: setting.rise,
        size: (style.size * scale) as f32,
        fake_bold: setting.fake_bold,
        hollow: style.hollow.map(|width| (width * scale) as f32),
        widths: setting.widths,
    };
    vec![
        StyleProperty::FontFamily(FontFamily::List(setting.families.clone().into())),
        StyleProperty::FontSize(setting.size),
        StyleProperty::FontWeight(setting.weight),
        StyleProperty::FontWidth(setting.width),
        StyleProperty::FontFeatures(setting.features.into()),
        StyleProperty::FontStyle(if style.italic { FontStyle::Italic } else { FontStyle::Normal }),
        StyleProperty::Locale(setting.language.as_deref().and_then(|l| Language::parse(l).ok())),
        StyleProperty::Brush(ink),
        StyleProperty::Underline(style.underline),
        StyleProperty::Strikethrough(style.strike),
        StyleProperty::LetterSpacing((style.spacing * scale) as f32),
        StyleProperty::LineHeight(line),
        StyleProperty::VerticalAlign(VerticalAlign {
            shift: BaselineShift::Length(setting.shift),
            ..VerticalAlign::BASELINE
        }),
    ]
}

/// The height of a line in a style, at normal spacing.
pub fn line_height(size: f64) -> f64 {
    size * 1.2
}

/// Google Slides gives lines the same height in all fonts, and puts all letters this far below the
/// top of their line, as a share of their size. Lines and gaps have whole pixels, which are 3/4 of
/// a point.
pub const GOOGLE_BASELINE: f32 = 0.96;
const PIXEL: f64 = 0.75;

/// What Canva has for Chinese, Japanese and Korean letters if the chosen font does not have them.
pub const CANVA_FONT: &str = "Noto Sans SC";

/// How high lines are in Canva if the file says that they have this height. It leaves out parts of
/// pixels. The file has rounded numbers, so a bit less than a whole pixel is one, too.
fn canva_line(points: f64) -> f64 {
    (points / PIXEL + 0.02).floor() * PIXEL
}

/// Where the baseline is in Canva, below the top of a line. The letters are in the middle of the
/// line, as in browsers, which have only whole pixels for this. The reach is how far the letters of
/// the font go above and below the baseline, as shares of their size.
pub fn canva_baseline(line: f32, size: f32, reach: (f32, f32)) -> f32 {
    let pixels = |points: f32| points / PIXEL as f32;
    let (above, below) = (pixels(reach.0 * size), pixels(reach.1 * size));
    // If the lower part has lost something, it gets a pixel of the upper one.
    let borrowed = if below.round() < below { 1.0 } else { 0.0 };
    let (above, below) = (above.round() - borrowed, below.round() + borrowed);
    (above + ((pixels(line) + 0.02 - above - below) / 2.0).floor()) * PIXEL as f32
}

/// How far the text is below the top of its box in files from Canva, which depends on the first line
/// of the box. This was measured, and fits to less than a pixel.
fn canva_down(line: f32, size: f32) -> f32 {
    line * 0.25 - size * 0.3
}

/// The bullet that browsers draw next to a list, and Canva with them: a circle, for letters that
/// reach this far above the baseline. Returns its middle and its width.
fn canva_dot(ascent: f32) -> (f32, f32, f32) {
    let pixel = PIXEL as f32;
    let ascent = (ascent / pixel).round();
    let part = (ascent * 2.0 / 3.0).floor();
    let size = ((part + 1.0) / 2.0).floor();
    let down = (1.5 * (ascent - part)).floor() - ascent - 1.0 + size / 2.0;
    ((size / 2.0 - part - 7.0) * pixel, down * pixel, size * pixel)
}

/// The places where Canva draws two signs closer together, as browsers do: Chinese brackets, commas
/// and full stops leave half of their room empty, and two of them in a row need only one such gap.
/// Returns the bytes of the first sign of each pair.
fn squeezed(text: &str) -> Vec<Range<usize>> {
    const OPEN: &str = "\u{3008}\u{300A}\u{300C}\u{300E}\u{3010}\u{3014}\u{3016}\u{FF08}\u{FF3B}\u{FF5B}";
    const CLOSE: &str = "\u{3009}\u{300B}\u{300D}\u{300F}\u{3011}\u{3015}\u{3017}\u{FF09}\u{FF3D}\u{FF5D}\
        \u{3001}\u{3002}\u{FF0C}\u{FF0E}\u{FF1A}\u{FF1B}";
    let next = text.chars().skip(1);
    let pairs = text.char_indices().zip(next).filter(|((_, first), second)| {
        OPEN.contains(*second) && (OPEN.contains(*first) || CLOSE.contains(*first))
            || CLOSE.contains(*second) && CLOSE.contains(*first)
    });
    pairs.map(|((at, first), _)| at..at + first.len_utf8()).collect()
}

/// How high a line is in Google Slides, for letters of this size.
pub fn google_line(size: f64, share: f64) -> f64 {
    (line_height(size) * share / PIXEL).round() * PIXEL
}

/// How large the space around a paragraph is in Google Slides.
pub fn google_space(gap: Gap, size: f64) -> f64 {
    (points(gap, size) / PIXEL).floor() * PIXEL
}

fn points(gap: Gap, size: f64) -> f64 {
    match gap {
        Gap::Share(share) => share * line_height(size),
        Gap::Points(points) => points,
    }
}

impl TextLayout {
    /// Sets text into an area of this size, in points.
    pub fn new(words: &Words, width: f64, height: f64) -> TextLayout {
        let (width, height) = match words.direction {
            Direction::Across => (width, height),
            _ => (height, width),
        };
        let [left, top, right, bottom] = words.insets_along();
        let inner = ((width - left - right).max(1.0), (height - top - bottom).max(0.0));
        let gaps = words.column_gap * (words.columns - 1) as f64;
        let column = ((inner.0 - gaps) / words.columns as f64).max(1.0);

        let shrunk = shrunk(words);
        let words = shrunk.as_ref().unwrap_or(words);
        let mut text = with_tools(|tools| {
            let set = |tools: &mut Tools, width| {
                let (maker, kerning) = (words.maker, words.maker != Maker::Canva);
                let rules = Rules { maker, kerning, joins: maker != Maker::PowerPoint, ..USUAL };
                let text = set_blocks(tools, words, width, rules);
                // Canva has some texts with kerning and most without. It does not say so in its files,
                // but its boxes are as high as their lines.
                let is_higher = |text: &TextLayout| {
                    let lines = text.blocks.iter().filter_map(|b| b.heights.first());
                    let line = lines.copied().fold(f32::INFINITY, f32::min);
                    text.height > inner.1 + line as f64 / 2.0
                };
                if rules.kerning || !is_higher(&text) {
                    return text;
                }
                let other = set_blocks(tools, words, width, Rules { kerning: true, ..rules });
                if is_higher(&other) { text } else { other }
            };
            if words.wraps && !words.is_centered {
                return set(tools, Some(column));
            }
            let mut text = set(tools, words.wraps.then_some(column));
            // The lines as a whole are as wide as the longest one, so set them again for that.
            let widest = text.width.ceil() + 0.5;
            text = set(tools, Some(widest));
            let align = words.paragraphs.first().map_or(Align::Left, |p| p.align);
            let share = match align {
                _ if words.is_centered => 0.5,
                Align::Center => 0.5,
                Align::Right => 1.0,
                _ => 0.0,
            };
            let shift = ((inner.0 - widest) * share) as f32;
            for block in &mut text.blocks {
                block.x += shift;
                block.room = None;
            }
            text
        });
        if words.columns > 1 {
            text.split_columns(inner.1, (column + words.column_gap) as f32);
        }
        let rest = inner.1 - text.height;
        let down = match words.anchor {
            crate::words::Anchor::Top => 0.0,
            crate::words::Anchor::Middle => rest / 2.0,
            crate::words::Anchor::Bottom => rest,
        };
        text.origin = (left, top + down);
        text.direction = words.direction;
        text.area = (width, height);
        text
    }

    /// Moves lines that do not fit below into the next column.
    fn split_columns(&mut self, height: f64, step: f32) {
        let (mut column, mut start) = (0.0, 0.0);
        let mut deepest = 0.0_f32;
        for block in &mut self.blocks {
            block.moved.clear();
            for (index, line) in block.layout.lines().enumerate() {
                let top = block.top(index, &line);
                let bottom = top + block.line_height(index, &line);
                if bottom - start > height as f32 + 0.5 && top > start {
                    column += 1.0;
                    start = top;
                }
                block.moved.push((column * step, -start));
                deepest = deepest.max(bottom - start);
            }
        }
        self.height = deepest as f64;
    }

    /// From the lines of the text to the shape they belong to.
    fn transform(&self) -> Transform {
        let (w, h) = (self.area.0 as f32, self.area.1 as f32);
        let turned = match self.direction {
            Direction::Across => Transform::identity(),
            Direction::Down | Direction::DownUpright => Transform::from_row(0.0, 1.0, -1.0, 0.0, h, 0.0),
            Direction::Up => Transform::from_row(0.0, -1.0, 1.0, 0.0, 0.0, w),
        };
        turned.pre_translate(self.origin.0 as f32, self.origin.1 as f32)
    }

    fn moved(block: &Block, line: usize) -> (f32, f32) {
        let (x, y) = block.moved.get(line).copied().unwrap_or_default();
        let (right, down) = block.shifts.get(line).copied().unwrap_or_default();
        (block.x + x + right, block.y + y + down)
    }

    /// All lines, each with its paragraph, its number in there, and the transform to its place.
    fn lines(&self, at: Transform) -> impl Iterator<Item = (&Block, usize, parley::Line<'_, Ink>, Transform)> {
        self.blocks.iter().flat_map(move |block| {
            block.layout.lines().enumerate().map(move |(index, line)| {
                let (x, y) = TextLayout::moved(block, index);
                (block, index, line, at.pre_translate(x, y))
            })
        })
    }

    /// The lines of a paragraph: where their baselines are, seen from the top of the area, and how
    /// high they are.
    pub fn baselines(&self, paragraph: usize) -> impl Iterator<Item = (f64, f64)> {
        self.blocks.get(paragraph).into_iter().flat_map(|block| {
            block.layout.lines().enumerate().map(|(index, line)| {
                let metrics = line.metrics();
                let baseline = metrics.baseline - metrics.block_min_coord + block.baseline_shift(index, &line);
                let own = block.top(index, &line) + baseline;
                (self.origin.1 + own as f64, block.line_height(index, &line) as f64)
            })
        })
    }

    pub fn sign(&self, paragraph: usize) -> Option<Sign<'_>> {
        let block = self.blocks.get(paragraph)?;
        let (bullet, text, x) = block.bullet.as_ref()?;
        let more = block.layout.lines().next()?.metrics().indent;
        // A circle has its middle where the one of the sign would be.
        let x = block.dot.map_or(*x, |(middle, ..)| more + middle - bullet.width() / 2.0);
        Some(Sign { text, x: (block.x + x) as f64, more: more as f64 })
    }

    /// The size of the largest letters in each line of a paragraph, or 0 where there are none.
    pub fn sizes(&self, paragraph: usize) -> Vec<f64> {
        let Some(block) = self.blocks.get(paragraph) else { return Vec::new() };
        let largest = |line: &parley::layout::Line<Ink>, with_breaks: bool| {
            let clusters = line.runs().flat_map(|run| run.clusters().collect::<Vec<_>>());
            let is_seen = |cluster: &Cluster<Ink>| with_breaks || !block.text.text[cluster.text_range()].contains('\n');
            clusters.filter(is_seen).map(|cluster| cluster.style().brush.size).fold(0.0, f32::max) as f64
        };
        // The size of a line break only counts in a line without letters.
        let size = |line| match largest(&line, false) {
            0.0 => largest(&line, true),
            size => size,
        };
        block.layout.lines().map(size).collect()
    }

    /// The letters of a paragraph that have another space behind them than their style says.
    pub fn spaces(&self, paragraph: usize) -> &[(Range<usize>, f32)] {
        let block = self.blocks.get(paragraph).filter(|block| block.text.places.is_empty());
        block.map_or(&[], |block| &block.spaces)
    }

    /// Where the lines of a paragraph end, and how much room is free next to each of them. Has nothing
    /// if its letters do not stand for themselves, or if there is no room that it has to fit into.
    pub fn ends(&self, paragraph: usize) -> Vec<(usize, f64)> {
        let block = self.blocks.get(paragraph).filter(|block| block.text.places.is_empty());
        let Some((block, room)) = block.and_then(|block| Some((block, block.room?))) else { return Vec::new() };
        let lines = block.layout.lines().map(|line| {
            let metrics = line.metrics();
            let own = metrics.advance - metrics.hanging_advance - end_spaces(&line, &block.text.text);
            (line.text_range().end, (room - metrics.indent - own) as f64)
        });
        lines.collect()
    }

    /// Where the lines of all paragraphs end.
    pub fn breaks(&self) -> Vec<Vec<usize>> {
        let ends = |block: &Block| block.layout.lines().map(|line| line.text_range().end).collect();
        self.blocks.iter().map(ends).collect()
    }

    pub fn draw(&self, canvas: &mut dyn Canvas, at: Transform) {
        let at = at.pre_concat(self.transform());
        let is_upright = self.direction == Direction::DownUpright;
        // All highlights come first, so that none of them covers letters of the line before.
        for (block, index, line, place) in self.lines(at) {
            draw_highlights(canvas, &line, place, block.baseline_shift(index, &line));
        }
        for (block, index, line, place) in self.lines(at) {
            let down = block.baseline_shift(index, &line);
            let underline = if block.maker == Maker::Google { GOOGLE_UNDERLINE } else { UNDERLINE };
            if index == 0 {
                block.draw_sign(canvas, &line, place, down);
            }
            draw_line(canvas, &line, &block.text.text, place, Manner { down, is_upright, underline });
        }
    }

    /// Draws only the sign in front of a paragraph.
    pub fn draw_sign(&self, paragraph: usize, canvas: &mut dyn Canvas) {
        let Some(own) = self.blocks.get(paragraph) else { return };
        let mut lines = self.lines(self.transform()).filter(|(block, ..)| std::ptr::eq(*block, own));
        if let Some((block, index, line, place)) = lines.next() {
            block.draw_sign(canvas, &line, place, block.baseline_shift(index, &line));
        }
    }

    /// How far a line is moved because it is in another column.
    pub fn aside(&self, paragraph: usize, line: usize) -> (f64, f64) {
        let (x, y) = self.blocks.get(paragraph).and_then(|block| block.moved.get(line)).copied().unwrap_or_default();
        (x as f64, y as f64)
    }

    /// The place for typing that is closest to a point of the shape.
    pub fn spot_at(&self, x: f32, y: f32) -> Spot {
        let Some(back) = self.transform().invert() else { return Spot::default() };
        let mut point = tiny_skia::Point::from_xy(x, y);
        back.map_point(&mut point);
        let mut best = (f32::MAX, Spot::default());
        for (paragraph, block) in self.blocks.iter().enumerate() {
            for (index, line) in block.layout.lines().enumerate() {
                let (dx, dy) = TextLayout::moved(block, index);
                let metrics = line.metrics();
                let top = dy + metrics.block_min_coord;
                let bottom = top + block.line_height(index, &line);
                let off = |v: f32, low: f32, high: f32| (low - v).max(v - high).max(0.0);
                let column = off(point.x, dx, dx + block.layout.width().max(1.0));
                let columns = if block.moved.is_empty() { 0.0 } else { column * 10.0 };
                let distance = off(point.y, top, bottom) + columns;
                if distance < best.0 {
                    let middle = (metrics.block_min_coord + metrics.block_max_coord) / 2.0;
                    let cursor = Cursor::from_point(&block.layout, point.x - dx, middle);
                    best = (distance, Spot::new(paragraph, block.text.to_typed(cursor.index())));
                }
            }
        }
        best.1
    }

    fn block(&self, spot: Spot) -> Option<(&Block, Cursor)> {
        let block = self.blocks.get(spot.paragraph)?;
        let at = block.text.to_shown(spot.at);
        Some((block, Cursor::from_byte_index(&block.layout, at, Affinity::Downstream)))
    }

    /// The four corners of an area among the lines, as places in the shape.
    fn corners(&self, block: &Block, line: usize, area: [f64; 4]) -> [(f32, f32); 4] {
        let (dx, dy) = TextLayout::moved(block, line);
        let [x0, y0, x1, y1] = area.map(|v| v as f32);
        let transform = self.transform();
        [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
            let mut point = tiny_skia::Point::from_xy(x + dx, y + dy);
            transform.map_point(&mut point);
            (point.x, point.y)
        })
    }

    /// Where to draw the cursor.
    pub fn cursor(&self, spot: Spot) -> Option<[(f32, f32); 4]> {
        let (block, cursor) = self.block(spot)?;
        let place = cursor.geometry(&block.layout, 1.0);
        let middle = ((place.y0 + place.y1) / 2.0) as f32;
        let line = line_at(&block.layout, middle);
        Some(self.corners(block, line, [place.x0, place.y0, place.x1, place.y1]))
    }

    /// The areas behind chosen text.
    pub fn selection(&self, from: Spot, to: Spot) -> Vec<[(f32, f32); 4]> {
        let mut areas = Vec::new();
        for (index, block) in self.blocks.iter().enumerate().take(to.paragraph + 1).skip(from.paragraph) {
            let start = if index == from.paragraph { from.at } else { 0 };
            let end = if index == to.paragraph { to.at } else { usize::MAX };
            let cursor = |at| {
                let at = block.text.to_shown(at);
                Cursor::from_byte_index(&block.layout, at, Affinity::Downstream)
            };
            let selection = Selection::new(cursor(start), cursor(end.min(1 << 40)));
            for (area, line) in selection.geometry(&block.layout) {
                areas.push(self.corners(block, line, [area.x0, area.y0, area.x1, area.y1]));
            }
            // An empty paragraph in the middle shows that it is chosen, too.
            if block.text.text.is_empty() && from.paragraph < to.paragraph {
                let height = block.height() as f64;
                areas.push(self.corners(block, 0, [0.0, 0.0, height * 0.3, height]));
            }
        }
        areas
    }

    pub fn step(&self, spot: Spot, step: Step) -> Spot {
        let Some((block, cursor)) = self.block(spot) else { return spot };
        let layout = &block.layout;
        let here = |cursor: Cursor| Spot::new(spot.paragraph, block.text.to_typed(cursor.index()));
        // Only the ends of a paragraph lead to another one.
        let is_at_end = spot.at == 0 || spot.at >= self.length(spot.paragraph);
        let next = |to: Spot, other: Option<Spot>| if to == spot && is_at_end { other.unwrap_or(to) } else { to };
        // Where a line wraps, a step can lead from its end to the start of the next one, which is the
        // same place in the text. A capital can also stand for two letters.
        let moved = |step: &dyn Fn(&Cursor) -> Cursor| {
            let mut steps = std::iter::successors(Some(cursor), |cursor| Some(step(cursor))).skip(1).take(4);
            steps.find(|to| here(*to) != spot).map_or(spot, here)
        };
        let start_of_next =
            (spot.paragraph + 1 < self.blocks.len()).then(|| Spot::new(spot.paragraph + 1, 0));
        let end_of_last = spot.paragraph.checked_sub(1).map(|p| Spot::new(p, self.length(p)));
        let one = Selection::from(cursor);
        match step {
            Step::Left => next(moved(&|cursor| cursor.previous_visual(layout)), end_of_last),
            Step::Right => next(moved(&|cursor| cursor.next_visual(layout)), start_of_next),
            Step::WordLeft => next(here(cursor.previous_logical_word(layout)), end_of_last),
            Step::WordRight => next(here(cursor.next_logical_word(layout)), start_of_next),
            Step::LineStart => here(one.line_start(layout, false).focus()),
            Step::LineEnd => {
                let end = one.line_end(layout, false).focus();
                let to = here(end);
                // The end of a wrapped line is also the start of the next one. Stay on this one.
                let is_same = |s: Spot| {
                    self.block(s).is_some_and(|(b, c)| {
                        let line = |c: Cursor| c.geometry(&b.layout, 1.0).y0;
                        line(c) == line(cursor)
                    })
                };
                if is_same(to) || to.at == 0 { to } else { self.step(to, Step::Left) }
            }
            Step::Up | Step::Down => {
                let place = cursor.geometry(layout, 1.0);
                let line = line_at(layout, ((place.y0 + place.y1) / 2.0) as f32);
                let x = place.x0 as f32 + block.x;
                let (block, paragraph, line) = if step == Step::Up {
                    if line > 0 {
                        (block, spot.paragraph, line - 1)
                    } else if let Some(p) = spot.paragraph.checked_sub(1) {
                        (&self.blocks[p], p, self.blocks[p].layout.len().max(1) - 1)
                    } else {
                        return Spot::new(0, 0);
                    }
                } else if line + 1 < layout.len() {
                    (block, spot.paragraph, line + 1)
                } else if let Some(block) = self.blocks.get(spot.paragraph + 1) {
                    (block, spot.paragraph + 1, 0)
                } else {
                    return Spot::new(spot.paragraph, self.length(spot.paragraph));
                };
                let Some(line) = block.layout.get(line) else { return spot };
                let m = line.metrics();
                let middle = (m.block_min_coord + m.block_max_coord) / 2.0;
                let cursor = Cursor::from_point(&block.layout, x - block.x, middle);
                Spot::new(paragraph, block.text.to_typed(cursor.index()))
            }
        }
    }

    /// How far a key deletes. Unlike the cursor, this goes by the order of the letters and not by
    /// where they are, which is not the same in Arabic and Hebrew.
    pub fn reach_of_key(&self, spot: Spot, step: Step) -> Spot {
        let Some((block, cursor)) = self.block(spot).filter(|_| matches!(step, Step::Left | Step::Right)) else {
            return self.step(spot, step);
        };
        let is_back = step == Step::Left;
        if spot.at == if is_back { 0 } else { self.length(spot.paragraph) } {
            return match is_back {
                true => spot.paragraph.checked_sub(1).map_or(spot, |p| Spot::new(p, self.length(p))),
                false if spot.paragraph + 1 < self.blocks.len() => Spot::new(spot.paragraph + 1, 0),
                false => spot,
            };
        }
        let mut at = cursor.index();
        while let Some(index) = if is_back { at.checked_sub(1) } else { Some(at) } {
            let Some(cluster) = Cluster::from_byte_index(&block.layout, index) else { break };
            at = if is_back { cluster.text_range().start } else { cluster.text_range().end };
            let to = Spot::new(spot.paragraph, block.text.to_typed(at));
            if to != spot {
                return to;
            }
        }
        spot
    }

    /// The bytes in a paragraph.
    fn length(&self, paragraph: usize) -> usize {
        let text = &self.blocks[paragraph].text;
        if text.places.is_empty() { text.text.len() } else { text.places.last().map_or(0, |p| p.0) }
    }

    /// The word around a place.
    pub fn word(&self, spot: Spot) -> (Spot, Spot) {
        let Some(block) = self.blocks.get(spot.paragraph) else { return (spot, spot) };
        let text = &block.text.text;
        let at = block.text.to_shown(spot.at);
        // Letters of a kind belong together. Chinese has no spaces, so each letter is a word.
        let kind = |c: char| match c {
            c if c.is_whitespace() => 0,
            '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' => 3,
            c if c.is_alphanumeric() || c == '_' || c == '\'' => 1,
            _ => 2,
        };
        let Some(own) = text[at..].chars().next().or_else(|| text[..at].chars().next_back()).map(kind)
        else {
            return (spot, spot);
        };
        let before = text[..at].chars().rev().take_while(|&c| kind(c) == own && own != 3);
        let start = at - before.map(char::len_utf8).sum::<usize>();
        let after = text[at..].chars().take_while(|&c| kind(c) == own);
        let after = after.take(if own == 3 { 1 } else { usize::MAX });
        let end = at + after.map(char::len_utf8).sum::<usize>();
        let place = |at| Spot::new(spot.paragraph, block.text.to_typed(at));
        (place(start), place(end))
    }
}

fn line_at(layout: &Layout<Ink>, y: f32) -> usize {
    let is_above = |line: &parley::Line<Ink>| line.metrics().block_max_coord <= y;
    layout.lines().take_while(is_above).count().min(layout.len().max(1) - 1)
}

impl Block {
    /// Where a line begins, seen from the top of the area.
    fn top(&self, index: usize, line: &parley::Line<Ink>) -> f32 {
        self.y + self.shifts.get(index).map_or(0.0, |shift| shift.1) + line.metrics().block_min_coord
    }

    fn line_height(&self, index: usize, line: &parley::Line<Ink>) -> f32 {
        let metrics = line.metrics();
        self.heights.get(index).copied().unwrap_or(metrics.block_max_coord - metrics.block_min_coord)
    }

    fn height(&self) -> f32 {
        if self.heights.is_empty() { self.layout.height() } else { self.heights.iter().sum() }
    }

    fn draw_sign(&self, canvas: &mut dyn Canvas, first: &parley::Line<Ink>, at: Transform, down: f32) {
        if let Some((x, y, size, color)) = self.dot {
            let (x, y) = (x + first.metrics().offset, y + first.metrics().baseline + down);
            if let Some(circle) = PathBuilder::from_circle(x, y, size / 2.0) {
                canvas.fill(&circle, &Paint::Solid(color), FillRule::Winding, at);
            }
        } else if let Some((bullet, sign, x)) = &self.bullet
            && let Some(own) = bullet.lines().next()
        {
            let level = first.metrics().baseline + down - own.metrics().baseline;
            draw_line(canvas, &own, sign, at.pre_translate(*x, level), Manner::default());
        }
    }

    fn mark_in(&self, index: usize) -> Option<(f32, f32)> {
        self.mark.filter(|_| index + 1 == self.layout.len())
    }

    /// Where PowerPoint, Google Slides and Canva put the letters in a line.
    fn baseline_shift(&self, index: usize, line: &parley::Line<Ink>) -> f32 {
        let metrics = line.metrics();
        let size = line.runs().map(|run| run.font_size()).fold(0.0, f32::max);
        if size == 0.0 {
            return 0.0;
        }
        let baseline = match (self.maker, self.line) {
            (Maker::Google, _) => size * GOOGLE_BASELINE,
            (Maker::Canva, Gap::Points(line)) => canva_baseline(line as f32, size, self.reach) + self.down,
            _ => {
                let (usual, below) = natural(line, &self.text.text, self.mark_in(index));
                let height = self.line_height(index, line);
                // A quarter of a line is below the baseline, unless the letters need less.
                height - if height > usual * 1.001 { height / 4.0 } else { below.min(height / 4.0) }
            }
        };
        metrics.block_min_coord + baseline - metrics.baseline
    }
}

/// How high a line is in PowerPoint at normal spacing, and how much of that is below the baseline. The
/// mark is for the end of the paragraph, if that is in this line: how far it reaches up and down.
fn natural(line: &parley::Line<Ink>, text: &str, mark: Option<(f32, f32)>) -> (f32, f32) {
    let parts = line.runs().filter_map(|run| {
        let size = run.clusters().next()?.style().brush.size;
        let (above, below) = form(&run, text);
        Some((above * size, below * size))
    });
    let (mut height, mut above, mut below) = (0.0_f32, 0.0_f32, 0.0_f32);
    for part in parts.chain(mark) {
        height = height.max(part.0 + part.1);
        (above, below) = (above.max(part.0), below.max(part.1));
    }
    // Fonts that reach up and down differently share the room that one of them has.
    (height, if height > 0.0 { height * below / (above + below) } else { 0.0 })
}

/// Where the lines below and across letters and their highlight begin, seen from the baseline, and
/// how high they are, as shares of the size of the letters. Every font has its own idea of this, but
/// what goes across Latin and Chinese letters should be one straight bar.
const UNDERLINE: (f32, f32) = (0.12, 0.06);
const GOOGLE_UNDERLINE: (f32, f32) = (0.065, 0.09);
const STRIKE: (f32, f32) = (-0.32, 0.06);
const HIGHLIGHT: (f32, f32) = (-0.95, 1.2);

/// A bar along letters.
#[derive(Clone, Copy)]
struct Bar {
    from: f32,
    to: f32,
    color: Color,
    baseline: f32,
    /// The size of the largest letters.
    size: f32,
}

/// The bars that a line needs. Those that touch each other are level. The color is `None` for
/// letters without a bar.
fn bars(line: &parley::Line<Ink>, color: impl Fn(&parley::GlyphRun<Ink>) -> Option<Color>) -> Vec<Bar> {
    let mut bars: Vec<Bar> = Vec::new();
    // Where the bars that touch each other begin.
    let mut first = None;
    for item in line.items() {
        let PositionedLayoutItem::GlyphRun(run) = item else { continue };
        let Some(color) = color(&run) else {
            first = None;
            continue;
        };
        let from = run.offset();
        let size = run.run().font_size();
        let new = Bar { from, to: from + run.advance(), color, baseline: run.baseline(), size };
        let start = *first.get_or_insert(bars.len());
        match bars[start..].last_mut() {
            Some(last) if last.color == color => last.to = new.to,
            // A tab can lie between them.
            Some(last) => {
                last.to = from;
                bars.push(new);
            }
            None => bars.push(new),
        }
        level(&mut bars[start..], new);
    }
    bars
}

/// Puts bars at the place that the largest letters need. One more bar counts for this, too.
fn level(bars: &mut [Bar], more: Bar) {
    let size = bars.iter().map(|bar| bar.size).fold(more.size, f32::max);
    let baseline = bars.iter().map(|bar| bar.baseline).fold(more.baseline, f32::max);
    bars.iter_mut().for_each(|bar| (bar.size, bar.baseline) = (size, baseline));
}

fn draw_bars(canvas: &mut dyn Canvas, bars: Vec<Bar>, (start, height): (f32, f32), at: Transform, down: f32) {
    for bar in bars {
        let (y, h) = (bar.baseline + down + start * bar.size, (height * bar.size).max(0.4));
        if let Some(path) = (Area { x: bar.from, y, w: bar.to - bar.from, h }).path() {
            canvas.fill(&path, &Paint::Solid(bar.color), FillRule::Winding, at);
        }
    }
}

/// All highlights in a line are equally high, also with other letters between them.
fn draw_highlights(canvas: &mut dyn Canvas, line: &parley::Line<Ink>, at: Transform, down: f32) {
    let mut bars = bars(line, |run| run.style().brush.highlight);
    if let Some(first) = bars.first().copied() {
        level(&mut bars, first);
        draw_bars(canvas, bars, HIGHLIGHT, at, down);
    }
}

/// How to draw a line.
#[derive(Clone, Copy)]
struct Manner {
    /// How far down the letters are moved.
    down: f32,
    /// Chinese letters stay upright in text that runs down.
    is_upright: bool,
    underline: (f32, f32),
}

impl Default for Manner {
    fn default() -> Manner {
        Manner { down: 0.0, is_upright: false, underline: UNDERLINE }
    }
}

fn draw_line(canvas: &mut dyn Canvas, line: &parley::Line<Ink>, text: &str, at: Transform, manner: Manner) {
    let Manner { down, is_upright, underline } = manner;
    let metrics = line.metrics();
    let below = bars(line, |run| run.style().brush.color.filter(|_| run.style().underline.is_some()));
    draw_bars(canvas, below, underline, at, down);
    let across = bars(line, |run| run.style().brush.color.filter(|_| run.style().strikethrough.is_some()));
    draw_bars(canvas, across, STRIKE, at, down);
    for item in line.items() {
        let PositionedLayoutItem::GlyphRun(run) = item else { continue };
        let style = run.style();
        let Some(color) = style.brush.color else { continue };
        let (x, width) = (run.offset(), run.advance());
        if let Some(link) = &style.brush.link {
            let top = metrics.block_min_coord;
            canvas.link(Area { x, y: top, w: width, h: metrics.block_max_coord - top }, link, at);
        }

        // The glyphs of a run come without the letters they stand for, so go through both.
        let mut glyphs = Vec::new();
        let mut ranges = glyph_ranges(&run);
        for glyph in run.positioned_glyphs() {
            let range = ranges.next().unwrap_or(0..0);
            let letter = text.get(range.clone()).and_then(|t| t.chars().next());
            if matches!(letter, Some('\n' | '\t' | TAB)) {
                continue;
            }
            glyphs.push(Glyph {
                id: glyph.id,
                x: glyph.x,
                y: glyph.y + down - style.brush.rise,
                advance: glyph.advance,
                range,
                is_upright: is_upright && letter.is_some_and(stays_upright),
            });
        }
        let synthesis = run.run().synthesis();
        let first = glyphs.first().and_then(|glyph| text.get(glyph.range.clone())?.chars().next());
        let coords: Vec<i16> = run.run().normalized_coords().iter().map(|c| c.to_bits()).collect();
        let axes = synthesis.variation_settings().map(|(tag, value)| (tag.to_bytes(), value));
        let axes: Vec<_> = axes.collect();
        canvas.letters(
            &Letters {
                font: run.run().font(),
                coords: &coords,
                axes: &axes,
                size: run.run().font_size(),
                color,
                fake_bold: synthesis.embolden() || style.brush.fake_bold && !first.is_some_and(is_chinese),
                hollow: style.brush.hollow,
                slant: synthesis.skew().map_or(0.0, |angle| -angle.to_radians().tan()),
                glyphs,
                text,
            },
            at,
        );
    }
}

/// The letters that each glyph of a run stands for, in the order in which they are drawn.
fn glyph_ranges<'a>(run: &parley::GlyphRun<'a, Ink>) -> impl Iterator<Item = Range<usize>> {
    let start = run.offset();
    let end = start + run.advance();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut x = None;
    for cluster in run.run().visual_clusters() {
        // Letters that are joined into one sign belong to it together.
        if cluster.is_ligature_continuation()
            && let Some(last) = ranges.last_mut()
        {
            let own = cluster.text_range();
            *last = last.start.min(own.start)..last.end.max(own.end);
        }
        let from = *x.get_or_insert_with(|| cluster.visual_offset().unwrap_or(start));
        let middle = from + cluster.advance() / 2.0;
        x = Some(from + cluster.advance());
        let is_inside = middle >= start - 0.01 && middle <= end + 0.01;
        if is_inside && cluster.style_index() == run.style_index() {
            ranges.extend(cluster.glyphs().map(|_| cluster.text_range()));
        }
    }
    ranges.into_iter()
}

fn stays_upright(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FF60}' | '\u{20000}'..='\u{3FFFF}')
        // Brackets and dashes turn with the line.
        && !matches!(c, '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301F}' | '\u{30FC}' | '\u{FF08}'
            | '\u{FF09}' | '\u{FF0D}' | '\u{FF3B}' | '\u{FF3D}' | '\u{FF5B}'..='\u{FF5E}')
}

/// The first letters decide about the space around a paragraph.
fn first_style(paragraph: &Paragraph) -> &Style {
    let first = paragraph.pieces.iter().find(|p| !p.text.is_empty());
    first.map_or(&paragraph.end, |p| &p.style)
}

/// The text as PowerPoint shrinks it, if it does. Letters get whole points, and spaces between
/// paragraphs only shrink if they are a share of the letters.
pub fn shrunk(words: &Words) -> Option<Words> {
    let Fit::Shrink { size, spacing } = words.fit else { return None };
    if words.maker != Maker::PowerPoint || size >= 1.0 && spacing >= 1.0 {
        return None;
    }
    let mut words = Words { fit: Fit::None, ..words.clone() };
    let shrink = |style: &mut Style| {
        if size < 1.0 {
            (style.size, style.spacing) = (whole(style.size * size).max(1.0), style.spacing * size);
        }
    };
    for paragraph in &mut words.paragraphs {
        paragraph.pieces.iter_mut().for_each(|piece| shrink(&mut piece.style));
        shrink(&mut paragraph.end);
        match &mut paragraph.line {
            Gap::Share(share) => *share = (*share - (1.0 - spacing)).max(0.1),
            Gap::Points(_) => {}
        }
        if let Gap::Points(points) = &mut paragraph.bullet_size {
            *points *= size;
        }
    }
    Some(words)
}

fn whole(points: f64) -> f64 {
    (points + 0.5).floor()
}

fn set_blocks(tools: &mut Tools, words: &Words, width: Option<f64>, rules: Rules) -> TextLayout {
    let (scale, less) = match words.fit {
        Fit::Shrink { size, spacing } => (size, 1.0 - spacing),
        _ => (1.0, 0.0),
    };
    let mut blocks = Vec::new();
    let mut numbers = Numbers::default();
    let (mut y, mut widest) = (0.0, 0.0_f64);
    let mut space_after = 0.0;
    let with_text = words.paragraphs.iter().find(|p| p.pieces.iter().any(|p| !p.text.is_empty()));
    let down = match (words.paragraphs.first().map(|p| p.line), with_text) {
        (Some(Gap::Points(line)), Some(paragraph)) if words.maker == Maker::Canva => {
            canva_down(line as f32, first_style(paragraph).size as f32)
        }
        _ => 0.0,
    };
    for (index, paragraph) in words.paragraphs.iter().enumerate() {
        let first = first_style(paragraph);
        let space = |gap| match (words.maker, gap) {
            (Maker::Google, _) => google_space(gap, first.size * scale),
            // PowerPoint has only whole points for this.
            (Maker::PowerPoint, Gap::Points(points)) => whole(points),
            _ => points(gap, first.size) * scale,
        };
        if index > 0 || words.has_outer_gaps {
            y += space_after + space(paragraph.before);
        }
        space_after = space(paragraph.after);
        let number = numbers.next(paragraph);
        let mut block = set_block(tools, paragraph, first, number, width, (scale, less), rules);
        (block.y, block.down) = (y as f32, down);
        y += block.height() as f64;
        let indent = block.layout.lines().next().map_or(0.0, |l| l.metrics().indent);
        let own = block.layout.lines().enumerate().map(|(i, line)| {
            let m = line.metrics();
            m.advance - m.hanging_advance + if i == 0 { indent } else { 0.0 }
        });
        widest = widest.max(own.fold(0.0, f32::max) as f64 + paragraph.left + paragraph.right);
        blocks.push(block);
    }
    if words.has_outer_gaps {
        y += space_after;
    }
    // In PowerPoint the space that a fixed height adds below the last line is not part of the text.
    if let (Maker::PowerPoint, Some(block)) = (words.maker, blocks.last())
        && let (Gap::Points(_), Some((index, line))) = (block.line, block.layout.lines().enumerate().next_back())
    {
        let (usual, below) = natural(&line, &block.text.text, block.mark_in(index));
        let height = block.line_height(index, &line);
        if height > usual {
            y -= (height / 4.0 - below) as f64;
        }
    }
    TextLayout {
        blocks,
        width: widest,
        height: y,
        kerning: rules.kerning,
        direction: Direction::Across,
        area: (0.0, 0.0),
        origin: (0.0, 0.0),
    }
}

fn set_block(
    tools: &mut Tools,
    paragraph: &Paragraph,
    first: &Style,
    number: usize,
    width: Option<f64>,
    (scale, less): (f64, f64),
    rules: Rules,
) -> Block {
    let maker = rules.maker;
    let (text, mut runs) = shown_text(paragraph);
    // The size of a line break only counts where there is nothing else in the line.
    for index in 1..if maker == Maker::PowerPoint { runs.len() } else { 0 } {
        let (range, (style, _)) = &runs[index];
        let is_alone = text.text[..range.start].ends_with('\n') || &text.text[range.clone()] != "\n";
        if !is_alone && style.size > runs[index - 1].1.0.size {
            runs[index].1 = runs[index - 1].1;
        }
    }
    // Files from Canva call every text English.
    let rules = Rules { is_traditional: maker == Maker::Canva && is_traditional(&text.text), ..rules };
    let is_google = maker == Maker::Google;
    let fixed = match paragraph.line {
        Gap::Points(points) if maker == Maker::Canva => Some(canva_line(points * scale)),
        Gap::Points(points) if maker == Maker::PowerPoint => Some(whole(points)),
        Gap::Points(points) => Some(points * scale),
        Gap::Share(_) => None,
    };
    let line = |style: &Style| match paragraph.line {
        Gap::Share(share) if is_google => {
            LineHeight::Absolute(google_line(style.size * scale, (share - less).max(0.1)) as f32)
        }
        Gap::Share(share) => {
            LineHeight::Absolute((line_height(style.size * scale) * (share - less).max(0.1)) as f32)
        }
        Gap::Points(_) => LineHeight::Absolute(fixed.unwrap_or_default() as f32),
    };
    // Bullets stand in the space that the first line leaves free.
    let mut indent = paragraph.indent;
    let bullet = bullet_text(&paragraph.bullet, number)
        .filter(|_| paragraph.pieces.iter().any(|p| !p.text.is_empty()));
    let bullet = bullet.map(|sign| {
        let style = bullet_style(paragraph, first);
        let layout = set_line(tools, &sign, &style, scale, rules);
        let needed = layout.width() as f64 + style.size * scale * 0.2;
        // Nothing begins further to the left than the text area in PowerPoint, and the text keeps its
        // distance.
        let own = if rules.maker == Maker::PowerPoint { paragraph.indent.max(-paragraph.left) } else { paragraph.indent };
        let x = paragraph.left + own;
        indent = (own + needed).max(own - paragraph.indent);
        (layout, sign, x)
    });

    let mut weights: Vec<(Range<usize>, FontWeight)> = Vec::new();
    let settings: Vec<_> = runs
        .iter()
        .map(|(range, style)| {
            let size = scale * if style.1 { 0.8 } else { 1.0 };
            let rules = Rules { kerning: rules.kerning && style.0.kerning, ..rules };
            let setting = setting(&mut tools.fonts.collection, style.0, size, rules);
            if let Some(weight) = setting.chinese_weight {
                let parts = chinese_parts(&text.text[range.clone()]).into_iter();
                weights.extend(parts.map(|part| (range.start + part.start..range.start + part.end, weight)));
            }
            (range.clone(), properties(&setting, style.0, line(style.0), scale))
        })
        .collect();
    // Every line is at least as high as the general style, so that is the smallest one.
    let least = runs.iter().filter(|(range, _)| !range.is_empty()).map(|(_, style)| style.0);
    let least = least.min_by(|a, b| a.size.total_cmp(&b.size)).unwrap_or(first);
    let base = setting(&mut tools.fonts.collection, least, scale, rules);
    let direction = if paragraph.is_rtl { BaseDirection::Rtl } else { BaseDirection::Ltr };
    let tabs: Vec<usize> = text.text.match_indices(TAB).map(|(at, _)| at).collect();
    // Some letters have another space behind them than their style says.
    let mut build = |spaces: &[(Range<usize>, f32)]| {
        let mut builder = tools.layouts.ranged_builder(&mut tools.fonts, &text.text, 1.0, false);
        for property in properties(&base, least, line(least), scale) {
            // Only letters are raised or lowered, not the line itself.
            if !matches!(property, StyleProperty::VerticalAlign(_)) {
                builder.push_default(property);
            }
        }
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        match maker {
            Maker::Google => builder.set_line_break_override(Some(&breaks_in_google)),
            Maker::Canva => builder.set_line_break_override(Some(&breaks_in_browsers)),
            Maker::PowerPoint => builder.set_line_break_override(Some(&breaks_in_powerpoint)),
        }
        for (range, properties) in &settings {
            for property in properties {
                builder.push(property.clone(), range.clone());
            }
        }
        for (range, weight) in &weights {
            builder.push(StyleProperty::FontWeight(*weight), range.clone());
        }
        for (range, space) in spaces {
            builder.push(StyleProperty::LetterSpacing(*space), range.clone());
        }
        builder.set_base_direction(direction);
        for (id, &index) in tabs.iter().enumerate() {
            builder.push_inline_box(InlineBox {
                id: id as u64,
                index,
                width: 0.0,
                height: 0.0,
                baseline: None,
                vertical_align: VerticalAlign::BASELINE,
            });
        }
        let mut layout = builder.build(&text.text);
        layout.set_text_indent(indent as f32, IndentOptions::default());
        layout
    };
    let own_space = |at: usize| {
        let style = runs.iter().find(|(range, _)| range.contains(&at)).map(|(_, style)| style.0);
        style.map_or((0.0, 0.0), |style| ((style.spacing * scale) as f32, (style.size * scale) as f32))
    };
    let pairs = if maker == Maker::Canva { squeezed(&text.text) } else { Vec::new() };
    let mut spaces: Vec<(Range<usize>, f32)> = pairs
        .into_iter()
        .map(|pair| {
            let (space, size) = own_space(pair.start);
            (pair, space - size / 2.0)
        })
        .collect();
    let mut layout = build(&spaces);
    let mut rounded = Vec::new();
    if maker == Maker::PowerPoint {
        rounded = fitted(&mut layout, &text.text, own_space, EIGHTH).0;
        if !rounded.is_empty() {
            layout = build(&rounded);
        }
    } else if layout.styles().iter().any(|style| style.brush.widths.is_some()) {
        spaces.extend(fitted(&mut layout, &text.text, own_space, None).0);
        layout = build(&spaces);
    }
    let align = match paragraph.align {
        // Which side is the start depends on the direction of the text.
        Align::Left if paragraph.is_rtl => Alignment::Right,
        Align::Left => Alignment::Left,
        Align::Center => Alignment::Center,
        Align::Right => Alignment::Right,
        Align::Justify => Alignment::Justify,
    };
    // Text boxes from Canva are just as wide as their text, but the numbers in the file are rounded.
    let more = if maker == Maker::Canva { 0.3 } else { 0.0 };
    let room = width.map(|w| (w - paragraph.left - paragraph.right + more).max(1.0) as f32);
    if !tabs.is_empty() {
        set_tabs(&mut layout, paragraph, &tabs, room);
    }
    // Signs that hang out of a line count when it is put in the middle.
    let options = AlignmentOptions { align_when_overflowing: maker == Maker::PowerPoint, ..AlignmentOptions::default() };
    let break_lines = |layout: &mut Layout<Ink>| {
        layout.set_alignment(align, options);
        match room {
            Some(room) if paragraph.hangs => break_with_signs(layout, &text.text, room),
            _ => layout.break_all_lines(room),
        }
    };
    break_lines(&mut layout);
    if let (Alignment::Justify, false, Some(room)) = (align, is_google || !tabs.is_empty(), room) {
        let more = spread(&layout, &text.text, room);
        if !more.is_empty() {
            for (place, more) in more {
                match spaces.iter_mut().find(|(pair, _)| *pair == place) {
                    Some((_, space)) => *space += more,
                    None => {
                        let own = own_space(place.start).0;
                        let word = rounded.iter().find(|(word, _)| word.contains(&place.start));
                        let here = word.map_or(own, |(_, space)| *space);
                        spaces.push((place.clone(), own + more));
                        rounded.push((place, here + more));
                    }
                }
            }
            layout = build(if maker == Maker::PowerPoint { &rounded } else { &spaces });
            break_lines(&mut layout);
        }
    }
    let x = if paragraph.is_rtl { paragraph.right } else { paragraph.left } as f32;
    let x = match align {
        Alignment::Center => x - more as f32 / 2.0,
        Alignment::Right => x - more as f32,
        _ => x,
    };
    let share = match (align, paragraph.is_rtl) {
        _ if is_google => 0.0,
        (Alignment::Center, false) => 0.5,
        (Alignment::Center, true) => -0.5,
        (Alignment::Right, false) => 1.0,
        _ => 0.0,
    };
    let last = paragraph.pieces.iter().rfind(|piece| !piece.text.is_empty()).map(|piece| &piece.style);
    let other = last.filter(|last| maker == Maker::PowerPoint && last.latin != paragraph.end.latin);
    let mark = other.and_then(|last| {
        let sample = set_line(tools, "x", &paragraph.end, 1.0, rules);
        let (above, below) = sample.lines().next()?.runs().next().map(|run| form(&run, "x"))?;
        // It is never larger than the letters before it.
        let size = last.size.min(paragraph.end.size) as f32;
        Some((above * size, below * size))
    });
    let lines = layout.len();
    let heights: Vec<f32> = match (fixed, paragraph.line) {
        (Some(height), _) => vec![height as f32; layout.len()],
        (None, Gap::Share(share)) if maker == Maker::PowerPoint => {
            // Letters of different fonts in one line do not make it higher.
            let lines = layout.lines().enumerate().map(|(index, line)| {
                let metrics = line.metrics();
                let own = natural(&line, &text.text, mark.filter(|_| index + 1 == lines)).0 * share as f32;
                if own > 0.0 { own } else { metrics.block_max_coord - metrics.block_min_coord }
            });
            lines.collect()
        }
        _ => Vec::new(),
    };
    let mut top = 0.0;
    let shifts = layout.lines().enumerate().filter(|_| share != 0.0 || !heights.is_empty());
    let shifts: Vec<(f32, f32)> = shifts
        .map(|(index, line)| {
            let down = heights.get(index).map_or(0.0, |_| top - line.metrics().block_min_coord);
            top += heights.get(index).copied().unwrap_or_default();
            let mut room = if share == 0.0 { 0.0 } else { end_spaces(&line, &text.text) };
            // Canva leaves out the space behind the last letter, too.
            if maker == Maker::Canva && !line.text_range().is_empty() {
                let last = line.text_range().end - 1;
                let style = runs.iter().find(|(range, _)| range.contains(&last)).map(|(_, style)| style.0);
                room += style.map_or(0.0, |style| style.spacing * scale) as f32;
            }
            (room * share, down)
        })
        .collect();
    let (mut shares, mut dot) = ((0.0, 0.0), None);
    if maker == Maker::Canva {
        // The chosen font counts, also for letters that it does not have.
        let (ascent, descent) = reach(tools, first, scale, rules);
        let size = (first.size * scale) as f32;
        shares = (ascent / size, descent / size);
        if bullet.as_ref().is_some_and(|(_, sign, _)| sign == "\u{2022}") {
            let (x, y, size) = canva_dot(ascent);
            dot = Some((x, y, size, paragraph.bullet_color.unwrap_or(first.color)));
        }
    }
    let bullet = bullet.map(|(bullet, sign, at)| {
        // Next to the first line, wherever that begins.
        let line = layout.lines().next().map_or(0.0, |l| l.metrics().offset - indent as f32);
        let x = match (paragraph.is_rtl, room) {
            (true, Some(room)) => room + (paragraph.left + paragraph.right) as f32 - at as f32 - bullet.width(),
            (_, _) => at as f32 - x + if align == Alignment::Left { 0.0 } else { line },
        };
        (bullet, sign, x)
    });
    Block {
        layout,
        text,
        x,
        y: 0.0,
        moved: Vec::new(),
        shifts,
        heights,
        mark,
        bullet,
        dot,
        line: paragraph.line,
        maker,
        spaces,
        room: room.map(|room| room - more as f32),
        reach: shares,
        down: 0.0,
    }
}

/// Whether a text is Chinese, with no letters that only simplified Chinese or Japanese has.
pub fn is_traditional(text: &str) -> bool {
    const SIMPLIFIED: &str = "\u{4EEC}\u{8FD9}\u{65F6}\u{8BF4}\u{56FD}\u{5BF9}\u{53D1}\u{7ECF}\u{5B66}\u{52A8}\
        \u{8FDB}\u{79CD}\u{6837}\u{957F}\u{4E1C}\u{8F66}\u{95E8}\u{95EE}\u{95F4}\u{89C1}\u{4E24}\u{8BA9}\u{8FD8}\
        \u{8FC7}\u{8FB9}\u{56FE}\u{4E66}\u{7535}\u{8BDD}\u{8BED}\u{7231}\u{4E50}\u{5F00}\u{5934}\u{4E1A}\u{4EA7}";
    let is_other = |c| SIMPLIFIED.contains(c) || matches!(c, '\u{3041}'..='\u{30FA}' | '\u{AC00}'..='\u{D7AF}');
    text.contains(is_chinese) && !text.contains(is_other)
}

/// How far the letters of a font reach above and below the baseline.
fn reach(tools: &mut Tools, style: &Style, scale: f64, rules: Rules) -> (f32, f32) {
    let sample = set_line(tools, "x", style, scale, rules);
    let run = sample.lines().next().and_then(|line| line.runs().next());
    run.map_or((0.0, 0.0), |run| (run.font_metrics().ascent, run.font_metrics().descent))
}

/// How far a line of a font reaches above and below the baseline in PowerPoint, as shares of the
/// size of the letters. Together this is the same for all fonts but one.
fn form(run: &parley::layout::Run<Ink>, text: &str) -> (f32, f32) {
    let cluster = run.clusters().next();
    let first = cluster.as_ref().and_then(|cluster| text[cluster.text_range()].chars().next());
    let known = cluster.and_then(|cluster| cluster.style().brush.widths);
    if let Some(known) = known.filter(|known| first.is_some_and(|letter| known.width(letter).is_some())) {
        let (above, below) = (known.reach.0 as f32, known.reach.1 as f32);
        return (1.2 * above / (above + below), 1.2 * below / (above + below));
    }
    let font = run.font();
    thread_local! {
        static KNOWN: RefCell<HashMap<(u64, u32), (f32, f32)>> = RefCell::default();
    }
    let read = || {
        let font = skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
        let (above, below) = match font.os2() {
            // Newer fonts say that other numbers count.
            Ok(os2) if os2.fs_selection().contains(SelectionFlags::USE_TYPO_METRICS) => {
                (os2.s_typo_ascender() as f32, -os2.s_typo_descender() as f32)
            }
            Ok(os2) => (os2.us_win_ascent() as f32, os2.us_win_descent() as f32),
            Err(_) => font.hhea().ok().map(|h| (h.ascender().to_i16() as f32, -h.descender().to_i16() as f32))?,
        };
        let mut names = font.localized_strings(StringId::FAMILY_NAME);
        let is_cambria = names.any(|name| name.chars().eq("Cambria".chars()));
        let whole = if is_cambria { font.head().ok()?.units_per_em() as f32 } else { (above + below) / 1.2 };
        (whole > 0.0).then(|| (above / whole, below / whole))
    };
    let key = (font.data.id(), font.index);
    KNOWN.with_borrow_mut(|known| *known.entry(key).or_insert_with(|| read().unwrap_or((0.96, 0.24))))
}

/// The same for [`canva_baseline`].
pub fn reach_of(style: &Style) -> (f32, f32) {
    let (ascent, descent) = with_tools(|tools| reach(tools, style, 1.0, USUAL));
    let size = style.size.max(1.0) as f32;
    (ascent / size, descent / size)
}

pub fn is_chinese(letter: char) -> bool {
    matches!(letter, '\u{2E80}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FFEF}' | '\u{20000}'..='\u{3FFFF}')
}

/// PowerPoint gives every letter a whole number of eighths of a point, which decides where lines end.
const EIGHTH: Option<f32> = Some(0.125);

/// Gives letters whole steps of width, and those of a missing font the width that they have there.
/// Returns the space behind letters that does this, one for all letters of a word, and how wide they
/// are together.
fn fitted(
    layout: &mut Layout<Ink>,
    text: &str,
    own_space: impl Fn(usize) -> (f32, f32),
    step: Option<f32>,
) -> (Vec<(Range<usize>, f32)>, f32) {
    let whole = |points: f32| step.map_or(points, |step| (points / step).round() * step);
    let mut all = 0.0;
    let mut found: Vec<(Range<usize>, f32)> = Vec::new();
    let mut add = |word: Range<usize>, more: f32, letters: usize| {
        let space = own_space(word.start).0 + more / letters.max(1) as f32;
        match found.last_mut() {
            Some((last, own)) if last.end == word.start && (*own - space).abs() < 1e-4 => last.end = word.end,
            _ => found.push((word, space)),
        }
    };
    layout.break_all_lines(None);
    for line in layout.lines() {
        for run in line.runs() {
            // The word, how much wider it has to be, and its letters. The space at its end does not come
            // closer to the next word any more.
            let (mut word, mut more, mut letters) = (0..0, 0.0, 0);
            let mut before = None;
            let mut clusters = run.clusters().peekable();
            while let Some(cluster) = clusters.next() {
                let mut range = cluster.text_range();
                let mut width = cluster.advance();
                let mut count = 1;
                // Letters that are joined into one sign have one width.
                while let Some(next) = clusters.next_if(|next| next.is_ligature_continuation()) {
                    (range.end, width, count) = (next.text_range().end, width + next.advance(), count + 1);
                }
                let Some(letter) = text[range.clone()].chars().next() else { continue };
                let kind = (is_chinese(letter), cluster.style_index());
                if before.is_some_and(|(space, last)| space || last != kind) {
                    add(std::mem::replace(&mut word, range.start..range.start), more, letters);
                    (more, letters) = (0.0, 0);
                }
                if word.is_empty() {
                    word = range.clone();
                }
                word.end = range.end;
                let own = width - own_space(range.start).0 * count as f32;
                let is_space = letter == ' ';
                // No letter comes closer to a hyphen.
                let is_apart = letter == '-' || text[range.end..].starts_with('-');
                let usual = if is_space || is_apart { usual_width(&run, &cluster) } else { None };
                let usual = usual.unwrap_or(own);
                let known = cluster.style().brush.widths.and_then(|widths| widths.width(letter));
                let known = known.map(|width| width * run.font_size());
                let needed = whole(known.unwrap_or(if is_apart { usual } else { own }));
                all += needed + width - own;
                (more, letters) = (more + needed - if is_space { usual } else { own }, letters + count);
                before = Some((is_space, kind));
            }
            if !word.is_empty() {
                add(word, more, letters);
            }
        }
    }
    found.retain(|(word, space)| (space - own_space(word.start).0).abs() > 1e-4);
    (found, all)
}

/// How wide a letter is if no other one comes closer to it.
fn usual_width(run: &parley::layout::Run<Ink>, cluster: &parley::layout::Cluster<Ink>) -> Option<f32> {
    let data = run.font();
    let font = skrifa::FontRef::from_index(data.data.data(), data.index).ok()?;
    let size = skrifa::instance::Size::new(run.font_size());
    let place: Vec<_> = run.normalized_coords().iter().map(|c| F2Dot14::from_bits(c.to_bits())).collect();
    let widths = font.glyph_metrics(size, place.as_slice());
    widths.advance_width(skrifa::GlyphId::new(cluster.glyphs().next()?.id))
}

/// Lines that fill the whole width have wider spaces. Chinese has no spaces, so there all letters
/// move apart. Returns the letters that need more space behind them, and how much. Google Slides
/// does not do this.
fn spread(layout: &Layout<Ink>, text: &str, room: f32) -> Vec<(Range<usize>, f32)> {
    let mut found = Vec::new();
    for line in layout.lines().take(layout.len().max(1) - 1) {
        let start = line.text_range().start;
        let own = &text[line.text_range()];
        if own.ends_with('\n') || !own.contains(is_chinese) {
            continue;
        }
        let own = own.trim_end_matches(' ');
        let pairs = own.char_indices().zip(own.chars().skip(1));
        let places = pairs.filter(|((_, a), b)| *a == ' ' || is_chinese(*a) || is_chinese(*b));
        let places: Vec<_> = places.map(|((at, a), _)| start + at..start + at + a.len_utf8()).collect();
        let metrics = line.metrics();
        // A bit less, so that the line does not break earlier.
        let free = room - metrics.indent - metrics.advance + metrics.hanging_advance - 0.05;
        if free > 0.0 {
            let each = free / places.len().max(1) as f32;
            found.extend(places.into_iter().map(|place| (place, each)));
        }
    }
    found
}

/// The room that spaces at the end of a line take. PowerPoint leaves them out when it puts text in
/// the middle or at the right.
fn end_spaces(line: &parley::Line<Ink>, text: &str) -> f32 {
    let range = line.text_range();
    let end = range.start + text[range].trim_end_matches([' ', '\n']).len();
    let clusters = line.runs().flat_map(|run| run.clusters().collect::<Vec<_>>());
    let spaces = clusters.filter(|cluster| cluster.text_range().start >= end);
    (spaces.map(|cluster| cluster.advance()).sum::<f32>() - line.metrics().hanging_advance).max(0.0)
}

/// Google Slides breaks addresses and words with a hyphen only where the line is full, not at their
/// signs. Between Chinese letters it breaks before some signs that others keep out of the first place.
fn breaks_in_google(place: LineBreakContext) -> Option<bool> {
    let is_inside = place.before.is_ascii_graphic() && place.after.is_ascii_graphic();
    // These can be the first in a line there.
    const SIGNS: &str = "\u{FF0C}\u{FF1B}\u{FF1A}\u{FF5E}\u{2026}\u{2014}\u{B7}}\"'%-/";
    const OPENING: &str = "\u{FF08}\u{300C}\u{300E}\u{3010}\u{300A}\u{3008}\u{3014}";
    let is_free = is_chinese(place.before) && !OPENING.contains(place.before) && SIGNS.contains(place.after);
    is_free.then_some(true).or(is_inside.then_some(false))
}

/// PowerPoint breaks Latin text only at spaces and hyphens, not in addresses.
fn breaks_in_powerpoint(place: LineBreakContext) -> Option<bool> {
    let is_inside = place.before.is_ascii_graphic() && place.after.is_ascii_graphic();
    (is_inside && place.before != '-').then_some(false)
}

/// In PowerPoint, a sign at the end of a line can be outside of its room.
fn break_with_signs(layout: &mut Layout<Ink>, text: &str, room: f32) {
    const SIGNS: &str = ",.;:!?)]}%\u{2019}\u{201D}\u{3001}\u{3002}\u{FF0C}\u{FF0E}\u{FF1A}\u{FF1B}\u{FF01}\
        \u{FF1F}\u{FF09}\u{300D}\u{300F}\u{3011}\u{300B}\u{3009}\u{3015}";
    layout.break_all_lines(Some(room));
    // How much more room each line gets.
    let mut more: Vec<f32> = Vec::new();
    while more.len() + 1 < layout.len() {
        let line = layout.lines().nth(more.len()).zip(layout.lines().nth(more.len() + 1));
        let Some((line, next)) = line else { break };
        let metrics = line.metrics();
        let mut x = metrics.indent + metrics.advance;
        let mut sign = 0.0;
        if !text[line.text_range()].ends_with('\n') {
            for cluster in next.runs().flat_map(|run| run.clusters().collect::<Vec<_>>()) {
                let mut rest = text[cluster.text_range().start..].chars();
                let (Some(letter), after) = (rest.next(), rest.next()) else { break };
                if x > room || letter == ' ' {
                    sign = 0.0;
                    break;
                }
                // Several signs in a row are outside together.
                sign = if SIGNS.contains(letter) { sign + cluster.advance() } else { 0.0 };
                if sign > 0.0 && after.is_none_or(|c| c.is_whitespace() || is_chinese(c) && !SIGNS.contains(c)) {
                    break;
                }
                x += if sign > 0.0 { 0.0 } else { cluster.advance() };
            }
        }
        more.push(sign);
        if sign > 0.0 {
            let mut lines = layout.break_lines();
            lines.state_mut().set_layout_max_advance(f32::INFINITY);
            for index in 0.. {
                let more = more.get(index).copied().unwrap_or(0.0);
                lines.state_mut().set_line_max_advance(room + more);
                if lines.break_next().is_none() {
                    break;
                }
                lines.set_prior_line_width(room);
            }
            lines.finish();
        }
    }
}

/// Browsers, and Canva with them, do not break an address behind `/`.
fn breaks_in_browsers(place: LineBreakContext) -> Option<bool> {
    (place.before == '/' && place.after.is_ascii_graphic()).then_some(false)
}

/// A single line in one style, such as a bullet.
fn set_line(tools: &mut Tools, text: &str, style: &Style, scale: f64, rules: Rules) -> Layout<Ink> {
    let setting = setting(&mut tools.fonts.collection, style, scale, rules);
    let mut builder = tools.layouts.ranged_builder(&mut tools.fonts, text, 1.0, false);
    for property in properties(&setting, style, LineHeight::MetricsRelative(1.0), scale) {
        builder.push_default(property);
    }
    let mut layout = builder.build(text);
    layout.break_all_lines(None);
    layout
}

/// Widens each tab so that the text after it begins at the next stop.
fn set_tabs(layout: &mut Layout<Ink>, paragraph: &Paragraph, tabs: &[usize], room: Option<f32>) {
    layout.set_alignment(Alignment::Left, AlignmentOptions::default());
    for index in 0..tabs.len() {
        layout.break_all_lines(room);
        let caret = |at: usize| layout.primary_caret(at).map(|(line, x)| (line.metrics().baseline, x));
        let Some((line, x)) = caret(tabs[index]) else { continue };
        let x = x as f64 + paragraph.left;
        let stops = paragraph.tabs.iter().filter(|(stop, _)| *stop > x + 0.5);
        let own = stops.min_by(|a, b| a.0.total_cmp(&b.0)).copied();
        let usual = ((x + 0.5) / paragraph.tab_size).floor() * paragraph.tab_size + paragraph.tab_size;
        // Hanging paragraphs have a stop where their other lines begin.
        let hanging = (paragraph.indent < 0.0 && x + 0.5 < paragraph.left).then_some(paragraph.left);
        let (stop, align) = own.unwrap_or((hanging.unwrap_or(usual), Align::Left));
        let mut width = stop - x;
        if align != Align::Left {
            // The text up to the next tab ends at the stop, or has its middle there.
            let end = tabs.get(index + 1).copied().unwrap_or(layout.text_len());
            let start = tabs[index] + TAB.len_utf8();
            if let (Some((_, from)), Some((below, to))) = (caret(start), caret(end))
                && below == line
            {
                let text = (to - from) as f64;
                width -= if align == Align::Center { text / 2.0 } else { text };
            }
        }
        layout.edit_inline_box(index, |tab| tab.width = width.max(1.0) as f32);
    }
}

/// The text of a paragraph as it is drawn, and the styles of its parts. The second value of a
/// style is true for letters that stand in for small ones, in small capitals.
#[expect(clippy::type_complexity, reason = "only used once")]
fn shown_text(paragraph: &Paragraph) -> (Shown, Vec<(Range<usize>, (&Style, bool))>) {
    let is_plain = |p: &crate::words::Piece| p.style.caps == Caps::None && !p.text.contains('\t');
    let mut text = String::new();
    let mut runs: Vec<(Range<usize>, (&Style, bool))> = Vec::new();
    if paragraph.pieces.iter().all(is_plain) {
        for piece in &paragraph.pieces {
            let start = text.len();
            text.push_str(&piece.text);
            runs.push((start..text.len(), (&piece.style, false)));
        }
        return (Shown { text, places: Vec::new() }, runs);
    }
    let mut places = Vec::new();
    let mut typed = 0;
    for piece in &paragraph.pieces {
        for c in piece.text.chars() {
            places.push((typed, text.len()));
            let start = text.len();
            let is_small = piece.style.caps == Caps::Small && c.is_lowercase();
            match c {
                '\t' => text.push(TAB),
                c if piece.style.caps != Caps::None => text.extend(c.to_uppercase()),
                c => text.push(c),
            }
            typed += c.len_utf8();
            let style = (&piece.style, is_small);
            match runs.last_mut() {
                Some((range, last)) if std::ptr::eq(last.0, style.0) && last.1 == style.1 => {
                    range.end = text.len();
                }
                _ => runs.push((start..text.len(), style)),
            }
        }
    }
    places.push((typed, text.len()));
    (Shown { text, places }, runs)
}

/// Counts numbered paragraphs, separately for each level.
#[derive(Default)]
struct Numbers {
    counts: [Option<(String, usize)>; 9],
}

impl Numbers {
    fn next(&mut self, paragraph: &Paragraph) -> usize {
        // Empty paragraphs show no number, and do not take one either.
        if paragraph.pieces.iter().all(|p| p.text.is_empty()) {
            return 0;
        }
        for deeper in &mut self.counts[paragraph.level + 1..] {
            *deeper = None;
        }
        let count = &mut self.counts[paragraph.level];
        let Bullet::Number(kind, start) = &paragraph.bullet else {
            *count = None;
            return 0;
        };
        let number = match count {
            Some((last, number)) if last == kind => *number + 1,
            _ => *start,
        };
        *count = Some((kind.clone(), number));
        number
    }
}

/// What the bullet of a paragraph looks like, whose first letters have the other style.
pub fn bullet_style(paragraph: &Paragraph, first: &Style) -> Style {
    Style {
        size: match paragraph.bullet_size {
            Gap::Share(share) => first.size * share.clamp(0.25, 4.0),
            Gap::Points(points) => points,
        },
        color: paragraph.bullet_color.unwrap_or(first.color),
        latin: paragraph.bullet_font.clone().or_else(|| first.latin.clone()),
        underline: false,
        strike: false,
        highlight: None,
        link: None,
        shift: 0.0,
        spacing: 0.0,
        ..first.clone()
    }
}

fn bullet_text(bullet: &Bullet, number: usize) -> Option<String> {
    match bullet {
        Bullet::None => None,
        Bullet::Sign(sign) => Some(sign.clone()),
        Bullet::Number(kind, _) => Some(number_text(kind, number)),
    }
}

/// Writes a number in one of the ways that PowerPoint has names for.
fn number_text(kind: &str, number: usize) -> String {
    let ends = [("ParenBoth", "(", ")"), ("ParenR", "", ")"), ("Period", "", "."), ("Plain", "", "")];
    let (form, before, after) = ends
        .iter()
        .find_map(|(end, before, after)| Some((kind.strip_suffix(end)?, *before, *after)))
        .unwrap_or((kind, "", ""));
    let digits = |zero: char, number: usize| -> String {
        let digit = |c: char| char::from_u32(zero as u32 + c as u32 - '0' as u32).unwrap_or(c);
        number.to_string().chars().map(digit).collect()
    };
    let number = match form {
        "alphaLc" => letters(number).to_lowercase(),
        "alphaUc" => letters(number),
        "romanLc" => roman(number).to_lowercase(),
        "romanUc" => roman(number),
        "arabicDb" => digits('\u{FF10}', number),
        "ea1Cht" | "ea1Chs" | "ea1JpnKor" => chinese(number),
        "circleNumDb" | "circleNumWdWhite" if number <= 20 => {
            char::from_u32(0x2460 + number as u32 - 1).unwrap_or('?').to_string()
        }
        "circleNumWdBlack" if number <= 10 => {
            char::from_u32(0x2776 + number as u32 - 1).unwrap_or('?').to_string()
        }
        _ => number.to_string(),
    };
    format!("{before}{number}{after}")
}

/// A to Z, and then AA, BB and so on.
fn letters(number: usize) -> String {
    let index = number.max(1) - 1;
    let letter = (b'A' + (index % 26) as u8) as char;
    std::iter::repeat_n(letter, (index / 26 + 1).min(20)).collect()
}

fn roman(mut number: usize) -> String {
    const PARTS: [(usize, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"),
        (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut text = String::new();
    number = number.min(9999);
    for (value, sign) in PARTS {
        while number >= value {
            text.push_str(sign);
            number -= value;
        }
    }
    text
}

fn chinese(number: usize) -> String {
    const DIGITS: [char; 10] = [
        '\u{3007}', '\u{4E00}', '\u{4E8C}', '\u{4E09}', '\u{56DB}', '\u{4E94}', '\u{516D}',
        '\u{4E03}', '\u{516B}', '\u{4E5D}',
    ];
    let ten = '\u{5341}';
    match number {
        0..10 => DIGITS[number].to_string(),
        10..100 => {
            let mut text = String::new();
            if number >= 20 {
                text.push(DIGITS[number / 10]);
            }
            text.push(ten);
            if !number.is_multiple_of(10) {
                text.push(DIGITS[number % 10]);
            }
            text
        }
        _ => number.to_string().bytes().map(|d| DIGITS[(d - b'0') as usize]).collect(),
    }
}

/// A short text in one style, such as the name of an axis. Places are in points.
pub struct Label {
    layout: Layout<Ink>,
    text: String,
}

impl Label {
    pub fn new(text: &str, style: &Style) -> Label {
        let layout = with_tools(|tools| set_line(tools, text, style, 1.0, USUAL));
        Label { layout, text: text.to_owned() }
    }

    pub fn width(&self) -> f32 {
        self.layout.width()
    }

    pub fn height(&self) -> f32 {
        self.layout.height()
    }

    /// Draws it with its top left corner at the origin.
    pub fn draw(&self, canvas: &mut dyn Canvas, at: Transform) {
        for line in self.layout.lines() {
            draw_line(canvas, &line, &self.text, at, Manner::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_signs_share_a_gap_in_canva() {
        // Two titles in brackets, and a comma after a closing bracket.
        let text = "\u{300A}\u{4E2D}\u{300B}\u{3008}\u{4E2D}\u{3009}\u{3001}a\u{3002}";
        assert_eq!(squeezed(text), [6..9, 15..18]);
        assert_eq!(squeezed("(a) (b), c."), []);
        // Less than a whole pixel is left out, but not what is only a rounded number.
        assert_eq!((canva_line(50.4), canva_line(50.249)), (50.25, 50.25));
    }
    use crate::words::Piece;

    #[test]
    fn large_letters_only_make_their_own_line_higher() {
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let mut words = scene.shapes.iter().find_map(|s| s.words.clone()).unwrap();
        let mut height = |texts: &[(&str, f64)]| {
            let paragraph = &mut words.paragraphs[0];
            let piece = |(text, size): &(&str, f64)| {
                let style = Style { size: *size, ..paragraph.end.clone() };
                Piece { text: (*text).to_owned(), style }
            };
            paragraph.pieces = texts.iter().map(piece).collect();
            TextLayout::new(&words, 800.0, 400.0).height
        };
        let (large, small) = (height(&[("A", 100.0)]), height(&[("b", 10.0)]));
        let both = height(&[("A", 100.0), ("\nb", 10.0)]);
        assert!((both - large - small).abs() < 1.0, "{both} is not {large} and {small}");
    }

    #[test]
    fn fixed_lines_have_the_same_height_for_all_letters() {
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let mut words = scene.shapes.iter().find_map(|s| s.words.clone()).unwrap();
        (words.insets, words.anchor) = ([0.0; 4], crate::words::Anchor::Top);
        let paragraph = &mut words.paragraphs[0];
        paragraph.line = Gap::Points(30.0);
        let style = |size: f64| Style { size, ..paragraph.end.clone() };
        let piece = |text: &str, size: f64| Piece { text: text.to_owned(), style: style(size) };
        paragraph.pieces = vec![piece("large ", 24.0), piece("small\n", 9.0), piece("large", 24.0)];
        let layout = TextLayout::new(&words, 800.0, 400.0);
        let lines: Vec<(f64, f64)> = layout.baselines(0).collect();
        // The space that is only there because of the height does not count below the last line.
        assert!(lines.len() == 2 && (57.0..60.0).contains(&layout.height), "{lines:?} {}", layout.height);
        assert!((lines[1].0 - lines[0].0 - 30.0).abs() < 0.01 && lines[0].1 == 30.0, "{lines:?}");
    }

    #[test]
    fn the_cursor_goes_letter_by_letter_across_lines() {
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let mut words = scene.shapes.iter().find_map(|s| s.words.clone()).unwrap();
        let chinese = "\u{4E2D}\u{6587}\u{6BB5}\u{843D}".repeat(12);
        let latin = "some words that need several lines ".repeat(4);
        let caps = Style { caps: crate::words::Caps::All, ..words.paragraphs[0].end.clone() };
        let first = words.paragraphs[0].clone();
        words.paragraphs = [("before", false), (&chinese, false), (&latin, false), (&latin, true), ("stra\u{DF}e", true)]
            .map(|(text, is_caps)| {
                let style = if is_caps { caps.clone() } else { first.end.clone() };
                crate::words::Paragraph { pieces: vec![Piece { text: text.to_owned(), style }], ..first.clone() }
            })
            .to_vec();
        let layout = TextLayout::new(&words, 500.0, 400.0);
        assert!(layout.breaks().iter().filter(|lines| lines.len() > 1).count() >= 3);
        let places = |p: usize| {
            let text = words.paragraphs[p].text();
            let mut all: Vec<Spot> = text.char_indices().map(|(at, _)| Spot::new(p, at)).collect();
            all.push(Spot::new(p, text.len()));
            all
        };
        let all: Vec<Spot> = (0..words.paragraphs.len()).flat_map(places).collect();
        for pair in all.windows(2) {
            assert_eq!(layout.step(pair[1], Step::Left), pair[0], "left of {:?}", pair[1]);
            assert_eq!(layout.step(pair[0], Step::Right), pair[1], "right of {:?}", pair[0]);
            assert_eq!(layout.reach_of_key(pair[1], Step::Left), pair[0], "before {:?}", pair[1]);
            assert_eq!(layout.reach_of_key(pair[0], Step::Right), pair[1], "behind {:?}", pair[0]);
        }
        for &spot in &all {
            for step in [Step::LineStart, Step::LineEnd, Step::Up, Step::Down, Step::WordLeft, Step::WordRight] {
                let to = layout.step(spot, step);
                let is_near = to.paragraph == spot.paragraph
                    || matches!(step, Step::Up | Step::WordLeft) && to.paragraph + 1 == spot.paragraph
                    || matches!(step, Step::Down | Step::WordRight) && to.paragraph == spot.paragraph + 1;
                assert!(is_near, "{step:?} of {spot:?} is {to:?}");
                let is_at_edge = spot.at == 0 || spot.at == words.paragraphs[spot.paragraph].text().len();
                let is_word = matches!(step, Step::WordLeft | Step::WordRight);
                assert!(!is_word || is_at_edge || to.paragraph == spot.paragraph, "{step:?} of {spot:?} is {to:?}");
            }
        }
    }

    #[test]
    fn spaces_at_the_end_do_not_move_a_line() {
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let mut words = scene.shapes.iter().find_map(|s| s.words.clone()).unwrap();
        let mut start = |align: Align, text: &str| {
            let paragraph = &mut words.paragraphs[0];
            paragraph.align = align;
            paragraph.pieces = vec![Piece { text: text.to_owned(), style: paragraph.end.clone() }];
            TextLayout::new(&words, 800.0, 400.0).cursor(Spot::new(0, 0)).unwrap()[0].0
        };
        for align in [Align::Left, Align::Center, Align::Right] {
            let (plain, spaces) = (start(align, "HAPPY\nyou"), start(align, "HAPPY  \nyou"));
            assert!((plain - spaces).abs() < 0.1, "{align:?}: {spaces} is not {plain}");
        }
        assert!(start(Align::Left, "HAPPY") < start(Align::Center, "HAPPY") - 50.0);
    }

    #[test]
    fn google_and_browsers_break_lines_at_other_signs() {
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let mut words = scene.shapes.iter().find_map(|s| s.words.clone()).unwrap();
        (words.insets, words.wraps) = ([0.0; 4], true);
        // The first line of a text in a box that is only a bit too narrow for all of it.
        let mut first = |maker: Maker, text: &str| {
            let paragraph = &mut words.paragraphs[0];
            (paragraph.align, paragraph.left, paragraph.indent) = (Align::Left, 0.0, 0.0);
            let style = Style { size: 20.0, ..paragraph.end.clone() };
            let room = width(text, &style, true) - 1.0;
            paragraph.pieces = vec![Piece { text: text.to_owned(), style }];
            words.maker = maker;
            let ends = TextLayout::new(&words, room, 400.0).ends(0);
            assert_eq!(ends.len(), 2, "{text}");
            text[..ends[0].0].to_owned()
        };
        assert_eq!(first(Maker::PowerPoint, "is well-known"), "is well-");
        assert_eq!(first(Maker::Google, "is well-known"), "is ");
        assert_eq!(first(Maker::Canva, "at one.org/two"), "at ");
        // Two Chinese letters and a comma, which most programs do not put first in a line.
        let text = "\u{4E2D}\u{4E2D}\u{FF0C}";
        assert_eq!(first(Maker::PowerPoint, text), "\u{4E2D}");
        assert_eq!(first(Maker::Google, text), "\u{4E2D}\u{4E2D}");
        // But not a full stop.
        assert_eq!(first(Maker::Google, "\u{4E2D}\u{4E2D}\u{3002}"), "\u{4E2D}");
    }

    #[test]
    fn names_of_fonts_tell_their_weight() {
        assert!(has_font("Selawik Semibold") && has_font("Source Sans Pro Black"));
        let look = crate::blank::new(&crate::blank::DESIGNS[0]);
        let scene = look.scene(0);
        let style = scene.shapes.iter().find_map(|s| s.words.as_ref()).unwrap().paragraphs[0].end.clone();
        let width = |font: &str, bold: bool| {
            let style = Style { latin: Some(font.to_owned()), bold, size: 40.0, ..style.clone() };
            Label::new("Hamburg", &style).width()
        };
        for (plain, heavy) in [
            ("Selawik", "Selawik Semibold"),
            ("Source Sans Pro", "Source Sans Pro Black"),
            // Another font is shown for one that is missing, but one that is as heavy.
            ("Quite Unknown", "Quite Unknown Black"),
        ] {
            assert!(width(heavy, false) > width(plain, false) + 1.0, "{heavy} is not heavy");
        }
        assert_eq!(width("Source Sans Pro Black", true), width("Source Sans Pro Black", false));
    }
}
