use metamorphia_core::*;

const W: usize = 96;
const H: usize = 64;

fn v(x: f64, y: f64) -> DVec2 {
    DVec2::new(x, y)
}

fn spec(pairs: &[(DVec2, DVec2)]) -> MorphSpec {
    let pairs = pairs.iter().enumerate().map(|(i, &(a, b))| PointPair { id: i as u32, a, b, enabled: true }).collect();
    MorphSpec { pairs, ..Default::default() }
}

/// A small deterministic generator, so failures reproduce.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn noise(seed: u64, w: usize, h: usize) -> Image {
    let mut r = Rng(seed);
    Image::from_fn(w, h, |_, _| {
        let a = r.next() as f32;
        [a * r.next() as f32, a * r.next() as f32, a * r.next() as f32, a]
    })
    .unwrap()
}

/// Smooth content, for tests where the exact sub-pixel position matters little.
fn smooth(phase: f32) -> Image {
    Image::from_fn(W, H, |x, y| {
        let s = |k: f32| 0.5 + 0.4 * (x as f32 * 0.07 * k + y as f32 * 0.09 + phase).sin();
        [s(1.0), s(1.4), s(0.6), 1.0]
    })
    .unwrap()
}

fn random_spec(seed: u64) -> MorphSpec {
    let mut r = Rng(seed);
    let pairs: Vec<_> = (0..12)
        .map(|_| {
            let a = v(r.next() * W as f64, r.next() * H as f64);
            (a, a + v(r.next() - 0.5, r.next() - 0.5) * 8.0)
        })
        .collect();
    spec(&pairs)
}

fn max_diff(a: &Image, b: &Image) -> f32 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.pixels().iter().flatten().zip(b.pixels().iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn the_ends_are_the_source_images() {
    let (a, b) = (noise(1, W, H), noise(2, W, H));
    for seed in 1..20 {
        for filter in [Filter::Bilinear, Filter::Bicubic] {
            let s = MorphSpec { lambda: if seed % 2 == 0 { 0.1 } else { 0.0 }, ..random_spec(seed) };
            let at = |t| render(&a, &b, &s, MorphParams { filter, ..MorphParams::linked(t) }).unwrap();
            assert!(max_diff(&at(0.0), &a) < 1e-6, "seed {seed} {filter:?}");
            assert!(max_diff(&at(1.0), &b) < 1e-6, "seed {seed} {filter:?}");
        }
    }
}

#[test]
fn matching_points_make_a_plain_dissolve() {
    let (a, b) = (noise(3, W, H), noise(4, W, H));
    let s = spec(&[(v(10.0, 20.0), v(10.0, 20.0)), (v(70.0, 40.0), v(70.0, 40.0)), (v(30.0, 55.0), v(30.0, 55.0))]);
    let out = render(&a, &b, &s, MorphParams::linked(0.25)).unwrap();
    let mix = Image::from_fn(W, H, |x, y| {
        let i = y * W + x;
        std::array::from_fn(|c| a.pixels()[i][c] * 0.75 + b.pixels()[i][c] * 0.25)
    })
    .unwrap();
    assert!(max_diff(&out, &mix) < 1e-6);
}

#[test]
fn swapping_the_images_reverses_the_morph() {
    let (a, b) = (smooth(0.0), smooth(1.3));
    for seed in 1..10 {
        let s = random_spec(seed);
        let mut swapped = s.clone();
        for p in &mut swapped.pairs {
            std::mem::swap(&mut p.a, &mut p.b);
        }
        let forward = render(&a, &b, &s, MorphParams::linked(0.25)).unwrap();
        let backward = render(&b, &a, &swapped, MorphParams::linked(0.75)).unwrap();
        assert!(max_diff(&forward, &backward) < 1e-5, "seed {seed}");
    }
}

#[test]
fn the_spline_passes_through_its_points_and_smoothing_relaxes_it() {
    for seed in 1..20 {
        let s = random_spec(seed);
        let (from, to): (Vec<_>, Vec<_>) = s.pairs.iter().map(|p| (p.a, p.b)).unzip();
        let miss = |lambda| {
            let [f] = ThinPlateSpline::fit(&from, [&to], lambda).unwrap();
            from.iter().zip(&to).map(|(p, q)| f.map(*p).distance(*q)).fold(0.0, f64::max)
        };
        assert!(miss(0.0) < 1e-6, "seed {seed}");
        assert!(miss(1.0) > 0.01, "seed {seed}");
    }
}

#[test]
fn a_translation_is_reproduced_everywhere() {
    let shift = v(7.0, -3.0);
    // None of these sets but the last spans the plane.
    let sets: [&[DVec2]; 5] = [
        &[v(5.0, 5.0)],
        &[v(5.0, 5.0), v(50.0, 20.0)],
        &[v(0.0, 0.0), v(10.0, 10.0), v(35.0, 35.0), v(60.0, 60.0)],
        &[v(5.0, 5.0), v(5.0, 5.0), v(40.0, 9.0)],
        &[v(5.0, 5.0), v(80.0, 10.0), v(30.0, 60.0), v(300.0, -200.0)],
    ];
    for from in sets {
        let to: Vec<_> = from.iter().map(|p| *p + shift).collect();
        let [f] = ThinPlateSpline::fit(from, [&to], 0.0).unwrap();
        for p in [v(0.0, 0.0), v(96.0, 64.0), v(13.0, 50.0)] {
            assert!(f.map(p).distance(p + shift) < 1e-6, "{from:?} at {p}");
        }
    }
}

#[test]
fn collinear_points_are_still_interpolated() {
    let from = [v(0.0, 0.0), v(10.0, 10.0), v(35.0, 35.0), v(60.0, 60.0)];
    let to = [v(1.0, 0.0), v(14.0, 9.0), v(30.0, 40.0), v(61.0, 58.0)];
    let [f] = ThinPlateSpline::fit(&from, [&to], 0.0).unwrap();
    for (p, q) in from.iter().zip(&to) {
        assert!(f.map(*p).distance(*q) < 1e-6);
    }
}

#[test]
fn unusual_input_never_panics() {
    let far = 1e5;
    let cases = [
        vec![],
        vec![(v(3.0, 3.0), v(9.0, 9.0))],
        // Two features that start at one place and part.
        vec![(v(3.0, 3.0), v(9.0, 9.0)), (v(3.0, 3.0), v(1.0, 2.0))],
        // Two features that swap places meet halfway.
        vec![(v(20.0, 30.0), v(60.0, 30.0)), (v(60.0, 30.0), v(20.0, 30.0))],
        vec![(v(-far, far), v(far, far)), (v(far, -far), v(0.0, 0.0))],
        // On a pinned corner.
        vec![(v(0.0, 0.0), v(5.0, 5.0))],
    ];
    for (w, h) in [(1, 1), (1, 40), (W, H)] {
        let (a, b) = (noise(5, w, h), noise(6, 7, 3));
        for pairs in &cases {
            for pin in [PinMode::None, PinMode::Corners, PinMode::Edges] {
                for (fit, edge) in [(FitMode::Fill, EdgeMode::Clamp), (FitMode::Fit, EdgeMode::Transparent)] {
                    let s = MorphSpec { pin, fit, edge, ..spec(pairs) };
                    let out = render(&a, &b, &s, MorphParams { filter: Filter::Bicubic, ..MorphParams::linked(0.5) });
                    let out = out.unwrap_or_else(|e| panic!("{pairs:?} {w}x{h}: {e}"));
                    assert!(out.pixels().iter().flatten().all(|v| v.is_finite()));
                }
            }
        }
    }
}

#[test]
fn invalid_input_is_an_error() {
    let a = noise(1, 4, 4);
    let go = |s: &MorphSpec, t| render(&a, &a, s, MorphParams::linked(t));
    for t in [-0.1, 1.1, f32::NAN] {
        assert_eq!(go(&spec(&[]), t), Err(MorphError::Position));
    }
    assert_eq!(go(&spec(&[(v(f64::NAN, 0.0), v(0.0, 0.0))]), 0.5), Err(MorphError::Unsolvable));
    assert_eq!(go(&MorphSpec { lambda: -1.0, ..spec(&[]) }, 0.5), Err(MorphError::Unsolvable));
}

#[test]
fn bad_source_pixels_do_not_spread() {
    let mut px = vec![[0.5f32, 0.5, 0.5, 1.0]; W * H];
    px[W * 10 + 10] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0];
    let bad = Image::new(W, H, px).unwrap();
    let out = render(&bad, &bad, &random_spec(3), MorphParams::linked(0.5)).unwrap();
    assert!(out.pixels().iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn a_feature_travels_from_its_place_in_a_to_its_place_in_b() {
    let disc = |cx: f32, cy: f32| {
        Image::from_fn(W, H, |x, y| {
            let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
            let l = (6.5 - d).clamp(0.0, 1.0);
            [l, l, l, 1.0]
        })
        .unwrap()
    };
    let (a, b) = (disc(24.0, 20.0), disc(64.0, 40.0));
    // The disc's centre and four points on its rim.
    let ring = [v(0.0, 0.0), v(6.0, 0.0), v(-6.0, 0.0), v(0.0, 6.0), v(0.0, -6.0)];
    let pairs: Vec<_> = ring.iter().map(|r| (v(24.0, 20.0) + *r, v(64.0, 40.0) + *r)).collect();
    let out = render(&a, &b, &spec(&pairs), MorphParams::linked(0.5)).unwrap();
    let (mut sum, mut centre) = (0.0, DVec2::ZERO);
    for (i, p) in out.pixels().iter().enumerate() {
        sum += f64::from(p[0]);
        centre += v((i % W) as f64 + 0.5, (i / W) as f64 + 0.5) * f64::from(p[0]);
    }
    assert!((centre / sum).distance(v(44.0, 30.0)) < 0.5, "centre at {}", centre / sum);
    // One full-strength disc, not two faded ones.
    assert!(out.clamped(44, 30)[0] > 0.99);
}

#[test]
fn a_new_point_lands_where_the_other_points_suggest() {
    // B is twice the size of A, with everything moved by (6, 4).
    let (size_a, size_b) = ((W, H), (2 * W, 2 * H));
    let to_b = |a: DVec2| a * 2.0 + v(6.0, 4.0);
    let pairs: Vec<_> =
        [v(10.0, 10.0), v(80.0, 12.0), v(40.0, 50.0), v(70.0, 55.0)].iter().map(|a| (*a, to_b(*a))).collect();
    let s = MorphSpec { pin: PinMode::None, ..spec(&pairs) };
    let p = v(33.0, 21.0);
    assert!(counterpart(&s, size_a, size_b, Side::A, p).unwrap().distance(to_b(p)) < 1e-6);
    assert!(counterpart(&s, size_a, size_b, Side::B, to_b(p)).unwrap().distance(p) < 1e-6);
    // Without points, the images just lie on each other.
    assert!(counterpart(&spec(&[]), size_a, size_b, Side::A, p).unwrap().distance(p * 2.0) < 1e-6);
}

#[test]
fn pinned_edges_keep_the_frame_straight() {
    let s = spec(&[(v(30.0, 32.0), v(60.0, 32.0)), (v(35.0, 20.0), v(65.0, 24.0))]);
    let bend = |pin| {
        let (from, to): (Vec<_>, Vec<_>) = {
            let s = MorphSpec { pin, ..s.clone() };
            let along: Vec<_> = (0..=50).map(|i| v(i as f64 / 50.0 * W as f64, 0.0)).collect();
            let to = along.iter().map(|p| counterpart(&s, (W, H), (W, H), Side::A, *p).unwrap()).collect();
            (along, to)
        };
        from.iter().zip(&to).map(|(p, q)| p.distance(*q)).fold(0.0, f64::max)
    };
    assert!(bend(PinMode::Edges) < 0.1 * bend(PinMode::Corners), "{}", bend(PinMode::Edges));
}

#[test]
fn folds_are_reported() {
    let folds = |s: &MorphSpec| MorphWarps::new(s, (W, H), (W, H), 0.5, 8).unwrap().folds();
    assert!(folds(&spec(&[(v(40.0, 30.0), v(44.0, 32.0))])).iter().all(|f| f.folded_cells == 0));
    // Two neighbours that trade places have to turn the image over.
    let crossing = spec(&[(v(30.0, 30.0), v(50.0, 32.0)), (v(60.0, 30.0), v(40.0, 32.0))]);
    assert!(folds(&crossing).iter().any(|f| f.folded_cells > 0 && f.min_area_scale <= 0.0));
}

#[test]
fn the_lattice_stays_close_to_the_exact_spline() {
    // The conditions that `Lattice::DEFAULT_STEP` documents.
    let (w, h) = (1920usize, 1080usize);
    let mut errors = Vec::new();
    for seed in 1..6 {
        let mut r = Rng(seed);
        let mut from: Vec<DVec2> = Vec::new();
        while from.len() < 40 {
            let p = v(r.next() * w as f64, r.next() * h as f64);
            if from.iter().all(|q| q.distance(p) > 20.0) {
                from.push(p);
            }
        }
        let to: Vec<_> = from.iter().map(|p| *p + v(r.next() - 0.5, r.next() - 0.5) * 40.0).collect();
        let [exact] = ThinPlateSpline::fit(&from, [&to], 0.0).unwrap();
        let lattice = Lattice::new(&exact, w, h, Lattice::DEFAULT_STEP);
        for y in (0..h).step_by(5) {
            for x in (0..w).step_by(5) {
                let p = v(x as f64 + 0.5, y as f64 + 0.5);
                errors.push(exact.map(p).distance(lattice.map(p)));
            }
        }
    }
    errors.sort_by(f64::total_cmp);
    let (p99, max) = (errors[errors.len() * 99 / 100], errors[errors.len() - 1]);
    assert!(p99 < 0.05 && max < 0.4, "p99 {p99:.4} px, max {max:.4} px");
}
