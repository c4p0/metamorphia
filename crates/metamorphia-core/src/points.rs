use glam::DVec2;

/// One feature marked in both images, in each image's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PointPair {
    pub id: u32,
    pub a: DVec2,
    pub b: DVec2,
    #[cfg_attr(feature = "serde", serde(default = "yes"))]
    pub enabled: bool,
}

/// How image B is placed on the canvas, which has the size of image A.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum FitMode {
    /// Keep proportions and cover the whole canvas, cropping B if needed.
    #[default]
    Fill,
    /// Keep proportions and show all of B.
    Fit,
}

/// What a sample outside an image returns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum EdgeMode {
    /// The nearest edge pixel.
    #[default]
    Clamp,
    Transparent,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(default))]
pub struct MorphSpec {
    pub pairs: Vec<PointPair>,
    /// Smoothing: 0 passes exactly through the points, larger values bend less.
    pub lambda: f64,
    /// Keeps the canvas corners in place.
    pub pin_corners: bool,
    pub fit: FitMode,
    pub edge: EdgeMode,
}

impl Default for MorphSpec {
    fn default() -> Self {
        Self { pairs: Vec::new(), lambda: 0.0, pin_corners: true, fit: FitMode::default(), edge: EdgeMode::default() }
    }
}

#[cfg(feature = "serde")]
fn yes() -> bool {
    true
}

/// Uniform scale and offset that places image B on the canvas.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    scale: f64,
    offset: DVec2,
}

impl Placement {
    pub fn new(canvas: DVec2, image: DVec2, fit: FitMode) -> Self {
        let ratio = canvas / image;
        let scale = match fit {
            FitMode::Fill => ratio.max_element(),
            FitMode::Fit => ratio.min_element(),
        };
        Self { scale, offset: (canvas - image * scale) * 0.5 }
    }

    pub fn to_canvas(self, p: DVec2) -> DVec2 {
        p * self.scale + self.offset
    }

    pub fn to_image(self, p: DVec2) -> DVec2 {
        (p - self.offset) / self.scale
    }
}
