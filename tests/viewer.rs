mod support;

use ratatui::style::{Color, Modifier};
use support::{Repo, Viewer};
use twig::viewer::Effect;

/// A file of `n` lines, `line 1` to `line n`.
fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

#[test]
fn starts_empty() {
    let mut v = Viewer::new(40, 10);
    assert_eq!(v.body(), vec!["no file open"]);
}

#[test]
fn shows_a_text_file_with_line_numbers() {
    let dir = Repo::plain();
    dir.write("a.rs", "fn main() {\n\tprintln!(\"hi\");\n}\n");
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("a.rs"));

    assert_eq!(v.strip(), "a.rs");
    assert_eq!(v.body(), vec!["1 fn main() {", "2     println!(\"hi\");", "3 }"]);
    assert_eq!(v.cell_of_line("1 ").fg, Color::DarkGray, "line numbers are dim");
}

#[test]
fn line_numbers_are_right_aligned_to_the_widest() {
    let dir = Repo::plain();
    dir.write("a.txt", &numbered(12));
    let mut v = Viewer::new(40, 20);

    v.open(&dir.join("a.txt"));

    assert_eq!(v.body()[0], " 1 line 1");
    assert_eq!(v.body()[11], "12 line 12");
}

#[test]
fn each_file_gets_a_viewer_tab_and_reopening_switches_to_it() {
    let dir = Repo::plain();
    dir.write("a.txt", "a\n").write("b.txt", "b\n");
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("a.txt")).open(&dir.join("b.txt"));
    assert_eq!(v.strip(), "a.txt   b.txt");
    assert_eq!(v.active(), "b.txt");

    v.open(&dir.join("a.txt"));
    assert_eq!(v.strip(), "a.txt   b.txt", "no second viewer tab for the same file");
    assert_eq!(v.active(), "a.txt");
    assert_eq!(v.top(), "1 a");
}

#[test]
fn keys_switch_and_close_viewer_tabs() {
    let dir = Repo::plain();
    dir.write("a", "a\n").write("b", "b\n").write("c", "c\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("a")).open(&dir.join("b")).open(&dir.join("c"));

    v.press("]");
    assert_eq!(v.active(), "a", "] wraps around");
    v.press("tab");
    assert_eq!(v.active(), "b");
    v.press("[");
    assert_eq!(v.active(), "a");
    v.press("3");
    assert_eq!(v.active(), "c");
    v.press("9");
    assert_eq!(v.active(), "c", "a number with no viewer tab does nothing");

    v.press("x");
    assert_eq!(v.strip(), "a   b");
    assert_eq!(v.active(), "b");
    v.press_all(&["x", "x"]);
    assert_eq!(v.body(), vec!["no file open"]);
}

#[test]
fn clicking_the_strip_switches_viewer_tabs() {
    let dir = Repo::plain();
    dir.write("first.txt", "1\n").write("second.txt", "2\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("first.txt")).open(&dir.join("second.txt"));

    v.click(3, 0);
    assert_eq!(v.active(), "first.txt");
    v.click(15, 0);
    assert_eq!(v.active(), "second.txt");
    v.click(35, 0);
    assert_eq!(v.active(), "second.txt", "a click past the labels does nothing");
}

#[test]
fn scrolls_like_a_pager() {
    let dir = Repo::plain();
    dir.write("long.txt", &numbered(100));
    let mut v = Viewer::new(30, 11); // strip + 10 lines
    v.open(&dir.join("long.txt"));

    v.press("j");
    assert_eq!(v.top(), "  2 line 2");
    v.press("k");
    v.press("k");
    assert_eq!(v.top(), "  1 line 1", "stops at the top");
    v.press(" ");
    assert_eq!(v.top(), " 11 line 11", "space pages down");
    v.press("b");
    assert_eq!(v.top(), "  1 line 1", "b pages up");
    v.press("G");
    assert_eq!(v.top(), " 91 line 91");
    assert_eq!(v.body().last().unwrap(), "100 line 100", "G shows the last screenful");
    v.press("j");
    assert_eq!(v.top(), " 91 line 91", "stops at the bottom");
    v.press("g");
    assert_eq!(v.top(), "  1 line 1");
}

#[test]
fn each_viewer_tab_keeps_its_own_scroll_position() {
    let dir = Repo::plain();
    dir.write("a", &numbered(50)).write("b", &numbered(50));
    let mut v = Viewer::new(30, 11);
    v.open(&dir.join("a"));
    v.press(" ");
    v.open(&dir.join("b"));

    assert_eq!(v.top(), " 1 line 1");
    v.press("[");
    assert_eq!(v.top(), "11 line 11");
}

#[test]
fn opening_at_a_line_scrolls_to_it_and_marks_it() {
    let dir = Repo::plain();
    dir.write("long.txt", &numbered(100));
    let mut v = Viewer::new(30, 13); // 12 lines

    v.open_at(&dir.join("long.txt"), Some(50));

    assert_eq!(v.top(), " 46 line 46", "the line sits a third of the way down");
    let cell = v.cell_of_line(" 50 ");
    assert_eq!(cell.fg, Color::Yellow);
    assert!(cell.modifier.contains(Modifier::BOLD));
}

#[test]
fn a_line_past_the_end_goes_to_the_end() {
    let dir = Repo::plain();
    dir.write("short.txt", &numbered(5));
    let mut v = Viewer::new(30, 13);

    v.open_at(&dir.join("short.txt"), Some(500));

    assert_eq!(v.top(), "1 line 1");
    assert_eq!(v.cell_of_line("5 ").fg, Color::Yellow);
}

#[test]
fn binary_files_say_so_instead_of_dumping_bytes() {
    let dir = Repo::plain();
    std::fs::write(dir.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 0, 0, 13].repeat(300)).unwrap();
    let mut v = Viewer::new(60, 10);

    v.open(&dir.join("logo.png"));

    assert_eq!(v.body(), vec!["binary file, 2.3 KB — press O to open"]);
    v.press("O");
    assert_eq!(v.effects().last(), Some(&Effect::OpenDefault(dir.join("logo.png"))));
}

#[test]
fn text_over_two_megabytes_is_cut_at_a_line_with_a_notice() {
    let dir = Repo::plain();
    let line = format!("{}\n", "x".repeat(99)); // 100 bytes
    dir.write("huge.log", &line.repeat(21_000)); // 2.1 MB
    let mut v = Viewer::new(80, 6);

    v.open(&dir.join("huge.log"));
    v.press("G");

    let screen = v.screen();
    assert_eq!(screen.last().unwrap(), "showing the first 2.0 MB; open it elsewhere to see the rest");
    assert!(screen[screen.len() - 2].starts_with("20971 "), "{}", screen[screen.len() - 2]);
}

#[test]
fn reloads_a_file_that_changed_on_disk_keeping_the_scroll_position() {
    let dir = Repo::plain();
    dir.write("log.txt", &numbered(100));
    let mut v = Viewer::new(30, 11);
    v.open(&dir.join("log.txt"));
    v.press(" ");

    dir.write("log.txt", &numbered(100).replace("line 12\n", "changed\n"));
    v.changed(&dir.join("log.txt"));

    assert_eq!(v.top(), " 11 line 11");
    assert_eq!(v.body()[1], " 12 changed");
}

#[test]
fn a_file_that_shrank_keeps_as_much_of_the_position_as_it_can() {
    let dir = Repo::plain();
    dir.write("log.txt", &numbered(100));
    let mut v = Viewer::new(30, 11);
    v.open(&dir.join("log.txt"));
    v.press("G");

    dir.write("log.txt", &numbered(20));
    v.changed(&dir.join("log.txt"));

    assert_eq!(v.top(), "11 line 11");
}

#[test]
fn a_deleted_file_says_so_and_comes_back_when_recreated() {
    let dir = Repo::plain();
    dir.write("a.txt", "one\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("a.txt"));

    dir.remove("a.txt");
    v.changed(&dir.join("a.txt"));
    assert_eq!(v.body(), vec!["can't show a.txt: deleted"]);

    dir.write("a.txt", "two\n");
    v.changed(&dir.join("a.txt"));
    assert_eq!(v.body(), vec!["1 two"]);
}

#[test]
fn watches_the_folders_of_open_files() {
    let dir = Repo::plain();
    dir.write("a/x", "").write("a/y", "").write("b/z", "");
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("a/x")).open(&dir.join("a/y")).open(&dir.join("b/z"));
    assert_eq!(v.effects().last(), Some(&Effect::Watch(vec![dir.join("a"), dir.join("b")])));
    v.press("x"); // closes b/z
    assert_eq!(v.effects().last(), Some(&Effect::Watch(vec![dir.join("a")])));
}

#[test]
fn esc_focuses_the_tree_and_capital_q_closes_the_viewer() {
    let mut v = Viewer::new(40, 10);

    v.press("esc");
    assert_eq!(v.effects(), [Effect::FocusTree]);
    v.press("q");
    assert!(!v.quit_requested(), "lowercase q does not close the viewer");
    v.press("Q");
    assert!(v.quit_requested());
}

#[test]
fn control_characters_in_a_file_are_drawn_harmlessly() {
    let dir = Repo::plain();
    dir.write("evil.txt", "a\x1b]0;owned\x07b\n");
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("evil.txt"));

    assert_eq!(v.body(), vec!["1 a?]0;owned?b"]);
}
