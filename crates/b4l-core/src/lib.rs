//! Books4Linux core engine. No GUI, no native libraries: everything here is
//! plain Rust and unit-testable.
//!
//! Pipeline: [`backend::PdfBackend`] -> [`backend::RawPage`]s -> [`reflow`] ->
//! [`model::Document`] -> (UI) layout via [`paginate`] with the resolved
//! [`settings::ReadingSettings`].

pub mod backend;
pub mod export;
pub mod geom;
pub mod hyphenate;
pub mod keymap;
pub mod model;
pub mod paginate;
pub mod reflow;
pub mod settings;

/// Bump whenever reflow output changes, so cached documents are rebuilt.
pub const EXTRACTOR_VERSION: u32 = 1;
