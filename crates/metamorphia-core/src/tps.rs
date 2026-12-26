//! Thin-plate-spline fit.
//!
//! The spline models the displacement `target - source` as a low-order polynomial plus one
//! radial term `r² ln r²` per point (Duchon 1977; Bookstein 1989).

use glam::DVec2;

use crate::field::WarpField;

/// Points closer than this fraction of the point set's extent count as one.
const MERGE_DISTANCE: f64 = 1e-7;

#[derive(Clone, Debug)]
pub struct ThinPlateSpline {
    origin: DVec2,
    inv_scale: f64,
    /// Normalised centres and their weights.
    terms: Vec<(DVec2, DVec2)>,
    /// Displacement `constant + u * linear_u + v * linear_v` in normalised coordinates.
    constant: DVec2,
    linear: [(DVec2, DVec2); 2],
}

impl ThinPlateSpline {
    /// Fits one spline per target set, all from the same sources, with a single factorisation.
    ///
    /// Works for any number of points. When they don't span the plane (none, one, or all on a
    /// line) the polynomial leaves out the directions the points say nothing about, so the
    /// displacement stays constant along them. Coincident sources are merged and their targets averaged.
    ///
    /// `None` when an input isn't finite or the system can't be solved.
    pub fn fit<const N: usize>(sources: &[DVec2], targets: [&[DVec2]; N], lambda: f64) -> Option<[Self; N]> {
        if targets.iter().any(|t| t.len() != sources.len())
            || !lambda.is_finite()
            || lambda < 0.0
            || !sources.iter().chain(targets.into_iter().flatten()).all(|p| p.is_finite())
        {
            return None;
        }
        if sources.is_empty() {
            return Some(std::array::from_fn(|_| Self::identity()));
        }

        let count = sources.len() as f64;
        let origin = sources.iter().sum::<DVec2>() / count;
        let extent = sources.iter().map(|p| p.distance(origin)).fold(0.0, f64::max);
        let inv_scale = if extent > 0.0 { 1.0 / extent } else { 1.0 };

        // Merge coincident points: (normalised source, displacement sums, how many).
        let mut merged: Vec<(DVec2, [DVec2; N], f64)> = Vec::with_capacity(sources.len());
        for (i, &p) in sources.iter().enumerate() {
            let q = (p - origin) * inv_scale;
            let d: [DVec2; N] = std::array::from_fn(|k| targets[k][i] - p);
            match merged.iter_mut().find(|m| m.0.distance(q) < MERGE_DISTANCE) {
                Some(m) => {
                    for (sum, d) in m.1.iter_mut().zip(d) {
                        *sum += d;
                    }
                    m.2 += 1.0;
                }
                None => merged.push((q, d, 1.0)),
            }
        }

        let axes = polynomial_axes(&merged.iter().map(|m| m.0).collect::<Vec<_>>());
        let n = merged.len();
        let size = n + 1 + axes.len();
        let cols = size + 2 * N;
        let mut m = vec![0.0; size * cols];
        // Solves for the weights times this, or much smoothing would dwarf the polynomial's part.
        let balance = lambda.max(1.0);
        for (i, (p, sums, weight)) in merged.iter().enumerate() {
            for (j, (q, ..)) in merged.iter().enumerate() {
                m[i * cols + j] = kernel(p.distance_squared(*q)) / balance;
            }
            // This kernel is conditionally positive definite, so smoothing adds to the diagonal.
            m[i * cols + i] += lambda / weight / balance;
            for (k, basis) in std::iter::once(1.0).chain(axes.iter().map(|a| a.dot(*p))).enumerate() {
                m[i * cols + n + k] = basis;
                m[(n + k) * cols + i] = basis;
            }
            for (k, sum) in sums.iter().enumerate() {
                let d = *sum / *weight;
                m[i * cols + size + 2 * k] = d.x;
                m[i * cols + size + 2 * k + 1] = d.y;
            }
        }
        solve(&mut m, size, cols)?;

        Some(std::array::from_fn(|k| {
            let at = |row: usize| DVec2::new(m[row * cols + size + 2 * k], m[row * cols + size + 2 * k + 1]);
            let mut linear = [(DVec2::ZERO, DVec2::ZERO); 2];
            for (i, axis) in axes.iter().enumerate() {
                linear[i] = (*axis, at(n + 1 + i));
            }
            Self {
                origin,
                inv_scale,
                terms: merged.iter().enumerate().map(|(i, p)| (p.0, at(i) / balance)).collect(),
                constant: at(n),
                linear,
            }
        }))
    }

    fn identity() -> Self {
        Self {
            origin: DVec2::ZERO,
            inv_scale: 1.0,
            terms: Vec::new(),
            constant: DVec2::ZERO,
            linear: [(DVec2::ZERO, DVec2::ZERO); 2],
        }
    }
}

impl WarpField for ThinPlateSpline {
    fn map(&self, p: DVec2) -> DVec2 {
        let [q] = Self::map_all(std::array::from_ref(self), p);
        q
    }
}

impl ThinPlateSpline {
    /// Evaluates splines from the same [`fit`](Self::fit), which share their centres: each kernel,
    /// the expensive part, is computed once.
    pub(crate) fn map_all<const N: usize>(splines: &[Self; N], p: DVec2) -> [DVec2; N] {
        let Some(first) = splines.first() else { return [p; N] };
        let q = (p - first.origin) * first.inv_scale;
        let mut d = std::array::from_fn(|k| {
            let mut d = splines[k].constant;
            for (axis, slope) in splines[k].linear {
                d += slope * axis.dot(q);
            }
            d
        });
        for (i, (centre, _)) in first.terms.iter().enumerate() {
            let value = kernel(q.distance_squared(*centre));
            for (d, spline) in d.iter_mut().zip(splines) {
                *d += spline.terms[i].1 * value;
            }
        }
        d.map(|d| p + d)
    }
}

/// `r² ln r²`, from the squared distance.
fn kernel(r2: f64) -> f64 {
    if r2 > 0.0 { r2 * r2.ln() } else { 0.0 }
}

/// The directions (0, 1 or 2 orthonormal axes) in which centred points spread.
fn polynomial_axes(points: &[DVec2]) -> Vec<DVec2> {
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        xx += p.x * p.x;
        xy += p.x * p.y;
        yy += p.y * p.y;
    }
    // Principal axis of the 2x2 scatter matrix.
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let main = DVec2::from_angle(angle);
    let spread = |axis: DVec2| points.iter().map(|p| p.dot(axis).abs()).fold(0.0, f64::max);
    [main, main.perp()].into_iter().filter(|a| spread(*a) > 1e-6).collect()
}

/// Gauss-Jordan elimination with partial pivoting on a row-major augmented matrix; the solution
/// replaces the right-hand columns.
fn solve(m: &mut [f64], size: usize, cols: usize) -> Option<()> {
    for col in 0..size {
        let pivot = (col..size).max_by(|&a, &b| m[a * cols + col].abs().total_cmp(&m[b * cols + col].abs()))?;
        if m[pivot * cols + col].abs() < 1e-14 {
            return None;
        }
        if pivot != col {
            for k in col..cols {
                m.swap(col * cols + k, pivot * cols + k);
            }
        }
        let inv = 1.0 / m[col * cols + col];
        for k in col..cols {
            m[col * cols + k] *= inv;
        }
        let pivot_row = m[col * cols + col..(col + 1) * cols].to_vec();
        for row in 0..size {
            let factor = m[row * cols + col];
            if row != col && factor != 0.0 {
                for (v, p) in m[row * cols + col..(row + 1) * cols].iter_mut().zip(&pivot_row) {
                    *v -= factor * p;
                }
            }
        }
    }
    m.iter().all(|v| v.is_finite()).then_some(())
}
