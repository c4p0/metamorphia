//! Renders previews on a thread of its own, always the newest request.

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use eframe::{egui, egui_wgpu::RenderState};
use metamorphia_core::{Filter, Image, Lattice, MorphParams, MorphSpec, MorphWarps, render};
use metamorphia_gpu::{GpuError, GpuImage, GpuParams, GpuRenderer};

use crate::{picture::to_screen, tasks::caught};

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
    pub picture: Frame,
    /// Whether the points turn a part of an image over.
    pub folded: bool,
}

pub enum Frame {
    Cpu(egui::ColorImage),
    /// A texture on the interface's own device, ready to show.
    Gpu(wgpu::Texture),
}

pub struct Previewer {
    requests: Sender<Request>,
    results: Receiver<Result<Rendered, String>>,
    last: Option<Request>,
}

impl Previewer {
    pub fn new(ctx: &egui::Context, gpu: Option<&RenderState>) -> Self {
        let (requests, inbox) = channel::<Request>();
        let (outbox, results) = channel();
        let ctx = ctx.clone();
        let mut gpu =
            gpu.map(|g| Gpu { renderer: GpuRenderer::new(g.device.clone(), g.queue.clone()), uploads: [None, None] });
        thread::spawn(move || {
            while let Ok(mut request) = inbox.recv() {
                while let Ok(newer) = inbox.try_recv() {
                    request = newer;
                }
                if outbox.send(caught(|| run(&request, gpu.as_mut()))).is_err() {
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

struct Gpu {
    renderer: GpuRenderer,
    /// The images on the GPU, with what they were made from.
    uploads: [Option<(Arc<Image>, GpuImage)>; 2],
}

impl Gpu {
    fn render(&mut self, r: &Request, warps: &MorphWarps) -> Result<wgpu::Texture, GpuError> {
        for (slot, image) in self.uploads.iter_mut().zip([&r.a, &r.b]) {
            if !slot.as_ref().is_some_and(|(from, _)| Arc::ptr_eq(from, image)) {
                *slot = None;
                *slot = Some((image.clone(), self.renderer.upload(image)?));
            }
        }
        let [Some((_, a)), Some((_, b))] = &self.uploads else { unreachable!("both were just uploaded") };
        let params = GpuParams { t_blend: r.t_blend, filter: Filter::Bilinear, edge: r.spec.edge };
        self.renderer.render_to_screen(a, b, warps, params)
    }
}

fn run(r: &Request, gpu: Option<&mut Gpu>) -> Result<Rendered, String> {
    let step = Lattice::PREVIEW_STEP;
    let sizes = [&r.a, &r.b].map(|i| (i.width(), i.height()));
    let warps = MorphWarps::new(&r.spec, sizes[0], sizes[1], r.t_warp, step).map_err(|e| e.to_string())?;
    let folded = warps.folds().iter().any(|f| f.folded_cells > 0);
    // What the GPU can't do, the CPU does.
    if let Some(texture) = gpu.and_then(|g| g.render(r, &warps).ok()) {
        return Ok(Rendered { picture: Frame::Gpu(texture), folded });
    }
    let params = MorphParams { t_blend: r.t_blend, lattice_step: step, ..MorphParams::linked(r.t_warp) };
    let image = render(&r.a, &r.b, &r.spec, params).map_err(|e| e.to_string())?;
    Ok(Rendered { picture: Frame::Cpu(to_screen(&image)), folded })
}
