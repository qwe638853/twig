//! Markdown drawn for the terminal: headings, lists, task boxes, quotes, tables, highlighted
//! code blocks and links, word-wrapped to the pane's width.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};

use crate::input::Scheme;
use crate::text::{char_width, printable, width};

/// One drawn line: styled runs of text.
pub type StyledLine = Vec<(Style, String)>;

/// `src` drawn `width` columns wide.
pub fn render(src: &str, width: usize, scheme: Scheme, theme: Option<&str>) -> Vec<StyledLine> {
    let mut r = Renderer { width: width.max(1), scheme, theme, out: Vec::new(), ..Renderer::default() };
    let opts = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    for event in Parser::new_ext(src, opts) {
        r.event(event);
    }
    r.flush();
    while r.out.last().is_some_and(Vec::is_empty) {
        r.out.pop();
    }
    r.out
}

/// The text of a drawn line, without its styles.
pub fn plain(line: &StyledLine) -> String {
    line.iter().map(|(_, s)| s.as_str()).collect()
}

#[derive(Default)]
struct Renderer<'a> {
    width: usize,
    scheme: Scheme,
    theme: Option<&'a str>,
    out: Vec<StyledLine>,
    /// Words of the paragraph being built, each with its style; `None` is a forced break.
    words: Vec<Option<(Style, String)>>,
    /// Inline styles in force (bold, italic, code, link...).
    inline: Vec<Style>,
    /// Open lists: `None` for bullets, `Some(n)` for the next number.
    lists: Vec<Option<u64>>,
    /// The marker for the item being started, used on its first line only.
    item_marker: Option<(Style, String)>,
    quote_depth: usize,
    heading: Option<HeadingLevel>,
    /// The link being drawn: its address and where its words start.
    link: Option<(String, usize)>,
    code: Option<(String, String)>,
    table: Option<Table>,
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<String>>,
    head_rows: usize,
    in_head: bool,
}

impl Renderer<'_> {
    fn style(&self) -> Style {
        self.inline.iter().fold(Style::new(), |acc, s| acc.patch(*s))
    }

    fn event(&mut self, event: Event) {
        if let Some(table) = self.table.as_mut() {
            match &event {
                Event::Text(t) | Event::Code(t) => {
                    if let Some(cell) = table.rows.last_mut().and_then(|r| r.last_mut()) {
                        cell.push_str(t);
                    }
                    return;
                }
                Event::Start(Tag::TableHead) => {
                    table.in_head = true;
                    table.rows.push(Vec::new());
                    return;
                }
                Event::End(TagEnd::TableHead) => {
                    table.in_head = false;
                    table.head_rows = table.rows.len();
                    return;
                }
                Event::Start(Tag::TableRow) => {
                    table.rows.push(Vec::new());
                    return;
                }
                Event::Start(Tag::TableCell) => {
                    if let Some(r) = table.rows.last_mut() {
                        r.push(String::new());
                    }
                    return;
                }
                Event::End(TagEnd::Table) => {
                    let t = self.table.take().unwrap_or_default();
                    self.draw_table(&t);
                    self.out.push(Vec::new());
                    return;
                }
                _ => return,
            }
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                if let Some((_, code)) = self.code.as_mut() {
                    code.push_str(&t);
                } else {
                    let style = self.style();
                    self.text(&t, style);
                }
            }
            Event::Code(t) => {
                let style = self.style().patch(Style::new().fg(Color::Yellow));
                self.words.push(Some((style, printable(&t))));
            }
            Event::SoftBreak => {
                let style = self.style();
                self.words.push(Some((style, " ".into())));
            }
            Event::HardBreak => self.words.push(None),
            Event::Rule => {
                self.flush();
                self.out.push(vec![(Style::new().fg(Color::DarkGray), "─".repeat(self.width))]);
                self.out.push(Vec::new());
            }
            Event::TaskListMarker(done) => {
                let (mark, style) = if done { ("☑ ", Style::new().fg(Color::Green)) } else { ("☐ ", Style::new()) };
                self.item_marker = Some((style, mark.to_string()));
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                let style = Style::new().fg(Color::DarkGray);
                self.text(&h, style);
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level);
                let style = match level {
                    HeadingLevel::H1 => {
                        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                    }
                    HeadingLevel::H2 => Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                    _ => Style::new().add_modifier(Modifier::BOLD),
                };
                self.inline.push(style);
            }
            Tag::Paragraph => self.flush(),
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote_depth += 1;
                self.inline.push(Style::new().add_modifier(Modifier::ITALIC));
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}. ");
                        *n += 1;
                        m
                    }
                    _ => "• ".to_string(),
                };
                self.item_marker = Some((Style::new().fg(Color::DarkGray), marker));
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.split([' ', ',']).next().unwrap_or("").to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::Emphasis => self.inline.push(Style::new().add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.inline.push(Style::new().add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => self.inline.push(Style::new().add_modifier(Modifier::CROSSED_OUT)),
            Tag::Link { dest_url, .. } => {
                self.link = Some((dest_url.to_string(), self.words.len()));
                self.inline.push(Style::new().fg(Color::Blue).add_modifier(Modifier::UNDERLINED));
            }
            Tag::Image { dest_url, .. } => {
                self.link = Some((dest_url.to_string(), self.words.len()));
                self.inline.push(Style::new().fg(Color::DarkGray));
                self.words.push(Some((Style::new().fg(Color::DarkGray), "[image:".into())));
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Table::default());
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) => {
                self.inline.pop();
                self.flush();
                self.heading = None;
                self.out.push(Vec::new());
            }
            TagEnd::Paragraph => {
                self.flush();
                if self.quote_depth > 0 {
                    // Paragraphs in a quote are kept apart by a line with just the bar.
                    let bar = self.prefix(false);
                    self.out.push(bar);
                } else if self.lists.is_empty() {
                    self.out.push(Vec::new());
                }
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                if self.out.last().is_some_and(|l| plain(l).trim() == "│") {
                    self.out.pop();
                }
                self.inline.pop();
                self.quote_depth -= 1;
                if self.quote_depth == 0 {
                    self.out.push(Vec::new());
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.out.push(Vec::new());
                }
            }
            TagEnd::Item => self.flush(),
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    self.draw_code(&lang, &code);
                }
                self.out.push(Vec::new());
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.inline.pop();
            }
            TagEnd::Link => {
                self.inline.pop();
                if let Some((url, start)) = self.link.take() {
                    let shown: String =
                        self.words[start.min(self.words.len())..].iter().flatten().map(|(_, w)| w.as_str()).collect();
                    // The address after the text, unless the text already is the address.
                    if !url.is_empty() && shown.trim() != url && !url.starts_with('#') {
                        self.words.push(Some((Style::new(), " ".into())));
                        self.words.push(Some((Style::new().fg(Color::DarkGray), format!("({})", printable(&url)))));
                    }
                }
            }
            TagEnd::Image => {
                self.inline.pop();
                self.link = None;
                self.words.push(Some((Style::new().fg(Color::DarkGray), "]".into())));
            }
            _ => {}
        }
    }

    /// Adds text to the paragraph being built, word by word.
    fn text(&mut self, text: &str, style: Style) {
        let text = printable(&text.replace('\n', " "));
        for (k, word) in text.split(' ').enumerate() {
            if k > 0 {
                self.words.push(Some((style, " ".into())));
            }
            if !word.is_empty() {
                self.words.push(Some((style, word.to_string())));
            }
        }
    }

    /// What goes before each line at the current nesting: quote bars and list indentation.
    fn prefix(&self, first: bool) -> StyledLine {
        let mut p: StyledLine = Vec::new();
        for _ in 0..self.quote_depth {
            p.push((Style::new().fg(Color::Green), "│ ".into()));
        }
        let depth = self.lists.len();
        if depth > 1 {
            p.push((Style::new(), "  ".repeat(depth - 1)));
        }
        match (&self.item_marker, first) {
            (Some(m), true) => p.push(m.clone()),
            (Some(m), false) => p.push((Style::new(), " ".repeat(width(&m.1)))),
            (None, _) if depth > 0 => p.push((Style::new(), "  ".into())),
            _ => {}
        }
        p
    }

    /// Lays the words built so far out as wrapped lines.
    fn flush(&mut self) {
        if self.words.is_empty() {
            if self.item_marker.is_some() && self.lists.last().is_some() {
                // An empty item still shows its marker.
            } else {
                return;
            }
        }
        let words = std::mem::take(&mut self.words);
        let mut line = self.prefix(true);
        let mut used = width_of(&line);
        let mut has_text = false;
        let mut lines = Vec::new();
        for w in words {
            let Some((style, word)) = w else {
                lines.push(std::mem::take(&mut line));
                line = self.prefix(false);
                used = width_of(&line);
                has_text = false;
                continue;
            };
            let wlen = width(&word);
            if word == " " {
                // One space between words, however many the source had.
                if has_text && used < self.width && line.last().is_none_or(|(_, s)| s != " ") {
                    line.push((style, word));
                    used += 1;
                }
                continue;
            }
            if has_text && used + wlen > self.width {
                // Drop the space that ended the line.
                if line.last().is_some_and(|(_, s)| s == " ") {
                    line.pop();
                }
                lines.push(std::mem::take(&mut line));
                line = self.prefix(false);
                used = width_of(&line);
                has_text = false;
            }
            // A word wider than the line is cut into pieces that each fill what's left of one.
            let chars: Vec<char> = word.chars().collect();
            let mut rest = &chars[..];
            while !rest.is_empty() {
                let room = self.width.saturating_sub(used);
                let n = crate::text::fitting(rest, room, |c| char_width(*c));
                if n == 0 && has_text {
                    lines.push(std::mem::take(&mut line));
                    line = self.prefix(false);
                    used = width_of(&line);
                    has_text = false;
                    continue;
                }
                let n = n.max(1);
                let piece: String = rest[..n].iter().collect();
                used += width(&piece);
                line.push((style, piece));
                has_text = true;
                rest = &rest[n..];
            }
        }
        if line.last().is_some_and(|(_, s)| s == " ") {
            line.pop();
        }
        lines.push(line);
        self.item_marker = None;
        self.out.extend(lines);
    }

    fn draw_code(&mut self, lang: &str, code: &str) {
        let lines: Vec<String> =
            code.trim_end_matches('\n').split('\n').map(|l| printable(&l.replace('\t', "    "))).collect();
        let runs = crate::highlight::highlight_block(lang, &lines, self.scheme, self.theme);
        for (i, l) in lines.iter().enumerate() {
            let cells: Vec<(Style, char)> = match runs.as_ref().and_then(|r| r.get(i)) {
                Some(rs) => rs.iter().flat_map(|(c, s)| s.chars().map(move |ch| (Style::new().fg(*c), ch))).collect(),
                None => l.chars().map(|ch| (Style::new().fg(Color::Yellow), ch)).collect(),
            };
            // Long lines wrap, so nothing is cut off in a narrow pane.
            let mut lead = self.prefix(false);
            lead.push((Style::new().fg(Color::DarkGray), "  ".into()));
            let room = self.width.saturating_sub(width_of(&lead)).max(1);
            let rows = crate::text::rows(&cells, room, |(_, c)| char_width(*c));
            for row in if rows.is_empty() { vec![&cells[..]] } else { rows } {
                let mut code: StyledLine = Vec::new();
                for &(style, ch) in row {
                    match code.last_mut() {
                        Some((s, text)) if *s == style => text.push(ch),
                        _ => code.push((style, ch.to_string())),
                    }
                }
                let mut out = lead.clone();
                out.extend(code);
                self.out.push(out);
            }
        }
    }

    fn draw_table(&mut self, t: &Table) {
        let cols = t.rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return;
        }
        let mut widths: Vec<usize> = (0..cols)
            .map(|c| t.rows.iter().filter_map(|r| r.get(c)).map(|s| width(s)).max().unwrap_or(0).max(1))
            .collect();
        // Narrow the widest columns until the table fits, separators included.
        let room = self.width.saturating_sub(3 * (cols - 1));
        while widths.iter().sum::<usize>() > room && widths.iter().any(|&w| w > 1) {
            if let Some(w) = widths.iter_mut().max() {
                *w -= 1;
            }
        }
        let dim = Style::new().fg(Color::DarkGray);
        for (ri, row) in t.rows.iter().enumerate() {
            let head = ri < t.head_rows;
            let mut line: StyledLine = Vec::new();
            for (c, w) in widths.iter().enumerate() {
                if c > 0 {
                    line.push((dim, " │ ".into()));
                }
                let cell = printable(row.get(c).map_or("", String::as_str));
                let cell = fit(&cell, *w);
                let style = if head { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
                line.push((style, cell));
            }
            self.out.push(line);
            if head && ri + 1 == t.head_rows {
                let rule = widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("─┼─");
                self.out.push(vec![(dim, rule)]);
            }
        }
    }
}

fn width_of(line: &StyledLine) -> usize {
    line.iter().map(|(_, s)| width(s)).sum()
}

/// `s` padded or cut (with `…`) to exactly `w` columns.
fn fit(s: &str, w: usize) -> String {
    let n = width(s);
    if n <= w {
        return format!("{s}{}", " ".repeat(w - n));
    }
    let chars: Vec<char> = s.chars().collect();
    let kept = crate::text::fitting(&chars, w.saturating_sub(1), |c| char_width(*c));
    let mut out: String = chars[..kept].iter().collect();
    out.push('…');
    let n = width(&out);
    out + &" ".repeat(w.saturating_sub(n))
}
