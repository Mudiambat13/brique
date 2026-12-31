//! The only `unsafe` code of the FFI: calling a C function through a pointer.
//!
//! Soundness argument. The language cannot check that a C function really has
//! the signature the program declares, so the call is only as safe as that
//! declaration: `extern` is the programmer's promise, which is why the CLI
//! requires `--allow-ffi`. What this module guarantees is that, given a
//! declaration, the call is made with exactly that signature: the number of
//! arguments and their class (integer or floating point register) come from
//! the declared types, which the compiler checked against the arguments, and
//! the return type decides how the result register is read. Pointers come from
//! `libloading` and stay valid because the library is kept loaded by the
//! `Loader` for as long as the pointer can be used.
#![allow(unsafe_code)]

/// One argument, by register class. `Int` and `Int32` both travel as 64-bit
/// integers (a callee reading a 32-bit `int` uses the low half).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arg {
    I(i64),
    F(f64),
}

/// # Safety
/// `ptr` must be the address of a C function taking exactly the arguments in
/// `args` (by class) and returning `R`.
pub unsafe fn call_with<R>(ptr: *const (), args: &[Arg]) -> Option<R> {
    match *args {
        [] => {
            let f: extern "C" fn() -> R = std::mem::transmute(ptr);
            Some(f())
        }
        [Arg::I(a)] => {
            let f: extern "C" fn(i64) -> R = std::mem::transmute(ptr);
            Some(f(a))
        }
        [Arg::F(a)] => {
            let f: extern "C" fn(f64) -> R = std::mem::transmute(ptr);
            Some(f(a))
        }
        [Arg::I(a), Arg::I(b)] => {
            let f: extern "C" fn(i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b))
        }
        [Arg::I(a), Arg::F(b)] => {
            let f: extern "C" fn(i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b))
        }
        [Arg::F(a), Arg::I(b)] => {
            let f: extern "C" fn(f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b))
        }
        [Arg::F(a), Arg::F(b)] => {
            let f: extern "C" fn(f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b))
        }
        [Arg::I(a), Arg::I(b), Arg::I(c)] => {
            let f: extern "C" fn(i64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::I(a), Arg::I(b), Arg::F(c)] => {
            let f: extern "C" fn(i64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::I(a), Arg::F(b), Arg::I(c)] => {
            let f: extern "C" fn(i64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::I(a), Arg::F(b), Arg::F(c)] => {
            let f: extern "C" fn(i64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::F(a), Arg::I(b), Arg::I(c)] => {
            let f: extern "C" fn(f64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::F(a), Arg::I(b), Arg::F(c)] => {
            let f: extern "C" fn(f64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::F(a), Arg::F(b), Arg::I(c)] => {
            let f: extern "C" fn(f64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::F(a), Arg::F(b), Arg::F(c)] => {
            let f: extern "C" fn(f64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c))
        }
        [Arg::I(a), Arg::I(b), Arg::I(c), Arg::I(d)] => {
            let f: extern "C" fn(i64, i64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::I(b), Arg::I(c), Arg::F(d)] => {
            let f: extern "C" fn(i64, i64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::I(b), Arg::F(c), Arg::I(d)] => {
            let f: extern "C" fn(i64, i64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::I(b), Arg::F(c), Arg::F(d)] => {
            let f: extern "C" fn(i64, i64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::F(b), Arg::I(c), Arg::I(d)] => {
            let f: extern "C" fn(i64, f64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::F(b), Arg::I(c), Arg::F(d)] => {
            let f: extern "C" fn(i64, f64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::F(b), Arg::F(c), Arg::I(d)] => {
            let f: extern "C" fn(i64, f64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::I(a), Arg::F(b), Arg::F(c), Arg::F(d)] => {
            let f: extern "C" fn(i64, f64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::I(b), Arg::I(c), Arg::I(d)] => {
            let f: extern "C" fn(f64, i64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::I(b), Arg::I(c), Arg::F(d)] => {
            let f: extern "C" fn(f64, i64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::I(b), Arg::F(c), Arg::I(d)] => {
            let f: extern "C" fn(f64, i64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::I(b), Arg::F(c), Arg::F(d)] => {
            let f: extern "C" fn(f64, i64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::F(b), Arg::I(c), Arg::I(d)] => {
            let f: extern "C" fn(f64, f64, i64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::F(b), Arg::I(c), Arg::F(d)] => {
            let f: extern "C" fn(f64, f64, i64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::F(b), Arg::F(c), Arg::I(d)] => {
            let f: extern "C" fn(f64, f64, f64, i64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        [Arg::F(a), Arg::F(b), Arg::F(c), Arg::F(d)] => {
            let f: extern "C" fn(f64, f64, f64, f64) -> R = std::mem::transmute(ptr);
            Some(f(a, b, c, d))
        }
        _ => None,
    }
}

use std::collections::HashMap;
use std::sync::Arc;

use brique_types::CType;
use libloading::Library;

/// A value coming back from a C function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ret {
    Int(i64),
    Float(f64),
    Unit,
}

/// Loads libraries and keeps them loaded.
#[derive(Default)]
pub struct Loader {
    libs: HashMap<Option<String>, Arc<Library>>,
}

/// A C function bound to its declared signature. This is the only way to call
/// foreign code, and it checks every call against the declaration.
pub struct Function {
    ptr: *const (),
    params: Vec<CType>,
    ret: CType,
    _lib: Arc<Library>,
}

#[cfg(unix)]
fn this_process() -> Result<Library, String> {
    Ok(libloading::os::unix::Library::this().into())
}

#[cfg(windows)]
fn this_process() -> Result<Library, String> {
    libloading::os::windows::Library::this()
        .map(Into::into)
        .map_err(|e| e.to_string())
}

impl Loader {
    pub fn new() -> Loader {
        Loader::default()
    }

    /// Finds `name` in `lib` (the whole process when `None`, which covers the C
    /// library) and binds it to the declared signature.
    pub fn bind(
        &mut self,
        lib: Option<&str>,
        name: &str,
        params: &[CType],
        ret: CType,
    ) -> Result<Function, String> {
        if params.len() > 4 {
            return Err(format!(
                "`{name}` has {} parameters; at most 4 are supported",
                params.len()
            ));
        }
        if params.contains(&CType::Unit) {
            return Err(format!("`{name}`: `Unit` is only valid as a return type"));
        }
        let key = lib.map(str::to_owned);
        let library = match self.libs.get(&key) {
            Some(l) => Arc::clone(l),
            None => {
                let l = match lib {
                    // SAFETY: loading a library runs its initializers; the
                    // caller opted in with `--allow-ffi`.
                    Some(path) => unsafe { Library::new(path) }
                        .map_err(|e| format!("cannot load library `{path}`: {e}"))?,
                    None => this_process()?,
                };
                let l = Arc::new(l);
                self.libs.insert(key, Arc::clone(&l));
                l
            }
        };
        // SAFETY: the symbol is read as a plain address, never called here.
        let ptr = unsafe { library.get::<*const ()>(name.as_bytes()) }
            .map_err(|e| format!("cannot find `{name}`: {e}"))?;
        Ok(Function {
            ptr: *ptr,
            params: params.to_vec(),
            ret,
            _lib: library,
        })
    }
}

impl Function {
    /// Its address, valid while the `Loader` that bound it lives: for code
    /// that makes the call itself, with the declared signature.
    pub fn address(&self) -> usize {
        self.ptr as usize
    }

    /// Calls the function. `args` must match the declared parameters in count
    /// and kind (`Int`/`Int32` as `Arg::I`, `Float` as `Arg::F`).
    pub fn call(&self, args: &[Arg]) -> Result<Ret, String> {
        if args.len() != self.params.len() {
            return Err("wrong number of arguments for foreign function".into());
        }
        for (a, p) in args.iter().zip(&self.params) {
            let ok = matches!(
                (a, p),
                (Arg::I(_), CType::Int | CType::Int32) | (Arg::F(_), CType::Float)
            );
            if !ok {
                return Err("argument kind does not match the foreign declaration".into());
            }
        }
        let p = self.ptr;
        // SAFETY: `p` was resolved for this declaration and the arguments were
        // just checked against it (see the module comment).
        let r = unsafe {
            match self.ret {
                CType::Int => call_with::<i64>(p, args).map(Ret::Int),
                CType::Int32 => call_with::<i32>(p, args).map(|v| Ret::Int(i64::from(v))),
                CType::Float => call_with::<f64>(p, args).map(Ret::Float),
                CType::Unit => call_with::<()>(p, args).map(|()| Ret::Unit),
            }
        };
        r.ok_or_else(|| "unsupported foreign signature".to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn calls_libc_in_the_process() {
        let mut l = Loader::new();
        let abs = l.bind(None, "abs", &[CType::Int32], CType::Int32).unwrap();
        assert_eq!(abs.call(&[Arg::I(-7)]), Ok(Ret::Int(7)));
        let labs = l.bind(None, "labs", &[CType::Int], CType::Int).unwrap();
        assert_eq!(
            labs.call(&[Arg::I(-9_000_000_000)]),
            Ok(Ret::Int(9_000_000_000))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn calls_libm_with_mixed_argument_classes() {
        let mut l = Loader::new();
        let m = Some("libm.so.6");
        let hypot = l
            .bind(m, "hypot", &[CType::Float, CType::Float], CType::Float)
            .unwrap();
        assert_eq!(hypot.call(&[Arg::F(3.0), Arg::F(4.0)]), Ok(Ret::Float(5.0)));
        let ldexp = l
            .bind(m, "ldexp", &[CType::Float, CType::Int32], CType::Float)
            .unwrap();
        assert_eq!(ldexp.call(&[Arg::F(1.5), Arg::I(4)]), Ok(Ret::Float(24.0)));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_bad_calls_and_missing_symbols() {
        let mut l = Loader::new();
        assert!(l.bind(None, "no_such_symbol_zz", &[], CType::Int).is_err());
        assert!(l
            .bind(Some("/no/such/lib.so"), "x", &[], CType::Int)
            .is_err());
        let abs = l.bind(None, "abs", &[CType::Int32], CType::Int32).unwrap();
        assert!(abs.call(&[]).is_err());
        assert!(abs.call(&[Arg::F(1.0)]).is_err());
        assert!(l.bind(None, "abs", &[CType::Unit], CType::Int).is_err());
        let five = [CType::Int; 5];
        assert!(l.bind(None, "abs", &five, CType::Int).is_err());
    }
}
