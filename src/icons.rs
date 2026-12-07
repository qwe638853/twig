//! Nerd Font icons for files and folders, coloured by language.

use ratatui::style::Color;

/// The exact names (lowercase) or `.extensions` a file type covers, its glyph and its colour.
type Entry = (&'static [&'static str], char, (u8, u8, u8));

/// Every known file type. Adding a type is one entry.
const TYPES: &[Entry] = &[
    (&[".rs"], '\u{e7a8}', (0xde, 0xa5, 0x84)),
    (&[".py", ".pyi"], '\u{e73c}', (0x4b, 0x8b, 0xbe)),
    (&[".js", ".mjs", ".cjs"], '\u{e74e}', (0xf1, 0xe0, 0x5a)),
    (&[".ts", ".mts", ".cts"], '\u{e628}', (0x31, 0x78, 0xc6)),
    (&[".jsx", ".tsx"], '\u{e7ba}', (0x61, 0xda, 0xfb)),
    (&[".json", ".jsonc"], '\u{e60b}', (0xcb, 0xcb, 0x41)),
    (&[".md", ".markdown"], '\u{e73e}', (0x51, 0x9a, 0xba)),
    (&[".toml", ".yaml", ".yml", ".ini", ".conf", ".cfg"], '\u{e615}', (0xa0, 0x74, 0xc4)),
    (&[".sh", ".bash", ".zsh", ".fish"], '\u{f489}', (0x89, 0xe0, 0x51)),
    (&[".go"], '\u{e627}', (0x00, 0xad, 0xd8)),
    (&[".html", ".htm"], '\u{e736}', (0xe3, 0x4c, 0x26)),
    (&[".css", ".scss", ".sass"], '\u{e749}', (0x42, 0xa5, 0xf5)),
    (&[".c", ".h"], '\u{e61e}', (0x59, 0x9e, 0xff)),
    (&[".cpp", ".cc", ".hpp", ".cxx"], '\u{e61d}', (0xf3, 0x4b, 0x7d)),
    (&[".java"], '\u{e738}', (0xb0, 0x72, 0x19)),
    (&[".kt", ".kts"], '\u{e634}', (0xa9, 0x7b, 0xff)),
    (&[".rb"], '\u{e739}', (0xcc, 0x34, 0x2d)),
    (&[".lua"], '\u{e620}', (0x51, 0xa0, 0xcf)),
    (&[".swift"], '\u{e755}', (0xf0, 0x51, 0x38)),
    (&[".lock", "cargo.lock", "package-lock.json"], '\u{f023}', (0xbb, 0xbb, 0xbb)),
    (&[".gitignore", ".gitattributes", ".gitmodules", ".gitkeep"], '\u{e702}', (0xf1, 0x4e, 0x32)),
    (&["dockerfile", ".dockerfile", "docker-compose.yml", "compose.yaml"], '\u{f308}', (0x24, 0x96, 0xed)),
    (&["makefile", "justfile"], '\u{e615}', (0x6d, 0x80, 0x86)),
    (
        &[".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".ico", ".svg", ".tif", ".tiff", ".heic"],
        '\u{f1c5}',
        (0xa0, 0x74, 0xc4),
    ),
    (&[".pdf"], '\u{f1c1}', (0xe5, 0x39, 0x35)),
    (&[".zip", ".tar", ".gz", ".tgz", ".xz", ".bz2", ".7z"], '\u{f1c6}', (0xaf, 0xb4, 0x2b)),
    (&[".txt", "license", "licence", "copying"], '\u{f15c}', (0x89, 0x89, 0x89)),
];

const FILE: (char, (u8, u8, u8)) = ('\u{f15b}', (0x89, 0x89, 0x89));
const FOLDER: char = '\u{f07b}';
const FOLDER_OPEN: char = '\u{f07c}';
const FOLDER_COLOUR: (u8, u8, u8) = (0x90, 0xa4, 0xae);

fn rgb((r, g, b): (u8, u8, u8)) -> Color {
    Color::Rgb(r, g, b)
}

/// The icon for a file called `name`: by its whole name first, then by its extension.
pub fn file(name: &str) -> (char, Color) {
    let lower = name.to_lowercase();
    let ext = lower.rfind('.').map(|i| &lower[i..]);
    let by = |key: &str| TYPES.iter().find(|(keys, _, _)| keys.contains(&key));
    let hit = by(&lower).or_else(|| ext.and_then(by));
    match hit {
        Some((_, glyph, colour)) => (*glyph, rgb(*colour)),
        None => (FILE.0, rgb(FILE.1)),
    }
}

/// The icon for a folder, open or closed.
pub fn folder(open: bool) -> (char, Color) {
    (if open { FOLDER_OPEN } else { FOLDER }, rgb(FOLDER_COLOUR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_a_lowercase_name_or_extension_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (keys, _, _) in TYPES {
            for k in *keys {
                assert_eq!(*k, k.to_lowercase(), "{k}");
                assert!(seen.insert(*k), "{k} is listed twice");
            }
        }
    }
}
