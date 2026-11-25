use crate::{Result, StoreError};
use b4l_core::keymap::Action;
use b4l_core::settings::ReadingSettings;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Global reading defaults; books store sparse overrides in the library.
    pub reading: ReadingSettings,
    pub library: LibraryConfig,
    /// Extra/replacement bindings: `"C-f" = "next-page"`, `"g t" = "toggle-toc"`.
    pub keys: BTreeMap<String, Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    /// Folders scanned for PDFs on startup (and watched while running).
    pub watch_dirs: Vec<PathBuf>,
    /// Command offered for scanned PDFs; `{in}`/`{out}` are substituted.
    pub ocr_command: String,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self { watch_dirs: Vec::new(), ocr_command: "ocrmypdf --skip-text --deskew {in} {out}".into() }
    }
}

impl Config {
    /// Missing file => defaults. A malformed file is an error (never silently
    /// overwrite a user's hand-edited config).
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(s) => toml::from_str(&s).map_err(|e| StoreError::Config(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomic write (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let s = toml::to_string_pretty(self).map_err(|e| StoreError::Config(e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, s)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_partial_hand_written_config() {
        let c: Config = toml::from_str(
            r##"
            [reading]
            font_family = "Literata"
            font_size = 15.0
            alignment = "left"
            theme = { name = "custom", text = "#222222", background = "#fffff0", accent = "#aa3300", highlight = "#ffee0080" }

            [reading.margins]
            top = 60.0
            bottom = 60.0
            left = 40.0
            right = 40.0

            [keys]
            "C-f" = "next-page"
            "g t" = "toggle-toc"
            "##,
        )
        .unwrap();
        assert_eq!(c.reading.font_size, 15.0);
        assert_eq!(c.reading.line_height, ReadingSettings::default().line_height, "unspecified keeps default");
        assert_eq!(c.keys["g t"], Action::ToggleToc);
        let round: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert_eq!(round, c);
    }
}
