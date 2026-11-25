//! The reflowed document: an ordered list of semantic blocks, each remembering
//! where on the original pages it came from.

use crate::backend::Metadata;
use crate::geom::Rect;
use serde::{Deserialize, Serialize};

/// Stable within one extraction (index into `Document::blocks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    /// SHA-256 of the file bytes (hex). Identity survives renames/moves.
    pub id: String,
    pub extractor_version: u32,
    pub meta: Metadata,
    pub pages: Vec<PageInfo>,
    pub blocks: Vec<Block>,
    pub outline: Vec<OutlineEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageKind {
    /// Has a usable text layer.
    Text,
    /// No/garbage text but has images: scanned. Shown as a page image and
    /// flagged for OCR.
    ImageOnly,
    Blank,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageInfo {
    pub width: f32,
    pub height: f32,
    pub kind: PageKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    /// Where this block came from. Several entries when a paragraph continues
    /// across a column or page break.
    pub source: Vec<SourceRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceRef {
    pub page: u32,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BlockKind {
    Heading {
        level: u8,
        text: RichText,
    },
    Paragraph(RichText),
    ListItem {
        marker: String,
        text: RichText,
    },
    /// Monospace text; whitespace is significant, never reflowed/hyphenated.
    Code(String),
    Footnote {
        label: String,
        text: RichText,
    },
    /// A region of the original page rendered as a picture: figures, and the
    /// fallback for tables/formulas we cannot reflow faithfully.
    Figure {
        page: u32,
        rect: Rect,
        caption: Option<RichText>,
    },
    /// A whole page shown as an image (scanned page, unreflowable layout).
    PageImage {
        page: u32,
    },
}

impl BlockKind {
    /// Plain text used for search, TTS and export. Empty for images.
    pub fn plain_text(&self) -> &str {
        match self {
            BlockKind::Heading { text, .. }
            | BlockKind::Paragraph(text)
            | BlockKind::ListItem { text, .. }
            | BlockKind::Footnote { text, .. } => &text.text,
            BlockKind::Code(s) => s,
            BlockKind::Figure { .. } | BlockKind::PageImage { .. } => "",
        }
    }
}

/// Text plus non-overlapping style runs (byte ranges into `text`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RichText {
    pub text: String,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
    pub superscript: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub style: Style,
}

impl RichText {
    pub fn plain(s: impl Into<String>) -> Self {
        Self { text: s.into(), spans: Vec::new() }
    }

    /// Append text with a style, merging with the previous run when equal.
    pub fn push(&mut self, s: &str, style: Style) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len() as u32;
        self.text.push_str(s);
        let end = self.text.len() as u32;
        if style == Style::default() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.end == start && last.style == style => last.end = end,
            _ => self.spans.push(Span { start, end, style }),
        }
    }

    /// Append another rich text, shifting its spans.
    pub fn append(&mut self, other: &RichText) {
        let off = self.text.len() as u32;
        self.text.push_str(&other.text);
        for sp in &other.spans {
            let shifted = Span { start: sp.start + off, end: sp.end + off, style: sp.style };
            match self.spans.last_mut() {
                Some(last) if last.end == shifted.start && last.style == shifted.style => last.end = shifted.end,
                _ => self.spans.push(shifted),
            }
        }
    }

    /// Remove the last char, clipping spans.
    pub fn pop_char(&mut self) -> Option<char> {
        let c = self.text.pop()?;
        let len = self.text.len() as u32;
        self.spans.retain_mut(|sp| {
            sp.end = sp.end.min(len);
            sp.start < sp.end
        });
        Some(c)
    }

    /// True if every non-space byte is covered by a bold span.
    pub fn all_bold(&self) -> bool {
        let bold: u32 = self.spans.iter().filter(|s| s.style.bold).map(|s| s.end - s.start).sum();
        let spaces = self.text.bytes().filter(|b| *b == b' ').count() as u32;
        !self.text.is_empty() && bold + spaces >= self.text.len() as u32
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlineEntry {
    pub title: String,
    pub depth: u8,
    pub target: BlockId,
}

/// A reading position. Stored instead of a page number because pagination
/// changes with every font/margin tweak; a block + byte offset does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub struct Position {
    pub block: u32,
    pub offset: u32,
}

/// Robust anchor for highlights/annotations. `start`/`end` are fast-path
/// positions; `quote`/`prefix`/`suffix` (W3C TextQuoteSelector style) let us
/// re-find the passage after the extractor improves and block ids shift.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub start: Position,
    pub end: Position,
    pub quote: String,
    pub prefix: String,
    pub suffix: String,
    pub extractor_version: u32,
}
