//! PDF backends. Only pdfium today; a MuPDF backend (better structured-text
//! extraction, but AGPL) can implement the same [`b4l_core::backend::PdfBackend`].

pub mod pdfium;

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// Content hash used as the book's identity (survives rename/move).
pub fn file_id(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
