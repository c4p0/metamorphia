use rayon::prelude::*;

/// Linear-light, premultiplied RGBA image, rows from top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

/// Largest finite half float; infinities are clamped to it so they can't turn into NaN in a blend.
const MAX_VALUE: f32 = 65504.0;

impl Image {
    /// `None` when a side is 0 or `pixels` has the wrong length. NaN becomes 0 and infinities are
    /// clamped, so one bad source pixel can't spread through the filters.
    pub fn new(width: usize, height: usize, mut pixels: Vec<[f32; 4]>) -> Option<Self> {
        if width == 0 || height == 0 || width.checked_mul(height)? != pixels.len() {
            return None;
        }
        make_finite(&mut pixels);
        Some(Self { width, height, pixels })
    }

    /// Builds an image from a function of the pixel's column and row.
    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> [f32; 4]) -> Option<Self> {
        let mut pixels = Vec::with_capacity(width.checked_mul(height)?);
        for y in 0..height {
            for x in 0..width {
                pixels.push(f(x, y));
            }
        }
        Self::new(width, height, pixels)
    }

    /// Builds an image row by row on all threads. `fill` gets the row number and its pixels, which
    /// start transparent. Bad values are handled as in [`Image::new`].
    pub fn from_rows(width: usize, height: usize, fill: impl Fn(usize, &mut [[f32; 4]]) + Sync) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        width.checked_mul(height)?;
        Some(Self::from_finite_rows(width, height, |y, row| {
            fill(y, row);
            make_finite(row);
        }))
    }

    /// Like [`Image::from_rows`] for a size and values known to be good.
    pub(crate) fn from_finite_rows(width: usize, height: usize, fill: impl Fn(usize, &mut [[f32; 4]]) + Sync) -> Self {
        let mut pixels = vec![[0.0; 4]; width * height];
        pixels.par_chunks_exact_mut(width).enumerate().for_each(|(y, row)| fill(y, row));
        Self { width, height, pixels }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// The pixel at a column and row, or the nearest edge pixel when outside.
    pub fn clamped(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.width as i64 - 1) as usize;
        let y = y.clamp(0, self.height as i64 - 1) as usize;
        self.pixels[y * self.width + x]
    }
}

fn make_finite(pixels: &mut [[f32; 4]]) {
    for v in pixels.iter_mut().flatten() {
        if v.is_nan() {
            *v = 0.0;
        } else if v.is_infinite() {
            *v = MAX_VALUE.copysign(*v);
        }
    }
}
