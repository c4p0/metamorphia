use std::path::PathBuf;

use metamorphia_core::{Filter, Image, MorphParams, MorphSpec, MorphWarps, render};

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

    /// Renders and writes the frames. `progress` runs after each and returns whether to go on;
    /// the result is whether all frames were written.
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
        for index in 0..=last {
            let t = index as f32 / last as f32;
            let params = MorphParams { filter: Filter::Bicubic, ..MorphParams::linked(t) };
            let warps =
                MorphWarps::new(spec, (a.width(), a.height()), (b.width(), b.height()), t, params.lattice_step)?;
            let folded_cells = warps.folds().iter().map(|f| f.folded_cells).sum();
            let path = self.path(index);
            save(&path, &render(a, b, spec, params)?)?;
            if !progress(Frame { index, t, path, folded_cells }) && index < last {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
