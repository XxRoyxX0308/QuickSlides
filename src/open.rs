//! Opens files of all kinds, by what is in them and not by their names.

use crate::deck::Deck;
use crate::package::{Package, Problem, damaged};
use crate::{odp, ppt};
use std::io::{Cursor, Read};
use std::path::Path;

/// The endings of files that can be opened.
pub const ENDINGS: [&str; 10] =
    ["pptx", "pptm", "ppsx", "ppsm", "potx", "potm", "ppt", "pps", "pot", "odp"];

pub struct Opened {
    pub deck: Deck,
    /// The file has another format, so it cannot be saved in the same place.
    pub is_converted: bool,
}

pub fn read(path: &Path) -> Result<Opened, Problem> {
    let bytes = std::fs::read(path).map_err(damaged)?;
    from_bytes(&bytes)
}

pub fn from_bytes(bytes: &[u8]) -> Result<Opened, Problem> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        let file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(damaged)?;
        // A new file with a password is wrapped in an old one.
        if file.exists("EncryptedPackage") {
            return Err(Problem::Locked);
        }
        return Ok(Opened { deck: ppt::read(bytes)?, is_converted: true });
    }
    if is_open_document(bytes) {
        return Ok(Opened { deck: odp::read(bytes)?, is_converted: true });
    }
    let deck = Deck::new(Package::read(bytes)?)?;
    Ok(Opened { deck, is_converted: false })
}

/// These files begin with a name for what they are.
fn is_open_document(bytes: &[u8]) -> bool {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let mut kind = String::new();
    let is_read = archive.by_name("mimetype").is_ok_and(|file| file.take(200).read_to_string(&mut kind).is_ok());
    is_read && kind.starts_with("application/vnd.oasis.opendocument")
}
