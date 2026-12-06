mod support;

use ratatui::style::{Color, Modifier};
use support::{Repo, Tree};
use twig::finder::split_line;

/// A committed project with one modified file, one untracked file and one ignored file.
fn project() -> Repo {
    let repo = Repo::new();
    repo.write(".gitignore", "target/\n")
        .write("a.txt", "one\n")
        .write("docs/d.md", "one\n")
        .write("src/b.rs", "one\n")
        .write("src/c.rs", "one\n")
        .commit_all();
    repo.write("src/c.rs", "two\n").write("z.txt", "new\n").write("target/x", "");
    repo
}

#[test]
fn slash_lists_changed_files_first_then_the_rest_alphabetically() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/");

    assert_eq!(tree.screen()[1], "/");
    assert_eq!(tree.results(), vec!["src/c.rs", "z.txt", ".gitignore", "a.txt", "docs/d.md", "src/b.rs"]);
}

#[test]
fn results_carry_the_tree_s_colours_and_line_counts() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/");

    assert_eq!(tree.colour_in("src/c.rs", "c.rs"), Color::Yellow);
    assert_eq!(tree.colour_in("src/c.rs", "src/"), Color::DarkGray, "folders are dim");
    assert!(tree.screen()[2].ends_with(" +1 −1 M"), "{}", tree.screen()[2]);
    assert!(tree.screen()[3].ends_with(" +1 U"));
    assert_eq!(tree.colour_in("a.txt", "a.txt"), Color::Reset);
}

#[test]
fn typing_filters_with_fuzzy_path_aware_matching() {
    let repo = Repo::new();
    for f in ["src/tree.rs", "tests/tree.rs", "src/street_map.rs", "t/r/e/e.txt", "README.md"] {
        repo.write(f, "");
    }
    repo.commit_all();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("tree");

    let results = tree.results();
    assert_eq!(&results[..2], ["src/tree.rs", "tests/tree.rs"]);
    assert!(!results.contains(&"README.md".to_string()));
    assert!(results.contains(&"t/r/e/e.txt".to_string()), "letters may be scattered across the path");
}

#[test]
fn matched_characters_are_highlighted() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("dmd");

    assert_eq!(tree.results(), vec!["docs/d.md"]);
    let hit = tree.cell_in("docs/d.md", "md");
    assert!(hit.modifier.contains(Modifier::BOLD | Modifier::UNDERLINED));
    let miss = tree.cell_in("docs/d.md", ".");
    assert!(!miss.modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn a_changed_file_wins_a_tie() {
    let repo = Repo::new();
    repo.write("a/foo.rs", "one\n").write("b/foo.rs", "one\n").commit_all();
    repo.write("b/foo.rs", "two\n");
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("foo");

    assert_eq!(tree.results(), vec!["b/foo.rs", "a/foo.rs"]);
}

#[test]
fn changed_first_follows_the_baseline() {
    let repo = Repo::new();
    repo.write("a.txt", "").write("b.txt", "").commit_all();
    repo.git(&["checkout", "-q", "-b", "feature"]).write("b.txt", "x\n").commit_all();
    let mut tree = Tree::open(repo.path());

    tree.press("/");
    assert_eq!(tree.results(), vec!["a.txt", "b.txt"], "nothing differs from HEAD");
    tree.press("esc").press_all(&["b", "/"]);
    assert_eq!(tree.results(), vec!["b.txt", "a.txt"], "b.txt differs from main");
}

#[test]
fn enter_opens_the_file_and_reveals_it_in_the_tree() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("b.rs").press("enter");

    assert_eq!(tree.opened(), [(repo.join("src/b.rs"), None, true)]);
    assert_eq!(tree.selected(), "b.rs");
    assert_eq!(tree.rows(), vec!["› docs", "⌄ src", "b.rs", "c.rs", ".gitignore", "a.txt", "z.txt"]);
}

#[test]
fn a_line_number_after_the_name_is_kept_for_the_open_action() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("b.rs:42").press("enter");
    tree.press("/").type_text("src/c.rs:7:13").press("enter");

    assert_eq!(tree.opened(), [(repo.join("src/b.rs"), Some(42), true), (repo.join("src/c.rs"), Some(7), true)]);
}

#[test]
fn tab_only_reveals() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("d.md").press("tab");

    assert!(tree.opened().is_empty());
    assert_eq!(tree.selected(), "d.md");
    assert_eq!(tree.screen()[1], "⌄ docs");
}

#[test]
fn esc_cancels_and_leaves_the_tree_as_it_was() {
    let repo = project();
    let mut tree = Tree::open(repo.path());
    let before = tree.screen();

    tree.press("/").type_text("b.rs").press("esc");

    assert_eq!(tree.screen(), before);
    assert!(tree.opened().is_empty());
}

#[test]
fn the_query_edits_like_a_shell_prompt() {
    let repo = project();
    let mut tree = Tree::open(repo.path());
    tree.press("/");

    tree.type_text("src c.rs");
    assert_eq!(tree.screen()[1], "/ src c.rs");
    tree.press("ctrl+w");
    assert_eq!(tree.screen()[1], "/ src", "the word goes, the space before it stays");
    tree.press_all(&["backspace", "backspace"]);
    assert_eq!(tree.screen()[1], "/ sr");
    tree.press("ctrl+u");
    assert_eq!(tree.screen()[1], "/");

    tree.press_all(&["ctrl+n", "down", "ctrl+p"]);
    tree.press("tab");
    assert_eq!(tree.selected(), "z.txt", "moved to the second result");
}

#[test]
fn the_changes_view_never_limits_go_to_file() {
    let repo = project();
    let mut tree = Tree::open(repo.path());
    tree.press("c");

    tree.press("/");
    assert_eq!(tree.results().len(), 6);
    tree.type_text("a.txt").press("tab");

    assert_eq!(tree.selected(), "a.txt", "the changes view turns off to show an unchanged file");
    assert!(!tree.header().contains("changed only"));
}

#[test]
fn says_so_when_nothing_matches() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("qqqq");

    assert_eq!(tree.results(), vec!["no matching files"]);
    tree.press("enter");
    assert_eq!(tree.screen()[1], "/ qqqq", "enter with no result keeps the finder open");
}

#[test]
fn outside_git_it_walks_the_directory_respecting_gitignore() {
    let dir = Repo::plain();
    dir.write(".gitignore", "build/\n").write("build/out", "").write("notes/a.md", "").write("todo.txt", "");
    let mut tree = Tree::open(dir.path());

    tree.press("/");

    assert_eq!(tree.results(), vec![".gitignore", "notes/a.md", "todo.txt"]);
}

#[test]
fn a_tree_can_start_straight_in_go_to_file() {
    let repo = project();
    let mut tree = Tree::open_finding(repo.path());

    assert_eq!(tree.screen()[1], "/");
    assert_eq!(tree.results()[0], "src/c.rs");
}

#[test]
fn f12_opens_go_to_file_afresh() {
    let repo = project();
    let mut tree = Tree::open(repo.path());

    tree.press("/").type_text("b.rs").press("f12");
    assert_eq!(tree.screen()[1], "/ b.rs", "F12 inside the finder is ignored");
    tree.press("esc").press("f12");
    assert_eq!(tree.screen()[1], "/");
}

#[test]
fn long_paths_are_cut_from_the_left() {
    let repo = Repo::new();
    repo.write("a/very/deeply/nested/folder/structure/file.rs", "").commit_all();
    let mut tree = Tree::open_sized(repo.path(), 24, 6);

    tree.press("/");

    assert_eq!(tree.screen()[2], " …er/structure/file.rs", "the path keeps a space before the letter column");
}

#[test]
fn split_line_reads_path_line_and_column() {
    assert_eq!(split_line("main.rs:42"), ("main.rs", Some(42)));
    assert_eq!(split_line("src/main.rs:42:7"), ("src/main.rs", Some(42)));
    assert_eq!(split_line("main.rs"), ("main.rs", None));
    assert_eq!(split_line("main.rs:"), ("main.rs:", None));
    assert_eq!(split_line(":42"), (":42", None));
    assert_eq!(split_line("a:b:c"), ("a:b:c", None));
}
