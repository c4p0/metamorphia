//! The host's function suites behind safe-to-call wrappers.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
};

use metamorphia_core::DVec2;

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

/// What `OfxPluginEntryPoint` points to.
pub type EntryPoint =
    unsafe extern "C" fn(*const c_char, *const c_void, OfxPropertySetHandle, OfxPropertySetHandle) -> OfxStatus;

pub type Result<T> = std::result::Result<T, Status>;

/// The suites this plug-in uses. The host keeps them alive until it unloads the plug-in.
#[derive(Clone, Copy)]
pub struct Suites {
    effect: &'static OfxImageEffectSuiteV1,
    property: &'static OfxPropertySuiteV1,
    parameter: &'static OfxParameterSuiteV1,
    message: Option<&'static OfxMessageSuiteV1>,
    interact: Option<&'static OfxInteractSuiteV1>,
    draw: Option<&'static OfxDrawSuiteV1>,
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
                parameter: fetch(host.host, kOfxParameterSuite.as_ptr(), 1)
                    .cast::<OfxParameterSuiteV1>()
                    .as_ref()
                    .ok_or(Status::MISSING_HOST_FEATURE)?,
                message: fetch(host.host, kOfxMessageSuite.as_ptr(), 1).cast::<OfxMessageSuiteV1>().as_ref(),
                interact: fetch(host.host, kOfxInteractSuite.as_ptr(), 1).cast::<OfxInteractSuiteV1>().as_ref(),
                draw: fetch(host.host, kOfxDrawSuite.as_ptr(), 1).cast::<OfxDrawSuiteV1>().as_ref(),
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

    fn clip(self, effect: OfxImageEffectHandle, clip: &CStr) -> Result<OfxImageClipHandle> {
        let mut handle = ptr::null_mut();
        call!(self.effect, clipGetHandle(effect, clip.as_ptr(), &mut handle, ptr::null_mut()))?;
        Ok(handle)
    }

    pub fn clip_properties(self, effect: OfxImageEffectHandle, clip: &CStr) -> Result<Properties> {
        let handle = self.clip(effect, clip)?;
        let mut set = ptr::null_mut();
        call!(self.effect, clipGetPropertySet(handle, &mut set))?;
        Ok(Properties { suites: self, set })
    }

    /// The area that a clip covers, in canonical coordinates.
    pub fn clip_region(self, effect: OfxImageEffectHandle, clip: &CStr, time: f64) -> Result<OfxRectD> {
        let handle = self.clip(effect, clip)?;
        let mut region = OfxRectD { x1: 0.0, y1: 0.0, x2: 0.0, y2: 0.0 };
        call!(self.effect, clipGetRegionOfDefinition(handle, time, &mut region))?;
        Ok(region)
    }

    /// The parameters of an effect, or of its description.
    pub fn params(self, effect: OfxImageEffectHandle) -> Result<ParamSet> {
        let mut set = ptr::null_mut();
        call!(self.effect, getParamSet(effect, &mut set))?;
        Ok(ParamSet { suites: self, set })
    }

    /// Shows a message to the user, if the host can.
    pub fn message(self, effect: OfxImageEffectHandle, kind: &CStr, text: &str) {
        let Some(message) = self.message.and_then(|suite| suite.message) else { return };
        let text = CString::new(text.replace('\0', " ")).unwrap_or_default();
        // SAFETY: the handle comes from the host; the format takes one string.
        unsafe { message(effect.cast(), kind.as_ptr(), c"".as_ptr(), c"%s".as_ptr(), text.as_ptr()) };
    }

    /// Fetches a clip's image; the host gets it back when the guard is dropped.
    pub fn clip_image(self, effect: OfxImageEffectHandle, clip: &CStr, time: f64) -> Result<ClipImage> {
        let handle = self.clip(effect, clip)?;
        let mut set = ptr::null_mut();
        call!(self.effect, clipGetImage(handle, time, ptr::null(), &mut set))?;
        Ok(ClipImage(Properties { suites: self, set }))
    }

    /// Asks the host to draw an overlay again.
    pub fn redraw(self, interact: OfxInteractHandle) -> Result<()> {
        call!(self.interact.ok_or(Status::MISSING_HOST_FEATURE)?, interactRedraw(interact))
    }

    /// Where to draw, from the arguments of the draw action.
    pub fn canvas(self, args: Properties) -> Result<Canvas> {
        let suite = self.draw.ok_or(Status::REPLY_DEFAULT)?;
        Ok(Canvas { suite, context: args.pointer(kOfxInteractPropDrawContext)?.cast() })
    }

    pub fn can_draw(self) -> bool {
        self.draw.is_some()
    }

    /// Whether the user interrupted the render.
    pub fn aborted(self, effect: OfxImageEffectHandle) -> bool {
        // SAFETY: the handle comes from the host.
        self.effect.abort.is_some_and(|abort| unsafe { abort(effect) } != 0)
    }
}

/// Draws in the viewer, in canonical coordinates. Only valid during the draw action.
#[derive(Clone, Copy)]
pub struct Canvas {
    suite: &'static OfxDrawSuiteV1,
    context: OfxDrawContextHandle,
}

impl Canvas {
    pub fn pen(self, [r, g, b, a]: [f32; 4], width: f32) -> Result<()> {
        call!(self.suite, setColour(self.context, &OfxRGBAColourF { r, g, b, a }))?;
        call!(self.suite, setLineWidth(self.context, width))
    }

    pub fn ellipse(self, from: DVec2, to: DVec2) -> Result<()> {
        let corners = [from, to].map(|p| OfxPointD { x: p.x, y: p.y });
        call!(self.suite, draw(self.context, OfxDrawPrimitive_kOfxDrawPrimitiveEllipse, corners.as_ptr(), 2))
    }

    /// Text that begins at `at`.
    pub fn text(self, text: &CStr, at: DVec2) -> Result<()> {
        let alignment = (OfxDrawTextAlignment_kOfxDrawTextAlignmentLeft
            | OfxDrawTextAlignment_kOfxDrawTextAlignmentBaseline) as c_int;
        call!(self.suite, drawText(self.context, text.as_ptr(), &OfxPointD { x: at.x, y: at.y }, alignment))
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

    /// The function must not unwind.
    pub fn set_entry_point(self, name: &CStr, entry: EntryPoint) -> Result<()> {
        call!(self.suites.property, propSetPointer(self.set, name.as_ptr(), 0, entry as *mut c_void))
    }

    pub fn set_doubles(self, name: &CStr, values: &[f64]) -> Result<()> {
        call!(self.suites.property, propSetDoubleN(self.set, name.as_ptr(), values.len() as c_int, values.as_ptr()))
    }

    pub fn double2(self, name: &CStr) -> Result<[f64; 2]> {
        let mut v = [0.0; 2];
        call!(self.suites.property, propGetDoubleN(self.set, name.as_ptr(), 2, v.as_mut_ptr()))?;
        Ok(v)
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

    pub fn string(self, name: &CStr) -> Result<CString> {
        let mut value = ptr::null_mut();
        call!(self.suites.property, propGetString(self.set, name.as_ptr(), 0, &mut value))?;
        copy_string(value)
    }

    pub fn string_is(self, name: &CStr, expected: &CStr) -> Result<bool> {
        Ok(self.string(name)?.as_c_str() == expected)
    }
}

/// Copies a string that belongs to the host, which may change it later.
fn copy_string(value: *const c_char) -> Result<CString> {
    if value.is_null() {
        return Err(Status::FAILED);
    }
    // SAFETY: the host returns NUL-terminated strings, valid at least until the next call.
    Ok(unsafe { CStr::from_ptr(value) }.to_owned())
}

/// The parameters of one effect.
#[derive(Clone, Copy)]
pub struct ParamSet {
    suites: Suites,
    set: OfxParamSetHandle,
}

impl ParamSet {
    /// Only while the plug-in is being described.
    pub fn define(self, kind: &CStr, name: &CStr) -> Result<Properties> {
        let mut set = ptr::null_mut();
        call!(self.suites.parameter, paramDefine(self.set, kind.as_ptr(), name.as_ptr(), &mut set))?;
        Ok(Properties { suites: self.suites, set })
    }

    fn handle(self, name: &CStr) -> Result<(OfxParamHandle, Properties)> {
        let (mut param, mut set) = (ptr::null_mut(), ptr::null_mut());
        call!(self.suites.parameter, paramGetHandle(self.set, name.as_ptr(), &mut param, &mut set))?;
        Ok((param, Properties { suites: self.suites, set }))
    }

    /// The parameter, if it has one of the expected types. The value functions take C variadic
    /// arguments, so a wrong type would corrupt memory.
    fn typed(self, name: &CStr, kinds: &[&CStr]) -> Result<OfxParamHandle> {
        let (param, properties) = self.handle(name)?;
        let kind = properties.string(kOfxParamPropType)?;
        if kinds.contains(&kind.as_c_str()) { Ok(param) } else { Err(Status::FAILED) }
    }

    pub fn double(self, name: &CStr, time: f64) -> Result<f64> {
        let param = self.typed(name, &[kOfxParamTypeDouble])?;
        let mut value = 0.0f64;
        call!(self.suites.parameter, paramGetValueAtTime(param, time, &raw mut value))?;
        Ok(value)
    }

    pub fn double2(self, name: &CStr, time: f64) -> Result<[f64; 2]> {
        let param = self.typed(name, &[kOfxParamTypeDouble2D])?;
        let (mut x, mut y) = (0.0f64, 0.0f64);
        call!(self.suites.parameter, paramGetValueAtTime(param, time, &raw mut x, &raw mut y))?;
        Ok([x, y])
    }

    /// An integer, a choice's option or a boolean.
    pub fn int(self, name: &CStr, time: f64) -> Result<c_int> {
        let param = self.typed(name, INTEGERS)?;
        let mut value: c_int = 0;
        call!(self.suites.parameter, paramGetValueAtTime(param, time, &raw mut value))?;
        Ok(value)
    }

    pub fn string(self, name: &CStr, time: f64) -> Result<CString> {
        let param = self.typed(name, &[kOfxParamTypeString])?;
        let mut value: *mut c_char = ptr::null_mut();
        call!(self.suites.parameter, paramGetValueAtTime(param, time, &raw mut value))?;
        copy_string(value)
    }

    /// Replaces the value and any animation.
    pub fn set_double(self, name: &CStr, value: f64) -> Result<()> {
        let param = self.typed(name, &[kOfxParamTypeDouble])?;
        call!(self.suites.parameter, paramDeleteAllKeys(param))?;
        call!(self.suites.parameter, paramSetValue(param, value))
    }

    /// Replaces the value and any animation.
    pub fn set_double2(self, name: &CStr, [x, y]: [f64; 2]) -> Result<()> {
        let param = self.typed(name, &[kOfxParamTypeDouble2D])?;
        call!(self.suites.parameter, paramDeleteAllKeys(param))?;
        call!(self.suites.parameter, paramSetValue(param, x, y))
    }

    /// Changes the value, or the key at `time` if the parameter is animated.
    pub fn move_double2(self, name: &CStr, time: f64, [x, y]: [f64; 2]) -> Result<()> {
        let param = self.typed(name, &[kOfxParamTypeDouble2D])?;
        let mut keys = 0;
        call!(self.suites.parameter, paramGetNumKeys(param, &mut keys))?;
        if keys > 0 {
            call!(self.suites.parameter, paramSetValueAtTime(param, time, x, y))
        } else {
            call!(self.suites.parameter, paramSetValue(param, x, y))
        }
    }

    pub fn set_int(self, name: &CStr, value: c_int) -> Result<()> {
        let param = self.typed(name, INTEGERS)?;
        call!(self.suites.parameter, paramSetValue(param, value))
    }

    pub fn set_string(self, name: &CStr, value: &CStr) -> Result<()> {
        let param = self.typed(name, &[kOfxParamTypeString])?;
        call!(self.suites.parameter, paramSetValue(param, value.as_ptr()))
    }

    pub fn set_hidden(self, name: &CStr, hidden: bool) -> Result<()> {
        self.handle(name)?.1.set_int(kOfxParamPropSecret, hidden.into())
    }

    /// The changes until `end_edit` are one undo step.
    pub fn begin_edit(self, label: &CStr) -> Result<()> {
        call!(self.suites.parameter, paramEditBegin(self.set, label.as_ptr()))
    }

    pub fn end_edit(self) -> Result<()> {
        call!(self.suites.parameter, paramEditEnd(self.set))
    }

    /// Makes the changes in `edit` one undo step.
    pub fn edit(self, label: &CStr, edit: impl FnOnce() -> Result<()>) -> Result<()> {
        self.begin_edit(label)?;
        let result = edit();
        self.end_edit()?;
        result
    }

    pub fn properties(self, name: &CStr) -> Result<Properties> {
        Ok(self.handle(name)?.1)
    }
}

const INTEGERS: &[&CStr] = &[kOfxParamTypeInteger, kOfxParamTypeChoice, kOfxParamTypeBoolean];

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
