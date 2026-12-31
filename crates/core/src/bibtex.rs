//! A small `.bib` reader, Spectrum's duplicate rule, its rule for which `.bib` an add goes to, and its
//! append, ported from `spectrum-references` (Bagel does not depend on Spectrum's crates).

mod identity;
mod target;
mod tex;

pub use identity::{
    Identity, identity, key_reused, same_as_typed, same_id, same_work, typed_identity,
};
pub use target::{append, project_bibs, read, read_noting};
pub use tex::{latex_to_text, normalise_title, plain_url};

/// One `@type{key, name = value, ...}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Lower case: `article`, `book`.
    pub kind: String,
    pub key: String,
    /// Names lower case, values as text: outer braces or quotes gone, `@string` names filled in, `#` parts
    /// joined, whitespace squashed. Inner braces stay (`Attention Is {All} You Need`).
    pub fields: Vec<(String, String)>,
    /// The entry as written, from `@` to its closing delimiter, but with the file's own `@string` names
    /// filled in: it has to mean the same in another file.
    pub raw: String,
}

impl Entry {
    /// The field's value, or "".
    pub fn get(&self, name: &str) -> &str {
        self.fields
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v.as_str())
    }
}

/// An `@type{` that can't be read as an entry: most often one of its `{` has no `}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    /// Empty when it has none.
    pub key: String,
    /// The first line is 1.
    pub line: usize,
}

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.key.is_empty() {
            write!(f, "line {}", self.line)
        } else {
            write!(f, "{}, line {}", self.key, self.line)
        }
    }
}

/// Every entry in `text`. `@string` definitions are read and used; `@comment` and `@preamble` are skipped;
/// anything that cannot be read as an entry, or has no key, is passed over.
pub fn parse(text: &str) -> Vec<Entry> {
    parse_noting(text).0
}

/// `parse`, and what it couldn't read.
pub fn parse_noting(text: &str) -> (Vec<Entry>, Vec<Broken>) {
    let (mut all, broken) = read_all(text);
    all.retain(|e| !e.key.is_empty());
    (all, broken)
}

/// `parse` for what a person pasted or typed: an entry without a key gets one, `hibbeler2017`, that
/// isn't in `taken`.
pub fn parse_typed(text: &str, taken: &[String]) -> Vec<Entry> {
    let mut all = read_all(text).0;
    all.retain(|e| !e.key.is_empty() || !e.get("title").is_empty());
    for i in 0..all.len() {
        if !all[i].key.is_empty() {
            continue;
        }
        let id = identity(&all[i]);
        let word = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect();
        let mut base: String = word(&id.first_author);
        if base.is_empty() {
            base = word(id.title.split(' ').next().unwrap_or(""));
        }
        if base.is_empty() {
            base = "ref".into();
        }
        base.push_str(&id.year);
        let used = |k: &str| {
            let mut keys = taken.iter().chain(all.iter().map(|e| &e.key));
            keys.any(|t| t.eq_ignore_ascii_case(k))
        };
        let key = free_key(&base, used);
        let e = &mut all[i];
        if let Some(open) = e.raw.find(['{', '(']) {
            let rest = e.raw[open + 1..].trim_start();
            let comma = if rest.starts_with(',') { "" } else { ", " };
            e.raw = format!("{}{key}{comma}{rest}", &e.raw[..=open]);
        }
        e.key = key;
    }
    all
}

/// `base`, or with the first number that makes it free: `hibbeler2017-2`.
pub(crate) fn free_key(base: &str, used: impl Fn(&str) -> bool) -> String {
    let mut key = base.to_owned();
    let mut n = 2;
    while used(&key) {
        key = format!("{base}-{n}");
        n += 1;
    }
    key
}

/// The entry under another key, else to the letter as it is.
pub(crate) fn with_key(e: &Entry, key: &str) -> Entry {
    let mut e = e.clone();
    if let Some(at) = e.raw.find(['{', '(']).map(|open| open + 1)
        && let Some(from) = e.raw[at..].find(&e.key).map(|k| at + k)
    {
        e.raw.replace_range(from..from + e.key.len(), key);
        key.clone_into(&mut e.key);
    }
    e
}

/// Every entry, those without a key too (their key is empty), and what couldn't be read.
fn read_all(text: &str) -> (Vec<Entry>, Vec<Broken>) {
    let mut strings: Vec<(String, String)> = Vec::new();
    let (mut out, mut broken) = (Vec::new(), Vec::new());
    let mut i = 0;
    while let Some(off) = text[i..].find('@') {
        let at = i + off;
        if let Some((entry, end)) = read_item(text, at, &mut strings) {
            out.extend(entry);
            i = end;
        } else {
            broken.extend(broken_at(text, at));
            i = at + 1;
        }
    }
    (out, broken)
}

/// What the `@` at `at` was meant to start, when it looks like an entry: not an address in the
/// text, a comment, or an entry taken out with `%`.
fn broken_at(text: &str, at: usize) -> Option<Broken> {
    let line_start = text[..at].rfind('\n').map_or(0, |k| k + 1);
    let (kind, rest) = text[at + 1..].split_once(['{', '('])?;
    let kind = kind.trim();
    if text[line_start..at].contains('%')
        || kind.is_empty()
        || !kind.chars().all(|c| c.is_ascii_alphabetic())
        || ["comment", "preamble"].contains(&kind.to_ascii_lowercase().as_str())
    {
        return None;
    }
    let key = rest.split([',', '}', '\n']).next().unwrap_or("").trim();
    Some(Broken {
        key: if key.contains(['=', '{', ' ']) {
            String::new()
        } else {
            key.to_owned()
        },
        line: text[..at].matches('\n').count() + 1,
    })
}

/// Past any space, also those that a web page or a PDF puts in (U+00A0, U+3000).
fn skip_space(s: &str, i: usize) -> usize {
    let rest = s.get(i..).unwrap_or_default();
    i + rest.len() - rest.trim_start().len()
}

/// The byte index of the `}` closing the `{` at `start`, skipping escaped characters.
fn match_brace(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// One part of a value at the start of `s`: its text (bare parts looked up in `strings`), its length, and
/// whether it was such a name.
fn read_piece(s: &str, strings: &[(String, String)]) -> Option<(String, usize, bool)> {
    match s.as_bytes().first()? {
        b'{' => {
            let end = match_brace(s, 0)?;
            Some((s[1..end].to_owned(), end + 1, false))
        }
        b'"' => {
            let bytes = s.as_bytes();
            let mut depth = 0i32;
            let mut j = 1;
            while j < bytes.len() {
                match bytes[j] {
                    b'\\' => j += 1,
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    b'"' if depth <= 0 => return Some((s[1..j].to_owned(), j + 1, false)),
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let len = s
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | '#' | '}' | ')' | '{' | '(' | '"' | '=')
                })
                .unwrap_or(s.len());
            let bare = &s[..len];
            let named = strings
                .iter()
                .rev()
                .find(|(n, _)| n.eq_ignore_ascii_case(bare));
            let text = named.map_or(bare, |(_, v)| v).to_owned();
            (len > 0).then_some((text, len, named.is_some()))
        }
    }
}

/// A `@string` name used in a value: where it is, and what it stands for.
type Named = (std::ops::Range<usize>, String);

/// A value (`a # "b" # {c}`) from `i`: its text and where it ends. Names found go into `named`.
fn read_value(
    s: &str,
    i: usize,
    strings: &[(String, String)],
    named: &mut Vec<Named>,
) -> Option<(String, usize)> {
    let (mut text, len, name) = read_piece(&s[i..], strings)?;
    let mut end = i + len;
    if name {
        named.push((i..end, text.clone()));
    }
    loop {
        let j = skip_space(s, end);
        if s.as_bytes().get(j) != Some(&b'#') {
            return Some((text, end));
        }
        let k = skip_space(s, j + 1);
        let (more, len, name) = read_piece(&s[k..], strings)?;
        text.push_str(&more);
        end = k + len;
        if name {
            named.push((k..end, more));
        }
    }
}

/// `name = value` pairs from `i` up to the closing delimiter: (fields, index of the delimiter).
fn read_fields(
    s: &str,
    mut i: usize,
    close: u8,
    strings: &[(String, String)],
    named: &mut Vec<Named>,
) -> Option<(Vec<(String, String)>, usize)> {
    let bytes = s.as_bytes();
    let mut fields: Vec<(String, String)> = Vec::new();
    loop {
        loop {
            i = skip_space(s, i);
            if bytes.get(i) == Some(&b',') {
                i += 1;
            } else {
                break;
            }
        }
        match bytes.get(i) {
            None => return None,
            Some(&c) if c == close => return Some((fields, i)),
            _ => {}
        }
        let name_end = s[i..]
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '=' | ',' | '{' | '}' | '(' | ')' | '"' | '#')
            })
            .map_or(s.len(), |k| i + k);
        if name_end == i {
            return None;
        }
        let eq = skip_space(s, name_end);
        if bytes.get(eq) != Some(&b'=') {
            return None;
        }
        let (value, end) = read_value(s, skip_space(s, eq + 1), strings, named)?;
        let name = s[i..name_end].to_ascii_lowercase();
        if !fields.iter().any(|(n, _)| *n == name) {
            fields.push((name, value));
        }
        i = end;
    }
}

/// The item at the `@` at `at` (an entry, or nothing for `@string`, `@comment`, `@preamble`) and its end.
fn read_item(
    s: &str,
    at: usize,
    strings: &mut Vec<(String, String)>,
) -> Option<(Option<Entry>, usize)> {
    let bytes = s.as_bytes();
    let name_start = skip_space(s, at + 1);
    let name_len = s[name_start..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(s.len() - name_start);
    if name_len == 0 || !bytes[name_start].is_ascii_alphabetic() {
        return None;
    }
    let kind = s[name_start..name_start + name_len].to_ascii_lowercase();
    let open = skip_space(s, name_start + name_len);
    let close = match bytes.get(open) {
        Some(b'{') => b'}',
        Some(b'(') => b')',
        _ => return None,
    };
    match kind.as_str() {
        "comment" | "preamble" => Some((None, closing(s, open, close)? + 1)),
        "string" => {
            // spaces kept: `"J. " # name` joins with them
            let (fields, end) = read_fields(s, open + 1, close, strings, &mut Vec::new())?;
            strings.extend(fields);
            Some((None, end + 1))
        }
        _ => {
            let key_start = skip_space(s, open + 1);
            let key_end = s[key_start..]
                .find(|c: char| {
                    c.is_whitespace()
                        || c == ','
                        || c == char::from(close)
                        || matches!(c, '{' | '}')
                })
                .map_or(s.len(), |k| key_start + k);
            let key = &s[key_start..key_end];
            let (key, from) = if starts_a_field(key, s, key_end) {
                ("", key_start)
            } else {
                (key, key_end)
            };
            let mut named = Vec::new();
            let (fields, end) = read_fields(s, from, close, strings, &mut named)?;
            let entry = Entry {
                kind,
                key: key.to_owned(),
                fields: fields.into_iter().map(|(n, v)| (n, squash(&v))).collect(),
                raw: fill_names(s, at..end + 1, &named),
            };
            Some((Some(entry), end + 1))
        }
    }
}

/// Whether what stands where a key should is the entry's first field: `@book{title = {…}}`. A real key
/// has a comma after it, so only `word=word,` can be either; there the name decides.
fn starts_a_field(word: &str, s: &str, end: usize) -> bool {
    let next = s.as_bytes().get(skip_space(s, end));
    match word.split_once('=') {
        None => !word.is_empty() && next == Some(&b'='),
        Some(("", _)) => false,
        Some((_, "")) => !matches!(next, None | Some(b',' | b'}' | b')')),
        Some((_, value)) if value.starts_with('"') => true,
        Some((name, _)) => [
            "title",
            "author",
            "editor",
            "year",
            "date",
            "month",
            "journal",
            "volume",
            "number",
            "pages",
            "edition",
            "publisher",
            "isbn",
            "issn",
            "doi",
            "url",
        ]
        .iter()
        .any(|f| f.eq_ignore_ascii_case(name)),
    }
}

/// `s[range]` with each `@string` name in it written out as `{value}`.
fn fill_names(s: &str, range: std::ops::Range<usize>, named: &[Named]) -> String {
    let mut out = String::new();
    let mut from = range.start;
    for (at, value) in named {
        let braced = format!("{{{value}}}");
        // a value with an odd brace would break the file it is added to
        if match_brace(&braced, 0) == Some(braced.len() - 1) {
            out.push_str(&s[from..at.start]);
            out.push_str(&braced);
            from = at.end;
        }
    }
    out.push_str(&s[from..range.end]);
    out
}

/// The delimiter closing the one at `open`, braces inside balanced.
fn closing(s: &str, open: usize, close: u8) -> Option<usize> {
    if close == b'}' {
        return match_brace(s, open);
    }
    let mut depth = 0i32;
    for (j, &b) in s.as_bytes().iter().enumerate().skip(open + 1) {
        match b {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b')' if depth == 0 => return Some(j),
            _ => {}
        }
    }
    None
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cases;
#[cfg(test)]
mod tests_target;
