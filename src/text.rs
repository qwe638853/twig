//! Text that is safe to draw in a terminal.

/// `s` with control characters and bidirectional overrides replaced by `?`, so a file name
/// can never send escape sequences to the terminal or reorder what is drawn around it.
pub fn printable(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            c if c.is_control() => '?',
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '?',
            c => c,
        })
        .collect()
}
