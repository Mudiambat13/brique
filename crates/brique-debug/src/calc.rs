//! Expressions written in the editor, for conditions and the debug console.
//!
//! They have the syntax of BRIQUE, and its rules: no number is converted without
//! saying so. They cannot change the program: of its functions, only `len` and
//! `contains` can be called.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use brique_ast::{BinaryOp, Expr, ExprKind, InterpPart, StmtKind, UnaryOp};
use brique_values::{Bounds, Defs, EnumVal, Key, Value};

use crate::values;

/// An expression that is correct, as far as can be known without values.
pub(crate) struct Expression(Expr);

/// What a name stands for.
pub(crate) trait Names {
    fn variable(&self, name: &str) -> Option<Value>;
}

impl Expression {
    pub(crate) fn read(text: &str) -> Result<Expression, String> {
        let text = text.trim().trim_end_matches(';').trim_end();
        if text.is_empty() {
            return Err("an expression is missing".into());
        }
        // on its own line: `text` may end with a comment
        let (mut program, errors) = brique_parser::parse(&format!("let it = {text}\n;"));
        if let Some(e) = errors.first() {
            return Err(e.message.clone());
        }
        let init = match program.stmts.pop().map(|s| s.kind) {
            Some(StmtKind::Let { init, .. }) if program.stmts.is_empty() => init,
            _ => return Err("only one expression can be written here".into()),
        };
        possible(&init)?;
        Ok(Expression(init))
    }

    /// Is it a variable or something in it, which can be written again with
    /// more after it?
    pub(crate) fn is_place(&self) -> bool {
        let mut e = &self.0;
        loop {
            e = match &e.kind {
                ExprKind::Ident(_) => return true,
                ExprKind::Index { base, .. }
                | ExprKind::Field { base, .. }
                | ExprKind::TupleField { base, .. } => base,
                _ => return false,
            };
        }
    }

    pub(crate) fn value(&self, defs: &Defs, names: &dyn Names) -> Result<Value, String> {
        let calc = Calculation {
            defs,
            names,
            bounds: Bounds {
                max_string_len: 1 << 20,
                max_collection_len: 1 << 20,
                allow_fs: false,
                allow_env: false,
                allow_run: false,
                allow_net: false,
            },
            steps: Cell::new(0),
        };
        calc.expr(&self.0)
    }

    /// For a condition, which is a `Bool`.
    pub(crate) fn holds(&self, defs: &Defs, names: &dyn Names) -> Result<bool, String> {
        match self.value(defs, names)? {
            Value::Bool(b) => Ok(b),
            v => Err(format!(
                "a condition must be a Bool, not {}",
                values::type_name(&v, defs)
            )),
        }
    }
}

/// Refuse at once what will never work.
fn possible(e: &Expr) -> Result<(), String> {
    let all = |es: &[Expr]| es.iter().try_for_each(possible);
    match &e.kind {
        ExprKind::Int(_)
        | ExprKind::LargeInt(_)
        | ExprKind::Char(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Ident(_) => Ok(()),
        ExprKind::Interp(parts) => parts.iter().try_for_each(|p| match p {
            InterpPart::Expr(e) => possible(e),
            _ => Ok(()),
        }),
        ExprKind::List(es) | ExprKind::Tuple(es) => all(es),
        ExprKind::Index { base, index } => possible(base).and_then(|()| possible(index)),
        ExprKind::Field { base, .. }
        | ExprKind::TupleField { base, .. }
        | ExprKind::Unary { operand: base, .. } => possible(base),
        ExprKind::Binary { lhs, rhs, .. } => possible(lhs).and_then(|()| possible(rhs)),
        ExprKind::Variant { args, .. } => all(args),
        ExprKind::Call { callee, args } => match callee.name.as_str() {
            "len" | "contains" | "Some" | "Ok" | "Err" => all(args),
            name => Err(format!(
                "`{name}` cannot be called here: only `len` and `contains` can"
            )),
        },
        _ => Err(
            "this cannot be calculated here: use variables, operators, `len` and `contains`".into(),
        ),
    }
}

struct Calculation<'a> {
    defs: &'a Defs,
    names: &'a dyn Names,
    bounds: Bounds,
    steps: Cell<u32>,
}

fn is_whole_literal(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Int(_))
}

fn is_float_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Float(_) => true,
        ExprKind::Unary { operand, .. } => is_float_literal(operand),
        _ => false,
    }
}

impl Calculation<'_> {
    fn type_name(&self, v: &Value) -> String {
        values::type_name(v, self.defs)
    }

    fn all(&self, es: &[Expr]) -> Result<Vec<Value>, String> {
        es.iter().map(|e| self.expr(e)).collect()
    }

    fn variant(&self, name: &str, variant: &str, fields: Vec<Value>) -> Result<Value, String> {
        let short = name.rsplit("::").next().unwrap_or(name);
        let mut named = (self.defs.enums.iter().enumerate())
            .filter(|(_, d)| d.name == short)
            .filter_map(|(i, d)| Some((i, d.variants.iter().position(|v| v == variant)?)));
        match (named.next(), named.next()) {
            (Some((def, v)), None) => Ok(Value::Enum(Rc::new(EnumVal {
                def: def as u32,
                variant: v as u8,
                fields,
            }))),
            (Some(_), Some(_)) => Err(format!("there are several enums `{short}`")),
            _ => Err(format!("there is no `{name}::{variant}`")),
        }
    }

    fn expr(&self, e: &Expr) -> Result<Value, String> {
        self.steps.set(self.steps.get() + 1);
        if self.steps.get() > 10_000 {
            return Err("this is too long to calculate".into());
        }
        Ok(match &e.kind {
            ExprKind::Int(n) => Value::Int(*n),
            ExprKind::LargeInt(n) => Value::UInt(*n),
            ExprKind::Char(c) => Value::Char(*c),
            ExprKind::Float(x) => Value::Float(*x),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Str(s) => Value::Str(Rc::from(s.as_str())),
            ExprKind::Ident(name) => match self.names.variable(name) {
                Some(v) => v,
                None if name == "None" => self.variant("Option", "None", Vec::new())?,
                None => return Err(format!("there is no variable `{name}` here")),
            },
            ExprKind::Interp(parts) => {
                let mut text = String::new();
                for p in parts {
                    match p {
                        InterpPart::Expr(e) => {
                            let v = self.expr(e)?;
                            match brique_values::library::show(&v, self.defs, &self.bounds) {
                                Ok(Value::Str(s)) => text.push_str(&s),
                                Ok(_) => {}
                                Err((_, why)) => return Err(why),
                            }
                        }
                        InterpPart::Lit(t) => text.push_str(t),
                    }
                }
                Value::Str(Rc::from(text))
            }
            ExprKind::List(es) => Value::List(Rc::new(self.all(es)?)),
            ExprKind::Tuple(es) => Value::Tuple(Rc::from(self.all(es)?)),
            ExprKind::Index { base, index } => self.index(&self.expr(base)?, &self.expr(index)?)?,
            ExprKind::Field { base, name } => {
                let v = self.expr(base)?;
                let fields = values::parts(&v, self.defs, 0, usize::MAX);
                let wanted = format!(".{}", name.name);
                let found = fields.into_iter().find(|p| p.access == wanted);
                let none = || format!("{} has no field `{}`", self.type_name(&v), name.name);
                found.ok_or_else(none)?.value
            }
            ExprKind::TupleField { base, field } => {
                let v = self.expr(base)?;
                let wanted = format!(".{field}");
                let found = values::parts(&v, self.defs, *field as usize, 1).pop();
                let found = found.filter(|p| p.access == wanted);
                let none = || format!("{} has no `{wanted}`", self.type_name(&v));
                found.ok_or_else(none)?.value
            }
            ExprKind::Variant { path, args, .. } => {
                let fields = self.all(args)?;
                self.variant(&path.enum_name.name, &path.variant.name, fields)?
            }
            ExprKind::Call { callee, args } => self.library(&callee.name, self.all(args)?)?,
            ExprKind::Unary { op, operand } => match (op, self.expr(operand)?) {
                (UnaryOp::Not, Value::Bool(b)) => Value::Bool(!b),
                (UnaryOp::Neg, Value::Int(n)) => {
                    Value::Int(n.checked_neg().ok_or("the number is too large")?)
                }
                (UnaryOp::Neg, Value::Float(x)) => Value::Float(-x),
                (UnaryOp::Neg, Value::Float32(x)) => Value::Float32(-x),
                (op, v) => {
                    return Err(format!(
                        "`{}` does not work on {}",
                        op.symbol(),
                        self.type_name(&v)
                    ))
                }
            },
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs)?,
            _ => return Err("this cannot be calculated here".into()),
        })
    }

    fn index(&self, base: &Value, index: &Value) -> Result<Value, String> {
        match (base, index) {
            (Value::List(l), Value::Int(i)) => {
                let found = usize::try_from(*i).ok().and_then(|i| l.get(i));
                let none = || format!("index {i} is out of range for a list of length {}", l.len());
                found.cloned().ok_or_else(none)
            }
            (Value::Map(m), _) => {
                let key = self.key(m, index)?;
                let none = || format!("there is no key {}", values::text(index, self.defs));
                m.get(&key).cloned().ok_or_else(none)
            }
            _ => Err(format!(
                "{} cannot be used as `[{}]`",
                self.type_name(base),
                values::text(index, self.defs)
            )),
        }
    }

    /// `v` as a key of this map.
    fn key(&self, m: &BTreeMap<Key, Value>, v: &Value) -> Result<Key, String> {
        let unsigned = matches!(m.keys().next(), Some(Key::UInt(_)));
        match v {
            Value::Int(n) if unsigned => u64::try_from(*n)
                .map(Key::UInt)
                .map_err(|_| format!("there is no key {n}")),
            v => Key::from_value(v).ok_or(format!("{} cannot be a key", self.type_name(v))),
        }
    }

    fn library(&self, name: &str, mut args: Vec<Value>) -> Result<Value, String> {
        let n = args.len();
        let (Some(last), true) = (args.pop(), n == 1 + usize::from(name == "contains")) else {
            return Err(format!("`{name}` has not its number of arguments"));
        };
        Ok(match (name, args.pop(), last) {
            ("Some", _, v) => self.variant("Option", "Some", vec![v])?,
            ("Ok" | "Err", _, v) => self.variant("Result", name, vec![v])?,
            ("len", _, Value::Str(t)) => Value::Int(t.chars().count() as i64),
            ("len", _, v @ (Value::List(_) | Value::Map(_) | Value::Set(_))) => {
                Value::Int(values::size(&v, self.defs) as i64)
            }
            ("contains", Some(Value::Str(t)), Value::Str(part)) => Value::Bool(t.contains(&*part)),
            ("contains", Some(Value::List(l)), v) => Value::Bool(l.contains(&v)),
            ("contains", Some(Value::Map(m)), v) => Value::Bool(m.contains_key(&self.key(&m, &v)?)),
            ("contains", Some(Value::Set(s)), v) => {
                Value::Bool(Key::from_value(&v).is_some_and(|k| s.contains(&k)))
            }
            (_, first, last) => {
                let v = first.unwrap_or(last);
                return Err(format!("`{name}` does not work on {}", self.type_name(&v)));
            }
        })
    }

    fn binary(&self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> Result<Value, String> {
        let a = self.expr(lhs)?;
        if let BinaryOp::And | BinaryOp::Or = op {
            let bool_of = |v: Value| match v {
                Value::Bool(b) => Ok(b),
                v => Err(format!(
                    "`{}` does not work on {}",
                    op.symbol(),
                    self.type_name(&v)
                )),
            };
            let a = bool_of(a)?;
            // the other side is not always needed
            return Ok(Value::Bool(match op {
                BinaryOp::And => a && bool_of(self.expr(rhs)?)?,
                _ => a || bool_of(self.expr(rhs)?)?,
            }));
        }
        let b = self.expr(rhs)?;
        // a number that is written takes the type of the other side
        let (a, b) = match (a, b) {
            (Value::Int(x), Value::UInt(y)) if is_whole_literal(lhs) => {
                (Value::UInt(x.unsigned_abs()), Value::UInt(y))
            }
            (Value::UInt(x), Value::Int(y)) if is_whole_literal(rhs) => {
                (Value::UInt(x), Value::UInt(y.unsigned_abs()))
            }
            (Value::Float(x), Value::Float32(y)) if is_float_literal(lhs) => {
                (Value::Float32(x as f32), Value::Float32(y))
            }
            (Value::Float32(x), Value::Float(y)) if is_float_literal(rhs) => {
                (Value::Float32(x), Value::Float32(y as f32))
            }
            both => both,
        };
        let refused = |a: &Value, b: &Value| {
            let (a, b) = (self.type_name(a), self.type_name(b));
            format!("`{}` does not work on {a} and {b}", op.symbol())
        };
        if std::mem::discriminant(&a) != std::mem::discriminant(&b) {
            return Err(refused(&a, &b));
        }
        use std::cmp::Ordering;
        let order = match (&a, &b) {
            (Value::Int(x), Value::Int(y)) => x.partial_cmp(y),
            (Value::UInt(x), Value::UInt(y)) => x.partial_cmp(y),
            (Value::Float(x), Value::Float(y)) => x.partial_cmp(y),
            (Value::Float32(x), Value::Float32(y)) => x.partial_cmp(y),
            (Value::Char(x), Value::Char(y)) => x.partial_cmp(y),
            _ if matches!(op, BinaryOp::Eq | BinaryOp::Ne) => None,
            (Value::Str(x), Value::Str(y)) if op == BinaryOp::Add => {
                let joined = brique_values::library::concat(x, y, &self.bounds);
                return joined.map_err(|(_, why)| why);
            }
            _ => return Err(refused(&a, &b)),
        };
        let holds = |wanted: &[Ordering]| Value::Bool(order.is_some_and(|o| wanted.contains(&o)));
        Ok(match op {
            BinaryOp::Eq => Value::Bool(a == b),
            BinaryOp::Ne => Value::Bool(a != b),
            BinaryOp::Lt => holds(&[Ordering::Less]),
            BinaryOp::Le => holds(&[Ordering::Less, Ordering::Equal]),
            BinaryOp::Gt => holds(&[Ordering::Greater]),
            BinaryOp::Ge => holds(&[Ordering::Greater, Ordering::Equal]),
            _ => arithmetic(op, &a, &b).ok_or_else(|| refused(&a, &b))??,
        })
    }
}

/// `None` if these values have no arithmetic.
fn arithmetic(op: BinaryOp, a: &Value, b: &Value) -> Option<Result<Value, String>> {
    macro_rules! whole {
        ($x:expr, $y:expr, $kind:path) => {{
            if matches!(op, BinaryOp::Div | BinaryOp::Rem) && *$y == 0 {
                return Some(Err("division by zero".into()));
            }
            let r = match op {
                BinaryOp::Add => $x.checked_add(*$y),
                BinaryOp::Sub => $x.checked_sub(*$y),
                BinaryOp::Mul => $x.checked_mul(*$y),
                BinaryOp::Div => $x.checked_div(*$y),
                _ => $x.checked_rem(*$y),
            };
            r.map($kind).ok_or("the number is too large".to_string())
        }};
    }
    macro_rules! float {
        ($x:expr, $y:expr, $kind:path) => {
            Ok($kind(match op {
                BinaryOp::Add => $x + $y,
                BinaryOp::Sub => $x - $y,
                BinaryOp::Mul => $x * $y,
                BinaryOp::Div => $x / $y,
                _ => $x % $y,
            }))
        };
    }
    Some(match (a, b) {
        (Value::Int(x), Value::Int(y)) => whole!(x, y, Value::Int),
        (Value::UInt(x), Value::UInt(y)) => whole!(x, y, Value::UInt),
        (Value::Float(x), Value::Float(y)) => float!(x, y, Value::Float),
        (Value::Float32(x), Value::Float32(y)) => float!(x, y, Value::Float32),
        _ => return None,
    })
}
