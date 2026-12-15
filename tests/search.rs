mod support;

use std::path::Path;

use ratatui::style::Color;
use support::{Repo, Tree, Viewer};
use twig::actions::editor_command;
use twig::viewer::Effect;

fn numbered(n: usize) -> String {
    (1..=n).map(|i| format!("line {i}\n")).collect()
}

#[test]
fn slash_searches_from_the_top_line_and_n_moves_between_matches() {
    let dir = Repo::plain();
    dir.write("f.txt", &numbered(100).replace("line 40\n", "needle one\n").replace("line 80\n", "a NEEDLE two\n"));
    let mut v = Viewer::new(40, 12);
    v.open(&dir.join("f.txt"));

    v.press("/").type_text("needle");
    assert_eq!(v.status_line(), "/needle", "the search shows as it is typed");
    v.press("enter");
    assert!(v.body().iter().any(|l| l.ends_with("needle one")));
    assert_eq!(v.status_line(), "/needle  1 of 2");

    v.press("n");
    assert!(v.body().iter().any(|l| l.ends_with("a NEEDLE two")), "lowercase ignores case");
    assert_eq!(v.status_line(), "/needle  2 of 2");
    v.press("n");
    assert_eq!(v.status_line(), "/needle  1 of 2", "wraps round to the first");
    v.press("N");
    assert_eq!(v.status_line(), "/needle  2 of 2");
}

#[test]
fn a_query_with_capitals_matches_case() {
    let dir = Repo::plain();
    dir.write("f.txt", "Needle\nneedle\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("f.txt"));

    v.press("/").type_text("Needle").press("enter");

    assert_eq!(v.status_line(), "/Needle  1 of 1");
}

#[test]
fn matches_are_highlighted() {
    let dir = Repo::plain();
    dir.write("f.txt", "one needle and a needle\nnone here\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("f.txt"));

    v.press("/").type_text("needle").press("enter");

    let cell = v.colour_on(1, "needle");
    assert_eq!(cell, Color::Black);
    let screen = v.screen();
    let row = &screen[1];
    let second = row.rfind("needle").unwrap();
    assert!(second > row.find("needle").unwrap(), "both occurrences are there");
}

#[test]
fn a_search_with_no_match_says_so_and_esc_abandons_one() {
    let dir = Repo::plain();
    dir.write("f.txt", "abc\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("f.txt"));

    v.press("/").type_text("zzz").press("enter");
    assert_eq!(v.status_line(), "no match for zzz");

    v.press("/").type_text("ab").press("esc");
    assert_eq!(v.status_line(), "", "esc closes the prompt without searching");
    v.press("j");
    assert!(!v.effects().contains(&Effect::FocusTree), "esc in the prompt doesn't leave the viewer");
}

#[test]
fn n_before_any_search_explains() {
    let dir = Repo::plain();
    dir.write("f.txt", "abc\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("f.txt"));

    v.press("n");

    assert_eq!(v.status_line(), "no search yet: press / to search");
}

#[test]
fn search_works_in_a_diff_too() {
    let repo = Repo::new();
    repo.write("f.txt", "one\ntwo\n").commit_all();
    repo.write("f.txt", "one\nchanged\n");
    let mut v = Viewer::new(40, 10);
    v.open_diff(&repo.join("f.txt"), None);

    v.press("/").type_text("changed").press("enter");

    assert_eq!(v.status_line(), "/changed  1 of 1");
}

#[test]
fn w_wraps_long_lines_and_unwraps_them() {
    let dir = Repo::plain();
    dir.write("f.txt", &format!("{}\nshort\n", "abcdefghij".repeat(5)));
    let mut v = Viewer::new(25, 10); // 20 columns of text beside the gutter "1  │ "

    assert_eq!(
        v.open(&dir.join("f.txt")).body()[..2],
        ["1 abcdefghijabcdefghi›", "2 short"],
        "off by default: cut at the edge, marked"
    );
    v.press("w");
    assert_eq!(v.body(), vec!["1 abcdefghijabcdefghij", "  abcdefghijabcdefghij", "  abcdefghij", "2 short"]);
    v.press("w");
    assert_eq!(v.body()[..2], ["1 abcdefghijabcdefghi›", "2 short"]);
}

#[test]
fn wrapped_lines_still_scroll_to_the_end() {
    let dir = Repo::plain();
    let long = "x".repeat(60);
    dir.write("f.txt", &format!("{long}\n{long}\n{long}\nlast\n"));
    let mut v = Viewer::new(22, 6); // 5 rows

    v.open(&dir.join("f.txt"));
    v.press_all(&["w", "G"]);

    assert_eq!(v.body().last().unwrap(), "4 last", "the last line is on screen");
}

#[test]
fn e_hands_the_file_to_the_editor_at_the_line_on_screen() {
    let dir = Repo::plain();
    dir.write("f.txt", &numbered(100));
    let mut v = Viewer::new(30, 11);
    v.open(&dir.join("f.txt"));
    v.press(" ");

    v.press("e");
    assert_eq!(v.effects().last(), Some(&Effect::Edit(dir.join("f.txt"), 11)), "the top line");

    v.press("/").type_text("line 15").press("enter").press("e");
    assert_eq!(v.effects().last(), Some(&Effect::Edit(dir.join("f.txt"), 15)), "the current match");
}

#[test]
fn an_edit_request_opens_the_file_and_starts_the_editor() {
    let dir = Repo::plain();
    dir.write("f.txt", &numbered(50));
    let mut v = Viewer::new(30, 11);

    v.send(twig::viewer::Msg::Request(twig::protocol::Request::Edit { path: dir.join("f.txt"), line: Some(30) }));

    assert_eq!(v.strip(), "f.txt");
    assert_eq!(v.effects().last(), Some(&Effect::Edit(dir.join("f.txt"), 30)));
}

#[test]
fn e_in_the_tree_asks_the_viewer_to_edit() {
    let repo = Repo::new();
    repo.write("dir/x", "").write("f.txt", "");
    let mut tree = Tree::open(repo.path());

    tree.press("e"); // on dir: nothing
    tree.press_all(&["j", "e"]);

    assert_eq!(tree.edits(), [repo.join("f.txt")]);
}

#[test]
fn the_editor_command_uses_editor_then_nvim_then_vi() {
    let file = Path::new("/p/a b.rs");
    let words =
        |cmd: Vec<std::ffi::OsString>| cmd.into_iter().map(|w| w.to_string_lossy().into_owned()).collect::<Vec<_>>();

    assert_eq!(words(editor_command(Some("hx"), |_| true, file, 7)), ["hx", "+7", "/p/a b.rs"]);
    assert_eq!(words(editor_command(Some("code -w"), |_| true, file, 7)), ["code", "-w", "+7", "/p/a b.rs"]);
    assert_eq!(words(editor_command(None, |n| n == "nvim", file, 1)), ["nvim", "+1", "/p/a b.rs"]);
    assert_eq!(
        words(editor_command(Some("  "), |n| n == "nvim", file, 1)),
        ["nvim", "+1", "/p/a b.rs"],
        "a blank EDITOR is unset"
    );
    assert_eq!(words(editor_command(None, |_| false, file, 3)), ["vi", "+3", "/p/a b.rs"]);
}

#[test]
fn an_edit_round_trips_over_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v.sock");
    let (tx, rx) = std::sync::mpsc::channel();
    let _guard = twig::protocol::listen(&path, tx).unwrap();
    let req = twig::protocol::Request::Edit { path: "/x/y.rs".into(), line: Some(9) };

    twig::protocol::send(&path, &req).unwrap();

    assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(), req);
}

#[test]
fn w_wraps_cjk_text_by_columns_without_losing_a_character() {
    let dir = Repo::plain();
    dir.write("f.txt", "一二三四五六七八九十一二三四五\n");
    let mut v = Viewer::new(15, 10); // 10 columns of text beside "1  │ ": five CJK characters

    assert_eq!(v.open(&dir.join("f.txt")).body()[..1], ["1 一二三四 ›"], "off: cut at the edge, not past it");
    v.press("w");
    assert_eq!(v.body(), vec!["1 一二三四五", "  六七八九十", "  一二三四五"]);
}

#[test]
fn the_wheel_scrolls_one_row_at_a_time_even_through_a_wrapped_line() {
    let dir = Repo::plain();
    dir.write("f.txt", &format!("{}\nshort\n{}\nend\n", "abcdefghij".repeat(5), "klmnopqrst".repeat(3)));
    let mut v = Viewer::new(25, 4); // 3 rows of 20 columns beside the gutter
    v.open(&dir.join("f.txt")).press("w");
    assert_eq!(v.body(), vec!["1 abcdefghijabcdefghij", "  abcdefghijabcdefghij", "  abcdefghij"]);

    v.wheel(true);
    assert_eq!(v.body(), vec!["  abcdefghijabcdefghij", "  abcdefghij", "2 short"], "one row, not a whole line");
    v.wheel(true).wheel(true);
    assert_eq!(v.body(), vec!["2 short", "3 klmnopqrstklmnopqrst", "  klmnopqrst"]);
    for _ in 0..10 {
        v.wheel(true);
    }
    assert_eq!(v.body(), vec!["3 klmnopqrstklmnopqrst", "  klmnopqrst", "4 end"], "stops with the end at the bottom");
    v.wheel(false).wheel(false);
    assert_eq!(v.body(), vec!["  abcdefghij", "2 short", "3 klmnopqrstklmnopqrst"]);
}

#[test]
fn the_wheel_scrolls_one_line_at_a_time_without_wrapping() {
    let dir = Repo::plain();
    dir.write("f.txt", &numbered(20));
    let mut v = Viewer::new(30, 6);
    v.open(&dir.join("f.txt"));

    v.wheel(true);
    assert!(v.body()[0].trim_start().starts_with("2 "), "{:?}", v.body());
    v.wheel(false).wheel(false);
    assert!(v.body()[0].trim_start().starts_with("1 "), "stops at the top: {:?}", v.body());
}

#[test]
fn a_cut_line_ends_in_a_mark_and_a_line_that_fits_does_not() {
    let dir = Repo::plain();
    dir.write("f.txt", &format!("{}\n{}\n", "abcdefghij".repeat(5), "x".repeat(20)));
    let mut v = Viewer::new(25, 10); // 20 columns of text beside the gutter

    assert_eq!(v.open(&dir.join("f.txt")).body()[..2], ["1 abcdefghijabcdefghi›", "2 xxxxxxxxxxxxxxxxxxxx"]);
}

#[test]
fn the_footer_says_how_to_see_cut_lines_until_wrap_is_on() {
    let dir = Repo::plain();
    dir.write("long.txt", &format!("short\n{}\n", "abcdefghij".repeat(5)));
    dir.write("short.txt", "short\n");
    let mut v = Viewer::new(30, 10);

    v.open(&dir.join("short.txt"));
    assert_eq!(v.status_line(), "", "nothing cut, no hint");
    v.open(&dir.join("long.txt"));
    assert_eq!(v.status_line(), "long lines cut — w to wrap");
    v.press("/");
    assert_eq!(v.status_line(), "/", "the search prompt comes first");
    v.press("esc").press("w");
    assert_eq!(v.status_line(), "", "wrapped: nothing cut");
}

#[test]
fn turning_wrap_off_at_the_end_keeps_the_last_line_above_the_hint() {
    let dir = Repo::plain();
    let lines: String = (1..=20).map(|i| format!("{i} {}\n", "x".repeat(40))).collect();
    dir.write("f.txt", &format!("{lines}last\n"));
    let mut v = Viewer::new(30, 8);
    v.open(&dir.join("f.txt")).press_all(&["w", "G"]);

    v.press("w");

    let body = v.body();
    assert_eq!(body.last().unwrap(), "long lines cut — w to wrap");
    assert_eq!(body[body.len() - 2], "21 last", "the last line is just above the hint");
}

#[test]
fn with_wrap_on_a_match_below_wrapped_lines_is_scrolled_into_view() {
    let dir = Repo::plain();
    let long = "x".repeat(60); // three rows each at this width
    dir.write("f.txt", &format!("{long}\n{long}\n{long}\nneedle\n"));
    let mut v = Viewer::new(25, 8); // 6 rows for text: the needle is line 4 but row 10

    v.open(&dir.join("f.txt")).press("w");
    v.press("/").type_text("needle").press("enter");

    assert!(v.body().iter().any(|l| l == "4 needle"), "the match is on screen: {:?}", v.body());
}

#[test]
fn with_wrap_on_a_match_already_on_screen_does_not_move_the_view() {
    let dir = Repo::plain();
    let long = "x".repeat(60);
    dir.write("f.txt", &format!("{long}\nneedle\n{long}\n{long}\n{long}\n"));
    let mut v = Viewer::new(25, 8);
    v.open(&dir.join("f.txt")).press("w");
    let top = v.top();

    v.press("/").type_text("needle").press("enter");

    assert_eq!(v.top(), top);
}
