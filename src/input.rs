//! Turning the bytes a terminal sends into key and mouse events, plus the colour-scheme
//! reports (`CSI ? 997 ; 1|2 n`) that crossterm can't read: given one, crossterm waits for more
//! bytes forever and swallows every key after it. The viewer reads its input here instead.

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// Light or dark, as the terminal reports its colour scheme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    #[default]
    Dark,
    Light,
}

/// Asks the terminal to report its colour scheme now and whenever it changes.
pub const REPORT_SCHEME_ON: &str = "\x1b[?2031h\x1b[?996n";
pub const REPORT_SCHEME_OFF: &str = "\x1b[?2031l";

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Event(Event),
    Scheme(Scheme),
}

/// Parses what can be parsed from the front of `buf`. Returns the inputs and how many bytes
/// they used; the rest is an unfinished sequence to keep for the next read. `more` says
/// whether more bytes are already waiting: a lone ESC at the end of a read is the Esc key.
pub fn parse(buf: &[u8], more: bool) -> (Vec<Input>, usize) {
    let mut out = Vec::new();
    let mut at = 0;
    while at < buf.len() {
        match one(&buf[at..], more) {
            Step::Done(input, used) => {
                out.extend(input);
                at += used;
            }
            Step::Wait => break,
        }
    }
    (out, at)
}

enum Step {
    /// An input (or nothing, for a sequence that means nothing to us) and the bytes it used.
    Done(Option<Input>, usize),
    /// The sequence isn't finished yet.
    Wait,
}

fn key(code: KeyCode, mods: KeyModifiers) -> Option<Input> {
    Some(Input::Event(Event::Key(KeyEvent::new(code, mods))))
}

fn one(b: &[u8], more: bool) -> Step {
    let none = KeyModifiers::NONE;
    match b[0] {
        0x1b => {
            let Some(&next) = b.get(1) else {
                return if more { Step::Wait } else { Step::Done(key(KeyCode::Esc, none), 1) };
            };
            match next {
                b'[' => csi(b),
                b'O' => match b.get(2) {
                    None => Step::Wait,
                    Some(&c) => Step::Done(ss3(c), 3),
                },
                0x1b => Step::Done(key(KeyCode::Esc, none), 1),
                // APC (kitty graphics replies) and OSC strings end with ST or BEL; none are keys.
                b'_' | b']' | b'P' => string_sequence(b),
                _ => match one(&b[1..], more) {
                    // Alt plus whatever follows.
                    Step::Done(Some(Input::Event(Event::Key(mut k))), used) => {
                        k.modifiers |= KeyModifiers::ALT;
                        Step::Done(Some(Input::Event(Event::Key(k))), used + 1)
                    }
                    Step::Done(other, used) => Step::Done(other, used + 1),
                    Step::Wait => Step::Wait,
                },
            }
        }
        b'\r' | b'\n' => Step::Done(key(KeyCode::Enter, none), 1),
        b'\t' => Step::Done(key(KeyCode::Tab, none), 1),
        0x7f | 0x08 => Step::Done(key(KeyCode::Backspace, none), 1),
        0x00 => Step::Done(key(KeyCode::Char(' '), KeyModifiers::CONTROL), 1),
        c @ 0x01..=0x1a => Step::Done(key(KeyCode::Char((c - 1 + b'a') as char), KeyModifiers::CONTROL), 1),
        0x1c..=0x1f => Step::Done(None, 1),
        _ => utf8(b),
    }
}

/// An APC, OSC or DCS string: dropped whole once its terminator (ST or BEL) arrives.
fn string_sequence(b: &[u8]) -> Step {
    for i in 2..b.len() {
        if b[i] == 0x07 {
            return Step::Done(None, i + 1);
        }
        if b[i] == 0x1b && b.get(i + 1) == Some(&b'\\') {
            return Step::Done(None, i + 2);
        }
    }
    if b.len() > 4096 { Step::Done(None, b.len()) } else { Step::Wait }
}

fn utf8(b: &[u8]) -> Step {
    let len = match b[0] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => return Step::Done(None, 1),
    };
    if b.len() < len {
        return Step::Wait;
    }
    match std::str::from_utf8(&b[..len]).ok().and_then(|s| s.chars().next()) {
        Some(c) => {
            let mods = if c.is_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE };
            Step::Done(key(KeyCode::Char(c), mods), len)
        }
        None => Step::Done(None, 1),
    }
}

fn ss3(c: u8) -> Option<Input> {
    let code = match c {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P'..=b'S' => KeyCode::F(c - b'P' + 1),
        _ => return None,
    };
    key(code, KeyModifiers::NONE)
}

/// Modifiers from the xterm parameter: 1 + (shift 1, alt 2, ctrl 4).
fn modifiers(p: u16) -> KeyModifiers {
    let bits = p.saturating_sub(1);
    let mut m = KeyModifiers::NONE;
    if bits & 1 != 0 {
        m |= KeyModifiers::SHIFT;
    }
    if bits & 2 != 0 {
        m |= KeyModifiers::ALT;
    }
    if bits & 4 != 0 {
        m |= KeyModifiers::CONTROL;
    }
    if bits & 8 != 0 {
        m |= KeyModifiers::SUPER;
    }
    m
}

/// The kitty keyboard protocol's `CSI code ; modifiers u`.
fn csi_u(code: u16, mods: u16) -> Option<Input> {
    let code = match code {
        13 => KeyCode::Enter,
        9 if modifiers(mods).contains(KeyModifiers::SHIFT) => return key(KeyCode::BackTab, KeyModifiers::SHIFT),
        9 => KeyCode::Tab,
        27 => KeyCode::Esc,
        127 | 8 => KeyCode::Backspace,
        // Keypad, media and lone modifier keys: nothing to bind.
        57344.. => return None,
        c => KeyCode::Char(char::from_u32(u32::from(c))?),
    };
    key(code, modifiers(mods))
}

/// Asks the terminal to send unambiguous key codes (kitty keyboard protocol, flag 1), so Esc
/// arrives at once and cmd+ / alt+ keys can be told apart; and to stop again.
pub const KEYBOARD_ON: &str = "\x1b[>1u";
pub const KEYBOARD_OFF: &str = "\x1b[<u";

/// Asks the terminal to report clicks and wheel steps in SGR form (1000, 1006), and to stop
/// again. Not pointer motion (1002, 1003), as crossterm's `EnableMouseCapture` asks for: twig
/// uses none of it, and each motion report woke the pane to draw again.
pub const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
pub const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1000l";

/// What the viewer asks of the terminal while it runs: clicks and wheel steps, colour-scheme
/// reports and unambiguous keys.
pub fn viewer_modes_on() -> String {
    [MOUSE_ON, REPORT_SCHEME_ON, KEYBOARD_ON].concat()
}

/// Undoes `viewer_modes_on`.
pub fn viewer_modes_off() -> String {
    [REPORT_SCHEME_OFF, KEYBOARD_OFF, MOUSE_OFF].concat()
}

fn csi(b: &[u8]) -> Step {
    // ESC [ params final, where the final byte is 0x40..=0x7e.
    let Some(end) = b.iter().skip(2).position(|&c| (0x40..=0x7e).contains(&c)).map(|i| i + 2) else {
        // Give up on runaway sequences rather than waiting forever.
        return if b.len() > 64 { Step::Done(None, b.len()) } else { Step::Wait };
    };
    let used = end + 1;
    let fin = b[end];
    let body = &b[2..end];
    let (private, body) = match body.first() {
        Some(&p @ (b'<' | b'?')) => (Some(p), &body[1..]),
        _ => (None, body),
    };
    let params: Vec<u16> = std::str::from_utf8(body)
        .unwrap_or("")
        .split(';')
        .map(|p| p.split(':').next().unwrap_or("").parse().unwrap_or(0))
        .collect();
    let p = |i: usize| params.get(i).copied().unwrap_or(0);
    let input = match (private, fin) {
        (Some(b'?'), b'n') if p(0) == 997 => match p(1) {
            1 => Some(Input::Scheme(Scheme::Dark)),
            2 => Some(Input::Scheme(Scheme::Light)),
            _ => None,
        },
        (Some(b'<'), b'M' | b'm') => mouse(p(0), p(1), p(2), fin == b'M'),
        (None, b'u') => csi_u(p(0), p(1)),
        (None, b'A' | b'B' | b'C' | b'D' | b'H' | b'F' | b'Z') => {
            let code = match fin {
                b'A' => KeyCode::Up,
                b'B' => KeyCode::Down,
                b'C' => KeyCode::Right,
                b'D' => KeyCode::Left,
                b'H' => KeyCode::Home,
                b'F' => KeyCode::End,
                _ => KeyCode::BackTab,
            };
            let mods = if fin == b'Z' { KeyModifiers::SHIFT } else { modifiers(p(1)) };
            key(code, mods)
        }
        (None, b'~') => {
            let code = match p(0) {
                1 | 7 => Some(KeyCode::Home),
                2 => Some(KeyCode::Insert),
                3 => Some(KeyCode::Delete),
                4 | 8 => Some(KeyCode::End),
                5 => Some(KeyCode::PageUp),
                6 => Some(KeyCode::PageDown),
                n @ 11..=15 => Some(KeyCode::F((n - 10) as u8)),
                n @ 17..=21 => Some(KeyCode::F((n - 11) as u8)),
                n @ 23..=24 => Some(KeyCode::F((n - 12) as u8)),
                _ => None,
            };
            code.and_then(|c| key(c, modifiers(p(1))))
        }
        _ => None,
    };
    Step::Done(input, used)
}

fn mouse(cb: u16, x: u16, y: u16, press: bool) -> Option<Input> {
    let mut modifiers = KeyModifiers::NONE;
    if cb & 4 != 0 {
        modifiers |= KeyModifiers::SHIFT;
    }
    if cb & 8 != 0 {
        modifiers |= KeyModifiers::ALT;
    }
    if cb & 16 != 0 {
        modifiers |= KeyModifiers::CONTROL;
    }
    let button = match cb & 3 {
        0 => MouseButton::Left,
        1 => MouseButton::Middle,
        _ => MouseButton::Right,
    };
    let kind = match (cb & 64 != 0, cb & 32 != 0, press) {
        // A trackpad sends sideways steps (66, 67) mixed in with up and down ones.
        (true, _, _) => match cb & 3 {
            0 => MouseEventKind::ScrollUp,
            1 => MouseEventKind::ScrollDown,
            2 => MouseEventKind::ScrollLeft,
            _ => MouseEventKind::ScrollRight,
        },
        (false, true, _) if cb & 3 == 3 => MouseEventKind::Moved,
        (false, true, _) => MouseEventKind::Drag(button),
        (false, false, true) => MouseEventKind::Down(button),
        (false, false, false) => MouseEventKind::Up(button),
    };
    let ev = MouseEvent { kind, column: x.saturating_sub(1), row: y.saturating_sub(1), modifiers };
    Some(Input::Event(Event::Mouse(ev)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(bytes: &[u8]) -> Vec<Input> {
        let (inputs, used) = parse(bytes, false);
        assert_eq!(used, bytes.len(), "all of {bytes:?} parsed");
        inputs
    }

    fn k(code: KeyCode, mods: KeyModifiers) -> Input {
        Input::Event(Event::Key(KeyEvent::new(code, mods)))
    }

    #[test]
    fn plain_keys_and_control_letters() {
        let none = KeyModifiers::NONE;
        assert_eq!(
            keys(b"jG \r\t\x7f\x04\x15"),
            vec![
                k(KeyCode::Char('j'), none),
                k(KeyCode::Char('G'), KeyModifiers::SHIFT),
                k(KeyCode::Char(' '), none),
                k(KeyCode::Enter, none),
                k(KeyCode::Tab, none),
                k(KeyCode::Backspace, none),
                k(KeyCode::Char('d'), KeyModifiers::CONTROL),
                k(KeyCode::Char('u'), KeyModifiers::CONTROL),
            ]
        );
        assert_eq!(keys("é".as_bytes()), vec![k(KeyCode::Char('é'), none)]);
    }

    #[test]
    fn esc_alone_at_the_end_of_a_read_is_the_esc_key() {
        assert_eq!(keys(b"\x1b"), vec![k(KeyCode::Esc, KeyModifiers::NONE)]);
        assert_eq!(parse(b"\x1b", true), (vec![], 0), "more is coming: wait");
        assert_eq!(keys(b"\x1bx"), vec![k(KeyCode::Char('x'), KeyModifiers::ALT)]);
    }

    #[test]
    fn cursor_and_page_keys() {
        let none = KeyModifiers::NONE;
        assert_eq!(
            keys(b"\x1b[A\x1bOB\x1b[5~\x1b[6~\x1b[H\x1b[4~\x1b[Z\x1b[1;5C\x1b[24~"),
            vec![
                k(KeyCode::Up, none),
                k(KeyCode::Down, none),
                k(KeyCode::PageUp, none),
                k(KeyCode::PageDown, none),
                k(KeyCode::Home, none),
                k(KeyCode::End, none),
                k(KeyCode::BackTab, KeyModifiers::SHIFT),
                k(KeyCode::Right, KeyModifiers::CONTROL),
                k(KeyCode::F(12), none),
            ]
        );
    }

    #[test]
    fn colour_scheme_reports() {
        assert_eq!(keys(b"\x1b[?997;1n"), vec![Input::Scheme(Scheme::Dark)]);
        assert_eq!(
            keys(b"\x1b[?997;2nj"),
            vec![Input::Scheme(Scheme::Light), k(KeyCode::Char('j'), KeyModifiers::NONE)]
        );
    }

    #[test]
    fn sgr_mouse() {
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        let wheel = MouseEvent { kind: MouseEventKind::ScrollDown, column: 9, row: 9, modifiers: KeyModifiers::NONE };
        assert_eq!(
            keys(b"\x1b[<0;5;1M\x1b[<65;10;10M"),
            vec![Input::Event(Event::Mouse(click)), Input::Event(Event::Mouse(wheel))]
        );
    }

    #[test]
    fn sideways_wheel_is_not_up_or_down() {
        let kinds = |bytes: &[u8]| -> Vec<MouseEventKind> {
            keys(bytes)
                .into_iter()
                .map(|i| match i {
                    Input::Event(Event::Mouse(m)) => m.kind,
                    other => panic!("not a mouse event: {other:?}"),
                })
                .collect()
        };
        assert_eq!(
            kinds(b"\x1b[<64;1;1M\x1b[<65;1;1M\x1b[<66;1;1M\x1b[<67;1;1M"),
            vec![
                MouseEventKind::ScrollUp,
                MouseEventKind::ScrollDown,
                MouseEventKind::ScrollLeft,
                MouseEventKind::ScrollRight
            ]
        );
    }

    #[test]
    fn unfinished_sequences_wait_and_unknown_ones_are_dropped() {
        assert_eq!(parse(b"j\x1b[1;5", false).1, 1, "keeps the unfinished CSI");
        assert_eq!(parse("\u{e9}".as_bytes()[..1].as_ref(), false).1, 0, "keeps half a character");
        assert_eq!(keys(b"\x1b[?1;2cj"), vec![k(KeyCode::Char('j'), KeyModifiers::NONE)]);
        assert_eq!(keys(b"\x1b[200~"), vec![]);
    }

    #[test]
    fn kitty_keyboard_protocol_keys() {
        assert_eq!(keys(b"\x1b[27u"), vec![k(KeyCode::Esc, KeyModifiers::NONE)], "Esc without waiting");
        assert_eq!(keys(b"\x1b[102;9u"), vec![k(KeyCode::Char('f'), KeyModifiers::SUPER)], "cmd+f");
        assert_eq!(keys(b"\x1b[120;3u"), vec![k(KeyCode::Char('x'), KeyModifiers::ALT)]);
        assert_eq!(keys(b"\x1b[100;5u"), vec![k(KeyCode::Char('d'), KeyModifiers::CONTROL)]);
        assert_eq!(
            keys(b"\x1b[13u\x1b[9;2u"),
            vec![k(KeyCode::Enter, KeyModifiers::NONE), k(KeyCode::BackTab, KeyModifiers::SHIFT)]
        );
        assert_eq!(keys(b"\x1b[1;9A"), vec![k(KeyCode::Up, KeyModifiers::SUPER)]);
        assert_eq!(keys(b"\x1b[57441u"), vec![], "a lone shift");
        assert_eq!(keys(b"\x1b[?1u"), vec![], "the answer to a flags query");
    }

    #[test]
    fn terminal_strings_are_not_keys() {
        assert_eq!(keys(b"\x1b_Gi=1;OK\x1b\\j"), vec![k(KeyCode::Char('j'), KeyModifiers::NONE)]);
        assert_eq!(keys(b"\x1b]11;rgb:0000/0000/0000\x07k"), vec![k(KeyCode::Char('k'), KeyModifiers::NONE)]);
        assert_eq!(parse(b"\x1b_Gi=1;O", false).1, 0, "waits for the end of the string");
    }
}
