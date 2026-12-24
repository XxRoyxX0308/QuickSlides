//! Draws the slides of presentations into PNG files, to look at them without the window:
//!
//!     cargo run --release --example render -- <folder> <file>...

use quickslides::{open, render};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("a folder"));
    for file in args {
        let start = std::time::Instant::now();
        let deck = match open::read(Path::new(&file)) {
            Ok(opened) => opened.deck,
            Err(problem) => {
                println!("{file}: {problem:?}");
                continue;
            }
        };
        let name = Path::new(&file).file_stem().unwrap().to_string_lossy().into_owned();
        (0..deck.len()).into_par_iter().for_each(|index| {
            let pixels = render::picture(&deck.package, &deck.scene(index), 960);
            pixels.save_png(folder.join(format!("{name}-{:03}.png", index + 1))).unwrap();
        });
        println!("{file}: {} slides, {:?}", deck.len(), start.elapsed());
    }
}
