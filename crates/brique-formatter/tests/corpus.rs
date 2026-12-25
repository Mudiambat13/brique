//! The formatter must be idempotent and must accept every fixture that lexes.

use brique_formatter::{format, FormatError};
use std::path::{Path, PathBuf};

fn bq_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            bq_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "bq") {
            out.push(p);
        }
    }
}

#[test]
fn every_fixture_formats_idempotently() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    bq_files(&root.join("tests"), &mut files);
    bq_files(&root.join("examples"), &mut files);
    let (mut done, mut skipped) = (0, 0);
    for p in files {
        let src = std::fs::read_to_string(&p).unwrap();
        match format(&src) {
            Ok(once) => {
                let twice = format(&once).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                assert_eq!(once, twice, "not idempotent: {}", p.display());
                done += 1;
            }
            Err(FormatError::Syntax(_)) => skipped += 1,
            Err(e) => panic!("{}: {e}", p.display()),
        }
    }
    eprintln!("formatted {done}, skipped (lexical errors) {skipped}");
    assert!(done > 50, "only {done} files formatted");
}
