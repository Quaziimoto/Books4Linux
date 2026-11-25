//! The seam between PDF libraries and the reflow engine. A backend only has to
//! report positioned glyphs, image boxes, metadata and the outline; all layout
//! intelligence lives in [`crate::reflow`] so it is backend-independent.

use crate::geom::Rect;
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("failed to open PDF: {0}")]
    Open(String),
    #[error("PDF is encrypted and needs a password")]
    PasswordRequired,
    #[error("page {0} out of range")]
    PageOutOfRange(usize),
    #[error("backend error: {0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, BackendError>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub language: Option<String>,
    /// True if the PDF has a structure tree (/StructTreeRoot). Tagged PDFs
    /// carry real reading order and roles; a future reflow path should use it.
    pub tagged: bool,
}

/// One glyph as placed on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub ch: char,
    pub rect: Rect,
    /// Effective font size in points (after text matrix / CTM scaling).
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RawPage {
    pub index: usize,
    pub width: f32,
    pub height: f32,
    /// Glyphs in content-stream order (order matters: it is the first
    /// heuristic for reading order within a line).
    pub glyphs: Vec<Glyph>,
    /// Bounding boxes of raster images / XObjects drawn on the page.
    pub images: Vec<Rect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawOutlineEntry {
    pub title: String,
    pub page: Option<usize>,
    pub depth: u8,
}

/// RGBA8 bitmap, row-major, no padding.
#[derive(Debug, Clone)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Implemented by `b4l-pdf` (pdfium today; a MuPDF impl can slot in later).
/// Not `Send`: PDF libraries are generally not thread-safe and their document
/// handles borrow the library, so the app creates the backend *inside* its
/// extraction worker thread and only sends plain data back.
pub trait PdfBackend {
    fn page_count(&self) -> usize;
    fn metadata(&self) -> Metadata;
    fn outline(&self) -> Vec<RawOutlineEntry>;
    fn extract_page(&mut self, index: usize) -> Result<RawPage>;
    /// Rasterise `region` (page points, top-left origin) of a page at `scale`
    /// pixels per point. `None` region = whole page. Used for figures, tables,
    /// formulas and image-only pages.
    fn render(&mut self, page: usize, region: Option<Rect>, scale: f32) -> Result<Bitmap>;
}
