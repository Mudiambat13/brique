//! Programs that run while the program that started them goes on.

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long what a stopped program wrote is still waited for: a program that it
/// started itself can keep its output open.
const AFTER_KILL: Duration = Duration::from_secs(1);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a program wrote on one of its outputs and was not read yet.
#[derive(Default)]
struct Written {
    bytes: Vec<u8>,
    ended: bool,
    too_long: bool,
}

#[derive(Default)]
struct Output {
    written: Mutex<Written>,
    changed: Condvar,
}

impl Output {
    /// Reads `from` in a thread of its own, so that the program never waits for
    /// us to read.
    fn collect(mut from: impl Read + Send + 'static, limit: usize) -> Arc<Output> {
        let output = Arc::new(Output::default());
        let kept = output.clone();
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            loop {
                let read = match from.read(&mut chunk) {
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    read => read.unwrap_or(0),
                };
                let mut written = lock(&kept.written);
                if read == 0 {
                    written.ended = true;
                } else if written.bytes.len() + read > limit {
                    written.too_long = true;
                } else {
                    written.bytes.extend_from_slice(&chunk[..read]);
                }
                kept.changed.notify_all();
                if read == 0 {
                    return;
                }
            }
        });
        output
    }

    /// The next line, without its end.
    fn line(&self) -> Result<String, String> {
        let mut written = lock(&self.written);
        loop {
            if written.too_long {
                return Err("the program wrote more text than the limit".into());
            }
            let end = written.bytes.iter().position(|b| *b == b'\n');
            if end.is_some() || (written.ended && !written.bytes.is_empty()) {
                let length = end.map_or(written.bytes.len(), |e| e + 1);
                let mut line: Vec<u8> = written.bytes.drain(..length).collect();
                while matches!(line.last(), Some(b'\n' | b'\r')) {
                    line.pop();
                }
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
            if written.ended {
                return Err("end of output".into());
            }
            written = self
                .changed
                .wait(written)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Everything that was not read, once the output is closed or `until`.
    fn rest(&self, until: Option<Instant>) -> Result<String, String> {
        let mut written = lock(&self.written);
        while !written.ended {
            if until.is_some_and(|u| Instant::now() >= u) {
                break;
            }
            written = self
                .changed
                .wait_timeout(written, Duration::from_millis(20))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if written.too_long {
            return Err("the program wrote more text than the limit".into());
        }
        let bytes = std::mem::take(&mut written.bytes);
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// A running program. It is stopped when nothing refers to it any more.
pub(crate) struct Process {
    name: String,
    child: Mutex<Child>,
    input: Mutex<Option<ChildStdin>>,
    output: Arc<Output>,
    errors: Arc<Output>,
    killed: AtomicBool,
}

impl Process {
    pub fn start(mut command: Command, name: String, limit: usize) -> Result<Process, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run `{name}`: {e}"))?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(format!("cannot talk with `{name}`"));
        };
        Ok(Process {
            name,
            child: Mutex::new(child),
            input: Mutex::new(Some(input)),
            output: Output::collect(output, limit),
            errors: Output::collect(errors, limit),
            killed: AtomicBool::new(false),
        })
    }

    pub fn write(&self, text: &str) -> Result<(), String> {
        let mut input = lock(&self.input);
        let Some(pipe) = input.as_mut() else {
            return Err(format!("the input of `{}` is closed", self.name));
        };
        pipe.write_all(text.as_bytes())
            .and_then(|()| pipe.flush())
            .map_err(|e| format!("cannot write to `{}`: {e}", self.name))
    }

    pub fn close_input(&self) {
        lock(&self.input).take();
    }

    pub fn read_line(&self) -> Result<String, String> {
        self.output.line()
    }

    fn ended(&self) -> Result<Option<ExitStatus>, String> {
        lock(&self.child)
            .try_wait()
            .map_err(|e| format!("cannot wait for `{}`: {e}", self.name))
    }

    pub fn is_running(&self) -> bool {
        matches!(self.ended(), Ok(None))
    }

    pub fn kill(&self) {
        if self.is_running() {
            self.killed.store(true, Ordering::SeqCst);
            // it may have just ended by itself
            let _ = lock(&self.child).kill();
        }
    }

    /// Closes the input and waits for the end: the exit code (-1 if it was
    /// stopped by a signal), and the output and errors that were not read.
    pub fn wait(&self) -> Result<(i64, String, String), String> {
        // nobody else can be writing for ever to a program that does not read:
        // `kill_command` ends it, and the write with it
        if let Ok(mut input) = self.input.try_lock() {
            input.take();
        }
        let mut pause = Duration::from_millis(1);
        let status = loop {
            if let Some(status) = self.ended()? {
                break status;
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(20));
        };
        let until = self
            .killed
            .load(Ordering::SeqCst)
            .then(|| Instant::now() + AFTER_KILL);
        Ok((
            status.code().map_or(-1, i64::from),
            self.output.rest(until)?,
            self.errors.rest(until)?,
        ))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
        // so that the system forgets it
        let _ = lock(&self.child).wait();
    }
}
