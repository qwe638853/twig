//! Acting on a file outside twig: typing its path into a terminal, the clipboard, the file
//! manager and the default application. The pure parts (quoting, OSC 52) are tested directly.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// `path` as one shell word: bare when every character is safe, otherwise single-quoted.
///
/// The word is typed into a terminal, where a control character is a keystroke even inside
/// quotes (a newline submits an agent's prompt, Ctrl-C or ESC drive the line editor). A path
/// holding one is written in ANSI-C quoting, `$'...'`, with every control character as `\xNN`.
pub fn shell_quote(path: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "_-./,:@%+=".contains(c);
    if !path.is_empty() && path.chars().all(safe) {
        return path.to_string();
    }
    if !path.chars().any(char::is_control) {
        return format!("'{}'", path.replace('\'', r"'\''"));
    }
    let mut out = String::from("$'");
    for c in path.chars() {
        match c {
            '\\' => out.push_str(r"\\"),
            '\'' => out.push_str(r"\'"),
            c if c.is_control() => {
                let mut buf = [0; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("\\x{b:02x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The OSC 52 sequence that asks the terminal to put `text` on the system clipboard.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The command that opens `path` at `line` in the user's editor: `$EDITOR` (split on spaces,
/// so `code -w` works) when set, else `nvim` when `on_path` finds it, else `vi`.
pub fn editor_command(
    editor: Option<&str>,
    on_path: impl Fn(&str) -> bool,
    path: &Path,
    line: usize,
) -> Vec<std::ffi::OsString> {
    let mut cmd: Vec<std::ffi::OsString> = match editor.map(str::trim).filter(|e| !e.is_empty()) {
        Some(e) => e.split_whitespace().map(Into::into).collect(),
        None if on_path("nvim") => vec!["nvim".into()],
        None => vec!["vi".into()],
    };
    cmd.push(format!("+{line}").into());
    cmd.push(path.as_os_str().to_owned());
    cmd
}

/// Whether an executable called `name` is on `$PATH`.
pub fn on_path(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths)
            .any(|dir| dir.join(name).metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
    })
}

/// Types `text` into Rex pane `block` without pressing Enter; focus doesn't move.
pub fn send_text(block: &str, text: &str) -> bool {
    // Through stdin, so a text starting with `-` can't be read as an option.
    pipe(Command::new("rex").args(["send", "-b", block]), text)
}

/// Puts `text` on the clipboard through the first clipboard tool present, and always also
/// through OSC 52 written to `terminal`, which reaches the local clipboard from a remote server.
pub fn copy(text: &str, terminal: &mut impl Write) {
    let tools: &[&[&str]] =
        if cfg!(target_os = "macos") { &[&["pbcopy"]] } else { &[&["wl-copy"], &["xclip", "-selection", "clipboard"]] };
    for tool in tools {
        if pipe(Command::new(tool[0]).args(&tool[1..]), text) {
            break;
        }
    }
    let _ = terminal.write_all(osc52(text).as_bytes());
    let _ = terminal.flush();
}

/// Whether this machine has a graphical session that `xdg-open` and D-Bus could reach. A Rex
/// server on a headless Linux machine has none: the user's desktop is on the client.
pub fn has_desktop() -> bool {
    cfg!(target_os = "macos")
        || ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
}

/// Shows `path` in the file manager, selected where the file manager can do that. Without a
/// desktop on this machine there is no file manager to show; the error says what to do instead.
pub fn show_in_file_manager(path: &Path) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        return ok_or(quiet(Command::new("open").arg("-R").arg(path)), "Finder couldn't show it");
    }
    if !has_desktop() {
        return Err("no file manager here; O opens it on your computer".into());
    }
    let url = format!("file://{}", percent_encode(&path.to_string_lossy()));
    let shown = quiet(
        Command::new("dbus-send")
            .args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "--type=method_call"])
            .args(["/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("array:string:{url}"))
            .arg("string:"),
    );
    let shown = shown || path.parent().is_some_and(|parent| quiet(Command::new("xdg-open").arg(parent)));
    ok_or(shown, "no file manager answered (tried D-Bus FileManager1 and xdg-open)")
}

/// Opens `path` with the default application: `open` on macOS, `xdg-open` on a Linux desktop,
/// else `rex open`, which sends the file to the computer running the Rex app and opens it there.
pub fn open_default(path: &Path) -> Result<(), String> {
    let mut why = String::new();
    for cmd in openers(cfg!(target_os = "macos"), has_desktop()) {
        match Command::new(cmd[0]).args(&cmd[1..]).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).output() {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => why = last_line(&out.stderr),
            Err(e) => why = format!("{}: {e}", cmd[0]),
        }
    }
    Err(if why.is_empty() { "couldn't open it with the default app".into() } else { format!("can't open: {why}") })
}

/// The last non-empty line a tool wrote to stderr, without a leading `Error: `: the reason,
/// such as Rex saying its app needs Remote Control turned on.
pub fn last_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    crate::tree::printable(line.trim_start_matches("Error: "))
}

/// The commands `open_default` tries, in order.
pub fn openers(macos: bool, desktop: bool) -> Vec<&'static [&'static str]> {
    match (macos, desktop) {
        (true, _) => vec![&["open"]],
        (false, true) => vec![&["xdg-open"], &["rex", "open", "--"]],
        (false, false) => vec![&["rex", "open", "--"]],
    }
}

fn ok_or(ok: bool, why: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(why.into()) }
}

fn percent_encode(path: &str) -> String {
    path.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Runs `cmd` with no output reaching the tree's screen; whether it succeeded.
fn quiet(cmd: &mut Command) -> bool {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Runs `cmd` with `text` on its stdin; whether it succeeded.
fn pipe(cmd: &mut Command, text: &str) -> bool {
    let Ok(mut child) = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_rfc_vectors() {
        for (input, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(input.as_bytes()), want);
        }
    }

    #[test]
    fn percent_encodes_everything_but_unreserved_path_characters() {
        assert_eq!(percent_encode("/tmp/a b/ü#.txt"), "/tmp/a%20b/%C3%BC%23.txt");
    }
}
