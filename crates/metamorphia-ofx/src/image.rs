//! Bounds-checked access to host image memory.

use std::marker::PhantomData;

use metamorphia_core::Image;
use rayon::prelude::*;

use crate::{
    suites::{ClipImage, Result, Status},
    sys::*,
};

pub type Pixel = [f32; 4];

/// An RGBA float image. OFX stores rows from the bottom up; `row_bytes` may be negative.
pub struct FloatImage<'a> {
    data: *mut u8,
    bounds: OfxRectI,
    row_bytes: isize,
    unpremultiplied: bool,
    /// The whole image in pixels. The bounds may cover more or less.
    pub region: OfxRectI,
    pub scale: [f64; 2],
    pub pixel_aspect: f64,
    image: PhantomData<&'a ClipImage>,
}

impl<'a> FloatImage<'a> {
    pub fn new(image: &'a ClipImage) -> Result<Self> {
        let p = image.properties();
        if !p.string_is(kOfxImageEffectPropPixelDepth, kOfxBitDepthFloat)?
            || !p.string_is(kOfxImageEffectPropComponents, kOfxImageComponentRGBA)?
        {
            return Err(Status::UNSUPPORTED);
        }
        let data = p.pointer(kOfxImagePropData)?.cast::<u8>();
        let bounds = p.rect(kOfxImagePropBounds)?;
        let row_bytes = p.int(kOfxImagePropRowBytes)? as isize;
        let width = i64::from(bounds.x2) - i64::from(bounds.x1);
        let aligned = data.cast::<Pixel>().is_aligned() && row_bytes % align_of::<Pixel>() as isize == 0;
        let fits = (row_bytes.unsigned_abs() as u64) >= width.max(0) as u64 * size_of::<Pixel>() as u64;
        if data.is_null() || !aligned || !fits {
            return Err(Status::FAILED);
        }
        let positive = |v: f64| if v.is_finite() && v > 0.0 { v } else { 1.0 };
        Ok(Self {
            data,
            bounds,
            row_bytes,
            unpremultiplied: p.string_is(kOfxImageEffectPropPreMultiplication, kOfxImageUnPreMultiplied)?,
            region: p.rect(kOfxImagePropRegionOfDefinition).map_or(bounds, |region| finite(region, bounds)),
            scale: p.double2(kOfxImageEffectPropRenderScale)?.map(positive),
            pixel_aspect: positive(p.double(kOfxImagePropPixelAspectRatio)?),
            image: PhantomData,
        })
    }

    /// Pixels `x1..x2` of row `y`, or `None` when any of them is outside the image.
    fn span(&self, x1: i32, x2: i32, y: i32) -> Option<(*mut Pixel, usize)> {
        let b = &self.bounds;
        if x1 < b.x1 || x2 > b.x2 || x1 > x2 || y < b.y1 || y >= b.y2 {
            return None;
        }
        let offset = (y - b.y1) as isize * self.row_bytes + (x1 - b.x1) as isize * size_of::<Pixel>() as isize;
        // SAFETY: the span is inside the bounds, which describe the host's allocation.
        Some((unsafe { self.data.offset(offset) }.cast(), (x2 - x1) as usize))
    }

    /// Copies the whole image, from top to bottom and premultiplied. What the host left out is
    /// transparent.
    pub fn to_image(&self) -> Result<Image> {
        let OfxRectI { x1, y1, x2, y2 } = self.region;
        let (from, to) = (x1.max(self.bounds.x1), x2.min(self.bounds.x2));
        let rows: Vec<Option<&[Pixel]>> = (y1..y2)
            .rev()
            .map(|y| {
                let (p, len) = self.span(from, to, y)?;
                // SAFETY: `span` checked the position, `new` the alignment, and the image is on
                // loan for `'a`. Hosts don't write to a source image while it's on loan.
                Some(unsafe { std::slice::from_raw_parts(p, len) })
            })
            .collect();
        let unpremultiplied = self.unpremultiplied;
        let size = |from: i32, to: i32| usize::try_from(i64::from(to) - i64::from(from)).unwrap_or(0);
        Image::from_rows(size(x1, x2), size(y1, y2), |y, out| {
            let Some(source) = rows[y] else { return };
            let start = size(x1, from);
            let out = &mut out[start..start + source.len()];
            out.copy_from_slice(source);
            if unpremultiplied {
                for [r, g, b, a] in out {
                    (*r, *g, *b) = (*r * *a, *g * *a, *b * *a);
                }
            }
        })
        .ok_or(Status::FAILED)
    }

    /// Fills `window` with a picture whose `render` function writes one row, counted from the top.
    /// The picture covers `region`; outside it the window becomes transparent.
    pub fn write(
        &mut self,
        window: OfxRectI,
        region: OfxRectI,
        render: impl Fn(usize, &mut [Pixel]) + Sync,
    ) -> Result<()> {
        let rows: Vec<(i32, &mut [Pixel])> = (window.y1..window.y2)
            .map(|y| {
                let (p, len) = self.span(window.x1, window.x2, y)?;
                // SAFETY: as in `to_image`; the rows don't overlap, `&mut self` makes these the only
                // slices, and the host gives each render call its own part of the output.
                Some((y, unsafe { std::slice::from_raw_parts_mut(p, len) }))
            })
            .collect::<Option<_>>()
            .ok_or(Status::FAILED)?;
        let width = usize::try_from(i64::from(region.x2) - i64::from(region.x1)).map_err(|_| Status::FAILED)?;
        rows.into_par_iter().for_each(|(y, out)| {
            if y < region.y1 || y >= region.y2 {
                out.fill([0.0; 4]);
                return;
            }
            let row = (region.y2 - 1 - y) as usize;
            if (window.x1, window.x2) == (region.x1, region.x2) {
                render(row, out);
                return;
            }
            let mut whole = vec![[0.0; 4]; width];
            render(row, &mut whole);
            for (pixel, x) in out.iter_mut().zip(window.x1..) {
                let column = usize::try_from(i64::from(x) - i64::from(region.x1)).ok();
                *pixel = column.and_then(|x| whole.get(x)).copied().unwrap_or_default();
            }
        });
        Ok(())
    }
}

/// Some clips cover everything, such as a plain colour. Of those, what the host delivered counts.
fn finite(region: OfxRectI, bounds: OfxRectI) -> OfxRectI {
    // The flags are the ends of the integers; hosts may have scaled them.
    let pick = |v: i32, bound: i32| if v.unsigned_abs() >= 1 << 30 { bound } else { v };
    OfxRectI {
        x1: pick(region.x1, bounds.x1),
        y1: pick(region.y1, bounds.y1),
        x2: pick(region.x2, bounds.x2),
        y2: pick(region.y2, bounds.y2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host image of 4 x 3 pixels at (-1, 2), with rows from the bottom up.
    fn host(data: &mut [Pixel], flipped: bool) -> FloatImage<'_> {
        let stride = 5 * size_of::<Pixel>() as isize;
        let start = data.as_mut_ptr().cast::<u8>();
        let bounds = OfxRectI { x1: -1, y1: 2, x2: 3, y2: 5 };
        FloatImage {
            // With a negative stride the first row is the last one in memory.
            data: if flipped { start.wrapping_offset(2 * stride) } else { start },
            bounds,
            row_bytes: if flipped { -stride } else { stride },
            unpremultiplied: false,
            region: bounds,
            scale: [1.0; 2],
            pixel_aspect: 1.0,
            image: PhantomData,
        }
    }

    fn numbered() -> Vec<Pixel> {
        (0..15).map(|i| [i as f32, 0.0, 0.0, 1.0]).collect()
    }

    fn reds(pixels: &[Pixel]) -> Vec<f32> {
        pixels.iter().map(|p| p[0]).collect()
    }

    #[test]
    fn reads_from_top_to_bottom() {
        let image = host(&mut numbered(), false).to_image().unwrap();
        assert_eq!((image.width(), image.height()), (4, 3));
        assert_eq!(reds(image.pixels()), [10., 11., 12., 13., 5., 6., 7., 8., 0., 1., 2., 3.]);
        let image = host(&mut numbered(), true).to_image().unwrap();
        assert_eq!(reds(image.pixels()), [0., 1., 2., 3., 5., 6., 7., 8., 10., 11., 12., 13.]);
    }

    #[test]
    fn missing_pixels_are_transparent() {
        let mut data = numbered();
        let mut image = host(&mut data, false);
        image.region = OfxRectI { x1: 1, y1: 4, x2: 5, y2: 6 };
        let copy = image.to_image().unwrap();
        assert_eq!(copy.pixels()[..4], [[0.0; 4]; 4]);
        assert_eq!(reds(&copy.pixels()[4..]), [12., 13., 0., 0.]);
        assert_eq!(copy.pixels()[7], [0.0; 4]);
    }

    #[test]
    fn unpremultiplied_images_are_multiplied() {
        let mut data = vec![[1.0, 0.5, 0.2, 0.5]; 15];
        let mut image = host(&mut data, false);
        image.unpremultiplied = true;
        assert_eq!(image.to_image().unwrap().pixels()[0], [0.5, 0.25, 0.1, 0.5]);
    }

    #[test]
    fn writes_only_the_window() {
        for flipped in [false, true] {
            let source = host(&mut numbered(), flipped).to_image().unwrap();
            let mut data = vec![[9.0; 4]; 15];
            let window = OfxRectI { x1: 0, y1: 3, x2: 3, y2: 5 };
            // The picture sits one pixel further right and up.
            let region = OfxRectI { x1: 0, y1: 3, x2: 4, y2: 6 };
            let render = |y: usize, row: &mut [Pixel]| row.copy_from_slice(&source.pixels()[y * 4..][..4]);
            host(&mut data, flipped).write(window, region, render).unwrap();
            let mut expected = vec![[9.0; 4]; 15];
            let row = |y: usize| if flipped { 2 - y } else { y };
            for (y, x) in [(1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (2, 3)] {
                expected[row(y) * 5 + x] = numbered()[row(y - 1) * 5 + x - 1];
            }
            assert_eq!(data, expected, "flipped: {flipped}");
            // Past the picture's edges, on the left and below, the window is transparent.
            let window = OfxRectI { x1: -1, y1: 2, x2: 3, y2: 5 };
            host(&mut data, flipped).write(window, region, render).unwrap();
            for (y, x) in [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (2, 0)] {
                expected[row(y) * 5 + x] = [0.0; 4];
            }
            assert_eq!(data, expected, "flipped: {flipped}");
            // A window as wide as the picture is rendered in place.
            let window = OfxRectI { x1: -1, y1: 3, x2: 3, y2: 5 };
            host(&mut data, flipped).write(window, OfxRectI { x1: -1, y1: 2, x2: 3, y2: 5 }, render).unwrap();
            for (y, x) in [(1, 0), (1, 3), (2, 0), (2, 3)] {
                assert_eq!(data[row(y) * 5 + x], numbered()[row(y) * 5 + x], "flipped: {flipped}");
            }
            let outside = OfxRectI { x1: 0, y1: 3, x2: 4, y2: 5 };
            assert_eq!(host(&mut data, flipped).write(outside, region, render), Err(Status::FAILED));
        }
    }
}
