//! Built-in functions for folders, paths, other programs, time and chance.

use std::cell::{Cell, RefCell};
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use brique_types::{IoFn, SocketKind};

use crate::library::{fault, flush, mismatch, Fault, Stack};
use crate::net::{self, Answer, Job, Open};
use crate::process::Process;
use crate::{EnumVal, RuntimeErrorKind, Value};

/// What the functions gave that depends on more than their arguments: the
/// time, chance, a line that was read. Running a program again with the same
/// journal gives the same values, as the interactive session needs.
#[derive(Debug, Clone, Default)]
pub struct Journal {
    values: Vec<Value>,
    next: usize,
}

thread_local! {
    static JOURNAL: RefCell<Option<Journal>> = const { RefCell::new(None) };
}

/// Runs `f`; the functions first give the values of `journal`, then add theirs.
pub fn with_journal<T>(journal: &mut Journal, f: impl FnOnce() -> T) -> T {
    journal.next = 0;
    JOURNAL.with_borrow_mut(|j| *j = Some(std::mem::take(journal)));
    let r = f();
    if let Some(j) = JOURNAL.with_borrow_mut(Option::take) {
        *journal = j;
    }
    r
}

/// Larger than any photo.
const MAX_IMAGE: u64 = 100 * 1024 * 1024;

/// Copies an image without what is hidden in it, and smaller if it has more than
/// `largest` points on a side.
pub(crate) fn clean_image(
    from: &str,
    to: &str,
    largest: Option<u32>,
) -> Result<crate::image::Info, String> {
    let reading = |e: std::io::Error| format!("cannot read `{from}`: {e}");
    if std::fs::metadata(from).map_err(reading)?.len() > MAX_IMAGE {
        return Err(format!("`{from}` is larger than {MAX_IMAGE} bytes"));
    }
    let bytes = std::fs::read(from).map_err(reading)?;
    let (info, copy) = match largest {
        Some(largest) => crate::image::small(&bytes, largest)?,
        None => crate::image::clean(&bytes)?,
    };
    std::fs::write(to, copy).map_err(|e| format!("cannot write `{to}`: {e}"))?;
    Ok(info)
}

pub(crate) fn journaled(f: IoFn) -> bool {
    matches!(
        f,
        IoFn::ReadLine
            | IoFn::Now
            | IoFn::Clock
            | IoFn::Sleep
            | IoFn::Random
            | IoFn::RandomInt
            | IoFn::PasswordHash
            | IoFn::SecretToken
    )
}

/// Is there a journal?
pub(crate) fn journaling() -> bool {
    JOURNAL.with_borrow(Option::is_some)
}

/// A time to wait; nothing if it is negative.
pub(crate) fn milliseconds_long(n: i64) -> Duration {
    Duration::from_millis(u64::try_from(n).unwrap_or(0))
}

pub(crate) fn replay() -> Option<Value> {
    JOURNAL.with_borrow_mut(|j| {
        let j = j.as_mut()?;
        let v = j.values.get(j.next).cloned()?;
        j.next += 1;
        Some(v)
    })
}

pub(crate) fn record(v: &Value) {
    JOURNAL.with_borrow_mut(|j| {
        if let Some(j) = j {
            j.values.push(v.clone());
            j.next = j.values.len();
        }
    });
}

/// What replaces the standard input: it appends a line to the text.
type Input = Box<dyn Fn(&mut String) -> std::io::Result<usize> + Send + Sync>;

static INPUT: OnceLock<Input> = OnceLock::new();

/// From now on `read_line` reads from `input`, in the whole process. Only the
/// first call counts.
pub fn set_input(input: impl Fn(&mut String) -> std::io::Result<usize> + Send + Sync + 'static) {
    let _ = INPUT.set(Box::new(input));
}

static ARGUMENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What `args()` gives, for the whole process.
pub fn set_arguments(list: impl IntoIterator<Item = String>) {
    let mut arguments = ARGUMENTS.lock().unwrap_or_else(PoisonError::into_inner);
    *arguments = list.into_iter().collect();
}

fn unit(r: std::io::Result<()>, what: impl FnOnce() -> String) -> Result<Value, String> {
    match r {
        Ok(()) => Ok(Value::Unit),
        Err(e) => Err(format!("cannot {}: {e}", what())),
    }
}

/// Milliseconds of a duration, as an `Int`.
fn milliseconds(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

const DAY: i64 = 86_400_000;

/// Year, month and day of a day counted from 1970-01-01, in the calendar used
/// today. (The algorithm counts years from March, in periods of 400.)
fn date_of(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let period = z.div_euclid(146_097);
    let of_period = z.rem_euclid(146_097);
    let year = (of_period - of_period / 1460 + of_period / 36_524 - of_period / 146_096) / 365;
    let of_year = of_period - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + period * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The opposite of [`date_of`].
fn day_of(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let period = year.div_euclid(400);
    let of_period = year.rem_euclid(400);
    let from_march = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * from_march + 2) / 5 + day - 1;
    let of_period = of_period * 365 + of_period / 4 - of_period / 100 + of_year;
    period * 146_097 + of_period - 719_468
}

/// Year, month, day, hour, minute, second in universal time.
fn parts(time: i64) -> [i64; 6] {
    let (year, month, day) = date_of(time.div_euclid(DAY));
    let seconds = time.rem_euclid(DAY) / 1000;
    [
        year,
        month,
        day,
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
    ]
}

fn format_date(time: i64) -> String {
    let [y, mo, d, h, mi, s] = parts(time);
    let sign = if y < 0 { "-" } else { "" };
    let y = y.abs();
    format!("{sign}{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Milliseconds that the clocks of `zone` are ahead of universal time at `time`.
fn zone_offset(zone: &str, time: i64) -> Result<i64, String> {
    let found = jiff::tz::TimeZone::get(zone)
        .map_err(|_| format!("there is no time zone named {zone:?}"))?;
    let moment = jiff::Timestamp::from_millisecond(time)
        .map_err(|_| format!("{time} is too far from today for a time zone"))?;
    Ok(i64::from(found.to_offset(moment).seconds()) * 1000)
}

/// As [`format_date`], with the clocks that are `offset` milliseconds ahead.
fn format_date_in(time: i64, offset: i64) -> String {
    let local = format_date(time.saturating_add(offset));
    let sign = if offset < 0 { '-' } else { '+' };
    let minutes = offset.unsigned_abs() / 60_000;
    let local = local.trim_end_matches('Z');
    format!("{local}{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// What a program that ended gave.
fn finished((code, output, errors): (i64, String, String)) -> Answer {
    Answer::Tuple(vec![
        Answer::Int(code),
        Answer::Text(output),
        Answer::Text(errors),
    ])
}

/// `YYYY-MM-DD`, alone or followed by `T` or a space and `HH:MM` or
/// `HH:MM:SS`, with or without a final `Z`.
fn parse_date(text: &str) -> Option<i64> {
    fn numbers<const N: usize>(text: &str, sep: char, widths: [usize; N]) -> Option<[i64; N]> {
        let mut found = [0; N];
        let mut pieces = text.split(sep);
        for (n, width) in found.iter_mut().zip(widths) {
            let piece = pieces.next()?;
            if piece.len() != width || !piece.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *n = piece.parse().ok()?;
        }
        pieces.next().is_none().then_some(found)
    }
    let (date, time) = match text.split_once(['T', ' ']) {
        Some((d, t)) => (d, Some(t.strip_suffix('Z').unwrap_or(t))),
        None => (text, None),
    };
    let [year, month, day] = numbers(date, '-', [4, 2, 2])?;
    let [h, m, s] = match time {
        None => [0, 0, 0],
        Some(t) => numbers(t, ':', [2, 2, 2]).or_else(|| {
            let [h, m] = numbers(t, ':', [2, 2])?;
            Some([h, m, 0])
        })?,
    };
    let days = day_of(year, month, day);
    // a day that does not exist comes back as another one
    let exists = (1..=12).contains(&month) && day >= 1 && date_of(days) == (year, month, day);
    (exists && h < 24 && m < 60 && s < 60).then(|| days * DAY + ((h * 60 + m) * 60 + s) * 1000)
}

/// The next of a sequence that starts anywhere (SplitMix64). Good for games and
/// samples, not for secrets.
fn next_random() -> u64 {
    thread_local! {
        static STATE: Cell<u64> = Cell::new({
            // the hasher of the standard library starts from system randomness
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u8(0);
            h.finish()
        });
    }
    STATE.with(|state| {
        let mut z = state.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        state.set(z);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

impl Stack<'_> {
    pub(crate) fn text(&self, s: String) -> Result<Value, Fault> {
        if s.len() > self.bounds.max_string_len {
            return Err(self.bounds.string_too_long());
        }
        Ok(Value::Str(Rc::from(s)))
    }

    fn list(&self, texts: Vec<String>) -> Result<Value, Fault> {
        if texts.len() > self.bounds.max_collection_len {
            return Err(self.bounds.too_large());
        }
        let items: Result<Vec<Value>, Fault> = texts.into_iter().map(|t| self.text(t)).collect();
        Ok(Value::List(Rc::new(items?)))
    }

    /// The program and its arguments, from the top of the stack.
    fn pop_command(&mut self) -> Result<(std::process::Command, String), Fault> {
        let Value::List(list) = self.pop()? else {
            return Err(mismatch("expected a list"));
        };
        let program = self.pop_str()?.to_string();
        let mut command = std::process::Command::new(&program);
        for a in list.iter() {
            let Value::Str(a) = a else {
                return Err(mismatch("expected a String"));
            };
            command.arg(&**a);
        }
        Ok((command, program))
    }

    /// Like [`Stack::job`], for all the functions that may wait but `sleep`.
    pub(crate) fn system_job(&mut self, f: IoFn) -> Result<Job, Fault> {
        let limit = self.bounds.max_string_len;
        let too_long = move || format!("more text than the limit of {limit} bytes");
        Ok(match f {
            IoFn::ReadLine => Box::new(move || {
                let mut line = String::new();
                let read = match INPUT.get() {
                    Some(input) => input(&mut line),
                    None => std::io::stdin().read_line(&mut line),
                };
                match read {
                    Ok(0) => Err("end of input".to_string()),
                    Ok(_) => {
                        line.truncate(line.trim_end_matches(['\n', '\r']).len());
                        if line.len() > limit {
                            return Err(too_long());
                        }
                        Ok(Answer::Text(line))
                    }
                    Err(e) => Err(format!("cannot read standard input: {e}")),
                }
            }),
            IoFn::RunCommand | IoFn::RunCommandInput => {
                let input = match f {
                    IoFn::RunCommandInput => self.pop_str()?.to_string(),
                    _ => String::new(),
                };
                let (command, program) = self.pop_command()?;
                Box::new(move || {
                    let process = Process::start(command, program, limit)?;
                    // another thread reads, so a long input cannot block; a
                    // program may end without reading all of it
                    if !input.is_empty() {
                        let _ = process.write(&input);
                    }
                    process.wait().map(finished)
                })
            }
            IoFn::WriteInput => {
                let text = self.pop_str()?.to_string();
                let process = self.pop_process()?;
                Box::new(move || process?.write(&text).map(|()| Answer::Unit))
            }
            IoFn::ReadOutput => {
                let process = self.pop_process()?;
                Box::new(move || process?.read_line().map(Answer::Text))
            }
            IoFn::SendMessage => {
                let text = self.pop_str()?.to_string();
                let link = self.pop_link()?;
                Box::new(move || link?.send(text).map(|()| Answer::Unit))
            }
            IoFn::ReceiveMessage => {
                let link = self.pop_link()?;
                Box::new(move || link?.receive().map(Answer::Text))
            }
            IoFn::WaitWorker => {
                let link = self.pop_link()?;
                Box::new(move || link?.wait().map(|()| Answer::Unit))
            }
            IoFn::WaitCommand => {
                let process = self.pop_process()?;
                Box::new(move || process?.wait().map(finished))
            }
            IoFn::PasswordHash => {
                let password = self.pop_str()?.to_string();
                Box::new(move || crate::secret::hash(&password).map(Answer::Text))
            }
            IoFn::PasswordCheck => {
                let kept = self.pop_str()?.to_string();
                let password = self.pop_str()?.to_string();
                Box::new(move || crate::secret::check(&password, &kept).map(Answer::Bool))
            }
            IoFn::ImageResize => {
                let largest = self.pop_int()?;
                let to = self.pop_str()?.to_string();
                let from = self.pop_str()?.to_string();
                Box::new(move || {
                    let largest = u32::try_from(largest)
                        .ok()
                        .filter(|n| (1..=20_000).contains(n))
                        .ok_or("the largest side of an image is from 1 to 20000")?;
                    let (kind, width, height) = clean_image(&from, &to, Some(largest))?;
                    Ok(Answer::Tuple(vec![
                        Answer::Text(kind.to_string()),
                        Answer::Int(width.into()),
                        Answer::Int(height.into()),
                    ]))
                })
            }
            _ => self.job(f)?,
        })
    }

    /// The functions of the `IO` instruction that are not about reading and
    /// writing.
    pub(crate) fn system_call<W: Write + ?Sized>(
        &mut self,
        f: IoFn,
        out: &mut W,
    ) -> Result<(), Fault> {
        let value = match f {
            IoFn::ListDir => {
                let path = self.pop_str()?;
                let names = std::fs::read_dir(&*path).and_then(|entries| {
                    entries
                        .map(|e| Ok(e?.file_name().to_string_lossy().into_owned()))
                        .collect::<std::io::Result<Vec<String>>>()
                });
                let r = match names {
                    Ok(mut names) => {
                        names.sort_unstable();
                        Ok(self.list(names)?)
                    }
                    Err(e) => Err(format!("cannot list `{path}`: {e}")),
                };
                self.push_result(r);
                return Ok(());
            }
            IoFn::CreateDir | IoFn::RemoveFile | IoFn::RemoveDir => {
                let path = self.pop_str()?;
                let (r, verb) = match f {
                    IoFn::CreateDir => (std::fs::create_dir_all(&*path), "create"),
                    IoFn::RemoveFile => (std::fs::remove_file(&*path), "remove"),
                    _ => (std::fs::remove_dir(&*path), "remove"),
                };
                self.push_result(unit(r, || format!("{verb} `{path}`")));
                return Ok(());
            }
            IoFn::Rename | IoFn::CopyFile => {
                let to = self.pop_str()?;
                let from = self.pop_str()?;
                let (r, verb) = if f == IoFn::Rename {
                    (std::fs::rename(&*from, &*to), "rename")
                } else {
                    (std::fs::copy(&*from, &*to).map(|_| ()), "copy")
                };
                self.push_result(unit(r, || format!("{verb} `{from}` to `{to}`")));
                return Ok(());
            }
            IoFn::IsDir => {
                let path = self.pop_str()?;
                Value::Bool(Path::new(&*path).is_dir())
            }
            IoFn::FileSize => {
                let path = self.pop_str()?;
                let r = match std::fs::metadata(&*path) {
                    Ok(m) => Ok(Value::Int(i64::try_from(m.len()).unwrap_or(i64::MAX))),
                    Err(e) => Err(format!("cannot read `{path}`: {e}")),
                };
                self.push_result(r);
                return Ok(());
            }
            IoFn::PathJoin => {
                let b = self.pop_str()?;
                let a = self.pop_str()?;
                self.text(Path::new(&*a).join(&*b).to_string_lossy().into_owned())?
            }
            IoFn::PathName | IoFn::PathParent | IoFn::PathExtension => {
                let path = self.pop_str()?;
                let path = Path::new(&*path);
                let part = match f {
                    IoFn::PathName => path.file_name(),
                    IoFn::PathParent => path.parent().map(Path::as_os_str),
                    _ => path.extension(),
                };
                let part = part.map_or(String::new(), |p| p.to_string_lossy().into_owned());
                self.text(part)?
            }
            IoFn::Args => {
                let arguments = ARGUMENTS.lock().unwrap_or_else(PoisonError::into_inner);
                self.list(arguments.clone())?
            }
            IoFn::EnvVar => {
                let name = self.pop_str()?;
                let value = match std::env::var_os(&*name) {
                    Some(v) => Some(self.text(v.to_string_lossy().into_owned())?),
                    None => None,
                };
                // enum 1 is `Option`
                Value::Enum(Rc::new(EnumVal {
                    def: 1,
                    variant: u8::from(value.is_none()),
                    fields: value.into_iter().collect(),
                }))
            }
            IoFn::Sha256 => {
                let text = self.pop_str()?;
                self.text(crate::secret::sha256(&text))?
            }
            IoFn::TotpCode => {
                let time = self.pop_int()?;
                let secret = self.pop_str()?;
                let r = match crate::secret::totp(&secret, time) {
                    Ok(code) => Ok(self.text(code)?),
                    Err(e) => Err(e),
                };
                self.push_result(r);
                return Ok(());
            }
            IoFn::SecretToken => {
                self.push_result(crate::secret::token().map(|t| Value::Str(Rc::from(t))));
                return Ok(());
            }
            IoFn::StartCommand => {
                let (command, program) = self.pop_command()?;
                // what was printed comes before what the program does
                flush(out)?;
                let started = Process::start(command, program, self.bounds.max_string_len);
                self.push_result(
                    started.map(|p| net::value(SocketKind::Process, Open::Process(Arc::new(p)))),
                );
                return Ok(());
            }
            IoFn::CloseInput => {
                if let Ok(process) = self.pop_process()? {
                    process.close_input();
                }
                Value::Unit
            }
            IoFn::KillCommand => {
                if let Ok(process) = self.pop_process()? {
                    process.kill();
                }
                Value::Unit
            }
            IoFn::IsRunning => {
                let process = self.pop_process()?;
                Value::Bool(process.is_ok_and(|p| p.is_running()))
            }
            IoFn::ZoneOffset => {
                let time = self.pop_int()?;
                let zone = self.pop_str()?;
                let r = zone_offset(&zone, time).map(Value::Int);
                self.push_result(r);
                return Ok(());
            }
            IoFn::LocalZone => {
                let name = jiff::tz::TimeZone::try_system()
                    .ok()
                    .and_then(|z| z.iana_name().map(str::to_string));
                self.text(name.unwrap_or_else(|| "UTC".to_string()))?
            }
            IoFn::FormatDateIn => {
                let zone = self.pop_str()?;
                let time = self.pop_int()?;
                let r = match zone_offset(&zone, time) {
                    Ok(offset) => Ok(self.text(format_date_in(time, offset))?),
                    Err(e) => Err(e),
                };
                self.push_result(r);
                return Ok(());
            }
            IoFn::ReadLine
            | IoFn::RunCommand
            | IoFn::RunCommandInput
            | IoFn::WriteInput
            | IoFn::ReadOutput
            | IoFn::WaitCommand
            | IoFn::SendMessage
            | IoFn::ReceiveMessage
            | IoFn::WaitWorker
            | IoFn::PasswordHash
            | IoFn::PasswordCheck
            | IoFn::ImageResize => {
                let job = self.system_job(f)?;
                // what was printed must be visible before a wait
                flush(out)?;
                self.push_result(job().map(Answer::into_value));
                return Ok(());
            }
            IoFn::Exit => {
                let code = self.pop_int()?;
                return Err(match u8::try_from(code) {
                    Ok(code) => fault(RuntimeErrorKind::Exit(code), format!("exit({code})")),
                    Err(_) => fault(
                        RuntimeErrorKind::Io,
                        format!("an exit code is between 0 and 255, not {code}"),
                    ),
                });
            }
            IoFn::OsName => self.text(std::env::consts::OS.to_string())?,
            IoFn::Now => Value::Int(match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(d) => milliseconds(d),
                Err(e) => -milliseconds(e.duration()),
            }),
            IoFn::Clock => {
                static START: OnceLock<Instant> = OnceLock::new();
                Value::Int(milliseconds(START.get_or_init(Instant::now).elapsed()))
            }
            IoFn::Sleep => {
                let n = self.pop_int()?;
                flush(out)?;
                std::thread::sleep(milliseconds_long(n));
                Value::Unit
            }
            IoFn::FormatDate => {
                let time = self.pop_int()?;
                self.text(format_date(time))?
            }
            IoFn::ParseDate => {
                let text = self.pop_str()?;
                let r = parse_date(&text)
                    .map(Value::Int)
                    .ok_or_else(|| format!("cannot parse {text:?} as a date"));
                self.push_result(r);
                return Ok(());
            }
            IoFn::DateParts => {
                let time = self.pop_int()?;
                Value::Tuple(Rc::from(parts(time).map(Value::Int).to_vec()))
            }
            // 53 bits, as many as a `Float` holds
            IoFn::Random => Value::Float((next_random() >> 11) as f64 / (1u64 << 53) as f64),
            IoFn::RandomInt => {
                let end = self.pop_int()?;
                let start = self.pop_int()?;
                if start >= end {
                    return Err(fault(
                        RuntimeErrorKind::IndexOutOfBounds,
                        format!("`random_int({start}, {end})`: there is no number to choose"),
                    ));
                }
                let span = end.wrapping_sub(start) as u64;
                let n = (u128::from(next_random()) * u128::from(span)) >> 64;
                Value::Int(start.wrapping_add(n as i64))
            }
            _ => return self.net_call(f, out),
        };
        self.stack.push(value);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for (time, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (-1, "1969-12-31T23:59:59Z"),
            (951_782_400_000, "2000-02-29T00:00:00Z"),
            (1_798_743_722_000, "2026-12-31T19:02:02Z"),
            (-62_135_596_800_000, "0001-01-01T00:00:00Z"),
            (253_402_300_799_000, "9999-12-31T23:59:59Z"),
        ] {
            assert_eq!(format_date(time), text);
            assert_eq!(
                parse_date(text),
                Some(time.div_euclid(1000) * 1000),
                "{text}"
            );
        }
        // no overflow at the ends
        format_date(i64::MIN);
        format_date(i64::MAX);
        for day in (-800_000..800_000).step_by(13) {
            let (y, m, d) = date_of(day);
            assert_eq!(day_of(y, m, d), day);
        }
    }

    #[test]
    fn written_dates() {
        let day = parse_date("2026-12-31");
        assert_eq!(parse_date("2026-12-31T00:00"), day);
        assert_eq!(parse_date("2026-12-31 00:00:00Z"), day);
        for bad in [
            "",
            "2026",
            "2026-13-01",
            "2026-02-29",
            "2026-00-10",
            "2026-01-00",
            "26-01-01",
            "2026-1-1",
            "2026-01-01T24:00",
            "2026-01-01T10",
            "2026-01-01T10:60",
            "+026-01-01",
            "2026-01-01T",
            "2026-01-01-01",
            "é026-01-01",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
