//! The package manager, through the command line: local and git packages,
//! the lockfile, and what happens when something does not match.
//! Needs the `git` command; repositories are local, nothing uses the network.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A directory of its own for one test, removed at the end.
struct Area(PathBuf);

impl Area {
    fn new(name: &str) -> Area {
        let dir = std::env::temp_dir().join(format!("brique-stone-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Area(dir)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }

    /// A library package `name` with this `lib.bq`.
    fn library(&self, name: &str, version: &str, dependencies: &str, code: &str) {
        self.write(
            &format!("{name}/brique.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n\n[dependencies]\n{dependencies}"),
        );
        self.write(&format!("{name}/src/lib.bq"), code);
    }

    fn app(&self, dependencies: &str, code: &str) {
        self.write(
            "app/brique.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n[dependencies]\n{dependencies}"
            ),
        );
        self.write("app/src/main.bq", code);
    }

    /// Run `stone` or `brique`, whichever has the command, in `app`: whether it
    /// succeeded, and all it printed.
    fn brique(&self, args: &[&str]) -> (bool, String) {
        let stone = ["new", "init", "add", "remove", "install", "update"];
        let program = if stone.contains(&args[0]) {
            env!("CARGO_BIN_EXE_stone")
        } else {
            env!("CARGO_BIN_EXE_brique")
        };
        let o = Command::new(program)
            .args(args)
            .current_dir(self.0.join("app"))
            .output()
            .unwrap();
        let text = [o.stdout, o.stderr].concat();
        (o.status.success(), String::from_utf8(text).unwrap())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.brique(args);
        assert!(ok, "{args:?}: {text}");
        text
    }

    fn fails(&self, args: &[&str], want: &str) {
        let (ok, text) = self.brique(args);
        assert!(!ok, "{args:?} succeeded: {text}");
        assert!(text.contains(want), "{args:?}: {text}");
    }

    fn git(&self, dir: &str, args: &[&str]) -> String {
        let o = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(self.0.join(dir))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }

    /// Commit everything in `dir` (a repository from then on).
    fn commit(&self, dir: &str) -> String {
        if !self.0.join(dir).join(".git").exists() {
            self.git(dir, &["init", "-q", "-b", "main"]);
        }
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", "work"]);
        self.git(dir, &["rev-parse", "HEAD"])
    }

    fn url(&self, dir: &str) -> String {
        let path = self.0.join(dir).display().to_string().replace('\\', "/");
        format!("file:///{}", path.trim_start_matches('/'))
    }

    fn installed(&self, name: &str) -> PathBuf {
        let all = fs::read_dir(self.0.join("app/.brique/packages")).unwrap();
        let mut found: Vec<PathBuf> = all
            .map(|e| e.unwrap().path())
            .filter(|p| file_name(p).starts_with(name))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found.remove(0)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

impl Drop for Area {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn number(n: i64) -> String {
    format!("pub fn number() -> Int {{\n    return {n};\n}}\n")
}

#[test]
fn local_packages_are_imported_by_name() {
    let a = Area::new("local");
    a.library("util", "0.3.1", "", &number(7));
    a.library(
        "geo-shapes",
        "1.2.0",
        "util = { path = \"../util\", version = \"0.3\" }\n",
        "import util;\nimport inner;\nimport math;\npub struct Point { x: Int }\npub fn area() -> Int { return util::number() * inner::two(); }\n",
    );
    // a module of the package, and one that uses the package's own root
    a.write(
        "geo-shapes/src/inner.bq",
        "import lib;\npub fn two() -> Int { return 2; }\npub fn origin() -> lib::Point { return lib::Point { x: 0 }; }\n",
    );
    // the program's `util` and `math` are not the package's
    a.app(
        "",
        "import geo_shapes;\nimport geo_shapes::inner;\nimport util;\nimport math;\nprint(geo_shapes::area());\nlet p: geo_shapes::Point = inner::origin();\nprint(p);\nprint(util::number() + math::one());\n",
    );
    a.write("app/src/util.bq", &number(100));
    a.write("app/src/math.bq", "pub fn one() -> Int { return 1; }\n");
    a.fails(&["run"], "or a package in [dependencies]");

    let out = a.ok(&[
        "add",
        "geo-shapes",
        "--path",
        "../geo-shapes",
        "--version",
        "^1.1",
    ]);
    assert!(out.contains("util 0.3.1 (path+../util)"), "{out}");
    assert!(out.contains("2 packages installed"), "{out}");
    assert_eq!(a.ok(&["run"]), "14\nPoint { x: 0 }\n101\n");
    assert!(!a.read("app/brique.lock").contains("checksum"));

    // bytecode holds the packages
    a.ok(&["compile", "-o", "../app.bbc"]);
    assert_eq!(a.ok(&["run", "../app.bbc"]), "14\nPoint { x: 0 }\n101\n");
    // the documentation is the project's own
    let doc = a.ok(&["doc"]);
    assert!(
        doc.contains("Module `util`") && !doc.contains("geo_shapes"),
        "{doc}"
    );
    // a test can import the project itself
    a.write(
        "app/tests/t.bq",
        "import app::util;\nimport geo_shapes;\nfn test_all() { print(util::number() / (geo_shapes::area() - 14 + 1)); }\n",
    );
    assert!(a.ok(&["test"]).contains("1 passed, 0 failed"));

    // a local package is edited in place; a new version has to be locked again
    a.library("util", "0.3.1", "", &number(8));
    assert!(a.ok(&["run"]).starts_with("16\n"));
    a.library("util", "0.3.2", "", &number(8));
    a.fails(&["run"], "`brique.lock` does not match the manifests");
    a.ok(&["install"]);
    a.ok(&["run"]);

    a.ok(&["remove", "geo-shapes"]);
    assert!(!a.read("app/brique.toml").contains("geo"));
    assert!(!a.read("app/brique.lock").contains("[[package]]"));
    a.fails(&["run"], "cannot find module `geo_shapes`");
    a.fails(&["remove", "geo-shapes"], "is not in [dependencies]");
}

#[test]
fn git_packages_are_locked_to_a_commit() {
    let a = Area::new("git");
    a.library("num", "1.0.0", "", &number(1));
    let first = a.commit("num");
    a.git("num", &["tag", "-a", "v1", "-m", "one"]);
    a.app("", "import num;\nprint(num::number());\n");
    let url = a.url("num");
    a.ok(&["add", "num", "--git", &url, "--version", "1"]);
    assert_eq!(a.ok(&["run"]), "1\n");
    let lock = a.read("app/brique.lock");
    assert!(
        lock.contains(&format!("#{first}\"")) && lock.contains("sha256:"),
        "{lock}"
    );
    assert!(!a.installed("num").join(".git").exists());

    // new work in the repository changes nothing until `update`
    a.library("num", "1.1.0", "", &number(2));
    let second = a.commit("num");
    a.ok(&["install"]);
    assert_eq!(a.read("app/brique.lock"), lock);
    fs::remove_dir_all(a.0.join("app/.brique")).unwrap();
    a.fails(&["run"], "`num` is not installed; run `stone install`");
    a.ok(&["install"]);
    assert_eq!(a.read("app/brique.lock"), lock);
    assert_eq!(a.ok(&["run"]), "1\n");
    a.fails(&["update", "other"], "is not a dependency");
    a.ok(&["update", "num"]);
    assert_eq!(a.ok(&["run"]), "2\n");
    assert!(a.read("app/brique.lock").contains(&second));
    assert!(file_name(&a.installed("num")).ends_with(&second)); // the old one is gone

    // a tag, a commit, a branch
    a.ok(&["add", "num", "--git", &url, "--tag", "v1"]);
    assert_eq!(a.ok(&["run"]), "1\n");
    a.ok(&["add", "num", "--git", &url, "--rev", &second[..10]]);
    assert_eq!(a.ok(&["run"]), "2\n");
    a.ok(&["add", "num", "--git", &url, "--branch", "main"]);
    assert_eq!(a.ok(&["run"]), "2\n");

    // a version that breaks the constraint is refused, and nothing changes
    a.ok(&["add", "num", "--git", &url, "--version", "1"]);
    let before = (a.read("app/brique.toml"), a.read("app/brique.lock"));
    a.library("num", "2.0.0", "", &number(3));
    a.commit("num");
    a.fails(&["update"], "`app` needs `num` 1, but its version is 2.0.0");
    a.fails(
        &["add", "num", "--git", &url, "--tag", "v9"],
        "does not have a tag `v9`",
    );
    a.fails(
        &["add", "num", "--git", &a.url("nowhere")],
        "cannot fetch `num`",
    );
    assert_eq!(
        before,
        (a.read("app/brique.toml"), a.read("app/brique.lock"))
    );
    a.ok(&["install"]);
    assert_eq!(a.ok(&["run"]), "2\n");
}

#[test]
fn changed_packages_are_refused() {
    let a = Area::new("integrity");
    a.library("num", "1.0.0", "", &number(1));
    a.commit("num");
    a.app("", "import num;\nprint(num::number());\n");
    a.ok(&["add", "num", "--git", &a.url("num")]);

    // the installed files
    fs::write(a.installed("num").join("src/lib.bq"), number(666)).unwrap();
    for command in ["run", "check", "compile"] {
        a.fails(&[command], "the files of `num` were changed");
    }
    a.ok(&["install"]);
    assert_eq!(a.ok(&["run"]), "1\n");
    fs::write(a.installed("num").join("src/extra.bq"), "").unwrap();
    a.fails(&["run"], "the files of `num` were changed");
    a.ok(&["install"]);

    // the lockfile
    let lock = a.read("app/brique.lock");
    let at = lock.find("sha256:").unwrap() + 7;
    let mut other = lock.clone();
    other.replace_range(at..at + 8, "00000000");
    a.write("app/brique.lock", &other);
    a.fails(&["install"], "it is not the package that was locked");
    a.fails(&["run"], "`num` is not installed");
    a.write("app/brique.lock", &lock);
    a.ok(&["install"]);
    a.write("app/brique.lock", "nonsense\n");
    a.fails(&["run"], "brique.lock:1: not a line");
    fs::remove_file(a.0.join("app/brique.lock")).unwrap();
    a.fails(&["run"], "run `stone install`");
    a.ok(&["install"]);
    assert_eq!(a.read("app/brique.lock"), lock);
}

#[test]
fn packages_that_cannot_go_together() {
    let a = Area::new("conflicts");
    a.library("util", "0.2.0", "", &number(1));
    a.library("other/util", "0.2.0", "", "");
    a.write(
        "other/util/brique.toml",
        "[package]\nname = \"util\"\nversion = \"0.2.0\"\n",
    );
    a.library("left", "1.0.0", "util = { path = \"../util\" }\n", "");
    a.library(
        "right",
        "1.0.0",
        "util = { path = \"../other/util\" }\n",
        "",
    );
    let both = "left = { path = \"../left\" }\nright = { path = \"../right\" }\n";
    a.app(both, "");
    a.fails(&["install"], "`util` is wanted from two places");
    // the same place, by another way, is fine
    a.library(
        "right",
        "1.0.0",
        "util = { path = \"../left/../util\" }\n",
        "",
    );
    a.ok(&["install"]);
    a.library(
        "right",
        "1.0.0",
        "util = { path = \"../util\", version = \"~0.3\" }\n",
        "",
    );
    a.fails(
        &["install"],
        "`right` needs `util` ~0.3, but its version is 0.2.0",
    );

    a.library("right", "1.0.0", "left = { path = \"../left\" }\n", "");
    a.library("left", "1.0.0", "right = { path = \"../right\" }\n", "");
    a.fails(
        &["install"],
        "packages depend on each other: left -> right -> left",
    );
    a.library("left", "1.0.0", "app = { path = \"../app\" }\n", "");
    a.fails(
        &["install"],
        "packages depend on each other: app -> left -> app",
    );

    a.app("wrong = { path = \"../util\" }\n", "");
    a.fails(&["install"], "is called `util`, not `wrong`");
    a.app("util = { path = \"../missing\" }\n", "");
    a.fails(
        &["install"],
        "`util` (needed by `app`) is not a BRIQUE package",
    );

    // a package from the network cannot name a directory of this computer
    a.library("num", "1.0.0", "util = { path = \"../util\" }\n", "");
    a.commit("num");
    a.app("", "");
    a.fails(
        &["add", "num", "--git", &a.url("num")],
        "cannot be a local path",
    );
    assert!(!a.read("app/brique.toml").contains("num"));

    // a module and a package of the same name
    a.app("util = { path = \"../util\" }\n", "import util;\n");
    a.write("app/src/util.bq", "");
    a.ok(&["install"]);
    a.fails(&["run"], "`import util` is ambiguous");
}

#[test]
fn package_items_keep_their_visibility() {
    let a = Area::new("private");
    a.library("util", "1.0.0", "", "fn hidden() -> Int { return 1; }\n");
    a.app(
        "util = { path = \"../util\" }\n",
        "import util;\nprint(util::hidden());\n",
    );
    a.ok(&["install"]);
    a.fails(&["run"], "`util::hidden` is private to module `util`");
    a.write("app/src/main.bq", "import util::nothing;\n");
    a.fails(&["run"], "cannot find module `util::nothing`");
    // an error in a package names its file
    a.write("util/src/lib.bq", "pub fn f() -> Int { return \"s\"; }\n");
    a.write("app/src/main.bq", "import util;\n");
    a.fails(&["run"], "lib.bq:1:28");
}

#[test]
fn new_projects_and_bad_commands() {
    let a = Area::new("new");
    a.write("app/x", "");
    assert!(a.ok(&["new", "prog"]).contains("created"));
    a.fails(&["new", "prog"], "already exists");
    a.ok(&["new", "--lib", "tools"]);
    assert!(a.read("app/tools/.gitignore").contains("/.brique"));
    a.fails(&["install"], "no `brique.toml`");
    a.write("app/brique.toml", &a.read("app/prog/brique.toml"));
    a.ok(&["install"]);
    assert!(!a.0.join("app/brique.lock").exists());
    a.fails(&["add"], "needs a package name");
    a.fails(&["add", "tools"], "there is no package registry yet");
    a.fails(&["add", "tools", "--path"], "needs a value");
    a.fails(&["add", "Tools", "--path", "tools"], "invalid package name");
    a.fails(&["add", "t", "--git", "ext::sh -c id"], "must start with");
    a.ok(&["add", "tools", "--path", "tools"]);
    a.write(
        "app/src/main.bq",
        "import tools;\nprint(tools::double(4));\n",
    );
    assert_eq!(a.ok(&["run"]), "8\n");
}

#[test]
fn stone_and_brique_share_the_package_commands() {
    let a = Area::new("both");
    a.library("util", "1.0.0", "", &number(5));
    a.app(
        "util = { path = \"../util\" }\n",
        "import util;\nprint(util::number());\n",
    );
    let run = |program: &str, args: &[&str]| {
        let o = Command::new(program)
            .args(args)
            .current_dir(a.0.join("app"))
            .output()
            .unwrap();
        let text = String::from_utf8([o.stdout, o.stderr].concat()).unwrap();
        (o.status.code().unwrap(), text)
    };
    let (stone, brique) = (env!("CARGO_BIN_EXE_stone"), env!("CARGO_BIN_EXE_brique"));
    let first = run(stone, &["install"]);
    assert_eq!(first.0, 0, "{}", first.1);
    assert_eq!(run(brique, &["install"]), first);
    assert_eq!(run(brique, &["run"]), (0, "5\n".to_string()));
    assert!(run(stone, &["help"])
        .1
        .starts_with("Stone, the BRIQUE package manager"));
    assert!(run(stone, &["version"]).1.starts_with("stone "));
    for (program, name) in [(stone, "stone"), (brique, "brique")] {
        let (code, text) = run(program, &["remove"]);
        assert_eq!(code, 2);
        assert!(text.contains(&format!("`{name} remove` takes")), "{text}");
        assert!(text.contains(&format!("Run `{name} help`")), "{text}");
    }
    let (code, text) = run(stone, &["run"]);
    assert_eq!(code, 2);
    assert!(text.contains("unknown command `run`"), "{text}");
}
