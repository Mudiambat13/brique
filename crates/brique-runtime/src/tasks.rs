//! `async` tasks of compiled programs: the scheduler of the VM, with a stack
//! for each task. Everything runs on one thread, one task at a time.

use std::collections::VecDeque;

use brique_types::{IoFn, TaskFn};
use brique_values::library::Fault;
use brique_values::{RuntimeErrorKind, Stack, Value, Waits};

use crate::fiber::Fiber;
use crate::{give, take, Ctx};

/// Memory of the stack of one task, besides the margin.
const STACK_SIZE: usize = 64 * 1024 * 1024;
/// What the functions of the runtime, and those of C, may use beyond the point
/// where compiled code stops calling. The frame of one compiled function comes
/// in addition.
const MARGIN: usize = 1024 * 1024;

/// Code that calls an `async fn` with arguments read from memory and returns
/// its result as 64 bits.
type Code = unsafe extern "C" fn(*mut Ctx<'static>, *const u64) -> u64;

struct Launch {
    code: Code,
    args: Vec<Value>,
    /// What the 64 bits are (see [`crate::kind`]).
    returns: i64,
}

enum State {
    New(Launch),
    Parked {
        fiber: Box<Fiber>,
        depth: i64,
        stack_limit: usize,
    },
    Running,
    /// A function that waits, outside the program.
    Waiting,
    /// The result is kept for later `await`s.
    Done(Value),
    /// Cancelled, and nothing of it is left.
    Gone,
}

struct Task {
    state: State,
    /// Tasks blocked in `await` on this one, in the order they blocked.
    waiters: Vec<usize>,
    /// It gets no result. A parked one still has its stack to unwind.
    cancelled: bool,
}

/// Task 0 is the entry function.
pub(crate) struct Tasks {
    tasks: Vec<Task>,
    /// Runnable tasks other than the running one, oldest first.
    ready: VecDeque<usize>,
    current: usize,
    /// The stack that is running; made by the first task.
    fiber: Option<Box<Fiber>>,
    /// Stacks of finished tasks, used again. Boxed: one of them may be running
    /// when it is put here, and its address must not change.
    #[allow(clippy::vec_box)]
    idle: Vec<Box<Fiber>>,
    /// Number of unfinished tasks.
    live: usize,
    /// Calls active in tasks that are not running.
    parked_calls: i64,
    waits: Waits,
}

impl Tasks {
    pub fn new() -> Tasks {
        Tasks {
            tasks: vec![Task {
                state: State::Running,
                waiters: Vec::new(),
                cancelled: false,
            }],
            ready: VecDeque::new(),
            current: 0,
            fiber: None,
            idle: Vec::new(),
            live: 1,
            parked_calls: 0,
            waits: Waits::default(),
        }
    }
}

impl Tasks {
    /// Ends the tasks whose wait is over.
    fn arrivals(&mut self) {
        while let Some((task, value)) = self.waits.next(false) {
            self.end(task, value);
        }
    }

    fn end(&mut self, task: usize, value: Value) {
        self.live -= 1;
        let t = &mut self.tasks[task];
        t.state = State::Done(value);
        let waiters = std::mem::take(&mut t.waiters);
        self.wake(waiters);
    }

    /// Those among `waiters` that were not cancelled meanwhile run again.
    fn wake(&mut self, waiters: Vec<usize>) {
        let tasks = &self.tasks;
        self.ready
            .extend(waiters.into_iter().filter(|&w| !tasks[w].cancelled));
    }

    /// Stop an unfinished task that is not running.
    fn cancel(&mut self, task: usize) {
        self.ready.retain(|&t| t != task);
        let t = &mut self.tasks[task];
        t.cancelled = true;
        let waiters = std::mem::take(&mut t.waiters);
        match t.state {
            // its stack runs once more, to drop what it holds
            State::Parked { .. } => self.ready.push_back(task),
            State::New(_) => {
                t.state = State::Gone;
                self.parked_calls -= 1;
                self.live -= 1;
            }
            _ => {
                t.state = State::Gone;
                self.waits.cancel(task);
                self.live -= 1;
            }
        }
        self.wake(waiters);
    }
}

impl Ctx<'_> {
    fn cancelled_task(&mut self, line: i64, func: i64) -> u64 {
        let why = "the task was cancelled".to_string();
        self.record(RuntimeErrorKind::TaskCancelled, why, line, func);
        0
    }

    /// Called by a task that runs again: if it was cancelled meanwhile, make
    /// its code return at once, dropping what it holds.
    fn unwind_if_cancelled(&mut self) -> bool {
        let cancelled = self.tasks.tasks[self.tasks.current].cancelled;
        if cancelled && self.error == 0 {
            let why = String::new();
            self.record(RuntimeErrorKind::Unwinding, why, 0, 0);
        }
        cancelled
    }

    /// How deep the running task may call, given what the others hold.
    fn update_max_depth(&mut self) {
        self.max_depth = self
            .call_limit
            .min(self.total_calls - self.tasks.parked_calls);
    }

    fn room_for_a_task(&mut self) -> Result<(), Fault> {
        let t = &mut self.tasks;
        if t.live >= self.max_tasks || t.tasks.len() >= self.bounds.max_collection_len {
            return Err((
                RuntimeErrorKind::TooManyTasks,
                format!(
                    "too many tasks (limit is {} unfinished, {} in total)",
                    self.max_tasks, self.bounds.max_collection_len
                ),
            ));
        }
        if t.fiber.is_none() {
            t.fiber = Fiber::this_thread();
            if t.fiber.is_none() {
                return Err(no_stack());
            }
        }
        Ok(())
    }

    /// Starts a function that waits; returns the handle of its task.
    pub(crate) fn start(&mut self, f: IoFn, mut args: Vec<Value>) -> Result<Value, Fault> {
        self.room_for_a_task()?;
        let handle = self.tasks.tasks.len();
        let mut s = Stack {
            stack: &mut args,
            bounds: self.bounds,
        };
        let value = s.io_start(f, &mut self.out, handle, &mut self.tasks.waits)?;
        let t = &mut self.tasks;
        t.live += usize::from(value.is_none());
        t.tasks.push(Task {
            state: value.map_or(State::Waiting, State::Done),
            waiters: Vec::new(),
            cancelled: false,
        });
        Ok(Value::Task(handle))
    }

    /// Queue a new task; returns its handle. `args` starts with the address of
    /// its code and what it returns.
    pub(crate) fn spawn(&mut self, mut args: Vec<Value>) -> Result<Value, Fault> {
        let rest = args.split_off(args.len().min(2));
        let [Value::Int(code), Value::Int(returns)] = args[..] else {
            return Err(brique_values::library::mismatch("unknown operation"));
        };
        self.room_for_a_task()?;
        let t = &mut self.tasks;
        let handle = t.tasks.len();
        // SAFETY: compiled code gave the address of a function made for this.
        let code = unsafe { std::mem::transmute::<usize, Code>(code as usize) };
        t.tasks.push(Task {
            state: State::New(Launch {
                code,
                args: rest,
                returns,
            }),
            waiters: Vec::new(),
            cancelled: false,
        });
        t.ready.push_back(handle);
        t.live += 1;
        t.parked_calls += 1;
        self.update_max_depth();
        Ok(Value::Task(handle))
    }

    /// The oldest runnable task becomes the running one, and its stack is
    /// returned. After an error only the entry function goes on, to end the
    /// program.
    fn next(&mut self, data: *mut u8) -> Option<Box<Fiber>> {
        if self.error == 0 {
            self.tasks.arrivals();
            while self.tasks.ready.is_empty() {
                let Some((task, value)) = self.tasks.waits.next(true) else {
                    break;
                };
                // a program that waits for somebody does not turn round
                self.fuel = i64::try_from(self.max_steps).unwrap_or(i64::MAX);
                self.tasks.end(task, value);
            }
        }
        let next = if self.error != 0 {
            0
        } else {
            self.tasks.ready.pop_front().unwrap_or_else(|| {
                // the type checker makes a circle of tasks impossible
                self.record(
                    RuntimeErrorKind::Deadlock,
                    "deadlock: every task is waiting for another task".into(),
                    0,
                    0,
                );
                0
            })
        };
        let t = &mut self.tasks;
        let fiber = match &t.tasks[next].state {
            State::New(_) => t
                .idle
                .pop()
                .or_else(|| Fiber::new(STACK_SIZE + self.margin(), run_tasks, data)),
            _ => None,
        };
        let t = &mut self.tasks;
        if fiber.is_none() && matches!(t.tasks[next].state, State::New(_)) {
            let (kind, message) = no_stack();
            self.record(kind, message, 0, 0);
            return self.next(data);
        }
        t.current = next;
        match std::mem::replace(&mut t.tasks[next].state, State::Running) {
            State::Parked {
                fiber,
                depth,
                stack_limit,
            } => {
                t.parked_calls -= depth;
                self.depth = depth;
                self.stack_limit = stack_limit;
                self.update_max_depth();
                Some(fiber)
            }
            State::New(launch) => {
                // its stack takes it from there and sets the rest
                t.tasks[next].state = State::New(launch);
                fiber
            }
            // the entry function itself found the error
            other => {
                t.tasks[next].state = other;
                None
            }
        }
    }

    fn margin(&self) -> usize {
        MARGIN + self.largest_frame
    }
}

fn no_stack() -> Fault {
    (
        RuntimeErrorKind::TooManyTasks,
        "cannot start a task: no memory for its stack".to_string(),
    )
}

/// Set the running task aside and run others until it is resumed.
///
/// # Safety
/// `ctx` is the context of the running program, and no reference to it is
/// alive.
unsafe fn suspend(ctx: *mut Ctx<'static>) {
    let (from, to) = {
        let c = unsafe { &mut *ctx };
        let current = c.tasks.current;
        let Some(mut fiber) = c.tasks.fiber.take() else {
            return; // a program without tasks waits for nothing
        };
        let from: *mut Fiber = &raw mut *fiber;
        c.tasks.parked_calls += c.depth;
        c.tasks.tasks[current].state = State::Parked {
            fiber,
            depth: c.depth,
            stack_limit: c.stack_limit,
        };
        let Some(to) = c.next(ctx.cast()) else {
            return;
        };
        (from, unsafe { install(c, to) })
    };
    if !std::ptr::eq(from, to) {
        unsafe { Fiber::switch(from, to) };
    }
}

/// `to` is the stack about to run.
///
/// # Safety
/// Nothing: the pointer returned lives as long as the fiber.
unsafe fn install(c: &mut Ctx<'static>, to: Box<Fiber>) -> *const Fiber {
    &raw const **c.tasks.fiber.insert(to)
}

/// What the stack of a task runs: the task that was just made the current one,
/// then others.
unsafe extern "C" fn run_tasks(data: *mut u8) -> ! {
    let ctx = data.cast::<Ctx<'static>>();
    let here = 0u8;
    let top = (&raw const here).addr();
    loop {
        let (task, launch) = {
            // SAFETY: `next` was called with the context of the program.
            let c = unsafe { &mut *ctx };
            // the task ends up on this stack only by `next`, as a new one
            let task = c.tasks.current;
            let State::New(launch) =
                std::mem::replace(&mut c.tasks.tasks[task].state, State::Running)
            else {
                std::process::abort()
            };
            c.tasks.parked_calls -= 1;
            c.depth = 1;
            // the margin is below; 64 KB for what is above `here`
            c.stack_limit = top.saturating_sub(STACK_SIZE) + 64 * 1024;
            c.update_max_depth();
            (task, launch)
        };
        let args: Vec<u64> = launch.args.into_iter().map(give).collect();
        // SAFETY: made by `brique-native` for these arguments, now given away.
        let bits = unsafe { (launch.code)(ctx, args.as_ptr()) };
        drop(args);
        let (from, to) = {
            let c = unsafe { &mut *ctx };
            if c.tasks.tasks[task].cancelled {
                // it has unwound; what it returned means nothing
                if c.failure
                    .as_ref()
                    .is_some_and(|f| f.kind == RuntimeErrorKind::Unwinding)
                {
                    c.failure = None;
                    c.error = 0;
                }
                c.tasks.tasks[task].state = State::Gone;
                c.tasks.live -= 1;
            } else if c.error == 0 {
                // SAFETY: the compiler gave the kind of what the code returns.
                let value = unsafe { take(bits, launch.returns) };
                c.tasks.end(task, value);
            }
            let Some(mut fiber) = c.tasks.fiber.take() else {
                std::process::abort()
            };
            let from: *mut Fiber = &raw mut *fiber;
            // nothing uses it before the switch, which saves it
            c.tasks.idle.push(fiber);
            let Some(to) = c.next(data) else {
                std::process::abort()
            };
            (from, unsafe { install(c, to) })
        };
        if !std::ptr::eq(from, to) {
            unsafe { Fiber::switch(from, to) };
        }
    }
}

/// `await`: the result of a task, once it is finished.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_await(
    ctx: *mut Ctx<'static>,
    handle: i64,
    line: i64,
    func: i64,
) -> u64 {
    {
        let c = unsafe { &mut *ctx };
        let current = c.tasks.current;
        match c.tasks.tasks.get_mut(handle as usize) {
            Some(t) if t.cancelled => return c.cancelled_task(line, func),
            Some(t) => match &t.state {
                State::Done(v) => return give(v.clone()),
                _ => t.waiters.push(current),
            },
            None => {
                let e = brique_values::library::mismatch("`await` of an unknown task");
                return c.check(Err(e), 0, line, func);
            }
        }
    }
    unsafe { suspend(ctx) };
    let c = unsafe { &mut *ctx };
    if c.unwind_if_cancelled() {
        return 0;
    }
    if c.tasks.tasks[handle as usize].cancelled {
        return c.cancelled_task(line, func);
    }
    match &c.tasks.tasks[handle as usize].state {
        State::Done(v) if c.error == 0 => give(v.clone()),
        _ => 0,
    }
}

/// `yield_now()`: let the other runnable tasks run.
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_yield(ctx: *mut Ctx<'static>) {
    {
        let c = unsafe { &mut *ctx };
        c.tasks.arrivals();
        if c.tasks.ready.is_empty() {
            return;
        }
        let current = c.tasks.current;
        c.tasks.ready.push_back(current);
    }
    unsafe { suspend(ctx) };
    unsafe { &mut *ctx }.unwind_if_cancelled();
}

/// `cancel`, `is_done` and `is_cancelled` (see [`TaskFn`]).
/// # Safety
/// See the crate documentation.
#[no_mangle]
pub unsafe extern "C" fn rt_task(
    ctx: *mut Ctx<'static>,
    what: i64,
    handle: i64,
    line: i64,
    func: i64,
) -> u64 {
    let c = unsafe { &mut *ctx };
    let handle = handle as usize;
    let f = u8::try_from(what).ok().and_then(TaskFn::from_code);
    let (Some(f), Some(t)) = (f, c.tasks.tasks.get(handle)) else {
        let e = brique_values::library::mismatch("unknown task");
        return c.check(Err(e), 0, line, func);
    };
    let done = matches!(t.state, State::Done(_));
    let cancelled = t.cancelled;
    u64::from(match f {
        TaskFn::IsDone => done,
        TaskFn::IsCancelled => cancelled,
        TaskFn::Cancel => {
            if handle == c.tasks.current {
                let why = "a task cannot cancel itself: return instead".to_string();
                c.record(RuntimeErrorKind::TaskCancelled, why, line, func);
                return 0;
            }
            let stops = !done && !cancelled;
            if stops {
                c.tasks.cancel(handle);
            }
            stops
        }
    })
}
