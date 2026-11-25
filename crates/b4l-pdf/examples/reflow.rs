//! Headless reflow, for tuning heuristics on real PDFs:
//!
//!     B4L_PDFIUM_DIR=/path/to/pdfium/lib cargo run -p b4l-pdf --example reflow -- book.pdf [--debug]
//!
//! Prints the reflowed document as Markdown. `--debug` prefixes each block
//! with its source page and bounding box.

use b4l_core::backend::PdfBackend;
use b4l_core::hyphenate::Hyphenator;
use b4l_core::model::BlockKind;
use b4l_pdf::pdfium::PdfiumBackend;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("usage: reflow <file.pdf> [--debug]")?);
    let debug = args.any(|a| a == "--debug");

    let mut backend = PdfiumBackend::open(&path, None)?;
    let pages = (0..backend.page_count()).map(|i| backend.extract_page(i)).collect::<Result<Vec<_>, _>>()?;
    let doc = b4l_core::reflow::reflow(
        b4l_pdf::file_id(&path)?,
        backend.metadata(),
        &backend.outline(),
        &pages,
        &Hyphenator::english(),
    );

    for b in &doc.blocks {
        if debug {
            let s = &b.source[0];
            println!(
                "<!-- p{} [{:.0},{:.0} {:.0}x{:.0}] -->",
                s.page + 1,
                s.rect.x0,
                s.rect.y0,
                s.rect.width(),
                s.rect.height()
            );
        }
        match &b.kind {
            BlockKind::Heading { level, text } => println!("{} {}\n", "#".repeat(*level as usize), text.text),
            BlockKind::Paragraph(t) => println!("{}\n", t.text),
            BlockKind::ListItem { marker, text } => println!("{marker} {}\n", text.text),
            BlockKind::Code(c) => println!("```\n{c}\n```\n"),
            BlockKind::Footnote { label, text } => println!("[^{label}]: {}\n", text.text),
            BlockKind::Figure { page, caption, .. } => {
                println!("![{}](page {})\n", caption.as_ref().map_or("figure", |c| c.text.as_str()), page + 1)
            }
            BlockKind::PageImage { page } => println!("*[scanned page {} — needs OCR]*\n", page + 1),
        }
    }
    eprintln!("{} pages -> {} blocks, {} outline entries", doc.pages.len(), doc.blocks.len(), doc.outline.len());
    Ok(())
}
