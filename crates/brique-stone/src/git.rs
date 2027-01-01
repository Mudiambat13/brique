//! Fetching packages with the `git` command, and hashing what was fetched.

use crate::manifest::Wanted;
use crate::sha256::Sha256;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Limits on one package's files.
const MAX_FILES: usize = 10_000;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Run `git` in `dir`. The user's credentials are used, but it never asks for
/// any, runs no hook, and speaks only the protocols a manifest may name.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    for variable in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
    ] {
        command.env_remove(variable);
    }
    let output = command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        // the same bytes on every system, whatever the user's settings
        .args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"])
        .args([
            "-c",
            "core.symlinks=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(["-c", "advice.detachedHead=false"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `git`: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let shown = lines
        .iter()
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .or(lines.last())
        .copied()
        .unwrap_or("no message");
    Err(format!("git: {shown}"))
}

/// Fetch one commit into `packages/NAME-COMMIT`, without its history. Returns
/// the commit and the directory.
pub fn fetch(
    packages: &Path,
    name: &str,
    url: &str,
    wanted: &Wanted,
) -> Result<(String, PathBuf), String> {
    std::fs::create_dir_all(packages)
        .map_err(|e| format!("cannot create `{}`: {e}", packages.display()))?;
    let work = packages.join(format!(".tmp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    let result = fetch_in(packages, &work, name, url, wanted);
    let _ = std::fs::remove_dir_all(&work);
    result.map_err(|e| format!("cannot fetch `{name}` from {url}: {e}"))
}

fn fetch_in(
    packages: &Path,
    work: &Path,
    name: &str,
    url: &str,
    wanted: &Wanted,
) -> Result<(String, PathBuf), String> {
    let folder = work
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    git(
        packages,
        &[
            "clone",
            "--quiet",
            "--no-checkout",
            "--template=",
            "--",
            url,
            &folder,
        ],
    )?;
    let (reference, what) = match wanted {
        Wanted::Head => ("HEAD".to_string(), "a first commit".to_string()),
        Wanted::Tag(t) => (format!("refs/tags/{t}"), format!("a tag `{t}`")),
        Wanted::Branch(b) => (
            format!("refs/remotes/origin/{b}"),
            format!("a branch `{b}`"),
        ),
        Wanted::Rev(r) => (r.clone(), format!("a commit `{r}`")),
    };
    let commit = git(
        work,
        &[
            "rev-parse",
            "--quiet",
            "--verify",
            &format!("{reference}^{{commit}}"),
        ],
    )
    .ok()
    .filter(|c| is_commit(c))
    .ok_or(format!("the repository does not have {what}"))?;
    git(work, &["checkout", "--quiet", "--detach", &commit])?;
    std::fs::remove_dir_all(work.join(".git")).map_err(|e| e.to_string())?;
    let target = packages.join(format!("{name}-{commit}"));
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
    }
    std::fs::rename(work, &target).map_err(|e| e.to_string())?;
    Ok((commit, target))
}

/// The latest state of a repository, without its history, in `dir/name`.
pub(crate) fn copy(dir: &Path, url: &str, name: &str) -> Result<(), String> {
    let options = ["--quiet", "--depth", "1", "--no-tags", "--template="];
    let mut args = vec!["clone"];
    args.extend(options);
    args.extend(["--", url, name]);
    git(dir, &args).map(|_| ())
}

/// The current commit of the package in `dir`, if all of it is committed.
pub(crate) fn ready(dir: &Path) -> Result<String, String> {
    if !git(dir, &["rev-parse", "--show-prefix"])?.is_empty() {
        return Err("the package must be at the top of its git repository".into());
    }
    if !git(dir, &["status", "--porcelain"])?.is_empty() {
        return Err("some changes are not committed: `git status` shows them".into());
    }
    git(dir, &["rev-parse", "--verify", "HEAD^{commit}"])
}

pub(crate) fn commit_of_tag(dir: &Path, tag: &str) -> Option<String> {
    let name = format!("refs/tags/{tag}^{{commit}}");
    git(dir, &["rev-parse", "--quiet", "--verify", &name]).ok()
}

/// The address of the repository that `git push` uses.
pub(crate) fn origin(dir: &Path) -> Result<String, String> {
    git(dir, &["remote", "get-url", "origin"])
        .map_err(|_| "the repository has no address yet: `git remote add origin URL`".into())
}

/// The commit of a tag in the repository at `url`.
pub(crate) fn remote_tag(url: &str, tag: &str) -> Result<Option<String>, String> {
    let name = format!("refs/tags/{tag}");
    let inside = format!("{name}^{{}}");
    // it must work from any folder
    let found = git(
        Path::new("."),
        &["ls-remote", "--quiet", "--", url, &name, &inside],
    )?;
    let commit = |wanted: &str| {
        let mut lines = found.lines().filter_map(|l| l.split_once('\t'));
        lines
            .find(|(_, n)| *n == wanted)
            .map(|(c, _)| c.to_string())
    };
    // a tag with a message is an object that names the commit
    Ok(commit(&inside).or_else(|| commit(&name)))
}

/// A full commit name (SHA-1 or SHA-256).
pub fn is_commit(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Hash of the names and contents of all the files under `dir`.
pub fn checksum(dir: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    list(dir, "", &mut files)?;
    files.sort();
    let mut hash = Sha256::new();
    let mut total = 0u64;
    for name in &files {
        let bytes = std::fs::read(dir.join(name)).map_err(|e| format!("`{name}`: {e}"))?;
        total += bytes.len() as u64;
        if total > MAX_BYTES {
            return Err(format!("it is larger than {} MiB", MAX_BYTES >> 20));
        }
        // lengths first, so that no two trees hash the same bytes
        for part in [name.as_bytes(), &bytes] {
            hash.update(&(part.len() as u64).to_be_bytes());
            hash.update(part);
        }
    }
    Ok(format!("sha256:{}", hash.finish()))
}

fn list(dir: &Path, prefix: &str, files: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("`{}`: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|n| format!("the file name {n:?} is not valid UTF-8"))?;
        let path = format!("{prefix}{name}");
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            list(&entry.path(), &format!("{path}/"), files)?;
        } else if kind.is_file() {
            if files.len() >= MAX_FILES {
                return Err(format!("it has more than {MAX_FILES} files"));
            }
            files.push(path);
        } else {
            return Err(format!("`{path}` is a link or a special file"));
        }
    }
    Ok(())
}
