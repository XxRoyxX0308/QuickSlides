# QuickSlides

A simple program for Windows to view, edit and present slides, written in Rust.
It opens PowerPoint and OpenDocument files, and saves PowerPoint files.

Everything happens on your own computer. There is no account, no upload and
nothing to pay. Only videos on YouTube, and their covers, come from the internet.

The interface is in English and Traditional Chinese. Switch with the globe menu
at the top.

## Files

| File | Open | Save |
| --- | --- | --- |
| PowerPoint (`.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm`) | yes | yes |
| PowerPoint 97 to 2003 (`.ppt`, `.pps`, `.pot`) | yes | as a new `.pptx` |
| OpenDocument, from LibreOffice and others (`.odp`) | yes | as a new `.pptx` |
| PDF, PNG, JPG | no | yes |

What PowerPoint shows only changes where you change it. Whatever QuickSlides does not
know, such as animations and macros, stays in the file as it was. Files of the
other kinds are never touched: their slides go into a new file.

A saved file looks the same in PowerPoint, in Google Slides and in Canva. Where those
two would show something in another way, the file has a version for them next to the
one for PowerPoint, and every program takes its own. This makes files a bit larger.

Files from Google Slides (File, Download, `.pptx`) look like they do there: lines
have the same height and break in the same places, and fonts that come inside the
file are used without installing them. Google Slides loses some of its own spacing when
it reads such a file again, so QuickSlides saves it in a way that stays the same there.

Files from Canva look like they do there as well, with the same lines and outlines, and
with the font that Canva uses for Chinese. Canva leaves the covers of videos out of the
file, so QuickSlides gets them from YouTube, and saves them with it. It also leaves out some
things that nobody can bring back, such as the round corners of photos.

Google Slides makes the lines of files from Canva too high and does not know some of their
fonts. A file that QuickSlides saves tells it where the lines are, where they end and which
similar font to use, and videos become pictures there that link to them.

Canva puts text a bit higher or lower than other programs, and its version of a text makes up
for that. Charts are pictures there, and a line, a table, a SmartArt drawing or a shape with
text can become a group of several things. Text gets a similar font if Canva does not have its
own one or shows it in the wrong place, as it does with Cambria.

PowerPoint gets some fonts from the internet. Two that many of its templates have,
Selawik and Source Sans Pro, come with QuickSlides, so these slides look right on
computers that do not have the fonts. Google Slides does not know them. A new file that
QuickSlides makes tells it which similar font to use, and PowerPoint still shows the
right one. For some other fonts, such as Aptos and Century Gothic, QuickSlides knows how
wide their letters are. Another font is shown when they are missing, but lines still end at
the same words.

Some things that PowerPoint can do are not drawn: shapes and pictures turned in 3D, soft
edges, glow and curved text. They stay in the file.

## What it can do

- Write text right on the slide, in tables too, with any input method
- Font, size, color, highlight, bullets, numbers, line spacing and more
- Copy the look of text to other text
- Links in text, which open while you present. While you edit, the mouse shows where
  a link leads.
- Add text, shapes, lines, arrows, pictures and tables
- Move, resize and turn things with the mouse, with snapping, or type the numbers
- Change the form of shapes with their yellow handles, and crop pictures
- Add, copy, hide and sort slides, and change their layout and background
- Copy things from one slide or presentation to another
- Paste text and pictures from other programs, or drop pictures on a slide
- Start with one of six designs
- Write notes, and present on the whole screen
- Play videos and sounds right on the slide, from the file or from YouTube
- Export as PDF, in which text can be selected, or as pictures
- Save files that look the same in PowerPoint, Google Slides and Canva
- Undo everything

## Using it

| To do this | Do this |
| --- | --- |
| Open a presentation | Drag it into the window, or `Ctrl+O` |
| Change text | Click it twice, or click it once and just type |
| Move, resize or turn something | Drag it, or its handles |
| Keep the proportions of a shape, or move straight | Hold `Shift` while you drag |
| Do not snap | Hold `Alt` while you drag |
| Move a little, or a little more | Arrow keys, or `Shift` + arrow keys |
| Select several things | `Shift` + click, or drag around them |
| Change everything else | Use the panel on the right |
| Go to the next cell of a table | `Tab` |
| Bold, italic, underlined | `Ctrl+B`, `Ctrl+I`, `Ctrl+U` |
| Give other text the same look | Click the brush, then drag across the other text, or click it once for all of it |
| The same with keys | `Ctrl+Shift+C`, then `Ctrl+Shift+V` |
| Turn text into a link | Select it, and press `Ctrl+K` |
| Open a link | `Ctrl` + click |
| Play a video or sound | Click it twice. A click next to it, or `Esc`, ends it |
| Paste text, pictures and picture files | `Ctrl+V` |
| Copy what is selected, or the slide | `Ctrl+D` |
| Group, ungroup | `Ctrl+G`, `Ctrl+Shift+G` |
| Add a slide | `Ctrl+M` |
| Sort slides | Drag them in the list on the left |
| Go to another slide | `Page Up` / `Page Down` |
| Zoom | `Ctrl` + mouse wheel |
| Undo or redo | `Ctrl+Z` / `Ctrl+Y` |
| Save, save as | `Ctrl+S`, `Ctrl+Shift+S` |
| Export | `Ctrl+E` |
| Present from the start, or from this slide | `F5`, `Shift+F5` |

While presenting, click or press `Space` to go on and `Backspace` to go back. A
click on a link opens it, and a click on a video or sound plays it. Type a number
and press `Enter` to jump to that slide. `B` makes the screen black, and `Esc` ends
the video or the presentation.

## What it cannot do

- Play animations and transitions. They stay in the file. GIF pictures do move, and
  videos play, but not in exported files.
- Add videos and sounds, or start them by themselves
- Change the numbers of a chart, or a SmartArt drawing. Both are shown, and can be
  moved and resized.
- Show 3D, reflections and glow
- Open files with a password, files from Keynote, or files that are older than
  PowerPoint 97
- Save as `.ppt` or `.odp`

Good to know about files that become a new one:

- Lettering that follows a curve becomes straight text.
- Charts and formulas in `.odp` files become pictures.
- Animations and transitions are lost.

If a font is neither on the computer nor in the file, QuickSlides says so and shows a
similar one. Lines may then break in other places.

## Building

Needs [Rust](https://rustup.rs) with the Visual Studio C++ build tools:

    cargo run --release

A file can be given as well: `quickslides.exe talk.pptx`. This also works for
"Open with" in the Windows Explorer.

## Tests

    cargo test

The tests make their own small presentations and drive the real window contents
off screen. Set `QUICKSLIDES_SHOTS` to an existing folder to save screenshots, and
`QUICKSLIDES_FILES` to keep the presentations.

To look at slides without the window, or to turn many files into `.pptx` at once:

    cargo run --release --example render -- <folder> <file>...
    cargo run --release --example convert -- <folder> <file>...

## Code

The file itself is the document. A change touches only the XML it is about, and
the slides are drawn from there. This is why nothing gets lost.

| File | Job |
| --- | --- |
| `xml.rs`, `package.rs` | The parts of a file |
| `deck.rs` | A presentation and its slides, with undo |
| `edit.rs`, `typing.rs` | Changes to the things on a slide, and to text |
| `scene.rs` | A slide with everything looked up, ready to be drawn |
| `shapes.rs`, `colors.rs`, `style.rs`, `words.rs`, `table.rs`, `chart.rs`, `numbers.rs` | What a scene is made of |
| `images.rs`, `metafile.rs`, `svg.rs` | Pictures, old Windows drawings and icons |
| `render.rs`, `text.rs` | Drawing a scene and its text |
| `widths.rs` | How wide letters are in fonts that are often missing |
| `embedded.rs` | Fonts that come inside a presentation |
| `google.rs`, `canva.rs`, `canva_text.rs`, `canva_table.rs` | What files need to look the same in Google Slides and in Canva |
| `plain.rs`, `drawn.rs` | Simple shapes and pictures in place of what only PowerPoint knows |
| `canvas.rs`, `raster.rs`, `pdf.rs`, `flat.rs` | What to draw on: a picture or a PDF, with fonts for it |
| `blank.rs` | New presentations |
| `open.rs` | Opening files of all kinds |
| `ppt.rs`, `ppt_shapes.rs` | Reading PowerPoint 97 to 2003 |
| `odp.rs`, `odp_shapes.rs`, `odp_paths.rs`, `svm.rs` | Reading OpenDocument, and the drawings in it |
| `convert.rs` | Making a new file out of what these have read |
| `export.rs`, `job.rs` | PDF and pictures, made in the background |
| `document.rs` | What is open, and everything that can be done with it |
| `app.rs` | The window |
| `strip.rs`, `stage.rs`, `inspector.rs` | The list of slides, the slide, and the panel on the right |
| `handles.rs` | Resizing, turning and snapping |
| `clipboard.rs` | What other programs have copied |
| `pictures.rs` | Slides as pictures for the window |
| `show.rs` | Presenting |
| `media.rs`, `player.rs` | Videos and sounds, and what plays them |
| `lang.rs` | All interface text, in every language |
| `theme.rs`, `icon.rs`, `store.rs` | Looks, and what is remembered |

To add a language, add it to `Lang` in `lang.rs` and write one more `Text`. The
compiler lists anything that is missing.

## License

[MIT](LICENSE)

`assets/shapes.xml` describes the shapes that PowerPoint knows. It is a part of the
standard ECMA-376, in the version that comes with
[Apache POI](https://poi.apache.org), which is under the Apache 2.0 license.

`assets/fonts` has [Selawik](https://github.com/microsoft/Selawik) by Microsoft and
[Source Sans](https://github.com/adobe-fonts/source-sans) by Adobe, as they made them.
[Noto Sans SC](https://github.com/notofonts/noto-cjk) by Google and Adobe is there as
well, packed, and only with the letters and weights that are in use. The two files with
`widths` in their name are made of [Merriweather](https://github.com/EbenSorkin/Merriweather4)
and [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic), and only say how wide
letters are. All of them are under the SIL Open Font License 1.1, which is in the same
folder.
