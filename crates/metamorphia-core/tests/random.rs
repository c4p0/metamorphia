//! Properties that hold for every morph, tried on many random ones: tiny images, points outside
//! them, on top of each other or all on a line.

use metamorphia_core::{
    DVec2, EdgeMode, Filter, FitMode, Image, MorphParams, MorphSpec, PinMode, PointPair, Side, counterpart, render,
};

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 to 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        options[self.below(options.len())]
    }

    fn image(&mut self, (w, h): (usize, usize)) -> Image {
        let top = self.pick(&[1.0, 1.0, 60_000.0]);
        Image::from_fn(w, h, |_, _| std::array::from_fn(|_| (self.unit() * top) as f32)).unwrap()
    }

    fn spec(&mut self, a: (usize, usize), b: (usize, usize)) -> MorphSpec {
        let layout = self.below(5);
        let count = self.pick(&[0, 1, 2, 3, 8, 20]);
        let mut place = |(w, h): (usize, usize), i: usize| {
            let (x, y) = (self.unit(), self.unit());
            let size = DVec2::new(w as f64, h as f64);
            size * match layout {
                0 => DVec2::new(x, x),                            // on a line
                1 => DVec2::new((i % 3) as f64 / 2.0, 0.5),       // repeated
                2 => DVec2::splat(0.5) + DVec2::new(x, y) * 1e-6, // almost the same
                3 => DVec2::new(x, y) * 5.0 - 2.0,                // mostly outside
                _ => DVec2::new(x, y),
            }
        };
        let pairs = (0..count).map(|i| PointPair { id: i as u32, a: place(a, i), b: place(b, i), enabled: i % 7 != 6 });
        let pairs = pairs.collect();
        MorphSpec {
            pairs,
            lambda: self.pick(&[0.0, 0.0, 1e-6, 0.01, 1.0, 1e6]),
            pin: self.pick(&[PinMode::None, PinMode::Corners, PinMode::Edges]),
            fit: self.pick(&[FitMode::Fill, FitMode::Fit]),
            edge: self.pick(&[EdgeMode::Clamp, EdgeMode::Transparent]),
        }
    }

    fn size(&mut self) -> (usize, usize) {
        (self.pick(&[1, 2, 3, 5, 16, 33]), self.pick(&[1, 2, 4, 7, 19, 32]))
    }
}

fn range(images: &[&Image], c: usize) -> (f32, f32) {
    let values = || images.iter().flat_map(|i| i.pixels()).map(|p| p[c]);
    (values().fold(f32::INFINITY, f32::min), values().fold(f32::NEG_INFINITY, f32::max))
}

#[test]
fn every_morph_renders_and_stays_within_its_sources() {
    let mut r = Random(1);
    for case in 0..4000 {
        let (size_a, size_b) = (r.size(), r.size());
        let (a, b) = (r.image(size_a), r.image(size_b));
        let spec = r.spec(size_a, size_b);
        let params = MorphParams {
            t_blend: r.pick(&[0.0, 0.3, 1.0]),
            filter: r.pick(&[Filter::Bilinear, Filter::Bicubic]),
            lattice_step: r.pick(&[1, 4, 8]),
            ..MorphParams::linked(r.pick(&[0.0, 0.25, 0.5, 1.0]))
        };
        let context = || format!("case {case}: {size_a:?} {size_b:?} {params:?} {spec:?}");
        let out = render(&a, &b, &spec, params).unwrap_or_else(|e| panic!("{e}, {}", context()));
        for c in 0..4 {
            let (mut low, high) = range(&[&a, &b], c);
            if spec.edge == EdgeMode::Transparent {
                low = low.min(0.0);
            }
            let (from, to) = range(&[&out], c);
            let slack = 1e-5 * high.max(1.0);
            assert!(from >= low - slack && to <= high + slack, "{from}..{to} not in {low}..{high}, {}", context());
        }
        // The ends of the morph are the sources themselves, whatever the points.
        let end = |t| render(&a, &b, &spec, MorphParams { t_warp: t, t_blend: t, ..params }).unwrap();
        assert_eq!(end(0.0), a, "{}", context());
        if size_a == size_b {
            assert_eq!(end(1.0), b, "{}", context());
        }
        let p = counterpart(&spec, size_a, size_b, Side::A, DVec2::new(0.5, 0.5)).unwrap();
        assert!(p.is_finite(), "{}", context());
    }
}

#[test]
fn a_morph_backwards_is_the_morph_of_the_swapped_images() {
    let mut r = Random(2);
    for case in 0..500 {
        let size = r.size();
        let (a, b) = (r.image(size), r.image(size));
        let mut spec = r.spec(size, size);
        // Nearly coincident points amplify round-off, which differs between the two directions.
        spec.lambda = spec.lambda.max(1e-3);
        let mut swapped = spec.clone();
        for p in &mut swapped.pairs {
            std::mem::swap(&mut p.a, &mut p.b);
        }
        let there = render(&a, &b, &spec, MorphParams::linked(0.25)).unwrap();
        let back = render(&b, &a, &swapped, MorphParams::linked(0.75)).unwrap();
        let top = range(&[&a, &b], 0).1;
        for (x, y) in there.pixels().iter().flatten().zip(back.pixels().iter().flatten()) {
            assert!((x - y).abs() <= 1e-2 * top, "case {case}: {x} {y}, {size:?} {spec:?}");
        }
    }
}

#[test]
fn much_smoothing_of_points_almost_on_a_line_can_be_solved() {
    let pair = |id, a: [f64; 2], b: [f64; 2]| PointPair { id, a: a.into(), b: b.into(), enabled: true };
    let pairs = vec![
        pair(0, [1.552258208818576, -2.8204148436913545], [0.6018588287820066, -7.163425169682567]),
        pair(1, [-0.8109457792774604, -4.681547096490763], [0.9856709029130446, -9.99753989230069]),
        pair(2, [0.16702837034197504, -3.911244508773663], [3.209757057082472, 9.889433816031417]),
    ];
    let image = Image::from_fn(4, 4, |_, _| [1.0; 4]).unwrap();
    for lambda in [0.0, 1.0, 1e3, 1e6, 1e12] {
        let spec = MorphSpec { pairs: pairs.clone(), lambda, pin: PinMode::None, ..Default::default() };
        assert_eq!(render(&image, &image, &spec, MorphParams::linked(0.0)), Ok(image.clone()), "{lambda}");
    }
}
