//! Stage 2: remove page furniture (running headers/footers, page numbers).
//!
//! A line in the top or bottom band is furniture if, after normalising digits,
//! the same text appears in the same band on many pages, or if it looks like a
//! bare page number.

use super::lines::Line;
use std::collections::HashMap;

const BAND: f32 = 0.09;

fn band(line: &Line, page_h: f32) -> Option<bool> {
    if line.rect.y1 < page_h * BAND {
        Some(true)
    } else if line.rect.y0 > page_h * (1.0 - BAND) {
        Some(false)
    } else {
        None
    }
}

fn normalise(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c.is_ascii_digit() { '#' } else { c.to_ascii_lowercase() })
        .collect()
}

pub fn looks_like_page_number(s: &str) -> bool {
    let t = s.trim().trim_matches(|c: char| c == '-' || c == '–' || c.is_whitespace());
    let t = t.strip_prefix("Page ").or_else(|| t.strip_prefix("page ")).unwrap_or(t);
    let num = t.split(" of ").next().unwrap_or(t).trim();
    !num.is_empty()
        && num.len() <= 6
        && (num.chars().all(|c| c.is_ascii_digit()) || num.chars().all(|c| "ivxlcdmIVXLCDM".contains(c)))
}

/// Returns, per page, a mask of lines to drop.
pub fn detect(pages: &[(f32, &[Line])]) -> Vec<Vec<bool>> {
    let mut counts: HashMap<(bool, String), usize> = HashMap::new();
    for (h, lines) in pages {
        let mut seen = std::collections::HashSet::new();
        for l in lines.iter() {
            if let Some(top) = band(l, *h) {
                let key = (top, normalise(&l.text.text));
                if seen.insert(key.clone()) {
                    *counts.entry(key).or_default() += 1;
                }
            }
        }
    }
    let threshold = (pages.len() as f32 * 0.25).ceil().max(3.0) as usize;
    pages
        .iter()
        .map(|(h, lines)| {
            lines
                .iter()
                .map(|l| match band(l, *h) {
                    None => false,
                    Some(top) => {
                        looks_like_page_number(&l.text.text)
                            || counts.get(&(top, normalise(&l.text.text))).copied().unwrap_or(0) >= threshold
                    }
                })
                .collect()
        })
        .collect()
}
