use std::{
    collections::HashSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use metamorphia_core::MorphSpec;
use serde::{Deserialize, Serialize};

use crate::Error;

pub const SCHEMA_VERSION: u32 = 1;

/// A `.mmph.json` file: the control points, their options and optionally the two images.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub schema_version: u32,
    /// Relative paths are relative to the project file; [`Project::load`] makes them absolute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_a: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_b: Option<PathBuf>,
    pub spec: MorphSpec,
}

impl Project {
    pub fn new(spec: MorphSpec) -> Self {
        Self { schema_version: SCHEMA_VERSION, image_a: None, image_b: None, spec }
    }

    pub fn load(path: &Path) -> Result<Self, Error> {
        let name = || path.display().to_string();
        let json = |source| Error::Json { path: name(), source };
        let text = std::fs::read_to_string(path).map_err(|source| Error::File { path: name(), source })?;
        // The version comes first: a newer file may not fit today's structure at all.
        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }
        let found = serde_json::from_str::<Header>(&text).map_err(json)?.schema_version;
        if found > SCHEMA_VERSION {
            return Err(Error::Version { path: name(), found });
        }
        let mut project: Self = serde_json::from_str(&text).map_err(json)?;
        // Editors find points by their number, so a repeated one gets the lowest that is free.
        let mut used: HashSet<u32> = project.spec.pairs.iter().map(|p| p.id).collect();
        let (mut seen, mut next) = (HashSet::new(), 0);
        for pair in &mut project.spec.pairs {
            if !seen.insert(pair.id) {
                while !used.insert(next) {
                    next += 1;
                }
                pair.id = next;
                seen.insert(next);
            }
        }
        let folder = path.parent().unwrap_or(Path::new(""));
        for image in [&mut project.image_a, &mut project.image_b].into_iter().flatten() {
            *image = folder.join(&*image);
        }
        Ok(project)
    }

    /// Images next to the project or below it are stored as relative paths, so the folder can move.
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let name = || path.display().to_string();
        let mut stored = self.clone();
        let folder = path.parent().unwrap_or(Path::new(""));
        for image in [&mut stored.image_a, &mut stored.image_b].into_iter().flatten() {
            if !folder.as_os_str().is_empty()
                && let Ok(relative) = image.strip_prefix(folder)
            {
                // Every system reads `/`, only Windows reads `\`.
                *image = relative.iter().collect::<Vec<_>>().join(OsStr::new("/")).into();
            }
        }
        let text = serde_json::to_string_pretty(&stored).map_err(|source| Error::Json { path: name(), source })?;
        // Through a second file, so that a failed write can't destroy the project.
        let mut partial = path.as_os_str().to_owned();
        partial.push(".part");
        std::fs::write(&partial, text + "\n").and_then(|()| std::fs::rename(&partial, path)).map_err(|source| {
            let _ = std::fs::remove_file(&partial);
            Error::File { path: name(), source }
        })
    }
}
