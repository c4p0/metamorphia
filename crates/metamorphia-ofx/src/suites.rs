//! The host's function suites behind safe-to-call wrappers.

use std::{
    ffi::{CStr, c_int, c_void},
    ptr,
};

use crate::sys::*;

/// An OFX status other than OK. The headers define these as casts, which bindgen skips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(pub OfxStatus);

impl Status {
    pub const OK: Self = Self(0);
    pub const FAILED: Self = Self(1);
    pub const MISSING_HOST_FEATURE: Self = Self(4);
    pub const UNSUPPORTED: Self = Self(5);
    pub const REPLY_DEFAULT: Self = Self(14);

    fn check(code: OfxStatus) -> Result<()> {
        if code == 0 { Ok(()) } else { Err(Self(code)) }
    }
}

pub type Result<T> = std::result::Result<T, Status>;

/// The suites this plug-in uses. The host keeps them alive until it unloads the plug-in.
#[derive(Clone, Copy)]
pub struct Suites {
    effect: &'static OfxImageEffectSuiteV1,
    property: &'static OfxPropertySuiteV1,
}

macro_rules! call {
    ($suite:expr, $function:ident ( $($arg:expr),* )) => {{
        let function = $suite.$function.ok_or(Status::MISSING_HOST_FEATURE)?;
        // SAFETY: the function comes from the host's suite; the handles come from the host and
        // the other pointers are to live locals or NUL-terminated strings.
        Status::check(unsafe { function($($arg),*) })
    }};
}

impl Suites {
    /// # Safety
    /// `host` must be null or the host structure that the host gave to `setHost`.
    pub unsafe fn fetch(host: *const OfxHost) -> Result<Self> {
        // SAFETY: the caller guarantees the pointer.
        let host = unsafe { host.as_ref() }.ok_or(Status::MISSING_HOST_FEATURE)?;
        let fetch = host.fetchSuite.ok_or(Status::MISSING_HOST_FEATURE)?;
        // SAFETY: a suite pointer is null or points to the structure that its name and version define.
        unsafe {
            Ok(Self {
                effect: fetch(host.host, kOfxImageEffectSuite.as_ptr(), 1)
                    .cast::<OfxImageEffectSuiteV1>()
                    .as_ref()
                    .ok_or(Status::MISSING_HOST_FEATURE)?,
                property: fetch(host.host, kOfxPropertySuite.as_ptr(), 1)
                    .cast::<OfxPropertySuiteV1>()
                    .as_ref()
                    .ok_or(Status::MISSING_HOST_FEATURE)?,
            })
        }
    }

    pub fn effect_properties(self, effect: OfxImageEffectHandle) -> Result<Properties> {
        let mut set = ptr::null_mut();
        call!(self.effect, getPropertySet(effect, &mut set))?;
        Ok(Properties { suites: self, set })
    }

    pub fn properties(self, set: OfxPropertySetHandle) -> Properties {
        Properties { suites: self, set }
    }

    pub fn define_clip(self, effect: OfxImageEffectHandle, name: &CStr) -> Result<Properties> {
        let mut set = ptr::null_mut();
        call!(self.effect, clipDefine(effect, name.as_ptr(), &mut set))?;
        Ok(Properties { suites: self, set })
    }

    /// Fetches a clip's image; the host gets it back when the guard is dropped.
    pub fn clip_image(self, effect: OfxImageEffectHandle, clip: &CStr, time: f64) -> Result<ClipImage> {
        let mut handle = ptr::null_mut();
        call!(self.effect, clipGetHandle(effect, clip.as_ptr(), &mut handle, ptr::null_mut()))?;
        let mut set = ptr::null_mut();
        call!(self.effect, clipGetImage(handle, time, ptr::null(), &mut set))?;
        Ok(ClipImage(Properties { suites: self, set }))
    }

    /// Whether the user interrupted the render.
    pub fn aborted(self, effect: OfxImageEffectHandle) -> bool {
        // SAFETY: the handle comes from the host.
        self.effect.abort.is_some_and(|abort| unsafe { abort(effect) } != 0)
    }
}

#[derive(Clone, Copy)]
pub struct Properties {
    suites: Suites,
    set: OfxPropertySetHandle,
}

impl Properties {
    pub fn set_string(self, name: &CStr, index: c_int, value: &CStr) -> Result<()> {
        call!(self.suites.property, propSetString(self.set, name.as_ptr(), index, value.as_ptr()))
    }

    pub fn set_int(self, name: &CStr, value: c_int) -> Result<()> {
        call!(self.suites.property, propSetInt(self.set, name.as_ptr(), 0, value))
    }

    pub fn int(self, name: &CStr) -> Result<c_int> {
        let mut value = 0;
        call!(self.suites.property, propGetInt(self.set, name.as_ptr(), 0, &mut value))?;
        Ok(value)
    }

    pub fn double(self, name: &CStr) -> Result<f64> {
        let mut value = 0.0;
        call!(self.suites.property, propGetDouble(self.set, name.as_ptr(), 0, &mut value))?;
        Ok(value)
    }

    pub fn rect(self, name: &CStr) -> Result<OfxRectI> {
        let mut v = [0; 4];
        call!(self.suites.property, propGetIntN(self.set, name.as_ptr(), 4, v.as_mut_ptr()))?;
        Ok(OfxRectI { x1: v[0], y1: v[1], x2: v[2], y2: v[3] })
    }

    pub fn pointer(self, name: &CStr) -> Result<*mut c_void> {
        let mut value = ptr::null_mut();
        call!(self.suites.property, propGetPointer(self.set, name.as_ptr(), 0, &mut value))?;
        Ok(value)
    }

    pub fn string_is(self, name: &CStr, expected: &CStr) -> Result<bool> {
        let mut value = ptr::null_mut();
        call!(self.suites.property, propGetString(self.set, name.as_ptr(), 0, &mut value))?;
        // SAFETY: the host returns null or a NUL-terminated string that outlives this comparison.
        Ok(!value.is_null() && unsafe { CStr::from_ptr(value) } == expected)
    }
}

/// An image on loan from the host.
pub struct ClipImage(Properties);

impl ClipImage {
    pub fn properties(&self) -> Properties {
        self.0
    }
}

impl Drop for ClipImage {
    fn drop(&mut self) {
        if let Some(release) = self.0.suites.effect.clipReleaseImage {
            // SAFETY: `clipGetImage` returned this handle and it's released only here.
            unsafe { release(self.0.set) };
        }
    }
}
