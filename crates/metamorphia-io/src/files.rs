use std::path::Path;

use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba};
use metamorphia_core::Image;

use crate::{Error, linear_to_srgb, srgb_to_linear};

/// About 23 000 x 23 000, which takes 8 GiB as RGBA floats.
const MAX_PIXELS: u64 = 1 << 29;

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

    let pixels = decoded.into_rgba32f();
    let (w, h) = (pixels.width() as usize, pixels.height() as usize);
    let pixels = pixels
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            if linear { [r, g, b, a] } else { [srgb_to_linear(r) * a, srgb_to_linear(g) * a, srgb_to_linear(b) * a, a] }
        })
        .collect();
    Image::new(w, h, pixels).ok_or_else(|| Error::Empty { path: name() })
}

/// Writes an image in the format its extension names, without an orientation tag.
pub fn save(path: &Path, image: &Image) -> Result<(), Error> {
    let name = || path.display().to_string();
    let format = Format::from_path(path).ok_or_else(|| Error::Format(name()))?;
    let (w, h) = (image.width() as u32, image.height() as u32);
    let px = |x: u32, y: u32| image.pixels()[y as usize * image.width() + x as usize];
    let result = match format {
        Format::Exr => {
            let buffer = ImageBuffer::from_fn(w, h, |x, y| Rgba(px(x, y)));
            DynamicImage::ImageRgba32F(buffer).save_with_format(path, ImageFormat::OpenExr)
        }
        Format::Png16 | Format::Tiff16 => {
            let buffer = ImageBuffer::from_fn(w, h, |x, y| {
                let [r, g, b, a] = px(x, y);
                let a = a.clamp(0.0, 1.0);
                let encode = |v: f32| if a > 0.0 { quantize(linear_to_srgb((v / a).clamp(0.0, 1.0))) } else { 0 };
                Rgba([encode(r), encode(g), encode(b), quantize(a)])
            });
            let format = if format == Format::Png16 { ImageFormat::Png } else { ImageFormat::Tiff };
            DynamicImage::ImageRgba16(buffer).save_with_format(path, format)
        }
    };
    result.map_err(|source| Error::Image { path: name(), source })
}

fn quantize(v: f32) -> u16 {
    (v * f32::from(u16::MAX) + 0.5) as u16
}
