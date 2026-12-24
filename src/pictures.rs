//! Draws slides in the background, so that the window never waits for them.

use crate::deck::Deck;
use crate::render::{self, Prompts};
use crate::xml::Element;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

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
            && (self.index, self.width, self.prompts) == (other.index, other.width, other.prompts)
    }
}

struct Work {
    place: Place,
    key: Key,
    deck: Deck,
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
}

pub struct Pictures {
    ctx: egui::Context,
    queue: Shared,
    results: Receiver<(Place, Key, ColorImage)>,
    entries: HashMap<Place, Entry>,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let queue = Shared::default();
        let (sender, results) = channel();
        for _ in 0..WORKERS {
            let (queue, sender, ctx) = (queue.clone(), sender.clone(), ctx.clone());
            std::thread::spawn(move || draw_all(&queue, &sender, &ctx));
        }
        Pictures { ctx: ctx.clone(), queue, results, entries: HashMap::new() }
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
        let key = Key { slide, rels, index, width: width.clamp(16, 8192), prompts };
        let is_known = self.entries.get(&place).is_some_and(|entry| entry.key == key);
        if !is_known {
            let old = self.entries.remove(&place);
            let texture = old.and_then(|entry| entry.texture);
            self.entries.insert(place, Entry { key: key.clone(), texture, is_done: false });
            let (queue, bell) = &*self.queue;
            let mut queue = queue.lock().unwrap();
            // Nobody needs the older version any more.
            queue.work.retain(|work| work.place != place);
            queue.work.push(Work { place, key, deck: deck.clone() });
            bell.notify_one();
        }
        self.entries.get(&place)?.texture.as_ref().map(TextureHandle::id)
    }

    fn receive(&mut self) {
        while let Ok((place, key, image)) = self.results.try_recv() {
            let Some(entry) = self.entries.get_mut(&place) else { continue };
            // An older version is still better than nothing while the new one is on its way.
            entry.is_done |= entry.key == key;
            if entry.key != key && entry.is_done {
                continue;
            }
            match &mut entry.texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    let name = format!("{place:?}");
                    entry.texture = Some(self.ctx.load_texture(name, image, TextureOptions::LINEAR));
                }
            }
        }
    }

    /// Forgets all pictures, for another file.
    pub fn clear(&mut self) {
        self.queue.0.lock().unwrap().work.clear();
        self.entries.clear();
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

fn draw_all(shared: &Shared, sender: &Sender<(Place, Key, ColorImage)>, ctx: &egui::Context) {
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
        let Work { place, key, deck } = work;
        let draw = || {
            let scene = deck.scene(key.index);
            render::picture_with(&deck.package, &scene, key.width, key.prompts)
        };
        // A slide that cannot be drawn must not take the whole program down.
        let pixels = std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw));
        let image = match pixels {
            Ok(pixels) => {
                let size = [pixels.width() as usize, pixels.height() as usize];
                ColorImage::from_rgba_premultiplied(size, pixels.data())
            }
            Err(_) => ColorImage::filled([16, 9], egui::Color32::WHITE),
        };
        if sender.send((place, key, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
