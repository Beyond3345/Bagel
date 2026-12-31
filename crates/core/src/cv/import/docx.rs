//! Word files: a zip holding `word/document.xml` and `word/styles.xml`.

use styles::{Looks, Styles, outline};

use super::headings::{is_skills, known};
use super::lines::{Mark, marked};
use crate::cv::months::dated;

mod styles;

/// The text of a .docx as Markdown lines, or `None` when it can't be opened.
pub(super) fn read(bytes: &[u8]) -> Option<String> {
    let doc = zip_entry(bytes, "word/document.xml")?;
    let styles = zip_entry(bytes, "word/styles.xml")
        .map_or_default(|s| Styles::read(&String::from_utf8_lossy(&s)));
    let mut out = String::new();
    // a name and contact lines often stand in the page's header; the first page's comes first
    for n in 1..=3 {
        if let Some(header) = zip_entry(bytes, &format!("word/header{n}.xml")) {
            for line in text(&String::from_utf8_lossy(&header), &styles).lines() {
                if !line.trim().is_empty() && !out.lines().any(|l| l == line) {
                    out += line;
                    out.push('\n');
                }
            }
        }
    }
    out += &text(&String::from_utf8_lossy(&doc), &styles);
    Some(out)
}

fn le(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    let b = bytes.get(at..at + len)?;
    Some(b.iter().rev().fold(0, |n, &x| (n << 8) | usize::from(x)))
}

/// One file out of a zip: stored or deflated, found through the central directory.
fn zip_entry(bytes: &[u8], want: &str) -> Option<Vec<u8>> {
    let end = (0..=bytes.len().checked_sub(22)?)
        .rev()
        .find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let mut p = le(bytes, end + 16, 4)?;
    for _ in 0..le(bytes, end + 10, 2)? {
        if le(bytes, p, 4)? != 0x0201_4b50 {
            return None;
        }
        let (name_len, extra, comment) = (
            le(bytes, p + 28, 2)?,
            le(bytes, p + 30, 2)?,
            le(bytes, p + 32, 2)?,
        );
        if bytes.get(p + 46..p + 46 + name_len)? == want.as_bytes() {
            let (method, size, local) = (
                le(bytes, p + 10, 2)?,
                le(bytes, p + 20, 4)?,
                le(bytes, p + 42, 4)?,
            );
            let start = local + 30 + le(bytes, local + 26, 2)? + le(bytes, local + 28, 2)?;
            let data = bytes.get(start..start + size)?;
            return match method {
                0 => Some(data.to_vec()),
                // no CV is 64 MB of text: a file that claims to be is refused
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, 64 << 20).ok(),
                _ => None,
            };
        }
        p += 46 + name_len + extra + comment;
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';') else { break };
        let entity = &rest[1..semi];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .map_or_else(
                    || entity.strip_prefix('#').and_then(|d| d.parse().ok()),
                    |h| u32::from_str_radix(h, 16).ok(),
                )
                .and_then(char::from_u32),
        };
        if let Some(c) = c {
            out.push(c);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The tags of `xml`, each with the text before it.
fn tags(xml: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = xml;
    std::iter::from_fn(move || {
        let lt = rest.find('<')?;
        let gt = lt + rest[lt..].find('>')?;
        let item = (&rest[..lt], &rest[lt + 1..gt]);
        rest = &rest[gt + 1..];
        Some(item)
    })
}

fn name(tag: &str) -> &str {
    tag.trim_end_matches('/')
        .split_whitespace()
        .next()
        .unwrap_or_default()
}

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let at = tag.find(&format!(" {key}=\""))? + key.len() + 3;
    tag[at..].split('"').next()
}

/// One paragraph being read. They nest: a text box sits inside the paragraph it is anchored to.
#[derive(Default)]
struct Para {
    /// Its text; a line break (Shift+Enter) is `\n`.
    text: String,
    style: String,
    /// The paragraph's own word on being in a list, over its style's.
    list: Option<bool>,
    depth: Option<usize>,
    /// The heading level set on the paragraph itself, over its style's; 0 is body text.
    heading: Option<usize>,
    /// Some of its text is not bold.
    light: bool,
    /// It starts with a symbol that is a bullet.
    symbol: bool,
}

/// A run's looks: pieces of a paragraph's text have their own.
#[derive(Default)]
struct Run {
    bold: bool,
    hidden: bool,
}

/// An open table row: where its text starts, where the open cell's starts, and the lines of each
/// cell before that.
struct Row {
    start: usize,
    cell: usize,
    cells: Vec<usize>,
}

/// The characters of Wingdings and Symbol that stand for bullets: squares, dots, arrows, ticks.
fn bullet_symbol(tag: &str) -> bool {
    let code = attr(tag, "w:char").and_then(|c| u32::from_str_radix(c, 16).ok());
    code.is_some_and(|c| {
        let c = c & 0xff;
        [
            0x6c, 0x6e, 0x71, 0x75, 0x76, 0x77, 0xa7, 0xa8, 0xb7, 0xd8, 0xe0, 0xf0, 0xfc, 0xfe,
        ]
        .contains(&c)
    })
}

/// Parts that are not in the finished page: what was moved away, and what a paragraph or a run
/// looked like before a tracked change.
const NOT_PRINTED: [&str; 3] = ["w:moveFrom", "w:pPrChange", "w:rPrChange"];

/// The paragraphs of `document.xml` as Markdown lines: a heading becomes `# `, a numbered or
/// bulleted paragraph `- `, a paragraph all in bold `**text**`.
fn text(xml: &str, styles: &Styles) -> String {
    let mut out = String::new();
    let mut open: Vec<Para> = Vec::new();
    let mut run = Run::default();
    let mut in_text = false;
    // the open content controls: whether each still shows its "Click here to enter text"
    let mut controls: Vec<bool> = Vec::new();
    // Word writes a text box twice, for new and old readers (`Choice` and `Fallback`). The second
    // is read only when the first held no text. `seen` counts the characters read so far.
    let mut seen = 0;
    let mut choices: Vec<usize> = Vec::new();
    let mut skipping: Option<(&str, usize)> = None;
    let mut rows: Vec<Row> = Vec::new();
    // A text box with headings of its own goes after the rest: where it is anchored can't be seen
    // on the page.
    let mut boxes: Vec<usize> = Vec::new();
    let mut later = String::new();
    // the last heading was one for skills
    let mut skills = false;
    for (before, tag) in tags(xml) {
        let name = name(tag);
        let opens = !tag.ends_with('/');
        if let Some((what, depth)) = &mut skipping {
            if name == *what && opens {
                *depth += 1;
            } else if name.strip_prefix('/') == Some(*what) {
                *depth -= 1;
            }
            if *depth == 0 {
                skipping = None;
            }
            continue;
        }
        if in_text
            && !run.hidden
            && !controls.contains(&true)
            && let Some(p) = open.last_mut()
        {
            let t = unescape(before);
            seen += t.trim().len();
            p.light |= !run.bold && !t.trim().is_empty();
            p.text.push_str(&t);
        }
        match name {
            "mc:AlternateContent" => choices.push(seen),
            "/mc:AlternateContent" => {
                choices.pop();
            }
            "mc:Fallback" if opens && choices.last().is_some_and(|n| seen > *n) => {
                skipping = Some((name, 1));
            }
            _ if opens && NOT_PRINTED.contains(&name) => skipping = Some((name, 1)),
            "w:sdt" => controls.push(false),
            "w:showingPlcHdr" => {
                if let Some(c) = controls.last_mut() {
                    *c = true;
                }
            }
            "/w:sdt" => {
                controls.pop();
            }
            "w:txbxContent" if opens => boxes.push(out.len()),
            "/w:txbxContent" => {
                if let Some(at) = boxes.pop()
                    && boxes.is_empty()
                    && out[at..].lines().any(is_heading)
                {
                    later.push_str(&out.split_off(at));
                }
            }
            "w:tr" if opens => rows.push(Row {
                start: out.len(),
                cell: out.len(),
                cells: Vec::new(),
            }),
            "w:tc" => {
                if let Some(row) = rows.last_mut() {
                    row.cell = out.len();
                }
            }
            "/w:tc" => {
                if let Some(row) = rows.last_mut() {
                    row.cells.push(out[row.cell..].lines().count());
                }
            }
            "/w:tr" => {
                if let Some(row) = rows.pop() {
                    let text = out.split_off(row.start);
                    out.push_str(&one_row(&text, &row.cells));
                }
            }
            "w:p" if opens => open.push(Para::default()),
            "/w:p" => {
                let Some(p) = open.pop() else { continue };
                let written = paragraph(&p, styles, skills);
                if let Some(h) = written.lines().rfind(|l| is_heading(l)) {
                    skills = is_skills(h);
                }
                out.push_str(&written);
            }
            "w:t" => in_text = opens,
            "/w:t" => in_text = false,
            "w:r" => run = Run::default(),
            "w:b" => run.bold = is_on(tag),
            "w:vanish" => run.hidden = is_on(tag),
            _ => {
                if let Some(p) = open.last_mut() {
                    property(p, name, tag);
                }
            }
        }
    }
    out.push_str(&later);
    out
}

/// A switch such as `<w:b/>`, which `w:val` can turn off.
fn is_on(tag: &str) -> bool {
    !matches!(attr(tag, "w:val"), Some("0" | "false" | "off"))
}

/// What a tag inside a paragraph says about it, or adds to its text.
fn property(p: &mut Para, name: &str, tag: &str) {
    let val = attr(tag, "w:val").unwrap_or_default();
    let started = !p.text.trim().is_empty();
    match name {
        "w:pStyle" => val.clone_into(&mut p.style),
        "w:outlineLvl" => p.heading = outline(val),
        "w:numPr" => p.list = Some(true),
        "w:numId" if val == "0" => p.list = Some(false), // "no numbering"
        "w:ilvl" => p.depth = val.parse().ok(),
        "w:tab" | "w:ptab" if started || p.symbol => p.text.push('\t'),
        "w:br" | "w:cr" => p.text.push('\n'),
        "w:sym" if !started && bullet_symbol(tag) => p.symbol = true,
        "w:noBreakHyphen" => p.text.push('-'),
        _ => {}
    }
}

/// Whether a line written here is a heading for certain, or a heading's word in capitals.
fn is_heading(line: &str) -> bool {
    line.starts_with('#') || known(line)
}

/// A finished paragraph as lines, each with its line end.
fn paragraph(p: &Para, styles: &Styles, skills: bool) -> String {
    let looks = styles.looks(&p.style);
    let looks = match (p.heading, looks) {
        (Some(0), Looks::Heading(_)) => Looks::Plain,
        (Some(level @ 1..), _) => Looks::Heading(level),
        _ => looks,
    };
    let depth = |of_style| p.depth.unwrap_or(of_style);
    let looks = match (looks, p.list) {
        (Looks::Heading(level), _) => Looks::Heading(level),
        (Looks::List(level), None | Some(true)) => Looks::List(depth(level)),
        (Looks::Plain, Some(true)) => Looks::List(depth(0)),
        _ => Looks::Plain,
    };
    let start = match looks {
        Looks::Heading(level) => "#".repeat(level) + " ",
        Looks::List(level) => "  ".repeat(level) + "- ",
        // a symbol with a space or tab after it, unlike a phone's before a number
        Looks::Plain if p.symbol && p.text.starts_with([' ', '\t']) => "• ".into(),
        Looks::Plain => String::new(),
    };
    let mut lines: Vec<String> = Vec::new();
    for l in p.text.split('\n').map(str::trim).filter(|l| !l.is_empty()) {
        // A line break starts a line of its own before a bullet's mark, and between skills.
        let own =
            looks == Looks::Plain && (skills || marked(l).is_some_and(|m| m.0 == Mark::Bullet));
        match lines.last_mut() {
            Some(last) if !own => {
                last.push(' ');
                last.push_str(l);
            }
            _ => lines.push(l.to_owned()),
        }
    }
    if let [only] = lines.as_mut_slice()
        && start.is_empty()
        && !p.light
        && marked(only).is_none()
        && !only.contains(['*', '\t'])
    {
        *only = format!("**{only}**");
    }
    lines
        .iter()
        .flat_map(|l| [&start, l.as_str(), "\n"])
        .collect()
}

/// The row of a table without lines, with the dates in a cell of their own beside the job: the
/// dates go to the end of the row's first line, together with the title and place in the cells or
/// lines before the bullets. Other rows, such as a page in two columns, stay as they are.
fn one_row(row: &str, cells: &[usize]) -> String {
    let only_dates =
        |l: &&str| dated(l.trim_matches('*')).is_some_and(|(title, _)| title.is_empty());
    let mut dates = row.lines().filter(only_dates);
    let (Some(when), None) = (dates.next(), dates.next()) else {
        return row.to_owned();
    };
    if cells.len() < 2 || row.lines().any(is_heading) {
        return row.to_owned();
    }
    let mut rest = row.lines().filter(|l| !only_dates(l)).peekable();
    let mut title: Vec<&str> = Vec::new();
    while title.len() < 3
        && let Some(l) = rest.next_if(|l| marked(l.trim_start()).is_none())
    {
        title.push(l.trim_matches('*'));
    }
    if title.is_empty() {
        return row.to_owned();
    }
    let first = format!("{}\t{}", title.join(", "), when.trim_matches('*'));
    std::iter::once(first.as_str())
        .chain(rest)
        .flat_map(|l| [l, "\n"])
        .collect()
}
