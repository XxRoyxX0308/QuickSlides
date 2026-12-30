//! Pictures that move: GIF files with several frames.

use crate::images::MAX_SIDE;
use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod, Repeat};
use image::RgbaImage;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

/// How many files stay open.
const MAX_OPEN: usize = 8;

type Reader = Decoder<Cursor<Arc<[u8]>>>;

/// When the frames of a picture are shown. All times are in milliseconds.
#[derive(Debug)]
pub struct Timing {
    /// The end of each frame.
    ends: Vec<u32>,
    /// How often they are shown, or `None` for a picture that never stops.
    rounds: Option<u32>,
}

impl Timing {
    /// Reads how long each frame takes. `None` for pictures that do not move.
    pub fn read(file: &Arc<[u8]>) -> Option<Timing> {
        if !file.starts_with(b"GIF8") {
            return None;
        }
        let mut options = DecodeOptions::new();
        options.skip_frame_decoding(true);
        let mut reader = options.read_info(Cursor::new(file.clone())).ok()?;
        if reader.width().max(reader.height()) as u32 > MAX_SIDE {
            return None;
        }
        let (mut ends, mut end) = (Vec::new(), 0u32);
        // A damaged file moves as far as it can be read.
        while let Ok(Some(frame)) = reader.next_frame_info() {
            // Browsers show frames without a real time for this long, too.
            let time = if frame.delay <= 1 { 100 } else { frame.delay as u32 * 10 };
            end = end.saturating_add(time);
            ends.push(end);
        }
        let rounds = match reader.repeat() {
            Repeat::Infinite => None,
            Repeat::Finite(more) => Some(more as u32 + 1),
        };
        (ends.len() > 1).then_some(Timing { ends, rounds })
    }

    /// The frame at a time, and the time of the next one if there is one.
    pub fn at(&self, time: u32) -> (usize, Option<u32>) {
        let last = self.ends.len() - 1;
        let whole = self.ends[last];
        let round = time / whole;
        if self.rounds.is_some_and(|rounds| round >= rounds) {
            return (last, None);
        }
        let inside = time % whole;
        let frame = self.ends.partition_point(|end| *end <= inside);
        let is_end = frame == last && self.rounds == Some(round + 1);
        (frame, (!is_end).then(|| (time - inside).saturating_add(self.ends[frame])))
    }
}

/// An open file. Frames only say what changes, so they have to be read one after the other.
struct Film {
    reader: Reader,
    /// How many frames were read.
    count: usize,
    canvas: RgbaImage,
    /// What to do before the next frame: the place of the last one, and what was there before if
    /// that comes back.
    leaving: Option<([u32; 4], Option<RgbaImage>)>,
}

impl Film {
    fn open(file: &Arc<[u8]>) -> Option<Film> {
        let reader = read(file)?;
        let canvas = RgbaImage::new(reader.width() as u32, reader.height() as u32);
        Some(Film { reader, count: 0, canvas, leaving: None })
    }

    fn go_to(&mut self, file: &Arc<[u8]>, frame: usize) -> Option<()> {
        if frame + 1 < self.count {
            *self = Film::open(file)?;
        }
        while self.count <= frame {
            self.next()?;
        }
        Some(())
    }

    fn next(&mut self) -> Option<()> {
        let frame = self.reader.read_next_frame().ok()??;
        match self.leaving.take() {
            Some((_, Some(before))) => self.canvas = before,
            Some(([left, top, right, bottom], None)) => {
                for y in top..bottom {
                    (left..right).for_each(|x| self.canvas.put_pixel(x, y, image::Rgba([0; 4])));
                }
            }
            None => {}
        }
        let (width, height) = self.canvas.dimensions();
        let (left, top) = (frame.left as u32, frame.top as u32);
        let place = [
            left.min(width),
            top.min(height),
            (left + frame.width as u32).min(width),
            (top + frame.height as u32).min(height),
        ];
        self.leaving = match frame.dispose {
            DisposalMethod::Any | DisposalMethod::Keep => None,
            DisposalMethod::Background => Some((place, None)),
            DisposalMethod::Previous => Some((place, Some(self.canvas.clone()))),
        };
        let rows = frame.buffer.chunks_exact((frame.width as usize * 4).max(4));
        for (y, row) in (place[1]..place[3]).zip(rows) {
            for (x, pixel) in (place[0]..place[2]).zip(row.as_chunks::<4>().0) {
                if pixel[3] > 0 {
                    self.canvas.put_pixel(x, y, image::Rgba(*pixel));
                }
            }
        }
        self.count += 1;
        Some(())
    }
}

fn read(file: &Arc<[u8]>) -> Option<Reader> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.read_info(Cursor::new(file.clone())).ok()
}

/// Holding on to the file means that its address stays its own.
type Open = (Arc<[u8]>, Arc<Mutex<Film>>);

/// One frame of a file.
pub fn frame(file: &Arc<[u8]>, index: usize) -> Option<RgbaImage> {
    static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());
    let film = {
        let mut open = OPEN.lock().unwrap();
        let film = match open.iter().position(|known| Arc::ptr_eq(&known.0, file)) {
            Some(known) => open.remove(known).1,
            None => Arc::new(Mutex::new(Film::open(file)?)),
        };
        // The last one is the one used most recently.
        open.push((file.clone(), film.clone()));
        let too_many = open.len().saturating_sub(MAX_OPEN);
        open.drain(..too_many);
        film
    };
    let mut film = film.lock().unwrap_or_else(|broken| broken.into_inner());
    film.go_to(file, index)?;
    Some(film.canvas.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gif::{Encoder, Frame};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const NONE: [u8; 4] = [0; 4];

    /// Frames of 4 x 1 pixels: the place at the left, a color for each pixel, and how it leaves.
    fn film(frames: &[(u16, &[[u8; 4]], DisposalMethod, u16)], repeat: Repeat) -> Arc<[u8]> {
        let mut bytes = Vec::new();
        let mut encoder = Encoder::new(&mut bytes, 4, 1, &[]).unwrap();
        encoder.set_repeat(repeat).unwrap();
        for (left, pixels, dispose, delay) in frames {
            let mut frame = Frame::from_rgba(pixels.len() as u16, 1, &mut pixels.concat());
            (frame.left, frame.dispose, frame.delay) = (*left, *dispose, *delay);
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        bytes.into()
    }

    #[test]
    fn frames_build_on_each_other() {
        let file = film(
            &[
                (0, &[RED; 4], DisposalMethod::Keep, 5),
                (1, &[BLUE, NONE], DisposalMethod::Previous, 5),
                (3, &[BLUE], DisposalMethod::Background, 5),
                (0, &[BLUE], DisposalMethod::Keep, 5),
            ],
            Repeat::Infinite,
        );
        let row = |index| frame(&file, index).unwrap().pixels().map(|p| p.0).collect::<Vec<_>>();
        let all = [
            [RED, RED, RED, RED],
            [RED, BLUE, RED, RED],
            [RED, RED, RED, BLUE],
            [BLUE, RED, RED, NONE],
        ];
        // Also when going back, and when leaving some out.
        for index in [0, 1, 2, 3, 0, 2, 1, 3, 3] {
            assert_eq!(row(index), all[index], "frame {index}");
        }
        assert!(frame(&file, 4).is_none());
    }

    #[test]
    fn frames_have_their_time() {
        let one = |delay| (0, &[RED; 4][..], DisposalMethod::Keep, delay);
        let forever = Timing::read(&film(&[one(5), one(0), one(20)], Repeat::Infinite)).unwrap();
        assert_eq!(forever.at(0), (0, Some(50)));
        assert_eq!(forever.at(50), (1, Some(150)));
        assert_eq!(forever.at(349), (2, Some(350)));
        assert_eq!(forever.at(350), (0, Some(400)));
        assert_eq!(forever.at(35_050), (1, Some(35_150)));

        let twice = Timing::read(&film(&[one(5), one(5)], Repeat::Finite(1))).unwrap();
        assert_eq!(twice.at(99), (1, Some(100)));
        assert_eq!(twice.at(120), (0, Some(150)));
        assert_eq!((twice.at(160), twice.at(9999)), ((1, None), (1, None)));

        assert!(Timing::read(&film(&[one(5)], Repeat::Infinite)).is_none());
        assert!(Timing::read(&Arc::from(&b"GIF89a"[..])).is_none());
    }
}
