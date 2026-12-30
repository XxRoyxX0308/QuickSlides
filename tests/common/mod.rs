//! Makes small presentations for the tests.
#![allow(dead_code)]

use quickslides::blank::{self, DESIGNS};
use quickslides::deck::Deck;
use quickslides::images::{self, Import};
use quickslides::package::Package;
use quickslides::scene::Frame;
use std::path::PathBuf;

/// An empty folder for one test. The place is always the same, so old files do not pile up.
pub fn folder(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join("quickslides-test").join(env!("CARGO_CRATE_NAME")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn new_deck() -> Deck {
    blank::new(&DESIGNS[0])
}

/// Saves a presentation and opens it again.
pub fn reopen(deck: &Deck) -> Deck {
    let bytes = deck.write().unwrap();
    Deck::new(Package::read(&bytes).unwrap()).unwrap()
}

pub fn frame(x: f64, y: f64, w: f64, h: f64) -> Frame {
    Frame { x, y, w, h, ..Frame::default() }
}

/// A picture that moves: it has each of these colors for a tenth of a second.
pub fn film(colors: &[[u8; 3]]) -> Import {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, 40, 40, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for color in colors {
        let mut frame = gif::Frame::from_rgb(40, 40, &color.repeat(40 * 40));
        frame.delay = 10;
        encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    images::import(bytes).unwrap()
}

/// A picture with the left half in one color and the right half in another.
pub fn picture(width: u32, height: u32) -> Import {
    let image = image::RgbaImage::from_fn(width, height, |x, _| {
        image::Rgba(if x < width / 2 { [220, 40, 40, 255] } else { [40, 90, 220, 255] })
    });
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    images::import(bytes).unwrap()
}
