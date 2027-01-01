//! A debugger for editors: a server of the Debug Adapter Protocol, over stdio.
//!
//! The program runs in this process, in the VM, on a thread of its own. It sends
//! its output, and answers by itself the questions asked while it is paused;
//! the other messages are answered here. Breakpoints, steps, calls in progress,
//! variables, run-time errors and conditions on breakpoints are supported.
//! Changing a variable is not.

mod calc;
mod program;
mod values;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use brique_diagnostics::SourceFile;
use brique_lsp::{read_message, write_message, Json};
use brique_vm::Limits;
use calc::Expression;
use program::Launch;

/// Stack of the program's thread, which also compiles nothing deeper than what
/// was already compiled. What is not used takes no memory.
const STACK_SIZE: usize = 64 * 1024 * 1024;

/// The breakpoints of a file, by line: each one with its condition.
type Breakpoints = BTreeMap<u32, Vec<Option<Arc<Expression>>>>;

/// What the program's thread and this one both use.
struct Shared {
    output: Mutex<(Box<dyn Write + Send>, usize)>,
    /// By file.
    breakpoints: Mutex<HashMap<usize, Breakpoints>>,
    /// They are not those the program knows.
    changed: AtomicBool,
    /// The user wants the program to stop.
    pause: AtomicBool,
    /// It is stopped and answers questions.
    paused: AtomicBool,
    /// Lines for `read_line`.
    lines: Mutex<VecDeque<String>>,
    new_line: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Send a message. An editor that left has nothing more to read.
    fn send(&self, fields: Vec<(&str, Json)>) {
        let mut output = lock(&self.output);
        output.1 += 1;
        let mut all = vec![("seq".to_string(), Json::int(output.1))];
        all.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
        let _ = write_message(&mut output.0, &Json::Obj(all));
    }

    fn event(&self, name: &str, body: Json) {
        self.send(vec![
            ("type", Json::text("event")),
            ("event", Json::text(name)),
            ("body", body),
        ]);
    }

    fn respond(&self, request: &Json, result: Result<Json, String>) {
        let field = |k| request.get(k).cloned().unwrap_or(Json::Null);
        let mut fields = vec![
            ("type", Json::text("response")),
            ("request_seq", field("seq")),
            ("command", field("command")),
            ("success", Json::Bool(result.is_ok())),
        ];
        match result {
            Ok(body) => fields.push(("body", body)),
            Err(why) => fields.push(("message", Json::Str(why))),
        }
        self.send(fields);
    }

    /// Text for the debug console: `stdout`, `stderr` or `console`.
    fn console(&self, category: &str, text: &str) {
        let body = [
            ("category", Json::text(category)),
            ("output", Json::text(text)),
        ];
        self.event("output", Json::obj(body));
    }

    /// For `read_line`: waits until somebody writes a line.
    fn read_line(&self, line: &mut String) -> usize {
        let mut lines = lock(&self.lines);
        if lines.is_empty() {
            self.console(
                "console",
                "(the program waits for a line: write it at the bottom of this console)\n",
            );
        }
        loop {
            if let Some(l) = lines.pop_front() {
                line.push_str(&l);
                line.push('\n');
                return l.len() + 1;
            }
            lines = self
                .new_line
                .wait(lines)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The same name for the same file, however it was written.
fn same_file(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A program that is compiled, and maybe not started yet.
struct Loaded {
    files: Vec<PathBuf>,
    /// The lines that have a statement, by file.
    lines: Vec<BTreeSet<u32>>,
    launch: Option<(Launch, Receiver<Json>)>,
    questions: Sender<Json>,
}

struct Session {
    shared: Arc<Shared>,
    program: Option<Loaded>,
}

/// Serve an editor until it leaves. Returns the exit code of the process, which
/// must then end: the program may still be running.
pub fn serve(mut input: impl BufRead, output: impl Write + Send + 'static) -> u8 {
    let shared = Arc::new(Shared {
        output: Mutex::new((Box::new(output), 0)),
        breakpoints: Mutex::default(),
        changed: AtomicBool::new(false),
        pause: AtomicBool::new(false),
        paused: AtomicBool::new(false),
        lines: Mutex::default(),
        new_line: Condvar::new(),
    });
    let of_program = Arc::clone(&shared);
    brique_values::library::set_input(move |line| Ok(of_program.read_line(line)));
    let mut session = Session {
        shared,
        program: None,
    };
    loop {
        match read_message(&mut input) {
            Ok(None) | Err(_) => return 1,
            // there is no request to answer
            Ok(Some(Err(_))) => {}
            Ok(Some(Ok(request))) => {
                let leaves = request.get("command").and_then(Json::str) == Some("disconnect");
                session.handle(request);
                if leaves {
                    return 0;
                }
            }
        }
    }
}

/// The line where a breakpoint will be, and its condition; or why it is refused.
fn place(
    program: &Loaded,
    part: Option<usize>,
    line: u32,
    condition: &str,
) -> Result<(u32, Option<Arc<Expression>>), String> {
    let part = part.ok_or("the program does not use this file")?;
    // a line without a statement means the next one that has one
    let found = program.lines[part].range(line..).next();
    let line = *found.ok_or("no statement starts here")?;
    if condition.trim().is_empty() {
        return Ok((line, None));
    }
    let condition = Expression::read(condition).map_err(|why| format!("condition: {why}"))?;
    Ok((line, Some(Arc::new(condition))))
}

impl Session {
    fn handle(&mut self, request: Json) {
        let empty = Json::obj([]);
        let arguments = request.get("arguments").unwrap_or(&empty);
        let result = match request.get("command").and_then(Json::str).unwrap_or("") {
            "initialize" => Ok(Json::obj([
                ("supportsConfigurationDoneRequest", Json::Bool(true)),
                ("supportsConditionalBreakpoints", Json::Bool(true)),
                ("supportsEvaluateForHovers", Json::Bool(true)),
                ("supportsExceptionInfoRequest", Json::Bool(true)),
            ])),
            "launch" => {
                let result = self.load(arguments);
                let ready = result.is_ok();
                self.shared.respond(&request, result);
                if ready {
                    // the breakpoints can be given now
                    self.shared.event("initialized", empty);
                }
                return;
            }
            "attach" => Err("a program that already runs cannot be debugged".into()),
            "setBreakpoints" => self.set_breakpoints(arguments),
            "configurationDone" => {
                self.shared.respond(&request, Ok(empty));
                self.start();
                return;
            }
            "threads" => Ok(Json::obj([(
                "threads",
                Json::Arr(vec![Json::obj([
                    ("id", Json::int(1)),
                    ("name", Json::text("program")),
                ])]),
            )])),
            "pause" => {
                self.shared.pause.store(true, Ordering::SeqCst);
                Ok(empty)
            }
            "setExceptionBreakpoints" | "disconnect" => Ok(empty),
            command @ ("continue" | "next" | "stepIn" | "stepOut" | "stackTrace" | "scopes"
            | "variables" | "evaluate" | "exceptionInfo") => {
                let paused = self.shared.paused.load(Ordering::SeqCst);
                if let (true, Some(p)) = (paused, &self.program) {
                    if matches!(command, "continue" | "next" | "stepIn" | "stepOut") {
                        self.shared.paused.store(false, Ordering::SeqCst);
                    }
                    // the program answers
                    let _ = p.questions.send(request);
                    return;
                }
                let text = |k| arguments.get(k).and_then(Json::str);
                match (command, text("context"), text("expression")) {
                    ("evaluate", Some("repl"), Some(line)) => {
                        lock(&self.shared.lines).push_back(line.to_string());
                        self.shared.new_line.notify_all();
                        Ok(Json::obj([
                            ("result", Json::text("")),
                            ("variablesReference", Json::int(0)),
                        ]))
                    }
                    _ => Err("the program is not paused".into()),
                }
            }
            other => Err(format!("`{other}` is not supported")),
        };
        self.shared.respond(&request, result);
    }

    /// Compile the program to debug.
    fn load(&mut self, arguments: &Json) -> Result<Json, String> {
        let text = |k| arguments.get(k).and_then(Json::str);
        let yes = |k| arguments.get(k) == Some(&Json::Bool(true));
        let texts = |k: &str| -> Result<Vec<String>, String> {
            let Some(list) = arguments.get(k) else {
                return Ok(Vec::new());
            };
            let all = list.arr().map(|l| l.iter().map(Json::str).collect());
            let all: Option<Vec<&str>> = all.flatten();
            let all = all.ok_or(format!("`{k}` must be a list of texts"))?;
            Ok(all.into_iter().map(String::from).collect())
        };
        if self.program.is_some() {
            return Err("a program is already there".into());
        }
        let mut limits = Limits {
            max_steps: u64::MAX,
            ..Limits::default()
        };
        for permission in texts("allow")? {
            match permission.as_str() {
                "fs" => limits.allow_fs = true,
                "env" => limits.allow_env = true,
                "run" => limits.allow_run = true,
                "net" => limits.allow_net = true,
                "ffi" => limits.allow_ffi = true,
                other => {
                    return Err(format!(
                        "`allow` contains `{other}`; the permissions are fs, env, run, net and ffi"
                    ))
                }
            }
        }
        if let Some(dir) = text("cwd") {
            std::env::set_current_dir(dir).map_err(|e| format!("cannot go to `{dir}`: {e}"))?;
        }
        let mut path = PathBuf::from(text("program").ok_or("`program` is missing")?);
        if path.is_dir() {
            path = brique_stone::manifest::load(&path)?.1;
            if path.ends_with(brique_stone::manifest::LIB_FILE) {
                return Err("this package is a library: it has no program to run".into());
            }
        }
        let file = brique_compiler::load_project(&path)?;
        let (module, info) = brique_compiler::compile_for_debug(&file).map_err(|errors| {
            self.report(&file, &errors);
            "the program has errors: they are in the debug console".to_string()
        })?;
        brique_vm::set_arguments(texts("args")?);

        let files: Vec<PathBuf> = file
            .parts()
            .iter()
            .map(|p| same_file(Path::new(&p.name)))
            .collect();
        let mut lines = vec![BTreeSet::new(); files.len()];
        for f in &info.functions {
            lines[f.part].extend(f.statements.iter().map(|s| s.line));
        }
        let shown = file.parts().iter().map(|p| {
            let path = Path::new(&p.name);
            std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
        });
        let (questions, receiver) = channel();
        let launch = Launch {
            module,
            info,
            limits,
            files: shown.collect(),
            stop_on_entry: yes("stopOnEntry"),
            only_run: yes("noDebug"),
        };
        self.program = Some(Loaded {
            files,
            lines,
            launch: Some((launch, receiver)),
            questions,
        });
        Ok(Json::obj([]))
    }

    fn report(&self, file: &SourceFile, errors: &[brique_diagnostics::Diagnostic]) {
        for e in errors.iter().take(20) {
            self.shared
                .console("stderr", &format!("{}\n", file.render(e)));
        }
    }

    fn set_breakpoints(&mut self, arguments: &Json) -> Result<Json, String> {
        let source = arguments.get("source").and_then(|s| s.get("path"));
        let path = same_file(Path::new(source.and_then(Json::str).unwrap_or("")));
        let program = self.program.as_ref().ok_or("there is no program yet")?;
        let part = program.files.iter().position(|f| *f == path);
        let wanted = arguments.get("breakpoints").and_then(Json::arr);
        let mut breakpoints = Breakpoints::new();
        let mut answers = Vec::new();
        for b in wanted.unwrap_or_default() {
            let line = match b.get("line") {
                Some(Json::Num(n)) => *n as u32,
                _ => 0,
            };
            let condition = b.get("condition").and_then(Json::str).unwrap_or("");
            let placed = place(program, part, line, condition);
            let (verified, line) = match &placed {
                Ok((line, _)) => (true, *line),
                Err(_) => (false, line),
            };
            let mut answer = vec![
                ("verified", Json::Bool(verified)),
                ("line", Json::int(line as usize)),
            ];
            match placed {
                Ok((line, condition)) => breakpoints.entry(line).or_default().push(condition),
                Err(why) => answer.push(("message", Json::Str(why))),
            }
            let answer = answer.into_iter().map(|(k, v)| (k.to_string(), v));
            answers.push(Json::Obj(answer.collect()));
        }
        if let Some(part) = part {
            lock(&self.shared.breakpoints).insert(part, breakpoints);
            self.shared.changed.store(true, Ordering::SeqCst);
        }
        Ok(Json::obj([("breakpoints", Json::Arr(answers))]))
    }

    fn start(&mut self) {
        let Some((launch, questions)) = self.program.as_mut().and_then(|p| p.launch.take()) else {
            return;
        };
        let shared = Arc::clone(&self.shared);
        let thread = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn(move || program::run(launch, shared, questions));
        if let Err(e) = thread {
            self.shared
                .console("stderr", &format!("cannot start: {e}\n"));
            self.shared.event("terminated", Json::obj([]));
        }
    }
}
