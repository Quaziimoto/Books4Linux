//! Stage 4: ordered lines -> semantic blocks.
//!
//! Classifies lines by font size relative to the body size (headings,
//! footnotes), monospace ratio (code) and leading markers (list items), then
//! groups consecutive lines into paragraphs. Paragraphs continue across column
//! and page breaks when the previous text did not end a sentence and the next
//! starts lowercase. Line-end hyphens are resolved with the hyphenation
//! dictionary.

use super::lines::Line;
use crate::geom::Rect;
use crate::hyphenate::{Hyphenator, SOFT_HYPHEN};
use crate::model::{Block, BlockId, BlockKind, RichText, SourceRef};
use std::collections::HashSet;

/// Words the document itself uses mid-line, lowercased. Lets us resolve a
/// line-end `well-` + `known` by evidence ("well-known" appears elsewhere)
/// before falling back to the hyphenation dictionary.
#[derive(Default)]
pub struct Vocabulary(HashSet<String>);

impl Vocabulary {
    pub fn from_lines<'l>(lines: impl Iterator<Item = &'l str>) -> Self {
        let mut v = HashSet::new();
        for line in lines {
            let mut toks = line.split_whitespace().peekable();
            while let Some(t) = toks.next() {
                if toks.peek().is_none() && t.ends_with('-') {
                    break; // the line-end fragment itself is not evidence
                }
                let w = t.trim_matches(|c: char| !c.is_alphanumeric());
                if w.chars().any(char::is_alphabetic) {
                    v.insert(w.to_lowercase());
                }
            }
        }
        Self(v)
    }

    /// Should the hyphen in `left-` / `right` be dropped when joining?
    fn drop_hyphen(&self, hy: &Hyphenator, left: &str, right: &str) -> bool {
        let joined = format!("{left}{right}").to_lowercase();
        let compound = format!("{left}-{right}").to_lowercase();
        if self.0.contains(&compound) && !self.0.contains(&joined) {
            return false;
        }
        self.0.contains(&joined) || hy.is_soft_break(left, right)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Class {
    Body,
    Heading(u8),
    Footnote,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum OpenKind {
    Paragraph,
    ListItem,
    Caption,
}

struct Open {
    class: Class,
    kind: OpenKind,
    text: RichText,
    marker: String,
    source: Vec<SourceRef>,
    page: u32,
    last: Rect,
    left: f32,
    right: f32,
    size: f32,
}

pub struct Builder<'a> {
    hy: &'a Hyphenator,
    vocab: Vocabulary,
    body: f32,
    /// Distinct heading sizes, largest first; index + 1 = level.
    heading_sizes: Vec<f32>,
    blocks: Vec<Block>,
    open: Option<Open>,
    footnote: Option<Open>,
    pending_footnotes: Vec<(BlockKind, Vec<SourceRef>)>,
}

/// Body size = the font size carrying the most characters.
pub fn body_size(lines: impl Iterator<Item = (f32, usize)>) -> f32 {
    let mut hist: Vec<(i32, usize)> = Vec::new();
    for (size, n) in lines {
        let k = (size * 2.0).round() as i32;
        match hist.iter_mut().find(|(s, _)| *s == k) {
            Some(e) => e.1 += n,
            None => hist.push((k, n)),
        }
    }
    hist.iter().max_by_key(|e| e.1).map(|e| e.0 as f32 / 2.0).unwrap_or(10.0)
}

fn ends_sentence(s: &str) -> bool {
    s.trim_end().ends_with(['.', '!', '?', ':', '"', '\u{201D}', '\u{2019}', ')'])
}

fn starts_lower(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_lowercase())
}

/// Splits a list marker off the start of a line: bullets, `1.`, `a)`, `(iv)`.
pub fn list_marker(s: &str) -> Option<(&str, &str)> {
    let (head, rest) = s.split_once(' ')?;
    let bullet = matches!(head, "•" | "◦" | "▪" | "‣" | "–" | "-" | "*" | "·");
    let inner = head.trim_start_matches('(').trim_end_matches(['.', ')']);
    let enumerated = head.len() <= 6
        && head.len() > inner.len()
        && !inner.is_empty()
        && (inner.chars().all(|c| c.is_ascii_digit())
            || (inner.len() == 1 && inner.chars().all(|c| c.is_ascii_lowercase()))
            || inner.chars().all(|c| "ivx".contains(c)));
    (bullet || enumerated).then_some((head, rest))
}

fn footnote_label(s: &str) -> Option<(&str, &str)> {
    let end = s.find(|c: char| !(c.is_ascii_digit() || "*†‡§".contains(c)))?;
    (end > 0).then(|| (&s[..end], s[end..].trim_start_matches(['.', ' '])))
}

impl<'a> Builder<'a> {
    pub fn new(hy: &'a Hyphenator, vocab: Vocabulary, body: f32, all_sizes: impl Iterator<Item = f32>) -> Self {
        let mut heading_sizes: Vec<f32> = Vec::new();
        for s in all_sizes.filter(|s| *s >= body * 1.15) {
            let s = (s * 2.0).round() / 2.0;
            if !heading_sizes.contains(&s) {
                heading_sizes.push(s);
            }
        }
        heading_sizes.sort_by(|a, b| b.total_cmp(a));
        heading_sizes.truncate(5);
        Self {
            hy,
            vocab,
            body,
            heading_sizes,
            blocks: Vec::new(),
            open: None,
            footnote: None,
            pending_footnotes: Vec::new(),
        }
    }

    fn classify(&self, l: &Line, page_h: f32) -> Class {
        if l.mono_ratio > 0.8 {
            Class::Code
        } else if l.size >= self.body * 1.15 {
            let s = (l.size * 2.0).round() / 2.0;
            let lvl = self.heading_sizes.iter().position(|h| *h <= s).unwrap_or(self.heading_sizes.len());
            Class::Heading(lvl as u8 + 1)
        } else if l.size <= self.body * 0.88 && l.rect.y0 > page_h * 0.6 {
            Class::Footnote
        } else {
            Class::Body
        }
    }

    pub fn push_line(&mut self, page: u32, page_h: f32, l: &Line) {
        let class = self.classify(l, page_h);
        if class == Class::Footnote {
            return self.push_footnote_line(page, l);
        }
        let list = (class == Class::Body).then(|| list_marker(&l.text.text)).flatten();

        if let Some(open) = &self.open {
            let size = open.size.max(l.size);
            let below =
                page == open.page && l.rect.y0 >= open.last.y0 + 0.3 * size && l.rect.y0 - open.last.y1 < 0.7 * size;
            let keep = if open.class != class || list.is_some() {
                false
            } else if class == Class::Code {
                below
            } else if below {
                let indented = l.rect.x0 > open.left + 0.8 * size;
                let short_prev = open.last.x1 < open.right - 1.5 * size && ends_sentence(&open.text.text);
                let hanging_list = open.kind == OpenKind::ListItem && l.rect.x0 > open.left;
                hanging_list || !(indented || short_prev)
            } else {
                // Jumped to a new column or page (or a big vertical gap).
                let jumped = page != open.page || l.rect.y0 < open.last.y0;
                jumped && class == Class::Body && !ends_sentence(&open.text.text) && starts_lower(&l.text.text)
            };
            if keep {
                let open = self.open.as_mut().unwrap();
                join_line(self.hy, &self.vocab, &mut open.text, &l.text, class == Class::Code);
                extend_source(&mut open.source, page, l.rect);
                open.page = page;
                open.last = l.rect;
                open.right = open.right.max(l.rect.x1);
                open.left = open.left.min(l.rect.x0);
                return;
            }
            self.close();
        }

        let caption_for_figure =
            matches!(self.blocks.last(), Some(Block { kind: BlockKind::Figure { caption: None, .. }, .. }))
                && ["Figure", "Fig.", "Table"].iter().any(|p| l.text.text.starts_with(p));
        let (kind, marker, text) = match list {
            Some((m, rest)) => {
                let skip = l.text.text.len() - rest.len();
                (OpenKind::ListItem, m.to_string(), slice_rich(&l.text, skip))
            }
            None if caption_for_figure => (OpenKind::Caption, String::new(), l.text.clone()),
            None => (OpenKind::Paragraph, String::new(), l.text.clone()),
        };
        self.open = Some(Open {
            class,
            kind,
            text,
            marker,
            source: vec![SourceRef { page, rect: l.rect }],
            page,
            last: l.rect,
            left: l.rect.x0,
            right: l.rect.x1,
            size: l.size,
        });
    }

    fn push_footnote_line(&mut self, page: u32, l: &Line) {
        let starts_new =
            footnote_label(&l.text.text).is_some() || self.footnote.as_ref().is_none_or(|f| f.page != page);
        if starts_new {
            self.flush_footnote();
            self.footnote = Some(Open {
                class: Class::Footnote,
                kind: OpenKind::Paragraph,
                text: l.text.clone(),
                marker: String::new(),
                source: vec![SourceRef { page, rect: l.rect }],
                page,
                last: l.rect,
                left: l.rect.x0,
                right: l.rect.x1,
                size: l.size,
            });
        } else if let Some(f) = self.footnote.as_mut() {
            join_line(self.hy, &self.vocab, &mut f.text, &l.text, false);
            extend_source(&mut f.source, page, l.rect);
        }
    }

    fn flush_footnote(&mut self) {
        if let Some(f) = self.footnote.take() {
            let (label, rest) = footnote_label(&f.text.text).unwrap_or(("", &f.text.text));
            let skip = f.text.text.len() - rest.len();
            let kind = BlockKind::Footnote { label: label.to_string(), text: slice_rich(&f.text, skip) };
            self.pending_footnotes.push((kind, f.source));
        }
    }

    pub fn push_figure(&mut self, page: u32, rect: Rect) {
        self.close();
        self.emit(BlockKind::Figure { page, rect, caption: None }, vec![SourceRef { page, rect }]);
    }

    pub fn push_page_image(&mut self, page: u32, rect: Rect) {
        self.close();
        self.emit(BlockKind::PageImage { page }, vec![SourceRef { page, rect }]);
    }

    /// Call at the end of each page; footnotes are held until the paragraph
    /// they interrupt is finished, so a footnote never splits a paragraph that
    /// continues on the next page.
    pub fn end_page(&mut self) {
        self.flush_footnote();
    }

    fn emit(&mut self, kind: BlockKind, source: Vec<SourceRef>) {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(Block { id, kind, source });
    }

    fn close(&mut self) {
        let Some(open) = self.open.take() else { return };
        let kind = match (open.class, open.kind) {
            (Class::Code, _) => BlockKind::Code(open.text.text),
            (Class::Heading(level), _) => BlockKind::Heading { level, text: open.text },
            (_, OpenKind::ListItem) => BlockKind::ListItem { marker: open.marker, text: open.text },
            (_, OpenKind::Caption) => {
                if let Some(Block { kind: BlockKind::Figure { caption, .. }, source, .. }) = self.blocks.last_mut() {
                    *caption = Some(open.text);
                    source.extend(open.source);
                }
                return self.flush_pending();
            }
            // A short, fully bold, unpunctuated paragraph is a run-in heading.
            _ if open.text.all_bold() && open.text.text.len() < 100 && !ends_sentence(&open.text.text) => {
                BlockKind::Heading { level: self.heading_sizes.len() as u8 + 1, text: open.text }
            }
            _ => BlockKind::Paragraph(open.text),
        };
        self.emit(kind, open.source);
        self.flush_pending();
    }

    fn flush_pending(&mut self) {
        for (kind, src) in std::mem::take(&mut self.pending_footnotes) {
            self.emit(kind, src);
        }
    }

    pub fn finish(mut self) -> Vec<Block> {
        self.close();
        self.flush_footnote();
        self.flush_pending();
        self.blocks
    }
}

fn extend_source(src: &mut Vec<SourceRef>, page: u32, rect: Rect) {
    match src.last_mut() {
        Some(last) if last.page == page && rect.y0 >= last.rect.y0 => last.rect = last.rect.union(&rect),
        _ => src.push(SourceRef { page, rect }),
    }
}

fn slice_rich(t: &RichText, skip: usize) -> RichText {
    let mut out = RichText::default();
    out.append(&RichText {
        text: t.text[skip..].to_string(),
        spans: t
            .spans
            .iter()
            .filter(|s| s.end as usize > skip)
            .map(|s| crate::model::Span {
                start: (s.start as usize).saturating_sub(skip) as u32,
                end: s.end - skip as u32,
                style: s.style,
            })
            .collect(),
    });
    out
}

/// Join a new line onto a paragraph, resolving line-end hyphenation.
fn join_line(hy: &Hyphenator, vocab: &Vocabulary, text: &mut RichText, next: &RichText, code: bool) {
    if code {
        text.push("\n", Default::default());
        text.append(next);
        return;
    }
    let cur = &text.text;
    if cur.ends_with(SOFT_HYPHEN) {
        text.pop_char();
    } else if cur.ends_with(['-', '\u{2010}']) {
        let body = &cur[..cur.len() - cur.chars().last().unwrap().len_utf8()];
        let left_start =
            body.rfind(|c: char| !c.is_alphabetic()).map_or(0, |i| i + body[i..].chars().next().unwrap().len_utf8());
        let left = &body[left_start..];
        let right: String = next.text.chars().take_while(|c| c.is_alphabetic()).collect();
        if vocab.drop_hyphen(hy, left, &right) {
            text.pop_char();
        }
        // Otherwise keep the hyphen ("well-known") and join without a space.
    } else if !cur.is_empty() {
        text.push(" ", Default::default());
    }
    text.append(next);
}
