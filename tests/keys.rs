mod support;

use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use support::{Repo, Tree, Viewer};
use twig::viewer::Effect;

fn three() -> Repo {
    let repo = Repo::new();
    repo.write("a", "").write("b", "").write("c", "");
    repo
}

#[test]
fn a_line_replaces_the_actions_defaults() {
    let repo = three();
    let mut tree = Tree::open(repo.path());

    tree.keys_conf("[tree]\ndown = x\n");

    tree.press("j");
    assert_eq!(tree.selected(), "a", "j no longer moves down");
    tree.press("down");
    assert_eq!(tree.selected(), "a", "nor does the arrow");
    tree.press("x");
    assert_eq!(tree.selected(), "b");
    tree.press("k");
    assert_eq!(tree.selected(), "a", "other actions keep their defaults");
}

#[test]
fn a_reassigned_key_leaves_its_old_action() {
    let repo = three();
    let mut tree = Tree::open(repo.path());

    tree.keys_conf("[tree]\ndown = k\n");

    tree.press("k");
    assert_eq!(tree.selected(), "b", "k now moves down");
    tree.press("up");
    assert_eq!(tree.selected(), "a", "up keeps its other key");
}

#[test]
fn none_unbinds_and_comments_and_other_sections_are_ignored() {
    let repo = three();
    let mut tree = Tree::open(repo.path());

    tree.keys_conf("# my keys\n[viewer]\ndown = x\n\n[tree]\nquit = none   # never close by accident\n");

    tree.press("q");
    assert!(!tree.quit_requested());
    tree.press("x");
    assert_eq!(tree.selected(), "a", "the viewer section doesn't touch the tree");
    assert_eq!(tree.status_line(), "", "no errors");
}

#[test]
fn mistakes_show_in_the_status_line_until_fixed() {
    let repo = three();
    let mut tree = Tree::open_sized(repo.path(), 60, 20);

    tree.keys_conf("[tree]\nfly = x\ndown = hyper+j\n");
    assert_eq!(tree.status_line(), "keys.conf:2: unknown action fly (and 1 more)");

    tree.keys_conf("[tree]\ndown = J\n");
    assert_eq!(tree.status_line(), "", "a fixed file clears the error");
    tree.press("J");
    assert_eq!(tree.selected(), "b");
}

#[test]
fn hot_reload_goes_back_to_defaults_when_the_file_empties() {
    let repo = three();
    let mut tree = Tree::open(repo.path());
    tree.keys_conf("[tree]\ndown = x\n");

    tree.keys_conf("");

    tree.press("j");
    assert_eq!(tree.selected(), "b");
}

#[test]
fn modified_keys_can_be_bound() {
    let repo = three();
    let mut tree = Tree::open(repo.path());

    tree.keys_conf("[tree]\ndown = cmd+j alt+n ctrl+n\n");

    tree.press_with(KeyCode::Char('j'), KeyModifiers::SUPER);
    tree.press_with(KeyCode::Char('n'), KeyModifiers::ALT);
    assert_eq!(tree.selected(), "c");
    tree.press("j");
    assert_eq!(tree.selected(), "c", "plain j was taken off");
}

#[test]
fn question_mark_shows_the_current_bindings_and_any_key_closes_it() {
    let repo = three();
    let mut tree = Tree::open_sized(repo.path(), 60, 40);
    tree.keys_conf("[tree]\ndown = x\nquit = none\n");

    tree.press("?");
    let screen = tree.screen();
    assert!(screen[0].starts_with("Keys"));
    assert!(screen.iter().any(|l| l.starts_with("x ") && l.ends_with("move down")), "{screen:#?}");
    assert!(
        screen.iter().any(|l| l.starts_with("none") && l.ends_with("close the tree")),
        "an unbound action says none, as keys.conf would"
    );

    tree.press("x");
    assert_eq!(tree.selected(), "a", "the key that closes help does nothing else");
    assert!(!tree.screen()[0].starts_with("Keys"));
}

#[test]
fn go_to_file_editing_keys_stay_fixed() {
    let repo = three();
    let mut tree = Tree::open(repo.path());
    tree.keys_conf("[tree]\ndown = j x\n");

    tree.press("/").type_text("x");

    assert_eq!(tree.screen()[1], "/ x", "x types into the query");
}

#[test]
fn the_viewer_is_rebound_from_its_own_section() {
    let dir = Repo::plain();
    dir.write("f.txt", &(1..=50).map(|i| format!("{i}\n")).collect::<String>());
    let mut v = Viewer::new(30, 11);
    v.open(&dir.join("f.txt"));

    v.keys_conf("[viewer]\ndown = x\nback = q\n");

    v.press("x");
    assert_eq!(v.top(), " 2 2");
    v.press("q");
    assert_eq!(v.effects().last(), Some(&Effect::FocusTree), "q is now back, not close");
    assert_eq!(v.strip(), "f.txt");
}

#[test]
fn viewer_cmd_keys_bind_and_errors_show() {
    let dir = Repo::plain();
    dir.write("f.txt", "needle\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("f.txt"));

    v.press_with(KeyCode::Char('f'), KeyModifiers::SUPER);
    assert_eq!(v.status_line(), "/", "cmd+f finds by default");
    v.press("esc");

    v.keys_conf("[viewer]\nfind = cmd+k nope+k\n");
    assert_eq!(v.status_line(), "keys.conf:2: unknown key nope+k");
}

#[test]
fn viewer_tab_numbers_stay_fixed() {
    let dir = Repo::plain();
    dir.write("a", "a\n").write("b", "b\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("a")).open(&dir.join("b"));
    v.keys_conf("[viewer]\ndown = 1\n");

    v.press("1");

    assert_eq!(v.active(), "a");
}

#[test]
fn viewer_help_lists_the_viewer_s_bindings() {
    let mut v = Viewer::new(60, 40);

    v.press("?");

    let screen = v.screen();
    assert!(screen.iter().any(|l| l.contains("edit in $EDITOR")));
    assert!(screen.iter().any(|l| l.starts_with("Q ctrl+c") && l.ends_with("close the viewer")), "{screen:#?}");
}

#[test]
fn twig_keys_prints_every_action_commented_out() {
    let out =
        std::process::Command::new(env!("CARGO_BIN_EXE_twig")).arg("keys").env_remove("REX_BLOCK").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();

    assert!(text.contains("[tree]\n") && text.contains("[viewer]\n"));
    for (a, _, _) in twig::keys::TREE.iter().chain(twig::keys::VIEWER) {
        assert!(text.lines().any(|l| l.starts_with(&format!("# {a} ")) || l.starts_with(&format!("# {a}="))), "{a}");
    }
    assert!(text.contains("# down          = j down                 # move down"));
    // Uncommenting the whole file gives exactly the defaults, with no errors.
    let uncommented: String = text
        .lines()
        .map(|l| l.strip_prefix("# ").filter(|r| r.contains(" = ")).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n");
    for pane in [twig::keys::Pane::Tree, twig::keys::Pane::Viewer] {
        let (_, errors) = twig::keys::Keymap::parse(pane, &uncommented);
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[test]
fn the_help_scrolls_when_the_pane_is_shorter_than_the_list() {
    let repo = three();
    let mut tree = Tree::open_sized(repo.path(), 70, 8); // 7 rows of bindings

    tree.press("?");
    let first = tree.screen();
    assert!(first[0].contains("j/k scroll"), "{first:#?}");
    assert!(first[1].ends_with("move down"));

    tree.press("j");
    assert!(tree.screen()[1].ends_with("move up"), "scrolled one row");
    tree.press_all(&["G", "?"]); // G isn't a scroll key: it closes the help and does nothing else
    let reopened = tree.screen();
    assert!(reopened[1].ends_with("move down"), "reopening starts at the top again");
    for _ in 0..100 {
        tree.press("j");
    }
    assert!(tree.screen().last().unwrap().ends_with("close the tree"), "scrolls to the last binding and stops");
    tree.press("x");
    assert!(!tree.screen()[0].starts_with("Keys"));
    assert_eq!(tree.selected(), "a", "the key that closes help does nothing else");
}
