mod support;

use ratatui::style::Color;
use support::{Repo, Tree};

fn committed(files: &[(&str, &str)]) -> Repo {
    let repo = Repo::new();
    for (f, content) in files {
        repo.write(f, content);
    }
    repo.commit_all();
    repo
}

#[test]
fn a_modified_file_shows_lines_added_and_removed_against_head() {
    let repo = committed(&[("a.txt", "one\ntwo\nthree\n")]);
    repo.write("a.txt", "one\n2\n3\nfour\n");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("a.txt").ends_with(" +3 −2 M"), "{}", tree.row("a.txt"));
}

#[test]
fn staged_and_unstaged_edits_are_counted_together() {
    let repo = committed(&[("a.txt", "one\n")]);
    repo.write("a.txt", "one\ntwo\n").git(&["add", "a.txt"]).write("a.txt", "one\ntwo\nthree\n");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("a.txt").ends_with(" +2 M"), "{}", tree.row("a.txt"));
}

#[test]
fn a_side_that_is_zero_is_left_out() {
    let repo = committed(&[("grew.txt", "a\n"), ("shrank.txt", "a\nb\n")]);
    repo.write("grew.txt", "a\nb\n").write("shrank.txt", "a\n");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("grew.txt").ends_with(" +1 M"));
    assert!(tree.row("shrank.txt").ends_with(" −1 M"));
}

#[test]
fn counts_are_green_and_red() {
    let repo = committed(&[("a.txt", "one\n")]);
    repo.write("a.txt", "two\n");
    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_in("a.txt", "+1"), Color::Green);
    assert_eq!(tree.colour_in("a.txt", "−1"), Color::Red);
}

#[test]
fn a_staged_new_file_counts_every_line_as_added() {
    let repo = committed(&[("a.txt", "")]);
    repo.write("new.txt", "1\n2\n3\n").git(&["add", "new.txt"]);

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("new.txt").ends_with(" +3 A"));
}

#[test]
fn a_deleted_file_counts_every_line_as_removed() {
    let repo = committed(&[("gone.txt", "1\n2\n")]);
    repo.remove("gone.txt");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("gone.txt").ends_with(" −2 D"));
}

#[test]
fn a_renamed_file_carries_its_counts_under_the_new_name() {
    let body: String = (0..20).map(|i| format!("line {i}\n")).collect();
    let repo = committed(&[("old.txt", &body)]);
    repo.git(&["mv", "old.txt", "new.txt"]).write("new.txt", &format!("{body}extra\n"));

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.rows(), vec!["new.txt"]);
    assert!(tree.row("new.txt").ends_with(" +1 R"), "{}", tree.row("new.txt"));
}

#[test]
fn binary_files_show_no_counts_and_do_not_disturb_the_others() {
    let repo = committed(&[("a.bin", "\0\x01\x02"), ("b.txt", "one\n")]);
    repo.write("a.bin", "\0\x03\x04\x05").write("b.txt", "two\n").write("new.bin", "\0\0\0\n\n");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("a.bin").ends_with("  M"));
    assert!(!tree.row("a.bin").contains('+'));
    assert!(!tree.row("new.bin").contains('+'), "an untracked binary file is not counted");
    assert!(tree.row("b.txt").ends_with(" +1 −1 M"));
}

#[test]
fn an_untracked_text_file_counts_every_line_including_an_unterminated_last_one() {
    let repo = committed(&[("a.txt", "")]);
    repo.write("notes.txt", "1\n2\n3\n4").write("deep/er/x.rs", "fn main() {}\n").write("empty.txt", "");

    let mut tree = Tree::open(repo.path());
    tree.press_all(&["l", "l", "l"]); // open deep, enter it, open er

    assert!(tree.row("notes.txt").ends_with(" +4 U"));
    assert!(tree.row("x.rs").ends_with(" +1 U"));
    assert!(tree.row("empty.txt").ends_with("  U"), "an empty file has no lines to count");
}

#[test]
fn an_untracked_file_is_recounted_when_it_changes() {
    let repo = committed(&[("a.txt", "")]);
    repo.write("log.txt", "1\n");
    let mut tree = Tree::open(repo.path());
    assert!(tree.row("log.txt").ends_with(" +1 U"));

    repo.write("log.txt", "1\n2\n3\n");
    tree.fs_changed(&[repo.join("log.txt")]);

    assert!(tree.row("log.txt").ends_with(" +3 U"));
}

#[test]
fn untracked_files_over_two_megabytes_are_not_counted() {
    let repo = committed(&[("a.txt", "")]);
    repo.write("big.txt", &"x\n".repeat(1024 * 1024 + 1));

    let mut tree = Tree::open(repo.path());

    assert!(!tree.row("big.txt").contains('+'));
}

#[test]
fn folders_never_show_counts() {
    let repo = committed(&[("src/a.rs", "one\n")]);
    repo.write("src/a.rs", "two\n");

    let mut tree = Tree::open(repo.path());

    assert!(tree.row("src").ends_with(" ●"));
    assert!(!tree.row("src").contains('+'));
}

#[test]
fn counts_hide_rather_than_crowd_a_long_name() {
    let repo = committed(&[("a_rather_long_file_name.txt", "one\n"), ("b.txt", "one\n")]);
    repo.write("a_rather_long_file_name.txt", "two\n").write("b.txt", "two\n");

    let mut tree = Tree::open_sized(repo.path(), 34, 10);

    assert_eq!(tree.row("a_rather_long_file_name.txt"), "a_rather_long_file_name.txt    M");
    assert!(tree.row("b.txt").ends_with(" +1 −1 M"));
}

#[test]
fn n_hides_and_shows_counts() {
    let repo = committed(&[("a.txt", "one\n")]);
    repo.write("a.txt", "two\n");
    let mut tree = Tree::open(repo.path());

    tree.press("n");
    assert!(!tree.row("a.txt").contains('+'));
    assert!(tree.row("a.txt").ends_with(" M"));
    tree.press("n");
    assert!(tree.row("a.txt").ends_with(" +1 −1 M"));
}

#[test]
fn a_repository_with_no_commits_shows_colours_but_no_counts() {
    let repo = Repo::new();
    repo.write("a.txt", "1\n2\n").write("b.txt", "1\n").git(&["add", "b.txt"]);

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("a.txt"), Color::Green);
    assert!(!tree.screen().join("\n").contains('+'));
    assert!(tree.row("b.txt").ends_with(" A"));
}

#[test]
fn numstat_rename_records_are_keyed_by_the_new_path() {
    let top = std::path::Path::new("/r");
    let raw = b"1\t2\ta.txt\0-\t-\timg.png\x000\t0\t\0old\tname.txt\0new\tname.txt\x003\t0\tz.txt\0";

    let counts = twig::git::parse_numstat(top, raw);

    let c = |p: &str| counts.get(&top.join(p)).map(|c| (c.added, c.removed));
    assert_eq!(c("a.txt"), Some((1, 2)));
    assert_eq!(c("img.png"), None);
    assert_eq!(c("new\tname.txt"), Some((0, 0)));
    assert_eq!(c("old\tname.txt"), None);
    assert_eq!(c("z.txt"), Some((3, 0)));
}
