//! Go to File: a fuzzy finder over the project's files, drawn over the tree.

use std::path::{Path, PathBuf};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::env::Env;
use crate::git::Snapshot;
use crate::text::printable;
use crate::tree::{count_spans, style_for};

/// Listing stops here, so a huge directory can't stall the finder.
const MAX_FILES: usize = 200_000;

/// What a key press in the finder asks the tree to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Keep the finder open.
    Stay,
    Cancel,
    /// Reveal the file in the tree (Tab).
    Reveal(PathBuf),
    /// Open the file in the viewer, at a line if the query named one, and reveal it (Enter).
    Open(PathBuf, Option<u32>),
}

struct File {
    path: PathBuf,
    /// The path relative to the project root, as shown and matched.
    rel: String,
}

pub struct Finder {
    query: String,
    /// `None` until the listing arrives.
    files: Option<Vec<File>>,
    /// Indices into `files`, best first.
    results: Vec<usize>,
    sel: usize,
    offset: usize,
    matcher: Matcher,
}

impl Default for Finder {
    fn default() -> Self {
        Finder {
            query: String::new(),
            files: None,
            results: Vec::new(),
            sel: 0,
            offset: 0,
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
        }
    }
}

/// The project's files: tracked plus untracked, non-ignored files in a repository, or a
/// gitignore-aware walk outside one. Absolute paths, in no particular order.
pub fn list_files(root: &Path, env: &Env) -> Vec<PathBuf> {
    if crate::git::toplevel(root, env).is_some()
        && let Some(raw) = crate::git::ls_files(root, env)
    {
        return raw
            .split(|&b| b == 0)
            .filter(|r| !r.is_empty())
            .map(|r| root.join(String::from_utf8_lossy(r).as_ref()))
            // Submodules are listed as entries; only files are wanted.
            .filter(|p| !p.is_dir())
            .take(MAX_FILES)
            .collect();
    }
    let mut walk = ignore::WalkBuilder::new(root);
    walk.hidden(false).require_git(false).git_global(env.global_gitignore);
    walk.filter_entry(|e| e.file_name() != ".git");
    walk.build()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
        .map(|e| e.into_path())
        .take(MAX_FILES)
        .collect()
}

/// Splits `path:42` (or `path:42:7`, as compilers print) into the path and the line.
pub fn split_line(query: &str) -> (&str, Option<u32>) {
    let mut rest = query;
    let mut numbers = Vec::new();
    while numbers.len() < 2 {
        let Some((head, tail)) = rest.rsplit_once(':') else { break };
        let Ok(n) = tail.parse::<u32>() else { break };
        numbers.push(n);
        rest = head;
    }
    match numbers.last() {
        Some(&line) if !rest.is_empty() => (rest, Some(line)),
        _ => (query, None),
    }
}

impl Finder {
    /// The files arrived: keep the ones under `root` and rank them.
    pub fn set_files(&mut self, root: &Path, paths: Vec<PathBuf>, git: &Snapshot) {
        let mut files: Vec<File> = paths
            .into_iter()
            .filter_map(|path| {
                let rel = path.strip_prefix(root).ok()?.to_string_lossy().into_owned();
                Some(File { rel, path })
            })
            .collect();
        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        files.dedup_by(|a, b| a.rel == b.rel);
        self.files = Some(files);
        self.rank(git);
    }

    /// Re-sorts the results for the current query, keeping the selection on the same file.
    pub fn rank(&mut self, git: &Snapshot) {
        let keep = self.selected().map(Path::to_path_buf);
        let Some(files) = &self.files else { return };
        let changed = |f: &File| git.files.contains_key(&f.path);
        let (pattern, _) = split_line(&self.query);
        let mut scored: Vec<(u32, bool, usize)> = Vec::new();
        if pattern.trim().is_empty() {
            scored.extend(files.iter().enumerate().map(|(i, f)| (0, changed(f), i)));
        } else {
            let pattern = Pattern::parse(pattern, CaseMatching::Smart, Normalization::Smart);
            let mut buf = Vec::new();
            for (i, f) in files.iter().enumerate() {
                if let Some(score) = pattern.score(Utf32Str::new(&f.rel, &mut buf), &mut self.matcher) {
                    scored.push((score, changed(f), i));
                }
            }
        }
        // Best score first; then changed files; then (for a query) shorter paths; then alphabetical.
        let by_length = !pattern.trim().is_empty();
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.cmp(&a.1))
                .then_with(|| {
                    if by_length { files[a.2].rel.len().cmp(&files[b.2].rel.len()) } else { std::cmp::Ordering::Equal }
                })
                .then_with(|| files[a.2].rel.cmp(&files[b.2].rel))
        });
        self.results = scored.into_iter().map(|(_, _, i)| i).collect();
        self.sel = keep.and_then(|k| self.results.iter().position(|&i| files[i].path == k)).unwrap_or(0);
    }

    fn selected(&self) -> Option<&Path> {
        let files = self.files.as_ref()?;
        self.results.get(self.sel).map(|&i| files[i].path.as_path())
    }

    pub fn key(&mut self, key: KeyEvent, git: &Snapshot) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let edited = match key.code {
            KeyCode::Esc => return Outcome::Cancel,
            KeyCode::Char('c' | 'g') if ctrl => return Outcome::Cancel,
            KeyCode::Enter => {
                let line = split_line(&self.query).1;
                return self.selected().map_or(Outcome::Stay, |p| Outcome::Open(p.to_path_buf(), line));
            }
            KeyCode::Tab => return self.selected().map_or(Outcome::Stay, |p| Outcome::Reveal(p.to_path_buf())),
            KeyCode::Down => self.move_by(1),
            KeyCode::Up => self.move_by(-1),
            KeyCode::Char('n') if ctrl => self.move_by(1),
            KeyCode::Char('p') if ctrl => self.move_by(-1),
            KeyCode::Char('u') if ctrl => {
                self.query.clear();
                true
            }
            KeyCode::Char('w') if ctrl => {
                let kept = self.query.trim_end().rfind(char::is_whitespace).map_or(0, |i| i + 1);
                self.query.truncate(kept);
                true
            }
            KeyCode::Backspace => self.query.pop().is_some(),
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.query.push(c);
                true
            }
            _ => false,
        };
        if edited {
            self.rank(git);
            self.sel = 0; // a new query starts from its best match
            self.offset = 0;
        }
        Outcome::Stay
    }

    /// Moves the selection; never counts as an edit.
    fn move_by(&mut self, delta: isize) -> bool {
        let last = self.results.len().saturating_sub(1);
        self.sel = self.sel.saturating_add_signed(delta).min(last);
        false
    }

    pub fn draw(&mut self, frame: &mut Frame, area: Rect, git: &Snapshot, show_counts: bool, icons: bool) {
        frame.render_widget(Clear, area);
        let width = area.width as usize;
        let prompt = format!("/ {}", printable(&self.query));
        let mut lines =
            vec![Line::from(vec![Span::styled("/ ", Style::new().fg(Color::Cyan)), Span::raw(printable(&self.query))])];
        let height = (area.height as usize).saturating_sub(1);
        if self.sel < self.offset {
            self.offset = self.sel;
        } else if height > 0 && self.sel >= self.offset + height {
            self.offset = self.sel + 1 - height;
        }
        let dim = Style::new().fg(Color::DarkGray);
        match &self.files {
            None => lines.push(Line::styled("listing files…", dim)),
            Some(_) if self.results.is_empty() => lines.push(Line::styled("no matching files", dim)),
            Some(files) => {
                let (pattern, _) = split_line(&self.query);
                let pattern = Pattern::parse(pattern, CaseMatching::Smart, Normalization::Smart);
                let mut buf = Vec::new();
                for (row, &i) in self.results.iter().enumerate().skip(self.offset).take(height) {
                    let f = &files[i];
                    let mut hits = Vec::new();
                    pattern.indices(Utf32Str::new(&f.rel, &mut buf), &mut self.matcher, &mut hits);
                    hits.sort_unstable();
                    let mut line = result_line(f, &hits, git, show_counts, icons, width);
                    if row == self.sel {
                        line = line.style(Style::new().add_modifier(Modifier::REVERSED));
                    }
                    lines.push(line);
                }
            }
        }
        frame.render_widget(Paragraph::new(lines), area);
        let x = Span::raw(prompt).width().min(width.saturating_sub(1)) as u16;
        frame.set_cursor_position(Position::new(area.x + x, area.y));
    }
}

/// One result: the relative path (folders dim, the name in the tree's colour, matched
/// characters bold and underlined), then the tree's line counts and status letter.
fn result_line(f: &File, hits: &[u32], git: &Snapshot, show_counts: bool, icons: bool, width: usize) -> Line<'static> {
    let status = git.files.get(&f.path);
    let name_style = status.map_or(Style::new(), |s| style_for(s.kind));
    let mark = status.map_or(' ', |s| s.kind.letter());
    let mut counts = match git.counts.get(&f.path) {
        Some(c) if show_counts => count_spans(*c),
        _ => Vec::new(),
    };
    let rel: Vec<char> = printable(&f.rel).chars().collect();
    let name_start = rel.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
    let counts_width: usize = counts.iter().map(Span::width).sum();
    // Room for the path, then a space, the counts and a space, then the letter.
    let icon = icons.then(|| {
        let name: String = rel[name_start..].iter().collect();
        let (glyph, colour) = crate::icons::file(&name);
        Span::styled(format!("{glyph} "), Style::new().fg(colour))
    });
    let room = width.saturating_sub(2 + icon.as_ref().map_or(0, Span::width));
    let rel_width: usize = rel.iter().map(|c| crate::text::char_width(*c)).sum();
    if counts_width > 0 && rel_width + 1 + counts_width + 1 > room {
        counts.clear();
    }
    let right: usize = if counts.is_empty() { 0 } else { counts_width + 1 };
    let fits = room.saturating_sub(right + 1);
    // Cut a long path from the left, keeping the file name.
    // As many characters from the left as it takes for the rest to fit.
    let mut skip = 0;
    let mut shown = rel_width;
    while shown > fits.max(1) && skip < rel.len() {
        shown -= crate::text::char_width(rel[skip]);
        skip += 1;
    }
    let mut spans = vec![Span::raw(" ")];
    spans.extend(icon);
    if skip > 0 {
        spans.push(Span::styled("…", Style::new().fg(Color::DarkGray)));
    }
    for (i, &c) in rel.iter().enumerate().skip(skip + usize::from(skip > 0)) {
        let mut style = if i < name_start { Style::new().fg(Color::DarkGray) } else { name_style };
        if hits.binary_search(&(i as u32)).is_ok() {
            style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        }
        spans.push(Span::styled(c.to_string(), style));
    }
    let used: usize = spans.iter().map(Span::width).sum::<usize>() + right + 1;
    spans.push(Span::raw(" ".repeat(width.saturating_sub(used))));
    if !counts.is_empty() {
        spans.extend(counts);
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(mark.to_string(), name_style.remove_modifier(Modifier::CROSSED_OUT)));
    Line::from(spans)
}
