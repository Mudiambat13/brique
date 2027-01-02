//! Workers: functions of the program that run on threads of their own, with
//! values of their own. Only texts go from one to the other.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;

use brique_types::SocketKind;

use crate::net::{self, Open};
use crate::Value;

/// Most workers of one program, or of one worker, running at the same time.
const MAX_RUNNING: usize = 256;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One end of the two ways between a worker and who started it.
pub(crate) struct Link {
    /// `None` once nothing more will be sent.
    to: Mutex<Option<Sender<String>>>,
    from: Mutex<Receiver<String>>,
    /// The worker, at the end kept by who started it.
    thread: Mutex<Option<JoinHandle<Result<(), String>>>>,
    /// How it ended, once it was waited for.
    ended: Mutex<Option<Result<(), String>>>,
}

impl Link {
    fn pair() -> (Link, Link) {
        let (there, from_here) = channel();
        let (here, from_there) = channel();
        let end = |to, from| Link {
            to: Mutex::new(Some(to)),
            from: Mutex::new(from),
            thread: Mutex::new(None),
            ended: Mutex::new(None),
        };
        (end(there, from_there), end(here, from_here))
    }

    pub fn send(&self, text: String) -> Result<(), String> {
        let gone = || "the other side receives nothing any more".to_string();
        let to = lock(&self.to);
        to.as_ref().ok_or_else(gone)?.send(text).map_err(|_| gone())
    }

    /// Waits for the next message; an `Err` once none can come any more.
    pub fn receive(&self) -> Result<String, String> {
        lock(&self.from)
            .recv()
            .map_err(|_| "no more messages".to_string())
    }

    pub fn close(&self) {
        lock(&self.to).take();
    }

    /// Says that nothing more will be sent, and waits for the worker to end.
    pub fn wait(&self) -> Result<(), String> {
        let thread = lock(&self.thread);
        self.close();
        let mut thread = thread;
        if let Some(thread) = thread.take() {
            let end = thread
                .join()
                .unwrap_or_else(|_| Err("the worker failed".into()));
            *lock(&self.ended) = Some(end);
        }
        lock(&self.ended)
            .clone()
            .unwrap_or_else(|| Err("this is not a worker that was started here".into()))
    }

    fn is_running(&self) -> bool {
        match lock(&self.thread).as_ref() {
            Some(t) => !t.is_finished(),
            None => false,
        }
    }
}

/// Where what workers print goes, when it is not the standard output.
type Output = Box<dyn Fn(&[u8]) + Send + Sync>;

static OUTPUT: OnceLock<Output> = OnceLock::new();

/// From now on what workers print is given to `output`, in the whole process.
pub fn set_worker_output(output: impl Fn(&[u8]) + Send + Sync + 'static) {
    let _ = OUTPUT.set(Box::new(output));
}

/// The output of a worker.
#[derive(Default)]
pub struct WorkerOutput;

impl std::io::Write for WorkerOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match OUTPUT.get() {
            Some(output) => output(bytes),
            None => std::io::stdout().write_all(bytes)?,
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match OUTPUT.get() {
            Some(_) => Ok(()),
            None => std::io::stdout().flush(),
        }
    }
}

/// The workers that a program, or a worker, started. Dropping it says goodbye
/// to all of them and waits until they have ended.
#[derive(Default)]
pub struct Workers(Vec<Arc<Link>>);

impl Workers {
    /// Runs `body` on a thread of its own; it is given its end of the link, made
    /// there. Returns the other end, as the program sees it.
    pub fn start(
        &mut self,
        stack: usize,
        body: impl FnOnce(Value) -> Result<(), String> + Send + 'static,
    ) -> Result<Value, String> {
        if self.0.iter().filter(|l| l.is_running()).count() >= MAX_RUNNING {
            return Err(format!("more than {MAX_RUNNING} workers at the same time"));
        }
        let (here, there) = Link::pair();
        let thread = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || {
                let there = net::value(SocketKind::Worker, Open::Worker(Arc::new(there)));
                let end = body(there);
                // nobody may be waiting for it
                if let Err(why) = &end {
                    eprintln!("error in a worker: {why}");
                }
                end
            })
            .map_err(|e| format!("cannot start a worker: {e}"))?;
        *lock(&here.thread) = Some(thread);
        let here = Arc::new(here);
        self.0.push(here.clone());
        Ok(net::value(SocketKind::Worker, Open::Worker(here)))
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // first tell all, then wait: one may be waiting for another
        for link in &self.0 {
            link.close();
        }
        for link in &self.0 {
            let _ = link.wait();
        }
    }
}
