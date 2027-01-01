//! The lines of a CV's text, each with the mark it starts with.

use crate::cv::EntryLink;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    None,
    /// `#`, and how many.
    Heading(usize),
    Bullet,
    /// `1.`, `1)` or `(1)`
    Number,
}

#[derive(Clone, Debug)]
pub(super) struct Line {
    /// Without its mark, and without Markdown's stars.
    pub text: String,
    pub mark: Mark,
    /// How far it is indented.
    pub indent: usize,
    pub after_blank: bool,
    /// All of it is in bold (`**text**`).
    pub bold: bool,
}

/// The marks a list's line starts with, as Word, Google Docs, LaTeX and Chinese texts write them.
const MARKS: [char; 28] = [
    '•', '·', '▪', '▫', '●', '○', '◦', '■', '□', '◾', '◼', '➢', '➤', '►', '▶', '▸', '‣', '◆', '◇',
    '❖', '✓', '✔', '✦', '★', '∙', '・', '⁃', '※',
];

fn is_mark(c: char) -> bool {
    // Word's Symbol and Wingdings bullets are private-use characters in copied text
    MARKS.contains(&c) || ('\u{f000}'..='\u{f0ff}').contains(&c)
}

/// A line's mark and the text after it: one of `MARKS` with or without a space, or `-`, `*`, `+`,
/// `–`, `—`, `1.`, `1)`, `(1)` before a space or tab, or `o` before a tab.
pub(super) fn marked(line: &str) -> Option<(Mark, &str)> {
    if let Some(rest) = line.strip_prefix(is_mark) {
        return Some((Mark::Bullet, rest.trim()));
    }
    let spaced = |rest: &str| rest.starts_with([' ', '\t']);
    if let Some(rest) = line.strip_prefix(['-', '*', '+', '–', '—'])
        && spaced(rest)
    {
        return Some((Mark::Bullet, rest.trim()));
    }
    if let Some(rest) = line.strip_prefix("o\t") {
        return Some((Mark::Bullet, rest.trim()));
    }
    let number = line.strip_prefix('(').unwrap_or(line);
    let rest = number.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = rest.strip_prefix(['.', ')'])?;
    (rest.len() < number.len() && spaced(after)).then(|| (Mark::Number, after.trim()))
}

/// A mark on a line of its own.
fn lone_mark(line: &str) -> bool {
    let mut chars = line.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if is_mark(c) || "-*+–".contains(c))
}

/// `===`, `---`, `* * *` or `────`: an underline or a horizontal rule.
pub(super) fn rule(line: &str) -> bool {
    line.chars().filter(|c| *c != ' ').count() >= 3
        && line
            .chars()
            .all(|c| matches!(c, ' ' | '=' | '-' | '*' | '_' | '~' | '─' | '━' | '═'))
}

/// A Markdown table's `|---|:--:|`, or its row of empty cells.
fn table_line(line: &str) -> bool {
    line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// "Page 1 of 2", "2 / 3" or "Curriculum Vitae - Chan Tai Man - 2" in text copied from a PDF: it
/// stands in the middle of whatever the page ends with. `name` is the CV's first line.
fn page_number(line: &str, name: &str) -> bool {
    let low = line.to_lowercase();
    let mut rest = low.trim_matches(|c: char| !c.is_alphanumeric());
    let number = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let mut numbers = 0;
    while let Some((before, last)) = rest
        .rsplit_once(|c: char| !c.is_alphanumeric())
        .or(Some(("", rest)))
        && number(last)
    {
        numbers += 1;
        rest = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        rest = rest.strip_suffix(" of").unwrap_or(rest);
    }
    let titles = ["curriculum vitae", "resume", "résumé", "cv"];
    let of_the_page = rest == "page"
        || rest.ends_with(" page")
        || titles
            .iter()
            .any(|t| rest == *t || rest.starts_with(&format!("{t} ")))
        || !rest.is_empty() && rest == name.to_lowercase();
    match numbers {
        1 => of_the_page,
        2 => of_the_page || rest.is_empty() && (low.contains('/') || low.contains("of")),
        _ => false,
    }
}

/// Takes Markdown's stars off words set in bold or italics; `5 * 3` keeps its star.
fn without_stars(text: &str) -> String {
    let mut out = text.to_owned();
    for star in ["***", "**", "*", "__", "_"] {
        let mut from = 0;
        while let Some(open) = out[from..].find(star).map(|i| from + i) {
            let inner = open + star.len();
            let opens = !out[..open].ends_with(char::is_alphanumeric)
                && out[inner..].starts_with(|c: char| !c.is_whitespace())
                // part of an address
                && !(star == "_" && out[..open].ends_with(['/', '.', '-', '=', '&', '?', '#', '@']));
            let close = out[inner..]
                .match_indices(star)
                .map(|(i, _)| inner + i)
                .find(|&i| {
                    i > inner
                        && !out[..i].ends_with(char::is_whitespace)
                        && !out[i + star.len()..].starts_with(char::is_alphanumeric)
                });
            if let (true, Some(close)) = (opens, close) {
                out.replace_range(close..close + star.len(), "");
                out.replace_range(open..inner, "");
                from = close - star.len();
            } else {
                from = inner;
            }
        }
    }
    out
}

/// Takes Markdown's links (`[GitHub](https://…)`) out of `text`, which keeps their words; one that
/// is nothing but links is left empty.
pub(super) fn take_links(text: &mut String) -> Vec<EntryLink> {
    let (mut out, mut rest, mut kept, mut other) = (Vec::new(), &**text, String::new(), false);
    while let Some((before, label, url, after)) = first_link(rest) {
        kept.push_str(before);
        kept.push_str(label);
        other |= before.contains(char::is_alphanumeric);
        out.push(EntryLink {
            label: label.to_owned(),
            url: url.to_owned(),
        });
        rest = after;
    }
    if out.is_empty() {
        return out;
    }
    kept.push_str(rest);
    other |= rest.contains(char::is_alphanumeric);
    *text = if other { kept } else { String::new() };
    out
}

/// What is before it, its words, its address and what is after it.
fn first_link(text: &str) -> Option<(&str, &str, &str, &str)> {
    text.match_indices("](http").find_map(|(at, _)| {
        let open = text[..at].rfind('[')?;
        let (url, after) = text[at + 2..].split_once(')')?;
        let label = text[open + 1..at].trim();
        let fits = !label.is_empty() && !url.contains(char::is_whitespace);
        fits.then_some((&text[..open], label, url, after))
    })
}

/// One line without its mark and stars.
fn line(raw: &str, after_blank: bool) -> Line {
    let text = raw.trim();
    // a tab counts as four, as in Markdown
    let blanks = raw.chars().take_while(|c| c.is_whitespace());
    let indent = blanks.map(|c| if c == '\t' { 4 } else { 1 }).sum();
    let hashes = text.bytes().take_while(|b| *b == b'#').count();
    let (mark, rest) = if hashes > 0 && !text[hashes..].starts_with(|c: char| c.is_ascii_digit()) {
        let title = text[hashes..].trim().trim_end_matches('#').trim();
        (Mark::Heading(hashes), title)
    } else if rule(text) {
        (Mark::None, text)
    } else {
        marked(text).unwrap_or((Mark::None, text))
    };
    let whole = rest.strip_prefix("**").and_then(|r| r.strip_suffix("**"));
    Line {
        text: if rule(text) {
            text.to_owned()
        } else {
            without_stars(rest).trim().to_owned()
        },
        mark,
        indent,
        after_blank,
        bold: whole.is_some_and(|w| !w.contains("**")),
    }
}

/// The lines of `text` that say something, whatever computer ended them, with a wrapped bullet
/// put together again.
pub(super) fn read(text: &str) -> Vec<Line> {
    let text = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}', '\u{2029}', '\u{b}', '\u{c}'], "\n")
        .replace(['\u{a0}', '\u{202f}', '\u{2007}'], " ")
        .replace(['\u{feff}', '\u{ad}', '\u{200b}'], "");
    let name = text.lines().map(str::trim).find(|l| !l.is_empty());
    let name = name.unwrap_or_default();
    let mut out: Vec<Line> = Vec::new();
    let (mut after_blank, mut mark) = (false, false);
    // the indent of the bullet that the line before belongs to
    let mut bullet: Option<usize> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            (after_blank, bullet) = (true, None);
            continue;
        }
        if table_line(trimmed) || page_number(trimmed, name) {
            continue;
        }
        // Text copied from a PDF often has a bullet's mark on a line of its own: it belongs to the
        // line after it, or to nothing when that is a heading or has a mark itself.
        if lone_mark(trimmed) {
            (mark, bullet) = (true, None);
            continue;
        }
        let mut l = line(raw, std::mem::take(&mut after_blank));
        if std::mem::take(&mut mark) && l.mark == Mark::None && !rule(&l.text) {
            l.mark = Mark::Bullet;
        }
        if l.mark == Mark::None
            && bullet.is_some_and(|b| l.indent > b)
            && let Some(above) = out.last_mut()
        {
            let chinese = |c: Option<char>| c.is_some_and(|c| c >= '\u{2e80}');
            if !(chinese(above.text.chars().last()) && chinese(l.text.chars().next())) {
                above.text.push(' ');
            }
            above.text.push_str(&l.text);
            continue;
        }
        bullet = matches!(l.mark, Mark::Bullet | Mark::Number).then_some(l.indent);
        if !l.text.is_empty() {
            out.push(l);
        }
    }
    out
}
