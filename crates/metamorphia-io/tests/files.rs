use std::path::PathBuf;

use metamorphia_core::{DVec2, Image, MorphSpec, PointPair};
use metamorphia_io::*;

fn temp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("io");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn close(a: &Image, b: &Image, tolerance: f32) -> bool {
    (a.width(), a.height()) == (b.width(), b.height())
        && a.pixels().iter().flatten().zip(b.pixels().iter().flatten()).all(|(a, b)| (a - b).abs() <= tolerance)
}

#[test]
fn images_survive_a_round_trip() {
    let image = Image::from_fn(9, 5, |x, y| {
        let a = [1.0, 0.5, 0.0][y % 3];
        [x as f32 / 8.0 * a, 0.25 * a, y as f32 / 4.0 * a, a]
    })
    .unwrap();
    for (file, tolerance) in [("a.png", 1e-4), ("a.tif", 1e-4), ("a.exr", 0.0)] {
        let path = temp(file);
        save(&path, &image).unwrap();
        assert!(close(&load(&path).unwrap(), &image, tolerance), "{file}");
    }
}

#[test]
fn exr_keeps_values_above_one() {
    let image = Image::new(1, 1, vec![[12.5, 0.5, 0.0, 1.0]]).unwrap();
    let path = temp("hdr.exr");
    save(&path, &image).unwrap();
    assert_eq!(load(&path).unwrap(), image);
}

/// A little-endian EXIF block with only the orientation tag.
fn exif(orientation: u8) -> Vec<u8> {
    let mut v = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    v.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
    v
}

#[test]
fn all_eight_exif_orientations_load_upright() {
    // Upright picture: 2 wide, 3 high, every pixel different.
    let (w, h) = (2usize, 3usize);
    let upright = |x: usize, y: usize| (40 * (y * w + x) + 20) as u8;
    for orientation in 1..=8u8 {
        let swapped = orientation >= 5;
        let (sw, sh) = if swapped { (h, w) } else { (w, h) };
        // Where the upright pixel (x, y) is stored, from the EXIF definition of each value.
        let stored = |x: usize, y: usize| match orientation {
            1 => (x, y),
            2 => (w - 1 - x, y),
            3 => (w - 1 - x, h - 1 - y),
            4 => (x, h - 1 - y),
            5 => (y, x),
            6 => (y, w - 1 - x),
            7 => (h - 1 - y, w - 1 - x),
            _ => (h - 1 - y, x),
        };
        let mut raw = image::GrayImage::new(sw as u32, sh as u32);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = stored(x, y);
                raw.put_pixel(sx as u32, sy as u32, image::Luma([upright(x, y)]));
            }
        }
        let path = temp(&format!("orientation{orientation}.png"));
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = image::codecs::png::PngEncoder::new(file);
        image::ImageEncoder::set_exif_metadata(&mut encoder, exif(orientation)).unwrap();
        raw.write_with_encoder(encoder).unwrap();

        let loaded = load(&path).unwrap();
        assert_eq!((loaded.width(), loaded.height()), (w, h), "orientation {orientation}");
        for y in 0..h {
            for x in 0..w {
                let want = srgb_to_linear(f32::from(upright(x, y)) / 255.0);
                assert!((loaded.pixels()[y * w + x][0] - want).abs() < 1e-5, "orientation {orientation} at {x},{y}");
            }
        }
        // Saved again, it must not be turned twice.
        let again = temp(&format!("orientation{orientation}-saved.png"));
        save(&again, &loaded).unwrap();
        assert!(close(&load(&again).unwrap(), &loaded, 1e-4));
    }
}

#[test]
fn projects_survive_a_round_trip_and_newer_ones_are_refused() {
    let pair = PointPair { id: 4, a: DVec2::new(1.5, 2.0), b: DVec2::new(-3.0, 0.1), enabled: false };
    let mut project = Project::new(MorphSpec { pairs: vec![pair], lambda: 0.2, ..Default::default() });
    project.image_a = Some("face.png".into());
    let path = temp("p.mmph.json");
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);

    std::fs::write(&path, r#"{"schema_version": 99, "something": "else"}"#).unwrap();
    assert!(matches!(Project::load(&path), Err(Error::Version { found: 99, .. })));
}
