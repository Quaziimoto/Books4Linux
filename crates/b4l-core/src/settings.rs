//! Reading settings. Global defaults live in `config.toml`; each book stores a
//! sparse [`SettingsOverride`] (only the fields the user changed for that
//! book). The effective settings are `global.resolve(&override)`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alignment {
    Left,
    #[default]
    Justify,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    Paged,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Margins {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

impl Default for Margins {
    fn default() -> Self {
        Self { top: 48.0, bottom: 48.0, left: 32.0, right: 32.0 }
    }
}

/// `#rrggbb` colours, kept as strings so the config stays hand-editable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorScheme {
    pub text: String,
    pub background: String,
    pub accent: String,
    /// Default highlight colour for new highlights.
    pub highlight: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "name")]
pub enum Theme {
    /// Follow the desktop light/dark preference (libadwaita StyleManager).
    #[default]
    System,
    Light,
    Dark,
    Sepia,
    HighContrast,
    Custom(ColorScheme),
}

impl Theme {
    pub fn colors(&self, system_dark: bool) -> ColorScheme {
        let c = |t: &str, b: &str, a: &str, h: &str| ColorScheme {
            text: t.into(),
            background: b.into(),
            accent: a.into(),
            highlight: h.into(),
        };
        match self {
            Theme::System if system_dark => Theme::Dark.colors(true),
            Theme::System => Theme::Light.colors(false),
            Theme::Light => c("#1e1e1e", "#fbfbf8", "#3584e4", "#f8e45c80"),
            Theme::Dark => c("#d8d8d4", "#1d1d20", "#78aeed", "#c6a10060"),
            Theme::Sepia => c("#433422", "#f4ecd8", "#a05a2c", "#e5a50a60"),
            Theme::HighContrast => c("#ffffff", "#000000", "#ffff00", "#0066ff"),
            Theme::Custom(s) => s.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingSettings {
    pub font_family: String,
    /// Points.
    pub font_size: f32,
    /// Multiple of font size.
    pub line_height: f32,
    /// Extra spacing in em.
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// Extra space between paragraphs, in em.
    pub paragraph_spacing: f32,
    pub first_line_indent: f32,
    pub alignment: Alignment,
    /// Maximum text column width in average characters ("measure").
    /// Typographic sweet spot is 60-75.
    pub max_line_chars: u32,
    pub margins: Margins,
    pub theme: Theme,
    pub view_mode: ViewMode,
    pub hyphenation: bool,
    /// Show two pages side by side in paged mode when the window is wide.
    pub two_page_spread: bool,
    /// Show running headers/footers/page numbers removed by reflow (debug aid).
    pub show_page_furniture: bool,
}

impl Default for ReadingSettings {
    fn default() -> Self {
        Self {
            font_family: "Serif".into(),
            font_size: 13.0,
            line_height: 1.5,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            paragraph_spacing: 0.6,
            first_line_indent: 0.0,
            alignment: Alignment::Justify,
            max_line_chars: 70,
            margins: Margins::default(),
            theme: Theme::System,
            view_mode: ViewMode::Paged,
            hyphenation: true,
            two_page_spread: false,
            show_page_furniture: false,
        }
    }
}

/// Generates the sparse override type and the merge from one field list, so
/// adding a setting cannot forget the override side.
macro_rules! overridable {
    ($($field:ident : $ty:ty),* $(,)?) => {
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(default)]
        pub struct SettingsOverride {
            $(#[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<$ty>,)*
        }

        impl ReadingSettings {
            pub fn resolve(&self, o: &SettingsOverride) -> ReadingSettings {
                let mut s = self.clone();
                $(if let Some(v) = &o.$field { s.$field = v.clone(); })*
                s
            }

            /// The override that turns `self` (global) into `effective`.
            pub fn diff(&self, effective: &ReadingSettings) -> SettingsOverride {
                SettingsOverride {
                    $($field: (self.$field != effective.$field).then(|| effective.$field.clone()),)*
                }
            }
        }
    };
}

overridable! {
    font_family: String,
    font_size: f32,
    line_height: f32,
    letter_spacing: f32,
    word_spacing: f32,
    paragraph_spacing: f32,
    first_line_indent: f32,
    alignment: Alignment,
    max_line_chars: u32,
    margins: Margins,
    theme: Theme,
    view_mode: ViewMode,
    hyphenation: bool,
    two_page_spread: bool,
    show_page_furniture: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_round_trip() {
        let global = ReadingSettings::default();
        let mut per_book = global.clone();
        per_book.font_size = 18.0;
        per_book.theme = Theme::Sepia;
        let o = global.diff(&per_book);
        assert_eq!(o.font_size, Some(18.0));
        assert_eq!(o.line_height, None);
        assert_eq!(global.resolve(&o), per_book);
        // Sparse JSON: only changed fields are stored.
        let json = serde_json::to_string(&o).unwrap();
        assert_eq!(json, r#"{"font_size":18.0,"theme":{"name":"sepia"}}"#);
    }
}
