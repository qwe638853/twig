//! Talking to Rex through its CLI: the runtime side of the tree's messages.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;

use crate::tree::Msg;

/// A running `rex events` subscription; the process is stopped when this is dropped.
pub struct Follower {
    child: Child,
}

impl Drop for Follower {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Streams the working-directory changes and the closing of pane `block` to `tx`.
pub fn follow(block: &str, tx: Sender<Msg>) -> std::io::Result<Follower> {
    let mut child = Command::new("rex")
        .args(["events", "-s", block, "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let out = child.stdout.take().expect("piped stdout");
    let block = block.to_string();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let Some(msg) = parse_event(&line, &block) else { continue };
            let closed = matches!(msg, Msg::FollowedClosed);
            if tx.send(msg).is_err() || closed {
                break;
            }
        }
    });
    Ok(Follower { child })
}

/// The tree message carried by one line of `rex events --json` about pane `block`, if any.
fn parse_event(line: &str, block: &str) -> Option<Msg> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let event = &v["payload"]["event"];
    let payload = &event["payload"];
    if payload["block_id"].as_str() != Some(block) {
        return None;
    }
    match event["type"].as_str()? {
        "block_closed" => Some(Msg::FollowedClosed),
        "block_event" => {
            let data = &payload["payload"];
            let cwd = match payload["name"].as_str()? {
                "pwd_changed" => file_url_path(data["pwd"].as_str()?)?,
                "process_changed" => PathBuf::from(data["foreground"]["cwd"].as_str()?),
                _ => return None,
            };
            Some(Msg::FollowedCwd(cwd))
        }
        _ => None,
    }
}

/// The path in a `file://host/path` URL, percent-decoded.
fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = path.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}
