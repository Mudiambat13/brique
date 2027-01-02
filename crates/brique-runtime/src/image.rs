//! The table that joins a program to this runtime on Windows, where `brique
//! build` adds the program to a finished executable instead of linking (see
//! `pe.rs` in `brique-native`).

/// Name of the section that holds the table alone.
pub const SECTION: &[u8; 8] = b".brique\0";
pub const MAGIC: &[u8; 16] = b"BRIQUE RUNTIME 1";

// Offsets in the table. The addresses that `brique build` writes count from the
// start of the image.

/// Address of the table itself.
pub const OWN: usize = 16;
/// Address of the entry function of the program.
pub const ENTRY: usize = 24;
/// Address and size of the data of the program (see [`crate::encode`]).
pub const DATA: usize = 32;
pub const LENGTH: usize = 40;
/// How many functions follow.
pub const COUNT: usize = 48;
/// The address of each function, in the order of [`NAMES`].
pub const FUNCTIONS: usize = 56;

macro_rules! functions {
    ($($name:ident)*) => {
        /// What compiled code calls.
        pub const NAMES: &[&str] = &[$(stringify!($name)),*];

        /// The same, with their addresses in this process.
        pub fn addresses() -> Vec<(&'static str, *const u8)> {
            vec![$((stringify!($name), crate::$name as *const u8)),*]
        }

        #[cfg(all(brique_standalone, windows))]
        pub mod table {
            use super::{COUNT, DATA, ENTRY, FUNCTIONS, LENGTH, MAGIC, NAMES, OWN};
            use crate::Ctx;

            #[repr(transparent)]
            struct Address(*const ());
            // SAFETY: addresses of functions, never written.
            unsafe impl Sync for Address {}

            #[repr(C)]
            struct Table {
                magic: [u8; 16],
                own: u64,
                entry: u64,
                data: u64,
                length: u64,
                count: u64,
                functions: [Address; NAMES.len()],
            }

            #[used]
            #[link_section = ".brique"]
            static TABLE: Table = Table {
                magic: *MAGIC,
                own: 0,
                entry: 0,
                data: 0,
                length: 0,
                count: NAMES.len() as u64,
                functions: [$(Address(crate::$name as *const ())),*],
            };

            const _: () = {
                assert!(std::mem::offset_of!(Table, own) == OWN);
                assert!(std::mem::offset_of!(Table, entry) == ENTRY);
                assert!(std::mem::offset_of!(Table, data) == DATA);
                assert!(std::mem::offset_of!(Table, length) == LENGTH);
                assert!(std::mem::offset_of!(Table, count) == COUNT);
                assert!(std::mem::offset_of!(Table, functions) == FUNCTIONS);
            };

            /// The program that was added; `None` when there is none.
            pub fn program() -> Option<(crate::Entry, &'static [u8])> {
                // SAFETY: the compiler must not use the zeros above, which
                // `brique build` replaced in the file. It gave the addresses of
                // the entry function and of the data, in sections of this image.
                unsafe {
                    let own = std::ptr::read_volatile(&raw const TABLE.own) as usize;
                    let entry = std::ptr::read_volatile(&raw const TABLE.entry) as usize;
                    let data = std::ptr::read_volatile(&raw const TABLE.data) as usize;
                    let length = std::ptr::read_volatile(&raw const TABLE.length) as usize;
                    if entry == 0 {
                        return None;
                    }
                    let image = (&raw const TABLE).cast::<u8>().wrapping_sub(own);
                    let entry = std::mem::transmute::<
                        *const u8,
                        unsafe extern "C" fn(*mut Ctx<'static>),
                    >(image.wrapping_add(entry));
                    Some((entry, std::slice::from_raw_parts(image.wrapping_add(data), length)))
                }
            }
        }
    };
}

functions! {
    rt_clone rt_drop rt_print rt_concat rt_variant rt_code rt_field rt_index rt_unwrap
    rt_set_field rt_set_index rt_push rt_map_set rt_set_add rt_remove rt_op rt_fail
    rt_fail_conv rt_fail_assert rt_await rt_yield rt_extern rt_fmod rt_https
    rt_sqlite rt_images rt_attempt rt_task
}
