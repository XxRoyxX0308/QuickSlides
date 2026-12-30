//! Draws slides in the background, so that the window never waits for them.

use crate::deck::Deck;
use crate::film::Timing;
use crate::media;
use crate::render::{Prompts, View};
use crate::xml::Element;
use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions, pos2, vec2};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const WORKERS: usize = 3;

/// What a picture is for. Each place keeps its last picture until there is a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Stage,
    /// The small one of a slide.
    Strip(u32),
    /// The large one of a slide, for presenting.
    Show(u32),
    /// An example of a design for new presentations.
    Design(u32),
}

/// Two pictures of a slide are the same if all of this is.
#[derive(Clone)]
struct Key {
    /// The slide and its references, which say what layout it has. Holding on to them means
    /// that their addresses stay their own.
    slide: Option<Arc<Element>>,
    rels: Option<Arc<Element>>,
    index: usize,
    width: u32,
    /// Empty places that say what goes there, except for the one with this id.
    prompts: Option<(Prompts, Option<u32>)>,
    /// Goes up when there is a new picture for a video.
    covers: u32,
}

impl PartialEq for Key {
    fn eq(&self, other: &Key) -> bool {
        let same = |a: &Option<Arc<Element>>, b: &Option<Arc<Element>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same(&self.slide, &other.slide)
            && same(&self.rels, &other.rels)
            && (self.index, self.width, self.covers) == (other.index, other.width, other.covers)
            && self.prompts == other.prompts
    }
}

struct Work {
    place: Place,
    key: Key,
    deck: Deck,
    /// For pictures that move, in milliseconds.
    time: u32,
    /// Only one of the places where something moves: its number, and where it is.
    part: Option<(usize, [u32; 4])>,
}

/// What comes out of it.
struct Drawn {
    place: Place,
    key: Key,
    image: ColorImage,
    time: u32,
    part: Option<usize>,
    parts: Vec<Part>,
}

/// A place on a slide where something moves. It is drawn on its own, over the whole slide.
struct Part {
    /// Left, top, width and height in pixels.
    area: [u32; 4],
    timing: Arc<Timing>,
    texture: Option<TextureHandle>,
    /// The time that is shown, or being drawn.
    time: u32,
    is_done: bool,
}

#[derive(Default)]
struct Queue {
    work: Vec<Work>,
    is_closed: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

struct Entry {
    /// What is shown, or being drawn.
    key: Key,
    texture: Option<TextureHandle>,
    is_done: bool,
    /// The size of the picture in pixels.
    size: [usize; 2],
    parts: Vec<Part>,
}

pub struct Pictures {
    ctx: egui::Context,
    queue: Shared,
    results: Receiver<Drawn>,
    entries: HashMap<Place, Entry>,
    /// What is playing: where, which slide, and since when.
    playing: Option<(Place, u32, f64)>,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let queue = Shared::default();
        let (sender, results) = channel();
        for _ in 0..WORKERS {
            let (queue, sender, ctx) = (queue.clone(), sender.clone(), ctx.clone());
            std::thread::spawn(move || draw_all(&queue, &sender, &ctx));
        }
        Pictures { ctx: ctx.clone(), queue, results, entries: HashMap::new(), playing: None }
    }

    /// The best picture there is right now. If it is not the right one, that is made next.
    pub fn get(
        &mut self,
        place: Place,
        deck: &Deck,
        index: usize,
        width: u32,
        prompts: Option<(Prompts, Option<u32>)>,
    ) -> Option<egui::TextureId> {
        self.receive();
        let (slide, rels) = deck.trees(index);
        let (width, covers) = (width.clamp(16, 8192), media::changes());
        let key = Key { slide, rels, index, width, prompts, covers };
        let is_known = self.entries.get(&place).is_some_and(|entry| entry.key == key);
        if !is_known {
            // While a slide is being changed, what moves on it goes on.
            let time = self.time(place, deck.id(index));
            let entry = self.entries.entry(place).or_insert_with(|| Entry {
                key: key.clone(),
                texture: None,
                is_done: false,
                size: [1, 1],
                parts: Vec::new(),
            });
            (entry.key, entry.is_done) = (key.clone(), false);
            let (queue, bell) = &*self.queue;
            let mut queue = queue.lock().unwrap();
            // Nobody needs the older version any more.
            queue.work.retain(|work| work.place != place);
            queue.work.push(Work { place, key, deck: deck.clone(), time, part: None });
            bell.notify_one();
        }
        self.entries.get(&place)?.texture.as_ref().map(TextureHandle::id)
    }

    /// How long a slide has been playing, in milliseconds.
    fn time(&self, place: Place, slide: u32) -> u32 {
        let now = self.ctx.input(|i| i.time);
        let start = self.playing.filter(|playing| (playing.0, playing.1) == (place, slide));
        start.map_or(0, |(.., start)| ((now - start) * 1000.0) as u32)
    }

    /// Lets the pictures on a slide move, on top of the slide in this frame. They begin when
    /// another slide has been shown before.
    pub fn play(&mut self, painter: &egui::Painter, place: Place, deck: &Deck, index: usize, frame: Rect) {
        let slide = deck.id(index);
        if self.playing.is_none_or(|playing| (playing.0, playing.1) != (place, slide)) {
            self.playing = Some((place, slide, self.ctx.input(|i| i.time)));
        }
        let now = self.time(place, slide);
        let Some(entry) = self.entries.get_mut(&place) else { return };
        let scale = frame.size() / vec2(entry.size[0] as f32, entry.size[1] as f32);
        for (number, part) in entry.parts.iter_mut().enumerate() {
            if let Some(texture) = &part.texture {
                let [left, top, width, height] = part.area.map(|v| v as f32);
                let area = Rect::from_min_size(
                    frame.min + vec2(left, top) * scale,
                    vec2(width, height) * scale,
                );
                let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(texture.id(), area, all, Color32::WHITE);
            }
            let (wanted, next) = part.timing.at(now);
            if let Some(next) = next {
                self.ctx.request_repaint_after(Duration::from_millis((next - now) as u64));
            }
            // One after the other: a slow computer leaves some out.
            if entry.is_done && part.is_done && part.timing.at(part.time).0 != wanted {
                (part.time, part.is_done) = (now, false);
                let (key, deck, part) = (entry.key.clone(), deck.clone(), Some((number, part.area)));
                let (queue, bell) = &*self.queue;
                queue.lock().unwrap().work.push(Work { place, key, deck, time: now, part });
                bell.notify_one();
            }
        }
    }

    fn receive(&mut self) {
        while let Ok(Drawn { place, key, image, time, part, parts }) = self.results.try_recv() {
            let Some(entry) = self.entries.get_mut(&place) else { continue };
            let is_current = entry.key == key;
            let texture = match part {
                Some(number) => {
                    let part = entry.parts.get_mut(number).filter(|part| part.time == time);
                    let Some(part) = part.filter(|_| is_current) else { continue };
                    part.is_done = true;
                    &mut part.texture
                }
                None => {
                    // An older version is still better than nothing while the new one is on its way.
                    if !is_current && entry.is_done {
                        continue;
                    }
                    entry.is_done |= is_current;
                    (entry.size, entry.parts) = (image.resolution(), parts);
                    &mut entry.texture
                }
            };
            match texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    let name = format!("{place:?}");
                    *texture = Some(self.ctx.load_texture(name, image, TextureOptions::LINEAR));
                }
            }
        }
    }

    /// Forgets all pictures, for another file.
    pub fn clear(&mut self) {
        self.queue.0.lock().unwrap().work.clear();
        self.entries.clear();
        self.playing = None;
    }

    /// Forgets all large pictures except the ones of these slides.
    pub fn keep_shown(&mut self, slides: &[u32]) {
        self.entries.retain(|place, _| !matches!(place, Place::Show(id) if !slides.contains(id)));
    }

    /// True when all pictures on screen are ready. Used by tests.
    pub fn is_idle(&mut self) -> bool {
        self.receive();
        self.entries.values().all(|entry| entry.is_done)
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        let (queue, bell) = &*self.queue;
        let mut queue = queue.lock().unwrap();
        queue.work.clear();
        queue.is_closed = true;
        bell.notify_all();
    }
}

fn draw_all(shared: &Shared, sender: &Sender<Drawn>, ctx: &egui::Context) {
    let (queue, bell) = &**shared;
    loop {
        let work = {
            let mut queue = queue.lock().unwrap();
            loop {
                if queue.is_closed {
                    return;
                }
                // Large pictures first, and otherwise the ones asked for last.
                let large = queue.work.iter().rposition(|w| matches!(w.place, Place::Stage | Place::Show(_)));
                let next = large.or(queue.work.len().checked_sub(1));
                if let Some(next) = next {
                    break queue.work.remove(next);
                }
                queue = bell.wait(queue).unwrap();
            }
        };
        let Work { place, key, deck, time, part } = work;
        let draw = || {
            let scene = deck.scene(key.index);
            let area = part.map(|part| part.1);
            let view = View { width: key.width, prompts: key.prompts, time, part: area };
            view.picture(&deck.package, &scene)
        };
        // A slide that cannot be drawn must not take the whole program down.
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw));
        let (image, moving) = match drawn {
            Ok((pixels, moving)) => {
                let size = [pixels.width() as usize, pixels.height() as usize];
                (ColorImage::from_rgba_premultiplied(size, pixels.data()), moving)
            }
            Err(_) => (ColorImage::filled([16, 9], Color32::WHITE), Vec::new()),
        };
        let parts = moving.into_iter().filter_map(|moving| {
            let area = moving.place.round_out()?;
            let [left, top] = [area.left(), area.top()].map(|v| v.max(0) as u32);
            let area = [left, top, area.width(), area.height()];
            Some(Part { area, timing: moving.timing, texture: None, time, is_done: true })
        });
        let (parts, part) = (parts.collect(), part.map(|part| part.0));
        if sender.send(Drawn { place, key, image, time, part, parts }).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
