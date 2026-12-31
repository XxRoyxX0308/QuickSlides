//! Colors, and the theme colors that a presentation refers to by name.

use crate::xml::Element;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    /// From 0 for invisible to 1.
    pub a: f32,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 1.0 }
    }

    /// Reads `FF8000`.
    pub fn from_hex(hex: &str) -> Option<Color> {
        let hex = hex.trim().trim_start_matches('#');
        let value = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6)?;
        Some(Color::rgb((value >> 16) as u8, (value >> 8) as u8, value as u8))
    }

    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn is_light(self) -> bool {
        self.r as f32 * 0.3 + self.g as f32 * 0.59 + self.b as f32 * 0.11 > 150.0
    }

    /// The same as [`Self::mix`], but the way of PowerPoint, which is brighter.
    pub fn blend(self, other: Color, share: f32) -> Color {
        let (from, to) = (self.channels(), other.channels());
        let share = f64::from(share);
        let part = |i: usize| {
            let more = if to[i] > from[i] { share } else { 1.0 - share };
            from[i].min(to[i]) + (to[i] - from[i]).abs() * from_linear(more)
        };
        Color { a: self.a + (other.a - self.a) * share as f32, ..self.with_channels([part(0), part(1), part(2)]) }
    }

    /// Between this color and another one.
    pub fn mix(self, other: Color, share: f32) -> Color {
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * share).round() as u8;
        Color {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
            a: self.a + (other.a - self.a) * share,
        }
    }

    fn channels(self) -> [f64; 3] {
        [self.r, self.g, self.b].map(|c| c as f64 / 255.0)
    }

    fn with_channels(self, channels: [f64; 3]) -> Color {
        let [r, g, b] = channels.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        Color { r, g, b, a: self.a }
    }

    /// Hue, saturation and lightness, each from 0 to 1.
    pub fn hsl(self) -> [f64; 3] {
        let [r, g, b] = self.channels();
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let (light, range) = ((max + min) / 2.0, max - min);
        if range == 0.0 {
            return [0.0, 0.0, light];
        }
        let saturation = range / (1.0 - (2.0 * light - 1.0).abs());
        let hue = if max == r {
            ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        [hue / 6.0, saturation, light]
    }

    pub fn with_hsl(self, [hue, saturation, light]: [f64; 3]) -> Color {
        let (saturation, light) = (saturation.clamp(0.0, 1.0), light.clamp(0.0, 1.0));
        let hue = hue.rem_euclid(1.0) * 6.0;
        let range = (1.0 - (2.0 * light - 1.0).abs()) * saturation;
        let middle = range * (1.0 - (hue % 2.0 - 1.0).abs());
        let base = light - range / 2.0;
        let (r, g, b) = match hue as u32 {
            0 => (range, middle, 0.0),
            1 => (middle, range, 0.0),
            2 => (0.0, range, middle),
            3 => (0.0, middle, range),
            4 => (middle, 0.0, range),
            _ => (range, 0.0, middle),
        };
        self.with_channels([r + base, g + base, b + base])
    }
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(c: f64) -> f64 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Reads `50000` and `50%` as 0.5.
pub fn share(value: &str) -> Option<f64> {
    let value = value.trim();
    let number = match value.strip_suffix('%') {
        Some(percent) => percent.parse::<f64>().ok()? / 100.0,
        None => value.parse::<f64>().ok()? / 100_000.0,
    };
    number.is_finite().then_some(number)
}

/// The twelve colors of a theme, and which of them stand for text and background.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    colors: HashMap<String, Color>,
    roles: HashMap<String, String>,
    /// What `phClr` stands for, in the styles of a theme.
    pub placeholder: Option<Color>,
}

impl Palette {
    pub fn new(theme: Option<&Element>) -> Palette {
        let mut palette = Palette::default();
        let scheme = theme.and_then(|t| t.at(&["a:themeElements", "a:clrScheme"]));
        for entry in scheme.into_iter().flat_map(Element::elements) {
            if let Some(color) = palette.color_in(entry) {
                palette.colors.insert(entry.local().to_owned(), color);
            }
        }
        for (role, name) in [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")] {
            palette.roles.insert(role.to_owned(), name.to_owned());
        }
        palette
    }

    /// Takes the roles from a `clrMap` or `overrideClrMapping`.
    pub fn use_roles(&mut self, map: &Element) {
        self.roles.extend(map.attrs.iter().cloned());
    }

    pub fn with_placeholder(&self, color: Option<Color>) -> Palette {
        Palette { placeholder: color, ..self.clone() }
    }

    /// Which color of the theme stands for text or something else.
    pub fn role<'a>(&'a self, name: &'a str) -> &'a str {
        self.roles.get(name).map_or(name, String::as_str)
    }

    /// A theme color, such as `accent1` or `tx1`.
    pub fn named(&self, name: &str) -> Option<Color> {
        if name == "phClr" {
            return self.placeholder;
        }
        self.colors.get(self.role(name)).copied()
    }

    /// The first color inside an element such as `a:solidFill`.
    pub fn color_in(&self, parent: &Element) -> Option<Color> {
        parent.elements().find_map(|e| self.color(e))
    }

    /// Reads a color such as `a:srgbClr` or `a:schemeClr`.
    pub fn color(&self, e: &Element) -> Option<Color> {
        let value = e.attr("val").unwrap_or_default();
        let color = match e.local() {
            "srgbClr" => Color::from_hex(value)?,
            "schemeClr" => self.named(value)?,
            "sysClr" => match e.attr("lastClr").and_then(Color::from_hex) {
                Some(color) => color,
                None if value.eq_ignore_ascii_case("window") => Color::WHITE,
                None => Color::BLACK,
            },
            "prstClr" => preset(value)?,
            "scrgbClr" => {
                let part = |name| e.attr(name).and_then(share).map_or(0.0, from_linear);
                Color::BLACK.with_channels([part("r"), part("g"), part("b")])
            }
            "hslClr" => {
                let hue = e.number("hue").unwrap_or(0.0) / 21_600_000.0;
                let part = |name| e.attr(name).and_then(share).unwrap_or(0.0);
                Color::BLACK.with_hsl([hue, part("sat"), part("lum")])
            }
            _ => return None,
        };
        Some(e.elements().fold(color, adjust))
    }
}

/// Changes a color as asked for by an element such as `a:lumMod`.
fn adjust(color: Color, change: &Element) -> Color {
    let value = change.attr("val").and_then(share).unwrap_or(0.0);
    let hsl = |edit: &dyn Fn(&mut [f64; 3])| {
        let mut parts = color.hsl();
        edit(&mut parts);
        color.with_hsl(parts)
    };
    let linear = |edit: &dyn Fn(f64) -> f64| {
        color.with_channels(color.channels().map(|c| from_linear(edit(to_linear(c)))))
    };
    match change.local() {
        "lumMod" => hsl(&|p| p[2] *= value),
        "lumOff" => hsl(&|p| p[2] = (p[2] + value).clamp(0.0, 1.0)),
        "lum" => hsl(&|p| p[2] = value),
        "satMod" => hsl(&|p| p[1] *= value),
        "satOff" => hsl(&|p| p[1] += value),
        "sat" => hsl(&|p| p[1] = value),
        "hueMod" => hsl(&|p| p[0] *= value),
        // Hues are written as angles, in 60000ths of a degree.
        "hueOff" => hsl(&|p| p[0] += value * 100_000.0 / 21_600_000.0),
        "hue" => hsl(&|p| p[0] = value * 100_000.0 / 21_600_000.0),
        "comp" => hsl(&|p| p[0] += 0.5),
        "tint" => linear(&|c| c * value + 1.0 - value),
        "shade" => linear(&|c| c * value),
        "inv" => linear(&|c| 1.0 - c),
        "gray" => {
            let [r, g, b] = color.channels();
            color.with_channels([r * 0.3 + g * 0.59 + b * 0.11; 3])
        }
        "alpha" => Color { a: value.clamp(0.0, 1.0) as f32, ..color },
        "alphaMod" => Color { a: (color.a * value as f32).clamp(0.0, 1.0), ..color },
        "alphaOff" => Color { a: (color.a + value as f32).clamp(0.0, 1.0), ..color },
        _ => color,
    }
}

/// The color names of web pages, some of them shortened.
pub fn preset(name: &str) -> Option<Color> {
    let name = name.to_ascii_lowercase();
    let long = [("dk", "dark"), ("lt", "light"), ("med", "medium")]
        .iter()
        .find_map(|(short, long)| Some(format!("{long}{}", name.strip_prefix(short)?)))
        .filter(|_| !name.starts_with("medium"));
    let name = long.unwrap_or(name).replace("grey", "gray");
    let mut words = NAMES.split_whitespace();
    while let (Some(word), Some(hex)) = (words.next(), words.next()) {
        if word == name {
            return Color::from_hex(hex);
        }
    }
    None
}

const NAMES: &str = "
aliceblue F0F8FF antiquewhite FAEBD7 aqua 00FFFF aquamarine 7FFFD4 azure F0FFFF beige F5F5DC
bisque FFE4C4 black 000000 blanchedalmond FFEBCD blue 0000FF blueviolet 8A2BE2 brown A52A2A
burlywood DEB887 cadetblue 5F9EA0 chartreuse 7FFF00 chocolate D2691E coral FF7F50
cornflowerblue 6495ED cornsilk FFF8DC crimson DC143C cyan 00FFFF darkblue 00008B darkcyan 008B8B
darkgoldenrod B8860B darkgray A9A9A9 darkgreen 006400 darkkhaki BDB76B darkmagenta 8B008B
darkolivegreen 556B2F darkorange FF8C00 darkorchid 9932CC darkred 8B0000 darksalmon E9967A
darkseagreen 8FBC8F darkslateblue 483D8B darkslategray 2F4F4F darkturquoise 00CED1
darkviolet 9400D3 deeppink FF1493 deepskyblue 00BFFF dimgray 696969 dodgerblue 1E90FF
firebrick B22222 floralwhite FFFAF0 forestgreen 228B22 fuchsia FF00FF gainsboro DCDCDC
ghostwhite F8F8FF gold FFD700 goldenrod DAA520 gray 808080 green 008000 greenyellow ADFF2F
honeydew F0FFF0 hotpink FF69B4 indianred CD5C5C indigo 4B0082 ivory FFFFF0 khaki F0E68C
lavender E6E6FA lavenderblush FFF0F5 lawngreen 7CFC00 lemonchiffon FFFACD lightblue ADD8E6
lightcoral F08080 lightcyan E0FFFF lightgoldenrodyellow FAFAD2 lightgray D3D3D3 lightgreen 90EE90
lightpink FFB6C1 lightsalmon FFA07A lightseagreen 20B2AA lightskyblue 87CEFA lightslategray 778899
lightsteelblue B0C4DE lightyellow FFFFE0 lime 00FF00 limegreen 32CD32 linen FAF0E6 magenta FF00FF
maroon 800000 mediumaquamarine 66CDAA mediumblue 0000CD mediumorchid BA55D3 mediumpurple 9370DB
mediumseagreen 3CB371 mediumslateblue 7B68EE mediumspringgreen 00FA9A mediumturquoise 48D1CC
mediumvioletred C71585 midnightblue 191970 mintcream F5FFFA mistyrose FFE4E1 moccasin FFE4B5
navajowhite FFDEAD navy 000080 oldlace FDF5E6 olive 808000 olivedrab 6B8E23 orange FFA500
orangered FF4500 orchid DA70D6 palegoldenrod EEE8AA palegreen 98FB98 paleturquoise AFEEEE
palevioletred DB7093 papayawhip FFEFD5 peachpuff FFDAB9 peru CD853F pink FFC0CB plum DDA0DD
powderblue B0E0E6 purple 800080 red FF0000 rosybrown BC8F8F royalblue 4169E1 saddlebrown 8B4513
salmon FA8072 sandybrown F4A460 seagreen 2E8B57 seashell FFF5EE sienna A0522D silver C0C0C0
skyblue 87CEEB slateblue 6A5ACD slategray 708090 snow FFFAFA springgreen 00FF7F steelblue 4682B4
tan D2B48C teal 008080 thistle D8BFD8 tomato FF6347 turquoise 40E0D0 violet EE82EE wheat F5DEB3
white FFFFFF whitesmoke F5F5F5 yellow FFFF00 yellowgreen 9ACD32";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::build;

    #[test]
    fn hsl_and_back() {
        for hex in ["000000", "FFFFFF", "4472C4", "ED7D31", "70AD47", "FF0001", "123456"] {
            let color = Color::from_hex(hex).unwrap();
            assert_eq!(color.with_hsl(color.hsl()).hex(), hex);
        }
    }

    #[test]
    fn theme_colors_with_changes() {
        let theme = build(
            r#"<a:theme><a:themeElements><a:clrScheme><a:dk1><a:sysClr val="windowText"/></a:dk1>
            <a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#,
        );
        let palette = Palette::new(Some(&theme));
        let read = |xml: &str| palette.color(&build(xml)).unwrap();
        assert_eq!(read(r#"<a:schemeClr val="tx1"/>"#), Color::BLACK);
        // PowerPoint calls this one "Blue, Accent 1, Darker 25%", and shows 2F5597.
        let dark = r#"<a:schemeClr val="accent1"><a:lumMod val="75000"/></a:schemeClr>"#;
        assert_eq!(read(dark).hex(), "2F5597");
        // And this one "Lighter 80%", DAE3F3.
        let light = r#"<a:schemeClr val="accent1"><a:lumMod val="20000"/><a:lumOff val="80000"/></a:schemeClr>"#;
        assert_eq!(read(light).hex(), "DAE3F3");
        assert_eq!(read(r#"<a:prstClr val="ltGray"><a:alpha val="50%"/></a:prstClr>"#).a, 0.5);
        assert_eq!(read(r#"<a:prstClr val="medAquamarine"/>"#).hex(), "66CDAA");
    }
}
