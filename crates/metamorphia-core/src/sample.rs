use glam::DVec2;

use crate::{Image, points::EdgeMode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Fast, for previews.
    #[default]
    Bilinear,
    /// Catmull-Rom, limited to the range of the pixels it reads so edges don't ring.
    Bicubic,
}

/// Reads `image` at a continuous position; pixel centres are at `+0.5`.
pub fn sample(image: &Image, p: DVec2, filter: Filter, edge: EdgeMode) -> [f32; 4] {
    let q = p - 0.5;
    // Snap round-off so that an identity warp returns the pixels unchanged.
    let q = DVec2::select((q - q.round()).abs().cmplt(DVec2::splat(1e-6)), q.round(), q);
    let base = q.floor();
    let f = (q - base).as_vec2();
    let (x, y) = (base.x as i64, base.y as i64);
    let fetch = |dx: i64, dy: i64| {
        let (x, y) = (x.saturating_add(dx), y.saturating_add(dy));
        let inside = x >= 0 && y >= 0 && x < image.width() as i64 && y < image.height() as i64;
        if inside || edge == EdgeMode::Clamp { image.clamped(x, y) } else { [0.0; 4] }
    };
    match filter {
        Filter::Bilinear => {
            let (p00, p10, p01, p11) = (fetch(0, 0), fetch(1, 0), fetch(0, 1), fetch(1, 1));
            std::array::from_fn(|c| {
                let top = p00[c] * (1.0 - f.x) + p10[c] * f.x;
                let bottom = p01[c] * (1.0 - f.x) + p11[c] * f.x;
                top * (1.0 - f.y) + bottom * f.y
            })
        }
        Filter::Bicubic => {
            let (wx, wy) = (catmull_rom(f.x), catmull_rom(f.y));
            let mut sum = [0.0f32; 4];
            let mut lo = [f32::INFINITY; 4];
            let mut hi = [f32::NEG_INFINITY; 4];
            for (j, wy) in wy.into_iter().enumerate() {
                for (i, wx) in wx.into_iter().enumerate() {
                    let px = fetch(i as i64 - 1, j as i64 - 1);
                    for c in 0..4 {
                        sum[c] += px[c] * wx * wy;
                        lo[c] = lo[c].min(px[c]);
                        hi[c] = hi[c].max(px[c]);
                    }
                }
            }
            std::array::from_fn(|c| sum[c].clamp(lo[c], hi[c]))
        }
    }
}

fn catmull_rom(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}
