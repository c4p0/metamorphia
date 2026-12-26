//! Records the README's demo: marks the points of docs/demo in the real interface, then moves the
//! Shape slider. Needs a GPU and ffmpeg. docs/demo/make.sh runs it.

use std::{
    io::Write,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::{
    egui::{Event, Modifiers, PointerButton, Pos2, pos2, vec2},
    egui_wgpu::{WgpuSetup, WgpuSetupCreateNew},
};
use egui_kittest::{Harness, kittest::Queryable};
use metamorphia::App;
use metamorphia_core::{DVec2, Side};
use metamorphia_io::Project;

const SIZE: (u32, u32) = (1180, 660);
const FPS: u32 = 30;

struct Recorder {
    ui: Harness<'static, App>,
    video: Child,
    pointer: Pos2,
}

impl Recorder {
    fn frame(&mut self) {
        self.ui.step();
        // Give the preview thread time to catch up, so that the picture matches the points.
        std::thread::sleep(Duration::from_millis(12));
        self.ui.step();
        let picture = self.ui.render().unwrap();
        self.video.stdin.as_mut().unwrap().write_all(picture.as_raw()).unwrap();
    }

    fn hold(&mut self, frames: u32) {
        (0..frames).for_each(|_| self.frame());
    }

    /// Moves the pointer in a straight line with a soft start and end.
    fn go(&mut self, to: Pos2, frames: u32) {
        let from = self.pointer;
        for i in 1..=frames {
            let t = i as f32 / frames as f32;
            self.pointer = from + (to - from) * (t * t * (3.0 - 2.0 * t));
            self.ui.event(Event::PointerMoved(self.pointer));
            self.frame();
        }
    }

    fn button(&mut self, pressed: bool) {
        let (pos, button) = (self.pointer, PointerButton::Primary);
        self.ui.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        self.frame();
    }

    fn at(&self, side: Side, p: DVec2) -> Pos2 {
        let label = if side == Side::A { "Canvas A" } else { "Canvas B" };
        let rect = self.ui.get_by_label(label).rect();
        let size = vec2(750.0, 1000.0);
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        rect.center() + (vec2(p.x as f32, p.y as f32) - size / 2.0) * scale
    }
}

#[test]
#[ignore = "records a video"]
fn record() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/demo");
    let output = std::env::var_os("MM_DEMO_OUT").expect("MM_DEMO_OUT names the video");
    let project = Project::load(&folder.join("cat-lion.mmph.json")).unwrap();

    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.native_adapter_selector = Some(Arc::new(|adapters, _| {
        let real = |a: &&wgpu::Adapter| a.get_info().device_type == wgpu::DeviceType::DiscreteGpu;
        adapters.iter().find(real).cloned().ok_or("no discrete GPU".into())
    }));
    let images = vec![folder.join("cat.jpg"), folder.join("lion.jpg")];
    let mut ui = Harness::builder()
        .with_size(vec2(SIZE.0 as f32, SIZE.1 as f32))
        .with_step_dt(0.5 / FPS as f32)
        .wgpu_setup(WgpuSetup::CreateNew(setup))
        .build_eframe(|cc| {
            let mut app = App::new(&cc.egui_ctx, cc.wgpu_render_state.as_ref());
            app.open_files(images);
            app
        });
    ui.set_render_cursor(true);
    let start = Instant::now();
    while ui.state().is_busy() || ui.state().result_size().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", ui.state().status());
        std::thread::sleep(Duration::from_millis(5));
        ui.step();
    }
    let video = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-s", &format!("{}x{}", SIZE.0, SIZE.1), "-r", &FPS.to_string(), "-i", "-", "-c:v", "ffv1"])
        .arg(output)
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let mut r = Recorder { ui, video, pointer: pos2(590.0, 420.0) };

    // Halfway, the pictures show whether the features meet.
    let slider = r.ui.get_by_role_and_label(eframe::egui::accesskit::Role::Slider, "Shape").rect();
    let shape = |t: f32| pos2(slider.left() + 6.0 + (slider.width() - 12.0) * t, slider.center().y);
    r.go(shape(0.0), 15);
    r.button(true);
    r.go(shape(0.5), 20);
    r.button(false);
    r.hold(8);

    for (i, pair) in project.spec.pairs.iter().enumerate() {
        // The first pairs at a pace to follow, the rest quickly.
        let pace = match i {
            0..2 => 14,
            2..5 => 8,
            _ => 3,
        };
        let a = r.at(Side::A, pair.a);
        r.go(a, pace);
        r.button(true);
        r.button(false);
        let new = r.ui.state().document().spec().pairs[i].b;
        let (from, to) = (r.at(Side::B, new), r.at(Side::B, pair.b));
        r.go(from, pace);
        r.button(true);
        if from.distance(to) < 12.0 {
            // The interface takes so short a drag for a click.
            r.go(to + vec2(14.0, 10.0), pace / 2 + 1);
        }
        r.go(to, pace);
        r.button(false);
        let placed = r.ui.state().document().spec().pairs[i];
        assert!(placed.a.distance(pair.a) < 2.0 && placed.b.distance(pair.b) < 2.0, "{i}: {placed:?} {pair:?}");
    }
    r.hold(10);

    r.go(shape(0.5), 14);
    r.button(true);
    for (to, frames) in [(0.0, 25), (1.0, 60), (0.0, 60)] {
        r.go(shape(to), frames);
        r.hold(10);
    }
    r.button(false);
    r.hold(6);
    assert!(r.ui.state().is_on_gpu());
    drop(r.video.stdin.take());
    assert!(r.video.wait().unwrap().success());
}
