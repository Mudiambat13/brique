//! `brique repl`: an interactive session on top of the VM.
//!
//! The language has no persistent global environment, so a session keeps the
//! accepted source text and, for every new input, compiles and runs the whole
//! text again. Programs are deterministic, so the output of the accepted part
//! is a prefix of the new output and only what follows it is shown. An input
//! that fails to compile or fails at run time is rejected and changes nothing.
//! A bare expression is evaluated by wrapping it in `print(..)` for display;
//! such an input is not kept, so it never runs twice.

use std::io::{BufRead, IsTerminal, Write};

use brique_compiler::compile_verified;
use brique_diagnostics::SourceFile;
use brique_lexer::{lex, TokenKind};
use brique_vm::{run, Limits};

#[derive(Default)]
pub struct Session {
    source: String,
    /// Output already shown for the accepted source.
    seen: String,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// The accepted source so far.
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Compile and run `source + extra`; the program's whole output on success.
    fn execute(&self, extra: &str) -> Result<String, String> {
        let text = format!("{}{}", self.source, extra);
        let file = SourceFile::new("<repl>", text);
        let module = compile_verified(&file).map_err(|diags| {
            diags
                .iter()
                .take(5)
                .map(|d| format!("error: {}", d.message))
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        let mut out = Vec::new();
        let result = run(&module, &mut out, Limits::default());
        let text = String::from_utf8_lossy(&out).into_owned();
        match result {
            Ok(()) => Ok(text),
            Err(e) => Err(format!("{e}")),
        }
    }

    fn new_part<'a>(&self, whole: &'a str) -> &'a str {
        whole.strip_prefix(self.seen.as_str()).unwrap_or(whole)
    }

    /// Evaluate one input (possibly several lines). `Ok` is the text to show.
    pub fn eval(&mut self, input: &str) -> Result<String, String> {
        let input = input.trim();
        if input.is_empty() {
            return Ok(String::new());
        }
        // A bare expression: try it as `print(expr);` first, without keeping it.
        if !input.ends_with(';') && !input.ends_with('}') {
            if let Ok(whole) = self.execute(&format!("\nprint({input});\n")) {
                return Ok(self.new_part(&whole).to_string());
            }
        }
        let stmt = if input.ends_with(';') || input.ends_with('}') {
            input.to_string()
        } else {
            format!("{input};")
        };
        let whole = self.execute(&format!("\n{stmt}\n"))?;
        let shown = self.new_part(&whole).to_string();
        self.source.push('\n');
        self.source.push_str(&stmt);
        self.source.push('\n');
        self.seen = whole;
        Ok(shown)
    }
}

/// Number of brackets still open in `text` (0 when balanced or unlexable).
pub fn open_brackets(text: &str) -> i64 {
    let (tokens, _) = lex(text);
    tokens.iter().fold(0, |d, t| match t.kind {
        TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => d + 1,
        TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => d - 1,
        _ => d,
    })
}

const HELP: &str = "\
Enter a statement, a declaration (const, fn, struct, enum, trait, impl) or an expression.
  :help     this text
  :source   show the accepted source
  :reset    forget everything
  :quit     leave (also Ctrl-D)
An input that fails is rejected and changes nothing.";

/// Run the interactive loop on stdin/stdout. Returns the exit code.
pub fn run_repl() -> u8 {
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
    let mut session = Session::new();
    let mut lines = stdin.lock().lines();
    let stdout = std::io::stdout();
    let prompt = |more: bool| {
        if tty {
            out!("{}", if more { "...   " } else { "brique> " });
            let _ = stdout.lock().flush();
        }
    };
    if tty {
        outln!(
            "BRIQUE {} — :help for help, :quit to leave",
            env!("CARGO_PKG_VERSION")
        );
    }
    let mut pending = String::new();
    loop {
        prompt(!pending.is_empty());
        let Some(Ok(line)) = lines.next() else {
            break;
        };
        if pending.is_empty() {
            match line.trim() {
                ":quit" | ":q" => break,
                ":help" | ":h" => {
                    outln!("{HELP}");
                    continue;
                }
                ":reset" => {
                    session.reset();
                    outln!("session cleared");
                    continue;
                }
                ":source" => {
                    out!("{}", session.source().trim_start());
                    continue;
                }
                t if t.starts_with(':') => {
                    outln!("unknown command `{t}` (try :help)");
                    continue;
                }
                _ => {}
            }
        }
        pending.push_str(&line);
        pending.push('\n');
        if open_brackets(&pending) > 0 {
            continue;
        }
        match session.eval(&pending) {
            Ok(text) => out!("{text}"),
            Err(e) => outln!("{e}"),
        }
        pending.clear();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_persists_and_output_is_not_repeated() {
        let mut s = Session::new();
        assert_eq!(s.eval("let x = 20;").unwrap(), "");
        assert_eq!(s.eval("print(x + 1);").unwrap(), "21\n");
        assert_eq!(s.eval("x * 2").unwrap(), "40\n");
        // the expression was not kept, the print statement was, but is not repeated
        assert_eq!(
            s.eval("fn sq(n: Int) -> Int { return n * n; }").unwrap(),
            ""
        );
        assert_eq!(s.eval("sq(x)").unwrap(), "400\n");
        assert_eq!(s.eval("var y = 1;").unwrap(), "");
        assert_eq!(s.eval("y += 5;").unwrap(), "");
        assert_eq!(s.eval("y").unwrap(), "6\n");
    }

    #[test]
    fn failing_input_changes_nothing() {
        let mut s = Session::new();
        s.eval("let a = 1;").unwrap();
        let before = s.source().to_string();
        assert!(s.eval("let b: Int = true;").unwrap_err().contains("error"));
        assert!(s
            .eval("print(1 / (a - 1));")
            .unwrap_err()
            .contains("division by zero"));
        assert_eq!(s.source(), before);
        assert_eq!(s.eval("a").unwrap(), "1\n");
    }

    #[test]
    fn brackets_are_counted() {
        assert_eq!(open_brackets("fn f() {\n"), 1);
        assert_eq!(open_brackets("fn f() {\n}\n"), 0);
        assert_eq!(open_brackets("foo(1,\n[2,"), 2);
    }
}
