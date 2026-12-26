//! Drives the whole interface without a window.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, vec2};
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use metamorphia::{Action, App};
use metamorphia_core::{DVec2, Image, MorphSpec, Side};
use metamorphia_io::{Format, Project, Sequence, load, save};

type Ui = Harness<'static, Option<App>>;

/// Sizes of the test images: B has other proportions.
const A: (usize, usize) = (320, 240);
const B: (usize, usize) = (400, 200);

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let picture = |(w, h): (usize, usize), colour: [f32; 3], cx: f32, cy: f32| {
        Image::from_fn(w, h, |x, y| {
            let d = (x as f32 - cx).hypot(y as f32 - cy);
            let k = (40.5 - d).clamp(0.0, 1.0);
            let grid = if x % 20 == 0 || y % 20 == 0 { 0.02 } else { 0.08 };
            [grid + k * colour[0], grid + k * colour[1], grid + k * colour[2], 1.0]
        })
        .unwrap()
    };
    save(&dir.join("a.png"), &picture(A, [0.8, 0.3, 0.1], 100.0, 90.0)).unwrap();
    save(&dir.join("b.png"), &picture(B, [0.1, 0.4, 0.8], 260.0, 120.0)).unwrap();
    dir
}

fn start() -> Ui {
    start_with(0.25)
}

/// `step` is the time between frames in seconds.
fn start_with(step: f32) -> Ui {
    let mut ui = Harness::builder().with_size(vec2(1300.0, 600.0)).with_step_dt(step).build_ui_state(
        |ui, app: &mut Option<App>| {
            let ctx = ui.ctx().clone();
            app.get_or_insert_with(|| App::new(&ctx, None)).show(ui);
        },
        None,
    );
    ui.run_steps(2);
    ui
}

fn app(ui: &mut Ui) -> &mut App {
    ui.state_mut().as_mut().unwrap()
}

fn wait(ui: &mut Ui, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(app(ui)) {
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}; status: {:?}", app(ui).status());
        std::thread::sleep(Duration::from_millis(5));
        ui.step();
    }
    ui.run_steps(2);
}

fn with_images(dir: &std::path::Path) -> Ui {
    open_images(start(), dir)
}

fn open_images(mut ui: Ui, dir: &std::path::Path) -> Ui {
    app(&mut ui).open_files(vec![dir.join("a.png"), dir.join("b.png")]);
    wait(&mut ui, "preview", |a| !a.is_busy() && a.result_size().is_some());
    ui
}

/// Where an image position is on the screen while the view shows the whole image.
fn at(ui: &Ui, side: Side, p: DVec2) -> Pos2 {
    let (label, size) = if side == Side::A { ("Canvas A", A) } else { ("Canvas B", B) };
    let rect: Rect = ui.get_by_label(label).rect();
    let scale = (rect.width() / size.0 as f32).min(rect.height() / size.1 as f32);
    rect.center() + (vec2(p.x as f32, p.y as f32) - vec2(size.0 as f32, size.1 as f32) / 2.0) * scale
}

fn button(ui: &mut Ui, pos: Pos2, button: PointerButton, pressed: bool) {
    ui.event(Event::PointerMoved(pos));
    ui.event(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
    ui.step();
}

fn click(ui: &mut Ui, pos: Pos2, which: PointerButton) {
    button(ui, pos, which, true);
    button(ui, pos, which, false);
    ui.run_steps(2);
}

fn drag(ui: &mut Ui, from: Pos2, to: Pos2) {
    button(ui, from, PointerButton::Primary, true);
    for i in 1..=5 {
        ui.event(Event::PointerMoved(from + (to - from) * (i as f32 / 5.0)));
        ui.step();
    }
    button(ui, to, PointerButton::Primary, false);
    ui.run_steps(2);
}

fn act(ui: &mut Ui, action: Action) {
    let ctx = ui.ctx.clone();
    app(ui).act(&ctx, action);
    ui.run_steps(2);
}

fn points(ui: &mut Ui) -> MorphSpec {
    app(ui).document().spec().clone()
}

#[test]
fn from_two_photos_to_a_sequence() {
    let dir = folder("flow");
    let mut ui = with_images(&dir);

    // One click on A makes a pair; its partner can be dragged into place on B.
    let (a, b) = (DVec2::new(100.0, 90.0), DVec2::new(260.0, 120.0));
    let target = at(&ui, Side::A, a);
    click(&mut ui, target, PointerButton::Primary);
    let pair = points(&mut ui).pairs[0];
    assert!(pair.a.distance(a) < 1.0);
    let (from, to) = (at(&ui, Side::B, pair.b), at(&ui, Side::B, b));
    drag(&mut ui, from, to);
    let pair = points(&mut ui).pairs[0];
    assert!(pair.a.distance(a) < 1.0 && pair.b.distance(b) < 1.0, "{pair:?}");

    // The drag is one step back, the click another.
    act(&mut ui, Action::Undo);
    assert!(points(&mut ui).pairs[0].b.distance(b) > 10.0);
    act(&mut ui, Action::Undo);
    assert!(points(&mut ui).pairs.is_empty());
    act(&mut ui, Action::Redo);
    act(&mut ui, Action::Redo);
    assert_eq!(points(&mut ui).pairs, [pair]);

    // Saved, reopened and exported, it's the same morph as the library renders.
    let project = dir.join("test.mmph.json");
    app(&mut ui).save_project(project.clone());
    assert!(!app(&mut ui).document().is_modified());
    let mut again = start();
    app(&mut again).open_project(project.clone());
    wait(&mut again, "reopened project", |a| !a.is_busy() && a.result_size().is_some());
    assert_eq!(points(&mut again), points(&mut ui));

    let sequence = |name: &str| Sequence { folder: dir.join(name), frames: 3, format: Format::Exr };
    app(&mut again).export_sequence(sequence("app"));
    wait(&mut again, "export", |a| !a.is_busy());
    assert!(app(&mut again).status().unwrap().starts_with("Exported 3 frames"));
    let (ia, ib) = (load(&dir.join("a.png")).unwrap(), load(&dir.join("b.png")).unwrap());
    sequence("library").export(&ia, &ib, &Project::load(&project).unwrap().spec, |_| true).unwrap();
    for i in 0..3 {
        assert_eq!(load(&sequence("app").path(i)).unwrap(), load(&sequence("library").path(i)).unwrap(), "frame {i}");
    }
}

#[test]
fn points_can_be_nudged_and_removed() {
    let dir = folder("edit");
    let mut ui = with_images(&dir);
    for p in [DVec2::new(60.0, 60.0), DVec2::new(200.0, 150.0)] {
        let target = at(&ui, Side::A, p);
        click(&mut ui, target, PointerButton::Primary);
    }
    let before = points(&mut ui).pairs[1];
    ui.key_press(Key::ArrowRight);
    ui.run_steps(2);
    ui.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    ui.run_steps(2);
    let after = points(&mut ui).pairs[1];
    assert!(after.a.distance(before.a + DVec2::new(1.0, 10.0)) < 1e-9 && after.b == before.b, "{before:?} {after:?}");

    ui.key_press(Key::Delete);
    ui.run_steps(2);
    assert_eq!(points(&mut ui).pairs.len(), 1);
    let left = points(&mut ui).pairs[0].a;
    let target = at(&ui, Side::A, left);
    click(&mut ui, target, PointerButton::Secondary);
    assert!(points(&mut ui).pairs.is_empty());
    act(&mut ui, Action::Undo);
    assert_eq!(points(&mut ui).pairs.len(), 1);
}

#[test]
fn unsaved_changes_are_not_lost_silently() {
    let dir = folder("unsaved");
    let mut ui = with_images(&dir);
    let target = at(&ui, Side::B, DVec2::new(50.0, 50.0));
    click(&mut ui, target, PointerButton::Primary);
    act(&mut ui, Action::New);
    ui.get_by_label("Cancel").click();
    ui.run_steps(2);
    assert_eq!(points(&mut ui).pairs.len(), 1);
    act(&mut ui, Action::New);
    ui.get_by_label("Discard Changes").click();
    ui.run_steps(2);
    assert!(points(&mut ui).pairs.is_empty() && !app(&mut ui).document().is_modified());
}

#[test]
fn a_bad_file_is_reported_and_changes_nothing() {
    let dir = folder("bad");
    let mut ui = with_images(&dir);
    std::fs::write(dir.join("bad.png"), b"not an image").unwrap();
    app(&mut ui).open_image(Side::A, dir.join("bad.png"));
    wait(&mut ui, "answer", |a| !a.is_busy());
    assert!(app(&mut ui).status().unwrap_err().contains("bad.png"));
    assert_eq!(app(&mut ui).document().image(Side::A), Some(&dir.join("a.png")));
}

/// Shows the same project with the CPU and with the GPU, compares the windows, and leaves the
/// GPU's picture to look at. Needs a real GPU:
/// cargo test -p metamorphia --test app -- --ignored gpu
#[test]
#[ignore = "needs a GPU"]
fn the_gpu_preview_looks_like_the_cpu_preview() {
    let dir = folder("gpu");
    let files = match std::env::var_os("MM_PROJECT") {
        Some(project) => vec![project.into()],
        None => vec![dir.join("a.png"), dir.join("b.png")],
    };
    let shot = |gpu: bool| {
        let files = files.clone();
        // The harness would pick a software GPU, which the app doesn't use.
        let mut setup = WgpuSetupCreateNew::without_display_handle();
        setup.native_adapter_selector = Some(Arc::new(|adapters, _| {
            let real = |a: &&wgpu::Adapter| a.get_info().device_type == wgpu::DeviceType::DiscreteGpu;
            adapters.iter().find(real).cloned().ok_or("no discrete GPU".into())
        }));
        let builder = Harness::builder().with_size(vec2(1300.0, 600.0)).wgpu_setup(WgpuSetup::CreateNew(setup));
        let mut ui = builder.build_eframe(|cc| {
            let mut app = App::new(&cc.egui_ctx, cc.wgpu_render_state.as_ref().filter(|_| gpu));
            app.open_files(files);
            app
        });
        let start = Instant::now();
        while ui.state().is_busy() || ui.state().result_size().is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", ui.state().status());
            std::thread::sleep(Duration::from_millis(5));
            ui.step();
        }
        ui.run_steps(3);
        assert_eq!(ui.state().is_on_gpu(), gpu);
        ui.render().unwrap()
    };
    let (cpu, gpu) = (shot(false), shot(true));
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screenshot.png");
    gpu.save(&path).unwrap();
    println!("{}", path.display());
    let worst = cpu.as_raw().iter().zip(gpu.as_raw()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 3, "the windows differ by {worst} of 255");
}

/// Opens the test images with a project file made of `spec`.
fn with_project(name: &str, spec: &str) -> Ui {
    let dir = folder(name);
    let project = dir.join("test.mmph.json");
    let text = format!(r#"{{"schema_version": 1, "image_a": "a.png", "image_b": "b.png", "spec": {spec}}}"#);
    std::fs::write(&project, text).unwrap();
    let mut ui = start();
    app(&mut ui).open_project(project);
    wait(&mut ui, "project", |a| !a.is_busy() && a.result_size().is_some());
    ui
}

#[test]
fn opening_a_project_changes_nothing() {
    // More smoothing than the slider offers.
    let mut ui = with_project("range", r#"{"lambda": 50.0, "pairs": []}"#);
    ui.run_steps(3);
    assert_eq!(points(&mut ui).lambda, 50.0);
    assert!(!app(&mut ui).document().is_modified() && !app(&mut ui).document().can_undo());
}

#[test]
fn unusual_point_numbers_work() {
    let pairs = r#"{"pairs": [
        {"id": 7, "a": [60, 60], "b": [60, 60]}, {"id": 7, "a": [200, 150], "b": [200, 150]},
        {"id": 4294967295, "a": [250, 50], "b": [250, 50]}]}"#;
    let mut ui = with_project("numbers", pairs);
    // Of two points with the same number, the one that was clicked goes.
    let target = at(&ui, Side::A, DVec2::new(200.0, 150.0));
    click(&mut ui, target, PointerButton::Secondary);
    let left: Vec<_> = points(&mut ui).pairs.iter().map(|p| p.a.x).collect();
    assert_eq!(left, [60.0, 250.0]);
    let target = at(&ui, Side::A, DVec2::new(250.0, 50.0));
    click(&mut ui, target, PointerButton::Primary);
}

#[test]
fn an_open_window_keeps_the_keyboard() {
    let dir = folder("modal");
    let mut ui = with_images(&dir);
    let target = at(&ui, Side::A, DVec2::new(60.0, 60.0));
    click(&mut ui, target, PointerButton::Primary);
    act(&mut ui, Action::ExportSequence);
    ui.key_press(Key::Delete);
    ui.run_steps(2);
    assert_eq!(points(&mut ui).pairs.len(), 1);
}

#[test]
fn playback_keeps_its_speed_at_any_frame_rate() {
    let dir = folder("speed");
    let mut ui = open_images(start_with(1.0 / 360.0), &dir);
    // One pass takes two seconds: half a second is a quarter of the way.
    act(&mut ui, Action::TogglePlay);
    ui.run_steps(178);
    let shape = ui.get_by_role_and_label(Role::Slider, "Shape").accesskit_node().numeric_value().unwrap();
    assert!((shape - 0.75).abs() < 0.02, "{shape}");
}

#[test]
fn the_keyboard_follows_the_last_click() {
    let dir = folder("focus");
    let mut ui = with_images(&dir);
    let point = DVec2::new(60.0, 60.0);
    let target = at(&ui, Side::A, point);
    click(&mut ui, target, PointerButton::Primary);
    for (role, label) in [(Role::Slider, "Shape"), (Role::Button, "Play"), (Role::Button, "Pause")] {
        let control = ui.get_by_role_and_label(role, label).rect().center();
        click(&mut ui, control, PointerButton::Primary);
    }
    let before = points(&mut ui).pairs[0];
    click(&mut ui, target, PointerButton::Primary);
    assert_eq!(points(&mut ui).pairs, [before]);
    ui.key_press(Key::ArrowRight);
    ui.run_steps(2);
    assert_eq!(points(&mut ui).pairs[0].a, before.a + DVec2::X);
    ui.key_press(Key::Delete);
    ui.run_steps(2);
    assert!(points(&mut ui).pairs.is_empty());
}
