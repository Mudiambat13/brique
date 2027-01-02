//! What a program waits for while its other tasks run: `await sleep(100)`,
//! `await http_read(c)`.
//!
//! Each wait is done by a thread of its own, which only holds plain data; the
//! thread of the program makes the values. Sleeping needs no thread.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::net::{Answer, Job};
use crate::Value;

/// Enough for the functions that wait, which call nothing of the program.
const STACK: usize = 512 * 1024;

type Arrival = (usize, Result<Answer, String>);

/// The waits of one program, each known by the number of its task.
pub struct Waits {
    sender: Sender<Arrival>,
    receiver: Receiver<Arrival>,
    /// The tasks whose wait is done by a thread.
    pending: HashSet<usize>,
    /// When to wake those that sleep.
    sleeping: BinaryHeap<Reverse<(Instant, usize)>>,
}

impl Default for Waits {
    fn default() -> Waits {
        let (sender, receiver) = channel();
        Waits {
            sender,
            receiver,
            pending: HashSet::new(),
            sleeping: BinaryHeap::new(),
        }
    }
}

impl Waits {
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.sleeping.is_empty()
    }

    /// Nobody wants what `task` waits for. What a thread already does for it
    /// still happens, and what it brings is thrown away.
    pub fn cancel(&mut self, task: usize) {
        self.pending.remove(&task);
        self.sleeping.retain(|Reverse((_, t))| *t != task);
    }

    pub(crate) fn sleep(&mut self, task: usize, time: Duration) {
        // later than any program lives, when the sum is too large
        let far = Duration::from_secs(u64::from(u32::MAX));
        let now = Instant::now();
        let end = now.checked_add(time.min(far)).unwrap_or(now);
        self.sleeping.push(Reverse((end, task)));
    }

    pub(crate) fn start(&mut self, task: usize, job: Job) {
        let sender = self.sender.clone();
        let run = move || {
            // nobody listens when the program ended first
            let _ = sender.send((task, job()));
        };
        let thread = std::thread::Builder::new()
            .name("brique wait".into())
            .stack_size(STACK);
        if thread.spawn(run).is_err() {
            let why = "too many operations are waiting at once".to_string();
            let _ = self.sender.send((task, Err(why)));
        }
        self.pending.insert(task);
    }

    /// The next wait that is over, and what it gave. With `block`, waits for
    /// one; `None` then means that there is nothing to wait for.
    pub fn next(&mut self, block: bool) -> Option<(usize, Value)> {
        loop {
            let now = Instant::now();
            if let Some(Reverse((end, task))) = self.sleeping.peek().copied() {
                if end <= now {
                    self.sleeping.pop();
                    return Some((task, Value::Unit));
                }
            }
            if let Ok(a) = self.receiver.try_recv() {
                match self.arrived(a) {
                    Some(done) => return Some(done),
                    None => continue,
                }
            }
            if !block || self.is_empty() {
                return None;
            }
            let next = self.sleeping.peek().map(|Reverse((end, _))| *end - now);
            let arrival = match next {
                Some(time) => self.receiver.recv_timeout(time),
                None => self
                    .receiver
                    .recv()
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            if let Some(done) = arrival.ok().and_then(|a| self.arrived(a)) {
                return Some(done);
            }
        }
    }

    /// `None` when the wait was cancelled: what it brings is dropped.
    fn arrived(&mut self, (task, answer): Arrival) -> Option<(usize, Value)> {
        self.pending.remove(&task).then(|| {
            let answer = answer.map(Answer::into_value);
            (task, crate::library::result(answer))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_to_end_comes_first() {
        let mut w = Waits::default();
        assert!(w.next(true).is_none());
        w.sleep(1, Duration::from_millis(1500));
        w.sleep(2, Duration::from_millis(5));
        w.start(
            3,
            Box::new(|| {
                std::thread::sleep(Duration::from_millis(30));
                Ok(Answer::Int(7))
            }),
        );
        assert!(w.next(false).is_none());
        let order: Vec<usize> = std::iter::from_fn(|| w.next(true))
            .map(|(t, _)| t)
            .collect();
        assert_eq!(order, [2, 3, 1]);
        assert!(w.is_empty());
        // no overflow
        w.sleep(1, Duration::MAX);
        assert!(w.next(false).is_none());
    }
}
