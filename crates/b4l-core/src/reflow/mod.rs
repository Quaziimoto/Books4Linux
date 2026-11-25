//! PDF page geometry -> reflowable [`Document`].
//!
//! Stages: [`lines`] (glyphs -> line segments), [`furniture`] (drop running
//! headers/footers/page numbers), [`order`] (XY-cut reading order),
//! [`blocks`] (classification + paragraph assembly across columns/pages).

pub mod blocks;
pub mod furniture;
pub mod lines;
pub mod order;

use crate::EXTRACTOR_VERSION;
use crate::backend::{Metadata, RawOutlineEntry, RawPage};
use crate::geom::Rect;
use crate::hyphenate::Hyphenator;
use crate::model::{Block, BlockKind, Document, OutlineEntry, PageInfo, PageKind};
use lines::Line;

/// Decide whether a page's text layer is usable.
pub fn page_kind(p: &RawPage) -> PageKind {
    let visible: Vec<char> = p.glyphs.iter().map(|g| g.ch).filter(|c| !c.is_whitespace()).collect();
    let garbage = visible.iter().filter(|c| **c == '\u{FFFD}' || ('\u{E000}'..='\u{F8FF}').contains(*c)).count();
    let image_area: f32 = p.images.iter().map(|r| r.width() * r.height()).sum();
    let page_area = (p.width * p.height).max(1.0);
    if visible.len() < 10 || garbage * 3 > visible.len() {
        if image_area > page_area * 0.3 {
            PageKind::ImageOnly
        } else if visible.is_empty() {
            PageKind::Blank
        } else {
            PageKind::ImageOnly
        }
    } else {
        PageKind::Text
    }
}

pub fn reflow(id: String, meta: Metadata, outline: &[RawOutlineEntry], pages: &[RawPage], hy: &Hyphenator) -> Document {
    let kinds: Vec<PageKind> = pages.iter().map(page_kind).collect();
    let page_lines: Vec<Vec<Line>> = pages
        .iter()
        .zip(&kinds)
        .map(|(p, k)| if *k == PageKind::Text { lines::build_lines(p) } else { Vec::new() })
        .collect();

    let banded: Vec<(f32, &[Line])> = pages.iter().zip(&page_lines).map(|(p, l)| (p.height, l.as_slice())).collect();
    let furniture = furniture::detect(&banded);

    let body = blocks::body_size(page_lines.iter().flatten().map(|l| (l.size, l.text.text.len())));
    let vocab = blocks::Vocabulary::from_lines(page_lines.iter().flatten().map(|l| l.text.text.as_str()));
    let mut b = blocks::Builder::new(hy, vocab, body, page_lines.iter().flatten().map(|l| l.size));

    for (pi, page) in pages.iter().enumerate() {
        let pn = pi as u32;
        match kinds[pi] {
            PageKind::Blank => continue,
            PageKind::ImageOnly => {
                b.push_page_image(pn, Rect::new(0.0, 0.0, page.width, page.height));
                continue;
            }
            PageKind::Text => {}
        }
        let lines: Vec<&Line> =
            page_lines[pi].iter().zip(&furniture[pi]).filter(|(_, drop)| !**drop).map(|(l, _)| l).collect();
        // Ignore decorations and full-page backgrounds (e.g. OCR'd scans
        // where an invisible text layer sits on top of the page image).
        let figures: Vec<Rect> = page
            .images
            .iter()
            .copied()
            .filter(|r| {
                r.width() > 24.0 && r.height() > 24.0 && r.width() * r.height() < page.width * page.height * 0.8
            })
            .collect();

        let mut rects: Vec<Rect> = lines.iter().map(|l| l.rect).collect();
        rects.extend(&figures);
        for i in order::reading_order(&rects, body) {
            if i < lines.len() {
                b.push_line(pn, page.height, lines[i]);
            } else {
                b.push_figure(pn, figures[i - lines.len()]);
            }
        }
        b.end_page();
    }
    let blocks = b.finish();
    let outline = map_outline(outline, &blocks);

    Document {
        id,
        extractor_version: EXTRACTOR_VERSION,
        meta,
        pages: pages.iter().zip(kinds).map(|(p, kind)| PageInfo { width: p.width, height: p.height, kind }).collect(),
        blocks,
        outline,
    }
}

/// Map the PDF outline onto blocks; synthesise one from headings if absent.
fn map_outline(raw: &[RawOutlineEntry], blocks: &[Block]) -> Vec<OutlineEntry> {
    if raw.is_empty() {
        return blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Heading { level, text } => {
                    Some(OutlineEntry { title: text.text.clone(), depth: level.saturating_sub(1), target: b.id })
                }
                _ => None,
            })
            .collect();
    }
    raw.iter()
        .filter_map(|e| {
            let page = e.page? as u32;
            // Prefer a heading on that page whose text matches the entry.
            let on_page = blocks.iter().filter(|b| b.source.iter().any(|s| s.page == page));
            let target = on_page
                .clone()
                .find(|b| matches!(&b.kind, BlockKind::Heading { text, .. } if text.text.eq_ignore_ascii_case(e.title.trim())))
                .or_else(|| on_page.clone().next())
                .or_else(|| blocks.iter().find(|b| b.source.first().is_some_and(|s| s.page >= page)))?;
            Some(OutlineEntry { title: e.title.clone(), depth: e.depth, target: target.id })
        })
        .collect()
}

#[cfg(test)]
mod tests;
