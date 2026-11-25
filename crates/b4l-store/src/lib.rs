//! Persistence: `config.toml` (global defaults + keybindings), the SQLite
//! library (books, progress, per-book settings, bookmarks, annotations), and
//! the reflowed-document cache.

pub mod cache;
pub mod config;
pub mod library;

use directories::ProjectDirs;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error("config: {0}")]
    Config(String),
    #[error("serialisation: {0}")]
    Serde(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// XDG locations (~/.config/books4linux, ~/.local/share/books4linux,
/// ~/.cache/books4linux). Flatpak remaps these automatically.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config_file: PathBuf,
    pub database: PathBuf,
    pub cache_dir: PathBuf,
}

impl Paths {
    pub fn xdg() -> Option<Self> {
        let d = ProjectDirs::from("io.github", "books4linux", "books4linux")?;
        Some(Self {
            config_file: d.config_dir().join("config.toml"),
            database: d.data_dir().join("library.sqlite3"),
            cache_dir: d.cache_dir().join("documents"),
        })
    }
}
