mod keys;
mod loader;
mod reader;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "io.github.books4linux.Books4Linux";

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_activate(|app| {
        if let Some(w) = app.active_window() {
            return w.present();
        }
        match window::AppState::load() {
            Ok(st) => window::build(app, st).present(),
            Err(e) => eprintln!("books4linux: {e}"),
        }
    });
    // `books4linux file.pdf` / "Open with" from the file manager.
    app.connect_open(|app, files, _| {
        app.activate();
        // TODO: route to window::open_book for files[0] once the window
        // exposes its Ui handle (e.g. via a window subclass).
        let _ = files;
    });
    app.run()
}
