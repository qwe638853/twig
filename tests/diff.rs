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

fn long_change() -> Repo {
    let repo = Repo::new();
    repo.write("f.txt", &format!("{}\nend\n", "a".repeat(30))).commit_all();
    repo.write("f.txt", &format!("{}\nend\n", "一二三四五六七八九十".repeat(2)));
    repo
}

#[test]
fn a_cut_diff_line_ends_in_a_mark_on_its_tint() {
    let repo = long_change();
    let mut v = Viewer::new(20, 12);

    v.open_diff(&repo.join("f.txt"), None);

    assert_eq!(
        v.body()[..5],
        ["Diff vs HEAD", "@@ -1,2 +1,2 @@", "-aaaaaaaaaaaaaaaaaa›", "+一二三四五六七八九›", " end"]
    );
    let screen = v.screen();
    let y = screen.iter().position(|l| l.starts_with("-a")).unwrap() as u16;
    let mark = v.cell_at(19, y);
    assert_eq!(mark.symbol(), "›");
    assert_eq!(mark.bg, v.bg_of_line("-a"), "the mark sits on the line's tint");
}

#[test]
fn a_diff_with_cut_lines_says_how_to_see_them() {
    let repo = long_change();
    let mut v = Viewer::new(30, 12);

    v.open_diff(&repo.join("f.txt"), None);

    assert_eq!(v.status_line(), "long lines cut — w to wrap");
}

#[test]
fn w_wraps_diff_lines_with_the_sign_on_the_first_row_and_the_tint_on_every_row() {
    let repo = long_change();
    let mut v = Viewer::new(20, 12); // 19 columns beside the sign

    v.open_diff(&repo.join("f.txt"), None).press("w");

    assert_eq!(
        v.body(),
        vec![
            "Diff vs HEAD",
            "@@ -1,2 +1,2 @@",
            "-aaaaaaaaaaaaaaaaaaa",
            " aaaaaaaaaaa",
            "+一二三四五六七八九",
            " 十一二三四五六七八",
            " 九十",
            " end",
        ]
    );
    assert_eq!(v.bg_of_line(" aaaa"), v.bg_of_line("-aaaa"));
    assert_eq!(v.bg_of_line(" 九十"), v.bg_of_line("+一二"));
    assert_eq!(v.bg_of_line(" end"), Color::Reset);
}

#[test]
fn a_wrapped_diff_scrolls_to_its_end_and_the_wheel_moves_a_row_at_a_time() {
    let repo = Repo::new();
    let old: String = (0..4).map(|i| format!("{i}{}\n", "a".repeat(30))).collect();
    repo.write("f.txt", &format!("{old}end\n")).commit_all();
    repo.write("f.txt", &format!("{}end\n", old.replace('a', "b")));
    let mut v = Viewer::new(20, 6); // the header, then 4 rows

    v.open_diff(&repo.join("f.txt"), None).press_all(&["w", "G"]);
    assert_eq!(v.body().last().unwrap(), " end", "the last line is on screen");

    v.press("g");
    assert_eq!(v.body()[1..3], ["@@ -1,5 +1,5 @@", "-0aaaaaaaaaaaaaaaaaa"]);
    v.wheel(true).wheel(true);
    assert_eq!(v.body()[1..3], [" aaaaaaaaaaaa", "-1aaaaaaaaaaaaaaaaaa"], "one row, not a whole line");
}

#[test]
fn a_match_on_a_wrapped_diff_row_is_highlighted_where_it_is_drawn() {
    let repo = Repo::new();
    repo.write("f.txt", "old\n").commit_all();
    repo.write("f.txt", &format!("\t{}needle tail\n", "x".repeat(20)));
    let mut v = Viewer::new(20, 12); // 19 columns beside the sign; the tab character is four spaces

    v.open_diff(&repo.join("f.txt"), None).press("w");
    v.press("/").type_text("needle").press("enter");

    let screen = v.screen();
    let y = screen.iter().position(|l| l.contains("needle")).unwrap();
    assert_eq!(screen[y], " xxxxxneedle tail", "the match sits on the second row");
    let x = screen[y].find("needle").unwrap() as u16;
    for dx in 0..6 {
        assert_eq!(v.cell_at(x + dx, y as u16).bg, Color::Yellow, "column {dx} of the match");
    }
    assert_ne!(v.cell_at(x + 6, y as u16).bg, Color::Yellow, "and no further");
}

#[test]
fn nothing_is_lost_when_diff_lines_wrap_at_any_width() {
    let added = "中文 mixed with ASCII, 一段很長的說明文字 and a long_identifier_name 結尾";
    let repo = Repo::new();
    repo.write("f.txt", "old\n").commit_all();
    repo.write("f.txt", &format!("{added}\n"));

    for width in (4..=40u16).step_by(3) {
        let mut v = Viewer::new(width, 60);
        v.open_diff(&repo.join("f.txt"), None).press("w");
        let body = v.body();
        let start = body.iter().position(|l| l.starts_with('+')).unwrap();
        let rows = &body[start..];
        let text: String = rows.iter().map(|r| r.chars().skip(1).collect::<String>()).collect();
        assert_eq!(text.replace(' ', ""), added.replace(' ', ""), "width {width}");
        for r in rows {
            assert!(twig::text::width(r) <= width as usize, "width {width}: {r:?}");
        }
    }
}

fn wrapped_change() -> Repo {
    let repo = Repo::new();
    let old: String = (0..4).map(|i| format!("{i}{}\n", "a".repeat(30))).collect();
    repo.write("f.txt", &format!("{old}end\n")).commit_all();
    repo.write("f.txt", &format!("{}end\n", old.replace('a', "b")));
    repo
}

#[test]
fn a_wrapped_diff_at_its_end_stays_there_when_the_file_changes() {
    let repo = wrapped_change();
    let mut v = Viewer::new(20, 6);
    v.open_diff(&repo.join("f.txt"), None).press_all(&["w", "G"]);
    assert_eq!(v.body().last().unwrap(), " end");

    v.changed(&repo.join("f.txt"));

    assert_eq!(v.body().last().unwrap(), " end", "still at the end");
}

#[test]
fn rows_scrolled_past_in_the_contents_are_not_skipped_in_the_diff() {
    let repo = wrapped_change();
    let mut v = Viewer::new(20, 12);
    v.open(&repo.join("f.txt")).press("w").wheel(true); // the first line's first row scrolled past

    v.press("d");

    assert_eq!(v.body()[1], "@@ -1,5 +1,5 @@", "the diff starts at its first row");
}

#[test]
fn with_wrap_on_a_diff_match_below_wrapped_lines_is_scrolled_into_view() {
    let repo = wrapped_change();
    let mut v = Viewer::new(20, 13); // 10 rows below the header; " end" is line 10 but row 18

    v.open_diff(&repo.join("f.txt"), None).press("w");
    v.press("/").type_text("end").press("enter");

    assert!(v.body().iter().any(|l| l == " end"), "the match is on screen: {:?}", v.body());
}
