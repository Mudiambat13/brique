//! The BRIQUE virtual machine: the reference implementation of language
//! semantics. Written in safe Rust; accepts only verified bytecode.
//!
//! Semantics fixed here (and documented in `docs/specification`):
//! * `Int` is a 64-bit signed integer. `+ - * / % neg` are **checked**:
//!   overflow is a runtime error, never wrap-around.
//! * Division or remainder by zero is a runtime error.
//! * Calls run in their own frame; nesting deeper than
//!   [`Limits::max_call_depth`] is a runtime error, never a host stack overflow
//!   (the VM keeps its frames on the heap and never recurses).
//! * `String` is immutable UTF-8; `+` concatenates, bounded by
//!   [`Limits::max_string_len`].

mod watch;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Write;
use std::rc::Rc;
use std::sync::Arc;

use brique_bytecode::{Const, Function, Module, NumFn, Op, TaskFn, VerifiedModule};
use brique_values::library;
pub use brique_values::library::{set_arguments, with_journal, Journal};
pub use brique_values::set_worker_output;
use brique_values::{
    write_value, Bounds, ClosureVal, Defs, EnumDef, EnumVal, Fault, Key, Stack, StructDef,
    StructVal, Value, Waits, WorkerOutput, Workers,
};
pub use brique_values::{RuntimeError, RuntimeErrorKind};
use watch::Nobody;
pub use watch::{FrameView, Paused, Watch};

/// Resource limits applied to every run.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum number of instructions executed.
    pub max_steps: u64,
    /// Maximum byte length of any string value.
    pub max_string_len: usize,
    /// Maximum number of active call frames, including the entry function.
    pub max_call_depth: usize,
    /// Maximum number of elements in any one list.
    pub max_collection_len: usize,
    /// Maximum number of unfinished tasks, including the entry function.
    pub max_tasks: usize,
    /// Maximum number of call frames held by all tasks together.
    pub max_total_frames: usize,
    /// Whether `extern fn` calls may run. Foreign code can do anything, so
    /// this is off unless the user asks (`--allow-ffi`).
    pub allow_ffi: bool,
    /// Whether the program may touch the file system (`read_file`,
    /// `write_file`, `append_file`, `file_exists`). Off unless the user asks
    /// (`--allow-fs`): a program can otherwise read and overwrite any file
    /// its user can.
    pub allow_fs: bool,
    /// Whether it may read environment variables (`--allow-env`).
    pub allow_env: bool,
    /// Whether it may run other programs (`--allow-run`), which can do
    /// anything.
    pub allow_run: bool,
    /// Whether it may use the network (`--allow-net`).
    pub allow_net: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_steps: 1_000_000_000,
            max_string_len: 16 * 1024 * 1024,
            max_call_depth: 10_000,
            max_collection_len: 10_000_000,
            max_tasks: 100_000,
            max_total_frames: 1_000_000,
            allow_ffi: false,
            allow_fs: false,
            allow_env: false,
            allow_run: false,
            allow_net: false,
        }
    }
}

/// Run the entry function of `module`, writing program output to `out`.
pub fn run<W: Write>(
    module: &VerifiedModule,
    out: &mut W,
    limits: Limits,
) -> Result<(), RuntimeError> {
    run_watched(module, out, limits, &mut Nobody)
}

/// Like [`run`], and `watch` sees each statement before it runs.
pub fn run_watched<W: Write, D: Watch>(
    module: &VerifiedModule,
    out: &mut W,
    limits: Limits,
    watch: &mut D,
) -> Result<(), RuntimeError> {
    library::set_encryption(
        |host, stream| Ok(Box::new(brique_tls::connect(host, stream)?)),
        |certificate, key| {
            let identity = brique_tls::Identity::new(certificate, key)?;
            Ok(std::sync::Arc::new(move |stream| {
                Ok(Box::new(identity.accept(stream)?) as Box<_>)
            }))
        },
    );
    library::set_sqlite(brique_sqlite::open);
    library::set_resize(brique_image::resize);
    interpret(module, out, limits, watch, 0, None)
}

/// Stack of the thread of a worker: the calls of its program are not on it.
const WORKER_STACK: usize = 4 * 1024 * 1024;

/// Runs the function `start` of the module: the entry function, or that of a
/// worker, which is given `link`.
fn interpret<W: Write, D: Watch>(
    module: &VerifiedModule,
    out: &mut W,
    limits: Limits,
    watch: &mut D,
    start: usize,
    link: Option<Value>,
) -> Result<(), RuntimeError> {
    let m = module.module();
    // waited for when this function returns
    let mut workers = Workers::default();
    // what their threads share
    let mut shared: Option<Arc<VerifiedModule>> = None;
    let decode = |(i, f)| Decoded::new(i, f, if D::ON { watch.statements(i) } else { &[] });
    let decoded: Vec<Decoded> = m.functions.iter().enumerate().map(decode).collect();
    let entry = &m.functions[start]; // verified, or checked by who asked
    let mut locals = vec![Value::Unit; entry.local_count as usize];
    if let (Some(link), Some(first)) = (link, locals.first_mut()) {
        *first = link;
    }
    let mut frames = vec![Frame {
        func: entry,
        dec: &decoded[start],
        stack: Vec::new(),
        locals,
        pc: 0,
        seen: 0,
        guarded: false,
    }];
    let defs = Defs {
        structs: m
            .structs
            .iter()
            .map(|d| StructDef {
                name: d.name.clone(),
                fields: d.fields.clone(),
            })
            .collect(),
        enums: m
            .enums
            .iter()
            .map(|d| EnumDef {
                name: d.name.clone(),
                variants: d.variants.iter().map(|v| v.name.clone()).collect(),
            })
            .collect(),
    };
    let mut steps: u64 = 0;
    let mut ffi = Ffi::new(m.externs.len());
    // Vectors from finished frames, reused so calls do not hit the allocator.
    let mut spare: Vec<Vec<Value>> = Vec::new();
    // Shared by every task. Code that reads one before it is set (only
    // possible in hand-written bytecode) finds a `Unit` and fails cleanly.
    let mut globals = vec![Value::Unit; m.global_count as usize]; // verified: bounded
                                                                  // `frames` are those of the running task; the scheduler keeps the others.
    let mut sched = Scheduler::new();
    // the statement at the current instruction has been seen
    let mut seen = false;
    loop {
        // the limit is against programs that turn round without an end, not
        // against those that wait for somebody
        if std::mem::take(&mut sched.waited) {
            steps = 0;
        }
        let depth = frames.len();
        let top = frames.last_mut().expect("frames is never empty here");
        let skip = std::mem::take(&mut seen);
        let exit = top.exec::<W, D>(
            m,
            &mut globals,
            out,
            limits,
            &mut steps,
            &mut ffi,
            &defs,
            skip,
        );
        let exit = match exit {
            Ok(exit) => exit,
            Err(e) => {
                let taken = frames.iter().rposition(|f| f.guarded);
                if let Some(at) = taken.filter(|_| e.kind.can_be_taken()) {
                    take_error(&mut frames, &mut globals, at, &e);
                    continue;
                }
                if D::ON {
                    watch.failed(&e, &Paused::new(&frames, &globals, &defs, sched.current));
                }
                return Err(e);
            }
        };
        match exit {
            Exit::Statement => {
                let here = top.pc as u32;
                let line = top.dec.lines[top.pc];
                let fresh = match top.seen.checked_sub(1) {
                    Some(last) => top.dec.lines[last as usize] != line || here <= last,
                    None => true,
                };
                top.seen = here + 1;
                let paused = Paused::new(&frames, &globals, &defs, sched.current);
                watch.statement(&paused, line, fresh);
                seen = true;
            }
            Exit::Halt => return Ok(()),
            Exit::StartWorker => {
                let at = top.pc - 1;
                let function = match top.stack.pop() {
                    Some(Value::Int(n)) => usize::try_from(n)
                        .ok()
                        .filter(|i| *i > 0 && m.functions.get(*i).is_some_and(|f| f.arity == 1)),
                    _ => None,
                };
                let Some(function) = function else {
                    return Err(top.mismatch(at, "`start_worker` of an unknown function"));
                };
                // what was printed comes before what the worker prints
                out.flush().map_err(|e| {
                    let why = format!("cannot write output: {e}");
                    top.fail(at, RuntimeErrorKind::Io, why)
                })?;
                let module = shared
                    .get_or_insert_with(|| Arc::new(module.clone()))
                    .clone();
                // C functions are refused when the program is checked
                let limits = Limits {
                    allow_ffi: false,
                    ..limits
                };
                let started = workers.start(WORKER_STACK, move |link| {
                    let mut out = WorkerOutput;
                    let run =
                        interpret(&module, &mut out, limits, &mut Nobody, function, Some(link));
                    run.map_err(|e| match e.kind {
                        RuntimeErrorKind::Exit(code) => format!("it called exit({code})"),
                        _ => e.to_string(),
                    })
                });
                top.stack.push(library::result(started));
            }
            Exit::Call(index) | Exit::Attempt(index) => {
                let at = top.pc - 1; // instruction index
                let problem = if depth >= limits.max_call_depth {
                    Some(format!(
                        "call stack too deep (limit is {} nested calls)",
                        limits.max_call_depth
                    ))
                } else if depth + sched.parked_frames >= limits.max_total_frames {
                    Some(format!(
                        "too many call frames across tasks (limit is {})",
                        limits.max_total_frames
                    ))
                } else {
                    None
                };
                if let Some(why) = problem {
                    let e = top.fail(at, RuntimeErrorKind::CallDepthExceeded, why);
                    if let Some(taken) = frames.iter().rposition(|f| f.guarded) {
                        take_error(&mut frames, &mut globals, taken, &e);
                        continue;
                    }
                    return Err(e);
                }
                let i = index as usize; // verified in range
                let mut callee = top.callee_frame(&m.functions[i], &decoded[i], &mut spare, at)?;
                callee.guarded = matches!(exit, Exit::Attempt(_));
                frames.push(callee);
            }
            Exit::Spawn(index) => {
                let at = top.pc - 1;
                if sched.live >= limits.max_tasks || sched.tasks.len() >= limits.max_collection_len
                {
                    return Err(top.fail(
                        at,
                        RuntimeErrorKind::TooManyTasks,
                        too_many_tasks(&limits),
                    ));
                }
                let i = index as usize; // verified in range
                let first = top.callee_frame(&m.functions[i], &decoded[i], &mut spare, at)?;
                let handle = sched.spawn(first);
                top.stack.push(Value::Task(handle));
            }
            Exit::Return(value) => {
                let mut value = value;
                if let Some(mut done) = frames.pop() {
                    if done.guarded {
                        value = library::result(Ok(value));
                    }
                    done.stack.clear();
                    done.locals.clear();
                    spare.push(done.stack);
                    spare.push(done.locals);
                }
                match frames.last_mut() {
                    Some(caller) => caller.stack.push(value),
                    // the entry function returned
                    None if sched.current == 0 => return Ok(()),
                    None => {
                        if D::ON {
                            watch.task_ended(sched.current);
                        }
                        sched.finish(value);
                        if !sched.resume(&mut frames) {
                            return Err(deadlock(m));
                        }
                    }
                }
            }
            Exit::Await(handle) => match sched.tasks.get_mut(handle) {
                Some(TaskSlot::Done(v)) => top.stack.push(v.clone()),
                Some(TaskSlot::Cancelled) => {
                    let at = top.pc - 1;
                    let why = "the task was cancelled".to_string();
                    let e = top.fail(at, RuntimeErrorKind::TaskCancelled, why);
                    let Some(taken) = frames.iter().rposition(|f| f.guarded) else {
                        return Err(e);
                    };
                    take_error(&mut frames, &mut globals, taken, &e);
                }
                Some(TaskSlot::Live { waiters, .. }) => {
                    waiters.push(sched.current);
                    sched.park(&mut frames);
                    if !sched.resume(&mut frames) {
                        return Err(deadlock(m));
                    }
                }
                None => return Err(top.mismatch(top.pc - 1, "`await` of an unknown task")),
            },
            Exit::Task(f, handle) => {
                let at = top.pc - 1;
                let Some(slot) = sched.tasks.get(handle) else {
                    return Err(top.mismatch(at, "unknown task"));
                };
                let done = matches!(slot, TaskSlot::Done(_));
                let cancelled = matches!(slot, TaskSlot::Cancelled);
                let answer = match f {
                    TaskFn::IsDone => done,
                    TaskFn::IsCancelled => cancelled,
                    TaskFn::Cancel => {
                        if handle == sched.current {
                            let why = "a task cannot cancel itself: return instead";
                            let e = top.fail(at, RuntimeErrorKind::TaskCancelled, why.to_string());
                            let Some(taken) = frames.iter().rposition(|f| f.guarded) else {
                                return Err(e);
                            };
                            take_error(&mut frames, &mut globals, taken, &e);
                            continue;
                        }
                        let stops = !done && !cancelled;
                        if stops {
                            if D::ON {
                                watch.task_ended(handle);
                            }
                            sched.cancel(handle);
                        }
                        stops
                    }
                };
                if let Some(top) = frames.last_mut() {
                    top.stack.push(Value::Bool(answer));
                }
            }
            Exit::IoStart(f) => {
                let at = top.pc - 1;
                if sched.live >= limits.max_tasks || sched.tasks.len() >= limits.max_collection_len
                {
                    return Err(top.fail(
                        at,
                        RuntimeErrorKind::TooManyTasks,
                        too_many_tasks(&limits),
                    ));
                }
                let handle = sched.tasks.len();
                let mut s = Stack {
                    stack: &mut top.stack,
                    bounds: bounds(&limits),
                };
                let started = s.io_start(f, out, handle, &mut sched.waits);
                let value = started.map_err(|e| top.fault(at, e))?;
                top.stack.push(Value::Task(handle));
                sched.wait(value);
            }
            Exit::Yield => {
                sched.arrivals();
                top.stack.push(Value::Unit);
                // With nobody else runnable the task simply carries on.
                if !sched.ready.is_empty() {
                    sched.ready.push_back(sched.current);
                    sched.park(&mut frames);
                    sched.resume(&mut frames);
                }
            }
        }
    }
}

/// The function at `taken` in `frames` was called by `attempt`: forget it and
/// those it called, and give the error to its caller.
fn take_error(
    frames: &mut Vec<Frame<'_>>,
    globals: &mut [Value],
    taken: usize,
    error: &RuntimeError,
) {
    if let Some(top) = frames.last_mut() {
        // the instruction that failed had the value of a global in a local one
        let before = top.pc.checked_sub(2).and_then(|i| top.dec.ops.get(i));
        let failed = top.pc.checked_sub(1).and_then(|i| top.dec.ops.get(i));
        if let (Some(Op::SwapGlobal(g, slot)), false) =
            (before, matches!(failed, Some(Op::SwapGlobal(..))))
        {
            let changes = matches!(
                failed,
                Some(
                    Op::ListPush(s)
                        | Op::ListSet(s)
                        | Op::MapSet(s)
                        | Op::SetAdd(s)
                        | Op::Remove(s)
                        | Op::FieldSet(s, _)
                ) if s == slot
            );
            if changes {
                std::mem::swap(&mut globals[*g as usize], &mut top.locals[*slot as usize]);
            }
        }
    }
    frames.truncate(taken);
    if let Some(caller) = frames.last_mut() {
        caller.stack.push(library::result(Err(error.summary())));
    }
}

fn too_many_tasks(limits: &Limits) -> String {
    format!(
        "too many tasks (limit is {} unfinished, {} in total)",
        limits.max_tasks, limits.max_collection_len
    )
}

fn bounds(limits: &Limits) -> Bounds {
    Bounds {
        max_string_len: limits.max_string_len,
        max_collection_len: limits.max_collection_len,
        allow_fs: limits.allow_fs,
        allow_env: limits.allow_env,
        allow_run: limits.allow_run,
        allow_net: limits.allow_net,
    }
}

fn deadlock(module: &Module) -> RuntimeError {
    RuntimeError {
        kind: RuntimeErrorKind::Deadlock,
        message: "deadlock: every task is waiting for another task".into(),
        function: module.functions[0].name.clone(),
        line: None,
    }
}

enum TaskSlot<'a> {
    /// Not finished. `frames` is empty while the task is the running one.
    Live {
        frames: Vec<Frame<'a>>,
        /// Tasks blocked in `await` on this one, in the order they blocked.
        waiters: Vec<usize>,
    },
    /// Finished; the result is kept for later `await`s.
    Done(Value),
    /// Stopped before it had a result.
    Cancelled,
}

/// Cooperative scheduler. Task 0 is the entry function.
struct Scheduler<'a> {
    /// One slot per task ever created; a handle is an index here.
    tasks: Vec<TaskSlot<'a>>,
    /// Runnable tasks other than the running one, oldest first.
    ready: VecDeque<usize>,
    current: usize,
    /// Number of unfinished tasks.
    live: usize,
    /// Call frames held by tasks that are not running.
    parked_frames: usize,
    /// What comes from outside the program.
    waits: Waits,
    /// The program stopped to wait for it.
    waited: bool,
}

impl<'a> Scheduler<'a> {
    fn new() -> Self {
        Scheduler {
            tasks: vec![TaskSlot::Live {
                frames: Vec::new(),
                waiters: Vec::new(),
            }],
            ready: VecDeque::new(),
            current: 0,
            live: 1,
            parked_frames: 0,
            waits: Waits::default(),
            waited: false,
        }
    }

    /// Queue a new task starting with `first`; returns its handle.
    fn spawn(&mut self, first: Frame<'a>) -> usize {
        let handle = self.tasks.len();
        self.tasks.push(TaskSlot::Live {
            frames: vec![first],
            waiters: Vec::new(),
        });
        self.ready.push_back(handle);
        self.live += 1;
        self.parked_frames += 1;
        handle
    }

    /// The running task ends with `value`: give it to the tasks waiting for it
    /// and make them runnable.
    fn finish(&mut self, value: Value) {
        self.end(self.current, value);
    }

    /// Add the task of a function that waits, or that gave `value` at once.
    fn wait(&mut self, value: Option<Value>) {
        self.live += usize::from(value.is_none());
        self.tasks.push(match value {
            Some(v) => TaskSlot::Done(v),
            None => TaskSlot::Live {
                frames: Vec::new(),
                waiters: Vec::new(),
            },
        });
    }

    /// Forget an unfinished task that is not running. Those that await it run
    /// their `await` again, which now says that it was cancelled.
    fn cancel(&mut self, task: usize) {
        let slot = std::mem::replace(&mut self.tasks[task], TaskSlot::Cancelled);
        let TaskSlot::Live { frames, waiters } = slot else {
            return;
        };
        self.live -= 1;
        self.parked_frames -= frames.len();
        self.ready.retain(|&t| t != task);
        self.waits.cancel(task);
        for w in waiters {
            if let TaskSlot::Live { frames, .. } = &mut self.tasks[w] {
                if let Some(f) = frames.last_mut() {
                    f.stack.push(Value::Task(task));
                    f.pc -= 1;
                    self.ready.push_back(w);
                }
            }
        }
    }

    /// Ends the tasks whose wait is over.
    fn arrivals(&mut self) {
        while let Some((task, value)) = self.waits.next(false) {
            self.end(task, value);
        }
    }

    fn end(&mut self, task: usize, value: Value) {
        let slot = std::mem::replace(&mut self.tasks[task], TaskSlot::Done(value.clone()));
        self.live -= 1;
        let TaskSlot::Live { waiters, .. } = slot else {
            return;
        };
        for w in waiters {
            // one that was cancelled meanwhile waits for nothing
            if let TaskSlot::Live { frames, .. } = &mut self.tasks[w] {
                if let Some(f) = frames.last_mut() {
                    f.stack.push(value.clone());
                }
                self.ready.push_back(w);
            }
        }
    }

    /// Set the running task aside, keeping its frames.
    fn park(&mut self, running: &mut Vec<Frame<'a>>) {
        if let TaskSlot::Live { frames, .. } = &mut self.tasks[self.current] {
            self.parked_frames += running.len();
            *frames = std::mem::take(running);
        }
    }

    /// Make the oldest runnable task the running one; `false` if there is none.
    /// Only unfinished tasks are ever queued.
    fn resume(&mut self, running: &mut Vec<Frame<'a>>) -> bool {
        self.arrivals();
        while self.ready.is_empty() {
            let Some((task, value)) = self.waits.next(true) else {
                return false;
            };
            self.waited = true;
            self.end(task, value);
        }
        let Some(next) = self.ready.pop_front() else {
            return false;
        };
        if let TaskSlot::Live { frames, .. } = &mut self.tasks[next] {
            *running = std::mem::take(frames);
        }
        self.parked_frames -= running.len();
        self.current = next;
        true
    }
}

/// Why a frame stopped executing.
enum Exit {
    /// Before a statement, for [`Watch`].
    Statement,
    Halt,
    Call(u32),
    /// A call whose errors go to the caller.
    Attempt(u32),
    Return(Value),
    Spawn(u32),
    Await(usize),
    Task(TaskFn, usize),
    Yield,
    /// A function that waits is called with `await`.
    IoStart(brique_bytecode::IoFn),
    /// `start_worker`, with the number of its function on the stack.
    StartWorker,
}

/// A function's code decoded once: one `Op` per instruction, with jump
/// targets rewritten from byte offsets to instruction indexes. `offs[i]` is
/// the byte offset of instruction `i`, used to find source lines for errors.
struct Decoded {
    ops: Vec<Op>,
    offs: Vec<u32>,
    /// For [`Watch`], else empty: the line of the statement that starts at each
    /// instruction, or 0.
    lines: Vec<u32>,
    /// The function's index.
    index: usize,
}

impl Decoded {
    fn new(index: usize, f: &Function, statements: &[(u32, u32)]) -> Decoded {
        let mut ops = Vec::new();
        let mut offs = Vec::new();
        let mut index_of = vec![u32::MAX; f.code.len() + 1];
        let mut at = 0;
        // Verified code decodes cleanly; on the impossible failure stop the
        // function with `Halt` rather than panic.
        while at < f.code.len() {
            let Ok(op) = Op::decode(&f.code, at) else {
                break;
            };
            index_of[at] = ops.len() as u32;
            offs.push(at as u32);
            at += op.len();
            ops.push(op);
        }
        index_of[at.min(f.code.len())] = ops.len() as u32;
        let target = |t: u32| index_of.get(t as usize).copied().unwrap_or(u32::MAX);
        for op in &mut ops {
            match op {
                Op::Jump(t)
                | Op::JumpIfFalse(t)
                | Op::JumpIfTrue(t)
                | Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t) => *t = target(*t),
                _ => {}
            }
        }
        ops.push(Op::Halt);
        offs.push(f.code.len() as u32);
        let mut lines = Vec::new();
        if !statements.is_empty() {
            lines = vec![0; ops.len()];
        }
        for (offset, line) in statements {
            if let Ok(i) = offs.binary_search(offset) {
                lines[i] = *line;
            }
        }
        Decoded {
            ops,
            offs,
            lines,
            index,
        }
    }
}

/// Foreign functions bound so far (lazily, on first call).
struct Ffi {
    loader: brique_ffi::Loader,
    bound: Vec<Option<brique_ffi::Function>>,
}

impl Ffi {
    fn new(externs: usize) -> Ffi {
        Ffi {
            loader: brique_ffi::Loader::new(),
            bound: (0..externs).map(|_| None).collect(),
        }
    }
}

impl<'a> Frame<'a> {
    /// The frame of a call to `function`, with its arguments moved off this
    /// frame's stack.
    fn callee_frame(
        &mut self,
        function: &'a Function,
        dec: &'a Decoded,
        spare: &mut Vec<Vec<Value>>,
        at: usize,
    ) -> Result<Frame<'a>, RuntimeError> {
        let Some(split) = self.stack.len().checked_sub(function.arity as usize) else {
            return Err(self.mismatch(at, "missing arguments"));
        };
        let mut locals = spare.pop().unwrap_or_default();
        locals.extend(self.stack.drain(split..));
        locals.resize(function.local_count as usize, Value::Unit);
        Ok(Frame {
            func: function,
            dec,
            stack: spare.pop().unwrap_or_default(),
            locals,
            pc: 0,
            seen: 0,
            guarded: false,
        })
    }
}

struct Frame<'a> {
    func: &'a Function,
    dec: &'a Decoded,
    stack: Vec<Value>,
    locals: Vec<Value>,
    pc: usize,
    /// For [`Watch`]: the last statement, as an instruction index, plus one.
    seen: u32,
    /// Called by `attempt`, which takes its errors.
    guarded: bool,
}

impl Frame<'_> {
    fn fail(&self, at: usize, kind: RuntimeErrorKind, message: impl Into<String>) -> RuntimeError {
        RuntimeError {
            kind,
            message: message.into(),
            function: self.func.name.clone(),
            line: self
                .dec
                .offs
                .get(at)
                .and_then(|&o| self.func.line_for(o as usize)),
        }
    }

    #[allow(clippy::too_many_arguments)] // one call site, in the hot loop
    fn exec<W: Write, D: Watch>(
        &mut self,
        module: &Module,
        globals: &mut [Value],
        out: &mut W,
        limits: Limits,
        steps: &mut u64,
        ffi: &mut Ffi,
        defs: &Defs,
        mut skip: bool,
    ) -> Result<Exit, RuntimeError> {
        let bounds = &bounds(&limits);
        loop {
            let pc = self.pc;
            if D::ON && !std::mem::take(&mut skip) && self.dec.lines.get(pc).is_some_and(|l| *l > 0)
            {
                return Ok(Exit::Statement);
            }
            let at = pc; // instruction index; `fail` maps it to a source line
            *steps += 1;
            if *steps > limits.max_steps {
                return Err(self.fail(
                    at,
                    RuntimeErrorKind::StepLimitExceeded,
                    format!("instruction limit of {} exceeded", limits.max_steps),
                ));
            }
            // A jump target that is not an instruction cannot occur in verified
            // code; it lands on the trailing `Halt` instead of panicking.
            let op = self.dec.ops.get(pc).copied().unwrap_or(Op::Halt);
            self.pc = pc + 1;

            match op {
                Op::PushInt(v) => self.stack.push(Value::Int(v)),
                Op::PushBool(v) => self.stack.push(Value::Bool(v)),
                Op::PushString(i) => {
                    let Some(Const::Str(s)) = module.constants.get(i as usize) else {
                        return Err(self.fail(at, RuntimeErrorKind::TypeMismatch, "bad constant"));
                    };
                    self.stack.push(Value::Str(Rc::from(s.as_str())));
                }
                Op::LoadLocal(i) => {
                    let v = match &self.locals[i as usize] {
                        Value::Int(n) => Value::Int(*n),
                        other => other.clone(),
                    };
                    self.stack.push(v);
                }
                Op::StoreLocal(i) => match self.stack.pop() {
                    Some(v) => self.locals[i as usize] = v,
                    None => return Err(self.mismatch(at, "operand stack underflow")),
                },
                Op::LoadGlobal(i) => self.stack.push(globals[i as usize].clone()),
                Op::StoreGlobal(i) => {
                    let v = self.pop(at)?;
                    globals[i as usize] = v;
                }
                Op::SwapGlobal(g, slot) => {
                    std::mem::swap(&mut globals[g as usize], &mut self.locals[slot as usize]);
                }
                Op::Dup => {
                    let v = self.pop(at)?;
                    self.stack.push(v.clone());
                    self.stack.push(v);
                }
                Op::Pop => {
                    self.pop(at)?;
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Rem
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                    if self.fast_int(op) => {}
                Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem => self.arith(op, at)?,
                Op::AddImm(_) | Op::SubImm(_) | Op::MulImm(_) | Op::DivImm(_) | Op::RemImm(_)
                    if self.fast_imm(op) => {}
                Op::AddImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Add, at)?;
                }
                Op::SubImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Sub, at)?;
                }
                Op::MulImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Mul, at)?;
                }
                Op::DivImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Div, at)?;
                }
                Op::RemImm(k) => {
                    self.stack.push(Value::Int(k));
                    self.arith(Op::Rem, at)?;
                }
                Op::IncLocal(slot, d) if self.fast_inc(slot, d) => {}
                Op::IncLocal(slot, d) => {
                    // slow path: not an `Int`, or the sum overflows
                    match self.locals.get(slot as usize) {
                        Some(Value::Int(a)) => {
                            let what = if d < 0 { "subtraction" } else { "addition" };
                            debug_assert!(a.checked_add(i64::from(d)).is_none());
                            return Err(self.overflow(at, what));
                        }
                        _ => return Err(self.mismatch(at, "expected an Int operand")),
                    }
                }
                Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t)
                    if self.fast_cmp_jump(op, t) => {}
                Op::JumpIfNotLt(t)
                | Op::JumpIfNotLe(t)
                | Op::JumpIfNotGt(t)
                | Op::JumpIfNotGe(t) => {
                    let b = self.pop_int(at)?;
                    let a = self.pop_int(at)?;
                    let holds = match op {
                        Op::JumpIfNotLt(_) => a < b,
                        Op::JumpIfNotLe(_) => a <= b,
                        Op::JumpIfNotGt(_) => a > b,
                        _ => a >= b,
                    };
                    if !holds {
                        self.pc = t as usize;
                    }
                }
                Op::Neg => {
                    let v = self.pop_int(at)?;
                    match v.checked_neg() {
                        Some(r) => self.stack.push(Value::Int(r)),
                        None => return Err(self.overflow(at, "negation")),
                    }
                }
                Op::Concat => {
                    let b = self.pop_str(at)?;
                    let a = self.pop_str(at)?;
                    let v = library::concat(&a, &b, bounds).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::Show => {
                    let v = self.pop(at)?;
                    let v = library::show(&v, defs, bounds).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::Eq | Op::Ne => {
                    let b = self.pop(at)?;
                    let a = self.pop(at)?;
                    if std::mem::discriminant(&a) != std::mem::discriminant(&b) {
                        return Err(self.mismatch(at, "equality operands differ in type"));
                    }
                    let eq = a == b;
                    self.stack
                        .push(Value::Bool(if op == Op::Eq { eq } else { !eq }));
                }
                Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                    let b = self.pop_int(at)?;
                    let a = self.pop_int(at)?;
                    let r = match op {
                        Op::Lt => a < b,
                        Op::Le => a <= b,
                        Op::Gt => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                Op::Not => {
                    let v = self.pop_bool(at)?;
                    self.stack.push(Value::Bool(!v));
                }
                Op::Jump(t) => self.pc = t as usize,
                Op::JumpIfFalse(t) => {
                    if let Some(Value::Bool(b)) = self.stack.last() {
                        if !*b {
                            self.pc = t as usize;
                        }
                        self.stack.pop();
                        continue;
                    }
                    if !self.pop_bool(at)? {
                        self.pc = t as usize;
                    }
                }
                Op::JumpIfTrue(t) => {
                    if self.pop_bool(at)? {
                        self.pc = t as usize;
                    }
                }
                Op::Print => {
                    let v = self.pop(at)?;
                    let res =
                        write_value(out, defs, &v, false, 0).and_then(|()| out.write_all(b"\n"));
                    if let Err(e) = res {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::Io,
                            format!("write failed: {e}"),
                        ));
                    }
                }
                Op::PushUnit => self.stack.push(Value::Unit),
                Op::PushFloat(v) => self.stack.push(Value::Float(v)),
                Op::PushUInt(v) => self.stack.push(Value::UInt(v)),
                Op::FAdd | Op::FSub | Op::FMul | Op::FDiv | Op::FRem => {
                    let b = self.pop_float(at)?;
                    let a = self.pop_float(at)?;
                    let r = match op {
                        Op::FAdd => a + b,
                        Op::FSub => a - b,
                        Op::FMul => a * b,
                        Op::FDiv => a / b,
                        _ => a % b,
                    };
                    self.stack.push(Value::Float(r));
                }
                Op::FNeg => {
                    let v = self.pop_float(at)?;
                    self.stack.push(Value::Float(-v));
                }
                Op::FLt | Op::FLe | Op::FGt | Op::FGe => {
                    let b = self.pop_float(at)?;
                    let a = self.pop_float(at)?;
                    let r = match op {
                        Op::FLt => a < b,
                        Op::FLe => a <= b,
                        Op::FGt => a > b,
                        _ => a >= b,
                    };
                    self.stack.push(Value::Bool(r));
                }
                Op::IntToFloat => {
                    let n = self.pop_int(at)?;
                    self.stack.push(Value::Float(n as f64));
                }
                Op::FloatToInt => {
                    let f = self.pop_float(at)?;
                    // 2^63 is exactly representable; valid results lie in [-2^63, 2^63).
                    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
                    if f.is_nan() || !(-LIMIT..LIMIT).contains(&f) {
                        return Err(self.fail(
                            at,
                            RuntimeErrorKind::InvalidConversion,
                            format!("cannot convert {f:?} to Int: not a finite value in range"),
                        ));
                    }
                    self.stack.push(Value::Int(f as i64));
                }
                Op::Call(i) => return Ok(Exit::Call(i)),
                Op::MakeClosure(func, n) => {
                    let Some(split) = self.stack.len().checked_sub(n as usize) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let captures = self.stack.split_off(split);
                    self.stack.push(Value::Closure(Rc::new(ClosureVal {
                        func,
                        code: 0,
                        captures,
                    })));
                }
                Op::CallValue(n) => {
                    let Some(split) = self.stack.len().checked_sub(n as usize + 1) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    // the closure is the last argument of its function
                    self.stack[split..].rotate_left(1);
                    let Some(Value::Closure(c)) = self.stack.last() else {
                        return Err(self.mismatch(at, "expected a function"));
                    };
                    let func = c.func;
                    // verified: the function exists
                    if module.functions[func as usize].arity != u32::from(n) + 1 {
                        return Err(self.mismatch(at, "wrong number of arguments"));
                    }
                    return Ok(Exit::Call(func));
                }
                Op::Attempt => {
                    let Some(Value::Closure(c)) = self.stack.last() else {
                        return Err(self.mismatch(at, "expected a function"));
                    };
                    let func = c.func;
                    if module.functions[func as usize].arity != 1 {
                        return Err(self.mismatch(at, "wrong number of arguments"));
                    }
                    return Ok(Exit::Attempt(func));
                }
                Op::Spawn(i) => return Ok(Exit::Spawn(i)),
                Op::Await => match self.pop(at)? {
                    Value::Task(id) => return Ok(Exit::Await(id)),
                    _ => return Err(self.mismatch(at, "`await` needs a task")),
                },
                Op::Task(f) => match self.pop(at)? {
                    Value::Task(t) => return Ok(Exit::Task(f, t)),
                    _ => return Err(self.mismatch(at, "not a task")),
                },
                Op::Yield => return Ok(Exit::Yield),
                Op::Return => {
                    let v = self.pop(at)?;
                    return Ok(Exit::Return(v));
                }
                Op::Str(f) => self.library(at, bounds, |s| s.str_call(f))?,
                Op::ListFn(f) => self.library(at, bounds, |s| s.list_call(f))?,
                Op::Num(NumFn::Fit(t)) if matches!(self.stack.last(), Some(Value::Int(n)) if t.holds(*n)) =>
                    {}
                Op::Num(f) => self.library(at, bounds, |s| s.num_call(f))?,
                Op::Math(f) => self.library(at, bounds, |s| s.math_call(f))?,
                Op::Json(f, def) => self.library(at, bounds, |s| s.json_call(f, def))?,
                Op::CallExtern(i) => self.extern_call(module, i, at, limits, ffi)?,
                Op::Io(brique_bytecode::IoFn::StartWorker) => return Ok(Exit::StartWorker),
                Op::Io(f) => self.library(at, bounds, |s| s.io_call(f, out))?,
                Op::IoStart(f) => return Ok(Exit::IoStart(f)),
                Op::AssertFail(i) => {
                    let msg = match module.constants.get(i as usize) {
                        Some(Const::Str(s)) => s.clone(),
                        _ => "assertion failed".to_string(),
                    };
                    return Err(self.fail(at, RuntimeErrorKind::AssertionFailed, msg));
                }
                Op::Trap => {
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::Trap,
                        "reached the end of a function without returning a value",
                    ));
                }
                Op::NewList => self.stack.push(Value::List(Rc::new(Vec::new()))),
                Op::ListAppend => {
                    let v = self.pop(at)?;
                    let done = match self.stack.last_mut() {
                        Some(list) => library::list_push(list, v, bounds),
                        None => Err(library::mismatch("expected a List operand")),
                    };
                    done.map_err(|e| self.fault(at, e))?;
                }
                Op::MakeTuple(n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let members: Rc<[Value]> = self.stack.drain(split..).collect();
                    self.stack.push(Value::Tuple(members));
                }
                Op::ListGet => {
                    let i = self.pop_int(at)?;
                    let list = self.pop(at)?;
                    let v = library::list_get(&list, i).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v.clone());
                }
                Op::TupleGet(k) => {
                    // also reads struct fields, which are numbered the same way
                    let base = self.pop(at)?;
                    let v = library::field(&base, k).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v.clone());
                }
                Op::MakeStruct(def, n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let fields: Vec<Value> = self.stack.drain(split..).collect();
                    self.stack
                        .push(Value::Struct(Rc::new(StructVal { def, fields })));
                }
                Op::MakeVariant(def, variant, n) => {
                    let n = n as usize;
                    let Some(split) = self.stack.len().checked_sub(n) else {
                        return Err(self.mismatch(at, "operand stack underflow"));
                    };
                    let fields: Vec<Value> = self.stack.drain(split..).collect();
                    self.stack.push(Value::Enum(Rc::new(EnumVal {
                        def,
                        variant,
                        fields,
                    })));
                }
                Op::Unwrap => {
                    let v = self.pop(at)?;
                    let v = library::unwrap(&v, defs).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::IsVariant(variant) => {
                    let Value::Enum(e) = self.pop(at)? else {
                        return Err(self.mismatch(at, "expected an enum operand"));
                    };
                    self.stack.push(Value::Bool(e.variant == variant));
                }
                Op::FieldSet(slot, k) => {
                    let v = self.pop(at)?;
                    library::set_field(&mut self.locals[slot as usize], k, v)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::ListLen => {
                    let v = self.pop(at)?;
                    let n = library::len(&v).map_err(|e| self.fault(at, e))?;
                    self.stack.push(Value::Int(n));
                }
                Op::NewMap => self.stack.push(Value::Map(Rc::new(BTreeMap::new()))),
                Op::NewSet => self.stack.push(Value::Set(Rc::new(BTreeSet::new()))),
                Op::MapInsert => {
                    let v = self.pop(at)?;
                    let k = self.pop_key(at)?;
                    let done = match self.stack.last_mut() {
                        Some(m) => library::map_set(m, k, v, bounds),
                        None => Err(library::mismatch("expected a Map operand")),
                    };
                    done.map_err(|e| self.fault(at, e))?;
                }
                Op::SetInsert => {
                    let k = self.pop_key(at)?;
                    let done = match self.stack.last_mut() {
                        Some(s) => library::set_add(s, k, bounds),
                        None => Err(library::mismatch("expected a Set operand")),
                    };
                    done.map_err(|e| self.fault(at, e))?;
                }
                Op::MapGet => {
                    let k = self.pop_key(at)?;
                    let m = self.pop(at)?;
                    let v = library::map_get(&m, &k).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::Has => {
                    let k = self.pop_key(at)?;
                    let c = self.pop(at)?;
                    let found = library::has(&c, &k).map_err(|e| self.fault(at, e))?;
                    self.stack.push(Value::Bool(found));
                }
                Op::Keys => {
                    let c = self.pop(at)?;
                    let v = library::keys(&c).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::Values => {
                    let c = self.pop(at)?;
                    let v = library::values(&c).map_err(|e| self.fault(at, e))?;
                    self.stack.push(v);
                }
                Op::MapSet(slot) => {
                    let v = self.pop(at)?;
                    let k = self.pop_key(at)?;
                    library::map_set(&mut self.locals[slot as usize], k, v, bounds)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::SetAdd(slot) => {
                    let k = self.pop_key(at)?;
                    library::set_add(&mut self.locals[slot as usize], k, bounds)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::Remove(slot) => {
                    let k = self.pop_key(at)?;
                    library::remove(&mut self.locals[slot as usize], &k)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::ListPush(slot) => {
                    let v = self.pop(at)?;
                    library::list_push(&mut self.locals[slot as usize], v, bounds)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::ListSet(slot) => {
                    let v = self.pop(at)?;
                    let i = self.pop_int(at)?;
                    library::list_set(&mut self.locals[slot as usize], i, v)
                        .map_err(|e| self.fault(at, e))?;
                }
                Op::Halt => return Ok(Exit::Halt),
            }
        }
    }

    /// `Int` arithmetic and comparison on the top two stack values. Returns
    /// `false`, leaving the stack untouched, if the operands are not both `Int`
    /// or the operation would fail; the caller then takes the slow path.
    #[inline(always)]
    fn fast_int(&mut self, op: Op) -> bool {
        let n = self.stack.len();
        if n < 2 {
            return false;
        }
        let (Value::Int(a), Value::Int(b)) = (&self.stack[n - 2], &self.stack[n - 1]) else {
            return false;
        };
        let (a, b) = (*a, *b);
        let v = match op {
            Op::Add => a.checked_add(b).map(Value::Int),
            Op::Sub => a.checked_sub(b).map(Value::Int),
            Op::Mul => a.checked_mul(b).map(Value::Int),
            Op::Div if b != 0 => a.checked_div(b).map(Value::Int),
            Op::Rem if b != 0 => a.checked_rem(b).map(Value::Int),
            Op::Lt => Some(Value::Bool(a < b)),
            Op::Le => Some(Value::Bool(a <= b)),
            Op::Gt => Some(Value::Bool(a > b)),
            Op::Ge => Some(Value::Bool(a >= b)),
            _ => None,
        };
        let Some(v) = v else {
            return false;
        };
        self.stack.pop();
        self.stack[n - 2] = v;
        true
    }

    /// Fast path of the immediate arithmetic instructions; `false` means
    /// take the general path (not an `Int`, overflow, ...).
    #[inline(always)]
    fn fast_imm(&mut self, op: Op) -> bool {
        let Some(Value::Int(a)) = self.stack.last_mut() else {
            return false;
        };
        let r = match op {
            Op::AddImm(k) => a.checked_add(k),
            Op::SubImm(k) => a.checked_sub(k),
            Op::MulImm(k) => a.checked_mul(k),
            Op::DivImm(k) => a.checked_div(k),
            Op::RemImm(k) => a.checked_rem(k),
            _ => None,
        };
        match r {
            Some(r) => {
                *a = r;
                true
            }
            None => false,
        }
    }

    #[inline(always)]
    fn fast_inc(&mut self, slot: u32, d: i32) -> bool {
        if let Some(Value::Int(a)) = self.locals.get_mut(slot as usize) {
            if let Some(r) = a.checked_add(i64::from(d)) {
                *a = r;
                return true;
            }
        }
        false
    }

    /// Fused compare-and-branch on two `Int`s; `false` leaves the stack alone.
    #[inline(always)]
    fn fast_cmp_jump(&mut self, op: Op, target: u32) -> bool {
        let n = self.stack.len();
        if n < 2 {
            return false;
        }
        let (Value::Int(a), Value::Int(b)) = (&self.stack[n - 2], &self.stack[n - 1]) else {
            return false;
        };
        let holds = match op {
            Op::JumpIfNotLt(_) => a < b,
            Op::JumpIfNotLe(_) => a <= b,
            Op::JumpIfNotGt(_) => a > b,
            _ => a >= b,
        };
        if !holds {
            self.pc = target as usize;
        }
        self.stack.truncate(n - 2);
        true
    }

    fn arith(&mut self, op: Op, at: usize) -> Result<(), RuntimeError> {
        let b = self.pop_int(at)?;
        let a = self.pop_int(at)?;
        let (result, what) = match op {
            Op::Add => (a.checked_add(b), "addition"),
            Op::Sub => (a.checked_sub(b), "subtraction"),
            Op::Mul => (a.checked_mul(b), "multiplication"),
            Op::Div | Op::Rem => {
                if b == 0 {
                    let what = if op == Op::Div {
                        "division"
                    } else {
                        "remainder"
                    };
                    return Err(self.fail(
                        at,
                        RuntimeErrorKind::DivisionByZero,
                        format!("{what} by zero"),
                    ));
                }
                if op == Op::Div {
                    (a.checked_div(b), "division")
                } else {
                    (a.checked_rem(b), "remainder")
                }
            }
            _ => unreachable!("arith called with non-arithmetic op"),
        };
        match result {
            Some(r) => {
                self.stack.push(Value::Int(r));
                Ok(())
            }
            None => Err(self.overflow(at, what)),
        }
    }

    fn overflow(&self, at: usize, what: &str) -> RuntimeError {
        self.fail(
            at,
            RuntimeErrorKind::IntegerOverflow,
            format!("integer overflow in {what}"),
        )
    }

    /// `CALL_EXTERN`: call a C function declared with `extern fn`.
    fn extern_call(
        &mut self,
        module: &Module,
        index: u32,
        at: usize,
        limits: Limits,
        ffi: &mut Ffi,
    ) -> Result<(), RuntimeError> {
        use brique_ffi::{Arg, Ret};
        let def = &module.externs[index as usize]; // verified in range
        if !limits.allow_ffi {
            return Err(self.fail(
                at,
                RuntimeErrorKind::Ffi,
                format!(
                    "call to foreign function `{}` refused: foreign calls are disabled (run with --allow-ffi)",
                    def.name
                ),
            ));
        }
        if ffi.bound[index as usize].is_none() {
            let f = ffi
                .loader
                .bind(def.lib.as_deref(), &def.name, &def.params, def.ret)
                .map_err(|e| self.fail(at, RuntimeErrorKind::Ffi, e))?;
            ffi.bound[index as usize] = Some(f);
        }
        let mut args = Vec::with_capacity(def.params.len());
        for _ in &def.params {
            args.push(match self.pop(at)? {
                Value::Int(n) => Arg::I(n),
                Value::Float(x) => Arg::F(x),
                _ => return Err(self.mismatch(at, "foreign call arguments must be Int or Float")),
            });
        }
        args.reverse();
        let f = ffi.bound[index as usize].as_ref().expect("bound above");
        let r = f
            .call(&args)
            .map_err(|e| self.fail(at, RuntimeErrorKind::Ffi, e))?;
        self.stack.push(match r {
            Ret::Int(n) => Value::Int(n),
            Ret::Float(x) => Value::Float(x),
            Ret::Unit => Value::Unit,
        });
        Ok(())
    }

    fn fault(&self, at: usize, (kind, message): Fault) -> RuntimeError {
        self.fail(at, kind, message)
    }

    /// Run a built-in function on this frame's stack.
    fn library(
        &mut self,
        at: usize,
        bounds: &Bounds,
        call: impl FnOnce(&mut Stack<'_>) -> Result<(), Fault>,
    ) -> Result<(), RuntimeError> {
        let mut s = Stack {
            stack: &mut self.stack,
            bounds: *bounds,
        };
        call(&mut s).map_err(|e| self.fault(at, e))
    }

    fn mismatch(&self, at: usize, msg: &str) -> RuntimeError {
        self.fail(at, RuntimeErrorKind::TypeMismatch, msg)
    }

    fn pop(&mut self, at: usize) -> Result<Value, RuntimeError> {
        // Verified code cannot underflow; stay panic-free regardless.
        self.stack
            .pop()
            .ok_or_else(|| self.mismatch(at, "operand stack underflow"))
    }

    fn pop_key(&mut self, at: usize) -> Result<Key, RuntimeError> {
        let v = self.pop(at)?;
        Key::from_value(&v).ok_or_else(|| self.mismatch(at, "expected an Int, String or Bool key"))
    }

    fn pop_int(&mut self, at: usize) -> Result<i64, RuntimeError> {
        match self.pop(at)? {
            Value::Int(n) => Ok(n),
            _ => Err(self.mismatch(at, "expected an Int operand")),
        }
    }

    fn pop_float(&mut self, at: usize) -> Result<f64, RuntimeError> {
        match self.pop(at)? {
            Value::Float(f) => Ok(f),
            _ => Err(self.mismatch(at, "expected a Float operand")),
        }
    }

    fn pop_bool(&mut self, at: usize) -> Result<bool, RuntimeError> {
        match self.pop(at)? {
            Value::Bool(b) => Ok(b),
            _ => Err(self.mismatch(at, "expected a Bool operand")),
        }
    }

    fn pop_str(&mut self, at: usize) -> Result<Rc<str>, RuntimeError> {
        match self.pop(at)? {
            Value::Str(s) => Ok(s),
            _ => Err(self.mismatch(at, "expected a String operand")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brique_bytecode::{verify, CodeBuilder, LineEntry, Module};

    fn module(ops: &[Op], locals: u32, consts: Vec<Const>) -> VerifiedModule {
        let mut b = CodeBuilder::new();
        for op in ops {
            b.emit(*op);
        }
        let m = Module {
            global_count: 0,
            externs: vec![],
            constants: consts,
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: locals,
                code: b.finish(),
                lines: vec![LineEntry { offset: 0, line: 7 }],
            }],
        };
        verify(m).expect("test program must verify")
    }

    fn run_ops(ops: &[Op]) -> Result<String, RuntimeError> {
        run_with(ops, 0, vec![], Limits::default())
    }

    fn run_with(
        ops: &[Op],
        locals: u32,
        consts: Vec<Const>,
        limits: Limits,
    ) -> Result<String, RuntimeError> {
        let m = module(ops, locals, consts);
        let mut out = Vec::new();
        run(&m, &mut out, limits)?;
        Ok(String::from_utf8(out).unwrap())
    }

    fn binop(a: i64, b: i64, op: Op) -> Result<String, RuntimeError> {
        run_ops(&[Op::PushInt(a), Op::PushInt(b), op, Op::Print, Op::Halt])
    }

    /// The type checker rules these out; hand-made bytecode does not.
    #[test]
    fn calling_a_value_is_checked() {
        let run_with = |ops: &[Op]| {
            let mut b = CodeBuilder::new();
            for op in ops {
                b.emit(*op);
            }
            let mut m = module(&[Op::Halt], 0, vec![]).module().clone();
            m.functions[0].code = b.finish();
            let mut b = CodeBuilder::new();
            b.emit(Op::LoadLocal(0));
            b.emit(Op::Return);
            m.functions.push(Function {
                name: "first".into(),
                arity: 2,
                local_count: 2,
                code: b.finish(),
                lines: vec![],
            });
            let m = verify(m).expect("must verify");
            let mut out = Vec::new();
            let r = run(&m, &mut out, Limits::default());
            r.map(|_| String::from_utf8(out).unwrap())
                .map_err(|e| e.to_string())
        };
        let good = [
            Op::MakeClosure(1, 0),
            Op::PushInt(7),
            Op::CallValue(1),
            Op::Print,
            Op::Halt,
        ];
        assert_eq!(run_with(&good), Ok("7\n".to_string()));
        let few = [Op::MakeClosure(1, 0), Op::CallValue(0), Op::Pop, Op::Halt];
        assert!(run_with(&few).unwrap_err().contains("arguments"));
        let no_function = [Op::PushInt(1), Op::CallValue(0), Op::Pop, Op::Halt];
        assert!(run_with(&no_function).unwrap_err().contains("function"));
    }

    #[test]
    fn arithmetic() {
        assert_eq!(binop(40, 2, Op::Add).unwrap(), "42\n");
        assert_eq!(binop(5, 7, Op::Sub).unwrap(), "-2\n");
        assert_eq!(binop(6, 7, Op::Mul).unwrap(), "42\n");
        assert_eq!(binop(7, 2, Op::Div).unwrap(), "3\n");
        assert_eq!(binop(-7, 2, Op::Div).unwrap(), "-3\n"); // truncates toward zero
        assert_eq!(binop(-7, 2, Op::Rem).unwrap(), "-1\n"); // sign follows dividend
    }

    #[test]
    fn overflow_is_an_error() {
        for (a, b, op) in [
            (i64::MAX, 1, Op::Add),
            (i64::MIN, 1, Op::Sub),
            (i64::MAX, 2, Op::Mul),
            (i64::MIN, -1, Op::Div),
            (i64::MIN, -1, Op::Rem),
        ] {
            let e = binop(a, b, op).unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::IntegerOverflow, "{op:?}");
            assert_eq!(e.line, Some(7));
        }
        let e = run_ops(&[Op::PushInt(i64::MIN), Op::Neg, Op::Print, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::IntegerOverflow);
    }

    #[test]
    fn boundary_values_that_do_not_overflow() {
        assert_eq!(
            binop(i64::MAX, 0, Op::Add).unwrap(),
            format!("{}\n", i64::MAX)
        );
        assert_eq!(
            binop(i64::MIN, 1, Op::Div).unwrap(),
            format!("{}\n", i64::MIN)
        );
        assert_eq!(binop(i64::MIN, 1, Op::Rem).unwrap(), "0\n");
    }

    #[test]
    fn division_by_zero() {
        for op in [Op::Div, Op::Rem] {
            let e = binop(1, 0, op).unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::DivisionByZero);
        }
        assert!(binop(1, 0, Op::Div)
            .unwrap_err()
            .to_string()
            .contains("division by zero"));
    }

    #[test]
    fn comparisons_and_logic() {
        let t =
            |a, b, op| run_ops(&[Op::PushInt(a), Op::PushInt(b), op, Op::Print, Op::Halt]).unwrap();
        assert_eq!(t(1, 2, Op::Lt), "true\n");
        assert_eq!(t(2, 2, Op::Le), "true\n");
        assert_eq!(t(2, 2, Op::Gt), "false\n");
        assert_eq!(t(3, 2, Op::Ge), "true\n");
        assert_eq!(t(2, 2, Op::Eq), "true\n");
        assert_eq!(t(2, 3, Op::Ne), "true\n");
        let o = run_ops(&[Op::PushBool(true), Op::Not, Op::Print, Op::Halt]).unwrap();
        assert_eq!(o, "false\n");
    }

    #[test]
    fn strings_concat_and_equality() {
        let consts = vec![Const::Str("foo".into()), Const::Str("bar".into())];
        let out = run_with(
            &[
                Op::PushString(0),
                Op::PushString(1),
                Op::Concat,
                Op::Dup,
                Op::Print,
                Op::PushString(0),
                Op::Eq,
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "foobar\nfalse\n");
    }

    #[test]
    fn locals() {
        let out = run_with(
            &[
                Op::PushInt(5),
                Op::StoreLocal(1),
                Op::LoadLocal(1),
                Op::LoadLocal(1),
                Op::Mul,
                Op::Print,
                Op::Halt,
            ],
            2,
            vec![],
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "25\n");
    }

    #[test]
    fn jumps_select_branches() {
        let mut b = CodeBuilder::new();
        b.emit(Op::PushBool(false));
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::PushInt(1));
        b.emit(Op::Print);
        let j = b.emit(Op::Jump(0));
        let else_at = b.here();
        b.emit(Op::PushInt(2));
        b.emit(Op::Print);
        let end = b.here();
        b.emit(Op::Halt);
        b.patch_jump(jf, else_at);
        b.patch_jump(j, end);
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 0,
                code: b.finish(),
                lines: vec![],
            }],
        })
        .unwrap();
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "2\n");
    }

    #[test]
    fn step_limit_stops_infinite_loops() {
        let mut b = CodeBuilder::new();
        let top = b.here();
        let j = b.emit(Op::Jump(0));
        b.patch_jump(j, top);
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 0,
                code: b.finish(),
                lines: vec![],
            }],
        })
        .unwrap();
        let limits = Limits {
            max_steps: 1_000,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);
        assert_eq!(e.line, None);
    }

    #[test]
    fn string_growth_is_bounded() {
        let consts = vec![Const::Str("xxxxxxxx".into())];
        let e = run_with(
            &[
                Op::PushString(0),
                Op::PushString(0),
                Op::Concat,
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits {
                max_string_len: 10,
                ..Limits::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StringTooLong);
    }

    #[test]
    fn hand_crafted_type_confusion_is_an_error_not_a_panic() {
        // Verifier cannot see value types; the VM must catch them.
        let e = run_ops(&[
            Op::PushBool(true),
            Op::PushInt(1),
            Op::Add,
            Op::Print,
            Op::Halt,
        ])
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = run_ops(&[
            Op::PushInt(1),
            Op::PushBool(true),
            Op::Eq,
            Op::Print,
            Op::Halt,
        ])
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = run_ops(&[Op::PushInt(1), Op::Not, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
    }

    fn two_fn(main: &[Op], callee: &[Op], arity: u32, locals: u32) -> VerifiedModule {
        let enc = |ops: &[Op]| {
            let mut b = CodeBuilder::new();
            for op in ops {
                b.emit(*op);
            }
            b.finish()
        };
        let mk = |name: &str, arity, local_count, code| Function {
            name: name.into(),
            arity,
            local_count,
            code,
            lines: vec![LineEntry { offset: 0, line: 3 }],
        };
        verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![
                mk("main", 0, 0, enc(main)),
                mk("f", arity, locals, enc(callee)),
            ],
        })
        .expect("test module must verify")
    }

    #[test]
    fn call_passes_arguments_in_order_and_returns_a_value() {
        // f(a, b) = a - b ; main prints f(10, 3)
        let m = two_fn(
            &[
                Op::PushInt(10),
                Op::PushInt(3),
                Op::Call(1),
                Op::Print,
                Op::Halt,
            ],
            &[Op::LoadLocal(0), Op::LoadLocal(1), Op::Sub, Op::Return],
            2,
            2,
        );
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "7\n");
    }

    #[test]
    fn callee_locals_beyond_parameters_start_as_unit_and_are_private() {
        // f(a): let t = a + 1; return t   (2 locals); main's own stack is untouched
        let m = two_fn(
            &[
                Op::PushInt(99),
                Op::PushInt(1),
                Op::Call(1),
                Op::Print,
                Op::Print,
                Op::Halt,
            ],
            &[
                Op::LoadLocal(0),
                Op::PushInt(1),
                Op::Add,
                Op::StoreLocal(1),
                Op::LoadLocal(1),
                Op::Return,
            ],
            1,
            2,
        );
        let mut out = Vec::new();
        run(&m, &mut out, Limits::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "2\n99\n");
    }

    #[test]
    fn unbounded_recursion_hits_the_depth_limit() {
        // f() calls itself forever
        let m = two_fn(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::Call(1), Op::Return],
            0,
            0,
        );
        let limits = Limits {
            max_call_depth: 50,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CallDepthExceeded);
        assert_eq!(e.function, "f");
        assert_eq!(e.line, Some(3));
        assert!(e.message.contains("limit is 50"));
    }

    #[test]
    fn deep_but_bounded_recursion_works_and_depth_is_exact() {
        // g(n) = n == 0 ? 0 : g(n - 1)
        let mut b = CodeBuilder::new();
        b.emit(Op::LoadLocal(0));
        b.emit(Op::PushInt(0));
        b.emit(Op::Eq);
        let jf = b.emit(Op::JumpIfFalse(0));
        b.emit(Op::PushInt(0));
        b.emit(Op::Return);
        let rec = b.here();
        b.patch_jump(jf, rec);
        b.emit(Op::LoadLocal(0));
        b.emit(Op::PushInt(1));
        b.emit(Op::Sub);
        b.emit(Op::Call(1));
        b.emit(Op::Return);
        let callee = b.finish();
        let main = {
            let mut b = CodeBuilder::new();
            b.emit(Op::PushInt(998));
            b.emit(Op::Call(1));
            b.emit(Op::Print);
            b.emit(Op::Halt);
            b.finish()
        };
        let mk = |name: &str, arity, local_count, code| Function {
            name: name.into(),
            arity,
            local_count,
            code,
            lines: vec![],
        };
        let m = verify(Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![mk("main", 0, 0, main), mk("g", 1, 1, callee)],
        })
        .unwrap();
        // 998 recursive calls + the first call + main = 1000 frames
        let at_limit = Limits {
            max_call_depth: 1000,
            ..Limits::default()
        };
        let mut out = Vec::new();
        run(&m, &mut out, at_limit).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "0\n");
        let below = Limits {
            max_call_depth: 999,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), below).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CallDepthExceeded);
    }

    #[test]
    fn trap_is_a_runtime_error() {
        let m = two_fn(&[Op::Call(1), Op::Pop, Op::Halt], &[Op::Trap], 0, 0);
        let e = run(&m, &mut Vec::new(), Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::Trap);
        assert_eq!(e.function, "f");
    }

    #[test]
    fn step_limit_counts_instructions_across_frames() {
        let m = two_fn(
            &[Op::Call(1), Op::Pop, Op::Halt],
            &[Op::PushUnit, Op::Return],
            0,
            0,
        );
        // main: CALL(1) .. f: PUSH_UNIT, RETURN (3) .. main: POP, HALT => 5 steps
        let ok = Limits {
            max_steps: 5,
            ..Limits::default()
        };
        assert!(run(&m, &mut Vec::new(), ok).is_ok());
        let tight = Limits {
            max_steps: 4,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), tight).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::StepLimitExceeded);
    }

    fn fbin(a: f64, b: f64, op: Op) -> String {
        run_ops(&[Op::PushFloat(a), Op::PushFloat(b), op, Op::Print, Op::Halt]).unwrap()
    }

    #[test]
    fn float_ops() {
        assert_eq!(fbin(1.5, 2.0, Op::FAdd), "3.5\n");
        assert_eq!(fbin(1.5, 2.0, Op::FSub), "-0.5\n");
        assert_eq!(fbin(1.5, 2.0, Op::FMul), "3.0\n");
        assert_eq!(fbin(1.0, 4.0, Op::FDiv), "0.25\n");
        assert_eq!(fbin(-7.5, 2.0, Op::FRem), "-1.5\n");
        assert_eq!(fbin(1.0, 0.0, Op::FDiv), "inf\n");
        assert_eq!(fbin(0.0, 0.0, Op::FDiv), "NaN\n");
        assert_eq!(fbin(1.0, 2.0, Op::FLt), "true\n");
        assert_eq!(fbin(2.0, 2.0, Op::FLe), "true\n");
        assert_eq!(fbin(f64::NAN, 2.0, Op::FGe), "false\n");
        assert_eq!(fbin(f64::NAN, f64::NAN, Op::Eq), "false\n");
        assert_eq!(fbin(f64::NAN, f64::NAN, Op::Ne), "true\n");
    }

    #[test]
    fn float_conversions_and_type_confusion() {
        let t = |ops: &[Op]| run_ops(ops);
        assert_eq!(
            t(&[Op::PushInt(3), Op::IntToFloat, Op::Print, Op::Halt]).unwrap(),
            "3.0\n"
        );
        assert_eq!(
            t(&[Op::PushFloat(-2.9), Op::FloatToInt, Op::Print, Op::Halt]).unwrap(),
            "-2\n"
        );
        let e = t(&[Op::PushFloat(f64::NAN), Op::FloatToInt, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::InvalidConversion);
        let e = t(&[Op::PushFloat(2f64.powi(63)), Op::FloatToInt, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::InvalidConversion);
        // hand-written bytecode that mixes types fails cleanly
        let e = t(&[Op::PushInt(1), Op::PushFloat(1.0), Op::FAdd, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = t(&[Op::PushFloat(1.0), Op::PushFloat(1.0), Op::Add, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
        let e = t(&[Op::PushFloat(1.0), Op::PushInt(1), Op::Eq, Op::Halt]).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::TypeMismatch);
    }

    #[test]
    fn write_errors_surface() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk on fire"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let m = module(&[Op::PushInt(1), Op::Print, Op::Halt], 0, vec![]);
        let e = run(&m, &mut Broken, Limits::default()).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::Io);
    }

    #[test]
    fn lists_tuples_and_printing() {
        let consts = vec![Const::Str("a\"b".into())];
        let out = run_with(
            &[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::PushInt(2),
                Op::ListAppend,
                Op::Print,
                Op::PushInt(7),
                Op::PushString(0),
                Op::MakeTuple(2),
                Op::Print,
                Op::NewList,
                Op::PushString(0),
                Op::ListAppend,
                Op::Print,
                Op::NewList,
                Op::Print,
                Op::PushString(0),
                Op::Print,
                Op::PushFloat(1.0),
                Op::PushBool(true),
                Op::MakeTuple(2),
                Op::TupleGet(0),
                Op::Print,
                Op::Halt,
            ],
            0,
            consts,
            Limits::default(),
        )
        .unwrap();
        assert_eq!(
            out,
            "[1, 2]\n(7, \"a\\\"b\")\n[\"a\\\"b\"]\n[]\na\"b\n1.0\n"
        );
    }

    #[test]
    fn list_value_semantics_and_in_place_updates() {
        // var a = [1]; let b = a; push(a, 2); a[0] = 9; print a; print b
        let out = run_with(
            &[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::StoreLocal(0),
                Op::LoadLocal(0),
                Op::StoreLocal(1),
                Op::PushInt(2),
                Op::ListPush(0),
                Op::PushInt(0),
                Op::PushInt(9),
                Op::ListSet(0),
                Op::LoadLocal(0),
                Op::Print,
                Op::LoadLocal(1),
                Op::Print,
                Op::LoadLocal(0),
                Op::ListLen,
                Op::Print,
                Op::LoadLocal(0),
                Op::LoadLocal(1),
                Op::Eq,
                Op::Print,
                Op::LoadLocal(1),
                Op::LoadLocal(1),
                Op::Eq,
                Op::Print,
                Op::Halt,
            ],
            2,
            vec![],
            Limits::default(),
        )
        .unwrap();
        assert_eq!(out, "[9, 2]\n[1]\n2\nfalse\ntrue\n");
    }

    #[test]
    fn index_errors_and_collection_limit() {
        for idx in [3, -1, i64::MIN] {
            let e = run_ops(&[
                Op::NewList,
                Op::PushInt(1),
                Op::ListAppend,
                Op::PushInt(idx),
                Op::ListGet,
                Op::Halt,
            ])
            .unwrap_err();
            assert_eq!(e.kind, RuntimeErrorKind::IndexOutOfBounds);
            assert!(e.message.contains("length 1"));
        }
        let e = run_with(
            &[
                Op::NewList,
                Op::StoreLocal(0),
                Op::PushInt(0),
                Op::PushInt(1),
                Op::ListSet(0),
                Op::Halt,
            ],
            1,
            vec![],
            Limits::default(),
        )
        .unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::IndexOutOfBounds);
        // push in a loop until the limit
        let mut b = CodeBuilder::new();
        b.emit(Op::NewList);
        b.emit(Op::StoreLocal(0));
        let top = b.here();
        b.emit(Op::PushInt(1));
        b.emit(Op::ListPush(0));
        b.emit(Op::Jump(top as u32));
        let m = Module {
            global_count: 0,
            externs: vec![],
            constants: vec![],
            structs: vec![],
            enums: vec![],
            functions: vec![Function {
                name: "main".into(),
                arity: 0,
                local_count: 1,
                code: b.finish(),
                lines: vec![],
            }],
        };
        let m = verify(m).unwrap();
        let limits = Limits {
            max_collection_len: 100,
            ..Limits::default()
        };
        let e = run(&m, &mut Vec::new(), limits).unwrap_err();
        assert_eq!(e.kind, RuntimeErrorKind::CollectionTooLarge);
    }
}
