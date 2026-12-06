//! The tree ↔ viewer protocol: newline-delimited JSON over a Unix socket named after the
//! viewer's Rex pane. Unknown messages are ignored, so the two sides can be upgraded apart.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

/// A message from the tree to the viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show this file, at a line if given, against the baseline `base` (see `Baseline`).
    Open { path: PathBuf, line: Option<u32>, base: Option<String> },
    /// Measure gutter marks against commit `base`, or HEAD when `None`. Sent whenever the
    /// tree's git state is refreshed, so marks follow commits and `b`.
    Baseline { base: Option<String> },
}

impl Request {
    pub fn to_json(&self) -> String {
        match self {
            Request::Open { path, line, base } => {
                serde_json::json!({ "type": "open", "path": path.to_string_lossy(), "line": line, "base": base }).to_string()
            }
            Request::Baseline { base } => serde_json::json!({ "type": "baseline", "base": base }).to_string(),
        }
    }

    /// The request on one line, or `None` for anything unknown or malformed.
    pub fn parse(line: &str) -> Option<Request> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        match v["type"].as_str()? {
            "open" => Some(Request::Open {
                path: PathBuf::from(v["path"].as_str()?),
                line: v["line"].as_u64().and_then(|n| u32::try_from(n).ok()),
                base: base_of(&v),
            }),
            "baseline" => Some(Request::Baseline { base: base_of(&v) }),
            _ => None,
        }
    }
}

/// A baseline commit: a hex hash, so it can never be read as an option or a revision expression.
fn base_of(v: &serde_json::Value) -> Option<String> {
    v["base"].as_str().filter(|b| !b.is_empty() && b.len() <= 64 && b.bytes().all(|c| c.is_ascii_hexdigit())).map(str::to_string)
}

/// The socket of the viewer in Rex pane `block`, in a directory only this user can enter.
///
/// Named by the end of the pane id: macOS caps socket paths at 104 bytes, and the whole id
/// under `$TMPDIR` would not fit. The tail of a v7 UUID is random.
pub fn socket_path(block: &str) -> std::io::Result<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map_or_else(std::env::temp_dir, PathBuf::from);
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let dir = base.join(format!("twig-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != uid || meta.permissions().mode() & 0o077 != 0 {
        return Err(std::io::Error::other(format!("{} is not a private directory of this user", dir.display())));
    }
    let id: String = block.chars().filter(char::is_ascii_alphanumeric).collect();
    let tail = &id[id.len().saturating_sub(12)..];
    Ok(dir.join(format!("viewer-{tail}.sock")))
}

/// Listens at `path`, sending every request that arrives to `tx`, until `tx` is closed.
/// The socket file is removed when the returned guard is dropped.
pub fn listen(path: &Path, tx: Sender<Request>) -> std::io::Result<SocketFile> {
    let _ = std::fs::remove_file(path); // left behind by a viewer that crashed
    let listener = UnixListener::bind(path)?;
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(conn) = conn else { continue };
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(conn).lines() {
                    let Ok(line) = line else { break };
                    if let Some(req) = Request::parse(&line)
                        && tx.send(req).is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    Ok(SocketFile(path.to_path_buf()))
}

/// Removes the socket file when dropped.
pub struct SocketFile(PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Sends one request to the viewer listening at `path`.
pub fn send(path: &Path, req: &Request) -> std::io::Result<()> {
    let mut conn = UnixStream::connect(path)?;
    conn.write_all(format!("{}\n", req.to_json()).as_bytes())?;
    conn.flush()
}
