use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, new_debouncer, notify::RecursiveMode};
use twig::env::Env;
use twig::tree::{Effect, Msg, TreeApp};

const USAGE: &str = "usage: twig tree [--follow PANE] [--width RATIO] [--find] [DIR]\n       twig setup-rex [--remove] [--no-reload]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("tree") => {}
        Some("setup-rex") => return setup_rex(&args[1..]),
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
    let mut dir = None;
    let mut width = None;
    let mut follow = None;
    let mut find = false;
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            // The pane to follow; used from ticket 03 on.
            "--follow" => follow = rest.next().cloned(),
            "--find" => find = true,
            "--width" => width = rest.next().and_then(|w| w.parse::<f64>().ok()).filter(|w| (0.05..=0.95).contains(w)),
            s if s.starts_with('-') => {
                eprintln!("twig: unknown option {s}\n{USAGE}");
                return ExitCode::FAILURE;
            }
            s => dir = Some(PathBuf::from(s)),
        }
    }
    let dir = dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()));
    if let Some(ratio) = width {
        settle_width(ratio);
    }
    match run_tree(&dir, follow.as_deref(), find) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("twig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_tree(dir: &std::path::Path, follow: Option<&str>, find: bool) -> std::io::Result<()> {
    let env = Env::from_user();
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut app = TreeApp::new(dir, &env);
    if find {
        app = app.finding();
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

    // File-system events, debounced. Kept alive for the life of the tree.
    let fs_tx = tx.clone();
    let watched = std::sync::Arc::new(std::sync::Mutex::new(app.root().to_path_buf()));
    let watch_root = watched.clone();
    let mut watcher = new_debouncer(Duration::from_millis(250), move |res: DebounceEventResult| {
        let paths: Vec<PathBuf> = match res {
            Ok(DebouncedEventBatch::Events(events)) => events.into_iter().map(|e| e.path).collect(),
            // The OS dropped events: treat the whole root as changed.
            Ok(DebouncedEventBatch::Rescan) => vec![watch_root.lock().map(|r| r.clone()).unwrap_or_default()],
            Ok(_) | Err(_) => return,
        };
        if !paths.is_empty() {
            let _ = fs_tx.send(Msg::FsChanged(paths));
        }
    })
    .map_err(std::io::Error::other)?;
    watcher.watcher().watch(app.root(), RecursiveMode::Recursive).map_err(std::io::Error::other)?;

    let mut terminal = ratatui::init();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::EnableMouseCapture);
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
                    // The viewer arrives with ticket 08.
                    Effect::Open(..) => {}
                    Effect::SendText(block, text) => {
                        thread::spawn(move || twig::actions::send_text(&block, &text));
                    }
                    Effect::Copy(text) => twig::actions::copy(&text, &mut std::io::stdout()),
                    Effect::ShowInFileManager(path) => {
                        thread::spawn(move || twig::actions::show_in_file_manager(&path));
                    }
                    Effect::OpenDefault(path) => {
                        thread::spawn(move || twig::actions::open_default(&path));
                    }
                    Effect::Watch(root) => {
                        if let Ok(mut current) = watched.lock() {
                            let _ = watcher.watcher().unwatch(&current);
                            let _ = watcher.watcher().watch(&root, RecursiveMode::Recursive);
                            *current = root;
                        }
                    }
                }
            }
            terminal.draw(|f| app.draw(f))?;
            let Ok(msg) = rx.recv() else { return Ok(()) };
            app.handle(msg);
            while let Ok(msg) = rx.try_recv() {
                app.handle(msg);
            }
            if app.should_quit() {
                return Ok(());
            }
        }
    })();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), ratatui::crossterm::event::DisableMouseCapture);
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

/// Reads, and when it differs from `r`, sets the share of the tab taken by the tree in pane `b`.
const SET_WIDTH: &str = r#"
local me, want = rex.args.b, rex.args.r
local function first(n) if n.block_id then return n.block_id end return first(n.split.before) end
local function find(n)
  if not n or not n.split then return nil end
  local s = n.split
  if s.direction == "horizontal" and s.before.block_id == me then return s end
  return find(s.before) or find(s.after)
end
for _, w in ipairs(rex.session.view{}.windows or {}) do
  for _, l in ipairs(w.layers or {}) do
    local s = find(l.layout)
    if s then
      if math.abs((s.ratio or 0) - want) > 0.01 then
        rex.session.resize_pane{ direction = "horizontal", before_block_id = me,
                                 after_block_id = first(s.after), ratio = want }
      end
      return { ratio = s.ratio }
    end
  end
end
"#;

/// The Rex Mac app evens out a tab's splits when a pane opens, overriding the ratio the tree
/// was created with: the server keeps 0.25 in a session no app is viewing, but in a viewed tab
/// the split reads 0.5 within ~20 ms, for `rex split --ratio` too. The likely cause is the app's
/// "Autobalance splits" setting, which keeps only dividers dragged by hand (not yet verified).
/// A resize sent after the balancing sticks, so re-apply the width a few times while it settles.
fn settle_width(ratio: f64) {
    let Some(me) = std::env::var_os("REX_BLOCK") else { return };
    thread::spawn(move || {
        for wait in [300, 700, 1000] {
            thread::sleep(Duration::from_millis(wait));
            let _ = std::process::Command::new("rex")
                .args(["do", "-e", SET_WIDTH])
                .arg(format!("b={}", me.to_string_lossy()))
                .arg(format!("r={ratio}"))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    });
}
