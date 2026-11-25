use super::Callbacks;
use super::text::{Geometry, LayoutCache, Measurer, geometry};
use crate::keys;
use b4l_core::hyphenate::Hyphenator;
use b4l_core::keymap::{Action, Command, Keymap};
use b4l_core::model::{Document, Position};
use b4l_core::paginate::{Page, next_page};
use b4l_core::settings::{ReadingSettings, Theme, ViewMode};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

struct State {
    doc: Rc<Document>,
    settings: ReadingSettings,
    pos: Position,
    /// Scroll mode: pixels scrolled into `pos.block`.
    scroll_px: f32,
    keymap: Keymap,
    cache: LayoutCache,
    cache_size: (i32, i32),
    /// Computed during snapshot; where "next page" goes.
    page: Option<Page>,
    jumps: Vec<Position>,
    cb: Callbacks,
}

#[derive(Default)]
pub struct ReaderView {
    state: RefCell<Option<State>>,
}

#[glib::object_subclass]
impl ObjectSubclass for ReaderView {
    const NAME: &'static str = "B4lReaderView";
    type Type = super::ReaderView;
    type ParentType = gtk::Widget;

    fn class_init(klass: &mut Self::Class) {
        klass.set_css_name("readerview");
        klass.set_accessible_role(gtk::AccessibleRole::Document);
    }
}

impl ObjectImpl for ReaderView {
    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();
        obj.set_focusable(true);
        obj.set_hexpand(true);
        obj.set_vexpand(true);

        let keyc = gtk::EventControllerKey::new();
        let weak = obj.downgrade();
        keyc.connect_key_pressed(move |_, key, _, mods| {
            let Some(obj) = weak.upgrade() else { return glib::Propagation::Proceed };
            match keys::key_string(key, mods) {
                Some(k) => obj.imp().feed_key(&k),
                None => glib::Propagation::Proceed,
            }
        });
        obj.add_controller(keyc);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = obj.downgrade();
        scroll.connect_scroll(move |_, _, dy| {
            if let Some(obj) = weak.upgrade() {
                obj.imp().scroll_by(dy as f32 * 40.0);
            }
            glib::Propagation::Stop
        });
        obj.add_controller(scroll);

        let click = gtk::GestureClick::new();
        let weak = obj.downgrade();
        click.connect_pressed(move |_, _, x, _| {
            let Some(obj) = weak.upgrade() else { return };
            obj.grab_focus();
            // Tap zones: left third = back, rest = forward (paged mode).
            let a = if x < obj.width() as f64 / 3.0 { Action::PrevPage } else { Action::NextPage };
            obj.imp().run(&Command { action: a, count: None });
        });
        obj.add_controller(click);
    }
}

impl WidgetImpl for ReaderView {
    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let obj = self.obj();
        let widget = obj.upcast_ref::<gtk::Widget>();
        let mut guard = self.state.borrow_mut();
        let Some(st) = guard.as_mut() else { return };

        let size = (widget.width(), widget.height());
        if size != st.cache_size {
            st.cache.blocks.clear();
            st.cache_size = size;
        }
        let colors = st.settings.theme.colors(adw::StyleManager::default().is_dark());
        let rgba = |s: &str| gdk::RGBA::parse(s).unwrap_or(gdk::RGBA::BLACK);
        let (fg, bg, accent) = (rgba(&colors.text), rgba(&colors.background), rgba(&colors.accent));
        snapshot.append_color(&bg, &graphene::Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32));

        let g = geometry(widget, &st.settings);
        let n = st.doc.blocks.len();
        if n == 0 {
            return;
        }
        let doc = st.doc.clone();

        // Collect (block, skip_px, take_px) to draw.
        let mut draws: Vec<(usize, f32, f32)> = Vec::new();
        match st.settings.view_mode {
            ViewMode::Paged => {
                let page = {
                    let mut m =
                        Measurer { widget, doc: &doc, settings: &st.settings, geometry: &g, cache: &mut st.cache };
                    next_page(&mut m, st.pos, g.page_h)
                };
                if let Some(p) = &page {
                    let last = (p.end.block as usize).min(n - 1);
                    for b in p.start.block as usize..=last {
                        let bl = st.cache.get(widget, &doc, &st.settings, &g, b);
                        let skip = if b == p.start.block as usize { bl.line_y(p.start.offset) } else { 0.0 };
                        let take = if b == p.end.block as usize {
                            if p.end.offset == 0 { break } else { bl.line_y(p.end.offset) }
                        } else {
                            bl.height + bl.spacing_after
                        };
                        draws.push((b, skip, take));
                    }
                }
                st.page = page;
            }
            ViewMode::Scroll => {
                let mut b = st.pos.block as usize;
                let mut skip = st.scroll_px;
                let mut y = 0.0;
                while b < n && y < size.1 as f32 {
                    let bl = st.cache.get(widget, &doc, &st.settings, &g, b);
                    let take = bl.height + bl.spacing_after;
                    draws.push((b, skip, take));
                    y += take - skip;
                    skip = 0.0;
                    b += 1;
                }
            }
        }

        let paged = st.settings.view_mode == ViewMode::Paged;
        let used: f32 = draws.iter().map(|(_, s, t)| t - s).sum();
        let (clip_top, clip_h) = if paged { (g.top, used.min(g.page_h)) } else { (0.0, size.1 as f32) };
        snapshot.push_clip(&graphene::Rect::new(g.column_x, clip_top, g.column_w, clip_h));
        let mut y = if paged { g.top } else { 0.0 };
        let mut page_text = String::new();
        for (b, skip, take) in &draws {
            let bl = st.cache.get(widget, &doc, &st.settings, &g, *b);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(g.column_x, y - skip));
            if let Some(layout) = &bl.layout {
                snapshot.append_layout(layout, &fg);
            } else if let Some(label) = &bl.image_label {
                // TODO: render figure/page bitmaps via the backend worker and
                // draw a gdk::MemoryTexture (inverted in dark themes).
                let mut dim = accent;
                dim.set_alpha(0.15);
                snapshot.append_color(&dim, &graphene::Rect::new(0.0, 0.0, g.column_w, bl.height));
                let l = obj.create_pango_layout(Some(label));
                l.set_width((g.column_w * pango::SCALE as f32) as i32);
                l.set_alignment(pango::Alignment::Center);
                snapshot.translate(&graphene::Point::new(0.0, bl.height / 2.0));
                snapshot.append_layout(&l, &fg);
            }
            snapshot.restore();
            page_text.push_str(doc.blocks[*b].kind.plain_text());
            page_text.push('\n');
            y += take - skip;
        }
        snapshot.pop();

        // Status line in the bottom margin: progress + chapter.
        let progress = st.pos.block as f32 / n as f32;
        let chapter = doc.outline.iter().rev().find(|e| e.target.0 <= st.pos.block).map_or("", |e| e.title.as_str());
        let status = obj.create_pango_layout(Some(&format!("{chapter}    {:.0}%", progress * 100.0)));
        let mut faint = fg;
        faint.set_alpha(0.5);
        let (_, sh) = status.pixel_size();
        snapshot.save();
        snapshot.translate(&graphene::Point::new(
            g.column_x,
            size.1 as f32 - st.settings.margins.bottom / 2.0 - sh as f32 / 2.0,
        ));
        snapshot.append_layout(&status, &faint);
        snapshot.restore();

        // Screen readers: expose the visible text. A full implementation
        // should implement GtkAccessibleText (GTK 4.14) for caret/selection.
        obj.update_property(&[gtk::accessible::Property::Description(&page_text)]);
    }
}

impl ReaderView {
    pub(super) fn init(
        &self,
        doc: Rc<Document>,
        settings: ReadingSettings,
        pos: Position,
        keymap: Keymap,
        hy: Rc<Hyphenator>,
        cb: Callbacks,
    ) {
        *self.state.borrow_mut() = Some(State {
            doc,
            settings,
            pos,
            scroll_px: 0.0,
            keymap,
            cache: LayoutCache { hy, blocks: HashMap::new() },
            cache_size: (0, 0),
            page: None,
            jumps: Vec::new(),
            cb,
        });
    }

    pub(super) fn position(&self) -> Position {
        self.state.borrow().as_ref().map(|s| s.pos).unwrap_or_default()
    }

    pub(super) fn chapter_title(&self) -> Option<String> {
        let g = self.state.borrow();
        let st = g.as_ref()?;
        st.doc.outline.iter().rev().find(|e| e.target.0 <= st.pos.block).map(|e| e.title.clone())
    }

    pub(super) fn settings(&self) -> ReadingSettings {
        self.state.borrow().as_ref().map(|s| s.settings.clone()).unwrap_or_default()
    }

    pub(super) fn set_settings(&self, s: ReadingSettings) {
        let cb = self.state.borrow_mut().as_mut().map(|st| {
            st.settings = s.clone();
            st.cache.blocks.clear();
            st.cb.on_settings.clone()
        });
        if let Some(cb) = cb {
            cb(&s);
        }
        self.obj().queue_draw();
    }

    fn feed_key(&self, key: &str) -> glib::Propagation {
        let cmd = self.state.borrow_mut().as_mut().and_then(|st| st.keymap.feed(key));
        if let Some(cmd) = cmd {
            self.run(&cmd);
        }
        glib::Propagation::Stop
    }

    pub(super) fn go_to(&self, pos: Position, record_jump: bool) {
        let (cb, progress) = {
            let mut g = self.state.borrow_mut();
            let Some(st) = g.as_mut() else { return };
            if record_jump {
                st.jumps.push(st.pos);
            }
            st.pos = pos;
            st.scroll_px = 0.0;
            (st.cb.on_position.clone(), pos.block as f32 / st.doc.blocks.len().max(1) as f32)
        };
        cb(pos, progress);
        self.obj().queue_draw();
    }

    fn scroll_by(&self, dy: f32) {
        let paged = self.state.borrow().as_ref().is_some_and(|s| s.settings.view_mode == ViewMode::Paged);
        if paged {
            let a = if dy > 0.0 { Action::NextPage } else { Action::PrevPage };
            return self.run(&Command { action: a, count: None });
        }
        let obj = self.obj();
        let widget = obj.upcast_ref::<gtk::Widget>();
        let (cb, pos, progress) = {
            let mut guard = self.state.borrow_mut();
            let Some(st) = guard.as_mut() else { return };
            let g = geometry(widget, &st.settings);
            let doc = st.doc.clone();
            st.scroll_px += dy;
            loop {
                let b = st.pos.block as usize;
                if st.scroll_px < 0.0 {
                    if b == 0 {
                        st.scroll_px = 0.0;
                        break;
                    }
                    st.pos.block -= 1;
                    let bl = st.cache.get(widget, &doc, &st.settings, &g, b - 1);
                    st.scroll_px += bl.height + bl.spacing_after;
                } else {
                    let bl = st.cache.get(widget, &doc, &st.settings, &g, b);
                    let h = bl.height + bl.spacing_after;
                    if st.scroll_px < h || b + 1 >= doc.blocks.len() {
                        // Keep a line-accurate offset for persistence.
                        let mut y = 0.0;
                        st.pos.offset = bl
                            .lines
                            .iter()
                            .find(|l| {
                                y += l.height;
                                y > st.scroll_px
                            })
                            .map_or(0, |l| l.start);
                        break;
                    }
                    st.scroll_px -= h;
                    st.pos.block += 1;
                }
            }
            (st.cb.on_position.clone(), st.pos, st.pos.block as f32 / doc.blocks.len().max(1) as f32)
        };
        cb(pos, progress);
        obj.queue_draw();
    }

    /// Start of the page that ends at `pos`: paginate forward from a block far
    /// enough back. (Backward pages may differ from forward ones, as in every
    /// reflowing reader; anchoring to `pos` keeps the user's place exact.)
    fn prev_page_start(&self, pos: Position) -> Position {
        let obj = self.obj();
        let widget = obj.upcast_ref::<gtk::Widget>();
        let mut guard = self.state.borrow_mut();
        let Some(st) = guard.as_mut() else { return pos };
        let g = geometry(widget, &st.settings);
        let doc = st.doc.clone();
        let mut b = pos.block as usize;
        let mut acc = 0.0;
        while b > 0 && acc < g.page_h * 2.0 {
            b -= 1;
            acc += st.cache.get(widget, &doc, &st.settings, &g, b).height;
        }
        let mut m = Measurer { widget, doc: &doc, settings: &st.settings, geometry: &g, cache: &mut st.cache };
        let mut cur = Position { block: b as u32, offset: 0 };
        let mut prev = cur;
        while let Some(p) = next_page(&mut m, cur, g.page_h) {
            if p.end >= pos {
                return if p.start < pos { p.start } else { prev };
            }
            prev = p.start;
            cur = p.end;
        }
        prev
    }

    pub(super) fn run(&self, cmd: &Command) {
        let count = cmd.count.unwrap_or(1);
        let line = self.settings().font_size * 96.0 / 72.0 * self.settings().line_height;
        let page_h = self.obj().height() as f32;
        let (pos, n, outline_targets) = {
            let g = self.state.borrow();
            let Some(st) = g.as_ref() else { return };
            (st.pos, st.doc.blocks.len() as u32, st.doc.outline.iter().map(|e| e.target.0).collect::<Vec<_>>())
        };
        let paged = self.settings().view_mode == ViewMode::Paged;
        match cmd.action {
            Action::NextPage if paged => {
                let end = self.state.borrow().as_ref().and_then(|s| s.page.as_ref().map(|p| p.end));
                if let Some(end) = end.filter(|e| e.block < n) {
                    self.go_to(end, false);
                }
            }
            Action::PrevPage if paged => {
                let mut p = pos;
                for _ in 0..count {
                    p = self.prev_page_start(p);
                }
                self.go_to(p, false);
            }
            Action::NextPage => self.scroll_by(page_h * 0.9 * count as f32),
            Action::PrevPage => self.scroll_by(-page_h * 0.9 * count as f32),
            Action::ScrollDown | Action::ScrollUp if paged => {
                let a = if cmd.action == Action::ScrollDown { Action::NextPage } else { Action::PrevPage };
                self.run(&Command { action: a, count: cmd.count });
            }
            Action::ScrollDown => self.scroll_by(line * 3.0 * count as f32),
            Action::ScrollUp => self.scroll_by(-line * 3.0 * count as f32),
            Action::HalfPageDown => self.scroll_by(page_h / 2.0),
            Action::HalfPageUp => self.scroll_by(-page_h / 2.0),
            Action::Top => {
                self.go_to(Position { block: cmd.count.map_or(0, |c| c.saturating_sub(1)), offset: 0 }, true)
            }
            Action::Bottom => self.go_to(Position { block: n.saturating_sub(1), offset: 0 }, true),
            Action::Percent => {
                let pct = cmd.count.unwrap_or(0).min(100);
                self.go_to(Position { block: n.saturating_sub(1) * pct / 100, offset: 0 }, true);
            }
            Action::NextChapter => {
                if let Some(t) = outline_targets.iter().find(|t| **t > pos.block) {
                    self.go_to(Position { block: *t, offset: 0 }, true);
                }
            }
            Action::PrevChapter => {
                if let Some(t) = outline_targets.iter().rev().find(|t| **t < pos.block) {
                    self.go_to(Position { block: *t, offset: 0 }, true);
                }
            }
            Action::JumpBack => {
                let back = self.state.borrow_mut().as_mut().and_then(|s| s.jumps.pop());
                if let Some(p) = back {
                    self.go_to(p, false);
                }
            }
            Action::FontBigger | Action::FontSmaller => {
                let mut s = self.settings();
                let d = if cmd.action == Action::FontBigger { 1.0 } else { -1.0 };
                s.font_size = (s.font_size + d * count as f32).clamp(6.0, 48.0);
                self.set_settings(s);
            }
            Action::CycleTheme => {
                let mut s = self.settings();
                s.theme = match s.theme {
                    Theme::System | Theme::Custom(_) => Theme::Light,
                    Theme::Light => Theme::Sepia,
                    Theme::Sepia => Theme::Dark,
                    Theme::Dark => Theme::HighContrast,
                    Theme::HighContrast => Theme::System,
                };
                self.set_settings(s);
            }
            Action::ToggleViewMode => {
                let mut s = self.settings();
                s.view_mode = if paged { ViewMode::Scroll } else { ViewMode::Paged };
                self.set_settings(s);
            }
            // Everything else (TOC, search, bookmarks, marks, annotations,
            // library, quit) needs window-level UI or storage.
            _ => {
                let cb = self.state.borrow().as_ref().map(|st| st.cb.on_command.clone());
                if let Some(cb) = cb {
                    cb(cmd);
                }
            }
        }
    }
}
