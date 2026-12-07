mod support;

use ratatui::style::Color;
use support::{Repo, Viewer};
use twig::input::Scheme;

const NONE: (&str, Color) = (" ", Color::Reset);

fn g(s: &str, c: Color) -> (String, Color) {
    (s.to_string(), c)
}

fn plain(n: usize) -> Vec<(String, Color)> {
    vec![g(NONE.0, NONE.1); n]
}

#[test]
fn gutter_marks_added_modified_and_deleted_lines_against_head() {
    let repo = Repo::new();
    repo.write("f.txt", "1\n2\n3\n4\n5\n6\n").commit_all();
    repo.write("f.txt", "1\nTWO\n3\n4\nnew\n5\n").git(&["add", "f.txt"]); // staged edits count too
    let mut v = Viewer::new(30, 10);

    v.open(&repo.join("f.txt"));

    assert_eq!(
        v.gutter(),
        vec![NONE.0, "~", NONE.0, NONE.0, "+", "-"]
            .into_iter()
            .zip([Color::Reset, Color::Yellow, Color::Reset, Color::Reset, Color::Green, Color::Red])
            .map(|(s, c)| g(s, c))
            .collect::<Vec<_>>(),
        "line 2 modified, a line added after 4, line 6 deleted after 5"
    );
}

#[test]
fn an_unchanged_file_has_no_marks() {
    let repo = Repo::new();
    repo.write("f.txt", "1\n2\n").commit_all();
    let mut v = Viewer::new(30, 10);

    v.open(&repo.join("f.txt"));

    assert_eq!(v.gutter(), plain(2));
}

#[test]
fn an_untracked_file_is_all_added_and_a_file_outside_git_has_no_marks() {
    let repo = Repo::new();
    repo.write("a.txt", "").commit_all();
    repo.write("new.txt", "x\ny\n");
    let outside = Repo::plain();
    outside.write("loose.txt", "x\n");
    let mut v = Viewer::new(30, 10);

    v.open(&repo.join("new.txt"));
    assert_eq!(v.gutter(), vec![g("+", Color::Green), g("+", Color::Green)]);
    v.open(&outside.join("loose.txt"));
    assert_eq!(v.gutter(), plain(1));
}

/// `main` with f.txt; `feature` changes its line 2 in a commit.
fn branch() -> (Repo, String) {
    let repo = Repo::new();
    repo.write("f.txt", "1\n2\n3\n").commit_all();
    repo.git(&["checkout", "-q", "-b", "feature"]).write("f.txt", "1\nchanged\n3\n").commit_all();
    let base = repo.read(&["merge-base", "HEAD", "main"]);
    (repo, base)
}

#[test]
fn gutter_marks_follow_the_baseline_sent_with_the_open() {
    let (repo, base) = branch();
    let mut v = Viewer::new(30, 10);

    v.open_against(&repo.join("f.txt"), Some(&base));

    assert_eq!(
        v.gutter(),
        vec![NONE, ("~", Color::Yellow), NONE].into_iter().map(|(s, c)| g(s, c)).collect::<Vec<_>>()
    );
}

#[test]
fn a_baseline_message_remeasures_every_open_file() {
    let (repo, base) = branch();
    let mut v = Viewer::new(30, 10);
    v.open(&repo.join("f.txt"));
    assert_eq!(v.gutter(), plain(3), "committed on the branch, so unchanged against HEAD");

    v.baseline(Some(&base));
    assert_eq!(v.gutter()[1], g("~", Color::Yellow));

    v.baseline(None);
    assert_eq!(v.gutter(), plain(3));
}

#[test]
fn marks_are_measured_again_when_the_file_changes() {
    let repo = Repo::new();
    repo.write("f.txt", "1\n2\n").commit_all();
    let mut v = Viewer::new(30, 10);
    v.open(&repo.join("f.txt"));

    repo.write("f.txt", "1\n2\n3\n");
    v.changed(&repo.join("f.txt"));

    assert_eq!(v.gutter(), vec![g(" ", Color::Reset), g(" ", Color::Reset), g("+", Color::Green)]);
}

const CODE: &str = "fn main() {\n    let x = 1;\n}\n";

#[test]
fn code_is_highlighted() {
    let dir = Repo::plain();
    dir.write("main.rs", CODE);
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("main.rs"));

    let keyword = v.colour_on(1, "fn");
    let name = v.colour_on(1, "main");
    assert!(matches!(keyword, Color::Rgb(..)), "{keyword:?}");
    assert_ne!(keyword, name, "a keyword and a name differ");
}

#[test]
fn the_theme_follows_the_terminal_s_light_or_dark_scheme_live() {
    let dir = Repo::plain();
    dir.write("main.rs", CODE);
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("main.rs"));
    let dark = v.colour_on(1, "fn");

    v.scheme(Scheme::Light);
    let light = v.colour_on(1, "fn");
    assert_ne!(dark, light);

    v.scheme(Scheme::Dark);
    assert_eq!(v.colour_on(1, "fn"), dark);
}

#[test]
fn a_named_theme_is_used_for_both_schemes() {
    let dir = Repo::plain();
    dir.write("main.rs", CODE);
    let mut v = Viewer::themed(40, 10, "Solarized (dark)");
    v.open(&dir.join("main.rs"));
    let before = v.colour_on(1, "fn");

    v.scheme(Scheme::Light);

    assert_eq!(v.colour_on(1, "fn"), before);
    let mut default = Viewer::new(40, 10);
    default.open(&dir.join("main.rs"));
    assert_ne!(default.colour_on(1, "fn"), before, "Solarized differs from the default dark theme");
}

#[test]
fn plain_text_and_files_over_two_megabytes_are_not_highlighted() {
    let dir = Repo::plain();
    dir.write("notes.txt", "fn main() {}\n");
    dir.write("huge.rs", &"fn main() {}\n".repeat(170_000)); // 2.2 MB
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("notes.txt"));
    assert_eq!(v.colour_on(1, "fn"), Color::Reset);
    v.open(&dir.join("huge.rs"));
    assert_eq!(v.colour_on(1, "fn"), Color::Reset);
}

#[test]
fn highlighting_far_down_a_file_works_without_drawing_what_is_above() {
    let dir = Repo::plain();
    let mut code = "/* a comment that opens\n".to_string();
    code.push_str(&"still inside\n".repeat(500));
    code.push_str("*/\nfn after() {}\n");
    dir.write("long.rs", &code);
    let mut v = Viewer::new(40, 10);

    v.open_at(&dir.join("long.rs"), Some(503));

    let comment = v.colour_of_text("still");
    assert_ne!(v.colour_of_text("fn after"), comment, "the comment was closed: state carried from line 1");
}

#[test]
fn the_gutter_is_number_sign_bar() {
    let repo = Repo::new();
    repo.write("f.txt", "one\ntwo\n");
    repo.commit_all();
    repo.write("f.txt", "one\nTWO\nthree\n");
    let mut v = Viewer::new(30, 8);

    v.open(&repo.join("f.txt"));

    let screen = v.screen();
    assert_eq!(&screen[1..4], ["1  │ one", "2 ~│ TWO", "3 +│ three"]);
}
