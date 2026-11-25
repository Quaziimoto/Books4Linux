# Books4Linux — Architecture

A native Linux reader that reflows PDFs into book-like text you can restyle, instead of showing fixed pages you have to zoom around.

## 1. Technology choices

### PDF engine — **pdfium-render** (default), MuPDF as an optional alternative

| Option | Text extraction for reflow | Rendering | License | Verdict |
|---|---|---|---|---|
| **pdfium-render** | Per-character unicode, loose/tight bounds, font name/size/weight/italic/fixed-pitch, render mode, `is_hyphen`, outline, structure tree | Excellent (Chrome's engine) | Apache-2.0/BSD | **Chosen.** Gives everything the reflow engine needs, with a permissive license. The library is loaded at runtime: ship `libpdfium.so` in the Flatpak, or point `B4L_PDFIUM_DIR` at one from bblanchon/pdfium-binaries. |
| **mupdf** (mupdf-rs) | Best in class: `stext` already groups chars into lines and blocks, detects paragraphs, and handles ligatures and dehyphenation well | Excellent, fast | **AGPL-3.0** (or a commercial license) | Technically the strongest, but AGPL forces the whole app to be AGPL. It is in Fedora repos and the crate vendors the C source. Slot it in as a second `PdfBackend` if the license is acceptable. |
| lopdf / pdf (pure Rust) | None. They parse objects only; you would have to write a content-stream interpreter, font decoding (ToUnicode, CMaps, Type3) and text positioning yourself | None | MIT | Not viable for this product: font decoding is a multi-year project. Useful later for *writing* annotations back into PDFs. |

Every engine sits behind `b4l_core::backend::PdfBackend`. The reflow engine sees only positioned glyphs, so switching engines changes no layout code.

### Text layout — **Pango, via GTK**

E-reader typography needs justification, hyphenation, letter spacing, line height, bidi, complex scripts, font fallback via fontconfig, and IME/accessibility integration. Pango already does all of that and is what GTK uses.

* `cosmic-text` is very good (shaping via rustybuzz, fallback, editing), but has no justification and no hyphenation, and you'd own the accessibility bridge.
* `rustybuzz` is just shaping. You'd have to write line breaking, justification, fallback and bidi yourself.
* `fontdue` is a rasteriser with naive layout, so not suitable.

Two Pango gaps and their workarounds, both implemented:

* **Hyphenation:** Pango only breaks at break opportunities, and its built-in word-internal hyphenation is weak. We insert U+00AD soft hyphens from Knuth–Liang dictionaries (`hyphenation` crate). Pango draws a hyphen only where it actually breaks. Turning hyphenation off means not inserting them and setting `insert_hyphens=false`.
* **Word spacing:** Pango has no word-spacing attribute, so we apply `letter_spacing` to the space characters only.

### GUI — **gtk4-rs + libadwaita**

| | Fit for this app |
|---|---|
| **gtk4 + libadwaita** | **Chosen.** Native on Linux, Pango text, real AT-SPI accessibility (Orca), and `GtkAccessibleText` (4.14) for custom text widgets. Also follows the system dark/high-contrast preference, uses portal file chooser and Flatpak, and has adaptive layouts (`NavigationView`, `OverlaySplitView`). The cost is more boilerplate (GObject subclassing) and being Linux-first. |
| iced | Pleasant Elm architecture with cosmic-text. No hyphenation or justification; accessibility is still early. |
| egui | Immediate mode, which suits tools, not long-form typography. Weak text layout control and limited accessibility. |
| slint | Good declarative UI, but its text layout is too limited for book typography, and custom text rendering means leaving its model. |
| tauri | The honest runner-up: WebKitGTK's CSS gives `hyphens:auto`, justify, columns and fonts for free. Costs: a JS/HTML UI layer, the webview's memory footprint, keyboard/a11y routed through the DOM, and "native" in name only. Choose it if web skills matter more than native feel. |

## 2. Architecture

```
crates/
├── b4l-core   pure Rust, no native deps, fully unit-tested
│   ├── backend.rs     PdfBackend trait + RawPage/Glyph (the engine seam)
│   ├── reflow/        glyphs → semantic blocks
│   │   ├── lines.rs       stage 1: glyphs → line segments (split at gutters)
│   │   ├── furniture.rs   stage 2: running headers/footers/page numbers
│   │   ├── order.rs       stage 3: XY-cut reading order
│   │   └── blocks.rs      stage 4: classify + paragraphs, dehyphenation, footnotes
│   ├── model.rs       Document, Block, RichText, Position, Anchor
│   ├── settings.rs    ReadingSettings + sparse SettingsOverride
│   ├── hyphenate.rs   Knuth–Liang (dehyphenation + soft hyphens, offset maps)
│   ├── paginate.rs    lazy page breaking over a `Measure` trait
│   ├── keymap.rs      vim-style sequences, counts, marks
│   └── export.rs      annotations → Markdown / JSON
├── b4l-pdf    pdfium backend, file hashing, `examples/reflow.rs` CLI
├── b4l-store  config.toml, SQLite library, postcard document cache
└── b4l-app    GTK4/libadwaita UI
    ├── window.rs      library shelf ↔ reader (NavigationView), TOC sidebar
    ├── loader.rs      worker thread: hash → cache hit or extract+reflow
    ├── keys.rs        GDK key → keymap string
    └── reader/        ReaderView widget (snapshot + Pango), text.rs layout
```

**Dependency rule:** `core` depends on nothing native. `pdf` and `store` depend on `core`. Only `app` knows about GTK. All reflow and pagination logic can be tested headless, and `cargo test` at the root never needs GTK headers.

### Data flow

```
file.pdf ─sha256─► id ─► DocCache hit? ──yes──────────────────────────┐
                          │no                                          ▼
               (worker thread) PdfiumBackend ─► RawPage[] ─► reflow ─► Document ─► cache
                                                                       │
 config.toml ─► ReadingSettings ─┐                                     ▼
 library.db  ─► SettingsOverride ┴─► resolve ─► ReaderView ─► Pango layouts per block
                                                    │          (LRU by block, cleared on
                                                    ▼           width/settings change)
                                    paginate::next_page(pos) ─► draw visible blocks
```

## 3. Reflow strategy

1. **Line segments** (`lines.rs`). Walk glyphs in content-stream order. Start a new segment when the baseline changes, the text runs backwards, or a gap is wider than 1.5 em (a column gutter or table cell). Insert spaces at gaps over 0.2 em. Detect superscripts by size and rise.
2. **Furniture** (`furniture.rs`). Lines in the top or bottom 9 % band whose digit-normalised text repeats on at least 25 % of pages (minimum 3) are running headers or footers. Bare numbers or roman numerals in the bands are page numbers.
3. **Reading order** (`order.rs`). Recursive XY-cut over line and figure boxes. Prefer a vertical gutter (at least 1 em) and fall back to the *largest* horizontal gap. This handles a title over two columns, nested columns, and full-width figures between columns.
4. **Blocks** (`blocks.rs`):
   * The body size is the size carrying the most characters. Headings are lines at ≥ 1.15× body, ranked by size into levels. A short, fully bold, unpunctuated paragraph becomes a run-in heading.
   * Code is a line with ≥ 80 % monospace glyphs. Lists start with a bullet or enumerator. Footnotes are lines at ≤ 0.88× body in the lower page.
   * A paragraph breaks on a vertical gap over 0.7 em, a first-line indent, or a short previous line ending a sentence.
   * A paragraph continues across columns and pages when the previous text did not end a sentence and the next line starts lowercase. Footnotes are held back and emitted after the paragraph they interrupted.
   * **Dehyphenation.** Document vocabulary comes first: if "well-known" appears mid-line anywhere, keep the hyphen; if "wellknown" does, join. Otherwise fall back to the Knuth–Liang dictionary. A dictionary alone gets compounds wrong, because the patterns also break "well|known"; this is covered by a test.
5. **Images.** Images over 24 pt become `Figure` blocks in reading order, and a following "Figure…/Fig./Table…" line becomes the caption. Full-page backgrounds are ignored, so OCR'd scans with an invisible text layer reflow normally.
6. **Unreflowable content.** Tables, math and diagrams render as cropped bitmaps of the original page region (`PdfBackend::render(page, Some(rect))`). That beats garbled reflow. Each block keeps `SourceRef`s, so "show original page here" (`o`) is always one key away.

### Scanned PDFs

`page_kind()` flags pages with fewer than 10 glyphs or more than a third replacement/private-use glyphs, which usually means broken ToUnicode maps. Those pages become `PageImage` blocks displayed fit-to-width (inverted in dark themes), and the book is marked `needs_ocr`.

The app offers the configured `ocrmypdf --skip-text --deskew {in} {out}` command. It adds a text layer, after which the book reflows normally and keeps its progress, because the new file is re-linked by hash. Shelling out to OCRmyPDF/Tesseract beats embedding OCR: better quality, and no 50 MB of models in the app.

### Tagged PDFs (roadmap)

When `/StructTreeRoot` exists, pdfium's structure-tree API gives real reading order and roles (H1, P, L, Table, Figure, Note). Stages 3–4 should then be bypassed: this is the single biggest fidelity win for modern exported PDFs.

## 4. Data model and persistence

* **`Document`**: an ordered list of `Block { kind, source: Vec<SourceRef> }`, plus the outline (mapped to block ids, or synthesised from headings) and page info.
* **`Position { block, offset }`**: progress, bookmarks and marks are stored as a block plus a byte offset, **never page numbers**, so they survive any font or margin change.
* **`Anchor`** (highlights): `start/end` positions plus `quote/prefix/suffix` (W3C TextQuoteSelector style). If a future extractor version shifts block ids, re-anchor by fuzzy text search.
* **Settings**: the global `ReadingSettings` lives in `~/.config/books4linux/config.toml`. Each book stores a sparse `SettingsOverride` (only changed fields) as JSON in SQLite. `effective = global.resolve(override)`. Changing a global default therefore still affects every book that didn't override that field. One macro generates both types, so they can't drift apart.
* **SQLite** (`~/.local/share/books4linux/library.sqlite3`): books (keyed by content hash, so moved files keep their progress), bookmarks, marks and annotations, with migrations via `user_version`.
* **Cache** (`~/.cache/books4linux/documents/<sha>.v<EXTRACTOR_VERSION>.postcard`): bumping `EXTRACTOR_VERSION` invalidates every cached reflow.

Example `config.toml`:

```toml
[reading]
font_family = "Literata"
font_size = 14.0
line_height = 1.55
letter_spacing = 0.0
word_spacing = 0.05
alignment = "justify"        # left | justify | center
max_line_chars = 68
view_mode = "paged"          # paged | scroll
hyphenation = true
theme = { name = "sepia" }   # system | light | dark | sepia | high-contrast | custom
# theme = { name = "custom", text = "#222", background = "#fffff0", accent = "#a33", highlight = "#ffee0080" }

[reading.margins]
top = 48.0
bottom = 48.0
left = 32.0
right = 32.0

[library]
watch_dirs = ["~/Books"]
ocr_command = "ocrmypdf --skip-text --deskew {in} {out}"

[keys]
"C-f" = "next-page"
"g t" = "toggle-toc"
```

## 5. Keyboard

| Keys | Action |
|---|---|
| `j`/`k`, arrows | scroll (in paged mode: page) |
| `l`/`h`, Space/Shift+Space, PgDn/PgUp | next/previous page |
| `C-d`/`C-u` | half page |
| `gg` / `G` / `50%` / `120gg` | top / end / percent / block |
| `]]` / `[[` | next/previous chapter |
| `/`, `n`, `N` | search |
| `t` | table of contents |
| `b` | bookmark |
| `m{a-z}` / `'{a-z}` / `''`, `C-o` | set mark / jump to mark / jump back |
| `s` | paged ↔ scroll |
| `o` | show the original PDF page |
| `+` / `-` | font size |
| `T` | cycle theme |
| `v`, `y`, `a` | visual select, highlight, annotate |
| `q` / `ZZ` | library / quit |

Counts work everywhere (`5j`). Every binding is remappable in `[keys]`.

## 6. Accessibility

* `ReaderView` has the `Document` role and exposes the visible text. The full solution is implementing `GtkAccessibleText` (GTK 4.14), so Orca gets caret, word and line navigation and selection.
* A high-contrast theme is included, the System theme follows libadwaita's dark preference, and the desktop text scale is honoured because Pango uses the widget's font context.
* Everything is keyboard-reachable, and focus returns to the reader after TOC navigation.
* Roadmap: read-aloud via `speech-dispatcher` (block-by-block TTS with the current sentence highlighted), and a reduced-motion setting for page transitions.

## 7. Performance

* **Extraction runs once per file.** It happens on a worker thread and is then served from the postcard cache, which loads in milliseconds even for thousands of pages.
* **Pagination is lazy:** `next_page(pos)` lays out only the blocks on screen. Backward paging re-paginates from a couple of pages back. A background pass can compute "page N of M" when wanted.
* **Layout cache:** one Pango layout per block, dropped on resize or settings change. Next step: bound it with an LRU (about 500 blocks).
* **Next steps:** stream reflow (show the first chapters while the rest extracts); render figures at screen DPI on the worker and cache textures; debounce progress writes.

## 8. Roadmap

**MVP (v0.1) — "read a novel or a paper comfortably"**
- [x] pdfium extraction → reflow (columns, furniture, headings, lists, footnotes, dehyphenation)
- [x] Paged + scroll modes, all typography settings in the engine, themes, vim keys, TOC
- [x] Library with progress, per-book overrides, bookmarks, marks; document cache
- [ ] Settings dialog (adw::PreferencesDialog) wired to `ReaderView::set_settings`
- [ ] Figure/page bitmaps (backend `render` → `gdk::MemoryTexture`)
- [ ] Search (`/`) across `plain_text()` with match highlighting
- [ ] "Open with" from the file manager; Flatpak manifest bundling libpdfium

**v0.2 — annotate**
- Text selection (Pango hit-testing via `xy_to_index`, mapped back through the soft-hyphen offset map), highlights, notes, a sidebar listing them
- Markdown/JSON export (already in core), plus an optional JSON sidecar next to the PDF for Syncthing/Nextcloud sync
- Original-page view (`o`) with the reflowed position highlighted

**v0.3 — fidelity**
- Tagged-PDF path (structure tree), table detection (ruling lines + aligned cells → `Table` block or crisp crop)
- Language from `/Lang` → per-language hyphenation dictionaries
- OCR flow in-app (run ocrmypdf with progress, re-link by hash)
- A golden-file test corpus: PDFs → expected Markdown, diffed in CI

**v1.0**
- `GtkAccessibleText`, TTS, two-page spreads, EPUB export of the reflowed book, watch folders, collections/tags, cover thumbnails

## 9. The hard problems, and the pragmatic answers

1. **Reading order on complex layouts.** XY-cut fails on text wrapping around figures, marginal notes and magazine layouts. Mitigations: tagged PDFs first; a per-book "layout: single column / auto" override; and as a last resort the original-page view. An ML layout model (ONNX, e.g. a DocLayNet-trained detector) is a plausible v2 plugin, but don't start there.
2. **Garbled text.** This comes from fonts without ToUnicode maps, and from ligatures (`ﬁ`, which should be NFKC-normalised in the backend). Detect it via the replacement/private-use ratio and fall back to the image page plus OCR.
3. **Tables and math.** Don't reflow them; show crisp crops. A wrong reflowed table is worse than a small image of a correct one.
4. **Dehyphenation.** Dictionaries alone mis-join compounds. Evidence from the document's own vocabulary resolves most cases, and the dictionary covers the rest.
5. **Stable positions across settings and extractor versions.** Block plus offset for speed, and quote anchors for re-anchoring. Never store page numbers.
6. **Heuristics regress silently.** Build the golden-file corpus early (`examples/reflow.rs --debug` already prints the source boxes) and treat every bad PDF as a new test case.
7. **pdfium distribution and thread-safety.** It isn't in distro repos, so bundle it in the Flatpak. It isn't thread-safe, so keep one backend per worker thread; the `thread_safe` feature serialises calls anyway.
