//! Images prepared for the screen.

use std::sync::{Arc, OnceLock};

use eframe::egui::{Color32, ColorImage};
use metamorphia_core::{DVec2, Image};
use metamorphia_io::linear_to_srgb;

/// Longest side of the copies that the preview works on, with and without a GPU.
pub const GPU_PROXY_SIDE: usize = 1920;
pub const CPU_PROXY_SIDE: usize = 960;

/// A source image with what the interface needs from it.
pub struct Picture {
    pub full: Arc<Image>,
    /// Small copy for the preview.
    pub proxy: Arc<Image>,
    pub screen: ColorImage,
}

impl Picture {
    pub fn new(image: Image, proxy_side: usize, max_texture_side: usize) -> Self {
        let full = Arc::new(image);
        let limit = |side| {
            if full.width().max(full.height()) <= side { full.clone() } else { Arc::new(shrink(&full, side)) }
        };
        let proxy = limit(proxy_side);
        let screen = to_screen(&limit(max_texture_side.min(8192)));
        Self { full, proxy, screen }
    }

    /// Proxy pixels per image pixel.
    pub fn proxy_scale(&self) -> DVec2 {
        DVec2::new(self.proxy.width() as f64, self.proxy.height() as f64)
            / DVec2::new(self.full.width() as f64, self.full.height() as f64)
    }
}

/// Resizes by averaging the area that each new pixel covers.
fn shrink(image: &Image, longest: usize) -> Image {
    let ratio = longest as f64 / image.width().max(image.height()) as f64;
    let size = |n: usize| ((n as f64 * ratio).round() as usize).clamp(1, n);
    let (w, h) = (size(image.width()), size(image.height()));
    let columns = coverage(image.width(), w);
    let rows = coverage(image.height(), h);
    let narrow = Image::from_rows(w, image.height(), |y, out| {
        let row = &image.pixels()[y * image.width()..];
        for (out, (start, weights)) in out.iter_mut().zip(&columns) {
            *out = average(weights, |i| row[start + i]);
        }
    });
    narrow
        .and_then(|narrow| {
            Image::from_rows(w, h, |y, out| {
                let (start, weights) = &rows[y];
                for (x, out) in out.iter_mut().enumerate() {
                    *out = average(weights, |i| narrow.pixels()[(start + i) * w + x]);
                }
            })
        })
        .expect("both sides are at least 1")
}

/// For each of `new` cells over `old` pixels: the first pixel it covers and the share of each.
fn coverage(old: usize, new: usize) -> Vec<(usize, Vec<f32>)> {
    let step = old as f64 / new as f64;
    (0..new)
        .map(|i| {
            let (from, to) = (i as f64 * step, ((i + 1) as f64 * step).min(old as f64));
            let start = from.floor() as usize;
            let end = (to.ceil() as usize).clamp(start + 1, old);
            let share = |k: usize| ((to.min((k + 1) as f64) - from.max(k as f64)).max(0.0) / (to - from)) as f32;
            (start, (start..end).map(share).collect())
        })
        .collect()
}

fn average(weights: &[f32], pixel: impl Fn(usize) -> [f32; 4]) -> [f32; 4] {
    let mut sum = [0.0; 4];
    for (i, w) in weights.iter().enumerate() {
        for (s, v) in sum.iter_mut().zip(pixel(i)) {
            *s += w * v;
        }
    }
    sum
}

pub fn to_screen(image: &Image) -> ColorImage {
    static SRGB: OnceLock<Vec<u8>> = OnceLock::new();
    let table =
        SRGB.get_or_init(|| (0..=65535).map(|i| (linear_to_srgb(i as f32 / 65535.0) * 255.0 + 0.5) as u8).collect());
    let encode = |v: f32| table[(v.clamp(0.0, 1.0) * 65535.0) as usize];
    let pixels = image
        .pixels()
        .iter()
        .map(|&[r, g, b, a]| {
            if a >= 1.0 {
                Color32::from_rgb(encode(r), encode(g), encode(b))
            } else if a <= 0.0 {
                Color32::TRANSPARENT
            } else {
                Color32::from_rgba_unmultiplied(encode(r / a), encode(g / a), encode(b / a), (a * 255.0 + 0.5) as u8)
            }
        })
        .collect();
    ColorImage::new([image.width(), image.height()], pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_keeps_the_average_and_the_layout() {
        let image =
            Image::from_fn(101, 37, |x, y| [x as f32 / 100.0, y as f32 / 36.0, ((x * y) % 7) as f32 / 6.0, 1.0])
                .unwrap();
        let small = shrink(&image, 40);
        assert_eq!((small.width(), small.height()), (40, 15));
        for c in 0..4 {
            let mean = |i: &Image| i.pixels().iter().map(|p| p[c]).sum::<f32>() / i.pixels().len() as f32;
            assert!((mean(&image) - mean(&small)).abs() < 1e-3);
        }
        assert!(small.pixels()[0][0] < 0.02 && small.pixels()[39][0] > 0.98);
    }
}
