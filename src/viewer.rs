//! The viewer pane: a read-only, tabbed file viewer fed with messages and drawn with ratatui.

use std::io::Read;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::env::Env;
use crate::git::LineMark;
use crate::highlight::FileHighlight;
use crate::input::Scheme;
use crate::protocol::{BaseRef, Request};
use crate::text::printable;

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
    /// Something for the bottom line, such as why the editor didn't start.
    Notice(String),
    /// The contents of `keys.conf` (empty when there is none), at start and on every change.
    KeysConf(String),
}

/// Work the viewer asks its runtime to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// Watch these folders (not recursively) instead of the previous ones.
    Watch(Vec<PathBuf>),
    /// Move focus to the tree in this Rex tab.
    FocusTree,
    OpenDefault(PathBuf),
    /// Hand the file to the editor at this line (1-based), in this pane, then come back.
    Edit(PathBuf, usize),
}

/// What a viewer tab shows.
enum Body {
    Text {
        lines: Vec<String>,
        truncated: bool,
    },
    Binary {
        size: u64,
    },
    /// An image as PNG, with its size in pixels.
    Image {
        png: Vec<u8>,
        w: u32,
        h: u32,
    },
    /// An image that can't be drawn, and why.
    NoImage(String),
    Unreadable(String),
}

/// Whether a tab's contents or diff (`diff`) has a line too long for `width` columns.
#[derive(Clone, Copy)]
struct CutLines {
    width: usize,
    diff: bool,
    cut: bool,
}

struct Tab {
    path: PathBuf,
    body: Body,
    /// Counts loads, so a reloaded image is drawn again.
    generation: u64,
    /// Gutter marks against the baseline, by line.
    marks: Vec<Option<LineMark>>,
    /// Highlighting, worked out as far as it has been looked at; `None` for plain text.
    highlight: Option<FileHighlight>,
    /// The first line shown.
    scroll: usize,
    /// Rows of a wrapped first line scrolled past with the wheel, as (that line, rows). It
    /// counts only while that line is still the first shown, so anything that moves `scroll`
    /// also lets go of it.
    skip: Option<(usize, usize)>,
    /// The line asked for when the file was opened, highlighted in the gutter.
    mark: Option<usize>,
    /// Whether the diff against the baseline is shown instead of the contents (`d`).
    diff_mode: bool,
    /// The diff from its first hunk, worked out while in diff mode; `Err` says why there is none.
    diff: Option<Result<Vec<String>, String>>,
    /// The scroll position of whichever of contents and diff isn't shown.
    other_scroll: usize,
    /// Whether a Markdown file is shown rendered (`m`), and its rendering for a width:
    /// the drawn lines and their plain text, for search.
    markdown: bool,
    rendered: Option<(usize, Vec<crate::markdown::StyledLine>, Vec<String>)>,
    /// The scroll position of whichever of rendering and source isn't shown.
    other_md_scroll: usize,
    /// Whether any line is too long for the pane unwrapped, as last worked out.
    cut: std::cell::Cell<Option<CutLines>>,
}

impl Tab {
    fn load(path: PathBuf, convert: crate::image::Converter) -> Self {
        let body = read_body(&path, convert);
        let markdown = is_markdown(&path) && matches!(body, Body::Text { truncated: false, .. });
        Tab {
            body,
            generation: 0,
            path,
            markdown,
            rendered: None,
            other_md_scroll: 0,
            marks: Vec::new(),
            highlight: None,
            scroll: 0,
            skip: None,
            mark: None,
            diff_mode: false,
            diff: None,
            other_scroll: 0,
            cut: Default::default(),
        }
    }

    /// Whether any line of the contents or diff shown is too long for `width` columns unwrapped.
    fn has_cut_lines(&self, width: usize) -> bool {
        if let Some(known) = self.cut.get()
            && (known.width, known.diff) == (width, self.diff_mode)
        {
            return known.cut;
        }
        let cut = match (&self.diff, self.diff_mode, &self.body) {
            (Some(Ok(diff)), true, _) => diff.iter().any(|l| crate::text::width(&printable(l)) > width),
            (_, false, Body::Text { lines, .. }) => {
                let room = text_room(width, lines.len());
                lines.iter().any(|l| crate::text::width(&printable(l)) > room)
            }
            _ => false,
        };
        self.cut.set(Some(CutLines { width, diff: self.diff_mode, cut }));
        cut
    }

    /// Whether the rendered Markdown is shown, which is never wrapped or cut with a mark.
    fn shows_rendered(&self) -> bool {
        self.markdown && self.rendered.is_some() && !self.diff_mode
    }

    /// Whether the notice that only the first 2 MB are shown takes the bottom line.
    fn shows_truncated_notice(&self) -> bool {
        matches!(self.body, Body::Text { truncated: true, .. }) && !self.diff_mode
    }

    /// Rows of the first line shown that are scrolled past.
    fn skipped(&self) -> usize {
        self.skip.filter(|&(line, _)| line == self.scroll).map_or(0, |(_, rows)| rows)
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
        match (&self.diff, self.diff_mode, &self.rendered) {
            (Some(Ok(lines)), true, _) => lines.len(),
            (_, true, _) => 0,
            (_, false, Some((_, lines, _))) if self.markdown => lines.len(),
            (_, false, _) => self.content_len(),
        }
    }

    fn name(&self) -> String {
        self.path.file_name().map_or_else(|| self.path.to_string_lossy(), |n| n.to_string_lossy()).into_owned()
    }
}

fn read_body(path: &Path, convert: crate::image::Converter) -> Body {
    if crate::image::is_image(path) {
        return read_image(path, convert);
    }
    let file = match crate::image::open_regular(path) {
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
    let mut lines: Vec<String> = text.split('\n').map(|l| widen_tabs(l.strip_suffix('\r').unwrap_or(l))).collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    Body::Text { lines, truncated }
}

fn read_image(path: &Path, convert: crate::image::Converter) -> Body {
    if !path.exists() {
        return Body::Unreadable("deleted".into());
    }
    let png = match crate::image::read_capped(path) {
        Ok(bytes) if crate::image::png_size(&bytes).is_some() => bytes,
        Ok(_) => match convert(path) {
            Ok(png) => png,
            Err(why) => return Body::NoImage(why),
        },
        Err(why) => return Body::NoImage(why),
    };
    match crate::image::png_size(&png) {
        Some((w, h)) => Body::Image { png, w, h },
        None => Body::NoImage("not a readable image".into()),
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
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
    /// The pane's height, as of the last draw.
    pane_rows: usize,
    /// Where each viewer tab's label sits on the strip, as of the last draw: `(from, to, tab)`.
    strip: Vec<(u16, u16, usize)>,
    /// The folders being watched.
    watched: Vec<PathBuf>,
    effects: Vec<Effect>,
    /// The pane's width as of the last draw.
    width: usize,
    /// Whether long lines wrap (`w`).
    wrap: bool,
    /// The search being typed after `/`.
    prompt: Option<String>,
    /// The last search, and the line of its current match in what is shown.
    search: Option<String>,
    hit: Option<usize>,
    /// A note for the bottom line, until the next key.
    message: Option<String>,
    keymap: crate::keys::Keymap,
    /// What is wrong with `keys.conf`, shown on the bottom line until it is fixed.
    keys_error: Option<String>,
    /// Whether the key help covers the viewer (`?`).
    help: crate::tree::Help,
    /// Turns non-PNG images into PNG.
    convert: crate::image::Converter,
    /// A cell's size in pixels, for fitting images.
    cell_px: (u32, u32),
    /// Kitty graphics bytes to write after the frame is drawn.
    graphics: Vec<u8>,
    /// The image on screen: which load of which file, where, and how big.
    placed: Option<(PathBuf, u64, u16, u16, u16, u16)>,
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
            pane_rows: 0,
            strip: Vec::new(),
            watched: Vec::new(),
            effects: Vec::new(),
            width: 0,
            wrap: false,
            prompt: None,
            search: None,
            hit: None,
            message: None,
            keymap: crate::keys::Keymap::defaults(crate::keys::Pane::Viewer),
            keys_error: None,
            help: crate::tree::Help::default(),
            convert: crate::image::convert_to_png,
            cell_px: (8, 16),
            graphics: Vec::new(),
            placed: None,
            quit: false,
        }
    }

    /// Converts non-PNG images with `convert`.
    pub fn with_converter(mut self, convert: crate::image::Converter) -> Self {
        self.convert = convert;
        self
    }

    /// The terminal's cell size in pixels, for fitting images.
    pub fn set_cell_size(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 {
            self.cell_px = (w, h);
        }
    }

    /// Kitty graphics bytes to write to the terminal now that a frame has been drawn.
    pub fn take_graphics(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.graphics)
    }

    /// Takes the image off the screen (before the editor runs, or on exit); it is drawn
    /// again with the next frame.
    pub fn release_graphics(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.graphics);
        if self.placed.take().is_some() {
            out.extend(crate::image::delete());
        }
        out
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
            Msg::Request(Request::Edit { path, line }) => {
                self.open(path.clone(), line);
                let line = line.map_or_else(|| self.current_line(), |l| l.max(1) as usize);
                self.effects.push(Effect::Edit(path, line));
            }
            Msg::Scheme(scheme) if scheme != self.scheme => {
                self.scheme = scheme;
                for tab in &mut self.tabs {
                    // Highlighted and rendered again with the new theme when drawn.
                    tab.highlight = None;
                    tab.rendered = None;
                }
            }
            Msg::Scheme(_) => {}
            Msg::Notice(text) => self.message = Some(text),
            Msg::KeysConf(conf) => self.keys_conf(&conf),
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
                let mut tab = Tab::load(path, self.convert);
                tab.marks = self.marks_for(&tab);
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                self.watch();
            }
        }
        if let Some(line) = line.filter(|&l| l > 0) {
            let height = self.height();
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
        // Tab characters widened once here, so wrapping, search and drawing all see the same text.
        let diff = self.tabs[i].diff_mode.then(|| {
            crate::git::file_diff(&self.tabs[i].path, self.base_commit(), &self.env)
                .map(|lines| lines.iter().map(|l| widen_tabs(l)).collect())
        });
        let height = self.height_for(true);
        let tab = &mut self.tabs[i];
        tab.diff = diff;
        tab.cut.set(None);
        if i == self.active {
            self.clamp();
        } else if tab.diff_mode {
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
        self.height().saturating_sub(usize::from(diff))
    }

    /// How many content lines fit below the strip, leaving the bottom line to a footer when
    /// one is shown. Worked out from the state, so a footer that comes or goes is counted
    /// before the next draw.
    fn height(&self) -> usize {
        self.pane_rows.saturating_sub(1 + usize::from(self.has_footer()))
    }

    /// Whether the bottom line holds something: the search being typed, a note, the 2 MB
    /// notice, or how to see cut lines.
    fn has_footer(&self) -> bool {
        self.prompt.is_some()
            || self.message.is_some()
            || self.keys_error.is_some()
            || self.tabs.get(self.active).is_some_and(Tab::shows_truncated_notice)
            || self.shows_cut_hint()
    }

    /// Whether the footer says how to see lines cut at the edge: only when nothing else
    /// takes it, wrapping is off, and a line of what is shown is cut.
    fn shows_cut_hint(&self) -> bool {
        self.prompt.is_none()
            && self.message.is_none()
            && self.keys_error.is_none()
            && !self.wrap
            && self.tabs.get(self.active).is_some_and(|tab| {
                !tab.shows_rendered() && !tab.shows_truncated_notice() && tab.has_cut_lines(self.width)
            })
    }

    /// Switches a Markdown file between its rendering and its source.
    fn toggle_markdown(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if !is_markdown(&tab.path) || tab.diff_mode || !matches!(tab.body, Body::Text { truncated: false, .. }) {
            return;
        }
        tab.markdown = !tab.markdown;
        std::mem::swap(&mut tab.scroll, &mut tab.other_md_scroll);
        tab.skip = None;
        self.hit = None;
        self.clamp();
    }

    /// Renders the active Markdown file for the current width, if it is shown rendered and
    /// isn't already.
    fn ensure_rendered(&mut self) {
        let (width, scheme, theme) = (self.width, self.scheme, self.theme.clone());
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if !tab.markdown || tab.diff_mode || width == 0 || tab.rendered.as_ref().is_some_and(|r| r.0 == width) {
            return;
        }
        let Body::Text { lines, .. } = &tab.body else { return };
        let drawn = crate::markdown::render(&lines.join("\n"), width, scheme, theme.as_deref());
        let plain = drawn.iter().map(crate::markdown::plain).collect();
        tab.rendered = Some((width, drawn, plain));
    }

    /// Switches the active viewer tab between its contents and its diff.
    fn toggle_diff(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        tab.diff_mode = !tab.diff_mode;
        std::mem::swap(&mut tab.scroll, &mut tab.other_scroll);
        tab.skip = None;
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
        let height = self.height();
        for i in 0..self.tabs.len() {
            if !paths.contains(&self.tabs[i].path) {
                continue;
            }
            let convert = self.convert;
            let tab = &mut self.tabs[i];
            tab.body = read_body(&tab.path, convert);
            tab.generation += 1;
            tab.cut.set(None);
            tab.highlight = None;
            tab.rendered = None;
            tab.markdown &= matches!(tab.body, Body::Text { truncated: false, .. });
            if i != self.active {
                // The active one is kept in range by `remeasure`, wrapped lines counted.
                tab.scroll = tab.scroll.min(tab.line_count().saturating_sub(height));
            }
            self.remeasure(i);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        self.message = None;
        if self.prompt.is_some() {
            self.prompt_key(key);
            return;
        }
        if self.help.open {
            self.help.key(key);
            return;
        }
        // Fixed: 1-9 jump to a viewer tab.
        if let KeyCode::Char(c @ '1'..='9') = key.code
            && key.modifiers.difference(KeyModifiers::SHIFT).is_empty()
        {
            let i = c as usize - '1' as usize;
            if i < self.tabs.len() {
                self.active = i;
                self.hit = None;
            }
            return;
        }
        let page = self.height().max(1) as isize;
        let half = (self.height() / 2).max(1) as isize;
        let Some(action) = self.keymap.action(&key) else { return };
        match action {
            "down" => self.scroll_by(1),
            "up" => self.scroll_by(-1),
            "page_down" => self.scroll_by(page),
            "page_up" => self.scroll_by(-page),
            "half_down" => self.scroll_by(half),
            "half_up" => self.scroll_by(-half),
            "top" => self.scroll_by(isize::MIN / 2),
            "bottom" => self.scroll_by(isize::MAX / 2),
            "next_tab" => self.switch_by(1),
            "prev_tab" => self.switch_by(-1),
            "close" => self.close_tab(),
            "diff" => self.toggle_diff(),
            "markdown" => self.toggle_markdown(),
            "wrap" => {
                self.wrap = !self.wrap;
                self.clamp();
            }
            "find" => self.prompt = Some(String::new()),
            "find_next" => self.find_next(true),
            "find_prev" => self.find_next(false),
            "external_edit" => {
                if let Some(tab) = self.tabs.get(self.active) {
                    self.effects.push(Effect::Edit(tab.path.clone(), self.current_line()));
                }
            }
            "open_app" => {
                if let Some(tab) = self.tabs.get(self.active) {
                    self.effects.push(Effect::OpenDefault(tab.path.clone()));
                }
            }
            "reload" => {
                if let Some(tab) = self.tabs.get(self.active) {
                    let path = tab.path.clone();
                    self.reload(&[path]);
                }
            }
            "back" => self.effects.push(Effect::FocusTree),
            "help" => self.help.show(),
            "quit" => self.quit = true,
            _ => {}
        }
    }

    /// `keys.conf` was read (or changed): rebind, and say what was wrong with it.
    fn keys_conf(&mut self, conf: &str) {
        let (keymap, errors) = crate::keys::Keymap::parse(crate::keys::Pane::Viewer, conf);
        self.keymap = keymap;
        self.keys_error = errors.first().map(|first| {
            let more = if errors.len() > 1 { format!(" (and {} more)", errors.len() - 1) } else { String::new() };
            format!("{first}{more}")
        });
    }

    /// Typing a search: Enter looks for it from the top line down, Esc gives up.
    fn prompt_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(prompt) = self.prompt.as_mut() else { return };
        match key.code {
            KeyCode::Esc => self.prompt = None,
            KeyCode::Char('c' | 'g') if ctrl => self.prompt = None,
            KeyCode::Char('u') if ctrl => prompt.clear(),
            KeyCode::Backspace => {
                prompt.pop();
            }
            KeyCode::Enter => {
                let query = self.prompt.take().unwrap_or_default();
                if query.is_empty() {
                    return;
                }
                self.search = Some(query);
                let from = self.tabs.get(self.active).map_or(0, |t| t.scroll);
                self.find_from(from, true);
            }
            KeyCode::Char(c) if !ctrl => prompt.push(c),
            _ => {}
        }
    }

    /// The line (1-based) the reader is on: the current match or the line opened at when it
    /// is on screen, else the top line.
    fn current_line(&self) -> usize {
        let Some(tab) = self.tabs.get(self.active) else { return 1 };
        let on_screen = |i: &usize| self.on_screen(*i);
        if tab.markdown && !tab.diff_mode {
            // Rendered lines don't map to the source's; go to the same share of the file.
            let shown = tab.line_count().max(1);
            return tab.scroll * tab.content_len() / shown + 1;
        }
        let at = if tab.diff_mode { None } else { self.hit.filter(on_screen).or(tab.mark.filter(on_screen)) };
        at.unwrap_or(tab.scroll) + 1
    }

    /// What is shown in the active viewer tab, line by line: its contents or its diff.
    fn shown(&self) -> &[String] {
        let Some(tab) = self.tabs.get(self.active) else { return &[] };
        match (&tab.body, &tab.diff, tab.diff_mode, &tab.rendered) {
            (_, Some(Ok(diff)), true, _) => diff,
            (_, _, false, Some((_, _, plain))) if tab.markdown => plain,
            (Body::Text { lines, .. }, _, false, _) => lines,
            _ => &[],
        }
    }

    /// `n` / `N`: the next or previous match after the current one.
    fn find_next(&mut self, forward: bool) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        if self.search.is_none() {
            self.message = Some("no search yet: press / to search".into());
            return;
        }
        let len = self.shown().len().max(1);
        let from = match (self.hit, forward) {
            (Some(h), true) => (h + 1) % len,
            (Some(h), false) => (h + len - 1) % len,
            (None, _) => tab.scroll,
        };
        self.find_from(from, forward);
    }

    /// Moves to the first line from `from` (going on round the end) holding the search.
    fn find_from(&mut self, from: usize, forward: bool) {
        let Some(query) = self.search.clone() else { return };
        let lines = self.shown();
        let n = lines.len();
        let matching: Vec<usize> = (0..n).filter(|&i| !find_in(&lines[i], &query).is_empty()).collect();
        let next = if forward {
            matching.iter().find(|&&i| i >= from).or(matching.first())
        } else {
            matching.iter().rev().find(|&&i| i <= from).or(matching.last())
        };
        let Some(&i) = next else {
            self.hit = None;
            self.message = Some(format!("no match for {query}"));
            return;
        };
        let rank = matching.iter().position(|&m| m == i).unwrap_or(0) + 1;
        self.message = Some(format!("/{query}  {rank} of {}", matching.len()));
        self.hit = Some(i);
        if !self.on_screen(i) {
            let top = self.top_for(i);
            if let Some(tab) = self.tabs.get_mut(self.active) {
                (tab.scroll, tab.skip) = (top, None);
            }
        }
        self.clamp();
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) if mouse.row == 0 => {
                if let Some(&(_, _, i)) = self.strip.iter().find(|(from, to, _)| (*from..*to).contains(&mouse.column)) {
                    self.active = i;
                }
            }
            // One row a step, like `less`: terminals send several steps for a wheel notch and a
            // stream of them for a trackpad, and bigger steps make the text jump.
            MouseEventKind::ScrollDown => self.scroll_rows(1),
            MouseEventKind::ScrollUp => self.scroll_rows(-1),
            _ => {}
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.scroll = tab.scroll.saturating_add_signed(delta);
        }
        self.clamp();
    }

    /// Scrolls by screen rows, through wrapped lines row by row.
    fn scroll_rows(&mut self, delta: isize) {
        self.ensure_rendered();
        if !self.wraps_text() {
            return self.scroll_by(delta);
        }
        let Some(tab) = self.tabs.get(self.active) else { return };
        let count = tab.line_count();
        let lines = self.shown();
        let (mut line, mut row) = (tab.scroll, tab.skipped());
        for _ in 0..delta.unsigned_abs() {
            if delta > 0 && line < count {
                row += 1;
                if row >= self.wrapped_rows(&lines[line], count) {
                    (line, row) = (line + 1, 0);
                }
            } else if delta < 0 && row > 0 {
                row -= 1;
            } else if delta < 0 && line > 0 {
                line -= 1;
                row = self.wrapped_rows(&lines[line], count) - 1;
            }
        }
        let (line, row) = (line, row).min(self.last_top());
        let tab = &mut self.tabs[self.active];
        tab.scroll = line;
        tab.skip = Some((line, row));
    }

    /// Whether the active viewer tab shows its contents wrapped, so a line can take many rows.
    fn wraps_text(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| self.wrap && self.width > 0 && !tab.shows_rendered())
    }

    /// How many rows `line` of the active viewer tab, out of `count`, takes wrapped: a diff line
    /// beside its sign column, a line of the contents beside the gutter.
    fn wrapped_rows(&self, line: &str, count: usize) -> usize {
        let char_width = |c: &char| crate::text::char_width(*c);
        let chars: Vec<char> = line.chars().collect();
        if self.tabs.get(self.active).is_some_and(|t| t.diff_mode) {
            diff_wrap(&chars, self.width, char_width).len()
        } else {
            crate::text::rows(&chars, text_room(self.width, count), char_width).len().max(1)
        }
    }

    /// How many rows line `i` of what is shown takes: more than one only when it wraps.
    fn rows_at(&self, i: usize) -> usize {
        let count = self.tabs.get(self.active).map_or(0, Tab::line_count);
        match self.shown().get(i) {
            Some(line) if self.wraps_text() => self.wrapped_rows(line, count),
            _ => 1,
        }
    }

    /// Whether line `i` of the active viewer tab starts on screen, wrapped rows counted.
    fn on_screen(&self, i: usize) -> bool {
        let Some(tab) = self.tabs.get(self.active) else { return false };
        if i < tab.scroll {
            return false;
        }
        let height = self.height_for(tab.diff_mode).max(1);
        let rows_above = (tab.scroll..i).map(|l| self.rows_at(l)).sum::<usize>().saturating_sub(tab.skipped());
        rows_above < height
    }

    /// The top line that puts line `i` about a third of the way down, wrapped rows counted.
    fn top_for(&self, i: usize) -> usize {
        let third = self.tabs.get(self.active).map_or(0, |t| self.height_for(t.diff_mode) / 3);
        let (mut top, mut rows) = (i, 0);
        while top > 0 && rows + self.rows_at(top - 1) <= third {
            top -= 1;
            rows += self.rows_at(top);
        }
        top
    }

    /// With wrapping, the furthest the top can go, in rows, with the end still on screen:
    /// the first line shown and how many of its rows are scrolled past.
    fn last_top(&self) -> (usize, usize) {
        let Some(tab) = self.tabs.get(self.active) else { return (0, 0) };
        let height = self.height_for(tab.diff_mode);
        let count = tab.line_count();
        let lines = self.shown();
        let mut rows = 0;
        for i in (0..count).rev() {
            rows += self.wrapped_rows(&lines[i], count);
            if rows > height {
                return (i, rows - height);
            }
        }
        (0, 0)
    }

    /// Keeps the active viewer tab from scrolling past its last screenful.
    fn clamp(&mut self) {
        self.ensure_rendered();
        let max = self.max_scroll();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.scroll = tab.scroll.min(max);
        }
    }

    /// The highest top line that still fills the screen; with wrapping, long lines count
    /// for as many rows as they take.
    fn max_scroll(&self) -> usize {
        let Some(tab) = self.tabs.get(self.active) else { return 0 };
        let height = self.height_for(tab.diff_mode);
        let count = tab.line_count();
        if !self.wraps_text() {
            return count.saturating_sub(height);
        }
        let lines = self.shown();
        let mut rows = 0;
        for i in (0..count).rev() {
            rows += self.wrapped_rows(&lines[i], count);
            if rows > height {
                return i + 1;
            }
        }
        0
    }

    fn switch_by(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n > 0 {
            self.active = (self.active as isize + delta).rem_euclid(n) as usize;
            self.hit = None;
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
        self.draw_panes(frame);
        if self.help.open {
            self.help.draw(frame, &self.keymap);
        }
    }

    fn draw_panes(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let width = area.width as usize;
        self.width = width;
        let mut lines = vec![self.strip_line()];
        // The bottom line: the search being typed, else a note, else (later) the 2 MB notice.
        let mut footer = match (&self.prompt, self.message.as_ref().or(self.keys_error.as_ref())) {
            (Some(p), _) => {
                Some(Line::from(vec![Span::styled("/", Style::new().fg(Color::Cyan)), Span::raw(printable(p))]))
            }
            (None, Some(m)) => Some(Line::styled(printable(m), Style::new().fg(Color::DarkGray))),
            (None, None) => None,
        };
        // Else, while lines are cut at the edge, how to see the rest. A huge file's notice comes first.
        if self.shows_cut_hint() {
            footer = Some(Line::styled("long lines cut — w to wrap", Style::new().fg(Color::DarkGray)));
        }
        // Known even with nothing to scroll, so the first file opened at a line lands right.
        self.pane_rows = area.height as usize;
        let (scheme, theme, base_name, wrap) = (self.scheme, self.theme.clone(), self.base_name(), self.wrap);
        self.ensure_rendered();
        let query = self.search.clone();
        let hit = self.hit;
        let height = self.height();
        // An image placed earlier goes when something else is shown.
        // Kitty images sit above text, so the key help takes the image down too.
        let showing_image = !self.help.open
            && self.tabs.get(self.active).is_some_and(|t| !t.diff_mode && matches!(t.body, Body::Image { .. }));
        if !showing_image && self.placed.take().is_some() {
            self.graphics.extend(crate::image::delete());
        }
        let cell_px = self.cell_px;
        let Some(tab) = self.tabs.get_mut(self.active) else {
            lines.push(Line::styled("no file open", Style::new().fg(Color::DarkGray)));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        };
        let dim = Style::new().fg(Color::DarkGray);
        if tab.diff_mode {
            lines.push(Line::styled(
                format!("Diff vs {}", printable(&base_name)),
                Style::new().add_modifier(Modifier::BOLD),
            ));
            let height = height.saturating_sub(1);
            match &tab.diff {
                Some(Ok(diff)) if diff.is_empty() => {
                    lines.push(Line::styled(format!("no differences against {}", printable(&base_name)), dim));
                }
                Some(Ok(diff)) => {
                    let skipped = if wrap { tab.skipped() } else { 0 };
                    let rows = diff.iter().enumerate().skip(tab.scroll).flat_map(|(i, l)| {
                        let hits = query.as_deref().map(|q| find_in(l, q)).unwrap_or_default();
                        let rows = diff_rows(l, width, scheme, &hits, hit == Some(i), wrap);
                        rows.into_iter().skip(if i == tab.scroll { skipped } else { 0 })
                    });
                    lines.extend(rows.take(height));
                }
                Some(Err(why)) => {
                    lines.push(Line::styled(format!("can't diff {}: {}", printable(&tab.name()), printable(why)), dim))
                }
                None => {}
            }
            if let Some(f) = footer {
                lines.resize(area.height.saturating_sub(1) as usize, Line::default());
                lines.push(f);
            }
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        if let (true, Some((_, drawn, plain))) = (tab.markdown, &tab.rendered) {
            for (i, line) in drawn.iter().enumerate().skip(tab.scroll).take(height) {
                // printable again: whatever the renderer missed never reaches the terminal.
                let mut cells: Vec<(Style, char)> = line
                    .iter()
                    .flat_map(|(st, s)| printable(s).chars().map(move |c| (*st, c)).collect::<Vec<_>>())
                    .collect();
                if let Some(q) = &query {
                    overlay_hits(&mut cells, &find_in(&plain[i], q), hit == Some(i));
                }
                cells.truncate(crate::text::fitting(&cells, width, |(_, c)| crate::text::char_width(*c)));
                lines.push(Line::from(group(&cells)));
            }
            if let Some(f) = footer {
                lines.resize(area.height.saturating_sub(1) as usize, Line::default());
                lines.push(f);
            }
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        match &tab.body {
            Body::Text { lines: text, truncated } => {
                let digits = text.len().max(1).to_string().len();
                let room = text_room(width, text.len());
                // Huge files are shown plain; the rest get highlighting from the first draw on.
                if !*truncated && tab.highlight.is_none() {
                    tab.highlight = FileHighlight::new(
                        &tab.path,
                        text.first().map_or("", String::as_str),
                        scheme,
                        theme.as_deref(),
                    );
                }
                let mut rows_left = height;
                let skipped = if wrap { tab.skipped() } else { 0 };
                for i in tab.scroll..text.len() {
                    if rows_left == 0 {
                        break;
                    }
                    let number = if tab.mark == Some(i) {
                        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
                    } else {
                        dim
                    };
                    // Like vim-gitgutter: + added, ~ changed, - lines deleted after this one.
                    let sign =
                        |s: &'static str, c: Color| Span::styled(s, Style::new().fg(c).add_modifier(Modifier::BOLD));
                    let gutter = match tab.marks.get(i).copied().flatten() {
                        Some(LineMark::Added) => sign("+", Color::Green),
                        Some(LineMark::Modified) => sign("~", Color::Yellow),
                        Some(LineMark::DeletedAfter) => sign("-", Color::Red),
                        None => Span::raw(" "),
                    };
                    let runs: Vec<(Color, String)> = match tab.highlight.as_mut().and_then(|h| h.line(text, i)) {
                        Some(runs) => runs.to_vec(),
                        None => vec![(Color::Reset, text[i].clone())],
                    };
                    let mut cells: Vec<(Style, char)> = runs
                        .iter()
                        .flat_map(|(c, run)| {
                            printable(run).chars().map(move |ch| (Style::new().fg(*c), ch)).collect::<Vec<_>>()
                        })
                        .collect();
                    if let Some(q) = &query {
                        overlay_hits(&mut cells, &find_in(&text[i], q), hit == Some(i));
                    }
                    let cell_width = |(_, c): &(Style, char)| crate::text::char_width(*c);
                    let cut_line;
                    let chunks: Vec<&[(Style, char)]> = if wrap && !cells.is_empty() {
                        crate::text::rows(&cells, room.max(1), cell_width)
                    } else {
                        cut_line = cut_to(&cells, room, Style::new(), dim);
                        vec![&cut_line[..]]
                    };
                    let skip = if i == tab.scroll { skipped } else { 0 };
                    for (k, chunk) in chunks.into_iter().enumerate().skip(skip) {
                        if rows_left == 0 {
                            break;
                        }
                        let mut spans = if k == 0 {
                            vec![Span::styled(format!("{:>digits$} ", i + 1), number), gutter.clone()]
                        } else {
                            vec![Span::raw(" ".repeat(digits + 2))]
                        };
                        spans.push(Span::styled("│ ", dim));
                        spans.extend(group(chunk));
                        lines.push(Line::from(spans));
                        rows_left -= 1;
                    }
                }
                if *truncated && footer.is_none() {
                    footer = Some(Line::styled(
                        format!("showing the first {}; open it elsewhere to see the rest", human_size(MAX_TEXT)),
                        dim,
                    ));
                }
            }
            Body::Binary { size } => {
                lines.push(Line::styled(format!("binary file, {} — press O to open", human_size(*size)), dim));
            }
            Body::Image { png, w, h } => {
                let rows = (area.height as usize).saturating_sub(2) as u16; // the strip and the caption
                let (c, r) = crate::image::fit(*w, *h, area.width, rows, cell_px);
                let key = (tab.path.clone(), tab.generation, 0, 1, c, r);
                if showing_image && self.placed.as_ref() != Some(&key) {
                    if self.placed.is_some() {
                        self.graphics.extend(crate::image::delete());
                    }
                    self.graphics.extend(crate::image::place(png, 0, 1, c, r));
                    self.placed = Some(key);
                }
                footer = footer.or_else(|| Some(Line::styled(format!("{}×{} — press O to open", w, h), dim)));
            }
            Body::NoImage(why) => {
                lines.push(Line::styled(format!("can't render this image: {} — press O to open", printable(why)), dim));
            }
            Body::Unreadable(why) => {
                lines.push(Line::styled(format!("can't show {}: {}", printable(&tab.name()), printable(why)), dim));
            }
        }
        if let Some(f) = footer {
            lines.resize(area.height.saturating_sub(1) as usize, Line::default());
            lines.push(f);
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    /// The strip of viewer tabs along the top, remembering where each label is for clicks.
    fn strip_line(&mut self) -> Line<'static> {
        self.strip.clear();
        let mut spans = Vec::new();
        let mut x = 0u16;
        for (i, tab) in self.tabs.iter().enumerate() {
            let label = if self.env.icons {
                format!(" {} {} ", crate::icons::file(&tab.name()).0, printable(&tab.name()))
            } else {
                format!(" {} ", printable(&tab.name()))
            };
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

/// One line of a unified diff as rows: added and removed lines on tinted backgrounds across
/// the whole width, hunk headers dim. Wrapped, the sign column stays blank after the first row.
fn diff_rows(
    l: &str,
    width: usize,
    scheme: Scheme,
    hits: &[(usize, usize)],
    current: bool,
    wrap: bool,
) -> Vec<Line<'static>> {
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
    let mut cells: Vec<(Style, char)> = printable(l).chars().map(|c| (style, c)).collect();
    overlay_hits(&mut cells, hits, current);
    let cell_width = |(_, c): &(Style, char)| crate::text::char_width(*c);
    let rows: Vec<Vec<(Style, char)>> = if wrap && cells.len() > 1 {
        diff_wrap(&cells, width, cell_width)
            .into_iter()
            .enumerate()
            .map(|(k, chunk)| {
                [if k == 0 { cells[0] } else { (style, ' ') }].into_iter().chain(chunk.iter().copied()).collect()
            })
            .collect()
    } else {
        vec![cut_to(&cells, width, style, style.fg(Color::DarkGray))]
    };
    rows.into_iter()
        .map(|row| {
            let pad = width.saturating_sub(row.iter().map(cell_width).sum());
            let mut spans = group(&row);
            spans.push(Span::styled(" ".repeat(pad), style));
            Line::from(spans)
        })
        .collect()
}

/// Where `query` occurs in `line`, as character ranges `(start, length)`. Smart case: a query
/// with no capitals ignores case.
pub fn find_in(line: &str, query: &str) -> Vec<(usize, usize)> {
    let fold = !query.chars().any(char::is_uppercase);
    let norm = |c: char| if fold { c.to_lowercase().next().unwrap_or(c) } else { c };
    let hay: Vec<char> = line.chars().map(norm).collect();
    let needle: Vec<char> = query.chars().map(norm).collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == needle[..] {
            hits.push((i, needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    hits
}

/// Paints search hits over styled characters; the current match stands out more.
fn overlay_hits(cells: &mut [(Style, char)], hits: &[(usize, usize)], current: bool) {
    let style = if current {
        Style::new().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::Black).bg(Color::LightYellow)
    };
    for &(start, len) in hits {
        for cell in cells.iter_mut().skip(start).take(len) {
            cell.0 = style;
        }
    }
}

/// Styled characters as spans, one per run of the same style.
fn group(cells: &[(Style, char)]) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut style = None;
    for &(st, c) in cells {
        if style.is_some_and(|s| s != st) {
            spans.push(Span::styled(std::mem::take(&mut run), style.unwrap_or_default()));
        }
        style = Some(st);
        run.push(c);
    }
    if let Some(st) = style {
        spans.push(Span::styled(run, st));
    }
    spans
}

/// A diff line wrapped to `width` columns beside its one-column sign: the rows after the sign.
/// The sign is drawn on the first row only.
fn diff_wrap<T>(line: &[T], width: usize, w: impl Fn(&T) -> usize) -> Vec<&[T]> {
    match line.split_first() {
        Some((_, rest)) if !rest.is_empty() => crate::text::rows(rest, width.saturating_sub(1).max(1), w),
        _ => vec![&line[..0]],
    }
}

/// `line` with each tab character widened to four spaces.
fn widen_tabs(line: &str) -> String {
    line.replace('\t', "    ")
}

/// `cells` cut to `room` columns. A line that doesn't fit ends in `›` (styled `mark`) in its
/// last column, after `pad`-styled spaces where a wide character left a gap.
fn cut_to(cells: &[(Style, char)], room: usize, pad: Style, mark: Style) -> Vec<(Style, char)> {
    let width = |(_, c): &(Style, char)| crate::text::char_width(*c);
    let fit = crate::text::fitting(cells, room, width);
    if fit == cells.len() || room == 0 {
        return cells[..fit].to_vec();
    }
    let before_mark = crate::text::fitting(cells, room - 1, width);
    let mut out = cells[..before_mark].to_vec();
    let used: usize = out.iter().map(width).sum();
    out.extend(std::iter::repeat_n((pad, ' '), room - 1 - used));
    out.push((mark, '›'));
    out
}

/// How many columns of text fit beside the gutter of a `lines`-line file: the line number, a
/// space, the change sign, then `│ `.
fn text_room(width: usize, lines: usize) -> usize {
    width.saturating_sub(lines.max(1).to_string().len() + GUTTER_EXTRA).max(1)
}

/// The gutter's columns besides the line number: ` `, the sign, `│`, ` `.
const GUTTER_EXTRA: usize = 4;
