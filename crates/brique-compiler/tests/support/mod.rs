//! Random programs, with what they must print according to a second, plain
//! interpreter written here.

use std::fmt::Write as _;

use proptest::prelude::*;

/// An `Int` expression over the variables `a`, `b` and `c`.
#[derive(Debug, Clone)]
pub enum Int {
    Lit(i64),
    Var(usize),
    Neg(Box<Int>),
    Bin(char, Box<Int>, Box<Int>),
}

#[derive(Debug, Clone)]
pub enum Bool {
    Less(Box<Int>, Box<Int>),
    Equal(Box<Int>, Box<Int>),
    Not(Box<Bool>),
    And(Box<Bool>, Box<Bool>),
    Or(Box<Bool>, Box<Bool>),
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Set(usize, Int),
    Add(usize, Int),
    Print(Int),
    If(Bool, Vec<Stmt>, Vec<Stmt>),
    Repeat(u8, Vec<Stmt>),
    /// Calls a function of the program with two values, into a variable.
    Call(usize, Int, Int),
}

#[derive(Debug, Clone)]
pub struct Program {
    pub start: [i64; 3],
    /// The body of `fn f(a: Int, b: Int) -> Int`.
    pub function: Int,
    pub body: Vec<Stmt>,
}

const NAMES: [&str; 3] = ["a", "b", "c"];

fn number() -> impl Strategy<Value = i64> {
    prop_oneof![
        8 => -20..20_i64,
        1 => any::<i64>(),
        1 => prop::sample::select(vec![i64::MIN, i64::MIN + 1, i64::MAX, 1 << 32, -(1 << 31)]),
    ]
}

/// Over the first `variables` variables.
fn int(variables: usize) -> impl Strategy<Value = Int> {
    let leaf = prop_oneof![
        number().prop_map(Int::Lit),
        (0..variables).prop_map(Int::Var),
    ];
    leaf.prop_recursive(3, 16, 2, |inner| {
        prop_oneof![
            inner.clone().prop_map(|x| Int::Neg(Box::new(x))),
            (
                prop::sample::select(vec!['+', '-', '*', '/', '%']),
                inner.clone(),
                inner
            )
                .prop_map(|(op, x, y)| Int::Bin(op, Box::new(x), Box::new(y))),
        ]
    })
}

fn boolean() -> impl Strategy<Value = Bool> {
    let leaf = (any::<bool>(), int(3), int(3)).prop_map(|(less, x, y)| {
        if less {
            Bool::Less(Box::new(x), Box::new(y))
        } else {
            Bool::Equal(Box::new(x), Box::new(y))
        }
    });
    leaf.prop_recursive(2, 6, 2, |inner| {
        prop_oneof![
            inner.clone().prop_map(|x| Bool::Not(Box::new(x))),
            (inner.clone(), inner.clone()).prop_map(|(x, y)| Bool::And(Box::new(x), Box::new(y))),
            (inner.clone(), inner).prop_map(|(x, y)| Bool::Or(Box::new(x), Box::new(y))),
        ]
    })
}

fn stmt() -> impl Strategy<Value = Stmt> {
    let leaf = prop_oneof![
        (0..3_usize, int(3)).prop_map(|(v, e)| Stmt::Set(v, e)),
        (0..3_usize, int(3)).prop_map(|(v, e)| Stmt::Add(v, e)),
        int(3).prop_map(Stmt::Print),
        (0..3_usize, int(3), int(3)).prop_map(|(v, x, y)| Stmt::Call(v, x, y)),
    ];
    leaf.prop_recursive(2, 12, 3, |inner| {
        let block = prop::collection::vec(inner, 0..3);
        prop_oneof![
            (boolean(), block.clone(), block.clone()).prop_map(|(c, t, e)| Stmt::If(c, t, e)),
            (0..4_u8, block).prop_map(|(n, body)| Stmt::Repeat(n, body)),
        ]
    })
}

pub fn program() -> impl Strategy<Value = Program> {
    (
        [number(), number(), number()],
        int(2),
        prop::collection::vec(stmt(), 1..8),
    )
        .prop_map(|(start, function, body)| Program {
            start,
            function,
            body,
        })
}

fn literal(n: i64) -> String {
    match n {
        i64::MIN => "INT_MIN".to_string(),
        n if n < 0 => format!("(-{})", -n),
        n => n.to_string(),
    }
}

fn int_source(e: &Int) -> String {
    match e {
        Int::Lit(n) => literal(*n),
        Int::Var(v) => NAMES[*v].to_string(),
        Int::Neg(x) => format!("(-{})", int_source(x)),
        Int::Bin(op, x, y) => format!("({} {op} {})", int_source(x), int_source(y)),
    }
}

fn bool_source(e: &Bool) -> String {
    match e {
        Bool::Less(x, y) => format!("({} < {})", int_source(x), int_source(y)),
        Bool::Equal(x, y) => format!("({} == {})", int_source(x), int_source(y)),
        Bool::Not(x) => format!("(!{})", bool_source(x)),
        Bool::And(x, y) => format!("({} && {})", bool_source(x), bool_source(y)),
        Bool::Or(x, y) => format!("({} || {})", bool_source(x), bool_source(y)),
    }
}

fn block_source(stmts: &[Stmt], depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    for s in stmts {
        match s {
            Stmt::Set(v, e) => {
                let _ = writeln!(out, "{pad}{} = {};", NAMES[*v], int_source(e));
            }
            Stmt::Add(v, e) => {
                let _ = writeln!(out, "{pad}{} += {};", NAMES[*v], int_source(e));
            }
            Stmt::Print(e) => {
                let _ = writeln!(out, "{pad}print({});", int_source(e));
            }
            Stmt::Call(v, x, y) => {
                let (x, y) = (int_source(x), int_source(y));
                let _ = writeln!(out, "{pad}{} = f({x}, {y});", NAMES[*v]);
            }
            Stmt::If(c, then, otherwise) => {
                let _ = writeln!(out, "{pad}if {} {{", bool_source(c));
                block_source(then, depth + 1, out);
                let _ = writeln!(out, "{pad}}} else {{");
                block_source(otherwise, depth + 1, out);
                let _ = writeln!(out, "{pad}}}");
            }
            Stmt::Repeat(n, body) => {
                let _ = writeln!(out, "{pad}for _i{depth} in 0..{n} {{");
                block_source(body, depth + 1, out);
                let _ = writeln!(out, "{pad}}}");
            }
        }
    }
}

impl Program {
    pub fn source(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "fn f(a: Int, b: Int) -> Int {{");
        let _ = writeln!(out, "    return {};", int_source(&self.function));
        let _ = writeln!(out, "}}");
        for (name, value) in NAMES.iter().zip(self.start) {
            let _ = writeln!(out, "var {name} = {};", literal(value));
        }
        block_source(&self.body, 0, &mut out);
        let _ = writeln!(out, "print((a, b, c));");
        out
    }

    /// What it prints, and why it stops if it does not reach the end.
    pub fn expected(&self) -> (String, Option<&'static str>) {
        let mut run = Run {
            vars: self.start,
            function: &self.function,
            out: String::new(),
        };
        let stopped = run.block(&self.body).err();
        if stopped.is_none() {
            let [a, b, c] = run.vars;
            let _ = writeln!(run.out, "({a}, {b}, {c})");
        }
        (run.out, stopped)
    }
}

struct Run<'a> {
    vars: [i64; 3],
    function: &'a Int,
    out: String,
}

const OVERFLOW: &str = "integer overflow";

fn int_value(e: &Int, vars: &[i64]) -> Result<i64, &'static str> {
    Ok(match e {
        Int::Lit(n) => *n,
        Int::Var(v) => vars[*v],
        Int::Neg(x) => int_value(x, vars)?.checked_neg().ok_or(OVERFLOW)?,
        Int::Bin(op, x, y) => {
            let (x, y) = (int_value(x, vars)?, int_value(y, vars)?);
            if y == 0 && *op == '/' {
                return Err("division by zero");
            }
            if y == 0 && *op == '%' {
                return Err("remainder by zero");
            }
            match op {
                '+' => x.checked_add(y),
                '-' => x.checked_sub(y),
                '*' => x.checked_mul(y),
                '/' => x.checked_div(y),
                _ => x.checked_rem(y),
            }
            .ok_or(OVERFLOW)?
        }
    })
}

impl Run<'_> {
    fn holds(&self, e: &Bool) -> Result<bool, &'static str> {
        Ok(match e {
            Bool::Less(x, y) => int_value(x, &self.vars)? < int_value(y, &self.vars)?,
            Bool::Equal(x, y) => int_value(x, &self.vars)? == int_value(y, &self.vars)?,
            Bool::Not(x) => !self.holds(x)?,
            Bool::And(x, y) => self.holds(x)? && self.holds(y)?,
            Bool::Or(x, y) => self.holds(x)? || self.holds(y)?,
        })
    }

    fn block(&mut self, stmts: &[Stmt]) -> Result<(), &'static str> {
        for s in stmts {
            match s {
                Stmt::Set(v, e) => self.vars[*v] = int_value(e, &self.vars)?,
                Stmt::Add(v, e) => {
                    let more = int_value(e, &self.vars)?;
                    self.vars[*v] = self.vars[*v].checked_add(more).ok_or(OVERFLOW)?;
                }
                Stmt::Print(e) => {
                    let n = int_value(e, &self.vars)?;
                    let _ = writeln!(self.out, "{n}");
                }
                Stmt::Call(v, x, y) => {
                    let args = [int_value(x, &self.vars)?, int_value(y, &self.vars)?];
                    self.vars[*v] = int_value(self.function, &args)?;
                }
                Stmt::If(c, then, otherwise) => {
                    let branch = if self.holds(c)? { then } else { otherwise };
                    self.block(branch)?;
                }
                Stmt::Repeat(n, body) => {
                    for _ in 0..*n {
                        self.block(body)?;
                    }
                }
            }
        }
        Ok(())
    }
}
