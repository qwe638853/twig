mod support;

use ratatui::style::{Color, Modifier};
use support::{Repo, Tree};

/// `main` with three files; `feature` off it with two commits (an edit to a.txt, a new
/// src/deep/new.rs, c.txt deleted), then an uncommitted edit to b.txt and an untracked u.txt.
fn feature_branch() -> Repo {
    let repo = Repo::new();
    repo.write("a.txt", "one\n").write("b.txt", "one\n").write("c.txt", "one\n").commit_all();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.write("a.txt", "one\ntwo\n").commit_all();
    repo.write("src/deep/new.rs", "fn main() {}\n").remove("c.txt").commit_all();
    repo.write("b.txt", "one\nbee\n").write("u.txt", "1\n2\n");
    repo
}

/// A tree wide enough for the whole header.
fn open(repo: &Repo) -> Tree {
    Tree::open_sized(repo.path(), 100, 20)
}

fn short_merge_base(repo: &Repo) -> String {
    let base = repo.read(&["merge-base", "HEAD", "main"]);
    repo.read(&["rev-parse", "--short", &base])
}

fn project(repo: &Repo) -> String {
    repo.path().file_name().unwrap().to_string_lossy().to_uppercase()
}

#[test]
fn head_baseline_and_whole_tree_by_default() {
    let repo = feature_branch();
    let mut tree = open(&repo);

    assert_eq!(tree.header(), format!("{} · feature · vs HEAD", project(&repo)));
    assert_eq!(tree.rows(), vec!["› src", "a.txt", "b.txt", "u.txt"]);
    assert_eq!(tree.colour_of("a.txt"), Color::Reset, "committed on the branch, so unchanged against HEAD");
    assert!(tree.row("b.txt").ends_with(" +1 M"));
    assert!(tree.row("u.txt").ends_with(" +2 U"));
}

#[test]
fn b_compares_the_whole_tree_with_the_merge_base() {
    let repo = feature_branch();
    let mut tree = open(&repo);

    tree.press("b");

    assert_eq!(tree.header(), format!("{} · feature · vs main @ {}", project(&repo), short_merge_base(&repo)));
    assert_eq!(tree.rows(), vec!["› src", "a.txt", "b.txt", "c.txt", "u.txt"], "c.txt is back as a deleted row");
    assert!(tree.row("a.txt").ends_with(" +1 M"), "branch commits count");
    assert!(tree.row("b.txt").ends_with(" +1 M"), "uncommitted edits count");
    assert!(tree.row("c.txt").ends_with(" −1 D"));
    assert!(tree.row("u.txt").ends_with(" +2 U"), "untracked files are included");
    assert_eq!(tree.colour_of("src"), Color::Green);
    tree.press("l");
    tree.press("l");
    tree.press("l");
    assert!(tree.row("new.rs").ends_with(" +1 A"));
}

#[test]
fn the_base_branch_baseline_is_drawn_in_its_own_colour() {
    let repo = feature_branch();
    let mut tree = open(&repo);
    let at = |tree: &mut Tree| {
        let header = tree.header();
        let col = header.find("vs ").unwrap();
        tree.header_cell(header[..col].chars().count() as u16)
    };
    assert_eq!(at(&mut tree).fg, Color::Reset);

    tree.press("b");

    let cell = at(&mut tree);
    assert_eq!(cell.fg, Color::Magenta);
    assert!(cell.modifier.contains(Modifier::BOLD));
}

#[test]
fn b_again_goes_back_to_head() {
    let repo = feature_branch();
    let mut tree = open(&repo);

    tree.press_all(&["b", "b"]);

    assert!(tree.header().ends_with("vs HEAD"));
    assert_eq!(tree.colour_of("a.txt"), Color::Reset);
}

#[test]
fn c_lists_only_changed_files_against_head_with_folders_open() {
    let repo = feature_branch();
    repo.write("src/deep/new.rs", "fn main() {}\n// more\n");
    let mut tree = open(&repo);

    tree.press("c");

    assert_eq!(tree.header(), format!("{} · feature · vs HEAD · changed only (3)", project(&repo)));
    assert_eq!(tree.rows(), vec!["⌄ src", "⌄ deep", "new.rs", "b.txt", "u.txt"]);
}

#[test]
fn c_with_the_base_branch_lists_the_whole_pull_request() {
    let repo = feature_branch();
    let mut tree = open(&repo);

    tree.press_all(&["b", "c"]);

    assert!(tree.header().ends_with(&format!("vs main @ {} · changed only (5)", short_merge_base(&repo))));
    assert_eq!(tree.rows(), vec!["⌄ src", "⌄ deep", "new.rs", "a.txt", "b.txt", "c.txt", "u.txt"]);
}

#[test]
fn b_never_changes_the_filter_and_c_never_changes_the_baseline() {
    let repo = feature_branch();
    let mut tree = open(&repo);

    tree.press("c");
    tree.press("b");
    assert!(tree.header().contains(" · vs main @ "));
    assert!(tree.header().ends_with("changed only (5)"));
    tree.press("b");
    assert!(tree.header().ends_with("vs HEAD · changed only (2)"));
    tree.press_all(&["b", "c"]);
    assert!(tree.header().contains(" · vs main @ "));
    assert!(!tree.header().contains("changed only"));
    assert_eq!(tree.rows(), vec!["› src", "a.txt", "b.txt", "c.txt", "u.txt"]);
}

#[test]
fn the_changes_view_follows_the_files_as_they_change() {
    let repo = feature_branch();
    let mut tree = open(&repo);
    tree.press("c");

    repo.write("a.txt", "one\ntwo\nthree\n");
    tree.fs_changed(&[repo.join("a.txt")]);

    assert_eq!(tree.rows(), vec!["a.txt", "b.txt", "u.txt"]);
}

#[test]
fn a_new_tree_starts_on_head_and_the_whole_tree() {
    let repo = feature_branch();
    let mut first = open(&repo);
    first.press_all(&["b", "c"]);

    let mut second = open(&repo);

    assert!(second.header().ends_with("vs HEAD"));
    assert_eq!(second.rows(), vec!["› src", "a.txt", "b.txt", "u.txt"]);
}

fn assert_b_refused(tree: &mut Tree, why: &str) {
    tree.press("b");
    assert_eq!(tree.status_line(), why);
    assert!(tree.header().ends_with("vs HEAD"), "stays on HEAD: {}", tree.header());
}

#[test]
fn b_explains_when_there_is_no_base_branch() {
    let repo = Repo::new();
    repo.write("a.txt", "").commit_all();
    repo.git(&["branch", "-m", "trunk"]);
    let mut tree = open(&repo);

    assert_b_refused(&mut tree, "no base branch (set git config twig.base)");
}

#[test]
fn b_explains_when_on_the_base_branch() {
    let repo = feature_branch();
    repo.git(&["stash", "-q", "-u"]).git(&["checkout", "-q", "main"]);
    let mut tree = open(&repo);

    assert_b_refused(&mut tree, "on base branch main: nothing to compare");
}

#[test]
fn b_explains_when_the_merge_base_is_head() {
    let repo = Repo::new();
    repo.write("a.txt", "").commit_all();
    repo.git(&["checkout", "-q", "-b", "fresh"]);
    repo.write("a.txt", "edit\n");
    let mut tree = open(&repo);

    assert_b_refused(&mut tree, "no commits since main yet");
    assert_eq!(tree.colour_of("a.txt"), Color::Yellow, "HEAD colours are kept");
}

#[test]
fn master_is_the_base_branch_when_there_is_no_main() {
    let repo = Repo::new();
    repo.write("a.txt", "").commit_all();
    repo.git(&["branch", "-m", "master"]).git(&["checkout", "-q", "-b", "topic"]).write("a.txt", "x\n").commit_all();
    let mut tree = open(&repo);

    tree.press("b");

    assert!(tree.header().contains("vs master @ "), "{}", tree.header());
}

#[test]
fn origin_head_wins_over_main() {
    let repo = feature_branch();
    let trunk = repo.read(&["rev-parse", "main"]);
    repo.git(&["update-ref", "refs/remotes/origin/trunk", &trunk]);
    repo.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    let mut tree = open(&repo);

    tree.press("b");

    assert!(tree.header().contains("vs origin/trunk @ "), "{}", tree.header());
}

#[test]
fn git_config_twig_base_wins_over_everything() {
    let repo = feature_branch();
    repo.git(&["branch", "dev", "feature~1"]).git(&["config", "twig.base", "dev"]);
    let mut tree = open(&repo);

    tree.press("b");

    assert!(tree.header().contains("vs dev @ "), "{}", tree.header());
    assert_eq!(tree.colour_of("a.txt"), Color::Reset, "a.txt was already edited on dev");
    assert_eq!(tree.colour_of("src"), Color::Green);
}

#[test]
fn a_twig_base_that_does_not_exist_is_explained() {
    let repo = feature_branch();
    repo.git(&["config", "twig.base", "nope"]);
    let mut tree = open(&repo);

    assert_b_refused(&mut tree, "twig.base: no branch nope");
}

#[test]
fn a_twig_base_is_never_read_as_an_option() {
    let repo = feature_branch();
    let marker = repo.join("written");
    repo.git(&["config", "twig.base", &format!("--output={}", marker.display())]);
    let mut tree = open(&repo);

    tree.press("b");

    assert!(tree.header().ends_with("vs HEAD"));
    assert!(!marker.exists());
}

#[test]
fn every_refresh_tells_the_viewer_the_baseline_commit() {
    let repo = feature_branch();
    let mut tree = open(&repo);
    assert_eq!(tree.baselines().last(), Some(&None), "HEAD");

    tree.press("b");

    let base = repo.read(&["merge-base", "HEAD", "main"]);
    assert_eq!(tree.baselines().last(), Some(&Some(base)));
}
