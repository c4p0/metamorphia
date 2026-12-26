//! The GPU has to match the CPU. Without a GPU the tests pass with a note, unless
//! `METAMORPHIA_REQUIRE_GPU` is set.

use metamorphia_core::*;
use metamorphia_gpu::*;

fn renderer() -> Option<GpuRenderer> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let found = pollster::block_on(async {
        let adapter = instance.request_adapter(&Default::default()).await.ok()?;
        println!("adapter: {}", adapter.get_info().name);
        adapter.request_device(&Default::default()).await.ok()
    });
    if found.is_none() {
        assert!(std::env::var_os("METAMORPHIA_REQUIRE_GPU").is_none(), "no GPU found");
        eprintln!("skipped: no GPU found");
    }
    found.map(|(device, queue)| GpuRenderer::new(device, queue))
}

/// Hard edges, fine detail, transparency and values above 1.
fn picture(w: usize, h: usize, seed: usize) -> Image {
    Image::from_fn(w, h, |x, y| {
        let a = if (x / 40 + y / 40 + seed).is_multiple_of(5) { 0.4 } else { 1.0 };
        let check = if (x / 9 + y / 7 + seed).is_multiple_of(2) { 1.0 } else { 0.1 };
        let wave = 0.5 + 0.5 * ((x * (3 + seed) + y * 5) as f32 * 0.05).sin();
        [check * a, wave * a, 3.0 * wave * check * a, a]
    })
    .unwrap()
}

fn spec() -> MorphSpec {
    let points = [
        (80.0, 60.0, 110.0, 70.0),
        (300.0, 90.0, 280.0, 120.0),
        (190.0, 200.0, 230.0, 190.0),
        (60.0, 230.0, 70.0, 180.0),
    ];
    let pairs = (0..)
        .zip(points)
        .map(|(id, (ax, ay, bx, by))| PointPair { id, a: DVec2::new(ax, ay), b: DVec2::new(bx, by), enabled: true })
        .collect();
    MorphSpec { pairs, ..Default::default() }
}

#[test]
fn matches_the_cpu() {
    let Some(gpu) = renderer() else { return };
    // Sizes that aren't multiples of the workgroup or of the readback alignment.
    let (a, b) = (picture(397, 283, 0), picture(350, 301, 1));
    let (ga, gb) = (gpu.upload(&a).unwrap(), gpu.upload(&b).unwrap());
    for filter in [Filter::Bilinear, Filter::Bicubic] {
        for (fit, edge) in [(FitMode::Fill, EdgeMode::Clamp), (FitMode::Fit, EdgeMode::Transparent)] {
            for t in [0.0, 0.3, 1.0] {
                let spec = MorphSpec { fit, edge, ..spec() };
                let params = MorphParams { filter, ..MorphParams::linked(t) };
                let cpu = render(&a, &b, &spec, params).unwrap();
                let warps = MorphWarps::new(&spec, ga.size(), gb.size(), t, params.lattice_step).unwrap();
                let out = gpu.render(&ga, &gb, &warps, GpuParams { t_blend: t, filter, edge }).unwrap();
                let worst = cpu
                    .pixels()
                    .iter()
                    .flatten()
                    .zip(out.pixels().iter().flatten())
                    .map(|(c, g)| (c - g).abs())
                    .fold(0.0, f32::max);
                println!("{filter:?} {fit:?} t={t}: largest difference {worst:.6}");
                // The brightest value is 3: this is 0.1% of the range, less than an 8-bit level.
                assert!(worst < 3e-3, "{filter:?} {fit:?} {edge:?} t={t}: {worst}");
            }
        }
    }
}

#[test]
fn an_image_that_is_too_large_is_an_error() {
    let Some(gpu) = renderer() else { return };
    let strip = Image::new(20_000, 1, vec![[0.0; 4]; 20_000]).unwrap();
    assert_eq!(gpu.upload(&strip).err(), Some(GpuError::TooLarge(20_000, 1)));
}

#[test]
fn matches_the_cpu_for_tiny_images_and_scattered_points() {
    let Some(gpu) = renderer() else { return };
    let mut state = 7u32;
    let mut random = |n: u32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 16) % n
    };
    for case in 0..300 {
        let mut size = || (1 + random(40) as usize, 1 + random(40) as usize);
        let (a, b) = (size(), size());
        let mut point = |(w, h): (usize, usize)| {
            // Up to a quarter of the image outside it.
            let mut along = |side: usize| (f64::from(random(1000)) / 1000.0 * 1.5 - 0.25) * side as f64;
            DVec2::new(along(w), along(h))
        };
        let pairs = (0..case % 6).map(|id| PointPair { id, a: point(a), b: point(b), enabled: true }).collect();
        let edge = if random(2) == 0 { EdgeMode::Clamp } else { EdgeMode::Transparent };
        // Smooth pictures: in hard ones, 32-bit positions alone change a pixel a lot.
        let picture = |(w, h): (usize, usize)| {
            Image::from_fn(w, h, |x, y| {
                [x as f32 / 40.0, y as f32 / 40.0, (x + y) as f32 / 80.0, 1.0 - x as f32 / 80.0]
            })
            .unwrap()
        };
        let (ia, ib) = (picture(a), picture(b));
        let spec = MorphSpec { pairs, edge, lambda: 1e-3, ..Default::default() };
        let filter = if random(2) == 0 { Filter::Bilinear } else { Filter::Bicubic };
        let t = random(5) as f32 / 4.0;
        let params = MorphParams { filter, ..MorphParams::linked(t) };
        let cpu = render(&ia, &ib, &spec, params).unwrap();
        let warps = MorphWarps::new(&spec, a, b, t, params.lattice_step).unwrap();
        let (ga, gb) = (gpu.upload(&ia).unwrap(), gpu.upload(&ib).unwrap());
        let out = gpu.render(&ga, &gb, &warps, GpuParams { t_blend: t, filter, edge }).unwrap();
        for (c, g) in cpu.pixels().iter().flatten().zip(out.pixels().iter().flatten()) {
            assert!((c - g).abs() < 5e-3, "case {case}: {c} {g}, {a:?} {b:?} {filter:?} t={t} {spec:?}");
        }
    }
}
