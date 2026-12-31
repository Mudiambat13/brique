//! Finding C functions, for executables. (`run --native` uses `brique-ffi`,
//! which depends on a crate that executables cannot carry.) The messages are
//! the same.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

const RTLD_LAZY: c_int = 1;

fn last_error() -> String {
    // SAFETY: null, or a text that lives until the next call.
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "unknown error".to_string()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

/// The address of `name` in `library`, or in the whole process. Libraries stay
/// loaded.
pub fn find(library: Option<&str>, name: &str) -> Result<usize, String> {
    let c = |s: &str| CString::new(s).map_err(|_| format!("`{}` is not a name", s.escape_debug()));
    let path = library.map(c).transpose()?;
    let symbol = c(name)?;
    // SAFETY: loading a library runs its initializers; the program was built
    // with `--allow-ffi`. The texts live during the calls.
    unsafe {
        let handle = dlopen(
            path.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            RTLD_LAZY,
        );
        if handle.is_null() {
            let e = last_error();
            return Err(match library {
                Some(p) => format!("cannot load library `{p}`: {e}"),
                None => e,
            });
        }
        let address = dlsym(handle, symbol.as_ptr());
        if address.is_null() {
            return Err(format!("cannot find `{name}`: {}", last_error()));
        }
        Ok(address as usize)
    }
}
