//! Stage 1: glyphs -> line segments.
//!
//! Walks glyphs in content-stream order and starts a new segment when the
//! baseline changes, text runs backwards, or a horizontal gap is too wide to be
//! a word space (a column gutter or table cell boundary). Splitting at gutters
//! here is what lets stage 3 see columns even when the PDF emits text row by
//! row across both columns.

use crate::backend::{Glyph, RawPage};
use crate::geom::Rect;
use crate::model::{RichText, Style};

#[derive(Debug, Clone)]
pub struct Line {
    pub rect: Rect,
    /// Dominant font size in points.
    pub size: f32,
    pub text: RichText,
    pub mono_ratio: f32,
}

struct Acc {
    rect: Rect,
    text: RichText,
    sizes: Vec<f32>,
    mono: usize,
    chars: usize,
    max_size: f32,
    /// Bottom edge of the largest glyph, for superscript detection.
    base_bottom: f32,
}

impl Acc {
    fn new(g: &Glyph) -> Self {
        let mut a = Acc {
            rect: g.rect,
            text: RichText::default(),
            sizes: Vec::new(),
            mono: 0,
            chars: 0,
            max_size: g.size,
            base_bottom: g.rect.y1,
        };
        a.push(g);
        a
    }

    fn push(&mut self, g: &Glyph) {
        if g.size > self.max_size {
            self.max_size = g.size;
            self.base_bottom = g.rect.y1;
        }
        let superscript = g.size < self.max_size * 0.8 && g.rect.y1 < self.base_bottom - 0.25 * self.max_size;
        let style = Style { bold: g.bold, italic: g.italic, monospace: g.monospace, superscript };
        let mut buf = [0u8; 4];
        self.text.push(g.ch.encode_utf8(&mut buf), style);
        self.rect = self.rect.union(&g.rect);
        if !superscript {
            self.sizes.push(g.size);
        }
        self.mono += g.monospace as usize;
        self.chars += 1;
    }

    fn push_space(&mut self) {
        if !self.text.text.ends_with(' ') {
            self.text.push(" ", Style::default());
        }
    }

    fn finish(mut self) -> Line {
        while self.text.text.ends_with(' ') {
            self.text.pop_char();
        }
        let size = median(&mut self.sizes).unwrap_or(self.max_size);
        Line { rect: self.rect, size, text: self.text, mono_ratio: self.mono as f32 / self.chars.max(1) as f32 }
    }
}

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

pub fn build_lines(page: &RawPage) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut cur: Option<Acc> = None;
    let mut pending_space = false;
    let mut last = Rect::default();

    for g in &page.glyphs {
        if g.ch.is_whitespace() || g.ch.is_control() {
            pending_space = true;
            continue;
        }
        if let Some(acc) = cur.as_mut() {
            let size = acc.max_size.max(g.size).max(1.0);
            let gap = g.rect.x0 - last.x1;
            // Letters expanded from one ligature glyph all carry its box, so
            // the second one is not text running backwards.
            let ligature = g.rect == last;
            let same_line =
                ligature || acc.rect.v_overlap_ratio(&g.rect) > 0.4 && gap > -0.5 * size && gap < 1.5 * size;
            if same_line {
                if pending_space || gap > 0.2 * size {
                    acc.push_space();
                }
                acc.push(g);
                last = g.rect;
                pending_space = false;
                continue;
            }
            lines.push(cur.take().unwrap().finish());
        }
        cur = Some(Acc::new(g));
        last = g.rect;
        pending_space = false;
    }
    if let Some(acc) = cur {
        lines.push(acc.finish());
    }
    lines
}
