//! GPU time per frame, warps included. Run: cargo bench -p metamorphia-gpu

use std::time::Duration;

use criterion::{Criterion, criterion_group, criterion_main};
use metamorphia_core::*;
use metamorphia_gpu::*;

fn frames(c: &mut Criterion) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let options =
        wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
    let adapter = pollster::block_on(instance.request_adapter(&options)).expect("a GPU");
    println!("adapter: {:?}", adapter.get_info().name);
    let limits = wgpu::Limits { max_buffer_size: adapter.limits().max_buffer_size, ..Default::default() };
    let (device, queue) = pollster::block_on(
        adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() }),
    )
    .unwrap();
    let gpu = GpuRenderer::new(device.clone(), queue);

    let mut g = c.benchmark_group("gpu_frame");
    for (name, w, h) in [("1080p", 1920usize, 1080usize), ("4k", 3840, 2160)] {
        let picture = |phase: f32| {
            Image::from_fn(w, h, |x, y| {
                let s = 0.5 + 0.4 * (x as f32 * 0.03 + y as f32 * 0.05 + phase).sin();
                [s, s, s, 1.0]
            })
            .unwrap()
        };
        let source = picture(0.0);
        let (a, b) = (gpu.upload(&source).unwrap(), gpu.upload(&picture(1.0)).unwrap());
        let pairs = (0..100u32)
            .map(|id| {
                let a = DVec2::new(
                    (f64::from(id % 10) + 0.5) / 10.0 * w as f64,
                    (f64::from(id / 10) + 0.5) / 10.0 * h as f64,
                );
                let turn = DVec2::from_angle(f64::from(id) * 2.4) * 0.008 * w as f64;
                PointPair { id, a, b: a + turn, enabled: true }
            })
            .collect();
        let spec = MorphSpec { pairs, ..Default::default() };
        let warps = |step| MorphWarps::new(&spec, (w, h), (w, h), 0.5, step).unwrap();
        let params = |filter| GpuParams { t_blend: 0.5, filter, edge: EdgeMode::Clamp };
        g.bench_function(format!("{name}_preview/100"), |bench| {
            bench.iter(|| {
                let out = gpu.render_to_screen(&a, &b, &warps(Lattice::PREVIEW_STEP), params(Filter::Bilinear));
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                out.unwrap()
            })
        });
        g.bench_function(format!("{name}_final_with_readback/100"), |bench| {
            bench.iter(|| gpu.render(&a, &b, &warps(Lattice::DEFAULT_STEP), params(Filter::Bicubic)).unwrap())
        });
        g.bench_function(format!("{name}_upload_one_image"), |bench| {
            bench.iter(|| {
                let image = gpu.upload(&source).unwrap();
                device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                image
            })
        });
    }
    g.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10).warm_up_time(Duration::from_millis(300)).measurement_time(Duration::from_secs(1));
    targets = frames
}
criterion_main!(benches);
