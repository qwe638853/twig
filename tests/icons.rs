mod support;

use ratatui::style::Color;
use support::{Repo, Tree, Viewer};
use twig::icons;

#[test]
fn files_map_by_name_then_extension() {
    assert_eq!(icons::file("main.rs").0, '\u{e7a8}');
    assert_eq!(icons::file("SETUP.PY").0, '\u{e73c}', "case doesn't matter");
    assert_eq!(icons::file("Cargo.lock").0, '\u{f023}');
    assert_eq!(icons::file("Dockerfile").0, '\u{f308}', "a whole name");
    assert_eq!(icons::file(".gitignore").0, '\u{e702}');
    assert_eq!(icons::file("weird.unknownext").0, '\u{f15b}', "anything else is a plain file");
    assert_eq!(icons::file("main.rs").1, Color::Rgb(0xde, 0xa5, 0x84), "coloured by language");
}

#[test]
fn the_tree_shows_icons_with_open_and_closed_folders() {
    let repo = Repo::new();
    repo.write("src/main.rs", "").write("docs/x.md", "").write("README.md", "").commit_all();
    let mut tree = Tree::open_with_icons(repo.path());

    tree.press("j"); // src
    tree.press("l");

    let screen = tree.screen();
    assert_eq!(screen[1], "› \u{f07b} docs");
    assert_eq!(screen[2], "⌄ \u{f07c} src");
    assert_eq!(screen[3], "│   \u{e7a8} main.rs");
    assert_eq!(screen[4], "  \u{e73e} README.md");
    assert_eq!(tree.colour_in("\u{e7a8} main.rs", "\u{e7a8}"), Color::Rgb(0xde, 0xa5, 0x84));
}

#[test]
fn icons_leave_room_for_marks_and_counts() {
    let repo = Repo::new();
    repo.write("a.rs", "one\n").commit_all();
    repo.write("a.rs", "two\n");
    let mut tree = Tree::open_with_icons(repo.path());

    assert!(tree.screen()[1].ends_with(" +1 −1 M"), "{}", tree.screen()[1]);
}

#[test]
fn go_to_file_results_have_icons() {
    let repo = Repo::new();
    repo.write("src/lib.rs", "").write("a.py", "").commit_all();
    let mut tree = Tree::open_with_icons(repo.path());

    tree.press("/");

    let screen = tree.screen();
    assert_eq!(screen[2], " \u{e73c} a.py");
    assert_eq!(screen[3], " \u{e7a8} src/lib.rs");
}

#[test]
fn viewer_tabs_have_icons() {
    let dir = Repo::plain();
    dir.write("main.rs", "fn main() {}\n");
    let mut v = Viewer::with_icons(40, 10);

    v.open(&dir.join("main.rs"));

    assert_eq!(v.strip(), "\u{e7a8} main.rs");
}

#[test]
fn icons_can_be_turned_off() {
    let repo = Repo::new();
    repo.write("main.rs", "").commit_all();
    let mut tree = Tree::open(repo.path()); // the test environment has them off, as TWIG_ICONS=0 or --no-icons do

    assert_eq!(tree.screen()[1], "  main.rs");
}

#[test]
fn twig_icons_0_turns_them_off_for_real() {
    // SAFETY: this test binary runs no other code reading these variables concurrently.
    unsafe { std::env::set_var("TWIG_ICONS", "0") };
    assert!(!twig::env::Env::from_user().icons);
    unsafe { std::env::set_var("TWIG_ICONS", "1") };
    assert!(twig::env::Env::from_user().icons);
    unsafe { std::env::remove_var("TWIG_ICONS") };
    assert!(twig::env::Env::from_user().icons, "on by default");
}
