//! Stacks to run tasks on, and the switch from one to another.
//!
//! On Linux and macOS a stack is a block of memory, and a switch saves the
//! registers that a C function must preserve on one stack and loads those of
//! the other. Windows does the same with its own functions ("fibers"), since
//! it keeps the bounds of the current stack elsewhere too.

/// What a fiber runs, with the pointer given to [`Fiber::new`]. It must never
/// return.
pub type Start = unsafe extern "C" fn(*mut u8) -> !;

pub use system::Fiber;

#[cfg(all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod system {
    use super::Start;
    // not the counted allocator: a stack is large, and little of it is used
    use std::alloc::{GlobalAlloc, Layout, System};

    /// A stack that is not running, or the place where the running one will be
    /// saved. It is reached through pointers, so it stays in its box.
    pub struct Fiber {
        /// Where its registers are saved, while it is not running.
        sp: *mut u8,
        /// Null for the stack of the thread.
        memory: *mut u8,
        layout: Layout,
    }

    impl Fiber {
        /// The stack this thread runs on.
        pub fn this_thread() -> Option<Box<Fiber>> {
            Some(Box::new(Fiber {
                sp: std::ptr::null_mut(),
                memory: std::ptr::null_mut(),
                layout: Layout::new::<u8>(),
            }))
        }

        /// A stack of `size` bytes on which `start(data)` will run at the
        /// first switch. The system gives the memory when it is touched.
        pub fn new(size: usize, start: Start, data: *mut u8) -> Option<Box<Fiber>> {
            let layout = Layout::from_size_align(size.max(64 * 1024), 16).ok()?;
            // SAFETY: the size is not zero.
            let memory = unsafe { System.alloc(layout) };
            if memory.is_null() {
                return None;
            }
            // SAFETY: the words written are at the end of the new block, whose
            // size is a multiple of 16 after rounding down.
            let sp = unsafe {
                let top = memory.add(layout.size() & !15);
                first_frame(top, start, data)
            };
            Some(Box::new(Fiber { sp, memory, layout }))
        }

        /// Run `to` until something switches back to `from`, which becomes
        /// the saved place of the running stack.
        ///
        /// # Safety
        /// `from` is the fiber that is running, `to` another one that is not
        /// and has not been freed.
        pub unsafe fn switch(from: *mut Fiber, to: *const Fiber) {
            unsafe { swap(&raw mut (*from).sp, (*to).sp) }
        }
    }

    impl Drop for Fiber {
        fn drop(&mut self) {
            if !self.memory.is_null() {
                // SAFETY: allocated in `new` with this layout.
                unsafe { System.dealloc(self.memory, self.layout) }
            }
        }
    }

    /// Write what `swap` will load: `begin` as the return address, and what
    /// `begin` needs in two of the preserved registers.
    #[cfg(target_arch = "x86_64")]
    unsafe fn first_frame(top: *mut u8, start: Start, data: *mut u8) -> *mut u8 {
        // r15 r14 r13 r12 rbx rbp, return address, end of the chain of frames
        let words = [
            0,
            0,
            start as usize,
            data as usize,
            0,
            0,
            begin as *const () as usize,
            0,
        ];
        unsafe {
            let sp = top.cast::<usize>().sub(words.len());
            sp.copy_from_nonoverlapping(words.as_ptr(), words.len());
            sp.cast()
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    unsafe extern "C" fn swap(save: *mut *mut u8, load: *mut u8) {
        core::arch::naked_asm!(
            "push rbp",
            "push rbx",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "mov [rdi], rsp",
            "mov rsp, rsi",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbx",
            "pop rbp",
            "ret",
        )
    }

    #[cfg(target_arch = "x86_64")]
    #[unsafe(naked)]
    unsafe extern "C" fn begin() {
        core::arch::naked_asm!("mov rdi, r12", "jmp r13")
    }

    #[cfg(target_arch = "aarch64")]
    unsafe fn first_frame(top: *mut u8, start: Start, data: *mut u8) -> *mut u8 {
        // x19 to x30, d8 to d15
        let mut words = [0usize; 20];
        words[0] = data as usize;
        words[1] = start as usize;
        words[11] = begin as *const () as usize;
        unsafe {
            let sp = top.cast::<usize>().sub(words.len());
            sp.copy_from_nonoverlapping(words.as_ptr(), words.len());
            sp.cast()
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    unsafe extern "C" fn swap(save: *mut *mut u8, load: *mut u8) {
        core::arch::naked_asm!(
            "sub sp, sp, #160",
            "stp x19, x20, [sp, #0]",
            "stp x21, x22, [sp, #16]",
            "stp x23, x24, [sp, #32]",
            "stp x25, x26, [sp, #48]",
            "stp x27, x28, [sp, #64]",
            "stp x29, x30, [sp, #80]",
            "stp d8, d9, [sp, #96]",
            "stp d10, d11, [sp, #112]",
            "stp d12, d13, [sp, #128]",
            "stp d14, d15, [sp, #144]",
            "mov x9, sp",
            "str x9, [x0]",
            "mov sp, x1",
            "ldp x19, x20, [sp, #0]",
            "ldp x21, x22, [sp, #16]",
            "ldp x23, x24, [sp, #32]",
            "ldp x25, x26, [sp, #48]",
            "ldp x27, x28, [sp, #64]",
            "ldp x29, x30, [sp, #80]",
            "ldp d8, d9, [sp, #96]",
            "ldp d10, d11, [sp, #112]",
            "ldp d12, d13, [sp, #128]",
            "ldp d14, d15, [sp, #144]",
            "add sp, sp, #160",
            "ret",
        )
    }

    #[cfg(target_arch = "aarch64")]
    #[unsafe(naked)]
    unsafe extern "C" fn begin() {
        core::arch::naked_asm!("mov x0, x19", "br x20")
    }
}

#[cfg(windows)]
mod system {
    use super::Start;
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn ConvertThreadToFiberEx(data: *mut c_void, flags: u32) -> *mut c_void;
        fn ConvertFiberToThread() -> i32;
        fn CreateFiberEx(
            commit: usize,
            reserve: usize,
            flags: u32,
            start: unsafe extern "system" fn(*mut c_void),
            data: *mut c_void,
        ) -> *mut c_void;
        fn SwitchToFiber(fiber: *mut c_void);
        fn DeleteFiber(fiber: *mut c_void);
    }

    /// `FIBER_FLAG_FLOAT_SWITCH`: the floating-point state is switched too.
    const FLOAT: u32 = 1;

    /// A fiber of the system.
    pub struct Fiber {
        handle: *mut c_void,
        /// What it runs; `None` for the one the thread became.
        start: Option<(Start, *mut u8)>,
    }

    unsafe extern "system" fn begin(fiber: *mut c_void) {
        // SAFETY: `new` gave the address of its boxed fiber.
        if let Some((start, data)) = unsafe { (*fiber.cast::<Fiber>()).start } {
            unsafe { start(data) }
        }
    }

    impl Fiber {
        pub fn this_thread() -> Option<Box<Fiber>> {
            // SAFETY: the thread was made to run one program, and is no fiber.
            let handle = unsafe { ConvertThreadToFiberEx(std::ptr::null_mut(), FLOAT) };
            (!handle.is_null()).then(|| {
                Box::new(Fiber {
                    handle,
                    start: None,
                })
            })
        }

        pub fn new(size: usize, start: Start, data: *mut u8) -> Option<Box<Fiber>> {
            let mut fiber = Box::new(Fiber {
                handle: std::ptr::null_mut(),
                start: Some((start, data)),
            });
            // SAFETY: the box does not move, and outlives the fiber.
            fiber.handle = unsafe {
                CreateFiberEx(
                    0,
                    size,
                    FLOAT,
                    begin,
                    std::ptr::from_mut(&mut *fiber).cast(),
                )
            };
            (!fiber.handle.is_null()).then_some(fiber)
        }

        /// # Safety
        /// `from` is the fiber that is running, `to` another one that is not
        /// and has not been freed.
        pub unsafe fn switch(_from: *mut Fiber, to: *const Fiber) {
            unsafe { SwitchToFiber((*to).handle) }
        }
    }

    impl Drop for Fiber {
        fn drop(&mut self) {
            if self.handle.is_null() {
                return;
            }
            // SAFETY: a fiber is dropped by the thread's own one, which is
            // the last to go.
            unsafe {
                if self.start.is_some() {
                    DeleteFiber(self.handle);
                } else {
                    ConvertFiberToThread();
                }
            }
        }
    }
}

/// Other processors: no tasks.
#[cfg(not(any(
    windows,
    all(unix, any(target_arch = "x86_64", target_arch = "aarch64"))
)))]
mod system {
    use super::Start;

    pub struct Fiber;

    impl Fiber {
        pub fn this_thread() -> Option<Box<Fiber>> {
            None
        }

        pub fn new(_: usize, _: Start, _: *mut u8) -> Option<Box<Fiber>> {
            None
        }

        /// # Safety
        /// Never called: there is no fiber.
        pub unsafe fn switch(_: *mut Fiber, _: *const Fiber) {}
    }
}
