//! The viewer pane: a read-only, tabbed file viewer fed with messages and drawn with ratatui.

use std::io::Read;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::env::Env;
use crate::git::LineMark;
use crate::highlight::FileHighlight;
use crate::input::Scheme;
use crate::protocol::{BaseRef, Request};
use crate::tree::printable;

/// Text files are shown up to this size, then cut with a notice.
pub const MAX_TEXT: u64 = 2 * 1024 * 1024;

/// Something that happened, fed to the viewer.
#[derive(Debug)]
pub enum Msg {
    Request(Request),
    Input(Event),
    /// These paths changed on disk.
    FsChanged(Vec<PathBuf>),
    /// The terminal's colour scheme, reported at start and whenever it changes.
    Scheme(Scheme),
}

/// Work the viewer asks its runtime to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// Watch these folders (not recursively) instead of the previous ones.
    Watch(Vec<PathBuf>),
    /// Move focus to the tree in this Rex tab.
    FocusTree,
    OpenDefault(PathBuf),
}

/// What a viewer tab shows.
enum Body {
    Text { lines: Vec<String>, truncated: bool },
    Binary { size: u64 },
    Unreadable(String),
}

struct Tab {
    path: PathBuf,
    body: Body,
    /// Gutter marks against the baseline, by line.
    marks: Vec<Option<LineMark>>,
    /// Highlighting, worked out as far as it has been looked at; `None` for plain text.
    highlight: Option<FileHighlight>,
    /// The first line shown.
    scroll: usize,
    /// The line asked for when the file was opened, highlighted in the gutter.
    mark: Option<usize>,
    /// Whether the diff against the baseline is shown instead of the contents (`d`).
    diff_mode: bool,
    /// The diff from its first hunk, worked out while in diff mode; `Err` says why there is none.
    diff: Option<Result<Vec<String>, String>>,
    /// The scroll position of whichever of contents and diff isn't shown.
    other_scroll: usize,
}

impl Tab {
    fn load(path: PathBuf) -> Self {
        Tab {
            body: read_body(&path),
            path,
            marks: Vec::new(),
            highlight: None,
            scroll: 0,
            mark: None,
            diff_mode: false,
            diff: None,
            other_scroll: 0,
        }
    }

    /// How many lines the file has.
    fn content_len(&self) -> usize {
        match &self.body {
            Body::Text { lines, .. } => lines.len(),
            _ => 0,
        }
    }

    /// How many lines there are to scroll through in what is shown.
    fn line_count(&self) -> usize {
        match (&self.diff, self.diff_mode) {
            (Some(Ok(lines)), true) => lines.len(),
            (_, true) => 0,
            (_, false) => self.content_len(),
        }
    }

    fn name(&self) -> String {
        self.path.file_name().map_or_else(|| self.path.to_string_lossy(), |n| n.to_string_lossy()).into_owned()
    }
}

fn read_body(path: &Path) -> Body {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Body::Unreadable("deleted".into()),
        Err(e) => return Body::Unreadable(e.to_string()),
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    if let Err(e) = file.take(MAX_TEXT + 1).read_to_end(&mut bytes) {
        return Body::Unreadable(e.to_string());
    }
    // Git's test: a NUL near the start means binary.
    if bytes[..bytes.len().min(8000)].contains(&0) {
        return Body::Binary { size };
    }
    let truncated = bytes.len() as u64 > MAX_TEXT;
    if truncated {
        let cut = bytes[..MAX_TEXT as usize].iter().rposition(|&b| b == b'\n').map_or(MAX_TEXT as usize, |i| i + 1);
        bytes.truncate(cut);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).replace('\t', "    ")).collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    Body::Text { lines, truncated }
}

/// `size` in bytes as people say it: `812 B`, `14.2 KB`, `3.0 MB`.
pub fn human_size(size: u64) -> String {
    match size {
        s if s < 1024 => format!("{s} B"),
        s if s < 1024 * 1024 => format!("{:.1} KB", s as f64 / 1024.0),
        s if s < 1024 * 1024 * 1024 => format!("{:.1} MB", s as f64 / (1024.0 * 1024.0)),
        s => format!("{:.1} GB", s as f64 / (1024.0 * 1024.0 * 1024.0)),
    }
}

pub struct ViewerApp {
    env: Env,
    /// The baseline gutter marks and diffs are measured against; HEAD when `None`.
    base: Option<BaseRef>,
    scheme: Scheme,
    /// A theme named with `--theme`, used for both schemes.
    theme: Option<String>,
    tabs: Vec<Tab>,
    active: usize,
    /// How many content lines fit, as of the last draw.
    height: usize,
    /// Where each viewer tab's label sits on the strip, as of the last draw: `(from, to, tab)`.
    strip: Vec<(u16, u16, usize)>,
    /// The folders being watched.
    watched: Vec<PathBuf>,
    effects: Vec<Effect>,
    quit: bool,
}

impl ViewerApp {
    pub fn new(env: &Env) -> Self {
        ViewerApp {
            env: env.clone(),
            base: None,
            scheme: Scheme::Dark,
            theme: None,
            tabs: Vec::new(),
            active: 0,
            height: 0,
            strip: Vec::new(),
            watched: Vec::new(),
            effects: Vec::new(),
            quit: false,
        }
    }

    /// Uses the bundled theme `name` whatever the scheme.
    pub fn with_theme(mut self, name: Option<String>) -> Self {
        self.theme = name;
        self
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Request(Request::Open { path, line, diff, base }) => {
                self.set_base(base);
                self.open(path, line);
                if self.tabs[self.active].diff_mode != diff {
                    self.toggle_diff();
                }
            }
            Msg::Request(Request::Baseline { base }) => self.set_base(base),
            Msg::Scheme(scheme) if scheme != self.scheme => {
                self.scheme = scheme;
                for tab in &mut self.tabs {
                    tab.highlight = None; // highlighted again with the new theme when drawn
                }
            }
            Msg::Scheme(_) => {}
            Msg::Input(Event::Key(key)) if key.kind != KeyEventKind::Release => self.key(key),
            Msg::Input(Event::Mouse(mouse)) => self.mouse(mouse),
            Msg::Input(_) => {}
            Msg::FsChanged(paths) => self.reload(&paths),
        }
    }

    fn open(&mut self, path: PathBuf, line: Option<u32>) {
        match self.tabs.iter().position(|t| t.path == path) {
            Some(i) => self.active = i,
            None => {
                let mut tab = Tab::load(path);
                tab.marks = self.marks_for(&tab);
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                self.watch();
            }
        }
        if let Some(line) = line.filter(|&l| l > 0) {
            let height = self.height;
            let tab = &mut self.tabs[self.active];
            let target = (line as usize - 1).min(tab.line_count().saturating_sub(1));
            tab.mark = Some(target);
            // The line a third of the way down, so the lines before it show too.
            tab.scroll = target.saturating_sub(height / 3);
            self.clamp();
        }
    }

    /// Measures every open file against `base` (HEAD when `None`) from now on.
    fn set_base(&mut self, base: Option<BaseRef>) {
        if base == self.base {
            return;
        }
        self.base = base;
        for i in 0..self.tabs.len() {
            self.remeasure(i);
        }
    }

    /// Works out viewer tab `i`'s gutter marks again, and its diff if it is showing one.
    fn remeasure(&mut self, i: usize) {
        self.tabs[i].marks = self.marks_for(&self.tabs[i]);
        let diff = self.tabs[i].diff_mode.then(|| crate::git::file_diff(&self.tabs[i].path, self.base_commit(), &self.env));
        let height = self.height_for(true);
        let tab = &mut self.tabs[i];
        tab.diff = diff;
        if tab.diff_mode {
            tab.scroll = tab.scroll.min(tab.line_count().saturating_sub(height));
        }
    }

    fn base_commit(&self) -> Option<&str> {
        self.base.as_ref().map(|b| b.commit.as_str())
    }

    /// What the baseline is called in titles and messages.
    fn base_name(&self) -> String {
        self.base.as_ref().map_or_else(|| "HEAD".to_string(), |b| b.name.clone())
    }

    /// How many lines fit for contents, or for a diff, which has a title line.
    fn height_for(&self, diff: bool) -> usize {
        self.height.saturating_sub(usize::from(diff))
    }

    /// Switches the active viewer tab between its contents and its diff.
    fn toggle_diff(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        tab.diff_mode = !tab.diff_mode;
        std::mem::swap(&mut tab.scroll, &mut tab.other_scroll);
        let i = self.active;
        self.remeasure(i);
    }

    fn marks_for(&self, tab: &Tab) -> Vec<Option<LineMark>> {
        if !matches!(tab.body, Body::Text { .. }) {
            return Vec::new();
        }
        let mut marks = vec![None; tab.content_len()];
        for (i, m) in crate::git::line_marks(&tab.path, self.base_commit(), &self.env) {
            if let Some(slot) = marks.get_mut(i) {
                *slot = Some(m);
            }
        }
        marks
    }

    /// Asks to watch exactly the folders holding open files.
    fn watch(&mut self) {
        let mut dirs: Vec<PathBuf> = self.tabs.iter().filter_map(|t| t.path.parent().map(Path::to_path_buf)).collect();
        dirs.sort();
        dirs.dedup();
        if dirs != self.watched {
            self.watched = dirs.clone();
            self.effects.push(Effect::Watch(dirs));
        }
    }

    fn reload(&mut self, paths: &[PathBuf]) {
        let height = self.height;
        for i in 0..self.tabs.len() {
            if !paths.contains(&self.tabs[i].path) {
                continue;
            }
            let tab = &mut self.tabs[i];
            tab.body = read_body(&tab.path);
            tab.highlight = None;
            tab.scroll = tab.scroll.min(tab.line_count().saturating_sub(height));
            self.remeasure(i);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = self.height.max(1) as isize;
        let half = (self.height / 2).max(1) as isize;
        match key.code {
            KeyCode::Char('Q') => self.quit = true,
            KeyCode::Esc => self.effects.push(Effect::FocusTree),
            KeyCode::Char('d') if ctrl => self.scroll_by(half),
            KeyCode::Char('u') if ctrl => self.scroll_by(-half),
            KeyCode::Char('j') | KeyCode::Down => self.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_by(-1),
            KeyCode::Char(' ') | KeyCode::PageDown => self.scroll_by(page),
            KeyCode::Char('b') | KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Char('g') | KeyCode::Home => self.scroll_by(isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.scroll_by(isize::MAX / 2),
            KeyCode::Char(']') | KeyCode::Tab => self.switch_by(1),
            KeyCode::Char('[') | KeyCode::BackTab => self.switch_by(-1),
            KeyCode::Char(c @ '1'..='9') => {
                let i = c as usize - '1' as usize;
                if i < self.tabs.len() {
                    self.active = i;
                }
            }
            KeyCode::Char('x') => self.close_tab(),
            KeyCode::Char('d') => self.toggle_diff(),
            KeyCode::Char('O') => {
                if let Some(tab) = self.tabs.get(self.active) {
                    self.effects.push(Effect::OpenDefault(tab.path.clone()));
                }
            }
            _ => {}
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if mouse.row == 0 => {
                if let Some(&(_, _, i)) = self.strip.iter().find(|(from, to, _)| (*from..*to).contains(&mouse.column)) {
                    self.active = i;
                }
            }
            MouseEventKind::ScrollDown => self.scroll_by(3),
            MouseEventKind::ScrollUp => self.scroll_by(-3),
            _ => {}
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.scroll = tab.scroll.saturating_add_signed(delta);
        }
        self.clamp();
    }

    /// Keeps the active viewer tab from scrolling past its last screenful.
    fn clamp(&mut self) {
        let diff = self.tabs.get(self.active).is_some_and(|t| t.diff_mode);
        let height = self.height_for(diff);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.scroll = tab.scroll.min(tab.line_count().saturating_sub(height));
        }
    }

    fn switch_by(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n > 0 {
            self.active = (self.active as isize + delta).rem_euclid(n) as usize;
        }
    }

    fn close_tab(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        self.tabs.remove(self.active);
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.watch();
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let width = area.width as usize;
        let mut lines = vec![self.strip_line()];
        // Known even with nothing to scroll, so the first file opened at a line lands right.
        self.height = (area.height as usize).saturating_sub(1);
        let (scheme, theme, base_name) = (self.scheme, self.theme.clone(), self.base_name());
        let Some(tab) = self.tabs.get_mut(self.active) else {
            lines.push(Line::styled("no file open", Style::new().fg(Color::DarkGray)));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        };
        let dim = Style::new().fg(Color::DarkGray);
        if tab.diff_mode {
            lines.push(Line::styled(format!("Diff vs {}", printable(&base_name)), Style::new().add_modifier(Modifier::BOLD)));
            let height = self.height.saturating_sub(1);
            match &tab.diff {
                Some(Ok(diff)) if diff.is_empty() => {
                    lines.push(Line::styled(format!("no differences against {}", printable(&base_name)), dim));
                }
                Some(Ok(diff)) => {
                    for l in diff.iter().skip(tab.scroll).take(height) {
                        lines.push(diff_line(l, width, scheme));
                    }
                }
                Some(Err(why)) => lines.push(Line::styled(format!("can't diff {}: {}", printable(&tab.name()), printable(why)), dim)),
                None => {}
            }
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        match &tab.body {
            Body::Text { lines: text, truncated } => {
                self.height -= usize::from(*truncated).min(self.height);
                let digits = text.len().max(1).to_string().len();
                // Huge files are shown plain; the rest get highlighting from the first draw on.
                if !*truncated && tab.highlight.is_none() {
                    tab.highlight = FileHighlight::new(&tab.path, text.first().map_or("", String::as_str), scheme, theme.as_deref());
                }
                for i in (tab.scroll..text.len()).take(self.height) {
                    let number = if tab.mark == Some(i) { Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { dim };
                    let gutter = match tab.marks.get(i).copied().flatten() {
                        Some(LineMark::Added) => Span::styled("▎", Style::new().fg(Color::Green)),
                        Some(LineMark::Modified) => Span::styled("▎", Style::new().fg(Color::Blue)),
                        Some(LineMark::DeletedAfter) => Span::styled("▁", Style::new().fg(Color::Red)),
                        None => Span::raw(" "),
                    };
                    let mut spans = vec![Span::styled(format!("{:>digits$}", i + 1), number), gutter];
                    let mut room = width.saturating_sub(digits + 1);
                    let runs: Vec<(Color, String)> = match tab.highlight.as_mut().and_then(|h| h.line(text, i)) {
                        Some(runs) => runs.to_vec(),
                        None => vec![(Color::Reset, text[i].clone())],
                    };
                    for (colour, run) in runs {
                        if room == 0 {
                            break;
                        }
                        let shown: String = printable(&run).chars().take(room).collect();
                        room -= shown.chars().count();
                        spans.push(Span::styled(shown, Style::new().fg(colour)));
                    }
                    lines.push(Line::from(spans));
                }
                if *truncated {
                    lines.resize(area.height.saturating_sub(1) as usize, Line::default());
                    lines.push(Line::styled(format!("showing the first {}; open it elsewhere to see the rest", human_size(MAX_TEXT)), dim));
                }
            }
            Body::Binary { size } => {
                lines.push(Line::styled(format!("binary file, {} — press O to open", human_size(*size)), dim));
            }
            Body::Unreadable(why) => {
                lines.push(Line::styled(format!("can't show {}: {}", printable(&tab.name()), printable(why)), dim));
            }
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    /// The strip of viewer tabs along the top, remembering where each label is for clicks.
    fn strip_line(&mut self) -> Line<'static> {
        self.strip.clear();
        let mut spans = Vec::new();
        let mut x = 0u16;
        for (i, tab) in self.tabs.iter().enumerate() {
            let label = format!(" {} ", printable(&tab.name()));
            let style = if i == self.active {
                Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::new().fg(Color::DarkGray)
            };
            let w = Span::raw(&label).width() as u16;
            self.strip.push((x, x.saturating_add(w), i));
            x = x.saturating_add(w + 1);
            spans.push(Span::styled(label, style));
            spans.push(Span::raw(" "));
        }
        Line::from(spans)
    }
}

/// One line of a unified diff: added and removed lines on tinted backgrounds across the
/// whole width, hunk headers dim.
fn diff_line(l: &str, width: usize, scheme: Scheme) -> Line<'static> {
    let (added, removed) = match scheme {
        Scheme::Dark => (Color::Rgb(0x1f, 0x3d, 0x2a), Color::Rgb(0x4b, 0x22, 0x27)),
        Scheme::Light => (Color::Rgb(0xda, 0xfb, 0xe1), Color::Rgb(0xff, 0xeb, 0xe9)),
    };
    let style = match l.as_bytes().first() {
        Some(b'+') => Style::new().bg(added),
        Some(b'-') => Style::new().bg(removed),
        Some(b'@') => Style::new().fg(Color::Cyan),
        Some(b'\\') => Style::new().fg(Color::DarkGray),
        _ if l.starts_with("Binary files") => Style::new().fg(Color::DarkGray),
        _ => Style::new(),
    };
    let text: String = printable(&l.replace('\t', "    ")).chars().take(width).collect();
    let pad = width.saturating_sub(Span::raw(&text).width());
    Line::from(vec![Span::styled(text, style), Span::styled(" ".repeat(pad), style)])
}

