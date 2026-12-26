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
    let path = temp("p.mmph.json");
    project.image_a = Some(path.with_file_name("face.png"));
    project.image_b = Some(if cfg!(windows) { r"C:\elsewhere\b.png" } else { "/elsewhere/b.png" }.into());
    project.save(&path).unwrap();
    assert_eq!(Project::load(&path).unwrap(), project);
    // The folder can move: the image next to the project is stored by name.
    assert!(std::fs::read_to_string(&path).unwrap().contains(r#""image_a": "face.png""#));

    std::fs::write(&path, r#"{"schema_version": 99, "something": "else"}"#).unwrap();
    assert!(matches!(Project::load(&path), Err(Error::Version { found: 99, .. })));
}

#[test]
fn a_sequence_runs_from_a_to_b_and_can_stop() {
    let a = Image::from_fn(8, 6, |x, _| [x as f32 / 7.0, 0.0, 0.0, 1.0]).unwrap();
    let b = Image::from_fn(8, 6, |_, y| [0.0, y as f32 / 5.0, 0.0, 1.0]).unwrap();
    let folder = temp("sequence");
    let _ = std::fs::remove_dir_all(&folder);
    let sequence = Sequence { folder, frames: 4, format: Format::Exr };
    assert!(!sequence.exists());
    let mut positions = Vec::new();
    assert!(
        sequence
            .export(&a, &b, &MorphSpec::default(), |frame| {
                positions.push(frame.t);
                true
            })
            .unwrap()
    );
    assert_eq!((positions[0], positions[3], positions.len()), (0.0, 1.0, 4));
    assert!(sequence.exists());
    assert_eq!(load(&sequence.path(0)).unwrap(), a);
    assert_eq!(load(&sequence.path(3)).unwrap(), b);

    let mut written = 0;
    let finished = sequence.export(&a, &b, &MorphSpec::default(), |_| {
        written += 1;
        written < 2
    });
    assert!(!finished.unwrap());
    assert_eq!(written, 2);
}

#[test]
fn repeated_point_numbers_are_replaced() {
    let path = temp("numbers.mmph.json");
    let pair = |id: u32| format!(r#"{{"id": {id}, "a": [1, 2], "b": [3, 4]}}"#);
    let pairs = [5, 0, 5, 1, 5].map(pair).join(",");
    std::fs::write(&path, format!(r#"{{"schema_version": 1, "spec": {{"pairs": [{pairs}]}}}}"#)).unwrap();
    let ids: Vec<_> = Project::load(&path).unwrap().spec.pairs.iter().map(|p| p.id).collect();
    assert_eq!(ids, [5, 0, 2, 1, 3]);
}

#[test]
fn a_header_that_asks_for_too_much_memory_is_an_error() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend([200_000u32, 200_000].map(u32::to_be_bytes).concat());
    png.extend([16, 6, 0, 0, 0]); // 16-bit RGBA
    let crc = png[12..].iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |c, _| if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 })
    });
    png.extend((!crc).to_be_bytes());
    png.extend(b"\0\0\0\0IDAT\x35\xaf\x06\x1e");
    let path = temp("huge.png");
    std::fs::write(&path, png).unwrap();
    assert!(matches!(load(&path), Err(Error::TooLarge { width: 200_000, .. })), "{:?}", load(&path).err());
}

#[test]
fn frames_are_reported_in_order_and_errors_end_the_export() {
    let image = Image::from_fn(8, 6, |x, y| [x as f32 / 7.0, y as f32 / 5.0, 0.0, 1.0]).unwrap();
    let folder = temp("order");
    let _ = std::fs::remove_dir_all(&folder);
    let sequence = Sequence { folder, frames: 40, format: Format::Png16 };
    let mut seen = Vec::new();
    let mut record = |sequence: &Sequence| {
        seen.clear();
        let result = sequence.export(&image, &image, &MorphSpec::default(), |frame| {
            assert!(frame.path.is_file());
            seen.push(frame.index);
            true
        });
        (result, seen.clone())
    };
    let (result, indices) = record(&sequence);
    assert!(result.unwrap());
    assert!(indices.into_iter().eq(0..40));
    // A folder in the place of the fourth frame can't be replaced.
    std::fs::remove_file(sequence.path(3)).unwrap();
    std::fs::create_dir(sequence.path(3)).unwrap();
    let (result, indices) = record(&sequence);
    assert!(result.is_err());
    assert_eq!(indices, [0, 1, 2]);
}

#[test]
fn a_project_that_cannot_be_saved_leaves_nothing_behind() {
    let folder = temp("unsaved");
    let _ = std::fs::remove_dir_all(&folder);
    // A folder in the project's place can't be replaced by a file.
    let path = folder.join("morph.mmph.json");
    std::fs::create_dir_all(&path).unwrap();
    assert!(Project::new(MorphSpec::default()).save(&path).is_err());
    let names: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["morph.mmph.json"]);
}

#[test]
fn projects_can_move_between_systems() {
    let path = temp("moved.mmph.json");
    let image_a = Some(path.with_file_name("photos").join("faces").join("a.png"));
    let project = Project { image_a, ..Project::new(MorphSpec::default()) };
    project.save(&path).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains(r#""image_a": "photos/faces/a.png""#));
    assert_eq!(Project::load(&path).unwrap().image_a, project.image_a);
}
