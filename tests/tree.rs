mod support;

use ratatui::style::{Color, Modifier};
use support::{Repo, Tree};

#[test]
fn lists_folders_before_files_sorted_case_insensitively_with_dotfiles_but_not_dot_git() {
    let repo = Repo::new();
    repo.write("b.txt", "")
        .write("A.txt", "")
        .write("src/main.rs", "")
        .write("docs/x.md", "")
        .write(".github/ci.yml", "");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.rows(), vec!["› .github", "› docs", "› src", "A.txt", "b.txt"]);
}

#[test]
fn hides_gitignored_entries() {
    let repo = Repo::new();
    repo.write(".gitignore", "target/\n*.log\n")
        .write("target/debug/app", "")
        .write("app.log", "")
        .write("main.rs", "");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.rows(), vec![".gitignore", "main.rs"]);
}

#[test]
fn project_root_is_the_git_toplevel_when_started_in_a_subdirectory() {
    let repo = Repo::new();
    repo.write("src/deep/lib.rs", "").write("README.md", "");

    let mut tree = Tree::open(&repo.join("src/deep"));

    assert_eq!(tree.rows(), vec!["› src", "README.md"]);
}

#[test]
fn project_root_is_the_directory_itself_outside_git() {
    let dir = Repo::plain();
    dir.write("notes/a.txt", "").write("todo.txt", "");

    let mut tree = Tree::open(&dir.join("notes"));

    assert_eq!(tree.rows(), vec!["a.txt"]);
}

#[test]
fn selection_starts_on_the_first_row_and_moves_with_j_and_k() {
    let repo = Repo::new();
    repo.write("a", "").write("b", "").write("c", "");
    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.selected(), "a");
    tree.press_all(&["j", "j"]);
    assert_eq!(tree.selected(), "c");
    tree.press("j");
    assert_eq!(tree.selected(), "c", "stops at the last row");
    tree.press_all(&["k", "up"]);
    assert_eq!(tree.selected(), "a");
    tree.press("down");
    assert_eq!(tree.selected(), "b");
}

#[test]
fn l_expands_a_folder_then_enters_it_and_h_walks_back_out() {
    let repo = Repo::new();
    repo.write("src/a.rs", "").write("src/b.rs", "").write("z.txt", "");
    let mut tree = Tree::open(repo.path());

    tree.press("l");
    assert_eq!(tree.rows(), vec!["⌄ src", "a.rs", "b.rs", "z.txt"]);
    assert!(tree.screen()[2].starts_with("│   a.rs "), "children are indented under their folder with a guide");
    assert_eq!(tree.selected(), "src", "expanding keeps the selection on the folder");

    tree.press("right");
    assert_eq!(tree.selected(), "a.rs", "l on an open folder moves to its first child");

    tree.press("h");
    assert_eq!(tree.selected(), "src", "h on a file moves to its folder");

    tree.press("left");
    assert_eq!(tree.rows(), vec!["› src", "z.txt"], "h on an open folder collapses it");
}

#[test]
fn enter_toggles_a_folder() {
    let repo = Repo::new();
    repo.write("src/a.rs", "");
    let mut tree = Tree::open(repo.path());

    tree.press("enter");
    assert_eq!(tree.rows(), vec!["⌄ src", "a.rs"]);
    tree.press("enter");
    assert_eq!(tree.rows(), vec!["› src"]);
}

fn thirty_files() -> Repo {
    let repo = Repo::new();
    for i in 0..30 {
        repo.write(&format!("f{i:02}"), "");
    }
    repo
}

#[test]
fn g_and_capital_g_jump_to_the_ends_and_the_view_scrolls_to_keep_the_selection_visible() {
    let repo = thirty_files();
    let mut tree = Tree::open_sized(repo.path(), 30, 11); // header + 10 rows

    tree.press("G");
    assert_eq!(tree.selected(), "f29");
    assert_eq!(tree.rows().last().unwrap(), "f29");
    tree.press("g");
    assert_eq!(tree.selected(), "f00");
    tree.press("end");
    assert_eq!(tree.selected(), "f29");
    tree.press("home");
    assert_eq!(tree.rows().first().unwrap(), "f00");
}

#[test]
fn half_page_keys_move_half_the_visible_rows() {
    let repo = thirty_files();
    let mut tree = Tree::open_sized(repo.path(), 30, 11);

    tree.press("ctrl+d");
    assert_eq!(tree.selected(), "f05");
    tree.press("pgdn");
    assert_eq!(tree.selected(), "f10");
    tree.press("ctrl+u");
    assert_eq!(tree.selected(), "f05");
    tree.press("pgup");
    assert_eq!(tree.selected(), "f00");
}

#[test]
fn q_asks_to_quit() {
    let repo = Repo::new();
    let mut tree = Tree::open(repo.path());
    assert!(!tree.quit_requested());
    tree.press("q");
    assert!(tree.quit_requested());
}

fn committed(files: &[&str]) -> Repo {
    let repo = Repo::new();
    for f in files {
        repo.write(f, "one\n");
    }
    repo.commit_all();
    repo
}

#[test]
fn colours_files_by_git_status() {
    let repo = committed(&["clean.txt", "edited.txt"]);
    repo.write("edited.txt", "two\n").write("staged.txt", "new\n").write("untracked.txt", "new\n");
    repo.git(&["add", "staged.txt"]);

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("clean.txt"), Color::Reset);
    assert_eq!(tree.colour_of("edited.txt"), Color::Yellow);
    assert_eq!(tree.colour_of("staged.txt"), Color::Green);
    assert_eq!(tree.colour_of("untracked.txt"), Color::Green);
}

#[test]
fn shows_a_one_letter_status_at_the_right_edge() {
    let repo = committed(&["edited.txt", "staged.txt"]);
    repo.write("edited.txt", "two\n").write("new.txt", "").write("staged.txt", "two\n").write("added.txt", "");
    repo.git(&["add", "staged.txt", "added.txt"]);

    let mut tree = Tree::open_sized(repo.path(), 30, 10);
    tree.press("n"); // line counts off: this is about the letter

    let screen = tree.screen();
    assert_eq!(screen[1], format!("{:<29}{}", "  added.txt", "A"));
    assert_eq!(screen[2], format!("{:<29}{}", "  edited.txt", "M"));
    assert_eq!(screen[3], format!("{:<29}{}", "  new.txt", "U"));
    assert_eq!(screen[4], format!("{:<29}{}", "  staged.txt", "M"), "staged and unstaged edits look the same");
}

#[test]
fn marks_conflicted_files_with_a_bright_red_bang() {
    let repo = committed(&["f.txt"]);
    repo.git(&["checkout", "-q", "-b", "other"]).write("f.txt", "other\n").commit_all();
    repo.git(&["checkout", "-q", "main"]).write("f.txt", "main\n").commit_all();
    let merge = std::process::Command::new("git")
        .args([
            "-C",
            repo.path().to_str().unwrap(),
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "merge",
            "-q",
            "other",
        ])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(!merge.status.success(), "the merge should conflict");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("f.txt"), Color::LightRed);
    assert!(tree.row("f.txt").ends_with(" !"));
}

#[test]
fn colours_every_folder_that_contains_changes() {
    let repo = committed(&["src/core/a.rs", "docs/x.md"]);
    repo.write("src/core/a.rs", "two\n");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("src"), Color::Yellow);
    assert!(tree.row("src").ends_with(" ●"), "a changed folder carries a dot");
    assert_eq!(tree.colour_of("docs"), Color::Reset);
    assert!(!tree.row("docs").ends_with("●"));
    tree.press_all(&["G", "l"]); // src is last among folders: docs, src
    assert_eq!(tree.colour_of("core"), Color::Yellow);
}

#[test]
fn shows_deleted_files_greyed_in_place() {
    let repo = committed(&["a.txt", "gone.txt", "z.txt"]);
    repo.remove("gone.txt");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.rows(), vec!["a.txt", "gone.txt", "z.txt"]);
    assert_eq!(tree.colour_of("gone.txt"), Color::Red);
    assert!(tree.modifiers_of("gone.txt").contains(Modifier::CROSSED_OUT));
    assert!(tree.row("gone.txt").ends_with(" D"));
}

#[test]
fn a_file_system_change_refreshes_listing_and_colours() {
    let repo = committed(&["a.txt"]);
    let mut tree = Tree::open(repo.path());
    assert_eq!(tree.rows(), vec!["a.txt"]);

    repo.write("b.txt", "new\n").write("a.txt", "two\n");
    tree.fs_changed(&[repo.join("b.txt"), repo.join("a.txt")]);

    assert_eq!(tree.rows(), vec!["a.txt", "b.txt"]);
    assert_eq!(tree.colour_of("a.txt"), Color::Yellow);
    assert_eq!(tree.colour_of("b.txt"), Color::Green);
}

#[test]
fn a_commit_seen_through_the_git_index_clears_the_colours() {
    let repo = committed(&["a.txt"]);
    repo.write("a.txt", "two\n");
    let mut tree = Tree::open(repo.path());
    assert_eq!(tree.colour_of("a.txt"), Color::Yellow);

    repo.commit_all();
    tree.fs_changed(&[repo.join(".git/index")]);

    assert_eq!(tree.colour_of("a.txt"), Color::Reset);
}

#[test]
fn changes_only_inside_ignored_folders_do_not_rerun_git() {
    let repo = Repo::new();
    repo.write(".gitignore", "target/\n").write("target/out", "").commit_all();
    let mut tree = Tree::open(repo.path());
    let before = tree.git_runs();

    repo.write("target/out2", "");
    tree.fs_changed(&[repo.join("target/out2")]);
    assert_eq!(tree.git_runs(), before);

    repo.write("src.rs", "");
    tree.fs_changed(&[repo.join("src.rs"), repo.join("target/out3")]);
    assert_eq!(tree.git_runs(), before + 1);
}

#[test]
fn r_refreshes_by_hand() {
    let repo = committed(&["a.txt"]);
    let mut tree = Tree::open(repo.path());

    repo.write("b.txt", "");
    tree.press("r");

    assert_eq!(tree.rows(), vec!["a.txt", "b.txt"]);
    assert_eq!(tree.colour_of("b.txt"), Color::Green);
}

#[test]
fn colours_a_folder_by_the_most_important_change_inside() {
    let repo = committed(&["lib/a.rs", "lib/b.rs"]);
    repo.write("lib/a.rs", "two\n").write("lib/new.rs", "");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("lib"), Color::Yellow, "modified outranks untracked");
}

#[test]
fn header_names_the_project_in_capitals_and_the_branch() {
    let repo = committed(&["a.txt"]);
    let mut tree = Tree::open(repo.path());
    let name = repo.path().file_name().unwrap().to_string_lossy().to_uppercase();

    assert_eq!(tree.header(), format!("{name} · main · vs HEAD"));
}

#[test]
fn never_runs_a_command_configured_by_the_repository() {
    let repo = committed(&["a.txt"]);
    let marker = repo.join("pwned");
    let hook = repo.join("hook.sh");
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    repo.git(&["config", "core.fsmonitor", hook.to_str().unwrap()]);
    repo.write("a.txt", "two\n");

    let mut tree = Tree::open(repo.path());

    assert_eq!(tree.colour_of("a.txt"), Color::Yellow, "status still works");
    assert!(!marker.exists(), "the repository's fsmonitor command ran");
}

#[test]
fn control_characters_in_names_are_drawn_harmlessly() {
    let repo = Repo::new();
    repo.write("evil\x1b]0;owned\x07name", "").write("two\nlines", "").write("rtl\u{202e}txt.exe", "");

    let mut tree = Tree::open(repo.path());

    let screen = tree.screen().join("\n");
    assert!(!screen.contains('\x1b') && !screen.contains('\x07') && !screen.contains('\u{202e}'));
    assert_eq!(tree.rows(), vec!["evil?]0;owned?name", "rtl?txt.exe", "two?lines"]);
}

#[test]
fn enter_on_a_file_opens_it_in_the_viewer_and_moves_focus_there() {
    let repo = Repo::new();
    repo.write("src/a.rs", "").write("b.txt", "");
    let mut tree = Tree::open(repo.path());

    tree.press_all(&["j", "enter"]);

    assert_eq!(tree.opened(), [(repo.join("b.txt"), None, true)]);
}

#[test]
fn space_and_o_open_in_the_viewer_keeping_focus_in_the_tree() {
    let repo = Repo::new();
    repo.write("a.txt", "").write("b.txt", "");
    let mut tree = Tree::open(repo.path());

    tree.press_all(&[" ", "j", "o"]);

    assert_eq!(tree.opened(), [(repo.join("a.txt"), None, false), (repo.join("b.txt"), None, false)]);
}

#[test]
fn space_on_a_folder_does_nothing() {
    let repo = Repo::new();
    repo.write("src/a.rs", "");
    let mut tree = Tree::open(repo.path());

    tree.press(" ");

    assert!(tree.opened().is_empty());
    assert_eq!(tree.rows(), vec!["› src"]);
}

#[test]
fn a_second_click_on_a_file_opens_it() {
    let repo = Repo::new();
    repo.write("a.txt", "");
    let mut tree = Tree::open(repo.path());
    let click = ratatui::crossterm::event::MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left);

    tree.mouse(click, 3, 1);

    assert_eq!(tree.opened(), [(repo.join("a.txt"), None, true)], "a.txt was already selected");
}

#[test]
fn the_tree_never_loads_the_syntax_highlighter() {
    let repo = Repo::new();
    repo.write("main.rs", "fn main() {}\n").commit_all();
    let mut tree = Tree::open(repo.path());
    tree.press_all(&["enter", "/"]);
    tree.type_text("main").press("enter");

    assert!(!twig::highlight::loaded());
}
