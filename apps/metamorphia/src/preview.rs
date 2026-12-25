//! Renders previews on a thread of its own, always the newest request.

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use eframe::egui;
use metamorphia_core::{Image, Lattice, MorphParams, MorphSpec, MorphWarps, render};

use crate::picture::to_screen;

#[derive(Clone)]
pub struct Request {
    pub a: Arc<Image>,
    pub b: Arc<Image>,
    /// In the pixels of `a` and `b`.
    pub spec: MorphSpec,
    pub t_warp: f32,
    pub t_blend: f32,
}

impl PartialEq for Request {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.a, &other.a)
            && Arc::ptr_eq(&self.b, &other.b)
            && self.spec == other.spec
            && (self.t_warp, self.t_blend) == (other.t_warp, other.t_blend)
    }
}

pub struct Rendered {
    pub image: egui::ColorImage,
    /// Whether the points turn a part of an image over.
    pub folded: bool,
}

pub struct Previewer {
    requests: Sender<Request>,
    results: Receiver<Result<Rendered, String>>,
    last: Option<Request>,
}

impl Previewer {
    pub fn new(ctx: &egui::Context) -> Self {
        let (requests, inbox) = channel::<Request>();
        let (outbox, results) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            while let Ok(mut request) = inbox.recv() {
                while let Ok(newer) = inbox.try_recv() {
                    request = newer;
                }
                if outbox.send(run(&request)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { requests, results, last: None }
    }

    /// Asks for a preview unless it's the one asked for last.
    pub fn request(&mut self, request: Request) {
        if self.last.as_ref() != Some(&request) {
            // The thread only ends with this struct.
            let _ = self.requests.send(request.clone());
            self.last = Some(request);
        }
    }

    pub fn newest(&self) -> Option<Result<Rendered, String>> {
        self.results.try_iter().last()
    }
}

fn run(r: &Request) -> Result<Rendered, String> {
    let step = Lattice::PREVIEW_STEP;
    let params = MorphParams { t_blend: r.t_blend, lattice_step: step, ..MorphParams::linked(r.t_warp) };
    let sizes = [&r.a, &r.b].map(|i| (i.width(), i.height()));
    let warps = MorphWarps::new(&r.spec, sizes[0], sizes[1], r.t_warp, step).map_err(|e| e.to_string())?;
    let image = render(&r.a, &r.b, &r.spec, params).map_err(|e| e.to_string())?;
    Ok(Rendered { image: to_screen(&image), folded: warps.folds().iter().any(|f| f.folded_cells > 0) })
}
