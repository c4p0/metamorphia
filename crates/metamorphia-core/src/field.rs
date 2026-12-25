use glam::DVec2;

/// A map from output positions to source positions.
pub trait WarpField {
    fn map(&self, p: DVec2) -> DVec2;
}

/// A field evaluated on a regular grid and interpolated bilinearly in between.
///
/// Evaluating a spline costs one logarithm per point and pixel; the lattice pays that only once
/// per cell corner.
#[derive(Clone, Debug)]
pub struct Lattice {
    step: f64,
    cols: usize,
    rows: usize,
    nodes: Vec<DVec2>,
}

/// Where a warp turns the image over on itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldReport {
    pub folded_cells: usize,
    pub cells: usize,
    /// Smallest area scale of any cell; 0 or less is a fold.
    pub min_area_scale: f64,
}

impl Lattice {
    /// Final quality. For 40 points at least 20 px apart on a 1080p frame, moving up to 20 px per
    /// axis, the error is about 0.01 px for 99% of the pixels and 0.3 px at worst, next to a
    /// control point (`examples/lattice_error.rs`). Denser points raise it (0.05 px for 99% at
    /// four times the density), and it grows with the square of the step.
    pub const DEFAULT_STEP: usize = 4;
    pub const PREVIEW_STEP: usize = 8;

    /// Covers `width` x `height` pixels with cells of `step` pixels.
    pub fn new(field: &impl WarpField, width: usize, height: usize, step: usize) -> Self {
        let step = step.max(1);
        let cols = width.div_ceil(step) + 1;
        let rows = height.div_ceil(step) + 1;
        let nodes = (0..rows)
            .flat_map(|j| (0..cols).map(move |i| DVec2::new((i * step) as f64, (j * step) as f64)))
            .map(|p| field.map(p))
            .collect();
        Self { step: step as f64, cols, rows, nodes }
    }

    pub fn folds(&self) -> FoldReport {
        let mut report =
            FoldReport { folded_cells: 0, cells: (self.cols - 1) * (self.rows - 1), min_area_scale: f64::INFINITY };
        let area = self.step * self.step;
        for j in 0..self.rows - 1 {
            for i in 0..self.cols - 1 {
                let k = j * self.cols + i;
                let (p00, p10) = (self.nodes[k], self.nodes[k + 1]);
                let (p01, p11) = (self.nodes[k + self.cols], self.nodes[k + self.cols + 1]);
                // A bilinear cell's Jacobian is linear along each edge: its minimum is at a corner.
                let min = [
                    (p10 - p00).perp_dot(p01 - p00),
                    (p10 - p00).perp_dot(p11 - p10),
                    (p11 - p01).perp_dot(p01 - p00),
                    (p11 - p01).perp_dot(p11 - p10),
                ]
                .into_iter()
                .fold(f64::INFINITY, f64::min)
                    / area;
                report.folded_cells += usize::from(min <= 0.0);
                report.min_area_scale = report.min_area_scale.min(min);
            }
        }
        report
    }
}

impl WarpField for Lattice {
    fn map(&self, p: DVec2) -> DVec2 {
        let g = p / self.step;
        let i = (g.x.max(0.0) as usize).min(self.cols - 2);
        let j = (g.y.max(0.0) as usize).min(self.rows - 2);
        let (u, v) = (g.x - i as f64, g.y - j as f64);
        let k = j * self.cols + i;
        let top = self.nodes[k].lerp(self.nodes[k + 1], u);
        let bottom = self.nodes[k + self.cols].lerp(self.nodes[k + self.cols + 1], u);
        top.lerp(bottom, v)
    }
}
