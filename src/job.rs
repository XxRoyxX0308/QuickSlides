//! Long work in the background, with progress and a way to stop it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Cancelled,
    Other(String),
}

pub fn other(error: impl std::fmt::Display) -> Failure {
    Failure::Other(error.to_string())
}

/// What a worker and the window both see.
#[derive(Default)]
pub struct Shared {
    /// Tenths of a percent.
    progress: AtomicU32,
    cancel: AtomicBool,
}

impl Shared {
    pub fn report(&self, share: f64) {
        self.progress.store((share.clamp(0.0, 1.0) * 1000.0) as u32, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

type Outcome<T> = Arc<Mutex<Option<Result<T, Failure>>>>;

/// Dropping it stops the work.
pub struct Job<T> {
    shared: Arc<Shared>,
    outcome: Outcome<T>,
}

impl<T: Send + 'static> Job<T> {
    pub fn start(work: impl FnOnce(&Shared) -> Result<T, Failure> + Send + 'static) -> Job<T> {
        let job = Job { shared: Arc::default(), outcome: Arc::default() };
        let (shared, outcome) = (job.shared.clone(), job.outcome.clone());
        std::thread::spawn(move || {
            let result = work(&shared);
            *outcome.lock().unwrap() = Some(result);
        });
        job
    }
}

impl<T> Job<T> {
    pub fn progress(&self) -> f32 {
        self.shared.progress.load(Relaxed) as f32 / 1000.0
    }

    pub fn cancel(&self) {
        self.shared.cancel.store(true, Relaxed);
    }

    /// Available once.
    pub fn take_outcome(&self) -> Option<Result<T, Failure>> {
        self.outcome.lock().unwrap().take()
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}
