use std::{
    ffi::{CStr, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        PoisonError, RwLock,
        atomic::{AtomicPtr, Ordering},
    },
};

use crate::{
    image::FloatImage,
    suites::{Result, Status, Suites},
    sys::*,
};

/// Provisional: hosts store it in projects, so it can't change after a release.
const IDENTIFIER: &CStr = c"io.github.c4p0.metamorphia.spike-invert";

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
    _out_args: OfxPropertySetHandle,
) -> OfxStatus {
    // A panic must not unwind into the host.
    let result = catch_unwind(AssertUnwindSafe(|| {
        if action.is_null() {
            return Err(Status::FAILED);
        }
        // SAFETY: the host passes a NUL-terminated action name.
        let action = unsafe { CStr::from_ptr(action) };
        dispatch(action, handle.cast_mut().cast(), in_args)
    }));
    match result {
        Ok(Ok(())) => Status::OK.0,
        Ok(Err(status)) => status.0,
        Err(_) => Status::FAILED.0,
    }
}

fn dispatch(action: &CStr, effect: OfxImageEffectHandle, in_args: OfxPropertySetHandle) -> Result<()> {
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
    let suites = SUITES.read().unwrap_or_else(PoisonError::into_inner).ok_or(Status::MISSING_HOST_FEATURE)?;
    if action == kOfxActionDescribe {
        describe(suites, effect)
    } else if action == kOfxImageEffectActionDescribeInContext {
        describe_in_context(suites, effect)
    } else if action == kOfxImageEffectActionRender {
        render(suites, effect, in_args)
    } else {
        Err(Status::REPLY_DEFAULT)
    }
}

fn describe(suites: Suites, effect: OfxImageEffectHandle) -> Result<()> {
    let p = suites.effect_properties(effect)?;
    p.set_string(kOfxPropLabel, 0, c"MetaMorphia Spike Invert")?;
    p.set_string(kOfxImageEffectPluginPropGrouping, 0, c"MetaMorphia")?;
    p.set_string(kOfxImageEffectPropSupportedContexts, 0, kOfxImageEffectContextFilter)?;
    p.set_string(kOfxImageEffectPropSupportedPixelDepths, 0, kOfxBitDepthFloat)?;
    p.set_string(kOfxImageEffectPluginRenderThreadSafety, 0, kOfxImageEffectRenderFullySafe)?;
    p.set_int(kOfxImageEffectPropSupportsMultipleClipDepths, 0)
}

fn describe_in_context(suites: Suites, effect: OfxImageEffectHandle) -> Result<()> {
    for clip in [kOfxImageEffectOutputClipName, kOfxImageEffectSimpleSourceClipName] {
        suites.define_clip(effect, clip)?.set_string(
            kOfxImageEffectPropSupportedComponents,
            0,
            kOfxImageComponentRGBA,
        )?;
    }
    Ok(())
}

fn render(suites: Suites, effect: OfxImageEffectHandle, in_args: OfxPropertySetHandle) -> Result<()> {
    let args = suites.properties(in_args);
    let time = args.double(kOfxPropTime)?;
    let window = args.rect(kOfxImageEffectPropRenderWindow)?;

    let output = suites.clip_image(effect, kOfxImageEffectOutputClipName, time)?;
    let source = suites.clip_image(effect, kOfxImageEffectSimpleSourceClipName, time)?;
    let mut output = FloatImage::new(&output)?;
    let source = FloatImage::new(&source)?;

    for y in window.y1..window.y2 {
        if suites.aborted(effect) {
            break;
        }
        let row = output.row_mut(window.x1, window.x2, y).ok_or(Status::FAILED)?;
        for (out, x) in row.iter_mut().zip(window.x1..) {
            // Premultiplied: the inverse of a colour is alpha minus it.
            *out = source.pixel(x, y).map_or([0.0; 4], |[r, g, b, a]| [a - r, a - g, a - b, a]);
        }
    }
    Ok(())
}
