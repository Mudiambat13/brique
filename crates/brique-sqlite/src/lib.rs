//! SQLite databases for the library of BRIQUE, with
//! [rusqlite](https://docs.rs/rusqlite). Values are always given beside the SQL
//! text, never inside it.

use std::time::Duration;

use brique_values::database::{Cell, Database, Table};
use rusqlite::functions::FunctionFlags;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Statement};

/// How long to wait while another program writes in the same file.
const PATIENCE: Duration = Duration::from_secs(5);

struct Sqlite(Connection);

/// `message`, without the SQL text that the program already knows.
fn problem(e: rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqlInputError { msg, .. } => msg,
        rusqlite::Error::MultipleStatement => "one statement at a time".to_string(),
        e => e.to_string(),
    }
}

/// Opens the file `path`, or makes it; `:memory:` keeps everything in memory.
pub fn open(path: &str) -> Result<Box<dyn Database>, String> {
    Ok(Box::new(Sqlite::open(path)?))
}

/// A value as SQLite makes a text of it.
fn written(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(n) => Some(n.to_string()),
        ValueRef::Real(x) => Some(format!("{x:?}")),
        ValueRef::Text(t) | ValueRef::Blob(t) => Some(String::from_utf8_lossy(t).into_owned()),
    }
}

impl Sqlite {
    fn open(path: &str) -> Result<Sqlite, String> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let open = || {
            let c = Connection::open_with_flags(path, flags)?;
            c.busy_timeout(PATIENCE)?;
            // without this SQLite does not check `REFERENCES`
            c.pragma_update(None, "foreign_keys", true)?;
            // those of SQLite only know the letters of English
            let flags = FunctionFlags::SQLITE_UTF8
                | FunctionFlags::SQLITE_DETERMINISTIC
                | FunctionFlags::SQLITE_INNOCUOUS;
            c.create_scalar_function("lower", 1, flags, |a| {
                Ok(written(a.get_raw(0)).map(|t| t.to_lowercase()))
            })?;
            c.create_scalar_function("upper", 1, flags, |a| {
                Ok(written(a.get_raw(0)).map(|t| t.to_uppercase()))
            })?;
            // a file that is something else is known now, not at the first query
            c.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
            Ok(Sqlite(c))
        };
        open().map_err(problem)
    }

    fn statement(&self, sql: &str, values: &[Cell]) -> Result<Statement<'_>, String> {
        let mut statement = self.0.prepare(sql).map_err(problem)?;
        let wanted = statement.parameter_count();
        if wanted != values.len() {
            return Err(format!(
                "the SQL text has {wanted} `?`, but {} values are given",
                values.len()
            ));
        }
        for (i, value) in values.iter().enumerate() {
            let value = match value {
                Cell::Null => ValueRef::Null,
                Cell::Int(n) => ValueRef::Integer(*n),
                Cell::Float(x) => ValueRef::Real(*x),
                Cell::Text(t) => ValueRef::Text(t.as_bytes()),
            };
            statement
                .raw_bind_parameter(i + 1, value)
                .map_err(problem)?;
        }
        Ok(statement)
    }
}

impl Database for Sqlite {
    fn run(&self, sql: &str, values: &[Cell]) -> Result<i64, String> {
        let mut statement = self.statement(sql, values)?;
        let before = self.0.total_changes();
        // a few, such as some `PRAGMA`, answer with rows
        let mut rows = statement.raw_query();
        while rows.next().map_err(problem)?.is_some() {}
        drop(rows);
        // without this, `CREATE` would give the number of the statement before
        if self.0.total_changes() == before {
            return Ok(0);
        }
        Ok(i64::try_from(self.0.changes()).unwrap_or(i64::MAX))
    }

    fn query(
        &self,
        sql: &str,
        values: &[Cell],
        max_rows: usize,
        max_text: usize,
    ) -> Result<Table, String> {
        let mut statement = self.statement(sql, values)?;
        let names: Vec<String> = statement.column_names().map(str::to_string).collect();
        for (i, name) in names.iter().enumerate() {
            if names[..i].contains(name) {
                return Err(format!(
                    "two columns are named `{name}`: give one another name with `AS`"
                ));
            }
        }
        let mut found = Vec::new();
        let mut rows = statement.raw_query();
        while let Some(row) = rows.next().map_err(problem)? {
            if found.len() >= max_rows {
                return Err(format!("more than {max_rows} rows"));
            }
            let mut cells = Vec::with_capacity(names.len());
            for (i, name) in names.iter().enumerate() {
                cells.push(match row.get_ref(i).map_err(problem)? {
                    ValueRef::Null => Cell::Null,
                    ValueRef::Integer(n) => Cell::Int(n),
                    ValueRef::Real(x) => Cell::Float(x),
                    ValueRef::Text(t) if t.len() > max_text => {
                        return Err(format!("the text in `{name}` is too long"));
                    }
                    ValueRef::Text(t) => match std::str::from_utf8(t) {
                        Ok(t) => Cell::Text(t.to_string()),
                        Err(_) => return Err(format!("the text in `{name}` is not UTF-8")),
                    },
                    ValueRef::Blob(_) => {
                        return Err(format!("`{name}` holds bytes, not text"));
                    }
                });
            }
            found.push(cells);
        }
        Ok((names, found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Cell {
        Cell::Text(t.to_string())
    }

    fn all(d: &Sqlite, sql: &str, values: &[Cell]) -> Result<Table, String> {
        d.query(sql, values, 3, 10)
    }

    #[test]
    fn rows_and_changes() {
        let d = Sqlite::open(":memory:").unwrap();
        let sql = "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT UNIQUE, x REAL)";
        assert_eq!(d.run(sql, &[]), Ok(0));
        let add = "INSERT INTO t (name, x) VALUES (?, ?)";
        assert_eq!(d.run(add, &[text("a'; DROP"), Cell::Float(1.5)]), Ok(1));
        assert_eq!(d.run(add, &[text("b"), Cell::Null]), Ok(1));
        assert_eq!(
            d.run(add, &[text("b"), Cell::Null]),
            Err("UNIQUE constraint failed: t.name".to_string())
        );
        assert_eq!(d.run("UPDATE t SET x = 2", &[]), Ok(2));
        assert_eq!(d.run("CREATE TABLE u (a)", &[]), Ok(0));
        let (names, rows) = all(&d, "SELECT * FROM t WHERE name <> ?", &[text("b")]).unwrap();
        assert_eq!(names, ["id", "name", "x"]);
        assert_eq!(rows, [[Cell::Int(1), text("a'; DROP"), Cell::Float(2.0)]]);
    }

    #[test]
    fn what_is_refused() {
        let d = Sqlite::open(":memory:").unwrap();
        let wrong = |sql: &str, values: &[Cell]| all(&d, sql, values).unwrap_err();
        assert_eq!(wrong("SELECT 1; SELECT 2", &[]), "one statement at a time");
        assert!(wrong("SELEC 1", &[]).contains("syntax error"));
        assert!(wrong("SELECT ?", &[]).contains("1 `?`, but 0 values"));
        assert!(wrong("SELECT 1", &[Cell::Null]).contains("0 `?`, but 1 values"));
        assert!(wrong("SELECT 1 AS a, 2 AS a", &[]).contains("two columns"));
        assert!(wrong("SELECT x'00ff' AS b", &[]).contains("bytes"));
        assert!(wrong("SELECT '12345678901' AS b", &[]).contains("too long"));
        assert!(wrong("SELECT CAST(x'ff' AS TEXT) AS b", &[]).contains("UTF-8"));
        let many = "WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n";
        assert_eq!(wrong(many, &[]), "more than 3 rows");
        let (_, rows) = all(&d, "SELECT lower('ÉTÉ') AS a, upper(NULL) AS b", &[]).unwrap();
        assert_eq!(rows, [[text("été"), Cell::Null]]);
        // extensions are code that nobody checked
        assert!(wrong("SELECT load_extension('x')", &[]).contains("not authorized"));
        assert!(Sqlite::open("/no/such/folder/x.db").is_err());
    }
}
