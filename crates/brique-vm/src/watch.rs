//! Seeing a program run, for a debugger. [`crate::run`] is compiled without it
//! and loses nothing.

use brique_values::{Defs, RuntimeError, Value};

use crate::Frame;

pub trait Watch {
    /// `false` leaves all this out of the machine.
    const ON: bool = true;

    /// The offset and the line of each statement of a function, by increasing
    /// offset.
    fn statements(&self, function: usize) -> &[(u32, u32)];

    /// A statement is about to run. `fresh` is false for one that follows
    /// another on the same line, as in `a(); b();`.
    fn statement(&mut self, at: &Paused, line: u32, fresh: bool);

    /// The program stops here, because of an error or of `exit`.
    fn failed(&mut self, error: &RuntimeError, at: &Paused);

    /// Another task than the first one has finished.
    fn task_ended(&mut self, task: usize);
}

pub(crate) struct Nobody;

impl Watch for Nobody {
    const ON: bool = false;

    fn statements(&self, _: usize) -> &[(u32, u32)] {
        &[]
    }
    fn statement(&mut self, _: &Paused, _: u32, _: bool) {}
    fn failed(&mut self, _: &RuntimeError, _: &Paused) {}
    fn task_ended(&mut self, _: usize) {}
}

/// A program between two instructions.
pub struct Paused<'p> {
    frames: &'p [Frame<'p>],
    pub globals: &'p [Value],
    pub defs: &'p Defs,
    /// The running task; 0 is the first.
    pub task: usize,
}

/// One call in progress.
pub struct FrameView<'p> {
    /// Index of the function.
    pub function: usize,
    pub name: &'p str,
    /// In the code of the function, where it is now.
    pub offset: u32,
    pub line: Option<u32>,
    pub locals: &'p [Value],
}

impl<'p> Paused<'p> {
    pub(crate) fn new(
        frames: &'p [Frame<'p>],
        globals: &'p [Value],
        defs: &'p Defs,
        task: usize,
    ) -> Self {
        Paused {
            frames,
            globals,
            defs,
            task,
        }
    }

    /// Calls in progress in the running task.
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// The calls in progress, the latest first.
    pub fn frames(&self) -> impl Iterator<Item = FrameView<'p>> + use<'p> {
        let last = self.frames.len().saturating_sub(1);
        let of = move |(i, f): (usize, &'p Frame<'p>)| {
            // a function that called another one is after its call instruction;
            // so is one that failed, but not one before a statement
            let stopped = i == last && f.seen as usize == f.pc + 1;
            let at = f.pc.saturating_sub(usize::from(!stopped));
            let offset = f.dec.offs.get(at).copied().unwrap_or(0);
            FrameView {
                function: f.dec.index,
                name: &f.func.name,
                offset,
                line: f.func.line_for(offset as usize),
                locals: &f.locals,
            }
        };
        self.frames.iter().enumerate().rev().map(of)
    }
}
