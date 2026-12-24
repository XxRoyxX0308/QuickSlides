//! Turns presentations of any kind into .pptx files, without the window:
//!
//!     cargo run --release --example convert -- <folder> <file>...

use quickslides::{export, open};
use std::path::{Path, PathBuf};

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("a folder"));
    for file in args {
        let name = Path::new(&file).with_extension("pptx");
        let path = folder.join(name.file_name().expect("the name of a file"));
        let written = match open::read(Path::new(&file)) {
            Ok(opened) => opened.deck.package.write(),
            Err(problem) => Err(format!("{problem:?}")),
        };
        let saved = written.and_then(|bytes| export::save(&path, &bytes).map_err(|e| e.to_string()));
        println!("{file}: {}", saved.err().unwrap_or("saved".to_owned()));
    }
}
