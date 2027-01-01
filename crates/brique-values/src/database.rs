//! Databases. What speaks to SQLite is in another crate, so that only the
//! programs that open one carry it.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use brique_types::{JsonFn, SocketKind};

use crate::json::{make, parts, variant};
use crate::library::{mismatch, Fault, Stack};
use crate::net::{self, Open};
use crate::{Key, Value};

/// What a database holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
}

/// The names of the columns, and the rows.
pub type Table = (Vec<String>, Vec<Vec<Cell>>);

/// An open database. `values` take the places of the `?` in the SQL text.
pub trait Database: Send {
    /// Runs one statement, and gives how many rows it changed.
    fn run(&self, sql: &str, values: &[Cell]) -> Result<i64, String>;

    /// Runs one statement, and gives its rows: at most `max_rows`, each text
    /// with at most `max_text` bytes.
    fn query(
        &self,
        sql: &str,
        values: &[Cell],
        max_rows: usize,
        max_text: usize,
    ) -> Result<Table, String>;
}

/// Opens the database in a file.
pub type OpenDatabase = fn(&str) -> Result<Box<dyn Database>, String>;

static OPEN: OnceLock<OpenDatabase> = OnceLock::new();

/// Makes `sqlite_open` work, for the whole process.
pub fn set_sqlite(f: OpenDatabase) {
    let _ = OPEN.set(f);
}

/// The value `v`, a `Json`, as a database keeps it.
fn cell(v: &Value, place: usize) -> Result<Result<Cell, String>, Fault> {
    let wrong = |what: &str| Ok(Err(format!("value {place} is {what}")));
    Ok(Ok(match parts(v)? {
        (variant::NULL, None) => Cell::Null,
        // SQLite has no true and false
        (variant::BOOL, Some(Value::Bool(b))) => Cell::Int(i64::from(*b)),
        (variant::INT, Some(Value::Int(n))) => Cell::Int(*n),
        // SQLite would keep NaN as nothing
        (variant::FLOAT, Some(Value::Float(x))) if !x.is_finite() => {
            return wrong("not a finite number");
        }
        (variant::FLOAT, Some(Value::Float(x))) => Cell::Float(*x),
        (variant::TEXT, Some(Value::Str(t))) => Cell::Text(t.to_string()),
        (variant::LIST, _) => return wrong("a list: `json_text` makes a text of it"),
        (variant::OBJECT, _) => return wrong("an object: `json_text` makes a text of it"),
        _ => return Err(mismatch("expected a Json")),
    }))
}

impl Stack<'_> {
    pub(crate) fn sqlite_open(&mut self) -> Result<(), Fault> {
        let path = self.pop_str()?;
        let opened = match OPEN.get() {
            Some(open) => open(&path).map_err(|e| format!("cannot open `{path}`: {e}")),
            None => Err("databases are not available here".to_string()),
        };
        let value = |d| net::value(SocketKind::Sqlite, Open::Database(Arc::new(Mutex::new(d))));
        self.push_result(opened.map(value));
        Ok(())
    }

    /// `sqlite_run` and `sqlite_query`; `def` is the definition of `Json`.
    pub(crate) fn sqlite_call(&mut self, f: JsonFn, def: u32) -> Result<(), Fault> {
        let given = self.pop_list_owned()?;
        let sql = self.pop_str()?;
        let s = self.pop_socket()?;
        let mut values = Vec::with_capacity(given.len());
        for (i, v) in given.iter().enumerate() {
            match cell(v, i + 1)? {
                Ok(c) => values.push(c),
                Err(why) => {
                    self.push_result(Err(why));
                    return Ok(());
                }
            }
        }
        let Some(Open::Database(d)) = s.open() else {
            self.push_result(Err("the database is closed".to_string()));
            return Ok(());
        };
        let d = d.lock().unwrap_or_else(PoisonError::into_inner);
        if f == JsonFn::SqliteRun {
            self.push_result(d.run(&sql, &values).map(Value::Int));
            return Ok(());
        }
        let bounds = self.bounds;
        let table = d.query(
            &sql,
            &values,
            bounds.max_collection_len,
            bounds.max_string_len,
        );
        self.push_result(table.map(|(names, rows)| {
            let names: Vec<Key> = names.into_iter().map(|n| Key::Str(Rc::from(n))).collect();
            let value = |c| match c {
                Cell::Null => make(def, variant::NULL, None),
                Cell::Int(n) => make(def, variant::INT, Some(Value::Int(n))),
                Cell::Float(x) => make(def, variant::FLOAT, Some(Value::Float(x))),
                Cell::Text(t) => make(def, variant::TEXT, Some(Value::Str(Rc::from(t)))),
            };
            let row = |cells: Vec<Cell>| {
                let fields: BTreeMap<Key, Value> = names
                    .iter()
                    .cloned()
                    .zip(cells.into_iter().map(value))
                    .collect();
                Value::Map(Rc::new(fields))
            };
            Value::List(Rc::new(rows.into_iter().map(row).collect()))
        }));
        Ok(())
    }
}
