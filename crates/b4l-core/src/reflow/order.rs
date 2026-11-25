//! Stage 3: reading order by recursive XY-cut.
//!
//! At each level we first look for a vertical gutter (whitespace band that no
//! box crosses) at least `min_gutter` wide and split left|right. Only if there
//! is none do we split top|bottom at the *largest* horizontal gap. Preferring
//! gutters and cutting at the widest gap first is what keeps two-column bodies
//! under a full-width title from being read row by row.
//!
//! Known failure modes (see docs/ARCHITECTURE.md): marginal notes are read
//! before the body; tables are read column by column; magazine layouts with
//! text wrapping around figures. Tagged PDFs should bypass this entirely.

use crate::geom::Rect;

pub fn reading_order(rects: &[Rect], min_gutter: f32) -> Vec<usize> {
    let mut out = Vec::with_capacity(rects.len());
    let items: Vec<usize> = (0..rects.len()).collect();
    cut(&items, rects, min_gutter, &mut out);
    out
}

fn cut(items: &[usize], rects: &[Rect], min_gutter: f32, out: &mut Vec<usize>) {
    if items.len() <= 1 {
        out.extend_from_slice(items);
        return;
    }
    let span_x = |i: &usize| (rects[*i].x0, rects[*i].x1);
    let span_y = |i: &usize| (rects[*i].y0, rects[*i].y1);
    if let Some(m) = largest_gap(items.iter().map(span_x), min_gutter) {
        let (a, b): (Vec<usize>, Vec<usize>) = items.iter().partition(|i| rects[**i].x1 <= m);
        cut(&a, rects, min_gutter, out);
        cut(&b, rects, min_gutter, out);
    } else if let Some(m) = largest_gap(items.iter().map(span_y), 0.01) {
        let (a, b): (Vec<usize>, Vec<usize>) = items.iter().partition(|i| rects[**i].y1 <= m);
        cut(&a, rects, min_gutter, out);
        cut(&b, rects, min_gutter, out);
    } else {
        let mut leaf = items.to_vec();
        leaf.sort_by(|a, b| rects[*a].y0.total_cmp(&rects[*b].y0).then(rects[*a].x0.total_cmp(&rects[*b].x0)));
        out.extend(leaf);
    }
}

/// Midpoint of the widest gap between projected intervals, if >= `min`.
fn largest_gap(spans: impl Iterator<Item = (f32, f32)>, min: f32) -> Option<f32> {
    let mut v: Vec<(f32, f32)> = spans.collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = v.first()?.1;
    let mut best: Option<(f32, f32)> = None; // (width, midpoint)
    for &(s, e) in &v[1..] {
        let gap = s - end;
        if gap >= min && best.is_none_or(|(w, _)| gap > w) {
            best = Some((gap, (s + end) * 0.5));
        }
        end = end.max(e);
    }
    best.map(|(_, m)| m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_then_two_columns() {
        // 0: title spanning both columns; 1,2 left column; 3,4 right column,
        // with right lines vertically interleaved with left ones.
        let rects = [
            Rect::new(50.0, 50.0, 550.0, 70.0),
            Rect::new(50.0, 100.0, 290.0, 110.0),
            Rect::new(50.0, 114.0, 290.0, 124.0),
            Rect::new(310.0, 102.0, 550.0, 112.0),
            Rect::new(310.0, 116.0, 550.0, 126.0),
        ];
        assert_eq!(reading_order(&rects, 10.0), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn single_column_is_top_to_bottom() {
        let rects: Vec<Rect> =
            (0..5).rev().map(|i| Rect::new(50.0, 100.0 + i as f32 * 14.0, 500.0, 110.0 + i as f32 * 14.0)).collect();
        assert_eq!(reading_order(&rects, 10.0), vec![4, 3, 2, 1, 0]);
    }
}
