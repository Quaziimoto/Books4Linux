//! SQLite library: one row per book (identified by content hash), reading
//! progress, per-book settings overrides, bookmarks, vim marks, annotations.

use crate::{Result, StoreError};
use b4l_core::export::{Annotation, AnnotationExport};
use b4l_core::model::{Anchor, Position};
use b4l_core::settings::SettingsOverride;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MIGRATIONS: &[&str] = &[r#"
    CREATE TABLE books (
        id              TEXT PRIMARY KEY,          -- sha256 of file
        path            TEXT NOT NULL,
        title           TEXT,
        author          TEXT,
        page_count      INTEGER NOT NULL DEFAULT 0,
        added_at        INTEGER NOT NULL,
        last_opened     INTEGER,
        position_block  INTEGER NOT NULL DEFAULT 0,
        position_offset INTEGER NOT NULL DEFAULT 0,
        progress        REAL NOT NULL DEFAULT 0,   -- 0..1, for the shelf
        settings        TEXT NOT NULL DEFAULT '{}',-- SettingsOverride JSON
        needs_ocr       INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE bookmarks (
        id       INTEGER PRIMARY KEY,
        book_id  TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        block    INTEGER NOT NULL,
        offset   INTEGER NOT NULL,
        label    TEXT NOT NULL,
        created  INTEGER NOT NULL
    );
    CREATE TABLE marks (
        book_id  TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        mark     TEXT NOT NULL,
        block    INTEGER NOT NULL,
        offset   INTEGER NOT NULL,
        PRIMARY KEY (book_id, mark)
    );
    CREATE TABLE annotations (
        id        TEXT PRIMARY KEY,
        book_id   TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        anchor    TEXT NOT NULL,                   -- Anchor JSON
        color     TEXT NOT NULL,
        note      TEXT,
        chapter   TEXT,
        pdf_page  INTEGER NOT NULL,
        created   INTEGER NOT NULL,
        updated   INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_book ON bookmarks(book_id);
    CREATE INDEX annotations_book ON annotations(book_id, created);
    CREATE INDEX books_recent ON books(last_opened DESC);
"#];

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn json_err(e: serde_json::Error) -> StoreError {
    StoreError::Serde(e.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct BookRecord {
    pub id: String,
    pub path: PathBuf,
    pub title: Option<String>,
    pub author: Option<String>,
    pub page_count: u32,
    pub last_opened: Option<i64>,
    pub position: Position,
    pub progress: f32,
    pub needs_ocr: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub position: Position,
    pub label: String,
}

pub struct Library {
    conn: Connection,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let version: usize = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, m) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(m)?;
            tx.pragma_update(None, "user_version", i + 1)?;
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Insert or refresh metadata; keeps progress/settings if the book exists
    /// (e.g. the file was moved: same hash, new path).
    pub fn upsert_book(&self, b: &BookRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO books (id, path, title, author, page_count, added_at, needs_ocr)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET path = excluded.path, title = excluded.title,
                author = excluded.author, page_count = excluded.page_count, needs_ocr = excluded.needs_ocr",
            params![b.id, b.path.to_string_lossy(), b.title, b.author, b.page_count, now(), b.needs_ocr],
        )?;
        Ok(())
    }

    fn row_to_book(r: &rusqlite::Row<'_>) -> rusqlite::Result<BookRecord> {
        Ok(BookRecord {
            id: r.get(0)?,
            path: PathBuf::from(r.get::<_, String>(1)?),
            title: r.get(2)?,
            author: r.get(3)?,
            page_count: r.get(4)?,
            last_opened: r.get(5)?,
            position: Position { block: r.get(6)?, offset: r.get(7)? },
            progress: r.get(8)?,
            needs_ocr: r.get(9)?,
        })
    }

    const BOOK_COLS: &str =
        "id, path, title, author, page_count, last_opened, position_block, position_offset, progress, needs_ocr";

    /// Most recently opened first, then most recently added.
    pub fn books(&self) -> Result<Vec<BookRecord>> {
        let sql = format!("SELECT {} FROM books ORDER BY last_opened DESC NULLS LAST, added_at DESC", Self::BOOK_COLS);
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([], Self::row_to_book)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn book(&self, id: &str) -> Result<Option<BookRecord>> {
        let sql = format!("SELECT {} FROM books WHERE id = ?1", Self::BOOK_COLS);
        Ok(self.conn.query_row(&sql, [id], Self::row_to_book).optional()?)
    }

    pub fn remove_book(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM books WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Called on page turns (debounced by the UI).
    pub fn save_position(&self, id: &str, pos: Position, progress: f32) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET position_block = ?2, position_offset = ?3, progress = ?4, last_opened = ?5 WHERE id = ?1",
            params![id, pos.block, pos.offset, progress, now()],
        )?;
        Ok(())
    }

    pub fn settings_override(&self, id: &str) -> Result<SettingsOverride> {
        let s: Option<String> =
            self.conn.query_row("SELECT settings FROM books WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        match s {
            Some(s) => serde_json::from_str(&s).map_err(json_err),
            None => Ok(SettingsOverride::default()),
        }
    }

    pub fn set_settings_override(&self, id: &str, o: &SettingsOverride) -> Result<()> {
        let s = serde_json::to_string(o).map_err(json_err)?;
        self.conn.execute("UPDATE books SET settings = ?2 WHERE id = ?1", params![id, s])?;
        Ok(())
    }

    pub fn add_bookmark(&self, id: &str, pos: Position, label: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO bookmarks (book_id, block, offset, label, created) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, pos.block, pos.offset, label, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn bookmarks(&self, id: &str) -> Result<Vec<Bookmark>> {
        let mut st = self
            .conn
            .prepare("SELECT id, block, offset, label FROM bookmarks WHERE book_id = ?1 ORDER BY block, offset")?;
        let rows = st.query_map([id], |r| {
            Ok(Bookmark { id: r.get(0)?, position: Position { block: r.get(1)?, offset: r.get(2)? }, label: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn delete_bookmark(&self, bookmark_id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM bookmarks WHERE id = ?1", [bookmark_id])?;
        Ok(())
    }

    pub fn set_mark(&self, id: &str, mark: char, pos: Position) -> Result<()> {
        self.conn.execute(
            "INSERT INTO marks (book_id, mark, block, offset) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(book_id, mark) DO UPDATE SET block = excluded.block, offset = excluded.offset",
            params![id, mark.to_string(), pos.block, pos.offset],
        )?;
        Ok(())
    }

    pub fn mark(&self, id: &str, mark: char) -> Result<Option<Position>> {
        Ok(self
            .conn
            .query_row(
                "SELECT block, offset FROM marks WHERE book_id = ?1 AND mark = ?2",
                params![id, mark.to_string()],
                |r| Ok(Position { block: r.get(0)?, offset: r.get(1)? }),
            )
            .optional()?)
    }

    /// Insert or replace (by annotation id).
    pub fn save_annotation(&self, book_id: &str, a: &Annotation) -> Result<()> {
        let anchor = serde_json::to_string(&a.anchor).map_err(json_err)?;
        self.conn.execute(
            "INSERT INTO annotations (id, book_id, anchor, color, note, chapter, pdf_page, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET anchor = excluded.anchor, color = excluded.color,
                note = excluded.note, chapter = excluded.chapter, updated = excluded.updated",
            params![a.id, book_id, anchor, a.color, a.note, a.chapter, a.pdf_page, a.created, now()],
        )?;
        Ok(())
    }

    pub fn delete_annotation(&self, annotation_id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM annotations WHERE id = ?1", [annotation_id])?;
        Ok(())
    }

    pub fn annotations(&self, book_id: &str) -> Result<Vec<Annotation>> {
        let mut st = self.conn.prepare(
            "SELECT id, anchor, color, note, created, chapter, pdf_page FROM annotations WHERE book_id = ?1",
        )?;
        let rows = st.query_map([book_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, anchor, color, note, created, chapter, pdf_page) = row?;
            let anchor: Anchor = serde_json::from_str(&anchor).map_err(json_err)?;
            out.push(Annotation { id, anchor, color, note, created, chapter, pdf_page });
        }
        out.sort_by_key(|a| a.anchor.start);
        Ok(out)
    }

    pub fn export(&self, book_id: &str) -> Result<AnnotationExport> {
        let book = self.book(book_id)?;
        Ok(AnnotationExport {
            format: "books4linux-annotations/1".into(),
            book_id: book_id.into(),
            title: book.as_ref().and_then(|b| b.title.clone()),
            author: book.and_then(|b| b.author),
            annotations: self.annotations(book_id)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use b4l_core::settings::Theme;

    fn book() -> BookRecord {
        BookRecord {
            id: "abc".into(),
            path: "/tmp/a.pdf".into(),
            title: Some("A Book".into()),
            author: Some("Someone".into()),
            page_count: 10,
            last_opened: None,
            position: Position::default(),
            progress: 0.0,
            needs_ocr: false,
        }
    }

    #[test]
    fn progress_settings_annotations_round_trip() {
        let lib = Library::in_memory().unwrap();
        lib.upsert_book(&book()).unwrap();
        lib.save_position("abc", Position { block: 7, offset: 12 }, 0.4).unwrap();
        // Re-import (file moved) keeps progress.
        lib.upsert_book(&BookRecord { path: "/new/a.pdf".into(), ..book() }).unwrap();
        let b = lib.book("abc").unwrap().unwrap();
        assert_eq!(b.position, Position { block: 7, offset: 12 });
        assert_eq!(b.path, PathBuf::from("/new/a.pdf"));

        let o = SettingsOverride { font_size: Some(20.0), theme: Some(Theme::Sepia), ..Default::default() };
        lib.set_settings_override("abc", &o).unwrap();
        assert_eq!(lib.settings_override("abc").unwrap(), o);

        lib.set_mark("abc", 'a', Position { block: 3, offset: 0 }).unwrap();
        assert_eq!(lib.mark("abc", 'a').unwrap(), Some(Position { block: 3, offset: 0 }));

        let anchor = Anchor {
            start: Position { block: 2, offset: 0 },
            end: Position { block: 2, offset: 9 },
            quote: "Some text".into(),
            prefix: String::new(),
            suffix: " follows".into(),
            extractor_version: 1,
        };
        let a = Annotation {
            id: "n1".into(),
            anchor,
            color: "#ffee0080".into(),
            note: Some("Important.".into()),
            created: 0,
            chapter: Some("Chapter 1".into()),
            pdf_page: 3,
        };
        lib.save_annotation("abc", &a).unwrap();
        let md = b4l_core::export::to_markdown(&lib.export("abc").unwrap());
        assert!(md.contains("# A Book") && md.contains("> Some text") && md.contains("Important."), "{md}");

        lib.remove_book("abc").unwrap();
        assert!(lib.annotations("abc").unwrap().is_empty(), "cascade delete");
    }
}
