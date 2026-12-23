// Turns Markdown into RTF, which the text control of Windows can lay out.
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::fmt::Write;

// Colours by their numbers: text, muted, link, line and code background.
const HEAD: &str = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}{\f1 Consolas;}}{\colortbl;\red24\green35\blue56;\red85\green98\blue122;\red31\green71\blue176;\red197\green210\blue234;\red233\green238\blue246;}";
const TEXT: &str = r"\plain\f0\fs22\cf1 ";
const CODE: &str = r"\plain\f1\fs19\cf1 ";
// The width of the text column, in twentieths of a point.
pub const WIDTH: usize = 12600;

fn escape(out: &mut String, text: &str) {
    let mut units = [0; 2];
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str(r"\line "),
            '\t' => out.push_str("    "),
            ' '..='~' => out.push(c),
            c if c.is_control() => {}
            c => {
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, r"\u{}?", *unit as i16);
                }
            }
        }
    }
}

// Leaves the text between HTML tags, as pages of projects like to use them.
fn untag(html: &str) -> String {
    let (mut text, mut inside) = (String::new(), false);
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    text.trim().into()
}

#[derive(Default)]
struct Page {
    out: String,
    // A paragraph has started and was not ended yet.
    open: bool,
    // Numbers of the next items, or nothing for bullets.
    lists: Vec<Option<u64>>,
    // The bullet was just written, so the text continues its line.
    bullet: bool,
    quotes: usize,
    code: Option<String>,
    rows: Vec<Vec<(String, usize)>>,
}
impl Page {
    fn end(&mut self) {
        if std::mem::take(&mut self.open) {
            self.out.push_str("\\par\n");
        }
        self.bullet = false;
    }
    fn begin(&mut self, style: &str) {
        if std::mem::take(&mut self.bullet) {
            return;
        }
        self.end();
        let left = (self.lists.len() + self.quotes) * 400;
        let _ = write!(self.out, r"\pard\sl276\slmult1\sa140\li{left}{style}{TEXT}");
        if self.quotes > 0 {
            self.out.push_str(r"\cf2 ");
        }
        self.open = true;
    }
    fn item(&mut self) {
        self.end();
        let mark = match self.lists.last_mut() {
            Some(Some(number)) => {
                *number += 1;
                format!("{}.", *number - 1)
            }
            _ => "\u{2022}".into(),
        };
        let left = (self.lists.len() + self.quotes) * 400;
        let tabs = format!(r"\fi-360\tx{left}");
        let _ = write!(self.out, r"\pard\sl276\slmult1\sa60\li{left}{tabs}{TEXT}");
        escape(&mut self.out, &mark);
        self.out.push_str(r"\tab ");
        (self.open, self.bullet) = (true, true);
    }
    // One cell across the page: the only frame that the control can paint.
    fn frame(&mut self, look: &str, text: &str) {
        self.end();
        let _ = write!(
            self.out,
            r"\pard\trowd\trgaph160{look}\cellx{WIDTH}\pard\intbl\sb80\sa80{text}\cell\row\pard\sa0\fs12\par"
        );
        self.out.push('\n');
    }
    fn table(&mut self) {
        self.end();
        let rows = std::mem::take(&mut self.rows);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        // Long texts wrap, so they must not take the place of the others.
        let widths: Vec<usize> = (0..columns)
            .map(|i| {
                let cells = rows.iter().filter_map(|row| row.get(i));
                cells.map(|cell| cell.1).max().unwrap_or(0).clamp(6, 45)
            })
            .collect();
        let total: usize = widths.iter().sum::<usize>().max(1);
        let full = WIDTH.min(total * 150 + columns * 240);
        for (i, row) in rows.iter().enumerate() {
            self.out.push_str(r"\pard\trowd\trgaph120");
            let mut right = 0;
            for width in &widths {
                right += width;
                let back = if i == 0 { r"\clcbpat5" } else { "" };
                let edge = r"\clbrdrb\brdrs\brdrw10\brdrcf4";
                let _ = write!(self.out, r"{edge}{back}\cellx{}", full * right / total);
            }
            for j in 0..columns {
                let bold = if i == 0 { r"\b " } else { "" };
                let text = row.get(j).map_or("", |cell| &cell.0);
                let _ = write!(self.out, r"\pard\intbl\sb50\sa50{TEXT}{bold}{text}\cell");
            }
            self.out.push_str("\\row\n");
        }
        self.out.push_str("\\pard\\sa0\\fs12\\par\n");
    }
    fn write(&mut self, text: &str) {
        if let Some(code) = &mut self.code {
            code.push_str(text);
            return;
        }
        // Text of a short list has no paragraph of its own.
        self.bullet = false;
        escape(&mut self.out, text);
    }
}

pub fn rtf(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut page = Page {
        out: HEAD.into(),
        ..Default::default()
    };
    // Where the current cell starts, and how long its text is.
    let (mut cell, mut long) = (0, 0);
    for event in Parser::new_ext(text, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => page.begin(""),
                Tag::Heading { level, .. } => {
                    let (size, above) = match level {
                        HeadingLevel::H1 => (42, 120),
                        HeadingLevel::H2 => (32, 280),
                        HeadingLevel::H3 => (27, 220),
                        _ => (23, 160),
                    };
                    page.begin(&format!(r"\keepn\sb{above}"));
                    let _ = write!(page.out, r"\b\fs{size} ");
                }
                Tag::BlockQuote(_) => {
                    page.end();
                    page.quotes += 1;
                }
                Tag::CodeBlock(_) => {
                    page.end();
                    page.code = Some(String::new());
                }
                Tag::MetadataBlock(_) => page.code = Some(String::new()),
                Tag::List(first) => {
                    page.end();
                    page.lists.push(first);
                }
                Tag::Item => page.item(),
                Tag::TableHead | Tag::TableRow => page.rows.push(Vec::new()),
                Tag::TableCell => (cell, long) = (page.out.len(), 0),
                Tag::Table(_) => page.end(),
                Tag::Emphasis => page.out.push_str(r"{\i "),
                Tag::Strong => page.out.push_str(r"{\b "),
                Tag::Strikethrough => page.out.push_str(r"{\strike "),
                Tag::Link { .. } => page.out.push_str(r"{\cf3\ul "),
                Tag::Image { .. } => page.out.push_str(r"{\cf2 [obraz: "),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => page.end(),
                TagEnd::BlockQuote(_) => {
                    page.end();
                    page.quotes -= 1;
                }
                TagEnd::CodeBlock | TagEnd::MetadataBlock(_) => {
                    let mut code = String::from(CODE);
                    escape(&mut code, page.code.take().unwrap_or_default().trim_end());
                    page.frame(r"\clcbpat5", &code);
                }
                TagEnd::List(_) => {
                    page.end();
                    page.lists.pop();
                    if page.lists.is_empty() {
                        page.out.push_str("\\pard\\sa0\\fs10\\par\n");
                    }
                }
                TagEnd::TableCell => {
                    let text = page.out.split_off(cell);
                    if let Some(row) = page.rows.last_mut() {
                        row.push((text, long));
                    }
                }
                TagEnd::Table => page.table(),
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                    page.out.push('}');
                }
                TagEnd::Image => page.out.push_str("]}"),
                _ => {}
            },
            Event::Text(text) => {
                long += text.chars().count();
                page.write(&text);
            }
            Event::Code(code) => {
                long += code.chars().count();
                page.out.push_str(r"{\f1\fs20\highlight5 ");
                page.write(&code);
                page.out.push('}');
            }
            Event::SoftBreak => page.write(" "),
            Event::HardBreak => page.write("\n"),
            Event::Rule => page.frame(r"\clbrdrb\brdrs\brdrw10\brdrcf4", r"\fs4 "),
            Event::TaskListMarker(done) => {
                page.write(if done { "\u{2611} " } else { "\u{2610} " });
            }
            Event::Html(html) => {
                let text = untag(&html);
                if !text.is_empty() {
                    page.begin("");
                    page.write(&text);
                }
            }
            Event::InlineHtml(html) if html.starts_with("<br") => page.write("\n"),
            _ => {}
        }
    }
    page.end();
    page.out.push('}');
    page.out
}

#[test]
fn markdown_becomes_rtf() {
    let page = rtf(
        "# Żółw\n\nTekst **gruby** i `k{o}d`.\n\n1. raz\n2. dwa\n   - w środku\n\n\
                    | A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nlet a = 1;\n```\n",
    );
    assert!(page.contains(r"\b\fs42 \u379?\u243?\u322?w\par"));
    assert!(page.contains(r"{\b gruby}") && page.contains(r"k\{o\}d}"));
    assert!(page.contains(r"1.\tab raz\par") && page.contains(r"2.\tab dwa\par"));
    assert!(page.contains(r"\li800\fi-360"));
    assert_eq!(page.matches(r"\row").count(), 3);
    assert!(page.contains("let a = 1;"));
    // Every group is closed, or the control would show nothing.
    let count = |c: char| page.matches(c).count() - page.matches(&format!("\\{c}")).count();
    assert_eq!(count('{'), count('}'));
}
