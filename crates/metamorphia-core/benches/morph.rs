//! Time per stage and per frame. Run: cargo bench -p metamorphia-core
//! Set RAYON_NUM_THREADS to compare thread counts.

use std::time::Duration;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use metamorphia_core::*;

const HD: (usize, usize) = (1920, 1080);
const UHD: (usize, usize) = (3840, 2160);

fn image((w, h): (usize, usize), phase: f32) -> Image {
    Image::from_fn(w, h, |x, y| {
        let s = |k: f32| 0.5 + 0.4 * (x as f32 * 0.03 * k + y as f32 * 0.05 + phase).sin();
        [s(1.0), s(1.7), s(0.4), 1.0]
    })
    .unwrap()
}

/// `count` points on a jittered grid, each moving up to 1% of the width.
fn spec(count: usize, (w, h): (usize, usize)) -> MorphSpec {
    let mut state = 11u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let columns = (count as f64 * w as f64 / h as f64).sqrt().ceil();
    let rows = (count as f64 / columns).ceil();
    let cell = DVec2::new(w as f64 / columns, h as f64 / rows);
    let pairs = (0..count)
        .map(|i| {
            let slot = DVec2::new((i as f64) % columns, (i as f64 / columns).floor());
            let a = (slot + DVec2::new(0.25 + 0.5 * next(), 0.25 + 0.5 * next())) * cell;
            let b = a + DVec2::new(next() - 0.5, next() - 0.5) * 0.02 * w as f64;
            PointPair { id: i as u32, a, b, enabled: true }
        })
        .collect();
    MorphSpec { pairs, ..Default::default() }
}

fn stages(c: &mut Criterion) {
    let mut g = c.benchmark_group("stage_1080p");
    for points in [10, 50, 100, 200] {
        let s = spec(points, HD);
        let (a, b): (Vec<_>, Vec<_>) = s.pairs.iter().map(|p| (p.a, p.b)).unzip();
        g.bench_function(BenchmarkId::new("solve", points), |bench| {
            bench.iter(|| ThinPlateSpline::fit(&a, [&a, &b], 0.0).unwrap())
        });
        g.bench_function(BenchmarkId::new("warps", points), |bench| {
            bench.iter(|| MorphWarps::new(&s, HD, HD, 0.5, Lattice::DEFAULT_STEP).unwrap())
        });
    }
    g.finish();
}

fn frames(c: &mut Criterion) {
    let mut g = c.benchmark_group("frame");
    for (name, size, counts) in [("1080p", HD, &[10, 50, 100, 200][..]), ("4k", UHD, &[100][..])] {
        let (a, b) = (image(size, 0.0), image(size, 1.0));
        for &points in counts {
            let s = spec(points, size);
            for (kind, filter, lattice_step) in [
                ("preview", Filter::Bilinear, Lattice::PREVIEW_STEP),
                ("final", Filter::Bicubic, Lattice::DEFAULT_STEP),
            ] {
                let params = MorphParams { filter, lattice_step, ..MorphParams::linked(0.5) };
                g.bench_function(BenchmarkId::new(format!("{name}_{kind}"), points), |bench| {
                    bench.iter(|| render(&a, &b, &s, params).unwrap())
                });
            }
        }
    }
    g.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(300)).measurement_time(Duration::from_secs(1));
    targets = stages, frames
}
criterion_main!(benches);
