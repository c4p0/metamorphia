use std::{
    ffi::{CStr, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        PoisonError, RwLock,
        atomic::{AtomicPtr, Ordering},
    },
};

use metamorphia_core::{DVec2, Filter, MorphParams, row_renderer};

use crate::{
    image::FloatImage,
    overlay,
    params::{self, Frame},
    suites::{Properties, Result, Status, Suites},
    sys::*,
};

/// Provisional: hosts store it in projects, so it can't change after a release.
const IDENTIFIER: &CStr = c"io.github.c4p0.metamorphia";

static HOST: AtomicPtr<OfxHost> = AtomicPtr::new(ptr::null_mut());
/// Set by the load action and cleared by unload.
static SUITES: RwLock<Option<Suites>> = RwLock::new(None);

struct Descriptor(OfxPlugin);
// SAFETY: the descriptor is never written, and its pointers are to constants and functions.
unsafe impl Sync for Descriptor {}

static DESCRIPTOR: Descriptor = Descriptor(OfxPlugin {
    pluginApi: kOfxImageEffectPluginApi.as_ptr(),
    apiVersion: 1,
    pluginIdentifier: IDENTIFIER.as_ptr(),
    pluginVersionMajor: 0,
    pluginVersionMinor: 1,
    setHost: Some(set_host),
    mainEntry: Some(main_entry),
});

pub fn descriptor() -> *mut OfxPlugin {
    (&raw const DESCRIPTOR.0).cast_mut()
}

unsafe extern "C" fn set_host(host: *mut OfxHost) {
    HOST.store(host, Ordering::Release);
}

unsafe extern "C" fn main_entry(
    action: *const c_char,
    handle: *const c_void,
    in_args: OfxPropertySetHandle,
    out_args: OfxPropertySetHandle,
) -> OfxStatus {
    answer(action, |action| dispatch(action, handle.cast_mut().cast(), in_args, out_args))
}

/// The entry point of the handles in the viewer.
unsafe extern "C" fn overlay_entry(
    action: *const c_char,
    handle: *const c_void,
    in_args: OfxPropertySetHandle,
    _: OfxPropertySetHandle,
) -> OfxStatus {
    answer(action, |action| {
        let suites = suites()?;
        overlay::dispatch(suites, action, handle.cast_mut().cast(), suites.properties(in_args))
    })
}

fn answer(action: *const c_char, dispatch: impl FnOnce(&CStr) -> Result<()>) -> OfxStatus {
    // A panic must not unwind into the host.
    let result = catch_unwind(AssertUnwindSafe(|| {
        if action.is_null() {
            return Err(Status::FAILED);
        }
        // SAFETY: the host passes a NUL-terminated action name.
        dispatch(unsafe { CStr::from_ptr(action) })
    }));
    match result {
        Ok(Ok(())) => Status::OK.0,
        Ok(Err(status)) => status.0,
        Err(_) => Status::FAILED.0,
    }
}

fn suites() -> Result<Suites> {
    SUITES.read().unwrap_or_else(PoisonError::into_inner).ok_or(Status::MISSING_HOST_FEATURE)
}

fn dispatch(
    action: &CStr,
    handle: OfxImageEffectHandle,
    in_args: OfxPropertySetHandle,
    out_args: OfxPropertySetHandle,
) -> Result<()> {
    if action == kOfxActionLoad {
        // SAFETY: the pointer is null or what the host gave to `set_host`.
        let suites = unsafe { Suites::fetch(HOST.load(Ordering::Acquire)) }?;
        *SUITES.write().unwrap_or_else(PoisonError::into_inner) = Some(suites);
        return Ok(());
    }
    if action == kOfxActionUnload {
        *SUITES.write().unwrap_or_else(PoisonError::into_inner) = None;
        return Ok(());
    }
    let suites = suites()?;
    let effect = Effect { suites, handle };
    let (args, out) = (suites.properties(in_args), suites.properties(out_args));
    if action == kOfxActionDescribe {
        effect.describe()
    } else if action == kOfxImageEffectActionDescribeInContext {
        effect.describe_in_context()
    } else if action == kOfxActionCreateInstance {
        // Only looks: a host that can't hide parameters still works.
        let _ = params::update_visibility(suites.params(handle)?, 0.0);
        Ok(())
    } else if action == kOfxActionInstanceChanged {
        effect.changed(args)
    } else if action == kOfxImageEffectActionGetRegionOfDefinition {
        // The result has the size of A.
        let r = suites.clip_region(handle, A, args.double(kOfxPropTime)?)?;
        out.set_doubles(kOfxImageEffectPropRegionOfDefinition, &[r.x1, r.y1, r.x2, r.y2])
    } else if action == kOfxImageEffectActionGetRegionsOfInterest {
        // A warp can read from anywhere.
        for (clip, name) in [(A, c"OfxImageClipPropRoI_Source"), (B, c"OfxImageClipPropRoI_SourceB")] {
            let r = suites.clip_region(handle, clip, args.double(kOfxPropTime)?)?;
            out.set_doubles(name, &[r.x1, r.y1, r.x2, r.y2])?;
        }
        Ok(())
    } else if action == kOfxImageEffectActionGetClipPreferences {
        out.set_string(kOfxImageEffectPropPreMultiplication, 0, kOfxImagePreMultiplied)
    } else if action == kOfxImageEffectActionIsIdentity {
        effect.identity(args, out)
    } else if action == kOfxImageEffectActionRender {
        effect.render(args)
    } else {
        Err(Status::REPLY_DEFAULT)
    }
}

const A: &CStr = kOfxImageEffectSimpleSourceClipName;
const B: &CStr = c"SourceB";

#[derive(Clone, Copy)]
struct Effect {
    suites: Suites,
    handle: OfxImageEffectHandle,
}

impl Effect {
    fn describe(self) -> Result<()> {
        let p = self.suites.effect_properties(self.handle)?;
        p.set_string(kOfxPropLabel, 0, c"MetaMorphia")?;
        p.set_string(kOfxImageEffectPluginPropGrouping, 0, c"MetaMorphia")?;
        // Optional since OFX 1.2.
        let _ = p.set_string(
            kOfxPropPluginDescription,
            0,
            c"Morphs image A into image B. Mark matching features with pairs of points, then animate Shape.",
        );
        // Nuke 17 has the draw suite but only knows the older name. Without the suite the host has
        // to draw the handles.
        if self.suites.can_draw()
            && p.set_entry_point(kOfxImageEffectPluginPropOverlayInteractV2, overlay_entry).is_err()
        {
            let _ = p.set_entry_point(kOfxImageEffectPluginPropOverlayInteractV1, overlay_entry);
        }
        p.set_string(kOfxImageEffectPropSupportedContexts, 0, kOfxImageEffectContextGeneral)?;
        p.set_string(kOfxImageEffectPropSupportedPixelDepths, 0, kOfxBitDepthFloat)?;
        p.set_string(kOfxImageEffectPluginRenderThreadSafety, 0, kOfxImageEffectRenderFullySafe)?;
        // One call renders the whole frame on all threads.
        p.set_int(kOfxImageEffectPluginPropHostFrameThreading, 0)?;
        p.set_int(kOfxImageEffectPropSupportsTiles, 0)?;
        // A and B may differ in size.
        p.set_int(kOfxImageEffectPropSupportsMultiResolution, 1)?;
        p.set_int(kOfxImageEffectPropSupportsMultipleClipDepths, 0)
    }

    fn describe_in_context(self) -> Result<()> {
        for (clip, label) in [(A, c"A"), (B, c"B"), (kOfxImageEffectOutputClipName, c"Output")] {
            let p = self.suites.define_clip(self.handle, clip)?;
            p.set_string(kOfxPropLabel, 0, label)?;
            p.set_string(kOfxImageEffectPropSupportedComponents, 0, kOfxImageComponentRGBA)?;
            p.set_int(kOfxImageEffectPropSupportsTiles, 0)?;
        }
        params::define(self.suites.params(self.handle)?)
    }

    /// The images at full size.
    fn frames(self, time: f64) -> Result<[Frame; 2]> {
        let frame = |clip| {
            let p = self.suites.clip_properties(self.handle, clip)?;
            if p.int(kOfxImageClipPropConnected)? == 0 {
                return Err(Status::FAILED);
            }
            let aspect = p.double(kOfxImagePropPixelAspectRatio)?;
            Frame::full_size(self.suites.clip_region(self.handle, clip, time)?, aspect).ok_or(Status::FAILED)
        };
        Ok([frame(A)?, frame(B)?])
    }

    fn changed(self, args: Properties) -> Result<()> {
        if !args.string_is(kOfxPropType, kOfxTypeParameter)? {
            return Err(Status::REPLY_DEFAULT);
        }
        let (name, time) = (args.string(kOfxPropName)?, args.double(kOfxPropTime)?);
        let name = name.as_c_str();
        let params = self.suites.params(self.handle)?;
        if name == params::IMPORT {
            let result = match self.frames(time) {
                Ok([a, b]) => params::import(params, time, a, b),
                Err(_) => Err("Connect both images first: positions depend on their sizes.".into()),
            };
            let (kind, text) = match &result {
                Ok(text) => (kOfxMessageMessage, text),
                Err(text) => (kOfxMessageError, text),
            };
            self.suites.message(self.handle, kind, text);
            result.map_err(|_| Status::FAILED)?;
            params::update_visibility(params, time)
        } else if name == params::COUNT || name == params::SHOW {
            if name == params::COUNT
                && args.string_is(kOfxPropChangeReason, kOfxChangeUserEdited)?
                && let Ok([a, b]) = self.frames(time)
            {
                params::place_new(params, time, a, b)?;
            }
            let result = params::update_visibility(params, time);
            // Showing other points doesn't render.
            overlay::redraw_all(self.suites);
            result
        } else {
            Err(Status::REPLY_DEFAULT)
        }
    }

    /// At the start of the morph the result is image A.
    fn identity(self, args: Properties, out: Properties) -> Result<()> {
        let time = args.double(kOfxPropTime)?;
        let source = self.suites.clip_properties(self.handle, A)?;
        if params::positions(self.suites.params(self.handle)?, time)? != (0.0, 0.0)
            || source.string_is(kOfxImageEffectPropPreMultiplication, kOfxImageUnPreMultiplied)?
        {
            return Err(Status::REPLY_DEFAULT);
        }
        out.set_string(kOfxPropName, 0, A)
    }

    fn render(self, args: Properties) -> Result<()> {
        let time = args.double(kOfxPropTime)?;
        let window = args.rect(kOfxImageEffectPropRenderWindow)?;
        let params = self.suites.params(self.handle)?;

        let read = |clip| {
            let image = self.suites.clip_image(self.handle, clip, time)?;
            let image = FloatImage::new(&image)?;
            let copy = image.to_image()?;
            let frame = Frame {
                corner: DVec2::new(f64::from(image.region.x1), f64::from(image.region.y2)),
                scale: DVec2::new(image.scale[0] / image.pixel_aspect, image.scale[1]),
                size: (copy.width(), copy.height()),
            };
            Ok::<_, Status>((copy, frame, image.region))
        };
        let (a, frame_a, region) = read(A)?;
        let (b, frame_b, _) = read(B)?;
        if self.suites.aborted(self.handle) {
            return Ok(());
        }
        let (t_warp, t_blend) = params::positions(params, time)?;
        let spec = params::spec(params, time, frame_a, frame_b)?;
        let morph = MorphParams { t_warp, t_blend, filter: Filter::Bicubic, ..MorphParams::linked(0.0) };
        let render = row_renderer(&a, &b, &spec, morph).map_err(|_| Status::FAILED)?;

        let output = self.suites.clip_image(self.handle, kOfxImageEffectOutputClipName, time)?;
        FloatImage::new(&output)?.write(window, region, render)
    }
}
