//! OpenFX plug-in.
//!
//! The only crate with `unsafe` code. `sys` is the C API, `suites` and `image` wrap it, `params`
//! defines the parameters, `overlay` draws handles for them and `plugin` answers the host.

// Its stand-ins for variadic functions depend on the platform's calling convention.
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod host_tests;
mod image;
mod overlay;
mod params;
mod plugin;
mod suites;
#[rustfmt::skip] // generated
mod sys;

use std::ffi::c_int;

#[unsafe(no_mangle)]
pub extern "C" fn OfxGetNumberOfPlugins() -> c_int {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn OfxGetPlugin(nth: c_int) -> *mut sys::OfxPlugin {
    if nth == 0 { plugin::descriptor() } else { std::ptr::null_mut() }
}
