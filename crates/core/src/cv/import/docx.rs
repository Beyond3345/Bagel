//! Word files: a zip holding `word/document.xml` and `word/styles.xml`.

use std::collections::HashMap;

/// The text of a .docx as Markdown lines, or `None` when it can't be opened.
pub(super) fn read(bytes: &[u8]) -> Option<String> {
    let doc = zip_entry(bytes, "word/document.xml")?;
    let styles = zip_entry(bytes, "word/styles.xml")
        .map_or_default(|s| Styles::read(&String::from_utf8_lossy(&s)));
    Some(text(&String::from_utf8_lossy(&doc), &styles))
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

#[derive(Default)]
struct Style {
    name: String,
    based_on: String,
    outline: bool,
}

/// The paragraph styles by id. Word names its own styles in English in the file whatever language
/// it shows them in, while ids differ: Chinese Word's "heading 1" has the id `1`.
#[derive(Default)]
struct Styles(HashMap<String, Style>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Looks {
    Plain,
    Heading,
    List,
}

impl Styles {
    fn read(xml: &str) -> Self {
        let mut all = HashMap::new();
        let mut now: Option<(String, Style)> = None;
        for (_, tag) in tags(xml) {
            let val = || attr(tag, "w:val").unwrap_or_default();
            match (name(tag), &mut now) {
                ("w:style", _) => {
                    now = attr(tag, "w:styleId").map(|id| (id.to_owned(), Style::default()));
                }
                ("/w:style", _) => all.extend(now.take()),
                ("w:name", Some((_, s))) => s.name = unescape(val()).to_lowercase(),
                ("w:basedOn", Some((_, s))) => val().clone_into(&mut s.based_on),
                ("w:outlineLvl", Some((_, s))) => s.outline = val() != "9",
                _ => {}
            }
        }
        Self(all)
    }

    /// What a paragraph of this style is; a style of your own follows the one it is based on.
    fn looks(&self, id: &str) -> Looks {
        let mut id = id;
        // ponytail: a fixed number of steps ends a loop of styles based on each other
        for _ in 0..10 {
            let style = self.0.get(id);
            let name = style.map_or_else(|| id.to_lowercase(), |s| s.name.clone());
            if style.is_some_and(|s| s.outline)
                || ["heading", "標題", "标题"]
                    .iter()
                    .any(|h| name.starts_with(h))
            {
                return Looks::Heading;
            }
            if name.starts_with("list") {
                return Looks::List;
            }
            match style {
                Some(s) if !s.based_on.is_empty() => id = &s.based_on,
                _ => break,
            }
        }
        Looks::Plain
    }
}

/// One paragraph being read. They nest: a text box sits inside the paragraph it is anchored to.
#[derive(Default)]
struct Para {
    text: String,
    style: String,
    list: bool,
    heading: bool,
}

/// The paragraphs of `document.xml` as Markdown lines: a heading becomes `# `, a numbered or
/// bulleted paragraph `- `.
fn text(xml: &str, styles: &Styles) -> String {
    let mut out = String::new();
    let mut open: Vec<Para> = Vec::new();
    let mut in_text = false;
    // Word writes a text box twice, for new and old readers (`Choice` and `Fallback`). The second
    // is read only when the first held no text. `seen` counts the characters read so far.
    let mut seen = 0;
    let mut choices: Vec<usize> = Vec::new();
    let mut skipping = 0;
    for (before, tag) in tags(xml) {
        let name = name(tag);
        if skipping > 0 {
            match name {
                "mc:Fallback" if !tag.ends_with('/') => skipping += 1,
                "/mc:Fallback" => skipping -= 1,
                _ => {}
            }
            continue;
        }
        if in_text && let Some(p) = open.last_mut() {
            let t = unescape(before);
            seen += t.trim().len();
            p.text.push_str(&t);
        }
        match name {
            "mc:AlternateContent" => choices.push(seen),
            "/mc:AlternateContent" => {
                choices.pop();
            }
            "mc:Fallback" if !tag.ends_with('/') && choices.last().is_some_and(|n| seen > *n) => {
                skipping = 1;
            }
            "w:p" if !tag.ends_with('/') => open.push(Para::default()),
            "/w:p" => {
                let Some(p) = open.pop() else { continue };
                let line = p.text.trim();
                if !line.is_empty() {
                    let looks = styles.looks(&p.style);
                    if p.heading || looks == Looks::Heading {
                        out.push_str("# ");
                    } else if p.list || looks == Looks::List {
                        out.push_str("- ");
                    }
                    out.push_str(line);
                    out.push('\n');
                }
            }
            "w:t" => in_text = !tag.ends_with('/'),
            "/w:t" => in_text = false,
            _ => {
                let Some(p) = open.last_mut() else { continue };
                let val = attr(tag, "w:val").unwrap_or_default();
                match name {
                    // only the first: a tracked change lists the old style after the new one
                    "w:pStyle" if p.style.is_empty() => val.clone_into(&mut p.style),
                    "w:outlineLvl" => p.heading = val != "9",
                    "w:numPr" => p.list = true,
                    "w:numId" if val == "0" => p.list = false, // "no numbering"
                    "w:tab" if p.text.trim().is_empty() => {}
                    "w:tab" => p.text.push('\t'),
                    "w:br" | "w:cr" => p.text.push(' '),
                    "w:noBreakHyphen" => p.text.push('-'),
                    _ => {}
                }
            }
        }
    }
    out
}
