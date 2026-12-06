use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, new_debouncer, notify::RecursiveMode};
use twig::env::Env;
use twig::tree::{Effect, Msg, TreeApp};

const USAGE: &str = "usage: twig tree [DIR]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("tree") => {}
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
    let dir = args.get(1).map(PathBuf::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()));
    match run_tree(&dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("twig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_tree(dir: &std::path::Path) -> std::io::Result<()> {
    let env = Env::from_user();
    let (tx, rx) = mpsc::channel::<Msg>();
    let mut app = TreeApp::new(dir, &env);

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
    let (git_tx, git_rx) = mpsc::channel::<PathBuf>();
    let snap_tx = tx.clone();
    let git_env = env.clone();
    thread::spawn(move || {
        while let Ok(mut root) = git_rx.recv() {
            while let Ok(newer) = git_rx.try_recv() {
                root = newer;
            }
            if let Some(msg) = twig::tree::run_effect(Effect::RefreshGit(root), &git_env)
                && snap_tx.send(msg).is_err()
            {
                break;
            }
        }
    });

    // File-system events, debounced. Kept alive for the life of the tree.
    let fs_tx = tx.clone();
    let watch_root = app.root().to_path_buf();
    let mut watcher = new_debouncer(Duration::from_millis(250), move |res: DebounceEventResult| {
        let paths: Vec<PathBuf> = match res {
            Ok(DebouncedEventBatch::Events(events)) => events.into_iter().map(|e| e.path).collect(),
            // The OS dropped events: treat the whole root as changed.
            Ok(DebouncedEventBatch::Rescan) => vec![watch_root.clone()],
            Ok(_) | Err(_) => return,
        };
        if !paths.is_empty() {
            let _ = fs_tx.send(Msg::FsChanged(paths));
        }
    })
    .map_err(std::io::Error::other)?;
    watcher.watcher().watch(app.root(), RecursiveMode::Recursive).map_err(std::io::Error::other)?;

    let mut terminal = ratatui::init();
    let result = (|| -> std::io::Result<()> {
        loop {
            for effect in app.take_effects() {
                match effect {
                    Effect::RefreshGit(root) => {
                        let _ = git_tx.send(root);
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
    ratatui::restore();
    result
}
