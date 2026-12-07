mod support;

use ratatui::crossterm::event::{MouseButton, MouseEventKind};
use support::{Repo, Sent, TERMINAL, Tree};
use twig::actions::{osc52, shell_quote};

fn repo_with(files: &[&str]) -> Repo {
    let repo = Repo::new();
    for f in files {
        repo.write(f, "");
    }
    repo
}

#[test]
fn a_types_the_absolute_path_and_a_space_into_the_followed_terminal() {
    let repo = repo_with(&["main.rs"]);
    let mut tree = Tree::open_following(repo.path());

    tree.press("a");

    let path = repo.join("main.rs").to_string_lossy().into_owned();
    assert_eq!(tree.sent(), [Sent::Text(TERMINAL.into(), format!("{path} "))]);
    assert_eq!(tree.status_line(), "sent main.rs");
}

#[test]
fn a_quotes_paths_the_shell_would_split() {
    let repo = repo_with(&["my notes.md", "it's.txt"]);
    let mut tree = Tree::open_following(repo.path());

    tree.press("a").press_all(&["j", "a"]);

    let dir = repo.path().to_string_lossy().into_owned();
    assert_eq!(
        tree.sent(),
        [
            Sent::Text(TERMINAL.into(), format!("'{dir}/it'\\''s.txt' ")),
            Sent::Text(TERMINAL.into(), format!("'{dir}/my notes.md' ")),
        ]
    );
}

#[test]
fn a_works_on_folders_and_can_send_several_paths_in_a_row() {
    let repo = repo_with(&["src/a.rs", "b.rs"]);
    let mut tree = Tree::open_following(repo.path());

    tree.press_all(&["a", "j", "a"]);

    assert_eq!(tree.sent().len(), 2);
    assert_eq!(tree.selected(), "b.rs", "the tree keeps the selection (and focus)");
}

#[test]
fn a_without_a_followed_terminal_says_so() {
    let repo = repo_with(&["main.rs"]);
    let mut tree = Tree::open(repo.path());

    tree.press("a");

    assert!(tree.sent().is_empty());
    assert_eq!(tree.status_line(), "no followed terminal to send the path to");
}

#[test]
fn a_after_the_followed_terminal_closed_says_so() {
    let repo = repo_with(&["main.rs"]);
    let mut tree = Tree::open_following(repo.path());
    tree.terminal_closed();

    tree.press("a");

    assert!(tree.sent().is_empty());
}

#[test]
fn y_copies_the_relative_path_and_capital_y_the_absolute_one() {
    let repo = repo_with(&["src/deep/lib.rs"]);
    let mut tree = Tree::open(repo.path());
    tree.press_all(&["l", "l", "l", "l"]); // src open, into deep, deep open, onto lib.rs

    tree.press("y");
    assert_eq!(tree.status_line(), "copied src/deep/lib.rs");
    tree.press("Y");

    let abs = repo.join("src/deep/lib.rs").to_string_lossy().into_owned();
    assert_eq!(tree.sent(), [Sent::Copy("src/deep/lib.rs".into()), Sent::Copy(abs)]);
}

#[test]
fn capital_r_shows_in_the_file_manager_and_capital_o_opens_with_the_default_app() {
    let repo = repo_with(&["report.pdf"]);
    let mut tree = Tree::open(repo.path());

    tree.press_all(&["R", "O"]);

    assert_eq!(tree.sent(), [Sent::Show(repo.join("report.pdf")), Sent::OpenDefault(repo.join("report.pdf"))]);
}

#[test]
fn a_click_selects_and_a_second_click_activates() {
    let repo = repo_with(&["src/a.rs", "b.txt", "c.txt"]);
    let mut tree = Tree::open(repo.path());
    let click = MouseEventKind::Down(MouseButton::Left);

    tree.mouse(click, 5, 3); // row 3 is the third entry: c.txt
    assert_eq!(tree.selected(), "c.txt");
    tree.mouse(click, 5, 1);
    assert_eq!(tree.selected(), "src");
    assert_eq!(tree.rows(), vec!["› src", "b.txt", "c.txt"], "the first click only selects");
    tree.mouse(click, 5, 1);
    assert_eq!(tree.rows(), vec!["⌄ src", "a.rs", "b.txt", "c.txt"], "a second click opens the folder");
    tree.mouse(click, 5, 15); // below the last row
    assert_eq!(tree.selected(), "src");
    tree.mouse(click, 5, 0); // the header
    assert_eq!(tree.selected(), "src");
}

#[test]
fn the_wheel_scrolls_the_view() {
    let repo = Repo::new();
    for i in 0..30 {
        repo.write(&format!("f{i:02}"), "");
    }
    let mut tree = Tree::open_sized(repo.path(), 30, 11); // header + 10 rows

    tree.mouse(MouseEventKind::ScrollDown, 5, 5);
    assert_eq!(tree.rows().first().unwrap(), "f03");
    assert_eq!(tree.selected(), "f03", "the selection is carried along when it would leave the view");
    tree.mouse(MouseEventKind::ScrollDown, 5, 5);
    tree.mouse(MouseEventKind::ScrollUp, 5, 5);
    assert_eq!(tree.rows().first().unwrap(), "f03");
    assert_eq!(tree.selected(), "f06");
    for _ in 0..20 {
        tree.mouse(MouseEventKind::ScrollDown, 5, 5);
    }
    assert_eq!(tree.rows().last().unwrap(), "f29", "stops at the end");
}

#[test]
fn shell_quote_leaves_plain_paths_bare() {
    assert_eq!(shell_quote("/Users/me/src/main.rs"), "/Users/me/src/main.rs");
    assert_eq!(shell_quote("/a/b-c_d.e,f:g@h%i+j=k"), "/a/b-c_d.e,f:g@h%i+j=k");
    assert_eq!(shell_quote("/a b"), "'/a b'");
    assert_eq!(shell_quote("/it's"), r"'/it'\''s'");
    assert_eq!(shell_quote("/$(rm -rf ~)"), "'/$(rm -rf ~)'");
    assert_eq!(shell_quote("/a\"b`c"), "'/a\"b`c'");
}

#[test]
fn shell_quote_never_types_a_control_character() {
    assert_eq!(shell_quote("/a\nrm -rf ~\n"), r"$'/a\x0arm -rf ~\x0a'");
    assert_eq!(shell_quote("/x\x1b[201~\x03'\\"), r"$'/x\x1b[201~\x03\'\\'");
    assert_eq!(shell_quote("/c1\u{85}"), r"$'/c1\xc2\x85'");
    for nasty in ["/a\nb", "/a\rb", "/a\x7fb", "/a\x1bb", "/a\u{9b}b"] {
        assert!(!shell_quote(nasty).chars().any(char::is_control), "{nasty:?}");
    }
}

#[test]
fn a_sends_a_name_with_a_newline_without_any_control_character() {
    let repo = repo_with(&["evil\nname"]);
    let mut tree = Tree::open_following(repo.path());

    tree.press("a");

    let dir = repo.path().to_string_lossy().into_owned();
    assert_eq!(tree.sent(), [Sent::Text(TERMINAL.into(), format!("$'{dir}/evil\\x0aname' "))]);
}

#[test]
fn osc52_wraps_base64_text_for_the_clipboard() {
    assert_eq!(osc52("src/main.rs"), "\x1b]52;c;c3JjL21haW4ucnM=\x07");
}

#[test]
fn open_with_default_app_reaches_the_rex_client_when_this_machine_has_no_desktop() {
    use twig::actions::openers;
    assert_eq!(openers(true, true), vec![&["open"][..]]);
    // A Linux desktop: its own opener first, the Rex client as a fallback.
    assert_eq!(openers(false, true), vec![&["xdg-open"][..], &["rex", "open", "--"][..]]);
    // A headless Rex server: only the client can open it.
    assert_eq!(openers(false, false), vec![&["rex", "open", "--"][..]]);
}

#[test]
fn a_failed_opener_s_own_reason_reaches_the_status_line() {
    use twig::actions::last_line;
    let stderr = b"rex open: using Mac\nError: Rex.app is not accepting actions. Turn on Remote Control.\n\n";
    assert_eq!(last_line(stderr), "Rex.app is not accepting actions. Turn on Remote Control.");
    assert_eq!(last_line(b"bad \x1b[31mthing\n"), "bad ?[31mthing");
    assert_eq!(last_line(b""), "");
}

#[test]
fn y_copies_a_name_with_a_newline_shell_quoted_so_pasting_it_never_presses_enter() {
    let repo = repo_with(&["evil\nname", "plain name"]);
    let mut tree = Tree::open(repo.path());

    tree.press("y"); // evil\nname sorts first
    tree.press("Y");
    tree.press("j");
    tree.press("y"); // an ordinary name is copied as it is, spaces and all

    let dir = repo.path().to_string_lossy().into_owned();
    assert_eq!(
        tree.sent(),
        [
            Sent::Copy("$'evil\\x0aname'".into()),
            Sent::Copy(format!("$'{dir}/evil\\x0aname'")),
            Sent::Copy("plain name".into()),
        ]
    );
}
