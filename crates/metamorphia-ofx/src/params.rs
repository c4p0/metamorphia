//! The plug-in's parameters. Hosts store the names in projects and scripts: they can't change
//! after a release. Positions are in OFX's canonical coordinates, where y points up.

use std::{
    ffi::{CStr, CString, c_int},
    path::Path,
};

use metamorphia_core::{DVec2, EdgeMode, FitMode, MorphSpec, PinMode, PointPair, Side, counterpart};
use metamorphia_io::Project;

use crate::{
    suites::{ParamSet, Properties, Result, Status},
    sys::*,
};

/// OFX can't add parameters later, so there is a fixed number of editable pairs.
pub const PAIRS: usize = 32;

pub const SHAPE: &CStr = c"shape";
pub const LINK: &CStr = c"linkColour";
pub const COLOUR: &CStr = c"colour";
pub const COUNT: &CStr = c"points";
pub const SHOW: &CStr = c"showPoints";
pub const FILE: &CStr = c"projectFile";
pub const IMPORT: &CStr = c"import";
/// Pairs of an imported project beyond [`PAIRS`]: JSON, `[[ax, ay, bx, by], ...]`.
pub const EXTRA: &CStr = c"extraPoints";
pub const SMOOTHING: &CStr = c"smoothing";
pub const PIN: &CStr = c"keepInPlace";
pub const FIT: &CStr = c"fitB";
pub const EDGE: &CStr = c"outside";

const PINS: [(PinMode, &CStr); 3] =
    [(PinMode::None, c"Nothing"), (PinMode::Corners, c"Corners"), (PinMode::Edges, c"Edges")];
const FITS: [(FitMode, &CStr); 2] = [(FitMode::Fill, c"Fill"), (FitMode::Fit, c"Fit")];
const EDGES: [(EdgeMode, &CStr); 2] = [(EdgeMode::Clamp, c"Repeat edge"), (EdgeMode::Transparent, c"Transparent")];

/// The parameter of pair `i`, counted from 0, in image A or B.
pub fn point(side: Side, i: usize) -> CString {
    let side = if side == Side::A { 'a' } else { 'b' };
    CString::new(format!("{side}{}", i + 1)).unwrap_or_default()
}

/// How the user sees that parameter.
pub fn label(side: Side, i: usize) -> CString {
    CString::new(point(side, i).to_string_lossy().to_uppercase()).unwrap_or_default()
}

/// Where an image lies: maps canonical positions to the image's own pixels and back.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Top left corner, in pixels from the canonical origin.
    pub corner: DVec2,
    /// Pixels per canonical unit.
    pub scale: DVec2,
    pub size: (usize, usize),
}

impl Frame {
    /// An image at full size from the area it covers.
    pub fn full_size(region: OfxRectD, pixel_aspect: f64) -> Option<Self> {
        let size = DVec2::new((region.x2 - region.x1) / pixel_aspect, region.y2 - region.y1).round();
        let valid = size.is_finite() && size.min_element() >= 1.0 && size.max_element() <= f64::from(i32::MAX);
        valid.then(|| Self {
            corner: DVec2::new(region.x1 / pixel_aspect, region.y2),
            scale: DVec2::new(1.0 / pixel_aspect, 1.0),
            size: (size.x as usize, size.y as usize),
        })
    }

    pub fn to_pixels(self, [x, y]: [f64; 2]) -> DVec2 {
        let p = DVec2::new(x, y) * self.scale;
        DVec2::new(p.x - self.corner.x, self.corner.y - p.y)
    }

    pub fn to_canonical(self, p: DVec2) -> [f64; 2] {
        (DVec2::new(p.x + self.corner.x, self.corner.y - p.y) / self.scale).to_array()
    }
}

pub fn define(params: ParamSet) -> Result<()> {
    let slider = |name, label: &CStr, hint: &CStr, max, limit| {
        let p = params.define(kOfxParamTypeDouble, name)?;
        p.set_string(kOfxPropLabel, 0, label)?;
        p.set_string(kOfxParamPropHint, 0, hint)?;
        p.set_doubles(kOfxParamPropDefault, &[0.0])?;
        for (low, high, end) in
            [(kOfxParamPropMin, kOfxParamPropMax, limit), (kOfxParamPropDisplayMin, kOfxParamPropDisplayMax, max)]
        {
            p.set_doubles(low, &[0.0])?;
            p.set_doubles(high, &[end])?;
        }
        Ok(p)
    };
    let labelled = |kind, name: &CStr, label: &CStr, hint: &CStr| {
        let p = params.define(kind, name)?;
        p.set_string(kOfxPropLabel, 0, label)?;
        p.set_string(kOfxParamPropHint, 0, hint)?;
        Ok::<Properties, Status>(p)
    };

    slider(SHAPE, c"Shape", c"0 has the shape of image A, 1 the shape of image B.", 1.0, 1.0)?;
    let link = labelled(kOfxParamTypeBoolean, LINK, c"Link colour", c"Colours change together with the shape.")?;
    link.set_int(kOfxParamPropDefault, 1)?;
    slider(
        COLOUR,
        c"Colour",
        c"0 has the colours of image A, 1 those of image B. Used without Link colour.",
        1.0,
        1.0,
    )?;

    let count = labelled(
        kOfxParamTypeInteger,
        COUNT,
        c"Points",
        c"How many pairs of points to use. New pairs start in the middle; drag them onto matching features.",
    )?;
    count.set_int(kOfxParamPropDefault, 0)?;
    for (low, high) in [(kOfxParamPropMin, kOfxParamPropMax), (kOfxParamPropDisplayMin, kOfxParamPropDisplayMax)] {
        count.set_int(low, 0)?;
        count.set_int(high, PAIRS as c_int)?;
    }
    count.set_int(kOfxParamPropAnimates, 0)?;
    choice(params, SHOW, c"Show points", c"Whose points to list and show in the viewer.", [c"A and B", c"A", c"B"], 0)?
        .set_int(kOfxParamPropEvaluateOnChange, 0)?;

    let file = labelled(kOfxParamTypeString, FILE, c"Project file", c"A .mmph.json file from the MetaMorphia app.")?;
    file.set_string(kOfxParamPropStringMode, 0, kOfxParamStringIsFilePath)?;
    file.set_int(kOfxParamPropAnimates, 0)?;
    file.set_int(kOfxParamPropEvaluateOnChange, 0)?;
    labelled(
        kOfxParamTypePushButton,
        IMPORT,
        c"Import",
        c"Replaces the points and their options with those of the project file.",
    )?;
    let extra = labelled(
        kOfxParamTypeString,
        EXTRA,
        c"Extra points",
        c"Pairs of the imported project that don't fit in the list below. They are used too. Clear the text to drop them.",
    )?;
    extra.set_int(kOfxParamPropAnimates, 0)?;

    // Projects may ask for more than the slider shows.
    slider(SMOOTHING, c"Smoothing", c"0 passes exactly through the points; more bends the image less.", 10.0, 1e9)?;
    choice(params, PIN, c"Keep in place", c"What part of the outline doesn't move.", PINS.map(|p| p.1), 2)?;
    choice(params, FIT, c"Fit B", c"How image B covers image A.", FITS.map(|f| f.1), 0)?;
    choice(params, EDGE, c"Outside the image", c"What shows where an image ends.", EDGES.map(|e| e.1), 0)?;

    for (side, group, title) in [(Side::A, c"pointsA", c"Points in A"), (Side::B, c"pointsB", c"Points in B")] {
        params.define(kOfxParamTypeGroup, group)?.set_string(kOfxPropLabel, 0, title)?;
        for i in 0..PAIRS {
            let name = point(side, i);
            let p = params.define(kOfxParamTypeDouble2D, &name)?;
            p.set_string(kOfxPropLabel, 0, &label(side, i))?;
            p.set_string(kOfxParamPropParent, 0, group)?;
            p.set_string(kOfxParamPropDoubleType, 0, kOfxParamDoubleTypeXYAbsolute)?;
            p.set_doubles(kOfxParamPropDefault, &[0.0, 0.0])?;
            // Not hidden here but in every instance: Nuke never shows again what is declared as hidden.
            // Optional in OFX. `overlay` draws the handles where the host refuses.
            let _ = p.set_int(kOfxParamPropUseHostOverlayHandle, 1);
        }
    }
    Ok(())
}

fn choice<const N: usize>(
    params: ParamSet,
    name: &CStr,
    label: &CStr,
    hint: &CStr,
    options: [&CStr; N],
    default: c_int,
) -> Result<Properties> {
    let p = params.define(kOfxParamTypeChoice, name)?;
    p.set_string(kOfxPropLabel, 0, label)?;
    p.set_string(kOfxParamPropHint, 0, hint)?;
    for (i, option) in (0..).zip(options) {
        p.set_string(kOfxParamPropChoiceOption, i, option)?;
    }
    p.set_int(kOfxParamPropDefault, default)?;
    p.set_int(kOfxParamPropAnimates, 0)?;
    Ok(p)
}

/// Positions of shape and colour.
pub fn positions(params: ParamSet, time: f64) -> Result<(f32, f32)> {
    let read = |name| Ok::<_, Status>(params.double(name, time)?.clamp(0.0, 1.0) as f32);
    let shape = read(SHAPE)?;
    Ok((shape, if params.int(LINK, time)? != 0 { shape } else { read(COLOUR)? }))
}

fn count(params: ParamSet, time: f64) -> Result<usize> {
    Ok(params.int(COUNT, time)?.clamp(0, PAIRS as c_int) as usize)
}

/// The morph at a time, in the pixels of the two images.
pub fn spec(params: ParamSet, time: f64, a: Frame, b: Frame) -> Result<MorphSpec> {
    fn pick<T: Copy, const N: usize>(options: [(T, &CStr); N], index: c_int) -> Result<T> {
        usize::try_from(index).ok().and_then(|i| options.get(i)).map(|o| o.0).ok_or(Status::FAILED)
    }
    let mut points = (0..count(params, time)?)
        .map(|i| Ok((params.double2(&point(Side::A, i), time)?, params.double2(&point(Side::B, i), time)?)))
        .collect::<Result<Vec<_>>>()?;
    points.extend(parse_extra(&params.string(EXTRA, time)?.to_string_lossy()).ok_or(Status::FAILED)?);
    Ok(MorphSpec {
        pairs: (0..)
            .zip(points)
            .map(|(id, (pa, pb))| PointPair { id, a: a.to_pixels(pa), b: b.to_pixels(pb), enabled: true })
            .collect(),
        lambda: params.double(SMOOTHING, time)?.max(0.0),
        pin: pick(PINS, params.int(PIN, time)?)?,
        fit: pick(FITS, params.int(FIT, time)?)?,
        edge: pick(EDGES, params.int(EDGE, time)?)?,
    })
}

type Pair = ([f64; 2], [f64; 2]);

fn parse_extra(text: &str) -> Option<Vec<Pair>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    serde_json::from_str(text).ok().map(|v: Vec<[f64; 4]>| v.into_iter().map(|[a, b, c, d]| ([a, b], [c, d])).collect())
}

/// Whether the host accepted to draw the handles of the points.
pub fn host_draws_handles(params: ParamSet) -> bool {
    let wanted = params.properties(&point(Side::A, 0)).and_then(|p| p.int(kOfxParamPropUseHostOverlayHandle));
    wanted.is_ok_and(|v| v != 0)
}

/// The points that the user wants to see, in canonical coordinates.
pub fn handles(params: ParamSet, time: f64) -> Result<Vec<(Side, usize, DVec2)>> {
    let (count, show) = (count(params, time)?, params.int(SHOW, time)?);
    let sides = [(Side::A, show != 2), (Side::B, show != 1)];
    sides
        .into_iter()
        .filter(|s| s.1)
        .flat_map(|(side, _)| (0..count).map(move |i| (side, i)))
        .map(|(side, i)| Ok((side, i, DVec2::from_array(params.double2(&point(side, i), time)?))))
        .collect()
}

/// Lists the points in use, and only of the images that the user wants to see.
pub fn update_visibility(params: ParamSet, time: f64) -> Result<()> {
    let (count, show) = (count(params, time)?, params.int(SHOW, time)?);
    for i in 0..PAIRS {
        params.set_hidden(&point(Side::A, i), i >= count || show == 2)?;
        params.set_hidden(&point(Side::B, i), i >= count || show == 1)?;
    }
    Ok(())
}

/// Moves pairs that were never placed, both points still at the origin, to the middle of image A
/// and to where the other points say that this is in image B.
pub fn place_new(params: ParamSet, time: f64, a: Frame, b: Frame) -> Result<()> {
    let mut spec = spec(params, time, a, b)?;
    let mut unplaced = Vec::new();
    for (i, pair) in spec.pairs.iter_mut().enumerate().take(count(params, time)?) {
        if params.double2(&point(Side::A, i), time)? == [0.0; 2]
            && params.double2(&point(Side::B, i), time)? == [0.0; 2]
        {
            pair.enabled = false;
            unplaced.push(i);
        }
    }
    if unplaced.is_empty() {
        return Ok(());
    }
    let size = DVec2::new(a.size.0 as f64, a.size.1 as f64);
    params.edit(c"Add points", || {
        for i in unplaced {
            // A sunflower pattern, so that the handles don't hide each other.
            let offset = DVec2::from_angle(i as f64 * 2.4) * (i as f64).sqrt() * 0.05 * size.min_element();
            let pa = size * 0.5 + offset;
            let pb = counterpart(&spec, a.size, b.size, Side::A, pa).map_err(|_| Status::FAILED)?;
            params.set_double2(&point(Side::A, i), a.to_canonical(pa))?;
            params.set_double2(&point(Side::B, i), b.to_canonical(pb))?;
        }
        Ok(())
    })
}

/// Loads the project file into the parameters. The `Ok` text says what happened, the `Err` one
/// what went wrong.
pub fn import(params: ParamSet, time: f64, a: Frame, b: Frame) -> std::result::Result<String, String> {
    let host = |status: Status| format!("The host refused a change (status {}).", status.0);
    let path = params.string(FILE, time).map_err(host)?;
    let path = path.to_str().map_err(|_| "The file name isn't valid UTF-8.")?;
    if path.is_empty() {
        return Err("Choose a project file first.".into());
    }
    let spec = Project::load(Path::new(path)).map_err(|e| e.to_string())?.spec;
    let pairs: Vec<Pair> =
        spec.pairs.iter().filter(|p| p.enabled).map(|p| (a.to_canonical(p.a), b.to_canonical(p.b))).collect();
    let (listed, extra) = pairs.split_at(pairs.len().min(PAIRS));
    let rows: Vec<[f64; 4]> = extra.iter().map(|&([ax, ay], [bx, by])| [ax, ay, bx, by]).collect();
    let extra_text =
        if rows.is_empty() { String::new() } else { serde_json::to_string(&rows).map_err(|e| e.to_string())? };
    let extra_text = CString::new(extra_text).map_err(|e| e.to_string())?;
    let index = |found: Option<usize>| found.map_or(0, |i| i as c_int);
    params
        .edit(c"Import MetaMorphia project", || {
            for (i, (pa, pb)) in listed.iter().enumerate() {
                params.set_double2(&point(Side::A, i), *pa)?;
                params.set_double2(&point(Side::B, i), *pb)?;
            }
            // The rest count as new again, instead of keeping places from before.
            for i in listed.len()..PAIRS {
                params.set_double2(&point(Side::A, i), [0.0; 2])?;
                params.set_double2(&point(Side::B, i), [0.0; 2])?;
            }
            params.set_string(EXTRA, &extra_text)?;
            params.set_double(SMOOTHING, spec.lambda)?;
            params.set_int(PIN, index(PINS.iter().position(|p| p.0 == spec.pin)))?;
            params.set_int(FIT, index(FITS.iter().position(|f| f.0 == spec.fit)))?;
            params.set_int(EDGE, index(EDGES.iter().position(|e| e.0 == spec.edge)))?;
            params.set_int(COUNT, listed.len() as c_int)
        })
        .map_err(host)?;
    Ok(match extra.len() {
        0 => format!("Imported {} pairs of points.", listed.len()),
        n => format!("Imported {} pairs of points. {n} of them are used but can't be edited here.", pairs.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_flip_y_and_undo_themselves() {
        let region = OfxRectD { x1: 100.0, y1: 50.0, x2: 740.0, y2: 410.0 };
        let square = Frame::full_size(region, 1.0).unwrap();
        assert_eq!(square.size, (640, 360));
        assert_eq!(square.to_pixels([100.0, 410.0]), DVec2::ZERO);
        assert_eq!(square.to_pixels([110.0, 390.0]), DVec2::new(10.0, 20.0));
        let wide = Frame::full_size(region, 2.0).unwrap();
        assert_eq!(wide.size, (320, 360));
        assert_eq!(wide.to_pixels([740.0, 50.0]), DVec2::new(320.0, 360.0));
        for frame in [square, wide] {
            assert_eq!(frame.to_canonical(frame.to_pixels([333.0, 77.0])), [333.0, 77.0]);
        }
        assert!(Frame::full_size(OfxRectD { x2: 100.0, ..region }, 1.0).is_none());
    }

    #[test]
    fn extra_points_are_checked() {
        assert_eq!(parse_extra(" "), Some(vec![]));
        assert_eq!(parse_extra("[[1,2,3,4.5]]"), Some(vec![([1.0, 2.0], [3.0, 4.5])]));
        assert_eq!(parse_extra("[[1,2,3]]"), None);
        assert_eq!(parse_extra("points"), None);
    }
}
