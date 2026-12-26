use glam::DVec2;

use crate::{
    Image, Lattice, WarpField,
    field::FoldReport,
    points::{EdgeMode, MorphSpec, Placement, Side},
    sample::{Filter, sample},
    tps::ThinPlateSpline,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MorphParams {
    /// Shape: 0 is A's, 1 is B's.
    pub t_warp: f32,
    /// Colour: 0 is A's, 1 is B's.
    pub t_blend: f32,
    pub filter: Filter,
    /// Cell size of the warp lattice in pixels, see [`Lattice::DEFAULT_STEP`].
    pub lattice_step: usize,
}

impl MorphParams {
    /// Shape and colour at the same position.
    pub fn linked(t: f32) -> Self {
        Self { t_warp: t, t_blend: t, filter: Filter::default(), lattice_step: Lattice::DEFAULT_STEP }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MorphError {
    #[error("the morph position must be between 0 and 1")]
    Position,
    #[error("the control points can't be solved: check for non-finite values or a negative smoothing")]
    Unsolvable,
}

/// The two fields of one morph position, on the canvas (image A's size).
#[derive(Clone, Debug)]
pub struct MorphWarps {
    to_a: Lattice,
    /// Straight to image B's own pixels.
    to_b: Lattice,
}

impl MorphWarps {
    pub fn new(
        spec: &MorphSpec,
        size_a: (usize, usize),
        size_b: (usize, usize),
        t_warp: f32,
        step: usize,
    ) -> Result<Self, MorphError> {
        if !(0.0..=1.0).contains(&t_warp) {
            return Err(MorphError::Position);
        }
        let (a, b, placement) = canvas_points(spec, size_a, size_b);
        let shape: Vec<DVec2> = a.iter().zip(&b).map(|(a, b)| a.lerp(*b, f64::from(t_warp))).collect();
        let splines = ThinPlateSpline::fit(&shape, [&a, &b], spec.lambda).ok_or(MorphError::Unsolvable)?;
        let field = |p| {
            let [a, b] = ThinPlateSpline::map_all(&splines, p);
            [a, placement.to_image(b)]
        };
        let [to_a, to_b] = Lattice::pair(field, size_a.0, size_a.1, step);
        Ok(Self { to_a, to_b })
    }

    /// The lattices that map the canvas to the pixels of A and of B.
    pub fn lattices(&self) -> [&Lattice; 2] {
        [&self.to_a, &self.to_b]
    }

    /// Folds in the warps of A and of B.
    pub fn folds(&self) -> [FoldReport; 2] {
        [self.to_a.folds(), self.to_b.folds()]
    }

    /// The same as [`render`], for the images and the position that these warps are for.
    pub fn render(
        &self,
        a: &Image,
        b: &Image,
        t_blend: f32,
        filter: Filter,
        edge: EdgeMode,
    ) -> Result<Image, MorphError> {
        check_blend(t_blend)?;
        let look = Look { blend: t_blend, filter, edge };
        Ok(Image::from_finite_rows(a.width(), a.height(), |y, row| self.row(a, b, look, y, row)))
    }

    fn row(&self, a: &Image, b: &Image, Look { blend, filter, edge }: Look, y: usize, row: &mut [[f32; 4]]) {
        let y = y as f64 + 0.5;
        // An image that doesn't show isn't sampled: the ends of the morph are exact.
        if blend < 1.0 {
            let line = self.to_a.line(y);
            for (x, out) in row.iter_mut().enumerate() {
                *out = sample(a, line.map(x as f64 + 0.5), filter, edge);
            }
        }
        if blend > 0.0 {
            let line = self.to_b.line(y);
            for (x, out) in row.iter_mut().enumerate() {
                let cb = sample(b, line.map(x as f64 + 0.5), filter, edge);
                *out = if blend == 1.0 { cb } else { std::array::from_fn(|c| out[c] * (1.0 - blend) + cb[c] * blend) };
            }
        }
    }
}

/// How the warped images are read and mixed.
#[derive(Clone, Copy)]
struct Look {
    blend: f32,
    filter: Filter,
    edge: EdgeMode,
}

fn check_blend(t: f32) -> Result<(), MorphError> {
    if (0.0..=1.0).contains(&t) { Ok(()) } else { Err(MorphError::Position) }
}

/// All points of A and of B on the canvas, pinned ones included.
fn canvas_points(
    spec: &MorphSpec,
    size_a: (usize, usize),
    size_b: (usize, usize),
) -> (Vec<DVec2>, Vec<DVec2>, Placement) {
    let canvas = DVec2::new(size_a.0 as f64, size_a.1 as f64);
    let placement = Placement::new(canvas, DVec2::new(size_b.0 as f64, size_b.1 as f64), spec.fit);
    let (mut a, mut b): (Vec<_>, Vec<_>) =
        spec.pairs.iter().filter(|p| p.enabled).map(|p| (p.a, placement.to_canvas(p.b))).unzip();
    let pinned = spec.pin.points(canvas);
    a.extend(&pinned);
    b.extend(&pinned);
    (a, b, placement)
}

/// Where the current points say that `p`, a position in the image `from`, lies in the other image.
/// A starting place for a new point pair.
pub fn counterpart(
    spec: &MorphSpec,
    size_a: (usize, usize),
    size_b: (usize, usize),
    from: Side,
    p: DVec2,
) -> Result<DVec2, MorphError> {
    let (a, b, placement) = canvas_points(spec, size_a, size_b);
    let map = |from: &[DVec2], to: &[DVec2], p| {
        ThinPlateSpline::fit(from, [to], spec.lambda).map(|[f]| f.map(p)).ok_or(MorphError::Unsolvable)
    };
    match from {
        Side::A => Ok(placement.to_image(map(&a, &b, p)?)),
        Side::B => map(&b, &a, placement.to_canvas(p)),
    }
}

/// Renders one position of the morph. The result has image A's size.
pub fn render(a: &Image, b: &Image, spec: &MorphSpec, params: MorphParams) -> Result<Image, MorphError> {
    Ok(Image::from_finite_rows(a.width(), a.height(), row_renderer(a, b, spec, params)?))
}

/// Like [`render`] for callers with memory of their own: returns a function that renders the row
/// with the given number into a slice as long as image A is wide.
pub fn row_renderer<'a>(
    a: &'a Image,
    b: &'a Image,
    spec: &MorphSpec,
    params: MorphParams,
) -> Result<impl Fn(usize, &mut [[f32; 4]]) + Sync + 'a, MorphError> {
    check_blend(params.t_blend)?;
    let look = Look { blend: params.t_blend, filter: params.filter, edge: spec.edge };
    let sizes = [a, b].map(|i| (i.width(), i.height()));
    let warps = MorphWarps::new(spec, sizes[0], sizes[1], params.t_warp, params.lattice_step)?;
    Ok(move |y: usize, row: &mut [[f32; 4]]| warps.row(a, b, look, y, row))
}
