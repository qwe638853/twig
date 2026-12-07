mod support;

use ratatui::style::Color;
use support::{Repo, Tree};
use twig::state::{State, load, save};
use twig::tree::Msg;

fn edited() -> Repo {
    let repo = Repo::new();
    repo.write(".gitignore", "target/\n*.log\n").write("a.txt", "one\n").commit_all();
    repo.write("a.txt", "two\n").write("target/out", "").write("run.log", "");
    repo
}

fn state_file() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("twig/state.json");
    (dir, path)
}

#[test]
fn line_count_visibility_is_remembered() {
    let repo = edited();
    let (_d, state) = state_file();
    let mut tree = Tree::open_with_state(repo.path(), &state);

    tree.press("n");
    let mut again = Tree::open_with_state(repo.path(), &state);

    assert!(!again.row("a.txt").contains('+'), "still hidden in a new tree");
    again.press("n");
    let mut third = Tree::open_with_state(repo.path(), &state);
    assert!(third.row("a.txt").ends_with(" +1 −1 M"));
}

#[test]
fn i_shows_ignored_files_dimmed_and_is_remembered() {
    let repo = edited();
    let (_d, state) = state_file();
    let mut tree = Tree::open_with_state(repo.path(), &state);
    assert_eq!(tree.rows(), vec![".gitignore", "a.txt"]);

    tree.press("i");
    assert_eq!(tree.rows(), vec!["› target", ".gitignore", "a.txt", "run.log"]);
    assert_eq!(tree.colour_of("run.log"), Color::DarkGray);
    tree.press_all(&["g", "l"]); // open target: everything in it is ignored too
    assert_eq!(tree.colour_of("out"), Color::DarkGray);

    let mut again = Tree::open_with_state(repo.path(), &state);
    assert_eq!(again.rows(), vec!["› target", ".gitignore", "a.txt", "run.log"]);
    again.press("i");
    assert_eq!(again.rows(), vec![".gitignore", "a.txt"]);
}

#[test]
fn the_width_rex_reports_after_a_resize_is_saved() {
    let repo = edited();
    let (_d, state) = state_file();
    let mut tree = Tree::open_with_state(repo.path(), &state);

    tree.send(Msg::Width(0.3));

    assert_eq!(load(&state).width, Some(0.3));
    tree.send(Msg::Width(7.0));
    assert_eq!(load(&state).width, Some(0.3), "nonsense is ignored");
}

#[test]
fn the_baseline_and_changes_view_are_never_remembered() {
    let repo = edited();
    let (_d, state) = state_file();
    let mut tree = Tree::open_with_state(repo.path(), &state);

    tree.press_all(&["c", "b", "n"]);
    let mut again = Tree::open_with_state(repo.path(), &state);

    assert!(again.header().ends_with("vs HEAD"));
    assert!(!again.header().contains("changed only"));
    let text = std::fs::read_to_string(&state).unwrap();
    assert!(!text.contains("changes") && !text.contains("base"), "{text}");
}

#[test]
fn a_missing_or_corrupt_file_means_defaults() {
    let (_d, state) = state_file();
    assert_eq!(load(&state), State::default());

    std::fs::create_dir_all(state.parent().unwrap()).unwrap();
    for junk in ["{not json", "[]", "{\"width\": \"wide\", \"line_counts\": 3}", "{\"width\": 0.01}"] {
        std::fs::write(&state, junk).unwrap();
        assert_eq!(load(&state), State::default(), "{junk}");
    }

    let repo = edited();
    std::fs::write(&state, "\0\0garbage").unwrap();
    let mut tree = Tree::open_with_state(repo.path(), &state);
    assert!(tree.row("a.txt").ends_with(" +1 −1 M"), "the tree starts with defaults");
}

#[test]
fn saving_writes_the_whole_file_and_reads_back() {
    let (_d, state) = state_file();
    let s = State { width: Some(0.35), line_counts: false, ignored: true };

    save(&state, &s).unwrap();

    assert_eq!(load(&state), s);
    let leftovers: Vec<_> = std::fs::read_dir(state.parent().unwrap()).unwrap().collect();
    assert_eq!(leftovers.len(), 1, "no temporary file left behind");
}

mod resized_by_hand {
    use twig::rex::{TreeSplit, resized_by_hand};

    fn split(id: &str, blocks: &[&str], ratio: f64) -> TreeSplit {
        let mut blocks: Vec<String> = blocks.iter().map(|b| b.to_string()).collect();
        blocks.sort();
        TreeSplit { split_id: id.into(), blocks, ratio }
    }

    #[test]
    fn dragging_the_divider_or_ctrl_cmd_arrows_is_remembered() {
        let before = split("s1", &["tree", "term"], 0.25);
        assert!(resized_by_hand(Some(&before), &split("s1", &["tree", "term"], 0.35)));
    }

    #[test]
    fn a_new_pane_and_the_rebalancing_after_it_are_not() {
        // The terminal closed, then Cmd+D split the tree in half: a new split.
        assert!(!resized_by_hand(None, &split("s2", &["tree", "new"], 0.5)));
        assert!(!resized_by_hand(Some(&split("s1", &["tree", "term"], 0.25)), &split("s2", &["tree", "new"], 0.5)));
        // Another pane opened in the same tab and the app evened out the tree's split.
        let before = split("s1", &["tree", "term"], 0.25);
        assert!(!resized_by_hand(Some(&before), &split("s1", &["tree", "term", "viewer"], 0.5)));
    }

    #[test]
    fn nothing_changed_is_not_a_resize() {
        let before = split("s1", &["tree", "term"], 0.25);
        assert!(!resized_by_hand(Some(&before), &split("s1", &["tree", "term"], 0.2501)));
    }
}
