//! QuickSlides, a simple program to view and edit presentations.
//!
//! The file itself is the document: a change touches only the XML it is about, and everything
//! QuickSlides does not know stays as it was.
//!
//! - `xml`, `package`: the parts of a file
//! - `deck`: a presentation and its slides, with undo
//! - `edit`, `typing`: changes to the things on a slide, and to text
//! - `scene`: a slide with everything looked up, made of `shapes`, `colors`, `style`, `words`,
//!   `table`, `chart` (with `numbers`) and `images` (with `metafile`, and `film` for those that move)
//! - `render`, `text`: drawing a scene on a `canvas`, which is a picture (`raster`) or a `pdf`
//! - `widths`: how wide letters are in fonts that are often missing
//! - `embedded`: fonts that come inside a presentation
//! - `google`, `canva`, `canva_text`, `canva_table`: what files need to look the same in Google Slides
//!   and in Canva
//! - `plain`, `drawn`: simple shapes and pictures in place of what only PowerPoint knows
//! - `blank`: new presentations
//! - `open`: files of all kinds. `ppt` (with `ppt_shapes`) and `odp` (with `odp_shapes`,
//!   `odp_paths` and `svm`) read those of other programs, and `convert` makes new ones of them
//! - `export`, `job`: PDF and pictures, made in the background
//! - `media`, `player`: videos and sounds, and what plays them
//! - `app`: the window, made of the slides at the left (`strip`), the slide itself (`stage`, with
//!   `handles`), the panel at the right (`inspector`), and `show` for presenting
//! - `document`: what is open right now, and everything the window can do with it
//! - `clipboard`: what other programs have copied
//! - `pictures`: slides as pictures for the window, drawn in the background
//! - `lang`, `theme`, `icon`, `store`: words, colors, the icon, and what is remembered

pub mod app;
pub mod blank;
pub mod canva;
pub mod canva_table;
pub mod canva_text;
pub mod canvas;
pub mod clipboard;
pub mod chart;
pub mod colors;
pub mod convert;
pub mod deck;
pub mod document;
pub mod drawn;
pub mod edit;
pub mod embedded;
pub mod export;
pub mod film;
pub mod flat;
pub mod google;
pub mod handles;
pub mod icon;
pub mod images;
pub mod inspector;
pub mod job;
pub mod lang;
pub mod media;
pub mod metafile;
pub mod numbers;
pub mod odp;
pub mod odp_paths;
pub mod odp_shapes;
pub mod open;
pub mod package;
pub mod pdf;
pub mod pictures;
pub mod plain;
pub mod player;
pub mod ppt;
pub mod ppt_shapes;
pub mod raster;
pub mod render;
pub mod scene;
pub mod shapes;
pub mod show;
pub mod stage;
pub mod store;
pub mod strip;
pub mod style;
pub mod svg;
pub mod svm;
pub mod table;
pub mod text;
pub mod theme;
pub mod typing;
pub mod widths;
pub mod words;
pub mod xml;
