use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, new_debouncer, notify::RecursiveMode};
use twig::env::Env;
use twig::tree::{Effect, Msg, TreeApp};

const USAGE: &str = "usage: twig tree [--follow PANE] [--width RATIO] [--find] [--theme NAME] [--no-icons] [DIR]\n       twig view [--height RATIO] [--theme NAME] [--no-icons]\n       twig keys > ~/.config/twig/keys.conf\n       twig setup-rex [--remove] [--no-reload]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("tree" | "view") => {}
        Some("setup-rex") => return setup_rex(&args[1..]),
        Some("keys") => {
            print!("{}", twig::keys::template());
            return ExitCode::SUCCESS;
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("-V" | "--version") => {
            println!("twig {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    }
    if std::env::var_os("REX_BLOCK").is_none_or(|v| v.is_empty()) {
        eprintln!("twig needs Rex: run it in a Rex terminal (https://www.superlogical.com/rex)");
        return ExitCode::FAILURE;
    }
    if args[0] == "view" {
        return view(&args[1..]);
    }
    let mut dir = None;
    let mut width = None;
    let mut follow = None;
    let mut find = false;
    let mut theme = None;
    let mut icons = true;
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            // The pane to follow; used from ticket 03 on.
            "--follow" => follow = rest.next().cloned(),
            "--find" => find = true,
            "--theme" => theme = rest.next().cloned(),
            "--no-icons" => icons = false,
            "--width" => width = rest.next().and_then(|w| w.parse::<f64>().ok()).filter(|w| (0.05..=0.95).contains(w)),
            s if s.starts_with('-') => {
                eprintln!("twig: unknown option {s}\n{USAGE}");
                return ExitCode::FAILURE;
            }
            s => dir = Some(PathBuf::from(s)),
        }
    }
    let dir = dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()));
    // The width the tree was last left at beats the one it was opened with.
    let saved = twig::state::path().map(|p| twig::state::load(&p)).and_then(|s| s.width);
    if let Some(ratio) = saved.or(width) {
        settle_split("horizontal", ratio);
    }
    match run_tree(&dir, follow.as_deref(), find, theme, icons) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("twig: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What the tree asks of its tab's viewer, in order.
enum ViewerJob {
    Open(twig::tree::Open),
    Baseline(Option<twig::protocol::BaseRef>),
}

fn run_tree(
    dir: &std::path::Path,
    follow: Option<&str>,
    find: bool,
    theme: Option<String>,
    icons: bool,
) -> std::io::Result<()> {
    let mut env = Env::from_user();
    env.icons &= icons;
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut app = TreeApp::new(dir, &env);
    if let Some(path) = twig::state::path() {
        app = app.with_state_file(path);
    }
    if find {
        app = app.finding();
    }

    // Draw before setting anything else up: watching a large tree takes a while, and the
    // tree should appear at once (target: within 100 ms).
    let mut terminal = ratatui::init();
    let _ = {
        use std::io::Write;
        std::io::stdout().write_all(twig::input::MOUSE_ON.as_bytes())
    };
    // Unambiguous keys (kitty keyboard protocol): Esc at once, cmd+ and alt+ bindable.
    // Terminals without it ignore the request.
    let _ = ratatui::crossterm::execute!(
        std::io::stdout(),
        ratatui::crossterm::event::PushKeyboardEnhancementFlags(
            ratatui::crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
        )
    );
    if let Err(e) = terminal.draw(|f| app.draw(f)) {
        ratatui::restore();
        return Err(e);
    }
    // Kept alive for the life of the tree; dropping it stops `rex events`.
    let _follower = match follow {
        Some(block) => {
            app = app.following(block);
            twig::rex::follow(block, tx.clone()).ok()
        }
        None => None,
    };

    // Keyboard, mouse and resize events.
    let input_tx = tx.clone();
    thread::spawn(move || {
        while let Ok(ev) = ratatui::crossterm::event::read() {
            if input_tx.send(Msg::Input(ev)).is_err() {
                break;
            }
        }
    });

    // Git runs off the UI thread; a burst of requests becomes one run.
    let (git_tx, git_rx) = mpsc::channel::<(PathBuf, twig::git::Against)>();
    let snap_tx = tx.clone();
    let git_env = env.clone();
    thread::spawn(move || {
        let mut lines = twig::git::LineCache::default();
        while let Ok(mut job) = git_rx.recv() {
            while let Ok(newer) = git_rx.try_recv() {
                job = newer;
            }
            if let Some(msg) = twig::tree::run_effect(Effect::RefreshGit(job.0, job.1), &git_env, &mut lines)
                && snap_tx.send(msg).is_err()
            {
                break;
            }
        }
    });

    let _keys_watch = watch_keys_conf(tx.clone(), Msg::KeysConf);

    // After the pane is resized and has stayed put for half a second, look at the tree's split
    // in Rex. Only a resize by hand (same panes, same split, a new share) is remembered as the
    // width; a pane opening or closing, and the Mac app evening out the splits after it, isn't.
    // The first seconds only set the starting point, while the width set at start is still
    // being re-applied over the Mac app's rebalancing.
    let (resized_tx, resized_rx) = mpsc::channel::<()>();
    let width_tx = tx.clone();
    let started = std::time::Instant::now();
    let me = std::env::var("REX_BLOCK").unwrap_or_default();
    thread::spawn(move || {
        // The starting point: the tree's split once the width set at start has settled.
        let settled = started + Duration::from_secs(3);
        while let Some(left) = settled.checked_duration_since(std::time::Instant::now()) {
            if let Err(mpsc::RecvTimeoutError::Disconnected) = resized_rx.recv_timeout(left) {
                return;
            }
        }
        let mut seen = twig::rex::read_tree_split(&me, "horizontal");
        while resized_rx.recv().is_ok() {
            while resized_rx.recv_timeout(Duration::from_millis(500)).is_ok() {}
            let now = twig::rex::read_tree_split(&me, "horizontal");
            if let Some(now) = &now
                && twig::rex::resized_by_hand(seen.as_ref(), now)
                && width_tx.send(Msg::Width(now.ratio)).is_err()
            {
                return;
            }
            seen = now;
        }
    });

    // Opening files in the viewer, one at a time, so two quick opens can't start two viewers.
    let (view_tx, view_rx) = mpsc::channel::<ViewerJob>();
    let notice_tx = tx.clone();
    let tree_block = std::env::var("REX_BLOCK").unwrap_or_default();
    let followed = follow.map(str::to_string);
    thread::spawn(move || {
        let link =
            twig::rex::ViewerLink { tree: &tree_block, terminal: followed.as_deref(), theme: theme.as_deref(), icons };
        let mut base = None;
        // The viewer last reached; baseline updates go only there and never open one.
        let mut socket: Option<PathBuf> = None;
        while let Ok(job) = view_rx.recv() {
            match job {
                ViewerJob::Open(open) => {
                    let req = if open.edit {
                        twig::protocol::Request::Edit { path: open.path, line: open.line }
                    } else {
                        twig::protocol::Request::Open {
                            path: open.path,
                            line: open.line,
                            diff: open.diff,
                            base: base.clone(),
                        }
                    };
                    match twig::rex::open_in_viewer(&link, &req, open.focus) {
                        Ok(s) => socket = Some(s),
                        Err(why) => {
                            if notice_tx.send(Msg::Notice(why)).is_err() {
                                break;
                            }
                        }
                    }
                }
                ViewerJob::Baseline(new) => {
                    if new == base {
                        continue;
                    }
                    base = new;
                    if let Some(s) = &socket
                        && twig::protocol::send(s, &twig::protocol::Request::Baseline { base: base.clone() }).is_err()
                    {
                        socket = None;
                    }
                }
            }
        }
    });

    // File-system events, debounced. Kept alive for the life of the tree.
    let fs_tx = tx.clone();
    let watched = std::sync::Arc::new(std::sync::Mutex::new(app.root().to_path_buf()));
    let watch_root = watched.clone();
    let watcher = new_debouncer(Duration::from_millis(250), move |res: DebounceEventResult| {
        let paths: Vec<PathBuf> = match res {
            Ok(DebouncedEventBatch::Events(events)) => events.into_iter().map(|e| e.path).collect(),
            // The OS dropped events: treat the whole root as changed.
            Ok(DebouncedEventBatch::Rescan) => vec![watch_root.lock().map(|r| r.clone()).unwrap_or_default()],
            Ok(_) | Err(_) => return,
        };
        if !paths.is_empty() {
            let _ = fs_tx.send(Msg::FsChanged(paths));
        }
    });
    // Without a watcher the tree still works; it just doesn't refresh by itself.
    let mut watcher = match watcher {
        Ok(mut w) => {
            if let Err(e) = w.watcher().watch(app.root(), RecursiveMode::Recursive) {
                app.handle(Msg::Notice(format!("not watching for changes: {e}")));
            }
            Some(w)
        }
        Err(e) => {
            app.handle(Msg::Notice(format!("not watching for changes: {e}")));
            None
        }
    };

    let result = (|| -> std::io::Result<()> {
        loop {
            for effect in app.take_effects() {
                match effect {
                    Effect::RefreshGit(root, against) => {
                        let _ = git_tx.send((root, against));
                    }
                    Effect::ListFiles(_) => {
                        let tx = tx.clone();
                        let env = env.clone();
                        let mut none = twig::git::LineCache::default();
                        thread::spawn(move || {
                            if let Some(msg) = twig::tree::run_effect(effect, &env, &mut none) {
                                let _ = tx.send(msg);
                            }
                        });
                    }
                    Effect::Open(open) => {
                        let _ = view_tx.send(ViewerJob::Open(open));
                    }
                    Effect::Baseline(base) => {
                        let _ = view_tx.send(ViewerJob::Baseline(base));
                    }
                    Effect::SendText(block, text) => {
                        thread::spawn(move || twig::actions::send_text(&block, &text));
                    }
                    Effect::Copy(text) => twig::actions::copy(&text, &mut std::io::stdout()),
                    Effect::ShowInFileManager(path) => {
                        spawn_noticed(&tx, Msg::Notice, move || twig::actions::show_in_file_manager(&path));
                    }
                    Effect::OpenDefault(path) => {
                        spawn_noticed(&tx, Msg::Notice, move || twig::actions::open_default(&path));
                    }
                    Effect::Watch(root) => {
                        if let (Ok(mut current), Some(w)) = (watched.lock(), watcher.as_mut()) {
                            let _ = w.watcher().unwatch(&current);
                            let _ = w.watcher().watch(&root, RecursiveMode::Recursive);
                            *current = root;
                        }
                    }
                }
            }
            terminal.draw(|f| app.draw(f))?;
            let Ok(msg) = rx.recv() else { return Ok(()) };
            let mut resized = matches!(msg, Msg::Input(ratatui::crossterm::event::Event::Resize(..)));
            app.handle(msg);
            while let Ok(msg) = rx.try_recv() {
                resized |= matches!(msg, Msg::Input(ratatui::crossterm::event::Event::Resize(..)));
                app.handle(msg);
            }
            if resized {
                let _ = resized_tx.send(());
            }
            if app.should_quit() {
                return Ok(());
            }
        }
    })();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::PopKeyboardEnhancementFlags);
    let _ = {
        use std::io::Write;
        std::io::stdout().write_all(twig::input::MOUSE_OFF.as_bytes())
    };
    ratatui::restore();
    result
}

fn setup_rex(args: &[String]) -> ExitCode {
    let reload = !args.iter().any(|a| a == "--no-reload");
    let Some(init) = twig::setup::init_path() else {
        eprintln!("twig: can't find the Rex config directory; set REX_CONFIG");
        return ExitCode::FAILURE;
    };
    let bin = match std::env::current_exe().and_then(|p| p.canonicalize()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("twig: can't find my own path: {e}");
            return ExitCode::FAILURE;
        }
    };
    let remove = args.iter().any(|a| a == "--remove");
    let done = if remove { twig::setup::uninstall(&init) } else { twig::setup::install(&init, &bin) };
    if let Err(e) = done {
        eprintln!("twig: {}: {e}", init.display());
        return ExitCode::FAILURE;
    }
    println!("twig: {} {}", if remove { "removed from" } else { "installed into" }, init.display());
    if reload {
        match std::process::Command::new("rex").args(["config", "reload"]).status() {
            Ok(s) if s.success() && remove => println!("twig: Rex reloaded."),
            Ok(s) if s.success() => println!("twig: Rex reloaded. Press Cmd+Shift+E to open the tree."),
            _ => println!("twig: run `rex config reload` to load it."),
        }
    }
    ExitCode::SUCCESS
}

/// Reads, and when it differs from `r`, sets the share taken by pane `b` of the split of
/// direction `d` that it is the first half of.
const SET_RATIO: &str = r#"
local me, want, dir = rex.args.b, rex.args.r, rex.args.d
local function first(n) if n.block_id then return n.block_id end return first(n.split.before) end
local function find(n)
  if not n or not n.split then return nil end
  local s = n.split
  if s.direction == dir and s.before.block_id == me then return s end
  return find(s.before) or find(s.after)
end
for _, w in ipairs(rex.session.view{}.windows or {}) do
  for _, l in ipairs(w.layers or {}) do
    local s = find(l.layout)
    if s then
      if math.abs((s.ratio or 0) - want) > 0.01 then
        rex.session.resize_pane{ direction = dir, before_block_id = me,
                                 after_block_id = first(s.after), ratio = want }
      end
      return { ratio = s.ratio }
    end
  end
end
"#;

/// The Rex Mac app evens out a tab's splits when a pane opens, overriding the ratio a pane
/// was created with: the server keeps 0.25 in a session no app is viewing, but in a viewed tab
/// the split reads 0.5 within ~20 ms, for `rex split --ratio` too. The likely cause is the app's
/// "Autobalance splits" setting, which keeps only dividers dragged by hand (not yet verified).
/// A resize sent after the balancing sticks, so re-apply the width a few times while it settles.
fn settle_split(direction: &'static str, ratio: f64) {
    let Some(me) = std::env::var_os("REX_BLOCK") else { return };
    thread::spawn(move || {
        for wait in [300, 700, 1000] {
            thread::sleep(Duration::from_millis(wait));
            let _ = std::process::Command::new("rex")
                .args(["do", "-e", SET_RATIO])
                .arg(format!("b={}", me.to_string_lossy()))
                .arg(format!("r={ratio}"))
                .arg(format!("d={direction}"))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    });
}

fn view(args: &[String]) -> ExitCode {
    let mut height = None;
    let mut theme = None;
    let mut icons = true;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--theme" => theme = rest.next().cloned(),
            "--no-icons" => icons = false,
            "--height" => {
                height = rest.next().and_then(|h| h.parse::<f64>().ok()).filter(|h| (0.05..=0.95).contains(h))
            }
            s => {
                eprintln!("twig: unexpected {s}\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(ratio) = height {
        settle_split("vertical", ratio);
    }
    match run_viewer(theme, icons) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("twig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_viewer(theme: Option<String>, icons: bool) -> std::io::Result<()> {
    use twig::viewer::{Effect, Msg, ViewerApp};
    let me = std::env::var("REX_BLOCK").unwrap_or_default();
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut env = Env::from_user();
    env.icons &= icons;
    let mut app = ViewerApp::new(&env).with_theme(theme);
    let _keys_watch = watch_keys_conf(tx.clone(), Msg::KeysConf);

    // Requests from trees, through the socket named after this pane.
    let (req_tx, req_rx) = mpsc::channel();
    let _socket = twig::protocol::listen(&twig::protocol::socket_path(&me)?, req_tx)?;
    let fwd = tx.clone();
    thread::spawn(move || {
        while let Ok(req) = req_rx.recv() {
            if fwd.send(Msg::Request(req)).is_err() {
                break;
            }
        }
    });

    // Keys, mouse and colour-scheme reports, read by twig's own parser (see `twig::input`).
    // While the editor runs in this pane the reader must let go of the terminal, or it would
    // take the editor's keys: it waits in poll() on stdin and a pipe, and a byte on the pipe
    // pauses it until told to go on.
    let input_tx = tx.clone();
    let mut fds = [0; 2];
    // SAFETY: pipe() fills the two-element array it is given.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let (pause_r, pause_w) = (fds[0], fds[1]);
    let (paused_tx, paused_rx) = mpsc::channel::<()>();
    let (resume_tx, resume_rx) = mpsc::channel::<()>();
    let winch_r = notify_on_resize()?;
    thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let mut polled = [
                libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: pause_r, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: winch_r, events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: three valid pollfds; no timeout, so this only wakes on input.
            if unsafe { libc::poll(polled.as_mut_ptr(), 3, -1) } < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if polled[2].revents != 0 {
                let mut drain = [0u8; 64];
                // SAFETY: reading into the drain buffer, at most its length; the pipe doesn't block.
                while unsafe { libc::read(winch_r, drain.as_mut_ptr().cast(), drain.len()) } > 0 {}
                let (w, h) = ratatui::crossterm::terminal::size().unwrap_or((0, 0));
                if input_tx.send(Msg::Input(ratatui::crossterm::event::Event::Resize(w, h))).is_err() {
                    return;
                }
                continue;
            }
            if polled[1].revents != 0 {
                let mut b = [0u8; 1];
                // SAFETY: reading one byte into a one-byte buffer.
                unsafe { libc::read(pause_r, b.as_mut_ptr().cast(), 1) };
                buf.clear();
                if paused_tx.send(()).is_err() || resume_rx.recv().is_err() {
                    break;
                }
                continue;
            }
            // SAFETY: reading into the chunk buffer, at most its length.
            let n = unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) };
            if n <= 0 {
                break;
            }
            let n = n as usize;
            buf.extend_from_slice(&chunk[..n]);
            // A read can end on the ESC that starts a sequence, its rest still on the way; only
            // an ESC with nothing after it for a moment is the Esc key.
            let more = buf.last() == Some(&0x1b) && stdin_ready_within(25);
            let (inputs, used) = twig::input::parse(&buf, more);
            buf.drain(..used);
            for input in inputs {
                let msg = match input {
                    twig::input::Input::Event(ev) => Msg::Input(ev),
                    twig::input::Input::Scheme(s) => Msg::Scheme(s),
                };
                if input_tx.send(msg).is_err() {
                    return;
                }
            }
        }
    });

    // The folders of open files, debounced; editors often save by renaming over the file.
    let fs_tx = tx.clone();
    let mut watcher = new_debouncer(Duration::from_millis(150), move |res: DebounceEventResult| {
        if let Ok(DebouncedEventBatch::Events(events)) = res {
            let paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
            if !paths.is_empty() {
                let _ = fs_tx.send(Msg::FsChanged(paths));
            }
        }
    })
    .map_err(std::io::Error::other)?;
    let mut watched: Vec<PathBuf> = Vec::new();

    let mut terminal = ratatui::init();
    {
        use std::io::Write;
        let _ = std::io::stdout().write_all(twig::input::MOUSE_ON.as_bytes());
        let _ = std::io::stdout().write_all(twig::input::REPORT_SCHEME_ON.as_bytes());
        let _ = std::io::stdout().write_all(twig::input::KEYBOARD_ON.as_bytes());
        let _ = std::io::stdout().flush();
    }
    let result = (|| -> std::io::Result<()> {
        loop {
            for effect in app.take_effects() {
                match effect {
                    Effect::Watch(dirs) => {
                        for d in watched.iter().filter(|d| !dirs.contains(d)) {
                            let _ = watcher.watcher().unwatch(d);
                        }
                        for d in dirs.iter().filter(|d| !watched.contains(d)) {
                            let _ = watcher.watcher().watch(d, RecursiveMode::NonRecursive);
                        }
                        watched = dirs;
                    }
                    Effect::FocusTree => {
                        let me = me.clone();
                        thread::spawn(move || twig::rex::focus_labelled(&me, "twig"));
                    }
                    Effect::OpenDefault(path) => {
                        spawn_noticed(&tx, Msg::Notice, move || twig::actions::open_default(&path));
                    }
                    Effect::Edit(path, line) => {
                        // Take the terminal back from the input reader, hand it to the editor,
                        // then set everything up again and show the file as the editor left it.
                        {
                            use std::io::Write;
                            let _ = std::io::stdout().write_all(&app.release_graphics());
                        }
                        // SAFETY: writing one byte from a one-byte buffer to our own pipe.
                        unsafe { libc::write(pause_w, b"p".as_ptr().cast(), 1) };
                        let _ = paused_rx.recv();
                        {
                            use std::io::Write;
                            let _ = std::io::stdout().write_all(twig::input::REPORT_SCHEME_OFF.as_bytes());
                            let _ = std::io::stdout().write_all(twig::input::KEYBOARD_OFF.as_bytes());
                            let _ = std::io::stdout().write_all(twig::input::MOUSE_OFF.as_bytes());
                        }
                        ratatui::restore();
                        let editor = std::env::var("EDITOR").ok();
                        let cmd = twig::actions::editor_command(editor.as_deref(), twig::actions::on_path, &path, line);
                        let ran = std::process::Command::new(&cmd[0]).args(&cmd[1..]).status();
                        terminal = ratatui::init();
                        {
                            use std::io::Write;
                            let _ = std::io::stdout().write_all(twig::input::MOUSE_ON.as_bytes());
                            let _ = std::io::stdout().write_all(twig::input::REPORT_SCHEME_ON.as_bytes());
                            let _ = std::io::stdout().write_all(twig::input::KEYBOARD_ON.as_bytes());
                            let _ = std::io::stdout().flush();
                        }
                        let _ = terminal.clear();
                        let _ = resume_tx.send(());
                        app.handle(Msg::FsChanged(vec![path]));
                        if let Err(e) = ran {
                            app.handle(Msg::Notice(format!("can't run {}: {e}", cmd[0].to_string_lossy())));
                        }
                    }
                }
            }
            if let Ok(size) = ratatui::crossterm::terminal::window_size()
                && size.columns > 0
                && size.rows > 0
            {
                app.set_cell_size(u32::from(size.width / size.columns), u32::from(size.height / size.rows));
            }
            terminal.draw(|f| app.draw(f))?;
            let graphics = app.take_graphics();
            if !graphics.is_empty() {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(&graphics);
                let _ = out.flush();
            }
            let Ok(msg) = rx.recv() else { return Ok(()) };
            let mut resized = false;
            for msg in std::iter::once(msg).chain(std::iter::from_fn(|| rx.try_recv().ok())) {
                resized |= matches!(msg, Msg::Input(ratatui::crossterm::event::Event::Resize(..)));
                app.handle(msg);
            }
            if app.should_quit() {
                return Ok(());
            }
            // Draw every cell again: the terminal may have cut lines while the pane was
            // narrower, and a pane narrowed and widened back looks unchanged to ratatui.
            if resized {
                terminal.clear()?;
            }
        }
    })();
    {
        use std::io::Write;
        let _ = std::io::stdout().write_all(&app.release_graphics());
        let _ = std::io::stdout().write_all(twig::input::REPORT_SCHEME_OFF.as_bytes());
        let _ = std::io::stdout().write_all(twig::input::KEYBOARD_OFF.as_bytes());
        let _ = std::io::stdout().write_all(twig::input::MOUSE_OFF.as_bytes());
    }
    ratatui::restore();
    result
}

/// The read end of a pipe that gets a byte whenever the pane is resized (SIGWINCH). The
/// viewer reads input with its own parser, so crossterm, which would watch for this, never does.
fn notify_on_resize() -> std::io::Result<i32> {
    static WRITE_END: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    extern "C" fn on_winch(_: libc::c_int) {
        let fd = WRITE_END.load(std::sync::atomic::Ordering::Relaxed);
        // SAFETY: write() is async-signal-safe; one byte from a one-byte buffer.
        unsafe { libc::write(fd, b"w".as_ptr().cast(), 1) };
    }
    let mut fds = [0; 2];
    // SAFETY: pipe() fills the two-element array it is given; fcntl() and sigaction() get
    // valid descriptors and a zeroed, then filled, sigaction.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        for fd in fds {
            libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK);
        }
        WRITE_END.store(fds[1], std::sync::atomic::Ordering::Relaxed);
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_winch as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        if libc::sigaction(libc::SIGWINCH, &action, std::ptr::null_mut()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(fds[0])
}

/// Whether stdin has bytes to read within `ms` milliseconds.
fn stdin_ready_within(ms: i32) -> bool {
    let mut polled = [libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 }];
    // SAFETY: one valid pollfd.
    unsafe { libc::poll(polled.as_mut_ptr(), 1, ms) > 0 }
}

/// The contents of `keys.conf`, or nothing when there is none (or it isn't a sane file).
/// Runs `action` on its own thread; if it fails, its reason reaches the pane's status line
/// through `notice`.
fn spawn_noticed<M: Send + 'static>(
    tx: &mpsc::Sender<M>,
    notice: fn(String) -> M,
    action: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    let tx = tx.clone();
    thread::spawn(move || {
        if let Err(why) = action() {
            let _ = tx.send(notice(why));
        }
    });
}

fn read_keys_conf() -> String {
    use std::io::Read;
    let Some(path) = twig::keys::conf_path() else { return String::new() };
    let Ok(file) = twig::image::open_regular(&path) else { return String::new() };
    let mut text = String::new();
    let _ = file.take(1024 * 1024).read_to_string(&mut text);
    text
}

/// Sends `keys.conf` now and again whenever it changes. Its folder is created if missing, so
/// a file written there later is noticed without a restart.
fn watch_keys_conf<M: Send + 'static>(
    tx: mpsc::Sender<M>,
    wrap: fn(String) -> M,
) -> Option<notify_debouncer_mini::Debouncer<notify_debouncer_mini::notify::RecommendedWatcher>> {
    let _ = tx.send(wrap(read_keys_conf()));
    let path = twig::keys::conf_path()?;
    let dir = path.parent()?.to_path_buf();
    let _ = std::fs::create_dir_all(&dir);
    let mut debouncer = new_debouncer(Duration::from_millis(200), move |res: DebounceEventResult| {
        if let Ok(DebouncedEventBatch::Events(events)) = res
            && events.iter().any(|e| e.path.file_name() == path.file_name())
        {
            let _ = tx.send(wrap(read_keys_conf()));
        }
    })
    .ok()?;
    debouncer.watcher().watch(&dir, RecursiveMode::NonRecursive).ok()?;
    Some(debouncer)
}
