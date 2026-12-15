#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Color;
use twig::env::Env;
use twig::tree::{Msg, TreeApp};

/// Git settings that keep the user's global config out of the tests.
fn isolated_env() -> Env {
    Env::isolated()
}

/// The Rex pane of the followed terminal in tests.
pub const TERMINAL: &str = "block:terminal";

/// What the tree asked the outside world to do, as the fake Rex port and runtime record it.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    Text(String, String),
    Copy(String),
    Show(PathBuf),
    OpenDefault(PathBuf),
}

/// A throwaway git repository.
pub struct Repo {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Repo {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().unwrap();
        let repo = Repo { _dir: dir, root };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// A plain directory that is not a git repository.
    pub fn plain() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().unwrap();
        Repo { _dir: dir, root }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    pub fn join(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn write(&self, rel: &str, content: &str) -> &Self {
        let p = self.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
        self
    }

    pub fn mkdir(&self, rel: &str) -> &Self {
        std::fs::create_dir_all(self.join(rel)).unwrap();
        self
    }

    pub fn remove(&self, rel: &str) -> &Self {
        std::fs::remove_file(self.join(rel)).unwrap();
        self
    }

    pub fn git(&self, args: &[&str]) -> &Self {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.root);
        cmd.args(["-c", "user.name=twig", "-c", "user.email=twig@example.com", "-c", "commit.gpgsign=false"]);
        cmd.args(args);
        for (k, v) in isolated_env().git_vars() {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
        self
    }

    /// The trimmed output of a git command run in the repository.
    pub fn read(&self, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.root).args(args);
        for (k, v) in isolated_env().git_vars() {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    pub fn commit_all(&self) -> &Self {
        self.git(&["add", "-A"]).git(&["commit", "-q", "-m", "commit"])
    }
}

/// The tree driven synchronously and drawn to a test backend.
pub struct Tree {
    app: TreeApp,
    env: Env,
    lines: twig::git::LineCache,
    git_runs: usize,
    watched: Option<PathBuf>,
    opened: Vec<(PathBuf, Option<u32>, bool)>,
    sent: Vec<Sent>,
    baselines: Vec<Option<String>>,
    diffs: Vec<PathBuf>,
    edits: Vec<PathBuf>,
    terminal: Terminal<TestBackend>,
}

impl Tree {
    pub fn open(dir: &Path) -> Self {
        Self::open_sized(dir, 40, 20)
    }

    pub fn open_sized(dir: &Path, width: u16, height: u16) -> Self {
        Self::build(TreeApp::new(dir, &isolated_env()), width, height)
    }

    /// A tree that follows a terminal, as when opened from Rex with `--follow`.
    pub fn open_following(dir: &Path) -> Self {
        Self::build(TreeApp::new(dir, &isolated_env()).following(TERMINAL), 40, 20)
    }

    /// A tree started straight into Go to File, as with `twig tree --find`.
    pub fn open_finding(dir: &Path) -> Self {
        Self::build(TreeApp::new(dir, &isolated_env()).finding(), 40, 20)
    }

    fn build(app: TreeApp, width: u16, height: u16) -> Self {
        let env = isolated_env();
        let mut tree = Tree {
            app,
            env,
            lines: twig::git::LineCache::default(),
            git_runs: 0,
            watched: None,
            opened: Vec::new(),
            sent: Vec::new(),
            baselines: Vec::new(),
            diffs: Vec::new(),
            edits: Vec::new(),
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
        };
        tree.settle();
        tree.screen(); // the runtime draws once before any input arrives
        tree
    }

    /// Runs every effect the app asked for, feeding the results back, until it asks for nothing.
    fn settle(&mut self) {
        loop {
            let effects = self.app.take_effects();
            if effects.is_empty() {
                break;
            }
            for e in effects {
                match &e {
                    twig::tree::Effect::RefreshGit(..) => self.git_runs += 1,
                    twig::tree::Effect::Watch(root) => self.watched = Some(root.clone()),
                    twig::tree::Effect::Open(o) if o.edit => self.edits.push(o.path.clone()),
                    twig::tree::Effect::Open(o) if o.diff => self.diffs.push(o.path.clone()),
                    twig::tree::Effect::Open(o) => self.opened.push((o.path.clone(), o.line, o.focus)),
                    twig::tree::Effect::ListFiles(_) => {}
                    twig::tree::Effect::Baseline(b) => self.baselines.push(b.as_ref().map(|b| b.commit.clone())),
                    twig::tree::Effect::SendText(b, t) => self.sent.push(Sent::Text(b.clone(), t.clone())),
                    twig::tree::Effect::Copy(t) => self.sent.push(Sent::Copy(t.clone())),
                    twig::tree::Effect::ShowInFileManager(p) => self.sent.push(Sent::Show(p.clone())),
                    twig::tree::Effect::OpenDefault(p) => self.sent.push(Sent::OpenDefault(p.clone())),
                }
                if let Some(msg) = twig::tree::run_effect(e, &self.env, &mut self.lines) {
                    self.app.handle(msg);
                }
            }
        }
    }

    pub fn send(&mut self, msg: Msg) -> &mut Self {
        self.app.handle(msg);
        self.settle();
        self
    }

    /// Presses one key, written as in keys.conf: `j`, `G`, `enter`, `left`, `ctrl+d`.
    pub fn press(&mut self, key: &str) -> &mut Self {
        let (mods, name) = match key.strip_prefix("ctrl+") {
            Some(rest) => (KeyModifiers::CONTROL, rest),
            None => (KeyModifiers::NONE, key),
        };
        let code = match name {
            "enter" => KeyCode::Enter,
            "esc" => KeyCode::Esc,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pgup" => KeyCode::PageUp,
            "pgdn" => KeyCode::PageDown,
            "tab" => KeyCode::Tab,
            "backspace" => KeyCode::Backspace,
            "f12" => KeyCode::F(12),
            s if s.chars().count() == 1 => KeyCode::Char(s.chars().next().unwrap()),
            other => panic!("unknown key {other}"),
        };
        self.send(Msg::Input(Event::Key(KeyEvent::new(code, mods))))
    }

    /// Types each character of `text` as a key press.
    pub fn type_text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.send(Msg::Input(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))));
        }
        self
    }

    /// The files the tree asked the viewer to hand to the editor.
    pub fn edits(&self) -> &[PathBuf] {
        &self.edits
    }

    /// The files whose diff the tree asked the viewer to show (always with focus).
    pub fn diffs(&self) -> &[PathBuf] {
        &self.diffs
    }

    /// The baselines sent to the viewer so far, oldest first.
    pub fn baselines(&self) -> &[Option<String>] {
        &self.baselines
    }

    /// Everything sent outside twig so far, oldest first.
    pub fn sent(&self) -> &[Sent] {
        &self.sent
    }

    /// A mouse event at a column and row of the pane.
    pub fn mouse(&mut self, kind: ratatui::crossterm::event::MouseEventKind, column: u16, row: u16) -> &mut Self {
        let ev = ratatui::crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        self.send(Msg::Input(Event::Mouse(ev)))
    }

    /// The files the tree asked the viewer to open, with their lines and whether to focus it.
    pub fn opened(&self) -> &[(PathBuf, Option<u32>, bool)] {
        &self.opened
    }

    /// Go to File's results as drawn, below its prompt: trimmed, without the right-edge columns.
    pub fn results(&mut self) -> Vec<String> {
        self.screen()
            .into_iter()
            .skip(2)
            .map(|l| l.trim().split("  ").next().unwrap_or("").to_string())
            .filter(|l| !l.is_empty())
            .collect()
    }

    pub fn press_all(&mut self, keys: &[&str]) -> &mut Self {
        for k in keys {
            self.press(k);
        }
        self
    }

    /// Tells the tree these paths changed on disk, as the watcher would.
    pub fn fs_changed(&mut self, paths: &[PathBuf]) -> &mut Self {
        self.send(Msg::FsChanged(paths.to_vec()))
    }

    /// The directory the tree last asked its runtime to watch.
    pub fn watched(&self) -> Option<&Path> {
        self.watched.as_deref()
    }

    /// How many times the tree has asked for git status so far.
    pub fn git_runs(&self) -> usize {
        self.git_runs
    }

    /// The followed terminal changed directory.
    pub fn terminal_cd(&mut self, dir: &Path) -> &mut Self {
        self.send(Msg::FollowedCwd(dir.to_path_buf()))
    }

    /// The followed terminal was closed.
    pub fn terminal_closed(&mut self) -> &mut Self {
        self.send(Msg::FollowedClosed)
    }

    /// The bottom line of the pane, where messages appear.
    pub fn status_line(&mut self) -> String {
        self.screen().last().cloned().unwrap_or_default().trim().to_string()
    }

    pub fn quit_requested(&self) -> bool {
        self.app.should_quit()
    }

    /// Every line of the pane, right-trimmed.
    pub fn screen(&mut self) -> Vec<String> {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer();
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                let line: String = row_text(buf, y);
                line.trim_end().to_string()
            })
            .collect()
    }

    /// The tree's rows as drawn: every non-empty line below the header, trimmed.
    pub fn full_rows(&mut self) -> Vec<String> {
        let mut lines = self.screen();
        if self.app.message().is_some() {
            lines.pop();
        }
        lines.into_iter().skip(1).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
    }

    /// The tree's rows without their right-edge columns: the folder arrow and the name.
    pub fn rows(&mut self) -> Vec<String> {
        self.full_rows()
            .into_iter()
            .map(|r| r.trim_start_matches(['│', ' ']).split("  ").next().unwrap_or("").to_string())
            .collect()
    }

    /// The cell at column `x` of the header.
    pub fn header_cell(&mut self, x: u16) -> ratatui::buffer::Cell {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        self.terminal.backend().buffer()[(x, 0)].clone()
    }

    pub fn header(&mut self) -> String {
        self.screen()[0].clone()
    }

    /// The row whose name is `name`, as drawn.
    pub fn row(&mut self, name: &str) -> String {
        self.full_rows().into_iter().find(|r| row_name(r) == name).unwrap_or_else(|| panic!("no row named {name}"))
    }

    /// The name on the selected row.
    pub fn selected(&mut self) -> String {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        for y in 1..buf.area.height {
            if buf[(0, y)].modifier.contains(ratatui::style::Modifier::REVERSED) {
                let line: String = row_text(&buf, y);
                return row_name(line.trim());
            }
        }
        panic!("no row is selected");
    }

    /// The foreground colour of the first cell of `name` on screen.
    pub fn colour_of(&mut self, name: &str) -> Color {
        self.cell_of(name).fg
    }

    /// The text modifiers (bold, crossed out, ...) of the first cell of `name` on screen.
    pub fn modifiers_of(&mut self, name: &str) -> ratatui::style::Modifier {
        self.cell_of(name).modifier
    }

    /// The foreground colour of the last `text` on the row named `name`.
    pub fn colour_in(&mut self, name: &str, text: &str) -> Color {
        self.cell_in(name, text).fg
    }

    /// The cell where the last `text` on the row named `name` starts.
    pub fn cell_in(&mut self, name: &str, text: &str) -> ratatui::buffer::Cell {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        for y in 1..buf.area.height {
            let line: String = row_text(&buf, y);
            if row_name(line.trim()) == name {
                let col = line.rfind(text).unwrap_or_else(|| panic!("no {text} on row {name}"));
                let x = line[..col].chars().count() as u16;
                return buf[(x, y)].clone();
            }
        }
        panic!("no row named {name}");
    }

    fn cell_of(&mut self, name: &str) -> ratatui::buffer::Cell {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        for y in 1..buf.area.height {
            let line: String = row_text(&buf, y);
            if row_name(line.trim()) == name {
                let col = line.find(name).unwrap();
                let x = line[..col].chars().count() as u16;
                return buf[(x, y)].clone();
            }
        }
        panic!("no row named {name}");
    }
}

/// The name in a drawn row: the text after the folder arrow, before any right-edge columns.
pub fn row_name(row: &str) -> String {
    let row = row.trim_start_matches(['│', '›', '⌄', ' ']);
    row.split("  ").next().unwrap_or("").trim().to_string()
}

/// The viewer driven synchronously and drawn to a test backend.
pub struct Viewer {
    app: twig::viewer::ViewerApp,
    terminal: Terminal<TestBackend>,
    effects: Vec<twig::viewer::Effect>,
    /// Kitty graphics bytes written since the last `graphics()`.
    graphics: Vec<u8>,
}

impl Viewer {
    pub fn new(width: u16, height: u16) -> Self {
        let app = twig::viewer::ViewerApp::new(&isolated_env()).with_converter(twig::image::no_converter);
        let mut v = Viewer {
            app,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            effects: Vec::new(),
            graphics: Vec::new(),
        };
        v.screen();
        v
    }

    pub fn send(&mut self, msg: twig::viewer::Msg) -> &mut Self {
        self.app.handle(msg);
        self.effects.extend(self.app.take_effects());
        self.screen(); // the runtime draws after every batch of messages
        self
    }

    pub fn open(&mut self, path: &Path) -> &mut Self {
        self.open_at(path, None)
    }

    pub fn open_at(&mut self, path: &Path, line: Option<u32>) -> &mut Self {
        self.send(twig::viewer::Msg::Request(twig::protocol::Request::Open {
            path: path.to_path_buf(),
            line,
            diff: false,
            base: None,
        }))
    }

    pub fn press(&mut self, key: &str) -> &mut Self {
        let code = match key {
            "esc" => KeyCode::Esc,
            "tab" => KeyCode::Tab,
            "pgdn" => KeyCode::PageDown,
            "pgup" => KeyCode::PageUp,
            "enter" => KeyCode::Enter,
            "backspace" => KeyCode::Backspace,
            s if s.chars().count() == 1 => KeyCode::Char(s.chars().next().unwrap()),
            other => panic!("unknown key {other}"),
        };
        self.send(twig::viewer::Msg::Input(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))))
    }

    pub fn press_all(&mut self, keys: &[&str]) -> &mut Self {
        for k in keys {
            self.press(k);
        }
        self
    }

    pub fn click(&mut self, column: u16, row: u16) -> &mut Self {
        let kind = ratatui::crossterm::event::MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left);
        let ev = ratatui::crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE };
        self.send(twig::viewer::Msg::Input(Event::Mouse(ev)))
    }

    pub fn changed(&mut self, path: &Path) -> &mut Self {
        self.send(twig::viewer::Msg::FsChanged(vec![path.to_path_buf()]))
    }

    /// Every effect asked for so far, oldest first.
    pub fn effects(&self) -> &[twig::viewer::Effect] {
        &self.effects
    }

    pub fn quit_requested(&self) -> bool {
        self.app.should_quit()
    }

    /// Every line of the pane, right-trimmed.
    pub fn screen(&mut self) -> Vec<String> {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        self.graphics.extend(self.app.take_graphics());
        let buf = self.terminal.backend().buffer();
        (0..buf.area.height).map(|y| row_text(buf, y).trim_end().to_string()).collect()
    }

    /// A mouse wheel or trackpad step: `down` scrolls towards the end.
    pub fn wheel(&mut self, down: bool) -> &mut Self {
        use ratatui::crossterm::event::{Event, MouseEvent, MouseEventKind};
        let kind = if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp };
        let ev = MouseEvent { kind, column: 5, row: 5, modifiers: KeyModifiers::NONE };
        self.send(twig::viewer::Msg::Input(Event::Mouse(ev)))
    }

    /// The kitty graphics bytes written since the last call, as text.
    pub fn graphics(&mut self) -> String {
        String::from_utf8(std::mem::take(&mut self.graphics)).unwrap()
    }

    /// What the runtime writes when the viewer closes or hands over to the editor.
    pub fn release_graphics(&mut self) -> String {
        String::from_utf8(self.app.release_graphics()).unwrap()
    }

    /// The viewer-tab strip.
    pub fn strip(&mut self) -> String {
        self.screen()[0].trim().to_string()
    }

    /// The name of the active viewer tab: the strip label drawn reversed.
    pub fn active(&mut self) -> String {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer();
        (0..buf.area.width)
            .filter(|&x| buf[(x, 0)].modifier.contains(ratatui::style::Modifier::REVERSED))
            .map(|x| buf[(x, 0)].symbol().to_string())
            .collect::<String>()
            .trim()
            .to_string()
    }

    /// The content lines below the strip, right-trimmed, without empty ones at the end.
    /// The content lines, with the gutter written compactly as the line number followed directly
    /// by its change sign (`"12+text"`, `"12 text"`; a wrapped row as spaces): what each test
    /// checks is the text and the numbering, not the gutter's spacing, which
    /// `the_gutter_is_number_sign_bar` checks once.
    pub fn body(&mut self) -> Vec<String> {
        let mut lines: Vec<String> = self.screen().into_iter().skip(1).map(|l| compact_gutter(&l)).collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }

    /// The first content line.
    pub fn top(&mut self) -> String {
        self.body().first().cloned().unwrap_or_default()
    }

    /// The style of the first cell of the content line starting with `prefix`.
    pub fn cell_of_line(&mut self, prefix: &str) -> ratatui::buffer::Cell {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        for y in 1..buf.area.height {
            let line: String = row_text(&buf, y);
            if line.starts_with(prefix) {
                return buf[(0, y)].clone();
            }
        }
        panic!("no line starting with {prefix:?}");
    }
}

impl Viewer {
    /// A viewer that uses the bundled theme `name` whatever the scheme.
    pub fn themed(width: u16, height: u16, name: &str) -> Self {
        let app = twig::viewer::ViewerApp::new(&isolated_env()).with_theme(Some(name.to_string()));
        let mut v = Viewer {
            app,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            effects: Vec::new(),
            graphics: Vec::new(),
        };
        v.screen();
        v
    }

    pub fn open_against(&mut self, path: &Path, base: Option<&str>) -> &mut Self {
        let req =
            twig::protocol::Request::Open { path: path.to_path_buf(), line: None, diff: false, base: base_ref(base) };
        self.send(twig::viewer::Msg::Request(req))
    }

    /// Opens `path` straight into its diff.
    pub fn open_diff(&mut self, path: &Path, base: Option<&str>) -> &mut Self {
        let req =
            twig::protocol::Request::Open { path: path.to_path_buf(), line: None, diff: true, base: base_ref(base) };
        self.send(twig::viewer::Msg::Request(req))
    }

    /// Sets the baseline to commit `base`, named "main", or HEAD when `None`.
    pub fn baseline(&mut self, base: Option<&str>) -> &mut Self {
        self.send(twig::viewer::Msg::Request(twig::protocol::Request::Baseline { base: base_ref(base) }))
    }

    pub fn scheme(&mut self, scheme: twig::input::Scheme) -> &mut Self {
        self.send(twig::viewer::Msg::Scheme(scheme))
    }

    /// The gutter of every numbered line on screen: the change sign after the line number.
    pub fn gutter(&mut self) -> Vec<(String, Color)> {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        (1..buf.area.height)
            .filter_map(|y| {
                let cells: Vec<String> = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
                let pad = cells.iter().take_while(|c| *c == " ").count();
                let digits = cells[pad..]
                    .iter()
                    .take_while(|c| c.chars().all(|ch| ch.is_ascii_digit()) && !c.is_empty())
                    .count();
                if digits == 0 {
                    return None;
                }
                let cell = &buf[((pad + digits + 1) as u16, y)];
                Some((cell.symbol().to_string(), cell.fg))
            })
            .collect()
    }

    /// The foreground colour where `text` first appears anywhere in the content.
    pub fn colour_of_text(&mut self, text: &str) -> Color {
        let screen = self.screen();
        let line =
            screen.iter().skip(1).position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text} on screen")) + 1;
        self.colour_on(line, text)
    }

    /// The foreground colour where `text` first appears on content line `line` (1-based on screen).
    pub fn colour_on(&mut self, line: usize, text: &str) -> Color {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        let buf = self.terminal.backend().buffer().clone();
        let y = line as u16;
        let s: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect();
        let col = s.find(text).unwrap_or_else(|| panic!("no {text} on line {line}: {s}"));
        buf[(s[..col].chars().count() as u16, y)].fg
    }
}

/// A base-branch baseline at `commit`, named "main".
pub fn base_ref(commit: Option<&str>) -> Option<twig::protocol::BaseRef> {
    commit.map(|c| twig::protocol::BaseRef { commit: c.to_string(), name: "main".to_string() })
}

impl Viewer {
    /// The cell at column `x`, row `y` of the pane.
    pub fn cell_at(&mut self, x: u16, y: u16) -> ratatui::buffer::Cell {
        self.terminal.draw(|f| self.app.draw(f)).unwrap();
        self.terminal.backend().buffer()[(x, y)].clone()
    }

    /// The background colour of the first cell of the content line starting with `prefix`.
    pub fn bg_of_line(&mut self, prefix: &str) -> Color {
        self.cell_of_line(prefix).bg
    }
}

impl Viewer {
    /// Types each character of `text` as a key press.
    pub fn type_text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.send(twig::viewer::Msg::Input(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))));
        }
        self
    }

    /// The bottom line of the pane.
    pub fn status_line(&mut self) -> String {
        self.screen().last().cloned().unwrap_or_default().trim().to_string()
    }
}

impl Viewer {
    pub fn set_cell_size(&mut self, w: u32, h: u32) {
        self.app.set_cell_size(w, h);
    }
}

impl Tree {
    /// `keys.conf` now reads `text`, as the runtime reports at start and on every change.
    pub fn keys_conf(&mut self, text: &str) -> &mut Self {
        self.send(Msg::KeysConf(text.to_string()))
    }

    /// Presses a key with modifiers.
    pub fn press_with(&mut self, code: KeyCode, mods: KeyModifiers) -> &mut Self {
        self.send(Msg::Input(Event::Key(KeyEvent::new(code, mods))))
    }
}

impl Viewer {
    pub fn keys_conf(&mut self, text: &str) -> &mut Self {
        self.send(twig::viewer::Msg::KeysConf(text.to_string()))
    }

    pub fn press_with(&mut self, code: KeyCode, mods: KeyModifiers) -> &mut Self {
        self.send(twig::viewer::Msg::Input(Event::Key(KeyEvent::new(code, mods))))
    }
}

impl Tree {
    /// A tree that remembers its choices in `state`, as the runtime sets it up.
    pub fn open_with_state(dir: &Path, state: &Path) -> Self {
        Self::build(TreeApp::new(dir, &isolated_env()).with_state_file(state.to_path_buf()), 40, 20)
    }
}

impl Tree {
    /// A tree with Nerd Font icons on, as a user's default environment has them.
    pub fn open_with_icons(dir: &Path) -> Self {
        let mut env = isolated_env();
        env.icons = true;
        Self::build(TreeApp::new(dir, &env), 40, 20)
    }
}

impl Viewer {
    pub fn with_icons(width: u16, height: u16) -> Self {
        let mut env = isolated_env();
        env.icons = true;
        let app = twig::viewer::ViewerApp::new(&env).with_converter(twig::image::no_converter);
        let mut v = Viewer {
            app,
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            effects: Vec::new(),
            graphics: Vec::new(),
        };
        v.screen();
        v
    }
}

/// Row `y` of `buf` as a terminal shows it: a wide character (CJK, emoji) covers the cell after
/// it, which ratatui leaves untouched, so that cell's stale symbol is skipped.
pub fn row_text(buf: &ratatui::buffer::Buffer, y: u16) -> String {
    let mut out = String::new();
    let mut x = 0;
    while x < buf.area.width {
        let symbol = buf[(x, y)].symbol();
        out.push_str(symbol);
        x += twig::text::width(symbol).max(1) as u16;
    }
    out
}

/// `"  12 +│ text"` as `"  12+text"`, and a wrapped row `"     │ text"` as `"    text"`; any other
/// line (rendered Markdown, messages) as it is.
pub fn compact_gutter(line: &str) -> String {
    let Some(k) = line.find('│') else { return line.to_string() };
    let head: Vec<char> = line[..k].chars().collect();
    let n = head.len();
    if n < 2 || head[n - 2] != ' ' || !head[..n - 2].iter().all(|c| c.is_ascii_digit() || *c == ' ') {
        return line.to_string();
    }
    let rest = &line[k + '│'.len_utf8()..];
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let mut out: String = head[..n - 2].iter().collect();
    out.push(head[n - 1]);
    out.push_str(rest);
    out.trim_end().to_string()
}
