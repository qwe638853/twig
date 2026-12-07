//! The tree pane: a state machine fed with messages and drawn with ratatui.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::env::Env;
use crate::finder::{self, Finder, Outcome};
use crate::git::{self, Against, Kind, Snapshot};
use crate::text::printable;

/// Something that happened, fed to the tree.
#[derive(Debug)]
pub enum Msg {
    Input(Event),
    FsChanged(Vec<PathBuf>),
    Git(Box<Snapshot>),
    /// The followed terminal's working directory changed.
    FollowedCwd(PathBuf),
    /// The followed terminal went away.
    FollowedClosed,
    /// Go to File's candidates under this project root.
    Files(PathBuf, Vec<PathBuf>),
    /// Something for the bottom line, such as why the viewer couldn't open.
    Notice(String),
    /// The contents of `keys.conf` (empty when there is none), at start and on every change.
    KeysConf(String),
    /// The tree's share of its Rex tab after a resize settled.
    Width(f64),
}

/// Work the tree asks its runtime to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// Read the git status of the repository containing this directory, against a baseline.
    RefreshGit(PathBuf, Against),
    /// Watch this directory (recursively) for changes instead of the previous one.
    Watch(PathBuf),
    /// List the files under this project root for Go to File.
    ListFiles(PathBuf),
    /// Open this file in the viewer, at a line if one was asked for.
    Open(Open),
    /// Type this text into Rex pane `.0` without pressing Enter.
    SendText(String, String),
    /// Put this text on the clipboard.
    Copy(String),
    ShowInFileManager(PathBuf),
    OpenDefault(PathBuf),
    /// Tell the viewer what the baseline is now, or HEAD when `None`.
    Baseline(Option<crate::protocol::BaseRef>),
}

/// A file to show in the viewer.
#[derive(Debug, PartialEq, Eq)]
pub struct Open {
    pub path: PathBuf,
    pub line: Option<u32>,
    /// Move focus to the viewer.
    pub focus: bool,
    /// Show the diff against the baseline rather than the contents.
    pub diff: bool,
    /// Hand the file to the editor in the viewer's pane.
    pub edit: bool,
}

/// Runs one effect to completion and returns the message carrying its result.
pub fn run_effect(effect: Effect, env: &Env, lines: &mut git::LineCache) -> Option<Msg> {
    match effect {
        Effect::RefreshGit(root, against) => Some(Msg::Git(Box::new(git::snapshot(&root, env, against, lines)))),
        Effect::ListFiles(root) => {
            let files = finder::list_files(&root, env);
            Some(Msg::Files(root, files))
        }
        _ => None,
    }
}

/// One visible line of the tree.
struct Row {
    path: PathBuf,
    name: String,
    is_dir: bool,
    depth: usize,
    /// Hidden by gitignore, and shown only because ignored files are (`i`).
    ignored: bool,
}

pub struct TreeApp {
    root: PathBuf,
    env: Env,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
    sel: usize,
    /// The first row shown, and how many rows fit, as of the last draw.
    offset: usize,
    height: usize,
    git: Snapshot,
    /// Whether changed files show their line counts (`n`).
    show_counts: bool,
    /// Whether gitignored files are listed too, dimmed (`i`).
    show_ignored: bool,
    /// Where the line-count and ignored-file choices and the width are remembered.
    state_file: Option<PathBuf>,
    state: crate::state::State,
    /// The baseline asked for with `b`; the snapshot says which one it actually used.
    against: Against,
    /// Whether the tree lists only changed files (`c`).
    changes_only: bool,
    /// The project root's own ignore rules, used to skip git runs for changes in ignored paths.
    ignores: ignore::gitignore::Gitignore,
    effects: Vec<Effect>,
    /// The followed terminal's Rex pane while it is open, and whether its directory changes move the tree.
    terminal: Option<String>,
    following: bool,
    /// The followed terminal's last known directory; reports of the same one are ignored.
    last_cwd: Option<PathBuf>,
    /// Go to File, while it is open.
    finder: Option<Finder>,
    keymap: crate::keys::Keymap,
    /// Whether the bottom line is showing a `keys.conf` mistake.
    keys_error: bool,
    /// Whether the key help covers the tree (`?`).
    help: Help,
    /// A message on the bottom line, kept until another replaces it.
    message: Option<String>,
    quit: bool,
}

impl TreeApp {
    pub fn new(start: &Path, env: &Env) -> Self {
        let start = start.canonicalize().unwrap_or_else(|_| start.to_path_buf());
        let root = crate::git::toplevel(&start, env).unwrap_or_else(|| start.clone());
        let mut app = TreeApp {
            root,
            env: env.clone(),
            expanded: HashSet::new(),
            rows: Vec::new(),
            sel: 0,
            offset: 0,
            height: 0,
            git: Snapshot::default(),
            show_counts: true,
            show_ignored: false,
            state_file: None,
            state: crate::state::State::default(),
            against: Against::Head,
            changes_only: false,
            ignores: ignore::gitignore::Gitignore::empty(),
            effects: Vec::new(),
            terminal: None,
            following: false,
            last_cwd: Some(start),
            finder: None,
            keymap: crate::keys::Keymap::defaults(crate::keys::Pane::Tree),
            keys_error: false,
            help: Help::default(),
            message: None,
            quit: false,
        };
        app.load_ignores();
        app.rebuild();
        app.refresh_git();
        app
    }

    /// Remembers choices in `path`, starting from what it holds.
    pub fn with_state_file(mut self, path: PathBuf) -> Self {
        self.state = crate::state::load(&path);
        self.show_counts = self.state.line_counts;
        self.show_ignored = self.state.ignored;
        self.state_file = Some(path);
        self.rebuild();
        self
    }

    fn save_state(&mut self) {
        self.state.line_counts = self.show_counts;
        self.state.ignored = self.show_ignored;
        if let Some(path) = &self.state_file
            && let Err(e) = crate::state::save(path, &self.state)
        {
            self.message = Some(format!("can't save {}: {e}", path.display()));
        }
    }

    /// Starts the tree with Go to File open.
    pub fn finding(mut self) -> Self {
        self.open_finder();
        self
    }

    /// Makes the tree track the directory of the terminal in Rex pane `block`.
    pub fn following(mut self, block: &str) -> Self {
        self.terminal = Some(block.to_string());
        self.following = true;
        self
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Input(Event::Key(key)) if key.kind != KeyEventKind::Release => match self.finder.as_mut() {
                Some(f) => {
                    let outcome = f.key(key, &self.git);
                    self.finder_done(outcome);
                }
                None => self.key(key),
            },
            Msg::Git(snap) => {
                if let Some(why) = &snap.base_error {
                    self.against = Against::Head;
                    self.message = Some(why.clone());
                }
                self.git = *snap;
                let base = self
                    .git
                    .base
                    .as_ref()
                    .map(|b| crate::protocol::BaseRef { commit: b.commit.clone(), name: b.branch.clone() });
                self.effects.push(Effect::Baseline(base));
                self.rebuild();
                if let Some(f) = self.finder.as_mut() {
                    f.rank(&self.git);
                }
            }
            Msg::Files(root, files) => {
                if root == self.root
                    && let Some(f) = self.finder.as_mut()
                {
                    f.set_files(&root, files, &self.git);
                }
            }
            Msg::FsChanged(paths) => self.fs_changed(&paths),
            Msg::FollowedCwd(dir) if self.following => self.followed_to(&dir),
            Msg::FollowedClosed => {
                self.terminal = None;
                self.following = false;
                self.message = Some("followed terminal closed".into());
            }
            Msg::Input(Event::Mouse(mouse)) if self.finder.is_none() => self.mouse(mouse),
            Msg::Notice(text) => self.message = Some(text),
            Msg::KeysConf(conf) => self.keys_conf(&conf),
            Msg::Width(w) => {
                if let Some(w) = crate::state::valid_width(w)
                    && self.state.width != Some(w)
                {
                    self.state.width = Some(w);
                    self.save_state();
                }
            }
            Msg::FollowedCwd(_) | Msg::Input(_) => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if self.help.open {
            self.help.key(key);
            return;
        }
        // Fixed: F12 is what the Lua module types to open Go to File in a tree already open.
        if key.code == KeyCode::F(12) {
            self.open_finder();
            return;
        }
        let half = (self.height / 2).max(1) as isize;
        let Some(action) = self.keymap.action(&key) else { return };
        match action {
            "down" => self.move_by(1),
            "up" => self.move_by(-1),
            "page_down" => self.move_by(half),
            "page_up" => self.move_by(-half),
            "top" => self.sel = 0,
            "bottom" => self.sel = self.rows.len().saturating_sub(1),
            "expand" => self.expand_or_enter(),
            "collapse" => self.collapse_or_leave(),
            "open" => self.activate(),
            "peek" => self.open_selected(false, false),
            "diff" => self.open_selected(true, true),
            "edit" => {
                if let Some(row) = self.selected_row().filter(|r| !r.is_dir) {
                    self.effects.push(Effect::Open(Open {
                        path: row.path.clone(),
                        line: None,
                        focus: true,
                        diff: false,
                        edit: true,
                    }));
                }
            }
            "find" => self.open_finder(),
            "changes" => {
                self.changes_only = !self.changes_only;
                self.rebuild();
            }
            "branch" => {
                self.against = match self.against {
                    Against::Head => Against::BaseBranch,
                    Against::BaseBranch => Against::Head,
                };
                self.refresh_git();
            }
            "line_counts" => {
                self.show_counts = !self.show_counts;
                self.save_state();
            }
            "ignored" => {
                self.show_ignored = !self.show_ignored;
                self.rebuild();
                self.save_state();
            }
            "send_path" => self.send_path(),
            "copy_path" => self.copy_path(false),
            "copy_absolute" => self.copy_path(true),
            "file_manager" => {
                if let Some(row) = self.selected_row() {
                    self.effects.push(Effect::ShowInFileManager(row.path.clone()));
                }
            }
            "open_app" => {
                if let Some(row) = self.selected_row() {
                    self.effects.push(Effect::OpenDefault(row.path.clone()));
                }
            }
            "follow" if self.terminal.is_some() => self.following = !self.following,
            "root_up" => self.root_up(),
            "root_here" => self.root_here(),
            "refresh" => {
                self.load_ignores();
                self.rebuild();
                self.refresh_git();
            }
            "help" => self.help.show(),
            "quit" => self.quit = true,
            _ => {}
        }
    }

    /// `keys.conf` was read (or changed): rebind, and say what was wrong with it.
    fn keys_conf(&mut self, conf: &str) {
        let (keymap, errors) = crate::keys::Keymap::parse(crate::keys::Pane::Tree, conf);
        self.keymap = keymap;
        if let Some(first) = errors.first() {
            let more = if errors.len() > 1 { format!(" (and {} more)", errors.len() - 1) } else { String::new() };
            self.message = Some(format!("{first}{more}"));
            self.keys_error = true;
        } else if self.keys_error {
            self.message = None;
            self.keys_error = false;
        }
    }

    /// Types the selected path, shell-quoted and followed by a space, into the followed terminal.
    fn send_path(&mut self) {
        let Some(row) = self.selected_row() else { return };
        let Some(block) = self.terminal.clone() else {
            self.message = Some("no followed terminal to send the path to".into());
            return;
        };
        let text = format!("{} ", crate::actions::shell_quote(&row.path.to_string_lossy()));
        self.message = Some(format!("sent {}", self.relative(&row.path)));
        self.effects.push(Effect::SendText(block, text));
    }

    /// Copies the selected path: relative to the project root, or absolute. A name holding a
    /// control character (a newline, say) is copied shell-quoted, as `a` types it, so pasting it
    /// into a terminal can't press Enter; any other name is copied as it is.
    fn copy_path(&mut self, absolute: bool) {
        let Some(row) = self.selected_row() else { return };
        let text = if absolute { row.path.to_string_lossy().into_owned() } else { self.relative(&row.path) };
        let text = if text.chars().any(char::is_control) { crate::actions::shell_quote(&text) } else { text };
        self.message = Some(format!("copied {text}"));
        self.effects.push(Effect::Copy(text));
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().into_owned()
    }

    /// A click selects a row and a second click on the selected row activates it; the wheel scrolls.
    fn mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(line) = (mouse.row as usize).checked_sub(1).filter(|&l| l < self.height) else { return };
                let i = self.offset + line;
                if i >= self.rows.len() {
                    return;
                }
                if i == self.sel {
                    self.activate();
                } else {
                    self.sel = i;
                }
            }
            MouseEventKind::ScrollDown => self.scroll(3),
            MouseEventKind::ScrollUp => self.scroll(-3),
            _ => {}
        }
    }

    /// Moves the view by `delta` rows, taking the selection along only if it would leave the view.
    fn scroll(&mut self, delta: isize) {
        let max = self.rows.len().saturating_sub(self.height);
        self.offset = self.offset.saturating_add_signed(delta).min(max);
        let last = (self.offset + self.height).saturating_sub(1);
        self.sel = self.sel.clamp(self.offset, last.max(self.offset)).min(self.rows.len().saturating_sub(1));
    }

    /// Opens Go to File with an empty query, listing the project's files afresh.
    fn open_finder(&mut self) {
        self.finder = Some(Finder::default());
        self.effects.push(Effect::ListFiles(self.root.clone()));
    }

    fn finder_done(&mut self, outcome: Outcome) {
        let (path, open) = match outcome {
            Outcome::Stay => return,
            Outcome::Cancel => {
                self.finder = None;
                return;
            }
            Outcome::Reveal(path) => (path, None),
            Outcome::Open(path, line) => {
                (path.clone(), Some(Effect::Open(Open { path, line, focus: true, diff: false, edit: false })))
            }
        };
        self.finder = None;
        self.reveal(&path);
        // The changes view may hide an unchanged file; Go to File never does.
        if self.changes_only && self.selected_row().is_none_or(|r| r.path != path) {
            self.changes_only = false;
            self.reveal(&path);
        }
        self.effects.extend(open);
    }

    fn refresh_git(&mut self) {
        let effect = Effect::RefreshGit(self.root.clone(), self.against);
        if !self.effects.contains(&effect) {
            self.effects.push(effect);
        }
    }

    fn load_ignores(&mut self) {
        let mut b = ignore::gitignore::GitignoreBuilder::new(&self.root);
        b.add(self.root.join(".gitignore"));
        b.add(self.root.join(".git/info/exclude"));
        self.ignores = b.build().unwrap_or_else(|_| ignore::gitignore::Gitignore::empty());
    }

    fn fs_changed(&mut self, paths: &[PathBuf]) {
        if paths.iter().any(|p| p.file_name().is_some_and(|n| n == ".gitignore")) {
            self.load_ignores();
        }
        self.rebuild();
        if paths.iter().any(|p| self.affects_git(p)) {
            self.refresh_git();
        }
    }

    /// Whether a change at `path` can change what git status reports.
    fn affects_git(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else { return true };
        let mut parts = rel.components();
        if parts.next().is_some_and(|c| c.as_os_str() == ".git") {
            return rel.file_name().is_some_and(|n| n == "index" || n == "HEAD") && rel.components().count() == 2;
        }
        !self.ignores.matched_path_or_any_parents(path, path.is_dir()).is_ignore()
    }

    /// The followed terminal is now in `dir`: re-root if it left the project, then reveal and open it.
    fn followed_to(&mut self, dir: &Path) {
        // Reports come from whatever the terminal prints, so only follow real local directories.
        let Ok(dir) = dir.canonicalize() else { return };
        if !dir.is_dir() {
            return;
        }
        if self.last_cwd.as_ref() == Some(&dir) {
            return;
        }
        self.last_cwd = Some(dir.clone());
        if !dir.starts_with(&self.root) {
            let root = git::toplevel(&dir, &self.env).unwrap_or_else(|| dir.clone());
            self.set_root(root);
        }
        if dir != self.root {
            self.expanded.insert(dir.clone());
        }
        self.reveal(&dir);
    }

    fn root_up(&mut self) {
        let old = self.root.clone();
        if let Some(parent) = old.parent() {
            self.set_root(parent.to_path_buf());
            self.reveal(&old);
        }
    }

    /// Roots the tree at the selected folder, or at the selected file's folder.
    fn root_here(&mut self) {
        let Some(row) = self.selected_row() else { return };
        let (root, select) = if row.is_dir {
            (row.path.clone(), None)
        } else {
            (row.path.parent().map_or_else(|| self.root.clone(), Path::to_path_buf), Some(row.path.clone()))
        };
        if root != self.root {
            self.set_root(root);
        }
        if let Some(path) = select {
            self.reveal(&path);
        }
    }

    /// Makes `root` the project root, starting from a fresh tree there.
    fn set_root(&mut self, root: PathBuf) {
        self.root = root;
        self.expanded.clear();
        self.git = Snapshot::default();
        self.sel = 0;
        self.offset = 0;
        self.load_ignores();
        self.rebuild();
        self.refresh_git();
        self.effects.push(Effect::Watch(self.root.clone()));
    }

    /// Expands every folder between the project root and `path`, then selects `path`.
    fn reveal(&mut self, path: &Path) {
        for dir in path.ancestors().skip(1).take_while(|d| d.starts_with(&self.root) && *d != self.root) {
            self.expanded.insert(dir.to_path_buf());
        }
        self.rebuild();
        if let Some(i) = self.rows.iter().position(|r| r.path == path) {
            self.sel = i;
        }
    }

    /// Whether a folder's children are listed: every folder is open in the changes view.
    fn is_open(&self, dir: &Path) -> bool {
        self.changes_only || self.expanded.contains(dir)
    }

    fn selected_row(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    fn expand_or_enter(&mut self) {
        let Some(row) = self.selected_row() else { return };
        if !row.is_dir {
            return;
        }
        let path = row.path.clone();
        if self.expanded.contains(&path) {
            if self.rows.get(self.sel + 1).is_some_and(|next| next.path.parent() == Some(&path)) {
                self.sel += 1;
            }
        } else {
            self.expanded.insert(path);
            self.rebuild();
        }
    }

    fn collapse_or_leave(&mut self) {
        let Some(row) = self.selected_row() else { return };
        let path = row.path.clone();
        if row.is_dir && self.expanded.remove(&path) {
            self.rebuild();
            return;
        }
        let parent = path.parent().map(Path::to_path_buf);
        if let Some(i) = parent.and_then(|p| self.rows.iter().position(|r| r.path == p)) {
            self.sel = i;
        }
    }

    /// Enter: a folder opens or closes; a file opens in the viewer, which takes focus.
    fn activate(&mut self) {
        let Some(row) = self.selected_row() else { return };
        if row.is_dir {
            let path = row.path.clone();
            if !self.expanded.remove(&path) {
                self.expanded.insert(path);
            }
            self.rebuild();
        } else {
            self.open_selected(true, false);
        }
    }

    /// Opens the selected file, or its diff, in the viewer; folders are left alone.
    fn open_selected(&mut self, focus: bool, diff: bool) {
        if let Some(row) = self.selected_row().filter(|r| !r.is_dir) {
            self.effects.push(Effect::Open(Open { path: row.path.clone(), line: None, focus, diff, edit: false }));
        }
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.rows.len().saturating_sub(1);
        self.sel = self.sel.saturating_add_signed(delta).min(last);
    }

    /// The directory at the top of the tree.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The message on the bottom line, if any.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Recomputes the visible rows, keeping the selection on the same path when it is still visible.
    fn rebuild(&mut self) {
        let keep = self.selected_row().map(|r| r.path.clone());
        let mut rows = Vec::new();
        self.push_children(&self.root.clone(), 0, false, &mut rows);
        self.rows = rows;
        if let Some(i) = keep.and_then(|k| self.rows.iter().position(|r| r.path == k)) {
            self.sel = i;
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
    }

    /// Adds `dir`'s rows and those of its open folders. Everything inside an ignored folder
    /// is ignored too, as in git, though gitignore rules only name the folder.
    fn push_children(&self, dir: &Path, depth: usize, ignored: bool, out: &mut Vec<Row>) {
        for mut row in self.list(dir, depth) {
            row.ignored |= ignored;
            let open = row.is_dir && self.is_open(&row.path);
            let (path, row_ignored) = (row.path.clone(), row.ignored);
            out.push(row);
            if open {
                self.push_children(&path, depth + 1, row_ignored, out);
            }
        }
    }

    fn list(&self, dir: &Path, depth: usize) -> Vec<Row> {
        if self.changes_only {
            return self.list_changed(dir, depth);
        }
        let mut walk = ignore::WalkBuilder::new(dir);
        walk.max_depth(Some(1)).hidden(false).ignore(false).git_global(self.env.global_gitignore);
        let mut rows: Vec<Row> = walk
            .build()
            .filter_map(Result::ok)
            .filter(|e| e.depth() == 1 && e.file_name() != ".git")
            .map(|e| Row {
                name: printable(&e.file_name().to_string_lossy()),
                is_dir: e.path().is_dir(),
                path: e.path().to_path_buf(),
                depth,
                ignored: false,
            })
            .collect();
        if self.show_ignored {
            // Everything else in the folder is what gitignore hides.
            let mut all = ignore::WalkBuilder::new(dir);
            all.max_depth(Some(1)).standard_filters(false);
            for e in all.build().filter_map(Result::ok).filter(|e| e.depth() == 1 && e.file_name() != ".git") {
                if !rows.iter().any(|r| r.path == e.path()) {
                    rows.push(Row {
                        name: printable(&e.file_name().to_string_lossy()),
                        is_dir: e.path().is_dir(),
                        path: e.path().to_path_buf(),
                        depth,
                        ignored: true,
                    });
                }
            }
        }
        self.add_ghosts(dir, depth, &mut rows);
        sort_rows(&mut rows);
        rows
    }

    /// The changed files directly inside `dir`, and the folders leading to the others.
    fn list_changed(&self, dir: &Path, depth: usize) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        for changed in self.changed_files() {
            let Ok(rest) = changed.strip_prefix(dir) else { continue };
            let Some(first) = rest.components().next() else { continue };
            let path = dir.join(first);
            if rows.iter().any(|r| r.path == path) {
                continue;
            }
            rows.push(Row {
                name: printable(&first.as_os_str().to_string_lossy()),
                is_dir: path != changed,
                path,
                depth,
                ignored: false,
            });
        }
        sort_rows(&mut rows);
        rows
    }

    /// Every file that differs from the baseline under the project root, untracked ones included.
    fn changed_files(&self) -> impl Iterator<Item = &Path> {
        self.git.files.keys().filter(|p| p.starts_with(&self.root) && **p != self.root).map(PathBuf::as_path)
    }

    /// Adds rows for deleted, uncommitted files (and folders that only held them) directly inside `dir`.
    fn add_ghosts(&self, dir: &Path, depth: usize, rows: &mut Vec<Row>) {
        for deleted in self.git.deleted_under(dir) {
            let Ok(rest) = deleted.strip_prefix(dir) else { continue };
            let Some(first) = rest.components().next() else { continue };
            let path = dir.join(first);
            if path.exists() || rows.iter().any(|r| r.path == path) {
                continue;
            }
            rows.push(Row {
                name: printable(&first.as_os_str().to_string_lossy()),
                is_dir: path != deleted,
                path,
                depth,
                ignored: false,
            });
        }
    }

    /// `PROJECT · branch · vs <baseline> · changed only (N) · paused`, each part only when it applies.
    fn header(&self) -> Line<'static> {
        let name = self.root.file_name().map(|n| printable(&n.to_string_lossy().to_uppercase())).unwrap_or_default();
        let mut spans = vec![Span::raw(name)];
        let sep = || Span::raw(" · ");
        if let Some(branch) = &self.git.branch {
            spans.extend([sep(), Span::raw(printable(branch))]);
            let baseline = match &self.git.base {
                Some(base) => Span::styled(
                    format!("vs {} @ {}", printable(&base.branch), base.short),
                    Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
                ),
                None => Span::raw("vs HEAD"),
            };
            spans.extend([sep(), baseline]);
        }
        if self.changes_only {
            spans.extend([
                sep(),
                Span::styled(format!("changed only ({})", self.changed_files().count()), Style::new().fg(Color::Cyan)),
            ]);
        }
        if self.terminal.is_some() && !self.following {
            spans.extend([sep(), Span::raw("paused")]);
        }
        Line::from(spans)
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let width = area.width as usize;
        let mut lines = vec![self.header()];
        let footer = usize::from(self.message.is_some());
        self.height = (area.height as usize).saturating_sub(1 + footer);
        if self.sel < self.offset {
            self.offset = self.sel;
        } else if self.height > 0 && self.sel >= self.offset + self.height {
            self.offset = self.sel + 1 - self.height;
        }
        for (i, row) in self.rows.iter().enumerate().skip(self.offset).take(self.height) {
            let chevron = match (row.is_dir, self.is_open(&row.path)) {
                (true, true) => "⌄ ",
                (true, false) => "› ",
                (false, _) => "  ",
            };
            let prefix = format!("{}{chevron}", "│ ".repeat(row.depth));
            let icon = self.env.icons.then(|| {
                let (glyph, colour) = if row.is_dir {
                    crate::icons::folder(self.is_open(&row.path))
                } else {
                    crate::icons::file(&row.name)
                };
                Span::styled(format!("{glyph} "), Style::new().fg(colour))
            });
            let (style, mark) = match (self.git.files.get(&row.path), self.git.dirs.get(&row.path)) {
                (Some(s), _) => (style_for(s.kind), s.kind.letter()),
                (None, Some(&kind)) if row.is_dir => (style_for(kind).remove_modifier(Modifier::CROSSED_OUT), '●'),
                _ if row.ignored => (Style::new().fg(Color::DarkGray), ' '),
                _ => (Style::new(), ' '),
            };
            let mut counts = match self.git.counts.get(&row.path) {
                Some(c) if self.show_counts && !row.is_dir => count_spans(*c),
                _ => Vec::new(),
            };
            let name_width =
                Span::raw(&prefix).width() + icon.as_ref().map_or(0, Span::width) + Span::raw(&row.name).width();
            let counts_width: usize = counts.iter().map(Span::width).sum::<usize>() + 1;
            // Counts never squeeze the name: they need a space on either side of them to show.
            if counts.is_empty() || name_width + 1 + counts_width + 1 > width {
                counts.clear();
            } else {
                counts.push(Span::raw(" "));
            }
            let used = name_width + counts.iter().map(Span::width).sum::<usize>() + 1;
            let pad = " ".repeat(width.saturating_sub(used));
            let mut spans = vec![
                Span::styled(prefix, Style::new().fg(Color::DarkGray)),
                icon.unwrap_or_default(),
                Span::styled(row.name.clone(), style),
                Span::raw(pad),
            ];
            spans.extend(counts);
            spans.push(Span::styled(mark.to_string(), style.remove_modifier(Modifier::CROSSED_OUT)));
            let mut line = Line::from(spans);
            if i == self.sel {
                line = line.style(Style::new().add_modifier(Modifier::REVERSED));
            }
            lines.push(line);
        }
        if let Some(msg) = &self.message {
            lines.resize(area.height.saturating_sub(1) as usize, Line::default());
            lines.push(Line::styled(printable(msg), Style::new().fg(Color::DarkGray)));
        }
        frame.render_widget(Paragraph::new(lines), area);
        if let Some(f) = self.finder.as_mut() {
            let body = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
            f.draw(frame, body, &self.git, self.show_counts, self.env.icons);
        }
        if self.help.open {
            self.help.draw(frame, &self.keymap);
        }
    }
}

/// Folders first, then by name, ignoring case.
fn sort_rows(rows: &mut [Row]) {
    rows.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

/// `+N −M` for a file's line counts, leaving out a side that is zero.
pub(crate) fn count_spans(c: git::Counts) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    if c.added > 0 {
        spans.push(Span::styled(format!("+{}", c.added), Style::new().fg(Color::Green)));
    }
    if c.removed > 0 {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(format!("−{}", c.removed), Style::new().fg(Color::Red)));
    }
    spans
}

/// VS Code's git decoration colours, in the terminal's 16-colour palette.
pub(crate) fn style_for(kind: Kind) -> Style {
    let s = Style::new();
    match kind {
        Kind::Untracked | Kind::Added | Kind::Renamed => s.fg(Color::Green),
        Kind::Modified => s.fg(Color::Yellow),
        Kind::Deleted => s.fg(Color::Red).add_modifier(Modifier::CROSSED_OUT),
        Kind::Conflict => s.fg(Color::LightRed).add_modifier(Modifier::BOLD),
    }
}

/// The key help over the whole pane: every action with its current keys. When the pane is
/// shorter than the list, it scrolls.
#[derive(Debug, Default)]
pub(crate) struct Help {
    pub open: bool,
    scroll: usize,
    /// How far it can scroll, as of the last draw; 0 when everything fits.
    max: usize,
    /// Rows of bindings on screen, as of the last draw.
    page: usize,
}

impl Help {
    pub fn show(&mut self) {
        *self = Help { open: true, ..Help::default() };
    }

    /// A key while the help is open: when the list doesn't fit, j / k, the arrows, space and
    /// page up / down scroll it; any other key (every key, when it fits) closes it.
    pub fn key(&mut self, key: KeyEvent) {
        let page = self.page.max(1);
        let to = match key.code {
            _ if self.max == 0 => None,
            KeyCode::Char('j') | KeyCode::Down => Some(self.scroll + 1),
            KeyCode::Char('k') | KeyCode::Up => Some(self.scroll.saturating_sub(1)),
            KeyCode::Char(' ') | KeyCode::PageDown => Some(self.scroll + page),
            KeyCode::PageUp => Some(self.scroll.saturating_sub(page)),
            _ => None,
        };
        match to {
            Some(to) => self.scroll = to.min(self.max),
            None => self.open = false,
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, keymap: &crate::keys::Keymap) {
        let area = frame.area();
        let bindings = keymap.bindings();
        let keys_width = bindings
            .iter()
            .map(|(_, k, _)| if k.is_empty() { 4 } else { crate::text::width(&k.join(" ")) })
            .max()
            .unwrap_or(0)
            .min(area.width as usize / 2);
        let rows = (area.height as usize).saturating_sub(1);
        self.page = rows;
        self.max = bindings.len().saturating_sub(rows);
        self.scroll = self.scroll.min(self.max);
        let title = if self.max > 0 {
            "Keys — j/k scroll, any other key closes; change them in keys.conf (twig keys)"
        } else {
            "Keys — any key closes this; change them in keys.conf (twig keys)"
        };
        let mut lines = vec![Line::styled(title, Style::new().add_modifier(Modifier::BOLD))];
        for (_, keys, desc) in bindings.into_iter().skip(self.scroll).take(rows) {
            let keys = if keys.is_empty() { "none".to_string() } else { keys.join(" ") };
            let pad = keys_width.saturating_sub(crate::text::width(&keys));
            lines.push(Line::from(vec![
                Span::styled(format!("{keys}{}  ", " ".repeat(pad)), Style::new().fg(Color::Cyan)),
                Span::raw(desc),
            ]));
        }
        frame.render_widget(ratatui::widgets::Clear, area);
        frame.render_widget(Paragraph::new(lines), area);
    }
}
