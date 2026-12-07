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

/// The label the viewer's pane carries; there is at most one per Rex tab.
pub const VIEWER_LABEL: &str = "twig viewer";

/// The viewer pane's share of the space it is split from.
pub const VIEWER_RATIO: f64 = 0.6;

/// Finds the viewer in the tree's Rex tab, focusing it if asked, or opens one above the
/// followed terminal (or right of the tree when there is none). Returns its pane and whether
/// it was just created.
const FIND_OR_OPEN_VIEWER: &str = r#"
local a = rex.args
local TERMINAL = "com.superlogical.terminal"
local blocks = (rex.session.list_blocks{} or {}).blocks or {}
local me
for _, b in ipairs(blocks) do if b.block_id == a.tree then me = b end end
if not me then error("the tree's pane is gone", 0) end
for _, b in ipairs(blocks) do
  if b.window_id == me.window_id and b.label == a.label and b.placement == "placed" then
    if a.focus then rex.session.focus_block{ block_id = b.block_id } end
    return { viewer = b.block_id, created = false }
  end
end
-- Above the terminal, or (with none) right of the tree. A split's ratio is its first pane's share.
local function split(anchor, direction, command)
  local above = direction == "vertical"
  return rex.session.new_split{
    anchor_id = anchor, direction = direction, side = above and "before" or "after",
    ratio = above and a.ratio or 1 - a.ratio, focus = a.focus,
    layout = { block = { flavor = TERMINAL .. ".shell", label = a.label,
                         options = { command = command, cwd = a.cwd } } },
  }
end
local res, err
local function command(...)
  local c = { a.bin, "view", ... }
  if a.theme ~= "" then c[#c + 1] = "--theme"; c[#c + 1] = a.theme end
  if not a.icons then c[#c + 1] = "--no-icons" end
  return c
end
if a.terminal ~= "" then
  res, err = split(a.terminal, "vertical", command("--height", tostring(a.ratio)))
end
if not res then res, err = split(a.tree, "horizontal", command()) end
if not res then error(err or "can't open the viewer", 0) end
return { viewer = res.block_ids[1], created = true }
"#;

/// How the tree reaches its tab's viewer.
pub struct ViewerLink<'a> {
    /// The tree's own pane, and the followed terminal's.
    pub tree: &'a str,
    pub terminal: Option<&'a str>,
    /// A theme for a viewer this opens (`twig tree --theme`).
    pub theme: Option<&'a str>,
    /// Whether a viewer this opens shows icons.
    pub icons: bool,
}

/// Shows `path` in this Rex tab's viewer, opening the viewer first if there is none. Returns
/// the viewer's socket, for baseline updates.
pub fn open_in_viewer(link: &ViewerLink, req: &crate::protocol::Request, focus: bool) -> Result<PathBuf, String> {
    let (crate::protocol::Request::Open { path, .. } | crate::protocol::Request::Edit { path, .. }) = req else {
        return Err("viewer: not an open request".into());
    };
    let bin = std::env::current_exe().map_err(|e| format!("can't find twig: {e}"))?;
    let cwd = path.parent().unwrap_or(path);
    let args = serde_json::json!({
        "tree": link.tree, "terminal": link.terminal.unwrap_or(""), "label": VIEWER_LABEL, "ratio": VIEWER_RATIO,
        "focus": focus, "bin": bin.to_string_lossy(), "cwd": cwd.to_string_lossy(), "theme": link.theme.unwrap_or(""), "icons": link.icons,
    });
    let out = Command::new("rex")
        .args(["do", "--json", "-e", FIND_OR_OPEN_VIEWER, "--args"])
        .arg(args.to_string())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run rex: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("viewer: {}", err.trim().trim_start_matches("Error: ")));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|_| "viewer: unexpected reply from rex".to_string())?;
    let viewer = v["viewer"].as_str().ok_or("viewer: no pane in rex's reply")?;
    let created = v["created"].as_bool().unwrap_or(false);
    let socket = crate::protocol::socket_path(viewer).map_err(|e| format!("viewer: {e}"))?;
    // A new viewer needs a moment to start listening; an existing one answers at once.
    let tries = if created { 60 } else { 3 };
    for _ in 0..tries {
        if crate::protocol::send(&socket, req).is_ok() {
            return Ok(socket);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Err("viewer: not answering".into())
}

/// Moves focus to the pane labelled `label` in pane `me`'s Rex tab, if there is one.
pub fn focus_labelled(me: &str, label: &str) {
    const FOCUS: &str = r#"
local blocks = (rex.session.list_blocks{} or {}).blocks or {}
local win
for _, b in ipairs(blocks) do if b.block_id == rex.args.me then win = b.window_id end end
for _, b in ipairs(blocks) do
  if win and b.window_id == win and b.label == rex.args.label and b.placement == "placed" then
    rex.session.focus_block{ block_id = b.block_id }
    return { focused = b.block_id }
  end
end
"#;
    let args = serde_json::json!({ "me": me, "label": label });
    let _ = Command::new("rex")
        .args(["do", "-e", FOCUS, "--args"])
        .arg(args.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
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
            assert_eq!(
                cwd(parse_event(&pwd_event(url), "block:x", "my-mac.local")),
                Some(PathBuf::from("/tmp/a b")),
                "{url}"
            );
        }
    }

    #[test]
    fn ignores_pwd_urls_from_other_hosts() {
        // An ssh session, or a program printing a forged OSC 7.
        assert!(parse_event(&pwd_event("file://build-server/home/me"), "block:x", "my-mac.local").is_none());
    }
}

/// The split that holds the tree, as Rex reports it: which split it is, every pane in the
/// window, and the tree's share of the split.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeSplit {
    pub split_id: String,
    /// Every block in the tree's window, sorted.
    pub blocks: Vec<String>,
    pub ratio: f64,
}

/// Whether going from `before` to `now` was the user resizing the tree (dragging the divider,
/// Ctrl+Cmd+arrows): the same split, the same panes, a different share. Opening or closing a
/// pane (and the Mac app evening out the splits after it) changes the panes or the split, so
/// that new width is not the user's choice and isn't remembered.
pub fn resized_by_hand(before: Option<&TreeSplit>, now: &TreeSplit) -> bool {
    before.is_some_and(|b| b.split_id == now.split_id && b.blocks == now.blocks && (b.ratio - now.ratio).abs() > 0.005)
}

const READ_TREE_SPLIT: &str = r#"
local me, dir = rex.args.b, rex.args.d
local function find(n)
  if not n or not n.split then return nil end
  local s = n.split
  if s.direction == dir and s.before.block_id == me then return s end
  return find(s.before) or find(s.after)
end
local function collect(n, out)
  if not n then return end
  if n.block_id then out[#out + 1] = n.block_id end
  if n.split then collect(n.split.before, out); collect(n.split.after, out) end
end
for _, w in ipairs(rex.session.view{}.windows or {}) do
  for _, l in ipairs(w.layers or {}) do
    local s = find(l.layout)
    if s then
      local blocks = {}
      for _, l2 in ipairs(w.layers or {}) do collect(l2.layout, blocks) end
      return { split_id = s.split_id, ratio = s.ratio, blocks = blocks }
    end
  end
end
"#;

/// Reads the split of `direction` whose first half is pane `block`, or None when the pane
/// isn't the first half of such a split (for example, it is alone in its tab).
pub fn read_tree_split(block: &str, direction: &str) -> Option<TreeSplit> {
    let out = Command::new("rex")
        .args(["do", "--json", "-e", READ_TREE_SPLIT])
        .arg(format!("b={block}"))
        .arg(format!("d={direction}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let mut blocks: Vec<String> =
        v["blocks"].as_array()?.iter().filter_map(|b| b.as_str().map(str::to_string)).collect();
    blocks.sort();
    Some(TreeSplit { split_id: v["split_id"].as_str()?.to_string(), blocks, ratio: v["ratio"].as_f64()? })
}
