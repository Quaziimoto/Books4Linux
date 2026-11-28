# Books4Linux

NOTE: Built entirely w/ Claude Opus 5.5

Read PDFs like books: reflowed, restyled text with paged or scroll reading, instead of fixed pages you zoom around.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design.

## Build

```sh
# Engine, persistence and PDF backend (no GTK needed)
cargo test

# Try the reflow engine on a real PDF (needs libpdfium.so, e.g. from
# https://github.com/bblanchon/pdfium-binaries)
B4L_PDFIUM_DIR=/path/to/pdfium/lib cargo run -p b4l-pdf --example reflow -- book.pdf --debug

# GUI (Fedora)
sudo dnf install gtk4-devel libadwaita-devel
B4L_PDFIUM_DIR=/path/to/pdfium/lib cargo run -p b4l-app
```

## Layout

| Crate | Purpose |
|---|---|
| `b4l-core` | Document model, PDF reflow pipeline, settings, pagination, keymap, export. Pure Rust. |
| `b4l-pdf` | pdfium backend behind the `PdfBackend` trait. |
| `b4l-store` | `config.toml`, SQLite library, reflow cache. |
| `b4l-app` | GTK4 + libadwaita UI. |
