//! Knuth-Liang hyphenation, used twice:
//! 1. **Extraction**: decide whether `exam-` + `ple` at a PDF line end was a
//!    typesetter's break (join to `example`) or a real compound (`well-known`).
//! 2. **Display**: insert U+00AD soft hyphens so Pango can break inside words.
//!    Pango only draws a hyphen when it actually breaks there, so turning
//!    hyphenation off is just "don't insert them".

use hyphenation::{Hyphenator as _, Language, Load, Standard};
use unicode_segmentation::UnicodeSegmentation;

pub const SOFT_HYPHEN: char = '\u{AD}';

pub struct Hyphenator {
    dict: Standard,
}

impl Hyphenator {
    /// Only en-US is embedded today; other languages load the same way
    /// (enable more `embed_*` features or load .bincode dictionaries from disk
    /// keyed by the PDF's /Lang).
    pub fn english() -> Self {
        let dict = Standard::from_embedded(Language::EnglishUS).expect("embedded en-US dictionary");
        Self { dict }
    }

    fn breaks(&self, word: &str) -> Vec<usize> {
        // Dictionaries are lowercase; ASCII lowercasing keeps byte offsets valid.
        let lower = word.to_ascii_lowercase();
        self.dict.hyphenate(&lower).breaks
    }

    /// `left` is the word fragment before a line-end hyphen, `right` the
    /// fragment that starts the next line. True if the hyphen should be
    /// dropped and the fragments joined.
    pub fn is_soft_break(&self, left: &str, right: &str) -> bool {
        let starts_lower = right.chars().next().is_some_and(|c| c.is_lowercase());
        if !starts_lower || left.is_empty() {
            return false;
        }
        let joined = format!("{left}{right}");
        if !joined.chars().all(char::is_alphabetic) {
            return false;
        }
        // A break the dictionary would also have chosen => typesetter hyphen.
        // Caveat: patterns also break compounds at their join ("well|known"),
        // so callers should consult document vocabulary first (see
        // `reflow::blocks::Vocabulary`).
        self.breaks(&joined).contains(&left.len())
    }

    /// Insert soft hyphens into words of at least `min_len` letters.
    pub fn soft_hyphenate(&self, text: &str, min_len: usize) -> String {
        self.soft_hyphenate_mapped(text, min_len).0
    }

    /// Like [`Self::soft_hyphenate`] but also returns `map[old_byte] = new_byte`
    /// (length `text.len() + 1`), to shift style spans and to convert hit-test
    /// offsets back to document positions (`map.partition_point`).
    pub fn soft_hyphenate_mapped(&self, text: &str, min_len: usize) -> (String, Vec<u32>) {
        let mut map = Vec::with_capacity(text.len() + 1);
        let mut out = String::with_capacity(text.len() + text.len() / 8);
        for word in text.split_word_bounds() {
            let eligible = word.chars().count() >= min_len && word.chars().all(char::is_alphabetic);
            let breaks = if eligible { self.breaks(word) } else { Vec::new() };
            let mut bi = breaks.iter().peekable();
            for (i, ch) in word.char_indices() {
                if bi.next_if(|b| **b == i).is_some() {
                    out.push(SOFT_HYPHEN);
                }
                for _ in 0..ch.len_utf8() {
                    map.push(out.len() as u32);
                }
                out.push(ch);
            }
        }
        map.push(out.len() as u32);
        (out, map)
    }

    /// Soft-hyphenate rich text, shifting its style spans.
    pub fn soft_hyphenate_rich(
        &self,
        t: &crate::model::RichText,
        min_len: usize,
    ) -> (crate::model::RichText, Vec<u32>) {
        let (text, map) = self.soft_hyphenate_mapped(&t.text, min_len);
        let spans = t
            .spans
            .iter()
            .map(|s| crate::model::Span { start: map[s.start as usize], end: map[s.end as usize], style: s.style })
            .collect();
        (crate::model::RichText { text, spans }, map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_end_hyphens() {
        let h = Hyphenator::english();
        assert!(h.is_soft_break("hy", "phenation"));
        assert!(h.is_soft_break("exam", "ple"));
        assert!(!h.is_soft_break("exa", "mple"), "not a dictionary break point");
        assert!(!h.is_soft_break("Smith", "Jones"));
    }

    #[test]
    fn soft_hyphens_round_trip() {
        let h = Hyphenator::english();
        let s = h.soft_hyphenate("Typographic hyphenation, done properly.", 6);
        assert!(s.contains(SOFT_HYPHEN));
        assert_eq!(s.replace(SOFT_HYPHEN, ""), "Typographic hyphenation, done properly.");
    }

    #[test]
    fn rich_spans_follow_inserted_hyphens() {
        use crate::model::{RichText, Style};
        let h = Hyphenator::english();
        let mut t = RichText::default();
        t.push("Plain ", Style::default());
        t.push("hyphenation", Style { italic: true, ..Default::default() });
        t.push(" é.", Style::default());
        let (r, map) = h.soft_hyphenate_rich(&t, 6);
        let sp = &r.spans[0];
        assert_eq!(r.text[sp.start as usize..sp.end as usize].replace(SOFT_HYPHEN, ""), "hyphenation");
        assert_eq!(map.len(), t.text.len() + 1);
        assert_eq!(*map.last().unwrap() as usize, r.text.len());
        assert!(r.text.ends_with(" é."));
    }
}
