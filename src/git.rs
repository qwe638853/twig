//! Reading git state by running the git CLI (ADR-0003).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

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

/// `git ls-files -z` for tracked plus untracked, non-ignored files under `dir`, relative to it.
pub fn ls_files(dir: &Path, env: &Env) -> Option<Vec<u8>> {
    let out = git(dir, env)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"])
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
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
    /// Line counts of changed text files by absolute path; binary files have none.
    pub counts: HashMap<PathBuf, Counts>,
    /// What the files are compared against: `None` for HEAD (or outside a repository).
    pub base: Option<Base>,
    /// Why the base-branch baseline was asked for but HEAD was used instead.
    pub base_error: Option<String>,
}

/// What a snapshot is asked to compare the work tree against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Against {
    #[default]
    Head,
    /// The merge-base of HEAD with the base branch.
    BaseBranch,
}

/// The base-branch baseline in use: the branch and the merge-base's hash, full and short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub branch: String,
    pub commit: String,
    pub short: String,
}

/// Lines added and removed in one file against the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counts {
    pub added: u32,
    pub removed: u32,
}

/// Untracked files are not in `git diff`, so twig counts their lines itself. Counting a file
/// again is skipped while its modification time and size stay the same.
#[derive(Debug, Default)]
pub struct LineCache {
    seen: HashMap<PathBuf, (SystemTime, u64, Option<u32>)>,
}

/// Untracked files larger than this get no line count.
const MAX_COUNTED: u64 = 2 * 1024 * 1024;

impl LineCache {
    /// Line counts for these untracked files, forgetting every file not among them.
    fn count(&mut self, paths: &[&Path]) -> HashMap<PathBuf, Counts> {
        let mut seen = HashMap::new();
        let mut counts = HashMap::new();
        for &path in paths {
            // Not following symlinks: git records a symlink, not what it points at.
            let Ok(meta) = path.symlink_metadata() else { continue };
            if !meta.is_file() || meta.len() > MAX_COUNTED {
                continue;
            }
            let key = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
            let lines = match self.seen.remove(path) {
                Some((t, n, lines)) if (t, n) == key => lines,
                _ => std::fs::read(path).ok().and_then(|b| text_lines(&b)),
            };
            seen.insert(path.to_path_buf(), (key.0, key.1, lines));
            if let Some(added) = lines {
                counts.insert(path.to_path_buf(), Counts { added, removed: 0 });
            }
        }
        self.seen = seen;
        counts
    }
}

/// How many lines `bytes` holds, or `None` if it looks binary (a NUL in its first 8000 bytes, as git decides).
fn text_lines(bytes: &[u8]) -> Option<u32> {
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return None;
    }
    let newlines = bytes.iter().filter(|&&b| b == b'\n').count();
    let unterminated = usize::from(bytes.last().is_some_and(|&b| b != b'\n'));
    u32::try_from(newlines + unterminated).ok()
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

/// Reads the status of the repository containing `dir` against `against`. Outside a
/// repository, the snapshot is empty.
pub fn snapshot(dir: &Path, env: &Env, against: Against, cache: &mut LineCache) -> Snapshot {
    let Some(top) = toplevel(dir, env) else { return Snapshot::default() };
    let out = git(&top, env)
        .args(["status", "--porcelain=v1", "-z", "-b", "--untracked-files=all"])
        .output();
    let mut snap = match out {
        Ok(out) if out.status.success() => parse_status(&top, &out.stdout),
        _ => return Snapshot::default(),
    };
    let mut from = "HEAD".to_string();
    if against == Against::BaseBranch {
        match resolve_base(&top, env, snap.branch.as_deref()) {
            Ok((base, commit)) => {
                // Tracked files come from the diff against the merge-base; untracked files
                // and conflicts only status knows about.
                let tracked = diff(&top, env, &["--name-status"], &commit).map(|raw| parse_name_status(&top, &raw));
                if let Some(tracked) = tracked {
                    snap.files.retain(|_, s| matches!(s.kind, Kind::Untracked | Kind::Conflict));
                    for (path, status) in tracked {
                        snap.files.entry(path).or_insert(status);
                    }
                    snap.dirs = dirs_of(&top, &snap.files);
                    snap.base = Some(base);
                    from = commit;
                } else {
                    snap.base_error = Some(format!("can't compare with {}", base.branch));
                }
            }
            Err(why) => snap.base_error = Some(why),
        }
    }
    // Fails before the first commit, when there is no HEAD to count against: then no counts at all.
    if let Some(raw) = diff(&top, env, &["--numstat"], &from) {
        snap.counts = parse_numstat(&top, &raw);
        let untracked: Vec<&Path> =
            snap.files.iter().filter(|(_, s)| s.kind == Kind::Untracked).map(|(p, _)| p.as_path()).collect();
        let counted = cache.count(&untracked);
        snap.counts.extend(counted);
    }
    snap
}

/// `git diff <format> -z -M <from> --`: the work tree against commit `from`, never running a
/// command the repository configures.
fn diff(top: &Path, env: &Env, format: &[&str], from: &str) -> Option<Vec<u8>> {
    let out = git(top, env)
        .args(["diff", "--no-ext-diff", "--no-textconv", "-z", "-M"])
        .args(format)
        .args([from, "--"])
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// Runs a git command and returns its trimmed output, if it succeeded with some.
fn read(top: &Path, env: &Env, args: &[&str]) -> Option<String> {
    let out = git(top, env).args(args).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

/// The full hash of the commit `name` names, if it names one.
fn commit_of(top: &Path, env: &Env, name: &str) -> Option<String> {
    // Never let a configured name be read as an option.
    if name.starts_with('-') {
        return None;
    }
    read(top, env, &["rev-parse", "--verify", "-q", &format!("{name}^{{commit}}")])
}

/// The base branch and the full hash of its merge-base with HEAD, or why there is none to use.
///
/// The base branch is `git config twig.base`, else `origin/HEAD`, `main`, then `master`.
pub fn resolve_base(top: &Path, env: &Env, current: Option<&str>) -> Result<(Base, String), String> {
    let (branch, tip) = match read(top, env, &["config", "--get", "twig.base"]) {
        Some(name) => match commit_of(top, env, &name) {
            Some(tip) => (name, tip),
            None => return Err(format!("twig.base: no branch {name}")),
        },
        None => {
            let origin = read(top, env, &["rev-parse", "--abbrev-ref", "origin/HEAD"]);
            origin
                .into_iter()
                .chain(["main".to_string(), "master".to_string()])
                .find_map(|name| commit_of(top, env, &name).map(|tip| (name, tip)))
                .ok_or("no base branch (set git config twig.base)")?
        }
    };
    if current.is_some_and(|c| c == branch || branch.strip_prefix("origin/") == Some(c)) {
        return Err(format!("on base branch {branch}: nothing to compare"));
    }
    let base = read(top, env, &["merge-base", "HEAD", &tip]).ok_or(format!("no merge-base with {branch}"))?;
    if read(top, env, &["rev-parse", "HEAD"]).as_deref() == Some(&base) {
        return Err(format!("no commits since {branch} yet"));
    }
    let short = read(top, env, &["rev-parse", "--short", &base]).unwrap_or_else(|| base[..7].to_string());
    Ok((Base { branch, commit: base.clone(), short }, base))
}

/// Parses `git diff --name-status -z` output for the work tree at `top`, keyed by the new path.
pub fn parse_name_status(top: &Path, raw: &[u8]) -> HashMap<PathBuf, FileStatus> {
    let mut files = HashMap::new();
    let mut fields = raw.split(|&b| b == 0);
    while let Some(status) = fields.next() {
        let Some(&letter) = status.first() else { continue };
        if matches!(letter, b'R' | b'C') {
            fields.next(); // the old path
        }
        let Some(path) = fields.next().filter(|p| !p.is_empty()) else { break };
        let kind = match letter {
            b'A' | b'C' => Kind::Added,
            b'D' => Kind::Deleted,
            b'R' => Kind::Renamed,
            b'U' => Kind::Conflict,
            _ => Kind::Modified,
        };
        files.insert(top.join(String::from_utf8_lossy(path).as_ref()), FileStatus { kind, code: [letter, b' '] });
    }
    files
}

/// Every folder under `top` holding a changed file, with the most important kind inside.
fn dirs_of(top: &Path, files: &HashMap<PathBuf, FileStatus>) -> HashMap<PathBuf, Kind> {
    let mut dirs = HashMap::new();
    for (path, status) in files {
        for dir in path.ancestors().skip(1).take_while(|d| d.starts_with(top)) {
            let k = dirs.entry(dir.to_path_buf()).or_insert(status.kind);
            *k = (*k).max(status.kind);
        }
    }
    dirs
}

/// Parses `git diff --numstat -z` output for the work tree at `top`, keyed by the new path.
///
/// A record is `added TAB removed TAB path NUL`; for a rename the path is empty and the old
/// and new paths follow as two more NUL-terminated fields. Binary files report `-` counts
/// and are left out.
pub fn parse_numstat(top: &Path, raw: &[u8]) -> HashMap<PathBuf, Counts> {
    let mut counts = HashMap::new();
    let mut fields = raw.split(|&b| b == 0);
    while let Some(rec) = fields.next() {
        let mut parts = rec.splitn(3, |&b| b == b'\t');
        let (Some(added), Some(removed), Some(mut path)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if path.is_empty() {
            fields.next(); // the old path
            path = fields.next().unwrap_or_default();
        }
        let number = |b: &[u8]| std::str::from_utf8(b).ok()?.parse::<u32>().ok();
        if let (Some(added), Some(removed)) = (number(added), number(removed))
            && !path.is_empty()
        {
            counts.insert(top.join(String::from_utf8_lossy(path).as_ref()), Counts { added, removed });
        }
    }
    counts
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
        snap.files.insert(path, FileStatus { kind: kind_of(code), code });
    }
    snap.dirs = dirs_of(top, &snap.files);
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

/// How a line of a file differs from the baseline, for the viewer's gutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMark {
    Added,
    Modified,
    /// Lines were removed just after this one (or, on line 0, before the first).
    DeletedAfter,
}

/// Each marked line of `file` (0-based) against commit `base`, or HEAD when `None`. An
/// untracked file is all added; a file outside a repository, or ignored, has no marks.
pub fn line_marks(file: &Path, base: Option<&str>, env: &Env) -> Vec<(usize, LineMark)> {
    let Some(dir) = file.parent() else { return Vec::new() };
    let Some(top) = toplevel(dir, env) else { return Vec::new() };
    let Ok(rel) = file.strip_prefix(&top) else { return Vec::new() };
    let rel = rel.to_string_lossy();
    // `:(literal)` so a file named like a pathspec pattern means only itself.
    let spec = format!(":(literal){rel}");
    let status = read(&top, env, &["status", "--porcelain=v1", "--untracked-files=all", "--", &spec]);
    if status.as_deref().is_some_and(|s| s.starts_with("??")) {
        let lines = std::fs::read(file).ok().and_then(|b| text_lines(&b)).unwrap_or(0) as usize;
        return (0..lines).map(|i| (i, LineMark::Added)).collect();
    }
    let from = base.unwrap_or("HEAD");
    if from.starts_with('-') {
        return Vec::new();
    }
    let Ok(out) = git(&top, env).args(["diff", "--no-ext-diff", "--no-textconv", "-U0", from, "--", &spec]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_hunks(&String::from_utf8_lossy(&out.stdout))
}

/// The marks described by the `@@ -a,b +c,d @@` headers of a `-U0` diff.
pub fn parse_hunks(diff: &str) -> Vec<(usize, LineMark)> {
    let mut marks = Vec::new();
    for line in diff.lines() {
        let Some(rest) = line.strip_prefix("@@ -") else { continue };
        let mut parts = rest.split_whitespace();
        let (Some(old), Some(new)) = (parts.next(), parts.next().and_then(|n| n.strip_prefix('+'))) else { continue };
        let range = |r: &str| -> (usize, usize) {
            let mut it = r.split(',');
            let start = it.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            let len = it.next().map_or(1, |n| n.parse().unwrap_or(0));
            (start, len)
        };
        let ((_, removed), (start, added)) = (range(old), range(new));
        match (removed, added) {
            (_, 0) => marks.push((start.saturating_sub(1), LineMark::DeletedAfter)),
            (0, n) => marks.extend((start - 1..start - 1 + n).map(|i| (i, LineMark::Added))),
            (r, n) => {
                // The first lines replace the removed ones; any beyond that are new.
                marks.extend((start - 1..start - 1 + n.min(r)).map(|i| (i, LineMark::Modified)));
                marks.extend((start - 1 + r..start - 1 + n).map(|i| (i, LineMark::Added)));
            }
        }
    }
    marks
}

/// The unified diff of `file` against commit `base` (HEAD when `None`), from its first hunk
/// on: an untracked file diffs as all added, a deleted one as all removed. `Err` says why
/// there is no diff to show, such as being outside a repository.
pub fn file_diff(file: &Path, base: Option<&str>, env: &Env) -> Result<Vec<String>, String> {
    let dir = file.parent().ok_or("no folder")?;
    // A deleted file's folder may be gone too; look upwards for the work tree.
    let dir = dir.ancestors().find(|d| d.is_dir()).ok_or("no folder")?;
    let top = toplevel(dir, env).ok_or("not in a git repository")?;
    let rel = file.strip_prefix(&top).map_err(|_| "outside the repository")?.to_string_lossy().into_owned();
    let spec = format!(":(literal){rel}");
    let from = base.unwrap_or("HEAD");
    if from.starts_with('-') {
        return Err("bad baseline".into());
    }
    let status = read(&top, env, &["status", "--porcelain=v1", "--untracked-files=all", "--", &spec]);
    let mut cmd = git(&top, env);
    cmd.args(["diff", "--no-ext-diff", "--no-textconv", "--no-color", "-U3"]);
    if status.as_deref().is_some_and(|s| s.starts_with("??")) {
        // Exits 1 when the files differ, which they always do here.
        cmd.args(["--no-index", "--", "/dev/null", &rel]);
    } else {
        cmd.args([from, "--", &spec]);
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("git diff failed").to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    match lines.iter().position(|l| l.starts_with("@@") || l.starts_with("Binary files")) {
        Some(first) => {
            lines.drain(..first);
        }
        None => lines.clear(),
    }
    Ok(lines)
}
