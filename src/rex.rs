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
    let host = local_hostname();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            let Some(msg) = parse_event(&line, &block, &host) else { continue };
            let closed = matches!(msg, Msg::FollowedClosed);
            if tx.send(msg).is_err() || closed {
                break;
            }
        }
    });
    Ok(Follower { child })
}

/// This machine's host name, as `pwd_changed` URLs name it.
fn local_hostname() -> String {
    Command::new("hostname")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Whether a `file://` URL's host is this machine: empty, `localhost`, or our host name
/// (with or without its domain).
fn is_local_host(host: &str, local: &str) -> bool {
    let first = |h: &str| h.split('.').next().unwrap_or("").to_ascii_lowercase();
    host.is_empty() || host.eq_ignore_ascii_case("localhost") || (!local.is_empty() && first(host) == first(local))
}

/// The tree message carried by one line of `rex events --json` about pane `block`, if any.
/// `local_host` is this machine's name: a `pwd_changed` URL naming another host is ignored,
/// since it comes from an ssh session or from whatever a program printed to the terminal.
fn parse_event(line: &str, block: &str, local_host: &str) -> Option<Msg> {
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
                "pwd_changed" => {
                    let (host, path) = file_url(data["pwd"].as_str()?)?;
                    if !is_local_host(host, local_host) {
                        return None;
                    }
                    path
                }
                "process_changed" => PathBuf::from(data["foreground"]["cwd"].as_str()?),
                _ => return None,
            };
            Some(Msg::FollowedCwd(cwd))
        }
        _ => None,
    }
}

/// The host and the percent-decoded path of a `file://host/path` URL.
fn file_url(url: &str) -> Option<(&str, PathBuf)> {
    let rest = url.strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let (host, path) = rest.split_at(slash);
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
    Some((host, PathBuf::from(String::from_utf8_lossy(&out).into_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pwd_event(url: &str) -> String {
        serde_json::json!({"payload": {"event": {"type": "block_event", "payload": {
            "block_id": "block:x", "name": "pwd_changed", "payload": {"pwd": url}
        }}}})
        .to_string()
    }

    fn cwd(msg: Option<Msg>) -> Option<PathBuf> {
        match msg {
            Some(Msg::FollowedCwd(p)) => Some(p),
            _ => None,
        }
    }

    #[test]
    fn follows_pwd_urls_from_this_machine() {
        for url in ["file:///tmp/a%20b", "file://localhost/tmp/a%20b", "file://my-mac.local/tmp/a%20b"] {
            assert_eq!(cwd(parse_event(&pwd_event(url), "block:x", "my-mac.local")), Some(PathBuf::from("/tmp/a b")), "{url}");
        }
    }

    #[test]
    fn ignores_pwd_urls_from_other_hosts() {
        // An ssh session, or a program printing a forged OSC 7.
        assert!(parse_event(&pwd_event("file://build-server/home/me"), "block:x", "my-mac.local").is_none());
    }
}
