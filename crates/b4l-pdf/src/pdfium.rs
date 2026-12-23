//! pdfium-render backend. libpdfium.so is loaded at runtime from (in order)
//! `$B4L_PDFIUM_DIR`, the executable's directory, then the system library path.

use b4l_core::backend::{BackendError, Bitmap, Glyph, Metadata, PdfBackend, RawOutlineEntry, RawPage, Result};
use b4l_core::geom::Rect;
use pdfium_render::prelude::*;
use std::path::Path;
use std::sync::OnceLock;

fn library() -> std::result::Result<&'static Pdfium, BackendError> {
    static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
    PDFIUM
        .get_or_init(|| {
            let mut dirs: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(d) = std::env::var("B4L_PDFIUM_DIR") {
                dirs.push(d.into());
            }
            if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
                dirs.push(d);
            }
            let bindings = dirs
                .iter()
                .find_map(|d| Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(d)).ok())
                .map(Ok)
                .unwrap_or_else(Pdfium::bind_to_system_library)
                .map_err(|e| format!("could not load libpdfium: {e:?}"))?;
            Ok(Pdfium::new(bindings))
        })
        .as_ref()
        .map_err(|e| BackendError::Open(e.clone()))
}

fn err(e: PdfiumError) -> BackendError {
    match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => BackendError::PasswordRequired,
        e => BackendError::Other(format!("{e:?}")),
    }
}

pub struct PdfiumBackend {
    doc: PdfDocument<'static>,
}

impl PdfiumBackend {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self> {
        let doc = library()?.load_pdf_from_file(path, password).map_err(err)?;
        Ok(Self { doc })
    }
}

/// pdfium rects are bottom-left origin; ours are top-left.
fn to_rect(r: PdfRect, page_h: f32) -> Rect {
    Rect::new(r.left().value, page_h - r.top().value, r.right().value, page_h - r.bottom().value)
}

/// Tesseract's invisible text layer uses the fixed-pitch "GlyphLessFont" for
/// everything, so its pitch says nothing about the scanned text.
fn is_monospace(font_name: &str, fixed_pitch: bool) -> bool {
    !font_name.contains("GlyphLessFont") && (fixed_pitch || font_name.contains("Mono") || font_name.contains("Courier"))
}

impl PdfBackend for PdfiumBackend {
    fn page_count(&self) -> usize {
        self.doc.pages().len() as usize
    }

    fn metadata(&self) -> Metadata {
        let m = self.doc.metadata();
        let get = |t| m.get(t).map(|v| v.value().trim().to_string()).filter(|s| !s.is_empty());
        Metadata {
            title: get(PdfDocumentMetadataTagType::Title),
            author: get(PdfDocumentMetadataTagType::Author),
            subject: get(PdfDocumentMetadataTagType::Subject),
            language: None, // TODO: read /Lang from the catalog for hyphenation language.
            tagged: false,  // TODO: detect /StructTreeRoot (pdfium structure_tree API).
        }
    }

    fn outline(&self) -> Vec<RawOutlineEntry> {
        fn walk(b: PdfBookmark<'_>, depth: u8, out: &mut Vec<RawOutlineEntry>) {
            let mut cur = Some(b);
            while let Some(bm) = cur {
                let page = bm.destination().and_then(|d| d.page_index().ok()).map(|p| p as usize);
                out.push(RawOutlineEntry { title: bm.title().unwrap_or_default(), page, depth });
                if let Some(child) = bm.first_child() {
                    walk(child, depth.saturating_add(1), out);
                }
                cur = bm.next_sibling();
            }
        }
        let mut out = Vec::new();
        if let Some(first) = self.doc.bookmarks().root() {
            walk(first, 0, &mut out);
        }
        out
    }

    fn extract_page(&mut self, index: usize) -> Result<RawPage> {
        let page = self.doc.pages().get(index as PdfPageIndex).map_err(|_| BackendError::PageOutOfRange(index))?;
        let (w, h) = (page.width().value, page.height().value);
        let text = page.text().map_err(err)?;
        let mut glyphs = Vec::with_capacity(text.len().max(0) as usize);
        for c in text.chars().iter() {
            let Some(ch) = c.unicode_char() else { continue };
            let Ok(bounds) = c.loose_bounds().or_else(|_| c.tight_bounds()) else { continue };
            let name = c.font_name();
            let bold = c.font_is_bold_reenforced()
                || matches!(
                    c.font_weight(),
                    Some(
                        PdfFontWeight::Weight600
                            | PdfFontWeight::Weight700Bold
                            | PdfFontWeight::Weight800
                            | PdfFontWeight::Weight900
                    )
                )
                || name.contains("Bold")
                || name.contains("Black");
            glyphs.push(Glyph {
                ch,
                rect: to_rect(bounds, h),
                size: c.scaled_font_size().value,
                bold,
                italic: c.font_is_italic() || name.contains("Italic") || name.contains("Oblique"),
                monospace: is_monospace(&name, c.font_is_fixed_pitch()),
            });
        }
        let images = page
            .objects()
            .iter()
            .filter(|o| o.object_type() == PdfPageObjectType::Image)
            .filter_map(|o| o.bounds().ok())
            .map(|q| to_rect(q.to_rect(), h))
            .collect();
        Ok(RawPage { index, width: w, height: h, glyphs, images })
    }

    fn render(&mut self, index: usize, region: Option<Rect>, scale: f32) -> Result<Bitmap> {
        let page = self.doc.pages().get(index as PdfPageIndex).map_err(|_| BackendError::PageOutOfRange(index))?;
        let cfg = PdfRenderConfig::new().scale_page_by_factor(scale);
        let bmp = page.render_with_config(&cfg).map_err(err)?;
        let (bw, bh) = (bmp.width() as u32, bmp.height() as u32);
        let rgba = bmp.as_rgba_bytes();
        let Some(r) = region else { return Ok(Bitmap { width: bw, height: bh, rgba }) };
        // Crop in pixel space (simple and exact; clip-rendering is an optimisation).
        let px = |v: f32, max: u32| ((v * scale).round().max(0.0) as u32).min(max);
        let (x0, y0, x1, y1) = (px(r.x0, bw), px(r.y0, bh), px(r.x1, bw), px(r.y1, bh));
        let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let mut out = Vec::with_capacity((cw * ch * 4) as usize);
        for y in y0..y1 {
            let row = ((y * bw + x0) * 4) as usize;
            out.extend_from_slice(&rgba[row..row + (cw * 4) as usize]);
        }
        Ok(Bitmap { width: cw, height: ch, rgba: out })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_text_layer_is_not_monospace() {
        assert!(!is_monospace("GlyphLessFont", true));
        assert!(!is_monospace("ABCDEF+GlyphLessFont", true));
    }

    #[test]
    fn code_fonts_are_monospace() {
        assert!(is_monospace("Inconsolata", true));
        assert!(is_monospace("DejaVuSansMono", false));
        assert!(is_monospace("CourierNewPSMT", false));
        assert!(!is_monospace("Times-Roman", false));
    }
}
