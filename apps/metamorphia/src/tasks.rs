//! Work off the interface thread: file dialogs, loading and exporting.

use std::{
    future::Future,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use eframe::egui;
use metamorphia_core::{Filter, Image, MorphParams, MorphSpec, Side, render};
use metamorphia_io::{Project, Sequence, load, save};
use rfd::{AsyncFileDialog, FileHandle};

use crate::picture::Picture;

/// What a file dialog was opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    OpenImage(Side),
    OpenProject,
    SaveProject,
    ExportImage,
    ExportSequence,
}

pub enum Message {
    /// `None` when the dialog was cancelled.
    Picked(Purpose, Option<PathBuf>),
    Loaded(Side, PathBuf, Result<Box<Picture>, String>),
    Project(PathBuf, Result<Box<Project>, String>),
    /// What was exported, or `None` when it was stopped.
    Exported(Result<Option<String>, String>),
}

pub struct Tasks {
    ctx: egui::Context,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    proxy_side: usize,
}

/// An export in progress.
pub struct Export {
    pub total: u32,
    pub done: Arc<AtomicU32>,
    pub stop: Arc<AtomicBool>,
}

impl Tasks {
    pub fn new(ctx: &egui::Context, proxy_side: usize) -> Self {
        let (sender, receiver) = channel();
        Self { ctx: ctx.clone(), sender, receiver, proxy_side }
    }

    pub fn next(&self) -> Option<Message> {
        self.receiver.try_recv().ok()
    }

    fn spawn(&self, work: impl FnOnce() -> Message + Send + 'static) {
        let (ctx, sender) = (self.ctx.clone(), self.sender.clone());
        thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
    }

    /// Opens the system's file dialog without blocking the window.
    pub fn pick(&self, purpose: Purpose, suggestion: Option<PathBuf>) {
        let mut dialog = AsyncFileDialog::new();
        if let Some(path) = suggestion {
            if let Some(folder) = path.parent().filter(|p| p.is_dir()) {
                dialog = dialog.set_directory(folder);
            }
            if let Some(name) = path.file_name() {
                dialog = dialog.set_file_name(name.to_string_lossy());
            }
        }
        let images = &["png", "jpg", "jpeg", "tif", "tiff", "exr"];
        // The dialog itself has to be made on this thread; only the waiting moves to another.
        match purpose {
            Purpose::OpenImage(_) => self.wait(purpose, dialog.add_filter("Images", images).pick_file()),
            Purpose::OpenProject => {
                self.wait(purpose, dialog.add_filter("MetaMorphia projects", &["json"]).pick_file())
            }
            Purpose::SaveProject => {
                self.wait(purpose, dialog.add_filter("MetaMorphia projects", &["json"]).save_file())
            }
            Purpose::ExportImage => self.wait(purpose, dialog.add_filter("Images", &["png", "tif", "exr"]).save_file()),
            Purpose::ExportSequence => self.wait(purpose, dialog.pick_folder()),
        }
    }

    fn wait(&self, purpose: Purpose, answer: impl Future<Output = Option<FileHandle>> + Send + 'static) {
        self.spawn(move || Message::Picked(purpose, pollster::block_on(answer).map(|f| f.path().to_owned())));
    }

    pub fn load_image(&self, side: Side, path: PathBuf) {
        let proxy_side = self.proxy_side;
        let max_side = self.ctx.input(|i| i.max_texture_side);
        self.spawn(move || {
            let picture =
                load(&path).map(|i| Box::new(Picture::new(i, proxy_side, max_side))).map_err(|e| e.to_string());
            Message::Loaded(side, path, picture)
        });
    }

    pub fn load_project(&self, path: PathBuf) {
        self.spawn(move || {
            let project = Project::load(&path).map(Box::new).map_err(|e| e.to_string());
            Message::Project(path, project)
        });
    }

    pub fn export_image(
        &self,
        a: Arc<Image>,
        b: Arc<Image>,
        spec: MorphSpec,
        t_warp: f32,
        t_blend: f32,
        path: PathBuf,
    ) -> Export {
        self.spawn(move || {
            let params = MorphParams { t_blend, filter: Filter::Bicubic, ..MorphParams::linked(t_warp) };
            let result = render(&a, &b, &spec, params)
                .map_err(|e| e.to_string())
                .and_then(|image| save(&path, &image).map_err(|e| e.to_string()));
            Message::Exported(result.map(|()| Some(path.display().to_string())))
        });
        Export { total: 1, done: Arc::default(), stop: Arc::default() }
    }

    pub fn export_sequence(&self, a: Arc<Image>, b: Arc<Image>, spec: MorphSpec, sequence: Sequence) -> Export {
        let export = Export { total: sequence.frames, done: Arc::default(), stop: Arc::default() };
        let (done, stop, ctx) = (export.done.clone(), export.stop.clone(), self.ctx.clone());
        self.spawn(move || {
            let result = sequence.export(&a, &b, &spec, |frame| {
                done.store(frame.index + 1, Ordering::Relaxed);
                ctx.request_repaint();
                !stop.load(Ordering::Relaxed)
            });
            let name = format!("{} frames in {}", sequence.frames, sequence.folder.display());
            Message::Exported(result.map(|finished| finished.then_some(name)).map_err(|e| e.to_string()))
        });
        export
    }
}
