//! What bytecode means in the source: where statements start and which
//! variables exist. It stays beside the module and is not in `.bbc` files.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugInfo {
    /// By function index, as in the module.
    pub functions: Vec<FunctionInfo>,
    /// Names of the top-level variables that functions use, by global index.
    pub globals: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FunctionInfo {
    /// Its file: an index in the parts of the source.
    pub part: usize,
    /// By increasing offset.
    pub statements: Vec<Statement>,
    /// In the order of their declaration.
    pub variables: Vec<Variable>,
}

/// Where a statement starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statement {
    /// In the code of the function.
    pub offset: u32,
    /// In its file, from 1.
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub place: Place,
    /// The part of the code where it exists.
    pub start: u32,
    pub end: u32,
    pub(crate) outlives_block: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Local(u32),
    Global(u32),
}

impl FunctionInfo {
    /// The variables that exist at `offset`, a hidden one left out.
    pub fn visible(&self, offset: u32) -> Vec<&Variable> {
        let mut found: Vec<&Variable> = Vec::new();
        for v in &self.variables {
            if (v.start..v.end).contains(&offset) {
                found.retain(|f| f.name != v.name);
                found.push(v);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brique_diagnostics::SourceFile;

    fn info(src: &str) -> DebugInfo {
        let file = SourceFile::new("t.bq", src);
        crate::compile_for_debug(&file).expect("compiles").1
    }

    /// The names visible at the first statement of each line.
    fn at(f: &FunctionInfo, line: u32) -> String {
        let s = f.statements.iter().find(|s| s.line == line);
        let s = s.unwrap_or_else(|| panic!("no statement on line {line}"));
        let names: Vec<&str> = f.visible(s.offset).iter().map(|v| &*v.name).collect();
        names.join(" ")
    }

    #[test]
    fn variables_exist_where_the_source_says() {
        let d = info(
            "let a = 1;
if a == 1 {
    let b = 2;
    let a = 3;
    print(a + b);
}
let (c, d) = (4, 5);
for i in 0..3 {
    print(i);
}
match Some(7) {
    Some(n) => {
        print(n);
    }
    None => { print(0); }
}
print(c + d);
",
        );
        let main = &d.functions[0];
        assert_eq!(at(main, 1), "");
        assert_eq!(at(main, 4), "a b");
        assert_eq!(at(main, 5), "b a");
        assert_eq!(at(main, 7), "a");
        assert_eq!(at(main, 9), "a c d i");
        assert_eq!(at(main, 13), "a c d n");
        assert_eq!(at(main, 17), "a c d");
    }

    #[test]
    fn functions_closures_and_globals() {
        let d = info(
            "var total = 0;
fn add(n: Int) {
    let twice = n * 2;
    total += twice;
}
fn all(xs: List<Int>, k: Int) -> List<Int> {
    return map(xs, |x| {
        return x + k;
    });
}
add(1);
",
        );
        assert_eq!(d.globals, ["total"]);
        assert_eq!(at(&d.functions[1], 4), "n twice");
        assert_eq!(at(&d.functions[3], 8), "x k");
        // `map` is written as a loop, which the program does not have
        let lines = |f: &FunctionInfo| f.statements.iter().map(|s| s.line).collect::<Vec<_>>();
        assert_eq!(lines(&d.functions[2]), [7]);
        assert_eq!(d.functions[0].variables[0].place, Place::Global(0));
    }
}
