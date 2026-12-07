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

/// How many terminal columns `s` takes: a CJK character or an emoji takes two.
pub fn width(s: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(s)
}

/// How many terminal columns `c` takes; a control character counts as one (it is drawn as `?`).
pub fn char_width(c: char) -> usize {
    unicode_width::UnicodeWidthChar::width(c).unwrap_or(1)
}

/// How many of `items` fit in `room` columns, each `item` measured with `w`.
pub fn fitting<T>(items: &[T], room: usize, w: impl Fn(&T) -> usize) -> usize {
    let mut used = 0;
    for (i, item) in items.iter().enumerate() {
        used += w(item);
        if used > room {
            return i;
        }
    }
    items.len()
}

/// `items` cut into rows of at most `room` columns (at least one item per row, so a character
/// wider than the room still shows), each item measured with `w`.
pub fn rows<T>(items: &[T], room: usize, w: impl Fn(&T) -> usize) -> Vec<&[T]> {
    let mut out = Vec::new();
    let mut rest = items;
    while !rest.is_empty() {
        let n = fitting(rest, room, &w).max(1);
        out.push(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_takes_two_columns() {
        assert_eq!(width("中文ab"), 6);
        assert_eq!(fitting(&"中文ab".chars().collect::<Vec<_>>(), 3, |c| char_width(*c)), 1);
    }

    #[test]
    fn rows_never_exceed_the_room_and_always_make_progress() {
        let chars: Vec<char> = "一二三四五".chars().collect();
        let r = rows(&chars, 4, |c| char_width(*c));
        assert_eq!(r.iter().map(|r| r.len()).collect::<Vec<_>>(), [2, 2, 1]);
        // A room narrower than one character still shows it, one per row.
        assert_eq!(rows(&chars, 1, |c| char_width(*c)).len(), 5);
    }
}
