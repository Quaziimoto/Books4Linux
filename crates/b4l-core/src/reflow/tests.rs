//! End-to-end reflow tests on synthetic pages (no PDF library needed).

use super::*;
use crate::backend::Glyph;

const W: f32 = 600.0;
const H: f32 = 800.0;

fn put(p: &mut RawPage, s: &str, x: f32, y: f32, size: f32) {
    let w = size * 0.5;
    for (i, ch) in s.chars().enumerate() {
        let x0 = x + i as f32 * w;
        p.glyphs.push(Glyph {
            ch,
            rect: Rect::new(x0, y, x0 + w, y + size),
            size,
            bold: false,
            italic: false,
            monospace: false,
        });
    }
}

fn page(index: usize) -> RawPage {
    let mut p = RawPage { index, width: W, height: H, ..Default::default() };
    put(&mut p, "A Running Header", 200.0, 20.0, 8.0);
    put(&mut p, &(index + 1).to_string(), 295.0, 770.0, 8.0);
    p
}

fn texts(doc: &Document) -> Vec<String> {
    doc.blocks
        .iter()
        .map(|b| match &b.kind {
            BlockKind::Heading { level, text } => format!("H{level}:{}", text.text),
            BlockKind::Paragraph(t) => format!("P:{}", t.text),
            BlockKind::Footnote { label, text } => format!("FN{label}:{}", text.text),
            BlockKind::ListItem { marker, text } => format!("LI{marker}:{}", text.text),
            BlockKind::PageImage { page } => format!("IMG:{page}"),
            other => format!("{other:?}"),
        })
        .collect()
}

fn run(pages: &[RawPage]) -> Document {
    reflow("test".into(), Metadata::default(), &[], pages, &Hyphenator::english())
}

#[test]
fn two_columns_with_furniture_and_hyphenation() {
    let mut p0 = page(0);
    put(&mut p0, "Chapter One", 50.0, 90.0, 20.0);
    // Left column; emitted row-by-row interleaved with the right column, as
    // some producers do, to prove ordering does not rely on stream order.
    let left = ["The quick brown fox is an", "exam-", "ple of a sentence that runs", "on into the next column"];
    let right = ["and finishes here.", "A new paragraph starts", "in the right column."];
    for i in 0..4 {
        put(&mut p0, left[i], 50.0, 140.0 + i as f32 * 14.0, 10.0);
        if i < right.len() {
            let indent = if i == 1 { 15.0 } else { 0.0 };
            put(&mut p0, right[i], 320.0 + indent, 140.0 + i as f32 * 14.0, 10.0);
        }
    }
    let pages = [p0, page(1), page(2)];
    let doc = run(&pages);
    assert_eq!(
        texts(&doc),
        vec![
            "H1:Chapter One",
            "P:The quick brown fox is an example of a sentence that runs on into the next column and finishes here.",
            "P:A new paragraph starts in the right column.",
        ]
    );
    assert_eq!(doc.outline.len(), 1, "outline synthesised from headings");
}

#[test]
fn paragraph_continues_across_pages_past_footnote() {
    let mut p0 = page(0);
    put(&mut p0, "This sentence starts on one page and", 50.0, 700.0, 10.0);
    put(&mut p0, "1 A footnote at the bottom.", 50.0, 740.0, 7.0);
    let mut p1 = page(1);
    put(&mut p1, "well-known continues on the next.", 50.0, 100.0, 10.0);
    put(&mut p1, "Filler text so the body size is ten points.", 50.0, 114.0, 10.0);
    let doc = run(&[p0, p1, page(2)]);
    let t = texts(&doc);
    assert_eq!(
        t[0],
        "P:This sentence starts on one page and well-known continues on the next. Filler text so the body size is ten points."
    );
    assert_eq!(t[1], "FN1:A footnote at the bottom.");
}

#[test]
fn scanned_page_becomes_page_image() {
    let mut p = RawPage { index: 0, width: W, height: H, ..Default::default() };
    p.images.push(Rect::new(0.0, 0.0, W, H));
    let doc = run(&[p]);
    assert_eq!(texts(&doc), vec!["IMG:0"]);
    assert_eq!(doc.pages[0].kind, PageKind::ImageOnly);
}

#[test]
fn list_items() {
    let mut p = RawPage { index: 0, width: W, height: H, ..Default::default() };
    put(&mut p, "Things to pack:", 50.0, 100.0, 10.0);
    put(&mut p, "• a toothbrush", 50.0, 114.0, 10.0);
    put(&mut p, "• two books", 50.0, 128.0, 10.0);
    put(&mut p, "1. first", 50.0, 142.0, 10.0);
    assert_eq!(texts(&run(&[p])), vec!["P:Things to pack:", "LI•:a toothbrush", "LI•:two books", "LI1.:first"]);
}

#[test]
fn line_end_compound_kept_when_document_uses_it() {
    let mut p = RawPage { index: 0, width: W, height: H, ..Default::default() };
    put(&mut p, "It is a well-known fact that the", 50.0, 100.0, 10.0);
    put(&mut p, "result is well-", 50.0, 114.0, 10.0);
    put(&mut p, "known and some exam-", 50.0, 128.0, 10.0);
    put(&mut p, "ples are given.", 50.0, 142.0, 10.0);
    assert_eq!(
        texts(&run(&[p])),
        vec!["P:It is a well-known fact that the result is well-known and some examples are given."]
    );
}

#[test]
fn ligature_does_not_split_a_word() {
    let mut p = RawPage { index: 0, width: W, height: H, ..Default::default() };
    put(&mut p, "A clear de", 50.0, 100.0, 10.0);
    // pdfium expands a ligature into its letters, each with the box of the
    // whole glyph (0.56 em wide here).
    for ch in ['f', 'i'] {
        put(&mut p, &ch.to_string(), 100.0, 100.0, 10.0);
        p.glyphs.last_mut().unwrap().rect.x1 = 105.6;
    }
    put(&mut p, "nition of it.", 105.6, 100.0, 10.0);
    assert_eq!(texts(&run(&[p])), vec!["P:A clear definition of it."]);
}
