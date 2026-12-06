//! Syntax highlighting for the viewer. The syntax and theme sets are loaded the first time a
//! file is highlighted, so the tree (which never highlights) and an idle viewer don't pay for them.

use std::path::Path;
use std::sync::OnceLock;

use ratatui::style::Color;
use syntect::highlighting::{HighlightIterator, HighlightState, Highlighter, Theme, ThemeSet};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

use crate::input::Scheme;

/// The themes used when none is set: one for each appearance.
pub const DARK: &str = "base16-ocean.dark";
pub const LIGHT: &str = "InspiredGitHub";

struct Assets {
    syntaxes: SyntaxSet,
    themes: ThemeSet,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| Assets { syntaxes: SyntaxSet::load_defaults_newlines(), themes: ThemeSet::load_defaults() })
}

/// Whether the syntax and theme sets have been loaded in this process.
pub fn loaded() -> bool {
    ASSETS.get().is_some()
}

/// The theme for `scheme`, or the one named by `custom` when it exists.
fn theme(scheme: Scheme, custom: Option<&str>) -> &'static Theme {
    let themes = &assets().themes.themes;
    let default = match scheme {
        Scheme::Dark => DARK,
        Scheme::Light => LIGHT,
    };
    custom.and_then(|name| themes.get(name)).unwrap_or(&themes[default])
}

/// Whether `name` is one of the bundled themes.
pub fn theme_exists(name: &str) -> bool {
    assets().themes.themes.contains_key(name)
}

/// One coloured run of a line.
pub type Run = (Color, String);

/// A file's highlighting, worked out line by line as far as anyone has looked.
pub struct FileHighlight {
    syntax: &'static SyntaxReference,
    theme: &'static Theme,
    parse: ParseState,
    state: HighlightState,
    done: Vec<Vec<Run>>,
}

impl FileHighlight {
    /// Highlighting for `path`, whose first line is `first`; `None` for plain text.
    pub fn new(path: &Path, first: &str, scheme: Scheme, custom: Option<&str>) -> Option<Self> {
        let ss = &assets().syntaxes;
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let syntax = ss
            .find_syntax_by_extension(&ext)
            .or_else(|| ss.find_syntax_by_extension(&name))
            .or_else(|| ss.find_syntax_by_first_line(first))
            .filter(|s| s.name != "Plain Text")?;
        let theme = theme(scheme, custom);
        let state = HighlightState::new(&Highlighter::new(theme), ScopeStack::new());
        Some(FileHighlight { syntax, theme, parse: ParseState::new(syntax), state, done: Vec::new() })
    }

    /// The runs of line `i` of `lines`, highlighting every line before it first if needed.
    pub fn line(&mut self, lines: &[String], i: usize) -> Option<&[Run]> {
        let ss = &assets().syntaxes;
        let highlighter = Highlighter::new(self.theme);
        while self.done.len() <= i && self.done.len() < lines.len() {
            let text = format!("{}\n", lines[self.done.len()]);
            let runs = match self.parse.parse_line(&text, ss) {
                Ok(ops) => HighlightIterator::new(&mut self.state, &ops, &text, &highlighter)
                    .map(|(style, s)| {
                        let c = style.foreground;
                        (Color::Rgb(c.r, c.g, c.b), s.trim_end_matches('\n').to_string())
                    })
                    .filter(|(_, s)| !s.is_empty())
                    .collect(),
                // A grammar that fails stays plain from here on.
                Err(_) => vec![(Color::Reset, lines[self.done.len()].clone())],
            };
            self.done.push(runs);
        }
        self.done.get(i).map(Vec::as_slice)
    }

    pub fn syntax_name(&self) -> &str {
        &self.syntax.name
    }
}

/// The runs of every line of a code block in language `lang` (a fence tag such as `rust` or
/// `py`); `None` for an unknown or missing language.
pub fn highlight_block(lang: &str, lines: &[String], scheme: Scheme, custom: Option<&str>) -> Option<Vec<Vec<Run>>> {
    if lang.is_empty() {
        return None;
    }
    let syntax = assets().syntaxes.find_syntax_by_token(lang)?;
    let theme = theme(scheme, custom);
    let state = HighlightState::new(&Highlighter::new(theme), ScopeStack::new());
    let mut h = FileHighlight { syntax, theme, parse: ParseState::new(syntax), state, done: Vec::new() };
    if !lines.is_empty() {
        h.line(lines, lines.len() - 1);
    }
    Some(h.done)
}

