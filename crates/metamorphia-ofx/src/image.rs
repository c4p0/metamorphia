//! Bounds-checked access to host image memory.

use std::marker::PhantomData;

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
        Ok(Self { data, bounds, row_bytes, image: PhantomData })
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

    pub fn pixel(&self, x: i32, y: i32) -> Option<Pixel> {
        let (p, _) = self.span(x, x.checked_add(1)?, y)?;
        // SAFETY: `span` checked the position, `new` the alignment, and the image is on loan for `'a`.
        Some(unsafe { p.read() })
    }

    pub fn row_mut(&mut self, x1: i32, x2: i32, y: i32) -> Option<&mut [Pixel]> {
        let (p, len) = self.span(x1, x2, y)?;
        // SAFETY: as in `pixel`; `&mut self` makes this the only slice, and the host gives each
        // render call its own part of the output.
        Some(unsafe { std::slice::from_raw_parts_mut(p, len) })
    }
}
