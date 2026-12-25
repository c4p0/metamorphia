use std::path::{Path, PathBuf};

use metamorphia_core::MorphSpec;
use serde::{Deserialize, Serialize};

use crate::Error;

pub const SCHEMA_VERSION: u32 = 1;

/// A `.mmph.json` file: the control points, their options and optionally the two images.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub schema_version: u32,
    /// Relative paths are relative to the project file.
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
        serde_json::from_str(&text).map_err(json)
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let name = || path.display().to_string();
        let text = serde_json::to_string_pretty(self).map_err(|source| Error::Json { path: name(), source })?;
        std::fs::write(path, text + "\n").map_err(|source| Error::File { path: name(), source })
    }
}
