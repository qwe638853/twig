mod support;

use ratatui::style::Color;
use support::{Repo, Tree, Viewer};

fn edited() -> Repo {
    let repo = Repo::new();
    repo.write("f.txt", "one\ntwo\nthree\n").commit_all();
    repo.write("f.txt", "one\n2\nthree\n");
    repo
}

#[test]
fn a_diff_against_head_is_unified_with_tinted_lines() {
    let repo = edited();
    let mut v = Viewer::new(40, 12);

    v.open_diff(&repo.join("f.txt"), None);

    assert_eq!(v.body(), vec!["Diff vs HEAD", "@@ -1,3 +1,3 @@", " one", "-two", "+2", " three"]);
    assert!(matches!(v.bg_of_line("-two"), Color::Rgb(..)));
    assert!(matches!(v.bg_of_line("+2"), Color::Rgb(..)));
    assert_ne!(v.bg_of_line("-two"), v.bg_of_line("+2"));
    assert_eq!(v.bg_of_line(" one"), Color::Reset);
}

#[test]
fn d_toggles_between_contents_and_diff_each_with_its_own_scroll() {
    let repo = Repo::new();
    let body: String = (1..=60).map(|i| format!("{i}\n")).collect();
    repo.write("f.txt", &body).commit_all();
    repo.write("f.txt", &body.replace("1\n", "one\n"));
    let mut v = Viewer::new(30, 11);
    v.open(&repo.join("f.txt"));
    v.press(" ");
    let contents_top = v.top();

    v.press("d");
    assert_eq!(v.top(), "Diff vs HEAD");
    v.press("d");
    assert_eq!(v.top(), contents_top, "the contents keep their place");
}

#[test]
fn a_file_with_no_differences_says_so() {
    let repo = Repo::new();
    repo.write("f.txt", "same\n").commit_all();
    let mut v = Viewer::new(40, 10);

    v.open_diff(&repo.join("f.txt"), None);

    assert_eq!(v.body(), vec!["Diff vs HEAD", "no differences against HEAD"]);
}

#[test]
fn untracked_files_diff_as_all_added_and_deleted_ones_as_all_removed() {
    let repo = Repo::new();
    repo.write("gone.txt", "a\nb\n").commit_all();
    repo.remove("gone.txt").write("new.txt", "x\ny\n");
    let mut v = Viewer::new(40, 10);

    v.open_diff(&repo.join("new.txt"), None);
    assert_eq!(v.body(), vec!["Diff vs HEAD", "@@ -0,0 +1,2 @@", "+x", "+y"]);
    v.open_diff(&repo.join("gone.txt"), None);
    assert_eq!(v.body(), vec!["Diff vs HEAD", "@@ -1,2 +0,0 @@", "-a", "-b"]);
}

/// `main`, then `feature` with a commit changing line 2 and no uncommitted edits.
fn branch() -> (Repo, String) {
    let repo = Repo::new();
    repo.write("f.txt", "one\ntwo\nthree\n").commit_all();
    repo.git(&["checkout", "-q", "-b", "feature"]).write("f.txt", "one\nTWO\nthree\n").commit_all();
    let base = repo.read(&["merge-base", "HEAD", "main"]);
    (repo, base)
}

#[test]
fn a_diff_against_the_base_branch_names_it() {
    let (repo, base) = branch();
    let mut v = Viewer::new(40, 10);

    v.open_diff(&repo.join("f.txt"), Some(&base));

    assert_eq!(v.body(), vec!["Diff vs main", "@@ -1,3 +1,3 @@", " one", "-two", "+TWO", " three"]);
}

#[test]
fn open_diffs_follow_a_baseline_switch() {
    let (repo, base) = branch();
    let mut v = Viewer::new(40, 10);
    v.open_diff(&repo.join("f.txt"), None);
    assert_eq!(v.body(), vec!["Diff vs HEAD", "no differences against HEAD"]);

    v.baseline(Some(&base));
    assert_eq!(v.body()[0], "Diff vs main");
    assert!(v.body().contains(&"+TWO".to_string()));

    v.baseline(None);
    assert_eq!(v.body(), vec!["Diff vs HEAD", "no differences against HEAD"]);
}

#[test]
fn a_diff_follows_the_file_as_it_changes() {
    let repo = edited();
    let mut v = Viewer::new(40, 12);
    v.open_diff(&repo.join("f.txt"), None);

    repo.write("f.txt", "one\ntwo\nthree\n");
    v.changed(&repo.join("f.txt"));

    assert_eq!(v.body(), vec!["Diff vs HEAD", "no differences against HEAD"]);
}

#[test]
fn tints_follow_the_light_or_dark_scheme() {
    let repo = edited();
    let mut v = Viewer::new(40, 12);
    v.open_diff(&repo.join("f.txt"), None);
    let dark = v.bg_of_line("+2");

    v.scheme(twig::input::Scheme::Light);

    assert_ne!(v.bg_of_line("+2"), dark);
}

#[test]
fn opening_without_diff_shows_the_contents_again() {
    let repo = edited();
    let mut v = Viewer::new(40, 12);
    v.open_diff(&repo.join("f.txt"), None);

    v.open(&repo.join("f.txt"));

    assert_eq!(v.top(), "1 one");
}

#[test]
fn d_in_the_tree_opens_the_diff_in_the_viewer() {
    let repo = edited();
    repo.write("dir/x", "");
    let mut tree = Tree::open(repo.path());

    tree.press("d"); // on dir: nothing
    tree.press_all(&["j", "d"]);

    assert_eq!(tree.diffs(), [repo.join("f.txt")]);
    assert!(tree.opened().is_empty());
}

#[test]
fn ctrl_d_in_the_tree_still_pages() {
    let repo = edited();
    let mut tree = Tree::open(repo.path());

    tree.press("ctrl+d");

    assert!(tree.diffs().is_empty());
}
