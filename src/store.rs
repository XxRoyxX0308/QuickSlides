//! Remembers settings and the files that were opened last.

use crate::lang::Lang;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const MAX_RECENT: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    /// The last one first.
    pub recent: Vec<PathBuf>,
    pub shows_notes: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { lang: Lang::default(), recent: Vec::new(), shows_notes: true }
    }
}

impl Settings {
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|known| known != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(MAX_RECENT);
    }
}

/// A folder with a small JSON file.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    pub fn default_dir() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(base).join("QuickSlides"))
    }

    pub fn load(&self) -> Settings {
        let bytes = std::fs::read(self.dir.join("settings.json")).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(settings)?;
        crate::export::save(&self.dir.join("settings.json"), &bytes)
    }
}

/// The end of a long path, which says more than its start.
pub fn short_path(path: &str, most: usize) -> String {
    let count = path.chars().count();
    if count <= most {
        return path.to_owned();
    }
    let end: String = path.chars().skip(count - most).collect();
    // Begins with a whole folder if there is one.
    let start = end.find(['\\', '/']).unwrap_or(0);
    format!("…{}", &end[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_are_listed_once() {
        let mut settings = Settings::default();
        for name in ["a", "b", "a", "c", "d", "e", "f", "g", "h", "i"] {
            settings.remember(Path::new(name));
        }
        assert_eq!(settings.recent.len(), MAX_RECENT);
        assert_eq!(settings.recent[0], Path::new("i"));
        settings.remember(Path::new("g"));
        assert_eq!(settings.recent[..3], ["g", "i", "h"].map(PathBuf::from));
    }

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(short_path("C:\\Talks", 20), "C:\\Talks");
        assert_eq!(short_path("C:\\Users\\me\\Documents\\Talks", 18), "…\\Documents\\Talks");
    }
}
