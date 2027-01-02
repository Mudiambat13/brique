//! The memory cap: a program that asks for more than its limit stops, before it
//! takes all the memory of the computer.
//!
//! The allocator counts what Rust code holds: the values of the program, whether
//! the VM or compiled code made them, and the compiler itself. What C code takes
//! (SQLite, `extern fn`) and the stacks of tasks are not counted.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::Write;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The limit when none is given, in MiB.
pub const DEFAULT_MIB: usize = 2048;
/// The environment variable that changes it.
pub const VARIABLE: &str = "BRIQUE_MAX_MEMORY";

const MIB: usize = 1024 * 1024;
/// The exit code of a run-time error.
const EXIT: i32 = 3;
/// How much output is kept before it is written.
const BUFFER: usize = 8 * 1024;
/// How far a thread may go before it tells the others: a shared counter that
/// every allocation changed would slow down all of them.
const STEP: isize = 64 * 1024;

static USED: AtomicIsize = AtomicIsize::new(0);
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);
/// What the program printed and that is not written yet. It is here, and not in
/// a local buffer, so that it is not lost when the allocator ends the program.
static OUTPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

thread_local! {
    /// What this thread has taken or given back and not said yet.
    static UNSAID: Cell<isize> = const { Cell::new(0) };
}

struct Capped;

#[global_allocator]
static ALLOCATOR: Capped = Capped;

// SAFETY: memory comes from and goes back to `System`; this only counts.
unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller keeps the contract of `GlobalAlloc::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller keeps the contract of `GlobalAlloc::alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: `ptr` came from `System` with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        // SAFETY: `ptr` came from `System` with this layout.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn count(change: isize) {
    // `try_with`: a thread that ends may still free memory
    let said = UNSAID.try_with(|unsaid| {
        let sum = unsaid.get().saturating_add(change);
        if sum.unsigned_abs() < STEP.unsigned_abs() {
            unsaid.set(sum);
            0
        } else {
            unsaid.set(0);
            sum
        }
    });
    let said = said.unwrap_or(change);
    if said == 0 {
        return;
    }
    let used = USED.fetch_add(said, Ordering::Relaxed).saturating_add(said);
    if said > 0 && used > 0 && used as usize > LIMIT.load(Ordering::Relaxed) {
        stop();
    }
}

/// Says why and ends the process. Nothing here may allocate much: the limit is
/// lifted first, so that writing cannot come back here.
fn stop() -> ! {
    let limit = LIMIT.swap(usize::MAX, Ordering::SeqCst) / MIB;
    // not `lock`: this thread may hold it
    if let Ok(waiting) = OUTPUT.try_lock() {
        let mut out = std::io::stdout();
        let _ = out.write_all(&waiting);
        let _ = out.flush();
    }
    let _ = writeln!(
        std::io::stderr(),
        "runtime error: out of memory: the program needs more than its limit of {limit} MiB\n\
         note: raise it with `--max-memory` or `{VARIABLE}`; 0 removes it"
    );
    std::process::exit(EXIT)
}

/// A number of MiB as the user writes it. 0 is no limit.
pub fn parse_mib(text: &str) -> Option<usize> {
    text.trim().parse().ok()
}

/// The limit the environment asks for, or the default one.
pub fn from_environment() -> Result<usize, String> {
    match std::env::var_os(VARIABLE) {
        None => Ok(DEFAULT_MIB),
        Some(v) => v.to_str().and_then(parse_mib).ok_or_else(|| {
            format!("`{VARIABLE}` needs a number of MiB, such as {DEFAULT_MIB}, or 0")
        }),
    }
}

/// From now on, the process may hold `mib` MiB; 0 is no limit.
pub fn limit(mib: usize) {
    let bytes = match mib {
        0 => usize::MAX,
        n => n.saturating_mul(MIB),
    };
    LIMIT.store(bytes, Ordering::SeqCst);
}

/// The standard output of a program that runs under a limit.
#[derive(Default)]
pub struct Output;

impl Write for Output {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut waiting = OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
        if waiting.len() + data.len() > BUFFER {
            send(&mut waiting)?;
        }
        if data.len() > BUFFER {
            std::io::stdout().write_all(data)?;
        } else {
            let more = BUFFER - waiting.len();
            waiting.reserve(more);
            waiting.extend_from_slice(data);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        send(&mut OUTPUT.lock().unwrap_or_else(|e| e.into_inner()))?;
        std::io::stdout().flush()
    }
}

fn send(waiting: &mut Vec<u8>) -> std::io::Result<()> {
    let sent = std::io::stdout().write_all(waiting);
    // what could not be written is not tried again
    waiting.clear();
    sent
}
