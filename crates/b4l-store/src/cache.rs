//! Reflowed documents are cached as postcard blobs keyed by content hash and
//! extractor version, so reopening a 1000-page book is instant and improving
//! the extractor invalidates old results automatically.

use crate::{Result, StoreError};
use b4l_core::EXTRACTOR_VERSION;
use b4l_core::model::Document;
use std::path::{Path, PathBuf};

pub struct DocCache {
    dir: PathBuf,
}

impl DocCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.v{EXTRACTOR_VERSION}.postcard"))
    }

    pub fn get(&self, id: &str) -> Option<Document> {
        let bytes = std::fs::read(self.path(id)).ok()?;
        postcard::from_bytes(&bytes).ok()
    }

    pub fn put(&self, doc: &Document) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let bytes = postcard::to_stdvec(doc).map_err(|e| StoreError::Serde(e.to_string()))?;
        let path = self.path(&doc.id);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use b4l_core::hyphenate::Hyphenator;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("b4l-cache-test-{}", std::process::id()));
        let cache = DocCache::new(&dir);
        let doc = b4l_core::reflow::reflow("deadbeef".into(), Default::default(), &[], &[], &Hyphenator::english());
        cache.put(&doc).unwrap();
        let back = cache.get("deadbeef").unwrap();
        assert_eq!(back.id, "deadbeef");
        assert!(cache.get("missing").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
