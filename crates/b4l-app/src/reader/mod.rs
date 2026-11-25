//! The reading surface: a custom widget that draws reflowed blocks with Pango
//! in paged or scroll mode. Everything typographic is in [`text`]; page-break
//! logic is in `b4l_core::paginate`.

mod imp;
pub mod text;

use b4l_core::hyphenate::Hyphenator;
use b4l_core::keymap::{Command, Keymap};
use b4l_core::model::{Document, Position};
use b4l_core::settings::ReadingSettings;
use gtk::glib;
use gtk::subclass::prelude::*;
use std::rc::Rc;

glib::wrapper! {
    pub struct ReaderView(ObjectSubclass<imp::ReaderView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Callbacks are invoked only after the view's internal borrow is released, so
/// they may call back into the view.
pub struct Callbacks {
    /// Actions the view does not handle itself (TOC, search, library, quit...).
    pub on_command: Rc<dyn Fn(&Command)>,
    /// Position + progress (0..1) after every navigation. Persist (debounced).
    pub on_position: Rc<dyn Fn(Position, f32)>,
    /// Effective settings after a change made from the reader (font size, theme).
    pub on_settings: Rc<dyn Fn(&ReadingSettings)>,
}

impl ReaderView {
    pub fn new(
        doc: Rc<Document>,
        settings: ReadingSettings,
        position: Position,
        keymap: Keymap,
        hy: Rc<Hyphenator>,
        callbacks: Callbacks,
    ) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().init(doc, settings, position, keymap, hy, callbacks);
        obj
    }

    pub fn go_to(&self, pos: Position) {
        self.imp().go_to(pos, true);
    }

    pub fn set_settings(&self, s: ReadingSettings) {
        self.imp().set_settings(s);
    }

    pub fn position(&self) -> Position {
        self.imp().position()
    }

    /// Title of the outline entry containing the current position.
    pub fn chapter_title(&self) -> Option<String> {
        self.imp().chapter_title()
    }

    pub fn settings(&self) -> ReadingSettings {
        self.imp().settings()
    }
}
