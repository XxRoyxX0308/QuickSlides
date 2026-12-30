//! Videos and sounds: where they are, and the pictures of videos on YouTube. Files from Canva have
//! only a gray area where such a video is, so its picture comes from the internet.

use crate::deck::Deck;
use crate::images;
use crate::package::{Package, extension};
use crate::style::Effects;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What the browser can play. The others open in the program that Windows has for them.
const PLAYS: [&str; 10] = ["mp4", "m4v", "mov", "webm", "mp3", "m4a", "aac", "wav", "ogg", "flac"];
const OPENS: [&str; 8] = ["wmv", "avi", "mpg", "mpeg", "mkv", "wma", "mid", "aif"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Media {
    /// A part of the file.
    Part(String),
    /// An address on the internet.
    Web(String),
    /// Somewhere else, such as in a file on the computer of somebody else.
    Unknown,
}

impl Media {
    /// Whether there is anything that can be played, here or in another program.
    pub fn plays(&self) -> bool {
        match self {
            Media::Part(_) => self.ending().is_some(),
            // Nothing but a page: any other address could start a program.
            Media::Web(address) => {
                ["https://", "http://"].iter().any(|start| address.starts_with(start))
            }
            Media::Unknown => false,
        }
    }

    /// The ending of its file, if it is one of a video or sound.
    pub fn ending(&self) -> Option<&'static str> {
        let Media::Part(part) = self else { return None };
        let ending = extension(part);
        PLAYS.into_iter().chain(OPENS).find(|known| *known == ending)
    }

    /// Whether it plays right on the slide.
    pub fn plays_here(&self) -> bool {
        self.youtube().is_some() || self.ending().is_some_and(|ending| PLAYS.contains(&ending))
    }

    pub fn is_sound(&self) -> bool {
        self.ending().is_some_and(|ending| {
            ["mp3", "m4a", "aac", "wav", "ogg", "flac", "wma", "mid", "aif"].contains(&ending)
        })
    }

    /// The name that YouTube has for a video.
    pub fn youtube(&self) -> Option<&str> {
        let Media::Web(address) = self else { return None };
        let rest = address.strip_prefix("https://").or(address.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        let host = host.to_ascii_lowercase();
        let after = |start: &str| path.strip_prefix(start);
        let name = match host.trim_start_matches("www.").trim_start_matches("m.") {
            "youtu.be" => Some(path),
            "youtube.com" | "youtube-nocookie.com" | "music.youtube.com" => {
                let query = after("watch?").and_then(|q| q.split('&').find_map(|v| v.strip_prefix("v=")));
                let others = ["embed/", "shorts/", "live/", "v/"];
                query.or_else(|| others.iter().find_map(|start| after(start)))
            }
            _ => None,
        }?;
        let is_part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let name = &name[..name.find(|c| !is_part(c)).unwrap_or(name.len())];
        (name.len() == 11).then_some(name)
    }
}

enum Cover {
    Loading,
    Ready(Arc<[u8]>),
}

static COVERS: Mutex<BTreeMap<String, Cover>> = Mutex::new(BTreeMap::new());
static CHANGES: AtomicU32 = AtomicU32::new(0);
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

fn covers() -> MutexGuard<'static, BTreeMap<String, Cover>> {
    COVERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Goes up when there is a new cover.
pub fn changes() -> u32 {
    CHANGES.load(Relaxed)
}

/// Calls this whenever there is a new cover.
pub fn on_change(wake: impl Fn() + Send + 'static) {
    *WAKE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
}

/// The picture of a video on YouTube, as a file. If it is not there yet, it is on its way.
pub fn cover(name: &str) -> Option<Arc<[u8]>> {
    let mut covers = covers();
    match covers.get(name) {
        Some(Cover::Ready(file)) => return Some(file.clone()),
        Some(Cover::Loading) => return None,
        None => {}
    }
    covers.insert(name.to_owned(), Cover::Loading);
    let name = name.to_owned();
    std::thread::spawn(move || finish(&name, load(&name)));
    None
}

/// Whether a file has only an empty area as the picture of a video.
pub fn has_no_cover(package: &Package, picture: &str) -> bool {
    let picture = package.bytes(picture).and_then(|file| images::open(&file, &Effects::default()));
    picture.is_none_or(|picture| picture.is_plain())
}

/// Waits for the covers of all videos in a presentation, for a file that is made of it.
pub fn load_covers(deck: &Deck) {
    for slide in 0..deck.len() {
        for name in deck.scene(slide).media().iter().filter_map(|(_, media)| media.youtube()) {
            if !matches!(covers().get(name), Some(Cover::Ready(_))) {
                finish(name, load(name));
            }
        }
    }
}

fn finish(name: &str, file: Option<Vec<u8>>) {
    match file {
        Some(file) => add_cover(name, file),
        // Perhaps there is internet the next time.
        None => {
            covers().remove(name);
        }
    }
}

/// Takes in a picture of a video.
pub fn add_cover(name: &str, file: Vec<u8>) {
    covers().insert(name.to_owned(), Cover::Ready(file.into()));
    CHANGES.fetch_add(1, Relaxed);
    if let Some(wake) = &*WAKE.lock().unwrap_or_else(PoisonError::into_inner) {
        wake();
    }
}

/// Not every video has the large picture.
fn load(name: &str) -> Option<Vec<u8>> {
    let sizes = ["maxresdefault", "hqdefault"];
    sizes.iter().find_map(|size| download(&format!("https://i.ytimg.com/vi/{name}/{size}.jpg")))
}

/// Windows knows how to get to the internet from here, and keeps what it has got.
#[cfg(windows)]
fn download(address: &str) -> Option<Vec<u8>> {
    use windows::Win32::System::Com::Urlmon::URLDownloadToCacheFileW;
    use windows::core::HSTRING;
    let mut path = [0; 1024];
    // SAFETY: the address and the room for the path live until this is done.
    unsafe { URLDownloadToCacheFileW(None, &HSTRING::from(address), &mut path, 0, None).ok()? };
    let end = path.iter().position(|unit| *unit == 0)?;
    std::fs::read(String::from_utf16(&path[..end]).ok()?).ok()
}

#[cfg(not(windows))]
fn download(_: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_are_known_by_their_address() {
        let name = |address: &str| Media::Web(address.to_owned()).youtube().map(str::to_owned);
        for address in [
            "https://www.youtube.com/watch?v=abc-DEF_123",
            "http://m.youtube.com/watch?list=abc&v=abc-DEF_123&t=5",
            "https://youtu.be/abc-DEF_123?t=5",
            "https://www.youtube-nocookie.com/embed/abc-DEF_123?rel=0",
            "https://YouTube.com/shorts/abc-DEF_123",
        ] {
            assert_eq!(name(address).as_deref(), Some("abc-DEF_123"), "{address}");
        }
        for address in [
            "https://vimeo.com/123456789",
            "https://youtube.com.example.org/watch?v=abc-DEF_123",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?v=abc-DEF_123abc",
            "https://www.youtube.com/watch?v=\"><script>",
            "file:///c:/video.mp4",
        ] {
            assert_eq!(name(address), None, "{address}");
        }
    }
}
