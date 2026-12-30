//! Fonts that come inside a presentation, for computers that do not have them. Google Slides puts
//! them into every file. They are packed in a way that Windows knows how to open.

use crate::package::Package;
use crate::text;
use crate::xml::Element;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError};

/// The versions of a font. Google Slides mixes them up, so only the font itself tells how bold it is.
const VERSIONS: [&str; 4] = ["p:regular", "p:bold", "p:italic", "p:boldItalic"];

/// Makes the fonts inside a presentation ready for use, except for those that are on this
/// computer already.
pub fn load(package: &Package, main: &str) {
    // What has been loaded before: the name and what is in the file.
    static LOADED: Mutex<Option<HashSet<(String, u64)>>> = Mutex::new(None);
    let list = package.xml(main).and_then(|root| root.child("p:embeddedFontLst"));
    let Some(list) = list else { return };
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    let loaded = loaded.get_or_insert_default();
    for font in list.all("p:embeddedFont") {
        let Some(name) = font.child("p:font").and_then(|f| f.attr("typeface")) else { continue };
        // Two files can have different parts of the same font.
        let is_ours = loaded.iter().any(|(ours, _)| ours == name);
        if !is_ours && text::has_font(name) {
            continue;
        }
        for version in VERSIONS {
            let Some(bytes) = part(package, main, font, version) else { continue };
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            if loaded.insert((name.to_owned(), hasher.finish()))
                && let Some(font) = unpack(&bytes)
            {
                text::add_font(name, font);
            }
        }
    }
}

fn part(package: &Package, main: &str, font: &Element, version: &str) -> Option<std::sync::Arc<[u8]>> {
    let rel = package.rel(main, font.child(version)?.attr("r:id")?)?;
    package.bytes(&rel.target).filter(|_| !rel.is_outside)
}

/// Turns an embedded font into a usual font file. Windows can only load it as a font for this
/// program, and then hand out what it has loaded.
#[cfg(windows)]
fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::{HSTRING, PCSTR};

    struct Stream<'a> {
        rest: &'a [u8],
    }

    unsafe extern "system" fn read(stream: *mut c_void, to: *mut c_void, length: u32) -> u32 {
        // SAFETY: Windows passes on the stream from below, and room for this many bytes.
        unsafe {
            let stream = &mut *stream.cast::<Stream>();
            let length = stream.rest.len().min(length as usize);
            std::ptr::copy_nonoverlapping(stream.rest.as_ptr(), to.cast::<u8>(), length);
            stream.rest = &stream.rest[length..];
            length as u32
        }
    }

    // A name that no other font has, to be sure to get this one back.
    const NAME: &str = "QuickSlides embedded font";
    let name = HSTRING::from(NAME);
    let mut stream = Stream { rest: bytes };
    let mut handle = HANDLE::default();
    let (mut rights, mut status) = (EMBEDDED_FONT_PRIV_STATUS(0), TTLOAD_EMBEDDED_FONT_STATUS(0));
    // SAFETY: everything that is passed on lives until the end of this function, and what Windows
    // hands out is given back.
    unsafe {
        let result = TTLoadEmbeddedFont(
            &mut handle,
            TTLOAD_PRIVATE,
            &mut rights,
            LICENSE_DEFAULT,
            &mut status,
            Some(read),
            (&raw mut stream).cast(),
            &name,
            PCSTR::null(),
            None,
        );
        if result != 0 {
            return None;
        }
        let mut look = LOGFONTW { lfHeight: -100, lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        look.lfFaceName[..name.len()].copy_from_slice(&name);
        let screen = CreateCompatibleDC(None);
        let font = CreateFontIndirectW(&look);
        let before = SelectObject(screen, font.into());
        let mut own_name = [0; 64];
        let length = GetTextFaceW(screen, Some(&mut own_name)).max(1) as usize - 1;
        let is_right = own_name[..length] == *name;
        const NOTHING: u32 = u32::MAX;
        let size = if is_right { GetFontData(screen, 0, 0, None, 0) } else { NOTHING };
        let mut file = vec![0; if size == NOTHING { 0 } else { size as usize }];
        let read = GetFontData(screen, 0, 0, Some(file.as_mut_ptr().cast()), file.len() as u32);
        SelectObject(screen, before);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(screen);
        let _ = TTDeleteEmbeddedFont(handle, 0, &mut 0);
        (!file.is_empty() && read as usize == file.len()).then_some(file)
    }
}

#[cfg(not(windows))]
fn unpack(_: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::xml::build;
    use skrifa::{FontRef, raw::TableProvider};

    /// Packs a font the simple way, without making it smaller.
    fn pack(font: &[u8]) -> Vec<u8> {
        let file = FontRef::new(font).unwrap();
        let (os2, head) = (file.os2().unwrap(), file.head().unwrap());
        let mut bytes = Vec::new();
        let mut number = |value: u32| bytes.extend(value.to_le_bytes());
        number(0);
        number(font.len() as u32);
        number(0x0002_0001);
        number(0);
        bytes.extend(os2.panose_10());
        bytes.extend([1, 0]);
        bytes.extend(u32::from(os2.us_weight_class()).to_le_bytes());
        bytes.extend(0_u16.to_le_bytes());
        bytes.extend(0x504C_u16.to_le_bytes());
        for range in [
            os2.ul_unicode_range_1(), os2.ul_unicode_range_2(), os2.ul_unicode_range_3(),
            os2.ul_unicode_range_4(), os2.ul_code_page_range_1().unwrap_or(0),
            os2.ul_code_page_range_2().unwrap_or(0), head.checksum_adjustment(), 0, 0, 0, 0,
        ] {
            bytes.extend(range.to_le_bytes());
        }
        for name in ["Arial", "Regular", "Version 1", "Arial", ""] {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            bytes.extend([0, 0]);
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(name);
        }
        bytes.extend(font);
        let size = bytes.len() as u32;
        bytes[..4].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    #[test]
    fn fonts_inside_a_file_can_be_used() {
        let folder = std::env::var("windir").unwrap();
        let arial = std::fs::read(std::path::Path::new(&folder).join("Fonts/arial.ttf")).unwrap();
        let deck = crate::blank::new(&crate::blank::DESIGNS[0]);
        let (mut package, main) = (deck.package.clone(), deck.main().to_owned());
        const NAME: &str = "Font of a test";
        package.insert_bytes("ppt/fonts/font1.fntdata", pack(&arial), "application/x-fontdata");
        package.insert_bytes("ppt/fonts/font2.fntdata", vec![1; 300], "application/x-fontdata");
        let ids = ["font1", "font2"].map(|n| package.relate(&main, "font", &format!("ppt/fonts/{n}.fntdata")));
        let list = format!(
            r#"<p:embeddedFontLst><p:embeddedFont><p:font typeface="{NAME}"/><p:regular r:id="{}"/><p:bold r:id="{}"/></p:embeddedFont></p:embeddedFontLst>"#,
            ids[0], ids[1],
        );
        package.xml_mut(&main).unwrap().push(build(&list));
        assert!(!text::has_font(NAME));
        // The second one is broken, which does no harm.
        load(&package, &main);
        assert!(text::has_font(NAME));
        assert!(text::font_names().iter().any(|name| name == NAME));
        // It stays in the file.
        let saved = Package::read(&package.write().unwrap()).unwrap();
        assert_eq!(saved.bytes("ppt/fonts/font1.fntdata"), package.bytes("ppt/fonts/font1.fntdata"));
    }
}
