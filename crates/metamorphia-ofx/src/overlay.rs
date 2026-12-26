//! Handles in the viewer, for hosts that don't draw their own. The points live in the parameters;
//! here is only which one is being dragged.

use std::{
    ffi::CStr,
    sync::{Mutex, MutexGuard, PoisonError},
};

use metamorphia_core::{DVec2, Side};

use crate::{
    params,
    suites::{Canvas, ParamSet, Properties, Result, Status, Suites},
    sys::*,
};

/// In the viewer's pixels.
const RADIUS: f64 = 6.0;
const REACH: f64 = 12.0;

const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 0.7];
const COLOURS: [[f32; 4]; 2] = [[1.0, 0.67, 0.16, 1.0], [0.3, 0.8, 1.0, 1.0]];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    /// Which overlay it began in: only compared, never followed.
    interact: usize,
    side: Side,
    pair: usize,
    /// From the pen to the point.
    offset: DVec2,
}

/// There is one mouse. Never locked during a call to the host, which may call back.
static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

fn drag_of(interact: OfxInteractHandle) -> Option<Drag> {
    DRAG.lock().unwrap_or_else(PoisonError::into_inner).filter(|d| d.interact == interact as usize)
}

fn set_drag(drag: Option<Drag>) {
    *DRAG.lock().unwrap_or_else(PoisonError::into_inner) = drag;
}

/// The overlays that exist now, as addresses.
static OPEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn open() -> MutexGuard<'static, Vec<usize>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Draws the handles again after a change that doesn't render.
pub fn redraw_all(suites: Suites) {
    let overlays = open().clone();
    for interact in overlays {
        // Only looks.
        let _ = suites.redraw(interact as OfxInteractHandle);
    }
}

pub fn dispatch(suites: Suites, action: &CStr, interact: OfxInteractHandle, args: Properties) -> Result<()> {
    if action == kOfxActionDescribe {
        Ok(())
    } else if action == kOfxActionCreateInstance {
        open().push(interact as usize);
        Ok(())
    } else if action == kOfxActionDestroyInstance {
        open().retain(|&i| i != interact as usize);
        Ok(())
    } else if action == kOfxInteractActionDraw {
        let (params, time, pixel) = situation(suites, args)?;
        draw(suites.canvas(args)?, &params::handles(params, time)?, pixel)
    } else if action == kOfxInteractActionPenDown {
        let (params, time, pixel) = situation(suites, args)?;
        let pen = DVec2::from_array(args.double2(kOfxInteractPropPenPosition)?);
        let handles = params::handles(params, time)?;
        let (side, pair, at) = nearest(&handles, pen, pixel).ok_or(Status::REPLY_DEFAULT)?;
        params.begin_edit(c"Move point")?;
        set_drag(Some(Drag { interact: interact as usize, side, pair, offset: at - pen }));
        Ok(())
    } else if action == kOfxInteractActionPenMotion {
        let drag = drag_of(interact).ok_or(Status::REPLY_DEFAULT)?;
        move_point(suites, args, drag)?;
        suites.redraw(interact)
    } else if action == kOfxInteractActionPenUp {
        let drag = drag_of(interact).ok_or(Status::REPLY_DEFAULT)?;
        let moved = move_point(suites, args, drag);
        set_drag(None);
        situation(suites, args)?.0.end_edit()?;
        moved?;
        suites.redraw(interact)
    } else if action == kOfxInteractActionLoseFocus {
        if drag_of(interact).is_some() {
            set_drag(None);
            situation(suites, args)?.0.end_edit()?;
        }
        Ok(())
    } else {
        Err(Status::REPLY_DEFAULT)
    }
}

/// The parameters, the time and the size of a viewer's pixel. Fails with "default" where the host
/// draws handles itself.
fn situation(suites: Suites, args: Properties) -> Result<(ParamSet, f64, DVec2)> {
    let params = suites.params(args.pointer(kOfxPropEffectInstance)?.cast())?;
    if params::host_draws_handles(params) {
        return Err(Status::REPLY_DEFAULT);
    }
    let pixel = DVec2::from_array(args.double2(kOfxInteractPropPixelScale)?);
    if !(pixel.is_finite() && pixel.min_element() > 0.0) {
        return Err(Status::FAILED);
    }
    Ok((params, args.double(kOfxPropTime)?, pixel))
}

fn move_point(suites: Suites, args: Properties, drag: Drag) -> Result<()> {
    let (params, time, _) = situation(suites, args)?;
    let pen = DVec2::from_array(args.double2(kOfxInteractPropPenPosition)?);
    params.move_double2(&params::point(drag.side, drag.pair), time, (pen + drag.offset).to_array())
}

type Handle = (Side, usize, DVec2);

/// The handle under the pen. New pairs lie on top of each other: the first one wins, as it's
/// drawn last.
fn nearest(handles: &[Handle], pen: DVec2, pixel: DVec2) -> Option<Handle> {
    let distance = |h: &Handle| ((h.2 - pen) / pixel).length();
    handles.iter().filter(|h| distance(h) <= REACH).min_by(|g, h| distance(g).total_cmp(&distance(h))).copied()
}

fn draw(canvas: Canvas, handles: &[Handle], pixel: DVec2) -> Result<()> {
    for &(side, pair, at) in handles.iter().rev() {
        let r = pixel * RADIUS;
        let colour = COLOURS[usize::from(side == Side::B)];
        // A dark rim keeps them visible on bright images.
        for (colour, width) in [(BLACK, 4.0), (colour, 2.0)] {
            canvas.pen(colour, width)?;
            canvas.ellipse(at - r, at + r)?;
        }
        let label = params::label(side, pair);
        for (colour, shift) in [(BLACK, 1.0), (colour, 0.0)] {
            canvas.pen(colour, 1.0)?;
            // Not every host writes text.
            let _ = canvas.text(&label, at + pixel * DVec2::new(RADIUS + 3.0 + shift, RADIUS - shift));
        }
    }
    Ok(())
}
