//! Window: a navigation stack with the library shelf and the reader.

use crate::loader::{self, LoadMsg};
use crate::reader::{Callbacks, ReaderView};
use adw::prelude::*;
use b4l_core::hyphenate::Hyphenator;
use b4l_core::keymap::{Action, Keymap};
use b4l_core::model::{Document, PageKind};
use b4l_store::Paths;
use b4l_store::config::Config;
use b4l_store::library::{BookRecord, Library};
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub struct AppState {
    pub lib: Library,
    pub config: RefCell<Config>,
    pub paths: Paths,
    pub hy: Rc<Hyphenator>,
}

impl AppState {
    pub fn load() -> anyhow::Result<Rc<Self>> {
        let paths = Paths::xdg().ok_or_else(|| anyhow::anyhow!("no home directory"))?;
        let config = Config::load(&paths.config_file).unwrap_or_else(|e| {
            log::error!("{}: {e}; using defaults", paths.config_file.display());
            Config::default()
        });
        Ok(Rc::new(Self {
            lib: Library::open(&paths.database)?,
            config: RefCell::new(config),
            paths,
            hy: Rc::new(Hyphenator::english()),
        }))
    }
}

#[derive(Clone)]
struct Ui {
    st: Rc<AppState>,
    window: adw::ApplicationWindow,
    nav: adw::NavigationView,
    shelf: gtk::ListBox,
    toasts: adw::ToastOverlay,
}

pub fn build(app: &adw::Application, st: Rc<AppState>) -> adw::ApplicationWindow {
    let nav = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&nav));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Books4Linux")
        .default_width(1000)
        .default_height(800)
        .content(&toasts)
        .build();

    let shelf = gtk::ListBox::new();
    shelf.add_css_class("boxed-list");
    shelf.set_selection_mode(gtk::SelectionMode::None);
    let clamp = adw::Clamp::builder()
        .child(&shelf)
        .maximum_size(800)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    let scrolled = gtk::ScrolledWindow::builder().child(&clamp).vexpand(true).build();

    let open = gtk::Button::from_icon_name("document-open-symbolic");
    open.set_tooltip_text(Some("Open PDF (Ctrl+O)"));
    let header = adw::HeaderBar::new();
    header.pack_start(&open);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&scrolled));
    nav.add(&adw::NavigationPage::new(&tv, "Library"));

    let ui = Ui { st, window: window.clone(), nav, shelf, toasts };
    refresh_shelf(&ui);

    let u = ui.clone();
    open.connect_clicked(move |_| choose_file(&u));
    let u = ui.clone();
    let open_action =
        gio::ActionEntry::builder("open").activate(move |_: &adw::ApplicationWindow, _, _| choose_file(&u)).build();
    window.add_action_entries([open_action]);
    app.set_accels_for_action("win.open", &["<Ctrl>o"]);
    window
}

fn refresh_shelf(ui: &Ui) {
    while let Some(row) = ui.shelf.first_child() {
        ui.shelf.remove(&row);
    }
    let books = ui.st.lib.books().unwrap_or_default();
    if books.is_empty() {
        let row = adw::ActionRow::builder().title("No books yet").subtitle("Open a PDF with Ctrl+O").build();
        ui.shelf.append(&row);
    }
    for b in books {
        let subtitle = format!(
            "{}{}{:.0}% read",
            b.author.as_deref().unwrap_or(""),
            if b.author.is_some() { " · " } else { "" },
            b.progress * 100.0
        );
        let title = b
            .title
            .clone()
            .unwrap_or_else(|| b.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&title))
            .subtitle(glib::markup_escape_text(&subtitle))
            .activatable(true)
            .build();
        if b.needs_ocr {
            row.add_suffix(&gtk::Label::new(Some("needs OCR")));
        }
        let u = ui.clone();
        row.connect_activated(move |_| open_book(&u, b.path.clone()));
        ui.shelf.append(&row);
    }
}

fn choose_file(ui: &Ui) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("PDF documents"));
    filter.add_mime_type("application/pdf");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder().title("Open PDF").filters(&filters).modal(true).build();
    let u = ui.clone();
    glib::spawn_future_local(async move {
        if let Ok(file) = dialog.open_future(Some(&u.window)).await {
            if let Some(path) = file.path() {
                open_book(&u, path);
            }
        }
    });
}

fn open_book(ui: &Ui, path: PathBuf) {
    let progress = gtk::ProgressBar::new();
    let status = adw::StatusPage::builder()
        .title("Preparing book…")
        .description(glib::markup_escape_text(&path.display().to_string()))
        .child(&progress)
        .build();
    let loading = adw::NavigationPage::new(&status, "Loading");
    ui.nav.push(&loading);

    let rx = loader::spawn(path.clone(), ui.st.paths.cache_dir.clone());
    let u = ui.clone();
    glib::spawn_future_local(async move {
        while let Ok(msg) = rx.recv().await {
            match msg {
                LoadMsg::Progress(i, n) => progress.set_fraction(i as f64 / n.max(1) as f64),
                LoadMsg::Done(Err(e)) => {
                    u.nav.pop();
                    u.toasts.add_toast(adw::Toast::new(&format!("Could not open: {e}")));
                }
                LoadMsg::Done(Ok(doc)) => {
                    let page = reader_page(&u, path.clone(), Rc::new(doc));
                    u.nav.pop();
                    u.nav.push(&page);
                    refresh_shelf(&u);
                }
            }
        }
    });
}

fn reader_page(ui: &Ui, path: PathBuf, doc: Rc<Document>) -> adw::NavigationPage {
    let st = &ui.st;
    let needs_ocr = doc.pages.iter().filter(|p| p.kind == PageKind::ImageOnly).count() * 2 > doc.pages.len();
    let record = BookRecord {
        id: doc.id.clone(),
        path: path.clone(),
        title: doc.meta.title.clone(),
        author: doc.meta.author.clone(),
        page_count: doc.pages.len() as u32,
        last_opened: None,
        position: Default::default(),
        progress: 0.0,
        needs_ocr,
    };
    if let Err(e) = st.lib.upsert_book(&record) {
        log::error!("library: {e}");
    }
    let saved = st.lib.book(&doc.id).ok().flatten().map(|b| b.position).unwrap_or_default();
    let global = st.config.borrow().reading.clone();
    let settings = global.resolve(&st.lib.settings_override(&doc.id).unwrap_or_default());
    let keymap = Keymap::with_overrides(st.config.borrow().keys.clone());

    // TOC sidebar.
    let toc = gtk::ListBox::new();
    toc.add_css_class("navigation-sidebar");
    for e in &doc.outline {
        let label = gtk::Label::builder()
            .label(&e.title)
            .xalign(0.0)
            .margin_start(12 * e.depth as i32 + 6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        toc.append(&label);
    }
    let split = adw::OverlaySplitView::new();
    split.set_sidebar(Some(&gtk::ScrolledWindow::builder().child(&toc).build()));
    split.set_show_sidebar(false);

    let id = doc.id.clone();
    let (s1, s2, s3) = (st.clone(), st.clone(), st.clone());
    let (u, sp) = (ui.clone(), split.clone());
    let id2 = id.clone();
    let id3 = id.clone();
    let view_cell: Rc<RefCell<Option<ReaderView>>> = Rc::default();
    let vc = view_cell.clone();
    let callbacks = Callbacks {
        on_position: Rc::new(move |pos, progress| {
            // TODO: debounce (e.g. glib::timeout) instead of writing per page turn.
            let _ = s1.lib.save_position(&id, pos, progress);
        }),
        on_settings: Rc::new(move |eff| {
            let o = s2.config.borrow().reading.diff(eff);
            let _ = s2.lib.set_settings_override(&id2, &o);
        }),
        on_command: Rc::new(move |cmd| {
            let view = vc.borrow().clone();
            match &cmd.action {
                Action::ToggleToc => sp.set_show_sidebar(!sp.shows_sidebar()),
                Action::Library => {
                    u.nav.pop();
                }
                Action::Quit => u.window.close(),
                Action::SetMark(c) => {
                    if let Some(v) = &view {
                        let _ = s3.lib.set_mark(&id3, *c, v.position());
                        u.toasts.add_toast(adw::Toast::new(&format!("Mark '{c}' set")));
                    }
                }
                Action::JumpMark(c) => match (s3.lib.mark(&id3, *c), &view) {
                    (Ok(Some(pos)), Some(v)) => v.go_to(pos),
                    _ => u.toasts.add_toast(adw::Toast::new(&format!("Mark '{c}' not set"))),
                },
                Action::ToggleBookmark => {
                    if let Some(v) = &view {
                        let pos = v.position();
                        let label = v.chapter_title().unwrap_or_else(|| format!("Block {}", pos.block));
                        let _ = s3.lib.add_bookmark(&id3, pos, &label);
                        u.toasts.add_toast(adw::Toast::new("Bookmarked"));
                    }
                }
                other => u.toasts.add_toast(adw::Toast::new(&format!("{other:?}: not implemented yet"))),
            }
        }),
    };
    let view = ReaderView::new(doc.clone(), settings, saved, keymap, st.hy.clone(), callbacks);
    *view_cell.borrow_mut() = Some(view.clone());

    let v = view.clone();
    let targets: Vec<u32> = doc.outline.iter().map(|e| e.target.0).collect();
    toc.connect_row_activated(move |_, row| {
        if let Some(t) = targets.get(row.index() as usize) {
            v.go_to(b4l_core::model::Position { block: *t, offset: 0 });
            v.grab_focus();
        }
    });
    split.set_content(Some(&view));

    let toc_btn = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Contents (t)").build();
    toc_btn.bind_property("active", &split, "show-sidebar").bidirectional().sync_create().build();
    let header = adw::HeaderBar::new();
    header.pack_start(&toc_btn);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&split));

    let title = doc
        .meta
        .title
        .clone()
        .unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let page = adw::NavigationPage::new(&tv, &title);
    if needs_ocr {
        let cmd = st.config.borrow().library.ocr_command.clone();
        ui.toasts.add_toast(adw::Toast::new(&format!("This PDF looks scanned. Add a text layer with: {cmd}")));
    }
    view.grab_focus();
    page
}
