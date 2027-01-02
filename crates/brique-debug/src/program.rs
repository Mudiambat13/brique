//! The thread of the program: it runs, stops, and answers while it is stopped.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use brique_compiler::debug::{DebugInfo, Place};
use brique_lsp::Json;
use brique_values::{Defs, RuntimeError, RuntimeErrorKind, Value};
use brique_vm::{FrameView, Limits, Paused, Watch};

use crate::calc::{Expression, Names};
use crate::{lock, values, Breakpoints, Shared};

pub(crate) struct Launch {
    pub module: brique_compiler::VerifiedModule,
    pub info: DebugInfo,
    pub limits: Limits,
    /// Path of each file.
    pub files: Vec<PathBuf>,
    pub stop_on_entry: bool,
    /// Without breakpoints, as `brique run` does.
    pub only_run: bool,
}

/// The output of the program, sent in pieces that are neither too small nor too
/// late.
struct Console {
    shared: Arc<Shared>,
    text: Vec<u8>,
    sent: Instant,
}

const DELAY: Duration = Duration::from_millis(30);

impl Console {
    fn send(&mut self) {
        if !self.text.is_empty() {
            let text = String::from_utf8_lossy(&self.text).into_owned();
            self.shared.console("stdout", &text);
            self.text.clear();
        }
        self.sent = Instant::now();
    }

    fn send_if_late(&mut self) {
        if !self.text.is_empty() && self.sent.elapsed() > DELAY {
            self.send();
        }
    }
}

#[derive(Clone)]
struct Output(Rc<RefCell<Console>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut c = self.0.borrow_mut();
        c.text.extend_from_slice(bytes);
        if bytes.ends_with(b"\n") && (c.text.len() > 1 << 16 || c.sent.elapsed() > DELAY) {
            c.send();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().send();
        Ok(())
    }
}

/// When to stop next, breakpoints aside.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Nowhere,
    /// The next line that runs.
    Anywhere,
    /// The next one that is at most this deep in calls.
    Depth {
        task: usize,
        most: usize,
    },
}

/// What a number given to the editor stands for.
enum Reference {
    Locals(usize),
    Globals,
    /// A value, and how to write it.
    Inside(Value, String),
}

/// The names that the code of a call can use.
struct Visible<'a> {
    info: &'a DebugInfo,
    at: &'a Paused<'a>,
    frame: Option<FrameView<'a>>,
}

impl Names for Visible<'_> {
    fn variable(&self, name: &str) -> Option<Value> {
        let local = self.frame.as_ref().and_then(|f| {
            let all = &self.info.functions[f.function].variables;
            let exists = |v: &&brique_compiler::debug::Variable| {
                v.name == name && (v.start..v.end).contains(&f.offset)
            };
            match all.iter().rev().find(exists)?.place {
                Place::Local(i) => f.locals.get(i as usize),
                Place::Global(i) => self.at.globals.get(i as usize),
            }
        });
        let global = || {
            let i = self.info.globals.iter().position(|n| n == name)?;
            // a later statement gives it its value
            self.at.globals.get(i).filter(|v| !matches!(v, Value::Unit))
        };
        local.or_else(global).cloned()
    }
}

struct Debugger {
    shared: Arc<Shared>,
    questions: Receiver<Json>,
    info: DebugInfo,
    statements: Vec<Vec<(u32, u32)>>,
    files: Vec<PathBuf>,
    breakpoints: HashMap<usize, Breakpoints>,
    goal: Goal,
    only_run: bool,
    first: bool,
    output: Output,
    references: Vec<Reference>,
    /// The error that stopped the program.
    error: Option<String>,
}

pub(crate) fn run(launch: Launch, shared: Arc<Shared>, questions: Receiver<Json>) {
    let output = Output(Rc::new(RefCell::new(Console {
        shared: Arc::clone(&shared),
        text: Vec::new(),
        sent: Instant::now(),
    })));
    let of_function = |f: &brique_compiler::debug::FunctionInfo| {
        let pairs = f.statements.iter().map(|s| (s.offset, s.line));
        pairs.collect()
    };
    let mut debugger = Debugger {
        statements: launch.info.functions.iter().map(of_function).collect(),
        shared: Arc::clone(&shared),
        questions,
        info: launch.info,
        files: launch.files,
        breakpoints: HashMap::new(),
        goal: if launch.stop_on_entry && !launch.only_run {
            Goal::Anywhere
        } else {
            Goal::Nowhere
        },
        only_run: launch.only_run,
        first: true,
        output: output.clone(),
        references: Vec::new(),
        error: None,
    };
    // what workers print goes to the editor too; they are not paused
    let console = Arc::clone(&shared);
    brique_vm::set_worker_output(move |bytes| {
        console.console("stdout", &String::from_utf8_lossy(bytes));
    });
    let mut out = output.clone();
    let result = brique_vm::run_watched(&launch.module, &mut out, launch.limits, &mut debugger);
    output.0.borrow_mut().send();
    let code = match result {
        Ok(()) => 0,
        Err(e) => match e.kind {
            RuntimeErrorKind::Exit(code) => code,
            _ => {
                shared.console("stderr", &format!("{e}\n"));
                3
            }
        },
    };
    let code = Json::obj([("exitCode", Json::int(usize::from(code)))]);
    shared.event("exited", code);
    shared.event("terminated", Json::obj([]));
}

impl Watch for Debugger {
    fn statements(&self, function: usize) -> &[(u32, u32)] {
        self.statements.get(function).map_or(&[], Vec::as_slice)
    }

    fn statement(&mut self, at: &Paused, line: u32, fresh: bool) {
        self.output.0.borrow_mut().send_if_late();
        if !fresh || self.only_run {
            return;
        }
        if self.shared.changed.swap(false, Ordering::SeqCst) {
            self.breakpoints = lock(&self.shared.breakpoints).clone();
        }
        let entry = std::mem::take(&mut self.first);
        let breakpoint = self.breakpoint(at, line);
        let reached = match self.goal {
            Goal::Nowhere => false,
            Goal::Anywhere => true,
            Goal::Depth { task, most } => at.task == task && at.depth() <= most,
        };
        let reason = if breakpoint {
            "breakpoint"
        } else if self.shared.pause.load(Ordering::SeqCst) {
            "pause"
        } else if reached && entry {
            "entry"
        } else if reached {
            "step"
        } else {
            return;
        };
        self.stop(at, reason);
    }

    fn failed(&mut self, error: &RuntimeError, at: &Paused) {
        if !self.only_run && !matches!(error.kind, RuntimeErrorKind::Exit(_)) {
            self.error = Some(error.message.clone());
            self.stop(at, "exception");
        }
    }

    fn task_ended(&mut self, task: usize) {
        // a step out of its last call
        if matches!(self.goal, Goal::Depth { task: t, .. } if t == task) {
            self.goal = Goal::Anywhere;
        }
    }
}

fn number(arguments: &Json, key: &str) -> Option<usize> {
    match arguments.get(key) {
        Some(Json::Num(n)) => Some(*n as usize),
        _ => None,
    }
}

impl Debugger {
    /// Is there a breakpoint here, whose condition is true? One that cannot be
    /// calculated stops the program too: nobody would know otherwise.
    fn breakpoint(&self, at: &Paused, line: u32) -> bool {
        let Some(frame) = at.frames().next() else {
            return false;
        };
        let part = self.info.functions[frame.function].part;
        let Some(conditions) = self.breakpoints.get(&part).and_then(|b| b.get(&line)) else {
            return false;
        };
        let names = self.names(at, 0);
        conditions.iter().any(|c| {
            let Some(c) = c else {
                return true;
            };
            c.holds(at.defs, &names).unwrap_or_else(|why| {
                let text = format!("the condition of the breakpoint on line {line}: {why}\n");
                self.shared.console("stderr", &text);
                true
            })
        })
    }

    fn names<'a>(&'a self, at: &'a Paused<'a>, frame: usize) -> Visible<'a> {
        Visible {
            info: &self.info,
            at,
            frame: at.frames().nth(frame),
        }
    }

    /// Answer questions until the user goes on.
    fn stop(&mut self, at: &Paused, reason: &str) {
        self.output.0.borrow_mut().send();
        self.goal = Goal::Nowhere;
        self.references.clear();
        self.shared.pause.store(false, Ordering::SeqCst);
        self.shared.paused.store(true, Ordering::SeqCst);
        let mut body = vec![
            ("reason", Json::text(reason)),
            ("threadId", Json::int(1)),
            ("allThreadsStopped", Json::Bool(true)),
        ];
        if let Some(e) = &self.error {
            body.push(("description", Json::text("Runtime error")));
            body.push(("text", Json::text(e)));
        }
        let body = body.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        self.shared.event("stopped", Json::Obj(body));
        loop {
            let Ok(request) = self.questions.recv() else {
                // the editor has left
                return;
            };
            let empty = Json::obj([]);
            let arguments = request.get("arguments").unwrap_or(&empty);
            let deep = |most| Goal::Depth {
                task: at.task,
                most,
            };
            let goal = match request.get("command").and_then(Json::str).unwrap_or("") {
                "continue" => Some(Goal::Nowhere),
                "stepIn" => Some(Goal::Anywhere),
                "next" => Some(deep(at.depth())),
                "stepOut" => Some(deep(at.depth() - 1)),
                _ => None,
            };
            if let Some(goal) = goal {
                self.goal = goal;
                // values kept here would be copied by the program
                self.references.clear();
                let body = Json::obj([("allThreadsContinued", Json::Bool(true))]);
                self.shared.respond(&request, Ok(body));
                return;
            }
            let result = match request.get("command").and_then(Json::str).unwrap_or("") {
                "stackTrace" => Ok(self.stack_trace(at, arguments)),
                "scopes" => Ok(self.scopes(at, arguments)),
                "variables" => self.variables(at, arguments),
                "evaluate" => self.evaluate(at, arguments),
                _ => match &self.error {
                    Some(e) => Ok(Json::obj([
                        ("exceptionId", Json::text("Runtime error")),
                        ("description", Json::text(e)),
                        ("breakMode", Json::text("always")),
                    ])),
                    None => Err("there is no error".into()),
                },
            };
            self.shared.respond(&request, result);
        }
    }

    fn stack_trace(&self, at: &Paused, arguments: &Json) -> Json {
        let start = number(arguments, "startFrame").unwrap_or(0);
        let levels = number(arguments, "levels").filter(|n| *n > 0);
        let frames = at.frames().enumerate();
        let frames = frames.skip(start).take(levels.unwrap_or(usize::MAX));
        let frames = frames.map(|(i, f)| {
            let info = &self.info.functions[f.function];
            let mut fields = vec![
                ("id", Json::int(i + 1)),
                ("name", Json::text(f.name)),
                ("line", Json::int(self.line(&f) as usize)),
                ("column", Json::int(1)),
            ];
            if let (Some(path), false) = (self.files.get(info.part), info.statements.is_empty()) {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let source = Json::obj([
                    ("name", Json::text(&name)),
                    ("path", Json::text(&path.to_string_lossy())),
                ]);
                fields.push(("source", source));
            }
            Json::Obj(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
        });
        Json::obj([
            ("stackFrames", Json::Arr(frames.collect())),
            ("totalFrames", Json::int(at.depth())),
        ])
    }

    /// The line to show: of the statement about to run, or of the expression
    /// that calls or fails.
    fn line(&self, f: &FrameView) -> u32 {
        let statements = &self.info.functions[f.function].statements;
        let here = statements.binary_search_by_key(&f.offset, |s| s.offset);
        match here {
            Ok(i) => statements[i].line,
            Err(_) => f.line.unwrap_or(0),
        }
    }

    fn reference(&mut self, r: Reference) -> Json {
        self.references.push(r);
        Json::int(self.references.len())
    }

    fn scopes(&mut self, at: &Paused, arguments: &Json) -> Json {
        let frame = number(arguments, "frameId").unwrap_or(1).saturating_sub(1);
        let scope = |name: &str, reference| {
            Json::obj([
                ("name", Json::text(name)),
                ("variablesReference", reference),
                ("expensive", Json::Bool(false)),
            ])
        };
        let mut scopes = vec![scope("Local", self.reference(Reference::Locals(frame)))];
        // the first function has them among its own
        if frame + 1 < at.depth() && !self.info.globals.is_empty() {
            scopes.push(scope("Top level", self.reference(Reference::Globals)));
        }
        Json::obj([("scopes", Json::Arr(scopes))])
    }

    fn locals(&self, at: &Paused, frame: usize) -> Vec<(String, Value)> {
        let Some(f) = at.frames().nth(frame) else {
            return Vec::new();
        };
        let visible = self.info.functions[f.function].visible(f.offset);
        let value = |p| match p {
            Place::Local(i) => f.locals.get(i as usize),
            Place::Global(i) => at.globals.get(i as usize),
        };
        let pairs = visible
            .into_iter()
            .filter_map(|v| Some((v.name.clone(), value(v.place)?.clone())));
        pairs.collect()
    }

    fn globals(&self, at: &Paused) -> Vec<(String, Value)> {
        let named = self.info.globals.iter().zip(at.globals);
        // those of later statements hold nothing yet
        named
            .filter(|(_, v)| !matches!(v, Value::Unit))
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect()
    }

    /// The fields that describe a value, which the editor can open if it has
    /// something inside.
    fn describe(&mut self, defs: &Defs, v: &Value, path: &str) -> Vec<(String, Json)> {
        let inside = values::size(v, defs);
        let reference = if inside > 0 {
            self.reference(Reference::Inside(v.clone(), path.to_string()))
        } else {
            Json::int(0)
        };
        let mut fields = vec![
            ("type".to_string(), Json::Str(values::type_name(v, defs))),
            ("variablesReference".to_string(), reference),
        ];
        // the editor shows a long list by parts
        if inside > 100 {
            fields.push(("indexedVariables".to_string(), Json::int(inside)));
        }
        fields
    }

    fn variables(&mut self, at: &Paused, arguments: &Json) -> Result<Json, String> {
        let start = number(arguments, "start").unwrap_or(0);
        let count = number(arguments, "count").filter(|n| *n > 0);
        let count = count.unwrap_or(usize::MAX);
        let reference = number(arguments, "variablesReference").unwrap_or(0);
        let all = match reference
            .checked_sub(1)
            .and_then(|i| self.references.get(i))
        {
            Some(Reference::Locals(frame)) => self.locals(at, *frame),
            Some(Reference::Globals) => self.globals(at),
            Some(Reference::Inside(v, path)) => {
                let parts = values::parts(v, at.defs, start, count);
                let parts = parts.into_iter().map(|p| {
                    let path = format!("{path}{}", p.access);
                    (p.name, p.value, path)
                });
                let parts: Vec<_> = parts.collect();
                return Ok(self.list(at.defs, parts));
            }
            None => return Err("this value is not there any more".into()),
        };
        let all = all.into_iter().skip(start).take(count);
        let named: Vec<_> = all.map(|(n, v)| (n.clone(), v, n)).collect();
        Ok(self.list(at.defs, named))
    }

    fn list(&mut self, defs: &Defs, all: Vec<(String, Value, String)>) -> Json {
        let one = |(name, v, path): (String, Value, String)| {
            let mut fields = vec![
                ("name".to_string(), Json::Str(name)),
                ("value".to_string(), Json::Str(values::text(&v, defs))),
                ("evaluateName".to_string(), Json::text(&path)),
            ];
            fields.extend(self.describe(defs, &v, &path));
            Json::Obj(fields)
        };
        Json::obj([("variables", Json::Arr(all.into_iter().map(one).collect()))])
    }

    fn evaluate(&mut self, at: &Paused, arguments: &Json) -> Result<Json, String> {
        let written = arguments.get("expression").and_then(Json::str);
        let written = written.unwrap_or("").trim().trim_end_matches(';').trim();
        let frame = number(arguments, "frameId").unwrap_or(1).saturating_sub(1);
        let expression = Expression::read(written)?;
        let v = expression.value(at.defs, &self.names(at, frame))?;
        let mut fields = vec![("result".to_string(), Json::Str(values::text(&v, at.defs)))];
        let path = if expression.is_place() {
            written.to_string()
        } else {
            format!("({written})")
        };
        fields.extend(self.describe(at.defs, &v, &path));
        Ok(Json::Obj(fields))
    }
}
