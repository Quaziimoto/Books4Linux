//! Pagination, independent of the text engine. The UI implements
//! [`Measure`] with Pango (line heights for a block at a given width); this
//! module decides page breaks. Pages are computed lazily forward from a
//! [`Position`], so opening a 2000-page book at chapter 30 does not lay out
//! chapters 1-29. A background job may paginate the whole book for "page N of M".

use crate::model::Position;

/// One laid-out line of a block: its height and the byte offset where it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetric {
    pub height: f32,
    pub start: u32,
}

pub trait Measure {
    fn block_count(&self) -> usize;
    /// Lines of `block` laid out at the current width/settings. Images report
    /// a single "line" with the scaled image height.
    fn lines(&mut self, block: usize) -> Vec<LineMetric>;
    /// Vertical space after a block (paragraph spacing).
    fn spacing_after(&self, block: usize) -> f32;
    /// Must the block stay on one page (images, headings kept with next)?
    fn unbreakable(&self, _block: usize) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub start: Position,
    /// Exclusive end; equals the next page's start.
    pub end: Position,
}

/// Fill one page of height `page_h` starting at `start`.
pub fn next_page(m: &mut impl Measure, start: Position, page_h: f32) -> Option<Page> {
    let n = m.block_count();
    if start.block as usize >= n {
        return None;
    }
    let mut y = 0.0;
    let mut block = start.block as usize;
    let mut first = true;
    while block < n {
        let lines = m.lines(block);
        let from = if first { lines.iter().rposition(|l| l.start <= start.offset).unwrap_or(0) } else { 0 };
        first = false;
        let rest = &lines[from..];
        let rest_h: f32 = rest.iter().map(|l| l.height).sum();
        if m.unbreakable(block) && y + rest_h > page_h && y > 0.0 {
            return Some(Page { start, end: Position { block: block as u32, offset: 0 } });
        }
        for l in rest {
            // `y > 0` guarantees progress even if one line exceeds the page.
            // TODO: widow/orphan control (move 1 dangling line to the next page).
            if y + l.height > page_h && y > 0.0 {
                return Some(Page { start, end: Position { block: block as u32, offset: l.start } });
            }
            y += l.height;
        }
        y += m.spacing_after(block);
        block += 1;
    }
    Some(Page { start, end: Position { block: n as u32, offset: 0 } })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Vec<usize>); // lines per block, each 10 high
    impl Measure for Fake {
        fn block_count(&self) -> usize {
            self.0.len()
        }
        fn lines(&mut self, b: usize) -> Vec<LineMetric> {
            (0..self.0[b]).map(|i| LineMetric { height: 10.0, start: i as u32 * 50 }).collect()
        }
        fn spacing_after(&self, _: usize) -> f32 {
            0.0
        }
    }

    #[test]
    fn splits_blocks_across_pages_and_covers_everything() {
        let mut m = Fake(vec![3, 10, 2]);
        let mut pos = Position::default();
        let mut pages = Vec::new();
        while let Some(p) = next_page(&mut m, pos, 55.0) {
            assert!(p.end > p.start, "progress");
            pos = p.end;
            pages.push(p);
        }
        assert_eq!(pages.first().unwrap().start, Position::default());
        assert_eq!(pages.last().unwrap().end, Position { block: 3, offset: 0 });
        assert_eq!(pages[0].end, Position { block: 1, offset: 100 });
    }
}
