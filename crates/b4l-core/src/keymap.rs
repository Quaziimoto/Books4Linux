//! Vim-style key handling, independent of GTK. The UI translates key events to
//! strings ("j", "G", "C-d", "space", "S-space") and feeds them here; we
//! handle counts ("5j"), multi-key sequences ("gg", "ma", "'a") and return an
//! [`Action`]. Bindings are user-configurable via `[keys]` in config.toml.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Unit variants are bindable from config by kebab-case name, e.g.
/// `"C-f" = "next-page"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    ScrollDown,
    ScrollUp,
    HalfPageDown,
    HalfPageUp,
    NextPage,
    PrevPage,
    NextChapter,
    PrevChapter,
    Top,
    Bottom,
    /// Go to `count` percent (e.g. `50%`), from the count prefix.
    Percent,
    Search,
    SearchNext,
    SearchPrev,
    ToggleToc,
    ToggleBookmark,
    ToggleViewMode,
    ToggleOriginalPage,
    VisualMode,
    Highlight,
    Annotate,
    FontBigger,
    FontSmaller,
    CycleTheme,
    SetMark(char),
    JumpMark(char),
    JumpBack,
    Library,
    CommandLine,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub action: Action,
    pub count: Option<u32>,
}

pub struct Keymap {
    bindings: HashMap<Vec<String>, Action>,
    pending: Vec<String>,
    count: Option<u32>,
}

pub fn default_bindings() -> Vec<(&'static str, Action)> {
    use Action::*;
    vec![
        ("j", ScrollDown),
        ("down", ScrollDown),
        ("k", ScrollUp),
        ("up", ScrollUp),
        ("C-d", HalfPageDown),
        ("C-u", HalfPageUp),
        ("l", NextPage),
        ("space", NextPage),
        ("page_down", NextPage),
        ("right", NextPage),
        ("h", PrevPage),
        ("S-space", PrevPage),
        ("page_up", PrevPage),
        ("left", PrevPage),
        ("] ]", NextChapter),
        ("[ [", PrevChapter),
        ("g g", Top),
        ("G", Bottom),
        ("%", Percent),
        ("/", Search),
        ("n", SearchNext),
        ("N", SearchPrev),
        ("t", ToggleToc),
        ("b", ToggleBookmark),
        ("s", ToggleViewMode),
        ("o", ToggleOriginalPage),
        ("v", VisualMode),
        ("y", Highlight),
        ("a", Annotate),
        ("+", FontBigger),
        ("=", FontBigger),
        ("-", FontSmaller),
        ("T", CycleTheme),
        ("C-o", JumpBack),
        ("' '", JumpBack),
        ("q", Library),
        (":", CommandLine),
        ("Z Z", Quit),
    ]
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new(default_bindings().into_iter().map(|(k, a)| (k.to_string(), a)))
    }
}

impl Keymap {
    /// Defaults with user overrides applied on top (same key string replaces).
    pub fn with_overrides(overrides: impl IntoIterator<Item = (String, Action)>) -> Self {
        let mut map: HashMap<String, Action> =
            default_bindings().into_iter().map(|(k, a)| (k.to_string(), a)).collect();
        map.extend(overrides);
        Self::new(map)
    }

    /// Keys are space-separated sequences, e.g. "g g" or "C-d".
    pub fn new(bindings: impl IntoIterator<Item = (String, Action)>) -> Self {
        let bindings =
            bindings.into_iter().map(|(k, a)| (k.split_whitespace().map(str::to_string).collect(), a)).collect();
        Self { bindings, pending: Vec::new(), count: None }
    }

    /// Text shown in the status bar while a sequence is pending ("5g").
    pub fn pending_display(&self) -> String {
        let mut s = self.count.map(|c| c.to_string()).unwrap_or_default();
        s.extend(self.pending.iter().map(String::as_str));
        s
    }

    pub fn reset(&mut self) {
        self.pending.clear();
        self.count = None;
    }

    pub fn feed(&mut self, key: &str) -> Option<Command> {
        if key == "escape" {
            self.reset();
            return None;
        }
        // Marks: m<letter> sets, '<letter> / `<letter> jumps.
        if let Some(first) = self.pending.first() {
            let c = key.chars().next().filter(|c| key.len() == 1 && c.is_ascii_alphabetic());
            match (first.as_str(), c) {
                ("m", Some(c)) => return self.emit(Action::SetMark(c)),
                ("'" | "`", Some(c)) => return self.emit(Action::JumpMark(c)),
                _ => {}
            }
        }
        if self.pending.is_empty() && key.len() == 1
            && let Some(d) = key.chars().next().and_then(|c| c.to_digit(10))
                && (d != 0 || self.count.is_some()) {
                    self.count = Some(self.count.unwrap_or(0).saturating_mul(10).saturating_add(d));
                    return None;
                }
        self.pending.push(key.to_string());
        if let Some(a) = self.bindings.get(&self.pending).cloned() {
            return self.emit(a);
        }
        let is_prefix = self.bindings.keys().any(|k| k.starts_with(&self.pending))
            || matches!(self.pending.as_slice(), [k] if k == "m" || k == "'" || k == "`");
        if !is_prefix {
            self.reset();
        }
        None
    }

    fn emit(&mut self, action: Action) -> Option<Command> {
        let cmd = Command { action, count: self.count };
        self.reset();
        Some(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_sequences_and_marks() {
        let mut k = Keymap::default();
        assert_eq!(k.feed("5"), None);
        assert_eq!(k.feed("j"), Some(Command { action: Action::ScrollDown, count: Some(5) }));
        assert_eq!(k.feed("g"), None);
        assert_eq!(k.pending_display(), "g");
        assert_eq!(k.feed("g"), Some(Command { action: Action::Top, count: None }));
        assert_eq!(k.feed("m"), None);
        assert_eq!(k.feed("a"), Some(Command { action: Action::SetMark('a'), count: None }));
        assert_eq!(k.feed("'"), None);
        assert_eq!(k.feed("a"), Some(Command { action: Action::JumpMark('a'), count: None }));
        assert_eq!(k.feed("'"), None);
        assert_eq!(k.feed("'"), Some(Command { action: Action::JumpBack, count: None }));
        assert_eq!(k.feed("x"), None, "unbound key clears state");
        assert_eq!(k.feed("G"), Some(Command { action: Action::Bottom, count: None }));
    }
}
