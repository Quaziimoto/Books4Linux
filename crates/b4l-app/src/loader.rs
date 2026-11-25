//! Background extraction. The PDF backend is created *inside* the worker
//! thread (pdfium handles are not Send); only plain data crosses back.

use b4l_core::backend::PdfBackend;
use b4l_core::hyphenate::Hyphenator;
use b4l_core::model::Document;
use b4l_pdf::pdfium::PdfiumBackend;
use b4l_store::cache::DocCache;
use std::path::PathBuf;

pub enum LoadMsg {
    /// Pages extracted so far / total.
    Progress(usize, usize),
    Done(Result<Document, String>),
}

pub fn spawn(path: PathBuf, cache_dir: PathBuf) -> async_channel::Receiver<LoadMsg> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::spawn(move || {
        let r = load(&path, &DocCache::new(cache_dir), &tx).map_err(|e| e.to_string());
        let _ = tx.send_blocking(LoadMsg::Done(r));
    });
    rx
}

fn load(
    path: &std::path::Path,
    cache: &DocCache,
    tx: &async_channel::Sender<LoadMsg>,
) -> Result<Document, Box<dyn std::error::Error>> {
    let id = b4l_pdf::file_id(path)?;
    if let Some(doc) = cache.get(&id) {
        return Ok(doc);
    }
    let mut backend = PdfiumBackend::open(path, None)?;
    let n = backend.page_count();
    let mut pages = Vec::with_capacity(n);
    for i in 0..n {
        pages.push(backend.extract_page(i)?);
        if i % 8 == 0 {
            let _ = tx.send_blocking(LoadMsg::Progress(i, n));
        }
    }
    // TODO (perf): reflow the first ~30 pages first and stream the rest, so
    // huge books open instantly; furniture detection then runs on a sample.
    let doc = b4l_core::reflow::reflow(id, backend.metadata(), &backend.outline(), &pages, &Hyphenator::english());
    if let Err(e) = cache.put(&doc) {
        log::warn!("could not cache document: {e}");
    }
    Ok(doc)
}
