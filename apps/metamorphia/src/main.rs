#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 720.0])
            .with_min_inner_size([720.0, 400.0]),
        ..Default::default()
    };
    // An argument opens like a file dropped on the window: a project, or up to two images.
    let files: Vec<_> = std::env::args_os().skip(1).map(std::path::PathBuf::from).collect();
    eframe::run_native(
        "MetaMorphia",
        options,
        Box::new(|cc| {
            let mut app = metamorphia::App::new(&cc.egui_ctx, cc.wgpu_render_state.as_ref());
            app.open_files(files);
            Ok(Box::new(app))
        }),
    )
}
