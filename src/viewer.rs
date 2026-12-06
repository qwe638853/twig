//! The viewer pane: a read-only, tabbed file viewer fed with messages and drawn with ratatui.

use std::io::Read;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::protocol::Request;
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
    /// The first line shown.
    scroll: usize,
    /// The line asked for when the file was opened, highlighted in the gutter.
    mark: Option<usize>,
}

impl Tab {
    fn load(path: PathBuf) -> Self {
        let body = read_body(&path);
        Tab { path, body, scroll: 0, mark: None }
    }

    fn line_count(&self) -> usize {
        match &self.body {
            Body::Text { lines, .. } => lines.len(),
            _ => 0,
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

#[derive(Default)]
pub struct ViewerApp {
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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Request(Request::Open { path, line }) => self.open(path, line),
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
                self.tabs.push(Tab::load(path));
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
        for tab in self.tabs.iter_mut().filter(|t| paths.contains(&t.path)) {
            tab.body = read_body(&tab.path);
            let max = tab.line_count().saturating_sub(height);
            tab.scroll = tab.scroll.min(max);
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
        let height = self.height;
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
        let Some(tab) = self.tabs.get(self.active) else {
            lines.push(Line::styled("no file open", Style::new().fg(Color::DarkGray)));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        };
        let dim = Style::new().fg(Color::DarkGray);
        match &tab.body {
            Body::Text { lines: text, truncated } => {
                self.height -= usize::from(*truncated).min(self.height);
                let digits = text.len().max(1).to_string().len();
                for (i, l) in text.iter().enumerate().skip(tab.scroll).take(self.height) {
                    let number = if tab.mark == Some(i) { Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { dim };
                    let shown: String = printable(l).chars().take(width.saturating_sub(digits + 1)).collect();
                    lines.push(Line::from(vec![Span::styled(format!("{:>digits$} ", i + 1), number), Span::raw(shown)]));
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
