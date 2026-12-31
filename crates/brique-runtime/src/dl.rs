//! Finding C functions, for executables. (`run --native` uses `brique-ffi`,
//! which depends on a crate that executables cannot carry.) The messages are
//! the same.

pub use system::find;

#[cfg(unix)]
mod system {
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
        let c =
            |s: &str| CString::new(s).map_err(|_| format!("`{}` is not a name", s.escape_debug()));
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
}

#[cfg(windows)]
mod system {
    use std::ffi::{c_char, c_void, CString};

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    /// The address of `name` in `library`, or in the program itself. Libraries
    /// stay loaded.
    pub fn find(library: Option<&str>, name: &str) -> Result<usize, String> {
        let symbol =
            CString::new(name).map_err(|_| format!("`{}` is not a name", name.escape_debug()))?;
        let path: Option<Vec<u16>> = library.map(|l| l.encode_utf16().chain([0]).collect());
        // SAFETY: loading a library runs its initializers; the program was built
        // with `--allow-ffi`. The texts live during the calls.
        unsafe {
            let handle = match &path {
                Some(p) => LoadLibraryW(p.as_ptr()),
                None => GetModuleHandleW(std::ptr::null()),
            };
            if handle.is_null() {
                return Err(match library {
                    Some(l) => format!("cannot load library `{l}`: LoadLibraryExW failed"),
                    None => "GetModuleHandleExW failed".to_string(),
                });
            }
            let address = GetProcAddress(handle, symbol.as_ptr());
            if address.is_null() {
                return Err(format!("cannot find `{name}`: GetProcAddress failed"));
            }
            Ok(address as usize)
        }
    }
}
