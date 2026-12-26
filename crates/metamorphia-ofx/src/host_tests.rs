//! Runs the plug-in in a small OFX host, to try what real hosts do rarely: proxies, partial
//! windows, endless clips, missing images.

// SAFETY, for the whole file: the plug-in only gets handles made from live references below, and
// the tests keep the values alive for longer than the calls. Names and strings end in NUL.
#![allow(clippy::undocumented_unsafe_blocks)]

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_void},
    mem::{transmute, zeroed},
    ptr,
    sync::{Mutex, Once, PoisonError},
};

use metamorphia_core::{DVec2, Filter, Image, MorphParams, MorphSpec, PointPair, render};

use crate::{params, plugin, sys::*};

const OK: c_int = 0;
const FAILED: c_int = 1;
const REPLY_DEFAULT: c_int = 14;
const UNKNOWN: c_int = 3;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(c_int),
    Double(f64),
    Text(CString),
    Pointer(*mut c_void),
}
use Value::{Double, Int, Pointer, Text};

#[derive(Default)]
struct Props(RefCell<HashMap<CString, Vec<Value>>>);

impl Props {
    fn with(values: &[(&CStr, Vec<Value>)]) -> Self {
        Self(RefCell::new(values.iter().map(|(k, v)| (CString::from(*k), v.clone())).collect()))
    }

    fn get(&self, name: &CStr) -> Vec<Value> {
        self.0.borrow().get(name).cloned().unwrap_or_default()
    }

    fn set(&self, name: &CStr, index: usize, value: Value) {
        let mut map = self.0.borrow_mut();
        let values = map.entry(name.into()).or_default();
        values.resize(values.len().max(index + 1), value.clone());
        values[index] = value;
    }

    fn handle(&self) -> OfxPropertySetHandle {
        ptr::from_ref(self).cast_mut().cast()
    }
}

struct Param {
    kind: CString,
    props: Props,
    value: RefCell<Value>,
    /// The second number of a 2D parameter.
    y: Cell<f64>,
    /// Times of the keys that were set.
    keys: RefCell<Vec<f64>>,
}

struct Clip {
    props: Props,
    region: OfxRectD,
    /// `None` when nothing can be delivered.
    image: Option<Props>,
    on_loan: Cell<i32>,
}

#[derive(Default)]
struct Effect {
    props: Props,
    params: RefCell<HashMap<CString, Box<Param>>>,
    clips: RefCell<HashMap<CString, Box<Clip>>>,
    abort: bool,
    /// Edits begun and not ended, and all edits.
    edits: Cell<(i32, i32)>,
}

unsafe fn at<'a, T, H>(handle: *mut H) -> &'a T {
    unsafe { &*handle.cast::<T>() }
}
unsafe fn name<'a>(p: *const c_char) -> &'a CStr {
    unsafe { CStr::from_ptr(p) }
}

/// Resolve 21.1 doesn't know these, and drops a plug-in that insists.
const REFUSED: [&CStr; 3] =
    [kOfxPropPluginDescription, kOfxParamPropDefaultCoordinateSystem, kOfxParamPropUseHostOverlayHandle];

unsafe extern "C" fn set_string(p: OfxPropertySetHandle, n: *const c_char, i: c_int, v: *const c_char) -> c_int {
    // SAFETY: as below.
    if REFUSED.contains(&unsafe { name(n) }) {
        return UNKNOWN;
    }
    unsafe { at::<Props, _>(p).set(name(n), i as usize, Text(name(v).into())) };
    OK
}
unsafe extern "C" fn set_int(p: OfxPropertySetHandle, n: *const c_char, i: c_int, v: c_int) -> c_int {
    // SAFETY: as below.
    if REFUSED.contains(&unsafe { name(n) }) {
        return UNKNOWN;
    }
    unsafe { at::<Props, _>(p).set(name(n), i as usize, Int(v)) };
    OK
}
/// Held by tests that change what is shown: every open overlay hears of it.
static OVERLAYS: Mutex<()> = Mutex::new(());

thread_local! {
    /// Nuke 17 has the draw suite but not the overlay property made for it.
    static OLD_OVERLAYS: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "C" fn set_pointer(p: OfxPropertySetHandle, n: *const c_char, i: c_int, v: *mut c_void) -> c_int {
    if OLD_OVERLAYS.get() && unsafe { name(n) } == kOfxImageEffectPluginPropOverlayInteractV2 {
        return UNKNOWN;
    }
    unsafe { at::<Props, _>(p).set(name(n), i as usize, Pointer(v)) };
    OK
}
unsafe extern "C" fn set_doubles(p: OfxPropertySetHandle, n: *const c_char, count: c_int, v: *const f64) -> c_int {
    for i in 0..count as usize {
        unsafe { at::<Props, _>(p).set(name(n), i, Double(*v.add(i))) };
    }
    OK
}

macro_rules! getters {
    ($($one:ident $many:ident $variant:ident $type:ty;)*) => {$(
        unsafe extern "C" fn $many(p: OfxPropertySetHandle, n: *const c_char, count: c_int, out: *mut $type) -> c_int {
            let values = unsafe { at::<Props, _>(p).get(name(n)) };
            if values.len() < count as usize { return UNKNOWN; }
            for (i, value) in values.iter().take(count as usize).enumerate() {
                let $variant(value) = value else { return UNKNOWN };
                unsafe { *out.add(i) = *value };
            }
            OK
        }
        unsafe extern "C" fn $one(p: OfxPropertySetHandle, n: *const c_char, _: c_int, out: *mut $type) -> c_int {
            unsafe { $many(p, n, 1, out) }
        }
    )*};
}
getters! {
    get_int get_ints Int c_int;
    get_double get_doubles Double f64;
    get_pointer get_pointers Pointer *mut c_void;
}
unsafe extern "C" fn get_string(p: OfxPropertySetHandle, n: *const c_char, _: c_int, out: *mut *mut c_char) -> c_int {
    match unsafe { at::<Props, _>(p) }.0.borrow().get(unsafe { name(n) }).and_then(|v| v.first()) {
        Some(Text(text)) => unsafe { *out = text.as_ptr().cast_mut() },
        _ => return UNKNOWN,
    }
    OK
}

unsafe extern "C" fn effect_props(e: OfxImageEffectHandle, out: *mut OfxPropertySetHandle) -> c_int {
    unsafe { *out = at::<Effect, _>(e).props.handle() };
    OK
}
unsafe extern "C" fn param_set(e: OfxImageEffectHandle, out: *mut OfxParamSetHandle) -> c_int {
    unsafe { *out = e.cast() };
    OK
}
unsafe extern "C" fn clip_define(e: OfxImageEffectHandle, n: *const c_char, out: *mut OfxPropertySetHandle) -> c_int {
    let region = OfxRectD { x1: 0.0, y1: 0.0, x2: 0.0, y2: 0.0 };
    let clip = Box::new(Clip { props: Props::default(), region, image: None, on_loan: Cell::new(0) });
    unsafe {
        *out = clip.props.handle();
        at::<Effect, _>(e).clips.borrow_mut().insert(name(n).into(), clip);
    }
    OK
}
unsafe extern "C" fn clip_handle(
    e: OfxImageEffectHandle,
    n: *const c_char,
    out: *mut OfxImageClipHandle,
    _: *mut OfxPropertySetHandle,
) -> c_int {
    let clips = unsafe { at::<Effect, _>(e) }.clips.borrow();
    let Some(clip) = clips.get(unsafe { name(n) }) else { return UNKNOWN };
    unsafe { *out = ptr::from_ref::<Clip>(clip).cast_mut().cast() };
    OK
}
unsafe extern "C" fn clip_props(c: OfxImageClipHandle, out: *mut OfxPropertySetHandle) -> c_int {
    unsafe { *out = at::<Clip, _>(c).props.handle() };
    OK
}
unsafe extern "C" fn clip_region(c: OfxImageClipHandle, _: f64, out: *mut OfxRectD) -> c_int {
    unsafe { *out = at::<Clip, _>(c).region };
    OK
}
unsafe extern "C" fn clip_image(
    c: OfxImageClipHandle,
    _: f64,
    _: *const OfxRectD,
    out: *mut OfxPropertySetHandle,
) -> c_int {
    let clip = unsafe { at::<Clip, _>(c) };
    let Some(image) = &clip.image else { return FAILED };
    clip.on_loan.set(clip.on_loan.get() + 1);
    image.set(c"clip", 0, Pointer(c.cast()));
    unsafe { *out = image.handle() };
    OK
}
unsafe extern "C" fn release(image: OfxPropertySetHandle) -> c_int {
    let Pointer(clip) = unsafe { at::<Props, _>(image) }.get(c"clip")[0] else { return FAILED };
    let clip = unsafe { at::<Clip, _>(clip) };
    clip.on_loan.set(clip.on_loan.get() - 1);
    OK
}
unsafe extern "C" fn abort(e: OfxImageEffectHandle) -> c_int {
    unsafe { at::<Effect, _>(e) }.abort.into()
}

unsafe extern "C" fn param_define(
    e: OfxParamSetHandle,
    kind: *const c_char,
    n: *const c_char,
    out: *mut OfxPropertySetHandle,
) -> c_int {
    let (kind, n) = unsafe { (name(kind), name(n)) };
    let props = Props::with(&[(kOfxParamPropType, vec![Text(kind.into())])]);
    let value = RefCell::new(Text(c"".into()));
    let param = Box::new(Param { kind: kind.into(), props, value, y: Cell::new(0.0), keys: RefCell::default() });
    unsafe { *out = param.props.handle() };
    let before = unsafe { at::<Effect, _>(e) }.params.borrow_mut().insert(n.into(), param);
    if before.is_some() { FAILED } else { OK }
}
unsafe extern "C" fn param_handle(
    e: OfxParamSetHandle,
    n: *const c_char,
    out: *mut OfxParamHandle,
    props: *mut OfxPropertySetHandle,
) -> c_int {
    let params = unsafe { at::<Effect, _>(e) }.params.borrow();
    let Some(param) = params.get(unsafe { name(n) }) else { return UNKNOWN };
    unsafe {
        *out = ptr::from_ref::<Param>(param).cast_mut().cast();
        *props = param.props.handle();
    }
    OK
}
/// Stands for a variadic function: on this platform the pointers arrive in the same registers.
unsafe extern "C" fn param_get(p: OfxParamHandle, _: f64, x: *mut c_void, y: *mut c_void) -> c_int {
    let param = unsafe { at::<Param, _>(p) };
    unsafe {
        match &*param.value.borrow() {
            Int(v) => *x.cast() = *v,
            Double(v) => *x.cast() = *v,
            Text(v) => *x.cast() = v.as_ptr(),
            Pointer(_) => return FAILED,
        }
        if param.kind.as_c_str() == kOfxParamTypeDouble2D {
            *y.cast() = param.y.get();
        }
    }
    OK
}
/// Also for a variadic function: integers and doubles arrive in separate registers.
unsafe extern "C" fn param_set_value(p: OfxParamHandle, word: usize, x: f64, y: f64) -> c_int {
    let param = unsafe { at::<Param, _>(p) };
    let mut value = param.value.borrow_mut();
    *value = match &*value {
        Int(_) => Int(word as c_int),
        Double(_) => Double(x),
        _ => Text(unsafe { name(word as *const c_char) }.into()),
    };
    param.y.set(y);
    OK
}
unsafe extern "C" fn delete_keys(_: OfxParamHandle) -> c_int {
    OK
}
unsafe extern "C" fn count_keys(p: OfxParamHandle, out: *mut u32) -> c_int {
    unsafe { *out = at::<Param, _>(p).keys.borrow().len() as u32 };
    OK
}
/// See `param_set_value`. The time takes the first of the registers for doubles.
unsafe extern "C" fn param_set_key(p: OfxParamHandle, time: f64, word: usize, x: f64, y: f64) -> c_int {
    unsafe {
        at::<Param, _>(p).keys.borrow_mut().push(time);
        param_set_value(p, word, x, y)
    }
}
unsafe extern "C" fn edit_begin(e: OfxParamSetHandle, _: *const c_char) -> c_int {
    let edits = unsafe { &at::<Effect, _>(e).edits };
    edits.set((edits.get().0 + 1, edits.get().1 + 1));
    OK
}
unsafe extern "C" fn edit_end(e: OfxParamSetHandle) -> c_int {
    let edits = unsafe { &at::<Effect, _>(e).edits };
    edits.set((edits.get().0 - 1, edits.get().1));
    OK
}

/// What an overlay drew, and how often it asked to be drawn again.
#[derive(Default)]
struct Interact {
    ellipses: RefCell<Vec<[f64; 4]>>,
    texts: RefCell<Vec<CString>>,
    redraws: Cell<i32>,
}

unsafe extern "C" fn redraw(i: OfxInteractHandle) -> c_int {
    let redraws = unsafe { &at::<Interact, _>(i).redraws };
    redraws.set(redraws.get() + 1);
    OK
}
unsafe extern "C" fn pen_colour(_: OfxDrawContextHandle, _: *const OfxRGBAColourF) -> c_int {
    OK
}
unsafe extern "C" fn pen_width(_: OfxDrawContextHandle, _: f32) -> c_int {
    OK
}
unsafe extern "C" fn draw_shape(c: OfxDrawContextHandle, kind: u32, p: *const OfxPointD, n: c_int) -> c_int {
    assert_eq!((kind, n), (OfxDrawPrimitive_kOfxDrawPrimitiveEllipse, 2));
    let (from, to) = unsafe { (&*p, &*p.add(1)) };
    unsafe { at::<Interact, _>(c) }.ellipses.borrow_mut().push([from.x, from.y, to.x, to.y]);
    OK
}
unsafe extern "C" fn draw_text(c: OfxDrawContextHandle, t: *const c_char, _: *const OfxPointD, _: c_int) -> c_int {
    unsafe { at::<Interact, _>(c).texts.borrow_mut().push(name(t).into()) };
    OK
}

unsafe extern "C" fn fetch(_: OfxPropertySetHandle, n: *const c_char, _: c_int) -> *const c_void {
    let n = unsafe { name(n) };
    // SAFETY: every member of a suite is an optional function, for which zero is `None`.
    if n == kOfxPropertySuite {
        let mut s: OfxPropertySuiteV1 = unsafe { zeroed() };
        s.propSetString = Some(set_string);
        s.propSetInt = Some(set_int);
        s.propSetPointer = Some(set_pointer);
        s.propSetDoubleN = Some(set_doubles);
        s.propGetString = Some(get_string);
        s.propGetInt = Some(get_int);
        s.propGetIntN = Some(get_ints);
        s.propGetDouble = Some(get_double);
        s.propGetDoubleN = Some(get_doubles);
        s.propGetPointer = Some(get_pointer);
        ptr::from_ref(Box::leak(Box::new(s))).cast()
    } else if n == kOfxImageEffectSuite {
        let mut s: OfxImageEffectSuiteV1 = unsafe { zeroed() };
        s.getPropertySet = Some(effect_props);
        s.getParamSet = Some(param_set);
        s.clipDefine = Some(clip_define);
        s.clipGetHandle = Some(clip_handle);
        s.clipGetPropertySet = Some(clip_props);
        s.clipGetImage = Some(clip_image);
        s.clipReleaseImage = Some(release);
        s.clipGetRegionOfDefinition = Some(clip_region);
        s.abort = Some(abort);
        ptr::from_ref(Box::leak(Box::new(s))).cast()
    } else if n == kOfxParameterSuite {
        let mut s: OfxParameterSuiteV1 = unsafe { zeroed() };
        s.paramDefine = Some(param_define);
        s.paramGetHandle = Some(param_handle);
        // SAFETY: see the two functions.
        unsafe {
            s.paramGetValueAtTime = Some(transmute::<
                unsafe extern "C" fn(OfxParamHandle, f64, *mut c_void, *mut c_void) -> c_int,
                unsafe extern "C" fn(OfxParamHandle, f64, ...) -> c_int,
            >(param_get));
            s.paramSetValue = Some(transmute::<
                unsafe extern "C" fn(OfxParamHandle, usize, f64, f64) -> c_int,
                unsafe extern "C" fn(OfxParamHandle, ...) -> c_int,
            >(param_set_value));
            s.paramSetValueAtTime = Some(transmute::<
                unsafe extern "C" fn(OfxParamHandle, f64, usize, f64, f64) -> c_int,
                unsafe extern "C" fn(OfxParamHandle, f64, ...) -> c_int,
            >(param_set_key));
        }
        s.paramGetNumKeys = Some(count_keys);
        s.paramDeleteAllKeys = Some(delete_keys);
        s.paramEditBegin = Some(edit_begin);
        s.paramEditEnd = Some(edit_end);
        ptr::from_ref(Box::leak(Box::new(s))).cast()
    } else if n == kOfxInteractSuite {
        let mut s: OfxInteractSuiteV1 = unsafe { zeroed() };
        s.interactRedraw = Some(redraw);
        ptr::from_ref(Box::leak(Box::new(s))).cast()
    } else if n == kOfxDrawSuite {
        let mut s: OfxDrawSuiteV1 = unsafe { zeroed() };
        s.setColour = Some(pen_colour);
        s.setLineWidth = Some(pen_width);
        s.draw = Some(draw_shape);
        s.drawText = Some(draw_text);
        ptr::from_ref(Box::leak(Box::new(s))).cast()
    } else {
        ptr::null()
    }
}

fn call(action: &CStr, effect: &Effect, args: &Props, out: &Props) -> c_int {
    let entry = unsafe { &*plugin::descriptor() }.mainEntry.unwrap();
    unsafe { entry(action.as_ptr(), ptr::from_ref(effect).cast(), args.handle(), out.handle()) }
}

/// An instance of the plug-in with its parameters at their defaults.
fn instance() -> Effect {
    static LOAD: Once = Once::new();
    LOAD.call_once(|| {
        let host = Box::leak(Box::new(OfxHost { host: ptr::null_mut(), fetchSuite: Some(fetch) }));
        unsafe { (*plugin::descriptor()).setHost.unwrap()(host) };
        assert_eq!(call(kOfxActionLoad, &Effect::default(), &Props::default(), &Props::default()), OK);
    });
    let (effect, none) = (Effect::default(), Props::default());
    assert_eq!(call(kOfxActionDescribe, &effect, &none, &none), OK);
    assert_eq!(call(kOfxImageEffectActionDescribeInContext, &effect, &none, &none), OK);
    for param in effect.params.borrow().values() {
        // Nuke never shows again what is declared as hidden.
        assert!(param.props.get(kOfxParamPropSecret).is_empty());
        let kind = param.kind.as_c_str();
        let default = param.props.get(kOfxParamPropDefault).first().cloned();
        let whole = [kOfxParamTypeInteger, kOfxParamTypeBoolean, kOfxParamTypeChoice].contains(&kind);
        let fallback = if whole { Int(0) } else { Text(c"".into()) };
        *param.value.borrow_mut() = default.unwrap_or(fallback);
    }
    assert_eq!(call(kOfxActionCreateInstance, &effect, &none, &none), OK);
    effect
}

impl Effect {
    fn set(&self, n: &CStr, value: Value) {
        *self.params.borrow()[n].value.borrow_mut() = value;
    }

    fn set_point(&self, n: &str, [x, y]: [f64; 2]) {
        self.set(&CString::new(n).unwrap(), Double(x));
        self.params.borrow()[CString::new(n).unwrap().as_c_str()].y.set(y);
    }

    fn value(&self, n: &CStr) -> Value {
        self.params.borrow()[n].value.borrow().clone()
    }

    fn point(&self, n: &CStr) -> [f64; 2] {
        let Double(x) = self.value(n) else { panic!("{n:?} isn't a point") };
        [x, self.params.borrow()[n].y.get()]
    }

    /// Connects a clip. `region` is in canonical coordinates.
    fn connect(&self, n: &CStr, region: OfxRectD, aspect: f64, image: Option<Props>) {
        let premultiplied = Text(kOfxImagePreMultiplied.into());
        let props = Props::with(&[
            (kOfxImageClipPropConnected, vec![Int(1)]),
            (kOfxImagePropPixelAspectRatio, vec![Double(aspect)]),
            (kOfxImageEffectPropPreMultiplication, vec![premultiplied]),
        ]);
        let clip = Clip { props, region, image, on_loan: Cell::new(0) };
        self.clips.borrow_mut().insert(n.into(), Box::new(clip));
    }

    fn change(&self, n: &CStr) -> c_int {
        let args = Props::with(&[
            (kOfxPropType, vec![Text(kOfxTypeParameter.into())]),
            (kOfxPropName, vec![Text(n.into())]),
            (kOfxPropTime, vec![Double(1.0)]),
            (kOfxPropChangeReason, vec![Text(kOfxChangeUserEdited.into())]),
        ]);
        call(kOfxActionInstanceChanged, self, &args, &Props::default())
    }

    fn render(&self, window: OfxRectI) -> c_int {
        let args =
            Props::with(&[(kOfxPropTime, vec![Double(1.0)]), (kOfxImageEffectPropRenderWindow, integers(window))]);
        let status = call(kOfxImageEffectActionRender, self, &args, &Props::default());
        for (n, clip) in self.clips.borrow().iter() {
            assert_eq!(clip.on_loan.get(), 0, "{n:?} wasn't given back");
        }
        status
    }
}

fn integers(r: OfxRectI) -> Vec<Value> {
    [r.x1, r.y1, r.x2, r.y2].map(Int).to_vec()
}

/// Host memory for the pixels in `bounds`, rows from the bottom up.
struct Memory {
    pixels: Vec<[f32; 4]>,
    bounds: OfxRectI,
}

impl Memory {
    /// `image` with its bottom left pixel at `x`, `y`.
    fn holding(image: &Image, x: i32, y: i32) -> Self {
        let bounds = OfxRectI { x1: x, y1: y, x2: x + image.width() as i32, y2: y + image.height() as i32 };
        Self { pixels: image.pixels().chunks_exact(image.width()).rev().flatten().copied().collect(), bounds }
    }

    fn props(&mut self, region: OfxRectI, scale: f64, aspect: f64) -> Props {
        let text = |t: &CStr| vec![Text(t.into())];
        Props::with(&[
            (kOfxImageEffectPropPixelDepth, text(kOfxBitDepthFloat)),
            (kOfxImageEffectPropComponents, text(kOfxImageComponentRGBA)),
            (kOfxImageEffectPropPreMultiplication, text(kOfxImagePreMultiplied)),
            (kOfxImagePropData, vec![Pointer(self.pixels.as_mut_ptr().cast())]),
            (kOfxImagePropBounds, integers(self.bounds)),
            (kOfxImagePropRowBytes, vec![Int((self.bounds.x2 - self.bounds.x1) * 16)]),
            (kOfxImagePropRegionOfDefinition, integers(region)),
            (kOfxImageEffectPropRenderScale, vec![Double(scale), Double(scale)]),
            (kOfxImagePropPixelAspectRatio, vec![Double(aspect)]),
        ])
    }
}

fn picture(w: usize, h: usize, seed: usize) -> Image {
    let wave = |v: usize| 0.5 + 0.5 * (v as f32 * 0.37).sin();
    Image::from_fn(w, h, |x, y| [wave(x * 3 + seed), wave(y * 5 + seed), wave(x * y), 1.0]).unwrap()
}

const A: &CStr = kOfxImageEffectSimpleSourceClipName;
const B: &CStr = c"SourceB";
const OUTPUT: &CStr = kOfxImageEffectOutputClipName;

/// Renders with images at `scale` and pixels `aspect` wide, and compares with the core's render.
fn compare(scale: f64, aspect: f64, endless_b: bool) {
    let (a, b) = (picture(48, 36, 0), picture(60, 30, 9));
    // Points in the pixels of the images, from the top left.
    let pairs = [([10.0, 9.0], [15.0, 6.0]), ([30.0, 20.0], [33.0, 21.0]), ([20.0, 30.0], [31.0, 24.0])];
    let effect = instance();
    let canonical = |r: OfxRectI| OfxRectD {
        x1: f64::from(r.x1) * aspect / scale,
        y1: f64::from(r.y1) / scale,
        x2: f64::from(r.x2) * aspect / scale,
        y2: f64::from(r.y2) / scale,
    };
    let (mut memory_a, mut memory_b) = (Memory::holding(&a, 7, -4), Memory::holding(&b, -20, 11));
    let (region_a, region_b) = (memory_a.bounds, memory_b.bounds);
    for (i, (pa, pb)) in pairs.iter().enumerate() {
        for (side, r, p) in [('a', region_a, pa), ('b', region_b, pb)] {
            let (x, y) = (f64::from(r.x1) + p[0], f64::from(r.y2) - p[1]);
            effect.set_point(&format!("{side}{}", i + 1), [x * aspect / scale, y / scale]);
        }
    }
    let everything = OfxRectI { x1: i32::MIN, y1: i32::MIN, x2: i32::MAX, y2: i32::MAX };
    let shown_b = if endless_b { everything } else { region_b };
    effect.connect(A, canonical(region_a), aspect, Some(memory_a.props(region_a, scale, aspect)));
    effect.connect(B, canonical(shown_b), aspect, Some(memory_b.props(shown_b, scale, aspect)));
    let mut memory = Memory { pixels: vec![[9.0; 4]; 48 * 36], bounds: region_a };
    effect.connect(OUTPUT, canonical(region_a), aspect, Some(memory.props(region_a, scale, aspect)));
    effect.set(params::COUNT, Int(3));
    effect.set(params::SHAPE, Double(0.4));
    // The host asks for a part of the frame.
    let window = OfxRectI { x1: 12, y1: 0, x2: 50, y2: 32 };
    assert_eq!(effect.render(window), OK);

    let pair = |(id, (a, b)): (u32, &([f64; 2], [f64; 2]))| PointPair {
        id,
        a: DVec2::from_array(*a),
        b: DVec2::from_array(*b),
        enabled: true,
    };
    let spec = MorphSpec { pairs: (0..).zip(&pairs).map(pair).collect(), ..Default::default() };
    let params = MorphParams { filter: Filter::Bicubic, ..MorphParams::linked(0.4) };
    let expected = Memory::holding(&render(&a, &b, &spec, params).unwrap(), 7, -4);
    for (i, (got, wanted)) in memory.pixels.iter().zip(&expected.pixels).enumerate() {
        let (x, y) = (7 + (i % 48) as i32, -4 + (i / 48) as i32);
        let inside = (12..50).contains(&x) && (0..32).contains(&y);
        let wanted = if inside { *wanted } else { [9.0; 4] };
        let near = got.iter().zip(wanted).all(|(g, w)| (g - w).abs() < 1e-4);
        assert!(near, "scale {scale}, aspect {aspect}, pixel {x} {y}: {got:?} {wanted:?}");
    }
}

#[test]
fn renders_like_the_core() {
    compare(1.0, 1.0, false);
}

#[test]
fn renders_proxies_and_wide_pixels() {
    compare(0.5, 1.0, false);
    compare(1.0, 2.0, false);
    compare(0.25, 1.5, false);
}

#[test]
fn a_clip_without_end_counts_as_what_was_delivered() {
    compare(1.0, 1.0, true);
}

#[test]
fn a_missing_image_or_an_abort_gives_everything_back() {
    let square = OfxRectI { x1: 0, y1: 0, x2: 8, y2: 8 };
    let region = OfxRectD { x1: 0.0, y1: 0.0, x2: 8.0, y2: 8.0 };
    let mut effect = instance();
    let (mut a, mut b) = (Memory::holding(&picture(8, 8, 0), 0, 0), Memory::holding(&picture(8, 8, 3), 0, 0));
    effect.connect(A, region, 1.0, Some(a.props(square, 1.0, 1.0)));
    effect.connect(B, region, 1.0, None);
    assert_eq!(effect.render(square), FAILED);
    effect.connect(B, region, 1.0, Some(b.props(square, 1.0, 1.0)));
    effect.abort = true;
    assert_eq!(effect.render(square), OK);
}

#[test]
fn only_the_start_of_the_morph_is_identity() {
    let effect = instance();
    effect.connect(A, OfxRectD { x1: 0.0, y1: 0.0, x2: 8.0, y2: 8.0 }, 1.0, None);
    let (args, out) = (Props::with(&[(kOfxPropTime, vec![Double(1.0)])]), Props::default());
    assert_eq!(call(kOfxImageEffectActionIsIdentity, &effect, &args, &out), OK);
    assert_eq!(out.get(kOfxPropName), [Text(A.into())]);
    effect.set(params::SHAPE, Double(0.1));
    assert_eq!(call(kOfxImageEffectActionIsIdentity, &effect, &args, &out), REPLY_DEFAULT);
}

#[test]
fn importing_replaces_all_points() {
    let _alone = OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner);
    let effect = instance();
    let region = OfxRectD { x1: 0.0, y1: 0.0, x2: 100.0, y2: 80.0 };
    effect.connect(A, region, 1.0, None);
    effect.connect(B, region, 1.0, None);
    for i in 1..=5 {
        effect.set_point(&format!("a{i}"), [11.0, 11.0]);
        effect.set_point(&format!("b{i}"), [12.0, 12.0]);
    }
    let path = std::env::temp_dir().join(format!("metamorphia-import-{}.mmph.json", std::process::id()));
    let text = r#"{"schema_version": 1, "spec": {"lambda": 50, "pin": "corners",
        "pairs": [{"id": 0, "a": [10, 20], "b": [30, 40]}]}}"#;
    std::fs::write(&path, text).unwrap();
    effect.set(params::FILE, Text(CString::new(path.to_str().unwrap()).unwrap()));
    assert_eq!(effect.change(params::IMPORT), OK);
    std::fs::remove_file(&path).unwrap();
    assert_eq!((effect.value(params::COUNT), effect.value(params::SMOOTHING)), (Int(1), Double(50.0)));
    assert_eq!((effect.point(c"a1"), effect.point(c"b1")), ([10.0, 60.0], [30.0, 40.0]));
    // The host would refuse a value beyond the parameter's own limit.
    let limit = effect.params.borrow()[params::SMOOTHING].props.get(kOfxParamPropMax);
    assert!(matches!(limit[..], [Double(max)] if max >= 50.0));

    // One pair more is a new one near the middle, not one from before the import.
    effect.set(params::COUNT, Int(2));
    assert_eq!(effect.change(params::COUNT), OK);
    let [x, y] = effect.point(c"a2");
    assert!((x - 50.0).abs() < 10.0 && (y - 40.0).abs() < 10.0, "{x} {y}");
    let hidden = |n: &CStr| effect.params.borrow()[n].props.get(kOfxParamPropSecret);
    assert_eq!((hidden(c"a2"), hidden(c"a3")), (vec![Int(0)], vec![Int(1)]));
}

#[test]
fn hosts_get_the_overlay_that_they_know() {
    let [v1, v2] = [kOfxImageEffectPluginPropOverlayInteractV1, kOfxImageEffectPluginPropOverlayInteractV2];
    let known = |effect: Effect| [v1, v2].map(|n| !effect.props.get(n).is_empty());
    assert_eq!(known(instance()), [false, true]);
    OLD_OVERLAYS.set(true);
    assert_eq!(known(instance()), [true, false]);
    OLD_OVERLAYS.set(false);
}

#[test]
fn handles_can_be_dragged_where_the_host_draws_none() {
    let _alone = OVERLAYS.lock().unwrap_or_else(PoisonError::into_inner);
    let effect = instance();
    let Pointer(entry) = effect.props.get(kOfxImageEffectPluginPropOverlayInteractV2)[0] else { panic!() };
    let entry = unsafe { transmute::<*mut c_void, crate::suites::EntryPoint>(entry) };
    let interact = Interact::default();
    let handle: *const c_void = ptr::from_ref(&interact).cast();
    // One pixel of the viewer covers 2 x 4 units.
    let act = |action: &CStr, [x, y]: [f64; 2]| {
        let args = Props::with(&[
            (kOfxPropEffectInstance, vec![Pointer(ptr::from_ref(&effect).cast_mut().cast())]),
            (kOfxPropTime, vec![Double(7.0)]),
            (kOfxInteractPropPixelScale, vec![Double(2.0), Double(4.0)]),
            (kOfxInteractPropPenPosition, vec![Double(x), Double(y)]),
            (kOfxInteractPropDrawContext, vec![Pointer(handle.cast_mut())]),
        ]);
        unsafe { entry(action.as_ptr(), handle, args.handle(), ptr::null_mut()) }
    };
    let (down, motion, up) = (kOfxInteractActionPenDown, kOfxInteractActionPenMotion, kOfxInteractActionPenUp);
    assert_eq!(act(kOfxActionDescribe, [0.0; 2]), OK);
    assert_eq!(act(kOfxActionCreateInstance, [0.0; 2]), OK);
    assert_eq!((effect.change(params::SHOW), interact.redraws.get()), (OK, 1));

    effect.set(params::COUNT, Int(2));
    for (n, p) in [("a1", [100.0, 200.0]), ("b1", [100.0, 200.0]), ("a2", [400.0, 200.0]), ("b2", [420.0, 300.0])] {
        effect.set_point(n, p);
    }
    // Hidden pairs aren't drawn. The first pair comes last, on top.
    assert_eq!(act(kOfxInteractActionDraw, [0.0; 2]), OK);
    assert_eq!(interact.ellipses.borrow().len(), 2 * 4);
    assert_eq!(interact.ellipses.borrow().last(), Some(&[88.0, 176.0, 112.0, 224.0]));
    assert!(interact.texts.borrow().contains(&c"B2".into()) && !interact.texts.borrow().contains(&c"A3".into()));

    // Too far away: the viewer's own tools get the pen.
    for action in [down, motion, up] {
        assert_eq!(act(action, [130.0, 200.0]), REPLY_DEFAULT);
    }
    // The point keeps its distance to the pen. A is above B.
    assert_eq!(act(down, [110.0, 190.0]), OK);
    assert_eq!(act(motion, [150.0, 160.0]), OK);
    assert_eq!((effect.point(c"a1"), effect.point(c"b1")), ([140.0, 170.0], [100.0, 200.0]));
    assert_eq!(effect.edits.get(), (1, 1));
    assert_eq!(act(up, [160.0, 150.0]), OK);
    assert_eq!((effect.point(c"a1"), effect.edits.get()), ([150.0, 160.0], (0, 1)));
    assert_eq!((act(motion, [0.0; 2]), act(up, [0.0; 2])), (REPLY_DEFAULT, REPLY_DEFAULT));
    assert!(interact.redraws.get() > 1);

    // An animated point gets a key at the current time.
    effect.params.borrow()[c"b2"].keys.borrow_mut().push(1.0);
    effect.set(params::SHOW, Int(2));
    assert_eq!(act(down, [150.0, 160.0]), REPLY_DEFAULT, "A isn't shown");
    assert_eq!((act(down, [420.0, 300.0]), act(motion, [421.0, 302.0])), (OK, OK));
    assert_eq!(effect.point(c"b2"), [421.0, 302.0]);
    assert_eq!(*effect.params.borrow()[c"b2"].keys.borrow(), [1.0, 7.0]);
    // Losing the viewer ends the drag.
    assert_eq!(act(kOfxInteractActionLoseFocus, [0.0; 2]), OK);
    assert_eq!((act(motion, [0.0; 2]), effect.edits.get().0), (REPLY_DEFAULT, 0));

    // Never two handles for a point.
    effect.params.borrow()[c"a1"].props.set(kOfxParamPropUseHostOverlayHandle, 0, Int(1));
    interact.ellipses.borrow_mut().clear();
    assert_eq!((act(kOfxInteractActionDraw, [0.0; 2]), act(down, [421.0, 302.0])), (REPLY_DEFAULT, REPLY_DEFAULT));
    assert!(interact.ellipses.borrow().is_empty());

    let redraws = interact.redraws.get();
    assert_eq!((act(kOfxActionDestroyInstance, [0.0; 2]), effect.change(params::SHOW)), (OK, OK));
    assert_eq!(interact.redraws.get(), redraws, "the overlay is gone");
}
