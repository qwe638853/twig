mod support;

use ratatui::style::{Color, Modifier};
use support::{Repo, Viewer};

const DOC: &str = "\
# Title

Some *emphasis*, **strong** and `code`, with a [link](https://example.com) inside.

## Lists

- one
- two
  - nested
1. first
2. second

- [ ] todo
- [x] done

> quoted
> words

| Name | Size |
|------|------|
| a.rs | 12   |
| bb   | 3    |

```rust
fn main() {}
```

---
";

fn open(width: u16, height: u16) -> (Repo, Viewer) {
    let dir = Repo::plain();
    dir.write("README.md", DOC);
    let mut v = Viewer::new(width, height);
    v.open(&dir.join("README.md"));
    (dir, v)
}

#[test]
fn markdown_opens_rendered() {
    let (_dir, mut v) = open(60, 40);

    assert_eq!(
        v.body(),
        vec![
            "Title",
            "",
            "Some emphasis, strong and code, with a link",
            "(https://example.com) inside.",
            "",
            "Lists",
            "",
            "• one",
            "• two",
            "  • nested",
            "",
            "1. first",
            "2. second",
            "",
            "☐ todo",
            "☑ done",
            "",
            "│ quoted words",
            "",
            "Name │ Size",
            "─────┼─────",
            "a.rs │ 12",
            "bb   │ 3",
            "",
            "  fn main() {}",
            "",
            "────────────────────────────────────────────────────────────",
        ]
    );
}

#[test]
fn elements_are_styled() {
    let (_dir, mut v) = open(60, 40);

    let title = v.cell_of_line("Title");
    assert!(title.modifier.contains(Modifier::BOLD | Modifier::UNDERLINED));
    let lists = v.cell_of_line("Lists");
    assert!(lists.modifier.contains(Modifier::BOLD));
    assert_eq!(v.colour_of_text("link"), Color::Blue);
    assert_eq!(v.colour_of_text("code,"), Color::Yellow);
    assert_eq!(v.colour_of_text("☑"), Color::Green);
    assert_eq!(v.colour_of_text("│ quoted"), Color::Green);
    assert!(matches!(v.colour_of_text("fn main"), Color::Rgb(..)), "the code block is highlighted");
}

#[test]
fn rendering_wraps_to_a_narrow_pane() {
    let (_dir, mut v) = open(24, 40);

    let body = v.body();
    assert!(body.iter().all(|l| l.chars().count() <= 24), "{body:#?}");
    assert!(body.contains(&"Some emphasis, strong".to_string()), "{body:#?}");
    assert!(body.iter().any(|l| l.starts_with("Name │ Size")));
}

#[test]
fn a_table_too_wide_for_the_pane_is_narrowed() {
    let dir = Repo::plain();
    dir.write("t.md", "| a very long heading | another long heading |\n|---|---|\n| x | y |\n");
    let mut v = Viewer::new(20, 10);

    v.open(&dir.join("t.md"));

    let body = v.body();
    assert!(body.iter().all(|l| l.chars().count() <= 20), "{body:#?}");
    assert!(body[0].contains('…'));
}

#[test]
fn m_switches_to_the_source_and_back() {
    let (_dir, mut v) = open(60, 40);

    v.press("m");
    assert_eq!(v.top(), " 1 # Title");
    v.press("m");
    assert_eq!(v.top(), "Title");
}

#[test]
fn m_does_nothing_for_other_files() {
    let dir = Repo::plain();
    dir.write("a.txt", "# not markdown\n");
    let mut v = Viewer::new(40, 10);
    v.open(&dir.join("a.txt"));

    v.press("m");

    assert_eq!(v.top(), "1 # not markdown");
}

#[test]
fn a_reload_keeps_the_rendering() {
    let (dir, mut v) = open(60, 40);

    dir.write("README.md", "# Changed\n\ntext\n");
    v.changed(&dir.join("README.md"));
    assert_eq!(v.body(), vec!["Changed", "", "text"]);

    v.press("m");
    dir.write("README.md", "# Again\n");
    v.changed(&dir.join("README.md"));
    assert_eq!(v.top(), "1 # Again", "and the source stays the source");
}

#[test]
fn search_finds_text_in_the_rendering() {
    let (_dir, mut v) = open(60, 40);

    v.press("/").type_text("nested").press("enter");

    assert_eq!(v.status_line(), "/nested  1 of 1");
}

#[test]
fn the_rendering_scrolls() {
    let dir = Repo::plain();
    let doc: String = (1..=50).map(|i| format!("paragraph {i}\n\n")).collect();
    dir.write("long.md", &doc);
    let mut v = Viewer::new(40, 11);
    v.open(&dir.join("long.md"));

    v.press("G");

    assert_eq!(v.body().last().unwrap(), "paragraph 50");
}

#[test]
fn control_characters_in_markdown_are_drawn_harmlessly() {
    let dir = Repo::plain();
    dir.write(
        "evil.md",
        "# a\x1b]0;x\x07b\n\ntext \x1b[31mred `co\x1b]0;de\x07` [l](http://x/\x1b]0;u\x07) ![i](\x1b[2J)\n\n| \x1b[5m | b |\n|---|---|\n| c | d |\n\n```\n\x1b[31m\n```\n",
    );
    let mut v = Viewer::new(40, 10);

    v.open(&dir.join("evil.md"));

    let screen = v.screen().join("\n");
    assert!(!screen.contains('\x1b') && !screen.contains('\x07'));
}

#[test]
fn no_line_is_wider_than_the_pane_with_cjk_text_long_words_and_tables() {
    let src = "# 標題一\n\n一段文字，有 **粗體**、*斜體*、`行內程式碼` 和 [連結](https://example.com)。\n這行緊接上一行（軟換行）。\n\n- 項目\n  - 子項目，還有很長很長很長很長的中文句子要換行\n\n> 引用文字也是中文，一樣要在窄窗格裡換行\n\n| 欄 A | 欄 B 很長的標題 |\n|---|---|\n| 中文內容 | 2 |\n\nhttps://example.com/a/very/long/path/that/is/wider/than/the/pane\n\n~~~rust\nfn a_long_function_name(argument: u32) -> u32 { argument * 42 } // 中文註解\n~~~\n";
    for width in [8usize, 12, 20, 30, 50] {
        for line in twig::markdown::render(src, width, twig::input::Scheme::Dark, None) {
            let text: String = line.iter().map(|(_, s)| s.as_str()).collect();
            assert!(
                twig::text::width(&text) <= width,
                "width {width}: {:?} is {} columns",
                text,
                twig::text::width(&text)
            );
        }
    }
}

#[test]
fn nothing_is_lost_when_a_narrow_pane_wraps_cjk_text() {
    let src = "一段文字，有粗體、斜體和連結。";
    let lines = twig::markdown::render(src, 10, twig::input::Scheme::Dark, None);
    let joined: String = lines.iter().flat_map(|l| l.iter().map(|(_, s)| s.as_str())).collect();
    assert_eq!(joined, src);
}
