//! What the tree remembers between runs: a small JSON file in the XDG state directory.
//! The baseline and the changes view are deliberately not in it: a new tree starts on HEAD,
//! showing everything.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The tree's share of its Rex tab, once it has been resized.
    pub width: Option<f64>,
    pub line_counts: bool,
    pub ignored: bool,
}

impl Default for State {
    fn default() -> Self {
        State { width: None, line_counts: true, ignored: false }
    }
}

/// `$XDG_STATE_HOME/twig/state.json`, else `~/.local/state/twig/state.json`.
pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(base.join("twig").join("state.json"))
}

/// A width twig will use: a share of the tab between 5% and 95%.
pub fn valid_width(w: f64) -> Option<f64> {
    (w.is_finite() && (0.05..=0.95).contains(&w)).then_some(w)
}

/// The state saved at `path`; defaults for anything missing, unreadable or nonsensical.
pub fn load(path: &Path) -> State {
    let d = State::default();
    let Ok(text) = std::fs::read_to_string(path) else { return d };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return d };
    State {
        width: v["width"].as_f64().and_then(valid_width),
        line_counts: v["line_counts"].as_bool().unwrap_or(d.line_counts),
        ignored: v["ignored"].as_bool().unwrap_or(d.ignored),
    }
}

/// Saves `state` at `path`, whole: written beside it, then renamed over it.
pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::json!({ "width": state.width, "line_counts": state.line_counts, "ignored": state.ignored });
    let tmp = path.with_extension(format!("json.{}", std::process::id()));
    std::fs::write(&tmp, format!("{json:#}\n"))?;
    std::fs::rename(&tmp, path)
}
