use glam::DVec2;

use crate::{Image, points::EdgeMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Fast, for previews.
    #[default]
    Bilinear,
    /// Catmull-Rom, limited to the range of the pixels in each line so edges don't ring.
    Bicubic,
}

/// Reads `image` at a continuous position; pixel centres are at `+0.5`.
#[inline]
pub fn sample(image: &Image, p: DVec2, filter: Filter, edge: EdgeMode) -> [f32; 4] {
    let q = p - 0.5;
    // Snap round-off so that an identity warp returns the pixels unchanged.
    let near = q.round();
    let q = DVec2::select((q - near).abs().cmplt(DVec2::splat(1e-6)), near, q);
    let base = q.floor();
    let f = (q - base).as_vec2();
    let (x, y) = (base.x as i64, base.y as i64);
    match filter {
        Filter::Bilinear => {
            let [[p00, p10], [p01, p11]] = block::<2>(image, x, y, edge);
            std::array::from_fn(|c| {
                let top = p00[c] * (1.0 - f.x) + p10[c] * f.x;
                let bottom = p01[c] * (1.0 - f.x) + p11[c] * f.x;
                top * (1.0 - f.y) + bottom * f.y
            })
        }
        Filter::Bicubic => {
            let (wx, wy) = (catmull_rom(f.x), catmull_rom(f.y));
            let pixels = block::<4>(image, x.saturating_sub(1), y.saturating_sub(1), edge);
            cubic(pixels.map(|row| cubic(row, wx)), wy)
        }
    }
}

/// Weighs four pixels in a line, within their range. Limiting each line by itself keeps the
/// result continuous when the block moves on by a pixel; the range of all 16 pixels wouldn't.
#[inline]
fn cubic(p: [[f32; 4]; 4], w: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|c| {
        let v = [p[0][c], p[1][c], p[2][c], p[3][c]];
        let min = |a: f32, b: f32| if a < b { a } else { b };
        let max = |a: f32, b: f32| if a > b { a } else { b };
        let sum = v[0] * w[0] + v[1] * w[1] + v[2] * w[2] + v[3] * w[3];
        max(min(sum, max(max(v[0], v[1]), max(v[2], v[3]))), min(min(v[0], v[1]), min(v[2], v[3])))
    })
}

/// The `N` x `N` pixels from column `x`, row `y` on.
#[inline]
fn block<const N: usize>(image: &Image, x: i64, y: i64, edge: EdgeMode) -> [[[f32; 4]; N]; N] {
    let (w, h, n) = (image.width() as i64, image.height() as i64, N as i64);
    if x >= 0 && y >= 0 && x <= w - n && y <= h - n {
        let start = y as usize * image.width() + x as usize;
        return std::array::from_fn(|j| {
            let row = &image.pixels()[start + j * image.width()..][..N];
            std::array::from_fn(|i| row[i])
        });
    }
    std::array::from_fn(|j| {
        std::array::from_fn(|i| {
            let (x, y) = (x.saturating_add(i as i64), y.saturating_add(j as i64));
            let inside = x >= 0 && y >= 0 && x < w && y < h;
            if inside || edge == EdgeMode::Clamp { image.clamped(x, y) } else { [0.0; 4] }
        })
    })
}

fn catmull_rom(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bicubic_has_no_jumps() {
        let image =
            Image::from_fn(24, 24, |x, y| [((x * x * 7 + y * y * 13 + x * y * 5) % 17) as f32 / 16.0; 4]).unwrap();
        let at = |x, y| sample(&image, DVec2::new(x, y), Filter::Bicubic, EdgeMode::Clamp)[0];
        let step = 1e-4;
        for i in 0..200 {
            // Across the lines where the block of pixels changes, at many places along them.
            let along = 4.0 + f64::from(i) * 0.08;
            for line in 4..20 {
                let line = f64::from(line) + 0.5;
                assert!((at(along, line - step) - at(along, line + step)).abs() < 2e-3, "row {line}, {along}");
                assert!((at(line - step, along) - at(line + step, along)).abs() < 2e-3, "column {line}, {along}");
            }
        }
    }
}
