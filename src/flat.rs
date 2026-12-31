//! Fonts for PDF files. Programs that show a PDF do not all put loose strokes into their places, so
//! this makes a font in which every letter is complete.

use crate::raster::{self, OUTLINE_SIZE};
use parley::FontData;
use rayon::prelude::*;
use skrifa::raw::TableProvider;
use skrifa::{GlyphId, Tag};
use tiny_skia::{Path, PathSegment};

/// Letters are described with this many steps. That is finer than older fonts are.
const UNITS: u16 = 2048;

/// This many letters are made in one go.
const SOME: usize = 500;

/// A font file with the same letters, for a font with loose strokes. Others do not need one.
pub fn assemble(data: &FontData) -> Option<Vec<u8>> {
    let font = raster::open_font(data)?;
    if raster::with_assembler(data, &font, |assembler| assembler.is_none()) {
        return None;
    }
    let old_units = font.head().ok()?.units_per_em().max(1) as f32;
    let scale = UNITS as f32 / old_units;
    let count = font.maxp().ok()?.num_glyphs();

    let some = |first: u32| -> Vec<Vec<u8>> {
        let assembler = raster::assembler(&font);
        let draw = |glyph| {
            let whole = assembler.as_ref().and_then(|assembler| raster::draw_assembled(&font, glyph, assembler));
            whole.or_else(|| raster::draw_outline(&font, glyph, OUTLINE_SIZE, &[]))
        };
        let glyphs = (first..count as u32).take(SOME).map(GlyphId::new);
        glyphs.map(|glyph| draw(glyph).map_or(Vec::new(), |path| simple(&path))).collect()
    };
    let firsts: Vec<u32> = (0..count as u32).step_by(SOME).collect();
    let (mut letters, mut places, mut sides) = (Vec::new(), vec![0u32], Vec::new());
    for letter in firsts.into_par_iter().flat_map_iter(some).collect::<Vec<_>>() {
        // Where it begins at the left.
        sides.push(letter.get(2..4).map_or(0, |side| i16::from_be_bytes([side[0], side[1]])));
        letters.extend(letter);
        letters.resize(letters.len().next_multiple_of(4), 0);
        places.push(letters.len() as u32);
    }

    let table = |name: &[u8; 4]| font.table_data(Tag::new(name)).map(|data| data.as_bytes().to_vec());
    let scaled = |table: &mut [u8], at: usize| {
        if let Some(pair) = table.get_mut(at..at + 2) {
            let value = i16::from_be_bytes([pair[0], pair[1]]) as f32 * scale;
            pair.copy_from_slice(&(value.round() as i16).to_be_bytes());
        }
    };
    let mut head = table(b"head").filter(|head| head.len() >= 54)?;
    head[8..12].fill(0);
    head[18..20].copy_from_slice(&UNITS.to_be_bytes());
    (36..44).step_by(2).for_each(|at| scaled(&mut head, at));
    // Places take four bytes each.
    head[50..52].copy_from_slice(&1u16.to_be_bytes());
    let mut hhea = table(b"hhea").filter(|hhea| hhea.len() >= 36)?;
    (4..18).step_by(2).for_each(|at| scaled(&mut hhea, at));
    // Every letter has its width and where it begins. Programs move letters that do not begin there.
    let old = table(b"hmtx")?;
    let wide = (u16::from_be_bytes([hhea[34], hhea[35]]) as usize).max(1);
    hhea[34..36].copy_from_slice(&count.to_be_bytes());
    let mut hmtx = Vec::with_capacity(count as usize * 4);
    for (glyph, side) in sides.iter().enumerate() {
        let at = glyph.min(wide - 1) * 4;
        let width = old.get(at..at + 2).map_or(0, |pair| u16::from_be_bytes([pair[0], pair[1]]));
        hmtx.extend(((width as f32 * scale).round() as u16).to_be_bytes());
        hmtx.extend(side.to_be_bytes());
    }
    // Without programs, and with room for letters of any kind.
    let mut maxp = vec![0, 1, 0, 0];
    maxp.extend(count.to_be_bytes());
    for value in [4000u16, 400, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0] {
        maxp.extend(value.to_be_bytes());
    }
    let mut post = vec![0, 3, 0, 0];
    post.resize(32, 0);
    let mut tables = vec![
        (*b"glyf", letters),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", places.iter().flat_map(|place| place.to_be_bytes()).collect()),
        (*b"maxp", maxp),
        (*b"post", post),
    ];
    for name in [b"OS/2", b"cmap", b"name"] {
        tables.extend(table(name).map(|data| (*name, data)));
    }
    tables.sort_by_key(|(name, _)| *name);
    Some(file(&tables))
}

fn file(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let count = tables.len() as u16;
    let power = count.ilog2() as u16;
    let mut out = vec![0, 1, 0, 0];
    for value in [count, 16 << power, power, count * 16 - (16 << power)] {
        out.extend(value.to_be_bytes());
    }
    let mut place = 12 + 16 * tables.len();
    for (name, data) in tables {
        let words = data.chunks(4).map(|chunk| {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            u32::from_be_bytes(word)
        });
        out.extend(name);
        out.extend(words.fold(0u32, u32::wrapping_add).to_be_bytes());
        out.extend((place as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        place += data.len().next_multiple_of(4);
    }
    for (_, data) in tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// A letter as fonts describe it: points on its outline, and points that pull at it.
fn simple(path: &Path) -> Vec<u8> {
    let mut points: Vec<(i16, i16, bool)> = Vec::new();
    let mut ends: Vec<u16> = Vec::new();
    let scale = UNITS as f32 / OUTLINE_SIZE;
    // Fonts count upwards.
    let place = |p: tiny_skia::Point| ((p.x * scale).round() as i16, (-p.y * scale).round() as i16);
    for segment in path.segments() {
        let mut add = |p, is_on| {
            let (x, y) = place(p);
            points.push((x, y, is_on));
        };
        match segment {
            PathSegment::MoveTo(p) | PathSegment::LineTo(p) => add(p, true),
            PathSegment::QuadTo(a, p) => {
                add(a, false);
                add(p, true);
            }
            // Fonts with strokes in them never have these.
            PathSegment::CubicTo(_, _, p) => add(p, true),
            PathSegment::Close => {
                // The way back to the start is not written down.
                let start = ends.last().map_or(0, |end| *end as usize + 1);
                if points.len() > start + 1 && points[start] == points[points.len() - 1] {
                    points.pop();
                }
                ends.push(points.len() as u16 - 1);
            }
        }
    }
    let side = |pick: fn(&(i16, i16, bool)) -> i16| points.iter().map(pick);
    let bounds = [side(|p| p.0).min(), side(|p| p.1).min(), side(|p| p.0).max(), side(|p| p.1).max()];
    let mut out = (ends.len() as i16).to_be_bytes().to_vec();
    bounds.iter().for_each(|side| out.extend(side.unwrap_or(0).to_be_bytes()));
    ends.iter().for_each(|end| out.extend(end.to_be_bytes()));
    // No program.
    out.extend([0, 0]);
    out.extend(points.iter().map(|p| p.2 as u8));
    for pick in [|p: &(i16, i16, bool)| p.0, |p: &(i16, i16, bool)| p.1] {
        let mut last = 0i16;
        for point in &points {
            out.extend(pick(point).wrapping_sub(last).to_be_bytes());
            last = pick(point);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use skrifa::MetadataProvider;
    use tiny_skia::PathBuilder;

    #[test]
    fn loose_strokes_are_put_together() {
        let open = |file: Vec<u8>| FontData::new(file.into(), 0);
        let read = |name: &str| std::fs::read(format!(r"C:\Windows\Fonts\{name}")).map(open);
        // Kai does not come with every Windows.
        let (Ok(arial), Ok(kai)) = (read("arial.ttf"), read("kaiu.ttf")) else { return };
        assert!(assemble(&arial).is_none());
        let whole = open(assemble(&kai).unwrap());
        let bounds = |data: &FontData, letter: char| {
            let font = raster::open_font(data).unwrap();
            let glyph = font.charmap().map(letter).unwrap();
            let sides = |path: &Path| [path.bounds().left(), path.bounds().top(), path.bounds().right(), path.bounds().bottom()];
            let loose = raster::draw_outline(&font, glyph, OUTLINE_SIZE, &[]).unwrap();
            (sides(&raster::outline(data, &font, glyph, &[]).unwrap()), sides(&loose))
        };
        let far = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        for letter in ['\u{9663}', '\u{8A9E}', '\u{8B66}', 'A'] {
            let (seen, loose) = bounds(&kai, letter);
            // Below the line of the font, or wider than the letter, if the strokes are loose.
            assert!(letter == 'A' || far(seen, loose) > 20.0, "{letter}: {seen:?} {loose:?}");
            // The new font has nothing that needs a program.
            let (again, plain) = bounds(&whole, letter);
            assert!(far(again, seen) < 1.0 && far(plain, seen) < 1.0, "{letter}: {seen:?} {again:?} {plain:?}");
        }
    }

    #[test]
    fn letters_are_written_as_points() {
        let mut path = PathBuilder::new();
        path.move_to(0.0, 0.0);
        path.quad_to(500.0, -1000.0, 1000.0, 0.0);
        path.line_to(0.0, 0.0);
        path.close();
        let letter = simple(&path.finish().unwrap());
        // One line around, and three points.
        assert_eq!(letter[..2], [0, 1]);
        assert_eq!(letter[2..10], [0, 0, 0, 0, 8, 0, 8, 0]);
        assert_eq!(letter[10..17], [0, 2, 0, 0, 1, 0, 1]);
    }
}
