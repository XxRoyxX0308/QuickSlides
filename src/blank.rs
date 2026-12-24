//! New presentations. Everything a presentation needs is written here, so there is no
//! template file.

use crate::deck::Deck;
use crate::package::Package;
use crate::xml::{Element, NS_A, NS_P, NS_R, build, escaped};

/// Colors and letters for a new presentation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Design {
    /// The name inside the file.
    pub name: &'static str,
    /// Paper and ink.
    pub light: &'static str,
    pub dark: &'static str,
    /// A quiet pair of the same kind.
    pub light2: &'static str,
    pub dark2: &'static str,
    pub accents: [&'static str; 6],
    /// Light text on dark slides.
    pub is_dark: bool,
    /// The background of slides with a title only, as the name of a theme color.
    cover: &'static str,
    cover_ink: &'static str,
    heading_font: &'static str,
    text_font: &'static str,
}

pub const DESIGNS: [Design; 6] = [
    Design {
        name: "White",
        light: "FFFFFF", dark: "1B1D22", light2: "EEF1F5", dark2: "3D4654",
        accents: ["2563C9", "E4572E", "17A398", "F2A20C", "7A4FBF", "5C6B7F"],
        is_dark: false, cover: "lt1", cover_ink: "dk1",
        heading_font: "Calibri", text_font: "Calibri",
    },
    Design {
        name: "Slate",
        light: "FFFFFF", dark: "20242C", light2: "D9DEE6", dark2: "2F3644",
        accents: ["6EA8FE", "FFB454", "7BD88F", "FF7A90", "C099FF", "5CD0D6"],
        is_dark: true, cover: "dk2", cover_ink: "lt1",
        heading_font: "Calibri", text_font: "Calibri",
    },
    Design {
        name: "Harbor",
        light: "FFFFFF", dark: "12263A", light2: "E6F0F5", dark2: "0B4F6C",
        accents: ["0B7A9E", "F26B5E", "F4B942", "2C9C7D", "7D5BA6", "517C94"],
        is_dark: false, cover: "dk2", cover_ink: "lt1",
        heading_font: "Trebuchet MS", text_font: "Calibri",
    },
    Design {
        name: "Orchard",
        light: "FFFFFF", dark: "1F2A1E", light2: "EAF2E3", dark2: "2F5D3A",
        accents: ["3E8E4F", "D9412F", "EFA92B", "2D7F9D", "8C5A9E", "6F7F5C"],
        is_dark: false, cover: "dk2", cover_ink: "lt1",
        heading_font: "Georgia", text_font: "Calibri",
    },
    Design {
        name: "Brick",
        light: "FFFFFF", dark: "2B1B1A", light2: "F6E9E6", dark2: "8E2F25",
        accents: ["C0432F", "2E6F95", "E0A030", "4B8B6A", "86548A", "8A6F66"],
        is_dark: false, cover: "accent1", cover_ink: "lt1",
        heading_font: "Georgia", text_font: "Calibri",
    },
    Design {
        name: "Midnight",
        light: "FFFFFF", dark: "0C0F14", light2: "C9D2DE", dark2: "1A2130",
        accents: ["FFD23F", "3BCEAC", "EE4266", "4D9DE0", "B388EB", "8A96A8"],
        is_dark: true, cover: "dk1", cover_ink: "accent1",
        heading_font: "Trebuchet MS", text_font: "Trebuchet MS",
    },
];

/// The font for Chinese, Japanese and Korean letters.
const ASIAN_FONT: &str = "Microsoft JhengHei";
pub const MAIN: &str = "ppt/presentation.xml";
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";

pub fn office(kind: &str) -> String {
    format!("application/vnd.openxmlformats-officedocument.{kind}+xml")
}

pub fn part(name: &str, inside: &str, more: &str) -> Element {
    build(&format!(
        r#"<{name} xmlns:a="{NS_A}" xmlns:r="{NS_R}" xmlns:p="{NS_P}"{more}>{inside}</{name}>"#
    ))
}

/// A presentation with the design and one title slide.
pub fn new(design: &Design) -> Deck {
    let mut deck = without_slides(design, (12_192_000, 6_858_000));
    let layout = deck.layouts(None).first().map(|l| l.0.clone()).unwrap_or_default();
    deck.add_slide(None, &layout);
    deck
}

/// A presentation without any slides, of a size in the unit of files.
pub fn without_slides(design: &Design, size: (i64, i64)) -> Deck {
    let style = levels(&|level| {
        format!(
            r#"<a:lvl{level}pPr marL="{}" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:defRPr sz="1800" kern="1200">{TEXT_FILL}</a:defRPr></a:lvl{level}pPr>"#,
            (level - 1) * 457_200
        )
    });
    let mut package = without_masters(size, &style);
    let id = package.relate(MAIN, "slideMaster", MASTER);
    if let Some(list) = package.xml_mut(MAIN).and_then(|m| m.child_mut("p:sldMasterIdLst")) {
        list.push(Element::new("p:sldMasterId").with("id", 2_147_483_648u32).with("r:id", id));
    }

    package.insert_xml("ppt/theme/theme1.xml", theme(design), &office("theme"));
    package.relate(MAIN, "theme", "ppt/theme/theme1.xml");
    package.insert_xml(MASTER, master(design, size), &office("presentationml.slideMaster"));
    let mut ids = Element::new("p:sldLayoutIdLst");
    for (index, layout) in layouts(design, size).into_iter().enumerate() {
        let name = format!("ppt/slideLayouts/slideLayout{}.xml", index + 1);
        package.insert_xml(&name, layout, &office("presentationml.slideLayout"));
        package.relate(&name, "slideMaster", MASTER);
        let id = package.relate(MASTER, "slideLayout", &name);
        ids.push(
            Element::new("p:sldLayoutId").with("id", 2_147_483_649u32 + index as u32).with("r:id", id),
        );
    }
    package.relate(MASTER, "theme", "ppt/theme/theme1.xml");
    if let Some(master) = package.xml_mut(MASTER) {
        master.put(ids, &["p:cSld", "p:clrMap", "p:sldLayoutIdLst", "p:txStyles"]);
    }
    Deck::new(package).expect("it has all parts it needs")
}

/// Only what every presentation has, with the style of text that is not in a placeholder.
pub fn without_masters(size: (i64, i64), text_style: &str) -> Package {
    let mut package = Package::default();
    let main = part(
        "p:presentation",
        &format!(
            r#"<p:sldMasterIdLst/><p:sldIdLst/><p:sldSz cx="{}" cy="{}"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle>{text_style}</p:defaultTextStyle>"#,
            size.0, size.1,
        ),
        r#" saveSubsetFonts="1""#,
    );
    package.insert_xml(MAIN, main, &office("presentationml.presentation.main"));
    package.relate("", "officeDocument", MAIN);
    let styles = format!(r#"<a:tblStyleLst xmlns:a="{NS_A}" def="{}"/>"#, crate::table::USUAL_STYLE);
    package.insert_xml("ppt/tableStyles.xml", build(&styles), &office("presentationml.tableStyles"));
    package.relate(MAIN, "tableStyles", "ppt/tableStyles.xml");
    let app = build(
        r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>QuickSlides</Application></Properties>"#,
    );
    package.insert_xml("docProps/app.xml", app, &office("extended-properties"));
    package.relate("", "extended-properties", "docProps/app.xml");
    package
}

const TEXT_FILL: &str = r#"<a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/><a:cs typeface="+mn-cs"/>"#;

fn levels(level: &dyn Fn(usize) -> String) -> String {
    (1..=9).map(level).collect()
}

/// What a theme says: its colors in hex, and the fonts for headings and other text, each with
/// one for Latin and one for Chinese, Japanese and Korean letters.
pub struct Theme {
    pub name: String,
    /// `dk1`, `lt1`, `dk2`, `lt2`, `accent1` to `accent6`, `hlink` and `folHlink`.
    pub colors: [String; 12],
    pub heading_font: (String, String),
    pub text_font: (String, String),
}

fn theme(design: &Design) -> Element {
    let [a1, a2, a3, a4, a5, a6] = design.accents;
    let colors =
        [design.dark, design.light, design.dark2, design.light2, a1, a2, a3, a4, a5, a6, a1, a5];
    let font = |latin: &str| (latin.to_owned(), ASIAN_FONT.to_owned());
    write_theme(&Theme {
        name: design.name.to_owned(),
        colors: colors.map(str::to_owned),
        heading_font: font(design.heading_font),
        text_font: font(design.text_font),
    })
}

pub fn write_theme(theme: &Theme) -> Element {
    const COLORS: [&str; 12] = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];
    let colors = COLORS.iter().zip(&theme.colors);
    let colors: String =
        colors.map(|(name, hex)| format!(r#"<a:{name}><a:srgbClr val="{hex}"/></a:{name}>"#)).collect();
    let font = |name: &str, (latin, asian): &(String, String)| {
        let (latin, asian) = (escaped(latin), escaped(asian));
        format!(r#"<a:{name}><a:latin typeface="{latin}"/><a:ea typeface="{asian}"/><a:cs typeface=""/></a:{name}>"#)
    };
    let solid = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let line = |width: u32| {
        format!(r#"<a:ln w="{width}" cap="flat" cmpd="sng" algn="ctr">{solid}<a:prstDash val="solid"/><a:miter lim="800000"/></a:ln>"#)
    };
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    build(&format!(
        r#"<a:theme xmlns:a="{NS_A}" name="{name}"><a:themeElements><a:clrScheme name="{name}">{colors}</a:clrScheme><a:fontScheme name="{name}">{}{}</a:fontScheme><a:fmtScheme name="{name}"><a:fillStyleLst>{solid}{solid}{solid}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst><a:bgFillStyleLst>{solid}{solid}{solid}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#,
        font("majorFont", &theme.heading_font),
        font("minorFont", &theme.text_font),
        line(6350),
        line(12_700),
        line(19_050),
        name = escaped(&theme.name),
    ))
}

/// A place on a slide, in thousandths of its width and height.
#[derive(Clone, Copy)]
struct Place(i64, i64, i64, i64);

impl Place {
    fn xfrm(self, size: (i64, i64)) -> String {
        let Place(x, y, w, h) = self;
        let (x, w) = (x * size.0 / 1000, w * size.0 / 1000);
        let (y, h) = (y * size.1 / 1000, h * size.1 / 1000);
        format!(r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>"#)
    }
}

const TITLE: Place = Place(65, 62, 870, 160);
const BODY: Place = Place(65, 250, 870, 620);

/// A placeholder. `style` goes into `a:lstStyle` and `body` into `a:bodyPr`.
fn placeholder(id: u32, name: &str, ph: &str, xfrm: &str, body: &str, style: &str, text: &str) -> String {
    let properties = if ph.contains("pic") { "" } else { r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"# };
    let shape = if xfrm.is_empty() { String::new() } else { format!("{xfrm}{properties}") };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph {ph}/></p:nvPr></p:nvSpPr><p:spPr>{shape}</p:spPr><p:txBody>{body}<a:lstStyle>{style}</a:lstStyle>{text}</p:txBody></p:sp>"#
    )
}

fn plain(text: &str) -> String {
    format!(r#"<a:p><a:r><a:rPr lang="en-US"/><a:t>{text}</a:t></a:r></a:p>"#)
}

fn body_text() -> String {
    let names = ["Text", "Second level", "Third level", "Fourth level", "Fifth level"];
    let line = |(level, name): (usize, &&str)| {
        format!(r#"<a:p><a:pPr lvl="{level}"/><a:r><a:rPr lang="en-US"/><a:t>{name}</a:t></a:r></a:p>"#)
    };
    names.iter().enumerate().map(line).collect()
}

const USUAL_BODY: &str = "<a:bodyPr/>";
/// What every list of shapes begins with.
pub const GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

/// Date, footer and slide number.
fn footers(size: (i64, i64)) -> String {
    let y = 920;
    let style = |align: &str| {
        format!(r#"<a:lvl1pPr algn="{align}"><a:defRPr sz="1200"><a:solidFill><a:schemeClr val="tx1"><a:alpha val="65000"/></a:schemeClr></a:solidFill></a:defRPr></a:lvl1pPr>"#)
    };
    let body = r#"<a:bodyPr vert="horz" anchor="ctr"/>"#;
    let number = r#"<a:p><a:fld id="{6E1F2C55-9E2A-4E0B-9F5B-0D6C3E3F7A11}" type="slidenum"><a:rPr lang="en-US"/><a:t>‹#›</a:t></a:fld><a:endParaRPr lang="en-US"/></a:p>"#;
    let empty = "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>";
    [
        placeholder(10, "Date", r#"type="dt" sz="half" idx="10""#, &Place(65, y, 220, 50).xfrm(size), body, &style("l"), empty),
        placeholder(11, "Footer", r#"type="ftr" sz="quarter" idx="11""#, &Place(320, y, 360, 50).xfrm(size), body, &style("ctr"), empty),
        placeholder(12, "Slide Number", r#"type="sldNum" sz="quarter" idx="12""#, &Place(715, y, 220, 50).xfrm(size), body, &style("r"), number),
    ]
    .concat()
}

fn master(design: &Design, size: (i64, i64)) -> Element {
    let map = if design.is_dark {
        r#"bg1="dk1" tx1="lt1" bg2="dk2" tx2="lt2""#
    } else {
        r#"bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2""#
    };
    let title = placeholder(
        2, "Title", r#"type="title""#, &TITLE.xfrm(size),
        r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0" anchor="b"><a:normAutofit/></a:bodyPr>"#,
        "", &plain("Title"),
    );
    let body = placeholder(
        3, "Text", r#"type="body" idx="1""#, &BODY.xfrm(size),
        r#"<a:bodyPr vert="horz" lIns="91440" tIns="45720" rIns="91440" bIns="45720" rtlCol="0"><a:normAutofit/></a:bodyPr>"#,
        "", &body_text(),
    );
    let sizes = [2400, 2000, 1800, 1600, 1600, 1600, 1600, 1600, 1600];
    let body_style = levels(&|level| {
        format!(
            r#"<a:lvl{level}pPr marL="{}" indent="-285750" algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="100000"/></a:lnSpc><a:spcBef><a:spcPts val="{}"/></a:spcBef><a:buClr><a:schemeClr val="accent1"/></a:buClr><a:buFont typeface="Arial"/><a:buChar char="•"/><a:defRPr sz="{}" kern="1200">{TEXT_FILL}</a:defRPr></a:lvl{level}pPr>"#,
            285_750 + (level - 1) * 400_050,
            if level == 1 { 1000 } else { 500 },
            sizes[level - 1],
        )
    });
    let other_style = levels(&|level| {
        format!(r#"<a:lvl{level}pPr marL="{}" algn="l" defTabSz="914400"><a:defRPr sz="1800" kern="1200">{TEXT_FILL}</a:defRPr></a:lvl{level}pPr>"#, (level - 1) * 457_200)
    });
    part(
        "p:sldMaster",
        &format!(
            r#"<p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val="bg1"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{GROUP}{title}{body}{}</p:spTree></p:cSld><p:clrMap {map} accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:txStyles><p:titleStyle><a:lvl1pPr algn="l" defTabSz="914400" rtl="0" eaLnBrk="1" latinLnBrk="0" hangingPunct="1"><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:buNone/><a:defRPr sz="4000" b="1" kern="1200"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/><a:cs typeface="+mj-cs"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle>{body_style}</p:bodyStyle><p:otherStyle>{other_style}</p:otherStyle></p:txStyles>"#,
            footers(size)
        ),
        "",
    )
}

fn layouts(design: &Design, size: (i64, i64)) -> Vec<Element> {
    let layout = |name: &str, kind: &str, background: &str, shapes: String| {
        part(
            "p:sldLayout",
            &format!(
                r#"<p:cSld name="{name}">{background}<p:spTree>{GROUP}{shapes}{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>"#,
                footers(size).replace("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>", "")
            ),
            &format!(r#" type="{kind}" preserve="1""#),
        )
    };
    let cover = format!(
        r#"<p:bg><p:bgPr><a:solidFill><a:schemeClr val="{}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"#,
        design.cover
    );
    // The first level only, without a bullet.
    let style = |size: u32, color: &str, more: &str, alpha: &str| {
        format!(r#"<a:lvl1pPr marL="0" indent="0"{more}><a:buNone/><a:defRPr sz="{size}"><a:solidFill><a:schemeClr val="{color}">{alpha}</a:schemeClr></a:solidFill></a:defRPr></a:lvl1pPr>"#)
    };
    let soft = r#"<a:alpha val="80000"/>"#;
    let ink = design.cover_ink;
    let quiet = if ink == "accent1" { "lt1" } else { ink };
    let bottom = r#"<a:bodyPr anchor="b"><a:normAutofit/></a:bodyPr>"#;
    let title = placeholder(2, "Title", r#"type="title""#, "", USUAL_BODY, "", &plain("Title"));
    let content = |id: u32, index: u32, place: Place| {
        let size_name = if place.2 < 600 { r#"sz="half" "# } else { "" };
        placeholder(id, "Content", &format!(r#"{size_name}idx="{index}""#), &place.xfrm(size), USUAL_BODY, "", &body_text())
    };
    vec![
        layout("Title Slide", "title", &cover, [
            placeholder(2, "Title", r#"type="ctrTitle""#, &Place(85, 200, 830, 350).xfrm(size), bottom,
                &style(6000, ink, "", ""), &plain("Title")),
            placeholder(3, "Subtitle", r#"type="subTitle" idx="1""#, &Place(85, 575, 830, 180).xfrm(size),
                "<a:bodyPr><a:normAutofit/></a:bodyPr>", &style(2400, quiet, "", soft), &plain("Subtitle")),
        ].concat()),
        layout("Title and Content", "obj", "", format!("{title}{}", content(3, 1, BODY))),
        layout("Two Content", "twoObj", "", format!(
            "{title}{}{}",
            content(3, 1, Place(65, 250, 425, 620)),
            content(4, 2, Place(510, 250, 425, 620)),
        )),
        layout("Section Header", "secHead", &cover, [
            placeholder(2, "Title", r#"type="title""#, &Place(85, 330, 830, 240).xfrm(size), bottom,
                &style(4800, ink, "", ""), &plain("Title")),
            placeholder(3, "Text", r#"type="body" idx="1""#, &Place(85, 590, 830, 160).xfrm(size),
                "<a:bodyPr><a:normAutofit/></a:bodyPr>", &style(2000, quiet, "", soft), &plain("Text")),
        ].concat()),
        layout("Title Only", "titleOnly", "", title.clone()),
        layout("Blank", "blank", "", String::new()),
    ]
}

/// Notes need a master of their own, which many files do not have.
pub fn add_notes_master(package: &mut Package) -> String {
    let size = (6_858_000, 9_144_000);
    let shapes = [
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Slide Image"/><p:cNvSpPr><a:spLocks noGrp="1" noRot="1" noChangeAspect="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldImg" idx="2"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="1143000"/><a:ext cx="5486400" cy="3086100"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln w="12700"><a:solidFill><a:prstClr val="black"/></a:solidFill></a:ln></p:spPr></p:sp>"#.to_owned(),
        placeholder(3, "Notes", r#"type="body" sz="quarter" idx="3""#, &Place(100, 480, 800, 400).xfrm(size), USUAL_BODY, "", &plain("Text")),
    ]
    .concat();
    let style = levels(&|level| {
        format!(r#"<a:lvl{level}pPr marL="{}" algn="l"><a:defRPr sz="1200">{TEXT_FILL}</a:defRPr></a:lvl{level}pPr>"#, (level - 1) * 457_200)
    });
    let master = part(
        "p:notesMaster",
        &format!(
            r#"<p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{GROUP}{shapes}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:notesStyle>{style}</p:notesStyle>"#
        ),
        "",
    );
    let name = package.free_name("ppt/notesMasters/notesMaster", ".xml");
    package.insert_xml(&name, master, &office("presentationml.notesMaster"));
    // Every master has a theme that belongs to it alone.
    let theme_name = package.free_name("ppt/theme/theme", ".xml");
    package.insert_xml(&theme_name, theme(&DESIGNS[0]), &office("theme"));
    package.relate(&name, "theme", &theme_name);
    name
}
