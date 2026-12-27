//! BRIQUE foreign function interface: binds C functions to declared scalar
//! signatures and calls them. See `call.rs` for the (only) `unsafe` code.

mod call;

pub use call::{Arg, Function, Loader, Ret};
