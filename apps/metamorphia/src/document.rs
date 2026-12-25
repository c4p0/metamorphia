use std::path::PathBuf;

use metamorphia_core::{DVec2, MorphSpec, PointPair, Side};
use metamorphia_io::Project;

/// The open project with its undo history.
#[derive(Default)]
pub struct Document {
    spec: MorphSpec,
    images: [Option<PathBuf>; 2],
    pub path: Option<PathBuf>,
    undo: Vec<MorphSpec>,
    redo: Vec<MorphSpec>,
    /// The state before the edit in progress.
    before: Option<MorphSpec>,
    saved: (MorphSpec, [Option<PathBuf>; 2]),
}

const MAX_UNDO: usize = 500;

impl Document {
    pub fn from_project(project: Project, path: PathBuf) -> Self {
        let images = [project.image_a, project.image_b];
        Self {
            saved: (project.spec.clone(), images.clone()),
            spec: project.spec,
            images,
            path: Some(path),
            ..Self::default()
        }
    }

    pub fn to_project(&self) -> Project {
        let [image_a, image_b] = self.images.clone();
        Project { image_a, image_b, ..Project::new(self.spec.clone()) }
    }

    pub fn spec(&self) -> &MorphSpec {
        &self.spec
    }

    /// Changes until the next [`commit`](Self::commit) are one undo step.
    pub fn spec_mut(&mut self) -> &mut MorphSpec {
        self.before.get_or_insert_with(|| self.spec.clone());
        &mut self.spec
    }

    /// Ends the edit in progress, if there is one.
    pub fn commit(&mut self) {
        if let Some(before) = self.before.take().filter(|b| *b != self.spec) {
            self.undo.push(before);
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.commit();
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.spec, previous));
        }
    }

    pub fn redo(&mut self) {
        self.commit();
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.spec, next));
        }
    }

    pub fn image(&self, side: Side) -> Option<&PathBuf> {
        self.images[side as usize].as_ref()
    }

    pub fn set_image(&mut self, side: Side, path: PathBuf) {
        self.images[side as usize] = Some(path);
    }

    pub fn is_modified(&self) -> bool {
        self.saved.0 != self.spec || self.saved.1 != self.images
    }

    /// Records that `project` is what the file at `path` now holds.
    pub fn mark_saved(&mut self, project: Project, path: PathBuf) {
        self.saved = (project.spec, [project.image_a, project.image_b]);
        self.path = Some(path);
    }

    pub fn point(&self, id: u32) -> Option<&PointPair> {
        self.spec.pairs.iter().find(|p| p.id == id)
    }

    pub fn point_mut(&mut self, id: u32) -> Option<&mut PointPair> {
        self.point(id)?;
        self.spec_mut().pairs.iter_mut().find(|p| p.id == id)
    }

    pub fn add_point(&mut self, a: DVec2, b: DVec2) -> u32 {
        // The lowest free number: numbers on screen stay small.
        let id = (0..).find(|id| self.point(*id).is_none()).unwrap_or_default();
        self.spec_mut().pairs.push(PointPair { id, a, b, enabled: true });
        id
    }

    pub fn remove_point(&mut self, id: u32) {
        if self.point(id).is_some() {
            self.spec_mut().pairs.retain(|p| p.id != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_undo_step() {
        let mut d = Document::default();
        let id = d.add_point(DVec2::ZERO, DVec2::ZERO);
        d.commit();
        for x in 1..20 {
            d.point_mut(id).unwrap().a.x = f64::from(x);
        }
        d.commit();
        d.commit();
        d.undo();
        assert_eq!(d.point(id).unwrap().a.x, 0.0);
        d.redo();
        assert_eq!(d.point(id).unwrap().a.x, 19.0);
        d.undo();
        d.undo();
        assert!(d.spec().pairs.is_empty() && !d.can_undo() && !d.is_modified());
        d.add_point(DVec2::ONE, DVec2::ONE);
        d.commit();
        assert!(!d.can_redo() && d.is_modified());
    }

    #[test]
    fn an_edit_without_effect_leaves_no_undo_step() {
        let mut d = Document::default();
        d.spec_mut().lambda = 0.0;
        d.commit();
        assert!(!d.can_undo());
    }
}
