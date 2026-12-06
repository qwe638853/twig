//! Reading git state by running the git CLI (ADR-0003).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::env::Env;

/// A `git --no-optional-locks -C dir ...` command with twig's environment.
///
/// `core.fsmonitor` is forced off: a repository's own config could otherwise name a command
/// that git runs on every status, and twig reads repositories it has no reason to trust.
fn git(dir: &Path, env: &Env) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("--no-optional-locks").args(["-c", "core.fsmonitor=false"]).arg("-C").arg(dir);
    for (k, v) in env.git_vars() {
        cmd.env(k, v);
    }
    cmd
}

/// The top of the work tree containing `dir`, if it is inside one.
pub fn toplevel(dir: &Path, env: &Env) -> Option<PathBuf> {
    let out = git(dir, env).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    Some(PathBuf::from(s.trim_end_matches('\n')))
}

/// How a path differs from the baseline, in rising order of importance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Untracked,
    Added,
    Renamed,
    Deleted,
    Modified,
    Conflict,
}

impl Kind {
    /// The one-letter mark shown beside a file, as in VS Code.
    pub fn letter(self) -> char {
        match self {
            Kind::Untracked => 'U',
            Kind::Added => 'A',
            Kind::Renamed => 'R',
            Kind::Deleted => 'D',
            Kind::Modified => 'M',
            Kind::Conflict => '!',
        }
    }
}

/// One changed file: its kind and git's two-letter `XY` code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStatus {
    pub kind: Kind,
    pub code: [u8; 2],
}

/// Everything the tree needs to know about git at one moment. Replaced whole on every refresh.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub branch: Option<String>,
    /// Changed files by absolute path.
    pub files: std::collections::HashMap<PathBuf, FileStatus>,
    /// Folders containing changes, by absolute path, with the most important kind inside.
    pub dirs: std::collections::HashMap<PathBuf, Kind>,
}

impl Snapshot {
    /// Deleted files under `dir`, at any depth.
    pub fn deleted_under<'a>(&'a self, dir: &'a Path) -> impl Iterator<Item = &'a Path> + 'a {
        self.files
            .iter()
            .filter(move |(p, s)| s.kind == Kind::Deleted && p.starts_with(dir))
            .map(|(p, _)| p.as_path())
    }
}

/// Reads the status of the repository containing `dir`. Outside a repository, the snapshot is empty.
pub fn snapshot(dir: &Path, env: &Env) -> Snapshot {
    let Some(top) = toplevel(dir, env) else { return Snapshot::default() };
    let out = git(&top, env)
        .args(["status", "--porcelain=v1", "-z", "-b", "--untracked-files=all"])
        .output();
    match out {
        Ok(out) if out.status.success() => parse_status(&top, &out.stdout),
        _ => Snapshot::default(),
    }
}

/// Parses `git status --porcelain=v1 -z -b` output for the work tree at `top`.
pub fn parse_status(top: &Path, raw: &[u8]) -> Snapshot {
    let mut snap = Snapshot::default();
    let mut records = raw.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(rec) = records.next() {
        if let Some(branch) = rec.strip_prefix(b"## ") {
            snap.branch = Some(parse_branch(&String::from_utf8_lossy(branch)));
            continue;
        }
        if rec.len() < 4 {
            continue;
        }
        let code = [rec[0], rec[1]];
        if matches!(code[0], b'R' | b'C') {
            records.next(); // the rename or copy source follows
        }
        let path = top.join(String::from_utf8_lossy(&rec[3..]).as_ref());
        let kind = kind_of(code);
        for dir in path.ancestors().skip(1).take_while(|d| d.starts_with(top)) {
            let k = snap.dirs.entry(dir.to_path_buf()).or_insert(kind);
            *k = (*k).max(kind);
        }
        snap.files.insert(path, FileStatus { kind, code });
    }
    snap
}

fn parse_branch(s: &str) -> String {
    let s = s.strip_prefix("No commits yet on ").unwrap_or(s);
    s.split("...").next().unwrap_or(s).to_string()
}

fn kind_of(code: [u8; 2]) -> Kind {
    match code {
        [b'?', b'?'] => Kind::Untracked,
        [b'U', _] | [_, b'U'] | [b'A', b'A'] | [b'D', b'D'] => Kind::Conflict,
        [b'D', _] | [_, b'D'] => Kind::Deleted,
        [b'A', _] => Kind::Added,
        [b'R', _] => Kind::Renamed,
        _ => Kind::Modified,
    }
}
