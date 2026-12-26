use std::{collections::VecDeque, panic::resume_unwind, path::PathBuf};

use metamorphia_core::{Filter, Image, Lattice, MorphSpec, MorphWarps};

use crate::{Error, Format, save};

/// Evenly spaced frames from image A (first) to image B (last).
#[derive(Clone, Debug)]
pub struct Sequence {
    pub folder: PathBuf,
    /// At least 2.
    pub frames: u32,
    pub format: Format,
}

/// A frame that was just written.
#[derive(Clone, Debug)]
pub struct Frame {
    pub index: u32,
    pub t: f32,
    pub path: PathBuf,
    /// Lattice cells where the warps fold over.
    pub folded_cells: usize,
}

impl Sequence {
    pub fn path(&self, index: u32) -> PathBuf {
        self.folder.join(format!("frame.{:04}.{}", index + 1, self.format.extension()))
    }

    /// Whether exporting would replace a file.
    pub fn exists(&self) -> bool {
        (0..self.frames.max(2)).any(|i| self.path(i).exists())
    }

    /// Renders the frames one by one and writes several at a time, because writing takes longer and
    /// uses one thread. `progress` runs after each, in order, and returns whether to go on; frames
    /// already on their way are still written. The result is whether all were wanted.
    pub fn export(
        &self,
        a: &Image,
        b: &Image,
        spec: &MorphSpec,
        mut progress: impl FnMut(Frame) -> bool,
    ) -> Result<bool, Error> {
        std::fs::create_dir_all(&self.folder)
            .map_err(|source| Error::File { path: self.folder.display().to_string(), source })?;
        let last = self.frames.max(2) - 1;
        let sizes = [a, b].map(|i| (i.width(), i.height()));
        let render = |index| {
            let t = index as f32 / last as f32;
            let warps = MorphWarps::new(spec, sizes[0], sizes[1], t, Lattice::DEFAULT_STEP)?;
            let folded_cells = warps.folds().iter().map(|f| f.folded_cells).sum();
            let image = warps.render(a, b, t, Filter::Bicubic, spec.edge)?;
            Ok::<_, Error>((image, Frame { index, t, path: self.path(index), folded_cells }))
        };
        let writers = writers(a.width() * a.height());
        std::thread::scope(|scope| {
            let mut writing = VecDeque::new();
            for index in 0..=last {
                let (image, frame) = render(index)?;
                writing.push_back(scope.spawn(move || save(&frame.path, &image).map(|()| frame)));
                while writing.len() >= writers || (index == last && !writing.is_empty()) {
                    let Some(oldest) = writing.pop_front() else { break };
                    let frame = oldest.join().unwrap_or_else(|panic| resume_unwind(panic))?;
                    let written = frame.index;
                    if !progress(frame) && written < last {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        })
    }
}

/// How many frames to write at a time: one per thread, within about 2 GiB of memory.
fn writers(pixels: usize) -> usize {
    // A frame of floats, its copy in the file's samples and the compressed file.
    let bytes = pixels.saturating_mul(40).max(1);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    ((2 << 30) / bytes).clamp(1, threads.min(8))
}
