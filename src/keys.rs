//! Named actions for the tree and the viewer, their default keys, and `keys.conf`, which
//! rebinds them in frex's format: `[tree]` / `[viewer]` sections of `action = key key ...`.

use std::collections::HashMap;
use std::path::PathBuf;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Tree,
    Viewer,
}

/// `(action, default keys, description)`, with frex's names wherever twig has the same action.
pub const TREE: &[(&str, &str, &str)] = &[
    ("down", "j down", "move down"),
    ("up", "k up", "move up"),
    ("page_down", "pgdn ctrl+d", "half a page down"),
    ("page_up", "pgup ctrl+u", "half a page up"),
    ("top", "g home", "first row"),
    ("bottom", "G end", "last row"),
    ("expand", "l right", "open folder, or move down"),
    ("collapse", "h left", "close folder, or move up"),
    ("open", "enter", "open in the viewer"),
    ("peek", "o space", "open in the viewer, stay here"),
    ("edit", "e", "edit in the viewer"),
    ("diff", "d", "diff in the viewer"),
    ("find", "/ ctrl+p", "go to file (name:42 for a line)"),
    ("changes", "c", "changed files only"),
    ("branch", "b", "compare with the base branch / with HEAD"),
    ("ignored", "i", "show / hide ignored files"),
    ("line_counts", "n", "show / hide +/- line counts"),
    ("send_path", "a", "type the path into the followed terminal"),
    ("copy_path", "y", "copy the relative path"),
    ("copy_absolute", "Y", "copy the absolute path"),
    ("file_manager", "R", "show in the file manager"),
    ("open_app", "O", "open with the default app"),
    ("follow", "f", "follow the terminal's directory"),
    ("root_up", "u", "root one level up"),
    ("root_here", "C", "root at the selected folder"),
    ("refresh", "r", "refresh"),
    ("help", "?", "this help"),
    ("quit", "q", "close the tree"),
];

pub const VIEWER: &[(&str, &str, &str)] = &[
    ("down", "j down", "line down"),
    ("up", "k up", "line up"),
    ("page_down", "space f pgdn", "page down"),
    ("page_up", "b pgup", "page up"),
    ("half_down", "ctrl+d", "half a page down"),
    ("half_up", "ctrl+u", "half a page up"),
    ("top", "g home", "top"),
    ("bottom", "G end", "bottom"),
    ("next_tab", "] tab l ctrl+pgdn", "next tab (1-9 jump)"),
    ("prev_tab", "[ shift+tab h ctrl+pgup", "previous tab"),
    ("close", "x q", "close the tab"),
    ("diff", "d", "diff / file"),
    ("markdown", "m", "Markdown preview / source"),
    ("wrap", "w", "wrap long lines"),
    ("find", "/ ctrl+f cmd+f", "find"),
    ("find_next", "n", "next match"),
    ("find_prev", "N", "previous match"),
    ("external_edit", "e E", "edit in $EDITOR"),
    ("open_app", "O o", "open in the default app"),
    ("reload", "r", "reload"),
    ("back", "esc", "back to the file tree"),
    ("help", "? f1", "this help"),
    ("quit", "Q ctrl+c", "close the viewer"),
];

const NAMED: &[&str] = &[
    "space",
    "enter",
    "tab",
    "shift+tab",
    "esc",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pgup",
    "pgdn",
];

fn table(pane: Pane) -> &'static [(&'static str, &'static str, &'static str)] {
    match pane {
        Pane::Tree => TREE,
        Pane::Viewer => VIEWER,
    }
}

/// The file `keys.conf` is read from: `$XDG_CONFIG_HOME/twig/`, else `~/.config/twig/`.
pub fn conf_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("twig").join("keys.conf"))
}

/// A key written as in `keys.conf`, normalised: `G`, `ctrl+d`, `shift+tab`, `cmd+f`, `f1`.
/// `None` for something that isn't a key.
pub fn normalize(key: &str) -> Option<String> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c != '#').then(|| c.to_string());
    }
    let lower = key.to_ascii_lowercase();
    if NAMED.contains(&lower.as_str()) {
        return Some(lower);
    }
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=12).contains(&n)
    {
        return Some(lower);
    }
    // shift+g is G.
    if let Some(rest) = lower.strip_prefix("shift+") {
        let mut r = rest.chars();
        if let (Some(c), None) = (r.next(), r.next())
            && c.is_ascii_alphabetic()
        {
            return Some(c.to_ascii_uppercase().to_string());
        }
    }
    for prefix in ["ctrl+", "alt+", "cmd+"] {
        if let Some(rest) = key.get(prefix.len()..).filter(|_| lower.starts_with(prefix)) {
            let inner = if rest.chars().count() == 1 { Some(rest.to_ascii_lowercase()) } else { normalize(rest) };
            return inner.filter(|k| k != "#").map(|k| format!("{prefix}{k}"));
        }
    }
    None
}

/// The name of a key press as `keys.conf` writes it.
pub fn name_of(key: &KeyEvent) -> Option<String> {
    let m = key.modifiers;
    let base = match key.code {
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => return Some("shift+tab".into()),
        KeyCode::Esc => "esc".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pgup".into(),
        KeyCode::PageDown => "pgdn".into(),
        KeyCode::F(n) => format!("f{n}"),
        _ => return None,
    };
    let single = base.chars().count() == 1;
    if m.contains(KeyModifiers::SHIFT) && base == "tab" {
        return Some("shift+tab".into());
    }
    for (flag, prefix) in [(KeyModifiers::CONTROL, "ctrl+"), (KeyModifiers::ALT, "alt+"), (KeyModifiers::SUPER, "cmd+")]
    {
        if m.contains(flag) {
            let inner = if single { base.to_lowercase() } else { base };
            return Some(format!("{prefix}{inner}"));
        }
    }
    Some(base)
}

/// Which action each key runs in one pane.
#[derive(Clone, Debug)]
pub struct Keymap {
    pane: Pane,
    keys: HashMap<String, &'static str>,
}

impl Keymap {
    pub fn defaults(pane: Pane) -> Self {
        Self::parse(pane, "").0
    }

    /// The defaults with `conf`'s `[tree]` or `[viewer]` lines applied, and what was wrong
    /// with it. A line replaces its action's keys; a key it takes leaves every other action;
    /// `none` unbinds.
    pub fn parse(pane: Pane, conf: &str) -> (Self, Vec<String>) {
        let mut bound: Vec<(&'static str, Vec<String>)> =
            table(pane).iter().map(|(a, d, _)| (*a, d.split_whitespace().filter_map(normalize).collect())).collect();
        let mut errors = Vec::new();
        let mut section: Option<Pane> = None;
        for (n, raw) in conf.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = match name.trim() {
                    "tree" => Some(Pane::Tree),
                    "viewer" => Some(Pane::Viewer),
                    other => {
                        errors.push(format!("keys.conf:{}: unknown section [{other}]", n + 1));
                        None
                    }
                };
                continue;
            }
            if section != Some(pane) {
                continue;
            }
            let Some((action, keys)) = line.split_once('=') else {
                errors.push(format!("keys.conf:{}: expected action = keys", n + 1));
                continue;
            };
            let action = action.trim();
            let Some(i) = bound.iter().position(|(a, _)| *a == action) else {
                errors.push(format!("keys.conf:{}: unknown action {action}", n + 1));
                continue;
            };
            let mut new = Vec::new();
            for k in keys.split_whitespace() {
                if k.eq_ignore_ascii_case("none") {
                    continue;
                }
                match normalize(k) {
                    Some(k) => new.push(k),
                    None => errors.push(format!("keys.conf:{}: unknown key {k}", n + 1)),
                }
            }
            for (j, (_, keys)) in bound.iter_mut().enumerate() {
                if j != i {
                    keys.retain(|k| !new.contains(k));
                }
            }
            bound[i].1 = new;
        }
        let keys = bound.iter().flat_map(|(a, ks)| ks.iter().map(move |k| (k.clone(), *a))).collect();
        (Keymap { pane, keys }, errors)
    }

    /// The action `key` runs, if any.
    pub fn action(&self, key: &KeyEvent) -> Option<&'static str> {
        let name = name_of(key)?;
        self.keys.get(&name).copied().or_else(|| {
            // A shifted letter may come without SHIFT set, or a capital with it; both mean the capital.
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some(ch), None) if ch.is_alphabetic() => self.keys.get(&ch.to_string()).copied(),
                _ => None,
            }
        })
    }

    /// Every action with its current keys and description, in the table's order.
    pub fn bindings(&self) -> Vec<(&'static str, Vec<String>, &'static str)> {
        table(self.pane)
            .iter()
            .map(|(a, d, desc)| {
                let mut keys: Vec<String> =
                    self.keys.iter().filter(|(_, act)| *act == a).map(|(k, _)| k.clone()).collect();
                // Defaults first, in their order; then anything added.
                let order: Vec<String> = d.split_whitespace().filter_map(normalize).collect();
                keys.sort_by_key(|k| order.iter().position(|o| o == k).unwrap_or(usize::MAX));
                (*a, keys, *desc)
            })
            .collect()
    }
}

/// A complete `keys.conf` with every action commented out at its defaults: `twig keys`.
pub fn template() -> String {
    let mut out = String::from(
        "# twig keys.conf: uncomment a line to change that action's keys.\n\
         # Actions you leave alone keep their defaults. Several keys are separated by spaces;\n\
         # a key given to one action is taken from any other, and `none` unbinds an action.\n\
         # Keys: a single character (case matters), space enter tab shift+tab esc backspace delete\n\
         # up down left right home end pgup pgdn f1-f12, and ctrl+, alt+ or cmd+ before any of them.\n\
         # Changes apply within a couple of seconds; mistakes show in the pane's status line.\n\n",
    );
    for (pane, name) in [(Pane::Tree, "tree"), (Pane::Viewer, "viewer")] {
        let t = table(pane);
        let width = t.iter().map(|(a, _, _)| a.len()).max().unwrap_or(0);
        out.push_str(&format!("[{name}]\n"));
        for (a, d, desc) in t {
            out.push_str(&format!("# {a:<width$} = {d:<22} # {desc}\n"));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names() {
        assert_eq!(normalize("G"), Some("G".into()));
        assert_eq!(normalize("shift+g"), Some("G".into()));
        assert_eq!(normalize("Ctrl+D"), Some("ctrl+d".into()));
        assert_eq!(normalize("PgDn"), Some("pgdn".into()));
        assert_eq!(normalize("f12"), Some("f12".into()));
        assert_eq!(normalize("cmd+shift+tab"), Some("cmd+shift+tab".into()));
        assert_eq!(normalize("alt+x"), Some("alt+x".into()));
        assert_eq!(normalize("#"), None);
        assert_eq!(normalize("ctrl+"), None);
        assert_eq!(normalize("f13"), None);
        assert_eq!(normalize("hyper+x"), None);
    }

    #[test]
    fn key_events_are_named_as_in_the_file() {
        let k = |code, m| name_of(&KeyEvent::new(code, m));
        assert_eq!(k(KeyCode::Char('d'), KeyModifiers::CONTROL), Some("ctrl+d".into()));
        assert_eq!(k(KeyCode::Char('G'), KeyModifiers::SHIFT), Some("G".into()));
        assert_eq!(k(KeyCode::Char('f'), KeyModifiers::SUPER), Some("cmd+f".into()));
        assert_eq!(k(KeyCode::Char(' '), KeyModifiers::NONE), Some("space".into()));
        assert_eq!(k(KeyCode::BackTab, KeyModifiers::SHIFT), Some("shift+tab".into()));
        assert_eq!(k(KeyCode::PageDown, KeyModifiers::CONTROL), Some("ctrl+pgdn".into()));
    }

    #[test]
    fn every_default_key_is_a_valid_key_name() {
        for t in [TREE, VIEWER] {
            for (a, d, _) in t {
                for k in d.split_whitespace() {
                    assert!(normalize(k).is_some(), "{a}: {k}");
                }
            }
        }
    }
}
