use std::path::Path;

use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits};
use metamorphia_core::Image;
use rayon::prelude::*;

use crate::{Error, linear_to_srgb, srgb_to_linear};

/// About 23 000 x 23 000, which takes 8 GiB as RGBA floats.
const MAX_PIXELS: u64 = 1 << 29;

/// Pixels that a thread converts at a time.
const CHUNK: usize = 1 << 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png16,
    Tiff16,
    /// 32-bit float.
    Exr,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png16 => "png",
            Self::Tiff16 => "tif",
            Self::Exr => "exr",
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        Self::from_extension(path.extension()?.to_str()?)
    }

    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png16),
            "tif" | "tiff" => Some(Self::Tiff16),
            "exr" => Some(Self::Exr),
            _ => None,
        }
    }
}

/// Reads an image upright: the EXIF orientation is applied to the pixels.
pub fn load(path: &Path) -> Result<Image, Error> {
    let name = || path.display().to_string();
    let io = |source| Error::File { path: name(), source };
    let bad = |source| Error::Image { path: name(), source };

    let reader = ImageReader::open(path).map_err(io)?.with_guessed_format().map_err(io)?;
    let linear = reader.format() == Some(ImageFormat::OpenExr);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    // A damaged header can ask for more memory than there is, which would end the program.
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(Error::TooLarge { path: name(), width: w, height: h });
    }
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(MAX_PIXELS * 16);
    decoder.set_limits(limits).map_err(bad)?;
    let orientation = decoder.orientation().map_err(bad)?;
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(bad)?;
    decoded.apply_orientation(orientation);

    let decoded = decoded.into_rgba32f();
    let (w, h) = (decoded.width() as usize, decoded.height() as usize);
    let (pixels, _) = decoded.as_chunks::<4>();
    Image::from_rows(w, h, |y, out| {
        for (out, &[r, g, b, a]) in out.iter_mut().zip(&pixels[y * w..]) {
            *out = if linear {
                [r, g, b, a]
            } else {
                [srgb_to_linear(r) * a, srgb_to_linear(g) * a, srgb_to_linear(b) * a, a]
            };
        }
    })
    .ok_or_else(|| Error::Empty { path: name() })
}

/// Writes an image in the format its extension names, without an orientation tag.
pub fn save(path: &Path, image: &Image) -> Result<(), Error> {
    let name = || path.display().to_string();
    let format = Format::from_path(path).ok_or_else(|| Error::Format(name()))?;
    let (w, h) = (image.width() as u32, image.height() as u32);
    let result = match format {
        Format::Exr => {
            let buffer = ImageBuffer::from_raw(w, h, image.pixels().as_flattened().to_vec());
            buffer.map(DynamicImage::ImageRgba32F).map(|i| i.save_with_format(path, ImageFormat::OpenExr))
        }
        Format::Png16 | Format::Tiff16 => {
            let mut samples = vec![0; image.pixels().len() * 4];
            samples.par_chunks_mut(CHUNK * 4).zip(image.pixels().par_chunks(CHUNK)).for_each(|(out, pixels)| {
                for (out, &[r, g, b, a]) in out.as_chunks_mut().0.iter_mut().zip(pixels) {
                    let a = a.clamp(0.0, 1.0);
                    let encode = |v: f32| if a > 0.0 { quantize(linear_to_srgb((v / a).clamp(0.0, 1.0))) } else { 0 };
                    *out = [encode(r), encode(g), encode(b), quantize(a)];
                }
            });
            let buffer = ImageBuffer::from_raw(w, h, samples);
            let format = if format == Format::Png16 { ImageFormat::Png } else { ImageFormat::Tiff };
            buffer.map(DynamicImage::ImageRgba16).map(|i| i.save_with_format(path, format))
        }
    };
    result.ok_or_else(|| Error::Empty { path: name() })?.map_err(|source| Error::Image { path: name(), source })
}

fn quantize(v: f32) -> u16 {
    (v * f32::from(u16::MAX) + 0.5) as u16
}
