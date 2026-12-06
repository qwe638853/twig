mod support;

use support::{Repo, Tree};

#[test]
fn reveals_the_directory_the_followed_terminal_moves_into() {
    let repo = Repo::new();
    repo.write("src/core/deep/x.rs", "").write("src/main.rs", "").write("README.md", "");
    let mut tree = Tree::open_following(repo.path());

    tree.terminal_cd(&repo.join("src/core/deep"));

    assert_eq!(tree.rows(), vec!["⌄ src", "⌄ core", "⌄ deep", "x.rs", "main.rs", "README.md"]);
    assert_eq!(tree.selected(), "deep");
}

#[test]
fn re_roots_when_the_followed_terminal_moves_to_another_repository() {
    let first = Repo::new();
    first.write("a.txt", "").commit_all();
    let second = Repo::new();
    second.write("lib/inner/b.rs", "one\n").commit_all();
    second.write("lib/inner/b.rs", "two\n");
    let mut tree = Tree::open_following(first.path());

    tree.terminal_cd(&second.join("lib/inner"));

    let name = second.path().file_name().unwrap().to_string_lossy().to_uppercase();
    assert_eq!(tree.header(), format!("{name} · main · vs HEAD"));
    assert_eq!(tree.rows(), vec!["⌄ lib", "⌄ inner", "b.rs"]);
    assert_eq!(tree.selected(), "inner");
    assert_eq!(tree.colour_of("b.rs"), ratatui::style::Color::Yellow, "git state is read for the new root");
    assert_eq!(tree.watched(), Some(second.path()), "the runtime is asked to watch the new root");
}

#[test]
fn re_roots_at_a_plain_directory_outside_any_repository() {
    let repo = Repo::new();
    repo.write("a.txt", "");
    let plain = Repo::plain();
    plain.write("notes/todo.txt", "");
    let mut tree = Tree::open_following(repo.path());

    tree.terminal_cd(&plain.join("notes"));

    assert_eq!(tree.rows(), vec!["todo.txt"]);
}

#[test]
fn f_pauses_and_resumes_following() {
    let repo = Repo::new();
    repo.write("src/a.rs", "").write("docs/b.md", "");
    let mut tree = Tree::open_following(repo.path());

    tree.press("f");
    assert!(tree.header().ends_with("paused"), "header was {}", tree.header());
    tree.terminal_cd(&repo.join("src"));
    assert_eq!(tree.rows(), vec!["› docs", "› src"], "a paused tree doesn't move");

    tree.press("f");
    assert!(!tree.header().contains("paused"));
    tree.terminal_cd(&repo.join("src"));
    assert_eq!(tree.selected(), "src");
}

#[test]
fn a_closed_followed_terminal_stops_following_and_says_so() {
    let repo = Repo::new();
    repo.write("src/a.rs", "");
    let mut tree = Tree::open_following(repo.path());

    tree.terminal_closed();

    assert_eq!(tree.status_line(), "followed terminal closed");
    tree.terminal_cd(&repo.join("src"));
    assert_eq!(tree.rows(), vec!["› src"]);
    tree.press("j");
    assert_eq!(tree.status_line(), "followed terminal closed", "the message stays until something replaces it");
}

#[test]
fn a_tree_that_follows_nothing_ignores_f() {
    let repo = Repo::new();
    repo.write("a", "");
    let mut tree = Tree::open(repo.path());

    tree.press("f");

    assert!(!tree.header().contains("paused"));
}

#[test]
fn u_moves_the_root_up_and_selects_the_old_root() {
    let outer = Repo::plain();
    outer.write("project/a.txt", "").write("sibling/b.txt", "");
    let mut tree = Tree::open(&outer.join("project"));

    tree.press("u");

    let name = outer.path().file_name().unwrap().to_string_lossy().to_uppercase();
    assert_eq!(tree.header(), name);
    assert_eq!(tree.rows(), vec!["› project", "› sibling"]);
    assert_eq!(tree.selected(), "project");
    assert_eq!(tree.watched(), Some(outer.path()));
}

#[test]
fn capital_c_roots_the_tree_at_the_selected_folder_or_the_file_s_folder() {
    let repo = Repo::new();
    repo.write("src/core/a.rs", "").write("src/b.rs", "").write("top.txt", "");
    let mut tree = Tree::open(repo.path());

    tree.press("C"); // on src
    assert_eq!(tree.header(), "SRC · main · vs HEAD");
    assert_eq!(tree.rows(), vec!["› core", "b.rs"]);

    tree.press_all(&["j", "C"]); // on b.rs: stays rooted at src
    assert_eq!(tree.header(), "SRC · main · vs HEAD");
    assert_eq!(tree.selected(), "b.rs");
}

#[test]
fn the_same_directory_reported_again_does_not_move_the_selection() {
    let repo = Repo::new();
    repo.write("src/a.rs", "").write("docs/b.md", "");
    let mut tree = Tree::open_following(repo.path());
    tree.terminal_cd(&repo.join("src"));
    tree.press("g"); // browse away

    tree.terminal_cd(&repo.join("src")); // a command started or ended in the same directory

    assert_eq!(tree.selected(), "docs");
}

#[test]
fn a_reported_directory_that_does_not_exist_is_ignored() {
    let repo = Repo::new();
    repo.write("a.txt", "");
    let mut tree = Tree::open_following(repo.path());
    let runs = tree.git_runs();

    tree.terminal_cd(std::path::Path::new("/no/such/place/for/twig"));

    assert_eq!(tree.rows(), vec!["a.txt"]);
    assert_eq!(tree.git_runs(), runs, "no git runs for a made-up directory");
}
