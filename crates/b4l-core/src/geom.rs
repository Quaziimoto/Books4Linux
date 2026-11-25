use serde::{Deserialize, Serialize};

/// Axis-aligned rectangle in PDF points, **top-left origin, y grows down**.
/// Backends must convert from PDF's bottom-left user space.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn center_y(&self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    /// Overlap of the vertical extents divided by the smaller height (0..=1).
    pub fn v_overlap_ratio(&self, o: &Rect) -> f32 {
        let overlap = self.y1.min(o.y1) - self.y0.max(o.y0);
        let min_h = self.height().min(o.height()).max(f32::EPSILON);
        (overlap / min_h).clamp(0.0, 1.0)
    }
}
