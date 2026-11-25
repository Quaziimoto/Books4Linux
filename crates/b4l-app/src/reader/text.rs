//! Block -> pango::Layout, with every reading setting applied, plus the
//! [`Measure`] implementation the core paginator uses.

use b4l_core::hyphenate::Hyphenator;
use b4l_core::model::{BlockKind, Document, RichText};
use b4l_core::paginate::{LineMetric, Measure};
use b4l_core::settings::{Alignment, ReadingSettings};
use gtk::pango;
use gtk::prelude::*;
use std::collections::HashMap;
use std::rc::Rc;

/// A laid-out block. Line `start`s are **document** byte offsets (soft
/// hyphens already mapped back), so positions survive hyphenation toggles.
pub struct BlockLayout {
    pub layout: Option<pango::Layout>,
    pub lines: Vec<LineMetric>,
    pub height: f32,
    pub spacing_after: f32,
    /// Placeholder text for images until figure rendering is wired up.
    pub image_label: Option<String>,
}

impl BlockLayout {
    /// y of the line containing document offset `offset` (same rule as the paginator).
    pub fn line_y(&self, offset: u32) -> f32 {
        let i = self.lines.iter().rposition(|l| l.start <= offset).unwrap_or(0);
        self.lines[..i].iter().map(|l| l.height).sum()
    }
}

/// Everything layout depends on. Changing any of it invalidates the cache.
pub struct Geometry {
    pub column_x: f32,
    pub column_w: f32,
    pub top: f32,
    pub page_h: f32,
}

pub fn geometry(widget: &gtk::Widget, s: &ReadingSettings) -> Geometry {
    let (w, h) = (widget.width() as f32, widget.height() as f32);
    let m = s.margins;
    let desc = font(s, 1.0, false);
    let char_w =
        widget.pango_context().metrics(Some(&desc), None).approximate_char_width() as f32 / pango::SCALE as f32;
    let avail = (w - m.left - m.right).max(50.0);
    let column_w = avail.min(s.max_line_chars as f32 * char_w);
    Geometry {
        column_x: m.left + (avail - column_w) / 2.0,
        column_w,
        top: m.top,
        page_h: (h - m.top - m.bottom).max(50.0),
    }
}

fn font(s: &ReadingSettings, scale: f32, mono: bool) -> pango::FontDescription {
    let mut d = pango::FontDescription::from_string(if mono { "Monospace" } else { &s.font_family });
    d.set_size((s.font_size * scale * pango::SCALE as f32) as i32);
    d
}

fn attr(list: &pango::AttrList, a: impl Into<pango::Attribute>, start: u32, end: u32) {
    let mut a: pango::Attribute = a.into();
    a.set_start_index(start);
    a.set_end_index(end);
    list.insert(a);
}

pub struct LayoutCache {
    pub hy: Rc<Hyphenator>,
    pub blocks: HashMap<usize, Rc<BlockLayout>>,
}

impl LayoutCache {
    pub fn get(
        &mut self,
        widget: &gtk::Widget,
        doc: &Document,
        s: &ReadingSettings,
        g: &Geometry,
        block: usize,
    ) -> Rc<BlockLayout> {
        if let Some(b) = self.blocks.get(&block) {
            return b.clone();
        }
        let b = Rc::new(build(widget, &self.hy, doc, s, g, block));
        self.blocks.insert(block, b.clone());
        b
    }
}

fn build(
    widget: &gtk::Widget,
    hy: &Hyphenator,
    doc: &Document,
    s: &ReadingSettings,
    g: &Geometry,
    block: usize,
) -> BlockLayout {
    let em = s.font_size * 96.0 / 72.0; // pt -> px at 96 dpi
    let para_gap = s.paragraph_spacing * em;

    let image = |w: f32, h: f32, label: String| {
        let height = (h * g.column_w / w.max(1.0)).min(g.page_h);
        BlockLayout {
            layout: None,
            lines: vec![LineMetric { height, start: 0 }],
            height,
            spacing_after: para_gap,
            image_label: Some(label),
        }
    };
    let (text, scale, mono, prefix): (&RichText, f32, bool, String) = match &doc.blocks[block].kind {
        BlockKind::Figure { page, rect, caption } => {
            let label = caption.as_ref().map_or_else(|| format!("Figure (page {})", page + 1), |c| c.text.clone());
            return image(rect.width(), rect.height(), label);
        }
        BlockKind::PageImage { page } => {
            let p = &doc.pages[*page as usize];
            return image(p.width, p.height, format!("Scanned page {} — run OCR to reflow", page + 1));
        }
        BlockKind::Heading { level, text } => (text, 1.0 + 0.5 / *level as f32, false, String::new()),
        BlockKind::Paragraph(t) => (t, 1.0, false, String::new()),
        BlockKind::ListItem { marker, text } => (text, 1.0, false, format!("{marker}\u{2002}")),
        BlockKind::Footnote { label, text } => (text, 0.85, false, format!("{label}\u{2002}")),
        BlockKind::Code(_) => (&RichText::default(), 0.9, true, String::new()),
    };
    let code_text;
    let text = if let BlockKind::Code(c) = &doc.blocks[block].kind {
        code_text = RichText::plain(c.clone());
        &code_text
    } else {
        text
    };

    // Hyphenation: soft hyphens + Pango's insert-hyphens.
    let hyphenate = s.hyphenation && !mono;
    let (body, map) = if hyphenate {
        hy.soft_hyphenate_rich(text, 6)
    } else {
        (text.clone(), (0..=text.text.len() as u32).collect())
    };
    let off = prefix.len() as u32;
    let full = format!("{prefix}{}", body.text);

    let layout = widget.create_pango_layout(Some(&full));
    let mut desc = font(s, scale, mono);
    if matches!(doc.blocks[block].kind, BlockKind::Heading { .. }) {
        desc.set_weight(pango::Weight::Bold);
    }
    layout.set_font_description(Some(&desc));
    layout.set_width((g.column_w * pango::SCALE as f32) as i32);
    layout.set_wrap(if mono { pango::WrapMode::Char } else { pango::WrapMode::WordChar });
    layout.set_line_spacing(s.line_height);
    let heading = matches!(doc.blocks[block].kind, BlockKind::Heading { .. });
    layout.set_justify(s.alignment == Alignment::Justify && !heading && !mono);
    layout.set_alignment(match s.alignment {
        Alignment::Center => pango::Alignment::Center,
        _ => pango::Alignment::Left,
    });
    if !prefix.is_empty() {
        // Hanging indent for list markers / footnote labels.
        let w = widget.create_pango_layout(Some(&prefix)).pixel_size().0;
        layout.set_indent(-w * pango::SCALE);
    } else if matches!(doc.blocks[block].kind, BlockKind::Paragraph(_)) {
        layout.set_indent((s.first_line_indent * em * pango::SCALE as f32) as i32);
    }

    let attrs = pango::AttrList::new();
    let end = full.len() as u32;
    attr(&attrs, pango::AttrInt::new_insert_hyphens(hyphenate), 0, end);
    if s.letter_spacing != 0.0 {
        attr(&attrs, pango::AttrInt::new_letter_spacing((s.letter_spacing * em * pango::SCALE as f32) as i32), 0, end);
    }
    if s.word_spacing != 0.0 {
        // Pango has no word-spacing attribute: letter-spacing on spaces only.
        let ws = (s.word_spacing * em * pango::SCALE as f32) as i32;
        for (i, _) in full.match_indices(' ') {
            attr(&attrs, pango::AttrInt::new_letter_spacing(ws), i as u32, i as u32 + 1);
        }
    }
    for sp in &body.spans {
        let (a, b) = (sp.start + off, sp.end + off);
        if sp.style.bold {
            attr(&attrs, pango::AttrInt::new_weight(pango::Weight::Bold), a, b);
        }
        if sp.style.italic {
            attr(&attrs, pango::AttrInt::new_style(pango::Style::Italic), a, b);
        }
        if sp.style.monospace && !mono {
            attr(&attrs, pango::AttrString::new_family("Monospace"), a, b);
        }
        if sp.style.superscript {
            attr(&attrs, pango::AttrInt::new_rise((em * 0.35 * pango::SCALE as f32) as i32), a, b);
            attr(&attrs, pango::AttrFloat::new_scale(0.7), a, b);
        }
    }
    layout.set_attributes(Some(&attrs));

    // Line metrics in document offsets.
    let mut lines = Vec::new();
    let mut it = layout.iter();
    loop {
        let (y0, y1) = it.line_yrange();
        let idx = (it.index() as u32).saturating_sub(off);
        let start = (map.partition_point(|&m| m <= idx) as u32).saturating_sub(1);
        lines.push(LineMetric { height: (y1 - y0) as f32 / pango::SCALE as f32, start });
        if !it.next_line() {
            break;
        }
    }
    let height = lines.iter().map(|l| l.height).sum();
    let spacing_after = if heading { para_gap * 1.5 } else { para_gap };
    BlockLayout { layout: Some(layout), lines, height, spacing_after, image_label: None }
}

/// Adapter so the core paginator can measure via Pango.
pub struct Measurer<'a> {
    pub widget: &'a gtk::Widget,
    pub doc: &'a Document,
    pub settings: &'a ReadingSettings,
    pub geometry: &'a Geometry,
    pub cache: &'a mut LayoutCache,
}

impl Measure for Measurer<'_> {
    fn block_count(&self) -> usize {
        self.doc.blocks.len()
    }
    fn lines(&mut self, block: usize) -> Vec<LineMetric> {
        self.cache.get(self.widget, self.doc, self.settings, self.geometry, block).lines.clone()
    }
    fn spacing_after(&self, block: usize) -> f32 {
        self.cache.blocks.get(&block).map_or(0.0, |b| b.spacing_after)
    }
    fn unbreakable(&self, block: usize) -> bool {
        matches!(self.doc.blocks[block].kind, BlockKind::Figure { .. } | BlockKind::PageImage { .. })
    }
}
