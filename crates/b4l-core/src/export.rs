//! Annotation export (Markdown for humans, JSON for tools/sync).

use crate::model::Anchor;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub anchor: Anchor,
    /// `#rrggbbaa`
    pub color: String,
    pub note: Option<String>,
    /// Unix seconds.
    pub created: i64,
    /// Nearest preceding outline entry, for grouping.
    pub chapter: Option<String>,
    /// 1-based page of the original PDF, for citations.
    pub pdf_page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationExport {
    pub format: String,
    pub book_id: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub annotations: Vec<Annotation>,
}

pub fn to_json(e: &AnnotationExport) -> String {
    serde_json::to_string_pretty(e).expect("serialisable")
}

pub fn to_markdown(e: &AnnotationExport) -> String {
    let mut out = format!("# {}\n", e.title.as_deref().unwrap_or("Untitled"));
    if let Some(a) = &e.author {
        out += &format!("\n*{a}*\n");
    }
    let mut chapter: Option<&str> = None;
    for a in &e.annotations {
        if a.chapter.as_deref() != chapter {
            chapter = a.chapter.as_deref();
            out += &format!("\n## {}\n", chapter.unwrap_or("—"));
        }
        out += "\n";
        for line in a.anchor.quote.lines() {
            out += &format!("> {line}\n");
        }
        out += &format!(">\n> — p. {}\n", a.pdf_page);
        if let Some(n) = &a.note {
            out += &format!("\n{n}\n");
        }
    }
    out
}
