use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

use eframe::{
    egui::{
        self, Align, Color32, ComboBox, Context, Key, KeyboardShortcut, Layout, Modal, Modifiers, Panel, Rect,
        RichText, Slider, SliderClamping, TextureHandle, TextureId, TextureOptions, Ui, UiBuilder, ViewportCommand,
        vec2,
    },
    egui_wgpu::RenderState,
};
use metamorphia_core::{DVec2, EdgeMode, FitMode, MorphSpec, PinMode, Side, counterpart};
use metamorphia_io::{Format, Sequence};

use crate::{
    canvas::{self, Event, View},
    document::Document,
    picture::{CPU_PROXY_SIDE, GPU_PROXY_SIDE, Picture},
    preview::{Frame, Previewer, Request},
    tasks::{Export, Message, Purpose, Tasks},
};

/// Everything the menus and shortcuts do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    OpenProject,
    OpenImage(Side),
    Save,
    SaveAs,
    ExportImage,
    ExportSequence,
    Undo,
    Redo,
    RemovePoint,
    ResetViews,
    TogglePlay,
    Quit,
}

/// A question that has to be answered before something is lost.
#[derive(Clone)]
enum Question {
    /// Unsaved changes, before an action.
    Discard(Action),
    DiscardForProject(PathBuf),
    ReplaceProject(PathBuf),
    ReplaceImage(PathBuf),
    ReplaceSequence(Sequence),
}

struct Source {
    picture: Box<Picture>,
    texture: TextureHandle,
}

/// The preview on screen.
enum Shown {
    Cpu(TextureHandle),
    Gpu(TextureId, [usize; 2]),
}

pub struct App {
    tasks: Tasks,
    previewer: Previewer,
    document: Document,
    sources: [Option<Source>; 2],
    /// Images being loaded.
    loading: [Option<PathBuf>; 2],
    views: [View; 2],
    /// The selected point and the side where it was last touched.
    selected: Option<(u32, Side)>,
    t: f32,
    /// Colour position when it isn't linked to the shape.
    t_blend: Option<f32>,
    /// Playback direction, while playing.
    playing: Option<f32>,
    /// The device for GPU previews.
    gpu: Option<RenderState>,
    result: Option<Shown>,
    /// The place in egui's textures that GPU previews are shown through.
    gpu_texture: Option<TextureId>,
    folded: bool,
    export: Option<Export>,
    sequence_window: bool,
    frames: u32,
    format: Format,
    question: Option<Question>,
    status: Result<String, String>,
    quitting: bool,
}

const SECONDS_PER_PASS: f32 = 2.0;

impl App {
    /// Previews run on `gpu` if there is one, else on the CPU.
    pub fn new(ctx: &Context, gpu: Option<&RenderState>) -> Self {
        // A software GPU is slower than our own CPU code.
        let gpu = gpu.filter(|g| g.adapter.get_info().device_type != wgpu::DeviceType::Cpu);
        let proxy_side = if gpu.is_some() { GPU_PROXY_SIDE } else { CPU_PROXY_SIDE };
        Self {
            tasks: Tasks::new(ctx, proxy_side),
            previewer: Previewer::new(ctx, gpu),
            gpu: gpu.cloned(),
            gpu_texture: None,
            document: Document::default(),
            sources: [None, None],
            loading: [None, None],
            views: Default::default(),
            selected: None,
            t: 0.5,
            t_blend: None,
            playing: None,
            result: None,
            folded: false,
            export: None,
            sequence_window: false,
            frames: 25,
            format: Format::Png16,
            question: None,
            status: Ok(String::new()),
            quitting: false,
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Whether files are still being read or written.
    pub fn is_busy(&self) -> bool {
        self.export.is_some() || self.loading.iter().any(Option::is_some)
    }

    pub fn status(&self) -> Result<&str, &str> {
        self.status.as_deref().map_err(String::as_str)
    }

    /// Opens dropped files: a project, or images into the free places first.
    pub fn open_files(&mut self, files: Vec<PathBuf>) {
        if let Some(project) = files.iter().find(|f| has_extension(f, "json")) {
            return self.open_project(project.clone());
        }
        let count = files.len();
        for (i, file) in files.into_iter().take(2).enumerate() {
            let taken = |s: Side| self.sources[s as usize].is_some() || self.loading[s as usize].is_some();
            let side = match count {
                1 if taken(Side::A) => Side::B,
                1 => Side::A,
                _ if i == 0 => Side::A,
                _ => Side::B,
            };
            self.open_image(side, file);
        }
    }

    pub fn open_image(&mut self, side: Side, path: PathBuf) {
        // Projects store the path, so it mustn't depend on the current folder.
        let path = std::path::absolute(&path).unwrap_or(path);
        self.loading[side as usize] = Some(path.clone());
        self.tasks.load_image(side, path);
    }

    pub fn open_project(&mut self, path: PathBuf) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if self.document.is_modified() {
            self.question = Some(Question::DiscardForProject(path));
        } else {
            self.tasks.load_project(path);
        }
    }

    pub fn save_project(&mut self, path: PathBuf) {
        self.document.commit();
        let project = self.document.to_project();
        match project.save(&path) {
            Ok(()) => {
                self.status = Ok(format!("Saved {}", path.display()));
                self.document.mark_saved(project, path);
            }
            Err(e) => self.status = Err(e.to_string()),
        }
    }

    pub fn export_image(&mut self, path: PathBuf) {
        if let Some((a, b)) = self.full_images() {
            let spec = self.document.spec().clone();
            self.export = Some(self.tasks.export_image(a, b, spec, self.t, self.t_blend.unwrap_or(self.t), path));
        }
    }

    pub fn export_sequence(&mut self, sequence: Sequence) {
        if let Some((a, b)) = self.full_images() {
            self.export = Some(self.tasks.export_sequence(a, b, self.document.spec().clone(), sequence));
        }
    }

    fn full_images(
        &self,
    ) -> Option<(std::sync::Arc<metamorphia_core::Image>, std::sync::Arc<metamorphia_core::Image>)> {
        match &self.sources {
            [Some(a), Some(b)] if self.export.is_none() => Some((a.picture.full.clone(), b.picture.full.clone())),
            _ => None,
        }
    }

    fn can(&self, action: Action) -> bool {
        match action {
            Action::Undo => self.document.can_undo(),
            Action::Redo => self.document.can_redo(),
            Action::RemovePoint => self.selected.is_some(),
            Action::ExportImage | Action::ExportSequence => self.full_images().is_some(),
            Action::TogglePlay => self.sources.iter().all(Option::is_some),
            _ => true,
        }
    }

    pub fn act(&mut self, ctx: &Context, action: Action) {
        if !self.can(action) {
            return;
        }
        if matches!(action, Action::New | Action::Quit)
            && (self.document.is_modified() || (action == Action::Quit && self.export.is_some()))
        {
            self.question = Some(Question::Discard(action));
            return;
        }
        self.act_now(ctx, action);
    }

    fn act_now(&mut self, ctx: &Context, action: Action) {
        let near_project = |name: &str| Some(self.document.path.as_ref()?.with_file_name(name));
        match action {
            Action::New => {
                self.set_document(Document::default());
                self.status = Ok(String::new());
            }
            Action::OpenProject => self.tasks.pick(Purpose::OpenProject, None),
            Action::OpenImage(side) => self.tasks.pick(Purpose::OpenImage(side), None),
            Action::Save => match self.document.path.clone() {
                Some(path) => self.save_project(path),
                None => self.act_now(ctx, Action::SaveAs),
            },
            Action::SaveAs => {
                let path = self.document.path.clone().unwrap_or_else(|| "morph.mmph.json".into());
                self.tasks.pick(Purpose::SaveProject, Some(path));
            }
            Action::ExportImage => {
                self.tasks.pick(Purpose::ExportImage, near_project("morph.png").or(Some("morph.png".into())));
            }
            Action::ExportSequence => self.sequence_window = true,
            Action::Undo => self.document.undo(),
            Action::Redo => self.document.redo(),
            Action::RemovePoint => {
                if let Some((id, _)) = self.selected.take() {
                    self.document.remove_point(id);
                }
            }
            Action::ResetViews => self.views = Default::default(),
            Action::TogglePlay => self.playing = if self.playing.is_some() { None } else { Some(1.0) },
            Action::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn set_document(&mut self, document: Document) {
        self.document = document;
        self.sources = [None, None];
        self.loading = [None, None];
        self.views = Default::default();
        self.selected = None;
        self.playing = None;
        self.result = None;
        self.folded = false;
    }

    fn receive(&mut self, ctx: &Context) {
        while let Some(message) = self.tasks.next() {
            match message {
                Message::Picked(_, None) => {}
                Message::Picked(purpose, Some(path)) => self.picked(purpose, path),
                Message::Loaded(side, path, result) => {
                    // Another image may have been chosen in the meantime.
                    if self.loading[side as usize].as_ref() != Some(&path) {
                        continue;
                    }
                    self.loading[side as usize] = None;
                    match result {
                        Ok(mut picture) => {
                            let screen = std::mem::take(&mut picture.screen);
                            let texture = ctx.load_texture(format!("{side:?}"), screen, TextureOptions::LINEAR);
                            self.sources[side as usize] = Some(Source { picture, texture });
                            self.views[side as usize] = View::default();
                            self.document.set_image(side, path);
                        }
                        Err(e) => self.status = Err(e),
                    }
                }
                Message::Project(path, Ok(project)) => {
                    self.status = Ok(format!("Opened {}", path.display()));
                    self.set_document(Document::from_project(*project, path));
                    for side in [Side::A, Side::B] {
                        if let Some(image) = self.document.image(side).cloned() {
                            self.open_image(side, image);
                        }
                    }
                }
                Message::Exported(result) => {
                    self.export = None;
                    self.status =
                        result.map(|done| done.map_or("Export stopped".into(), |name| format!("Exported {name}")));
                }
                Message::Project(_, Err(e)) => self.status = Err(e),
            }
        }
        match self.previewer.newest() {
            Some(Ok(rendered)) if self.sources.iter().all(Option::is_some) => {
                self.folded = rendered.folded;
                match (rendered.picture, &mut self.result) {
                    (Frame::Cpu(image), Some(Shown::Cpu(texture))) => texture.set(image, TextureOptions::LINEAR),
                    (Frame::Cpu(image), _) => {
                        self.result = Some(Shown::Cpu(ctx.load_texture("result", image, TextureOptions::LINEAR)));
                    }
                    (Frame::Gpu(texture), _) => self.show_gpu(&texture),
                }
            }
            Some(Err(e)) => self.status = Err(e),
            _ => {}
        }
    }

    fn show_gpu(&mut self, texture: &wgpu::Texture) {
        let Some(gpu) = &self.gpu else { return };
        let view = texture.create_view(&Default::default());
        let mut renderer = gpu.renderer.write();
        let id = match self.gpu_texture {
            Some(id) => {
                renderer.update_egui_texture_from_wgpu_texture(&gpu.device, &view, wgpu::FilterMode::Linear, id);
                id
            }
            None => renderer.register_native_texture(&gpu.device, &view, wgpu::FilterMode::Linear),
        };
        self.gpu_texture = Some(id);
        self.result = Some(Shown::Gpu(id, [texture.width() as usize, texture.height() as usize]));
    }

    fn picked(&mut self, purpose: Purpose, path: PathBuf) {
        // The dialog asks before replacing the name it was given, not one completed here.
        let completed = |ok: bool, extension: &str| {
            if ok {
                return (path.clone(), false);
            }
            let mut name = path.clone().into_os_string();
            name.push(extension);
            let path = PathBuf::from(name);
            let exists = path.exists();
            (path, exists)
        };
        match purpose {
            Purpose::OpenImage(side) => self.open_image(side, path),
            Purpose::OpenProject => self.open_project(path),
            Purpose::SaveProject => match completed(has_extension(&path, "json"), ".mmph.json") {
                (path, true) => self.question = Some(Question::ReplaceProject(path)),
                (path, false) => self.save_project(path),
            },
            Purpose::ExportImage => match completed(Format::from_path(&path).is_some(), ".png") {
                (path, true) => self.question = Some(Question::ReplaceImage(path)),
                (path, false) => self.export_image(path),
            },
            Purpose::ExportSequence => {
                let sequence = Sequence { folder: path, frames: self.frames, format: self.format };
                if sequence.exists() {
                    self.question = Some(Question::ReplaceSequence(sequence));
                } else {
                    self.export_sequence(sequence);
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.document.is_modified() || self.export.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.question = Some(Question::Discard(Action::Quit));
            } else {
                self.quitting = true;
            }
        }
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).collect());
        if !dropped.is_empty() {
            self.open_files(dropped);
        }
        if self.question.is_none() && !self.sequence_window {
            self.shortcuts(&ctx);
        }

        Panel::top("menu").show(ui, |ui| self.menu(ui));
        Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        Panel::bottom("controls").show(ui, |ui| self.controls(ui));
        egui::CentralPanel::default().show(ui, |ui| self.canvases(ui));
        self.sequence_options(&ctx);
        self.ask(&ctx);

        self.play(&ctx);
        self.request_preview();
        if !ctx.input(|i| i.pointer.any_down()) {
            self.document.commit();
        }
        // Undo can take the selected point away.
        self.selected = self.selected.filter(|(id, _)| self.document.point(*id).is_some());
        let name = self.document.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let mark = if self.document.is_modified() { "*" } else { "" };
        let title = format!("{}{mark} - MetaMorphia", name.as_deref().unwrap_or("Untitled"));
        if ctx.input(|i| i.viewport().title.as_deref() != Some(title.as_str())) {
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        for (action, shortcut) in SHORTCUTS {
            if ctx.input_mut(|i| i.consume_shortcut(shortcut)) {
                self.act(ctx, *action);
            }
        }
        // Plain keys belong to whatever has the keyboard focus.
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            self.act(ctx, Action::RemovePoint);
        }
        if pressed(Key::Space) {
            self.act(ctx, Action::TogglePlay);
        }
        let mut step = DVec2::ZERO;
        for (key, direction) in [
            (Key::ArrowLeft, DVec2::NEG_X),
            (Key::ArrowRight, DVec2::X),
            (Key::ArrowUp, DVec2::NEG_Y),
            (Key::ArrowDown, DVec2::Y),
        ] {
            // Shift first: a shortcut without modifiers also accepts Shift.
            step += direction * 10.0 * ctx.input_mut(|i| i.count_and_consume_key(Modifiers::SHIFT, key)) as f64;
            step += direction * ctx.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, key)) as f64;
        }
        if step != DVec2::ZERO
            && let Some((id, side)) = self.selected
            && let Some(p) = self.document.point(id)
        {
            let at = if side == Side::A { p.a } else { p.b };
            self.move_point(id, side, at + step);
        }
    }

    fn move_point(&mut self, id: u32, side: Side, to: DVec2) {
        let Some(limits) = self.size(side).map(|(w, h)| DVec2::new(w as f64, h as f64)) else { return };
        if let Some(p) = self.document.point_mut(id) {
            *(if side == Side::A { &mut p.a } else { &mut p.b }) = to.clamp(DVec2::ZERO, limits);
        }
    }

    fn size(&self, side: Side) -> Option<(usize, usize)> {
        self.sources[side as usize].as_ref().map(|s| (s.picture.full.width(), s.picture.full.height()))
    }

    fn menu(&mut self, ui: &mut Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                self.item(ui, "New", Action::New);
                self.item(ui, "Open Project…", Action::OpenProject);
                ui.separator();
                self.item(ui, "Open Image A…", Action::OpenImage(Side::A));
                self.item(ui, "Open Image B…", Action::OpenImage(Side::B));
                ui.separator();
                self.item(ui, "Save", Action::Save);
                self.item(ui, "Save As…", Action::SaveAs);
                ui.separator();
                self.item(ui, "Export Image…", Action::ExportImage);
                self.item(ui, "Export Sequence…", Action::ExportSequence);
                ui.separator();
                self.item(ui, "Quit", Action::Quit);
            });
            ui.menu_button("Edit", |ui| {
                self.item(ui, "Undo", Action::Undo);
                self.item(ui, "Redo", Action::Redo);
                ui.separator();
                self.item(ui, "Remove Point", Action::RemovePoint);
            });
            ui.menu_button("View", |ui| {
                self.item(ui, "Show Whole Images", Action::ResetViews);
            });
        });
    }

    fn item(&mut self, ui: &mut Ui, label: &str, action: Action) {
        let mut button = egui::Button::new(label);
        if let Some((_, shortcut)) = SHORTCUTS.iter().find(|(a, _)| *a == action) {
            button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
        }
        if ui.add_enabled(self.can(action), button).clicked() {
            ui.close();
            self.act(&ui.ctx().clone(), action);
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let play = if self.playing.is_some() { "Pause" } else { "Play" };
            if ui.add_enabled(self.can(Action::TogglePlay), egui::Button::new(play)).clicked() {
                self.act(&ui.ctx().clone(), Action::TogglePlay);
            }
            ui.spacing_mut().slider_width = (ui.available_width() * 0.4).max(100.0);
            if ui.add(slider(&mut self.t, 1.0).text("Shape").fixed_decimals(3)).changed() {
                self.playing = None;
            }
            let mut linked = self.t_blend.is_none();
            if ui.checkbox(&mut linked, "Link colour").changed() {
                self.t_blend = if linked { None } else { Some(self.t) };
            }
            if let Some(blend) = &mut self.t_blend {
                ui.spacing_mut().slider_width = 150.0;
                ui.add(slider(blend, 1.0).text("Colour").fixed_decimals(3));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut spec: MorphSpec = self.document.spec().clone();
            ui.spacing_mut().slider_width = 120.0;
            ui.add(slider(&mut spec.lambda, 10.0).logarithmic(true).smallest_positive(0.001).text("Smoothing"))
                .on_hover_text("0 passes exactly through the points; more bends the images less");
            choice(
                ui,
                "Keep in place",
                &mut spec.pin,
                &[(PinMode::Edges, "Edges"), (PinMode::Corners, "Corners"), (PinMode::None, "Nothing")],
            );
            choice(ui, "Fit B", &mut spec.fit, &[(FitMode::Fill, "Fill"), (FitMode::Fit, "Fit")]);
            choice(
                ui,
                "Outside the image",
                &mut spec.edge,
                &[(EdgeMode::Clamp, "Repeat edge"), (EdgeMode::Transparent, "Transparent")],
            );
            if let Some((id, _)) = self.selected {
                ui.separator();
                ui.label(format!("Point {}", u64::from(id) + 1));
                if let Some(p) = spec.pairs.iter_mut().find(|p| p.id == id) {
                    ui.checkbox(&mut p.enabled, "Enabled");
                }
                if ui.button("Remove").clicked() {
                    spec.pairs.retain(|p| p.id != id);
                }
            }
            if spec != *self.document.spec() {
                *self.document.spec_mut() = spec;
            }
        });
        ui.add_space(2.0);
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if let Some(export) = &self.export {
                let done = export.done.load(Ordering::Relaxed);
                ui.add(
                    egui::ProgressBar::new(done as f32 / export.total as f32)
                        .desired_width(160.0)
                        .text(format!("{done} / {}", export.total)),
                );
                if export.total > 1 && ui.button("Stop").clicked() {
                    export.stop.store(true, Ordering::Relaxed);
                }
            }
            match &self.status {
                Ok(text) => ui.label(text),
                Err(text) => ui.colored_label(ui.visuals().error_fg_color, format!("Error: {text}")),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(format!("{} points", self.document.spec().pairs.len()));
                if self.folded {
                    ui.colored_label(ui.visuals().warn_fg_color, "The points fold the image over itself")
                        .on_hover_text(
                            "Points that cross each other's path cause this. Move or disable one, or raise Smoothing.",
                        );
                }
            });
        });
    }

    fn canvases(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let gap = 6.0;
        let width = (area.width() - 2.0 * gap) / 3.0;
        for column in 0..3 {
            let left = area.left() + column as f32 * (width + gap);
            let rect = Rect::from_min_size(egui::pos2(left, area.top()), vec2(width, area.height()));
            ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(column), |ui| match column {
                0 => self.source(ui, Side::A),
                1 => self.result(ui),
                _ => self.source(ui, Side::B),
            });
        }
    }

    fn source(&mut self, ui: &mut Ui, side: Side) {
        ui.horizontal(|ui| {
            ui.strong(format!("Image {side:?}"));
            if let Some(name) = self.document.image(side).and_then(|p| p.file_name()) {
                ui.add(egui::Label::new(name.to_string_lossy()).truncate());
            }
        });
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 2.0, Color32::from_gray(24));
        let Some(source) = &self.sources[side as usize] else {
            let loading = self.loading[side as usize].is_some();
            ui.scope_builder(
                UiBuilder::new().max_rect(rect).layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                |ui| {
                    if loading {
                        ui.spinner();
                    } else {
                        let text = RichText::new(format!("Open image {side:?}…")).color(Color32::from_gray(200));
                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                            self.act(&ui.ctx().clone(), Action::OpenImage(side));
                        }
                    }
                },
            );
            return;
        };
        let full = &source.picture.full;
        let texture = (source.texture.id(), (full.width(), full.height()));
        let selected = self.selected.map(|s| s.0);
        let events =
            canvas::show(ui, rect, side, &mut self.views[side as usize], texture, self.document.spec(), selected);
        for event in events {
            match event {
                Event::Select(id) => self.selected = Some((id, side)),
                Event::Move(id, to) => self.move_point(id, side, to),
                Event::Remove(id) => self.document.remove_point(id),
                Event::Add(at) => self.add_point(side, at),
            }
        }
    }

    /// Adds a point on one side and places its partner where the other points suggest.
    fn add_point(&mut self, side: Side, at: DVec2) {
        let (Some(a), Some(b)) = (self.size(Side::A), self.size(Side::B)) else {
            self.status = Ok("Open both images before placing points".into());
            return;
        };
        let (w, h) = if side == Side::A { b } else { a };
        let limits = DVec2::new(w as f64, h as f64);
        let partner =
            counterpart(self.document.spec(), a, b, side, at).unwrap_or(limits / 2.0).clamp(DVec2::ZERO, limits);
        let id =
            if side == Side::A { self.document.add_point(at, partner) } else { self.document.add_point(partner, at) };
        self.selected = Some((id, side));
    }

    fn result(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| ui.strong("Morph"));
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 2.0, Color32::from_gray(24));
        let (id, [w, h]) = match &self.result {
            Some(Shown::Cpu(texture)) => (texture.id(), texture.resolution()),
            Some(Shown::Gpu(id, size)) => (*id, *size),
            None => return,
        };
        canvas::show_fitted(ui, rect, id, vec2(w as f32, h as f32));
    }

    fn play(&mut self, ctx: &Context) {
        if let Some(direction) = self.playing {
            // A long pause between frames shouldn't make the shape jump.
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            self.t = (self.t + direction * dt / SECONDS_PER_PASS).clamp(0.0, 1.0);
            if self.t == 0.0 {
                self.playing = Some(1.0);
            } else if self.t == 1.0 {
                self.playing = Some(-1.0);
            }
            ctx.request_repaint();
        }
    }

    fn request_preview(&mut self) {
        if let [Some(a), Some(b)] = &self.sources {
            let spec = self.document.spec().scaled(a.picture.proxy_scale(), b.picture.proxy_scale());
            self.previewer.request(Request {
                a: a.picture.proxy.clone(),
                b: b.picture.proxy.clone(),
                spec,
                t_warp: self.t,
                t_blend: self.t_blend.unwrap_or(self.t),
            });
        }
    }

    fn sequence_options(&mut self, ctx: &Context) {
        if !self.sequence_window {
            return;
        }
        let response = Modal::new(egui::Id::unique("sequence")).show(ctx, |ui| {
            ui.heading("Export Sequence");
            ui.add(
                Slider::new(&mut self.frames, 2..=1000)
                    .logarithmic(true)
                    .clamping(SliderClamping::Never)
                    .text("Frames"),
            );
            self.frames = self.frames.clamp(2, 100_000);
            choice(
                ui,
                "Format",
                &mut self.format,
                &[(Format::Png16, "PNG, 16 bit"), (Format::Tiff16, "TIFF, 16 bit"), (Format::Exr, "EXR, 32-bit float")],
            );
            ui.label("Shape and colour go together from image A to image B.");
            ui.horizontal(|ui| {
                if ui.button("Choose Folder…").clicked() {
                    self.tasks.pick(Purpose::ExportSequence, None);
                    self.sequence_window = false;
                }
                if ui.button("Cancel").clicked() {
                    self.sequence_window = false;
                }
            });
        });
        if response.should_close() {
            self.sequence_window = false;
        }
    }

    fn ask(&mut self, ctx: &Context) {
        let Some(question) = self.question.clone() else { return };
        let (text, yes) = match &question {
            Question::Discard(Action::Quit) if !self.document.is_modified() => {
                ("An export is still running.".into(), "Quit Anyway")
            }
            Question::Discard(_) | Question::DiscardForProject(_) => {
                ("The project has changes that aren't saved.".into(), "Discard Changes")
            }
            Question::ReplaceProject(path) | Question::ReplaceImage(path) => {
                (format!("{} already exists.", path.display()), "Replace")
            }
            Question::ReplaceSequence(s) => {
                (format!("{} already has frames with these names.", s.folder.display()), "Replace")
            }
        };
        let response = Modal::new(egui::Id::unique("question")).show(ctx, |ui| {
            ui.label(text);
            ui.horizontal(|ui| (ui.button(yes).clicked(), ui.button("Cancel").clicked())).inner
        });
        let (confirmed, cancelled) = response.inner;
        if confirmed {
            self.question = None;
            match question {
                Question::Discard(action) => self.act_now(ctx, action),
                Question::DiscardForProject(path) => self.tasks.load_project(path),
                Question::ReplaceProject(path) => self.save_project(path),
                Question::ReplaceImage(path) => self.export_image(path),
                Question::ReplaceSequence(sequence) => self.export_sequence(sequence),
            }
        } else if cancelled || response.should_close() {
            self.question = None;
        }
    }

    /// The preview on screen, for tests.
    pub fn result_size(&self) -> Option<[usize; 2]> {
        self.result.as_ref().map(|shown| match shown {
            Shown::Cpu(texture) => texture.resolution(),
            Shown::Gpu(_, size) => *size,
        })
    }

    /// Whether the preview on screen came from the GPU.
    pub fn is_on_gpu(&self) -> bool {
        matches!(self.result, Some(Shown::Gpu(..)))
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

/// A slider from 0 that leaves the value alone until the user moves it. By default egui rounds and
/// limits it in every frame.
fn slider<T: egui::emath::Numeric>(value: &mut T, max: f64) -> Slider<'_> {
    Slider::new(value, T::from_f64(0.0)..=T::from_f64(max)).clamping(SliderClamping::Edits)
}

fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    let current = options.iter().find(|(v, _)| v == value).map_or("", |(_, name)| name);
    ui.horizontal(|ui| {
        let name = ui.label(label);
        let combo = ComboBox::from_id_salt(label).selected_text(current).show_ui(ui, |ui| {
            for (option, name) in options {
                ui.selectable_value(value, *option, *name);
            }
        });
        combo.response.labelled_by(name.id);
    });
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// The more specific shortcuts come first: `Ctrl+Z` would also accept `Ctrl+Shift+Z`.
const SHORTCUTS: &[(Action, KeyboardShortcut)] = &[
    (Action::Redo, KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z)),
    (Action::Redo, KeyboardShortcut::new(Modifiers::COMMAND, Key::Y)),
    (Action::Undo, KeyboardShortcut::new(Modifiers::COMMAND, Key::Z)),
    (Action::SaveAs, KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::S)),
    (Action::Save, KeyboardShortcut::new(Modifiers::COMMAND, Key::S)),
    (Action::OpenProject, KeyboardShortcut::new(Modifiers::COMMAND, Key::O)),
    (Action::New, KeyboardShortcut::new(Modifiers::COMMAND, Key::N)),
    (Action::ExportImage, KeyboardShortcut::new(Modifiers::COMMAND, Key::E)),
    (Action::ExportSequence, KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::E)),
    (Action::Quit, KeyboardShortcut::new(Modifiers::COMMAND, Key::Q)),
];
