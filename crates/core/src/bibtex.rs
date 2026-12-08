//! A small `.bib` reader, Spectrum's duplicate rule, its rule for which `.bib` an add goes to, and its
//! append, ported from `spectrum-references` (Bagel does not depend on Spectrum's crates).

mod identity;
mod target;

pub use identity::{Identity, identity, latex_to_text, normalise_title, same_work};
pub use target::{append, choose_bib, loads_bib, pick_bib};

/// One `@type{key, name = value, ...}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Lower case: `article`, `book`.
    pub kind: String,
    pub key: String,
    /// Names lower case, values as text: outer braces or quotes gone, `@string` names filled in, `#` parts
    /// joined, whitespace squashed. Inner braces stay (`Attention Is {All} You Need`).
    pub fields: Vec<(String, String)>,
    /// The entry exactly as written, from `@` to its closing delimiter.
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

/// Every entry in `text`. `@string` definitions are read and used; `@comment` and `@preamble` are skipped;
/// anything that cannot be read as an entry is passed over.
pub fn parse(text: &str) -> Vec<Entry> {
    let mut strings: Vec<(String, String)> = Vec::new();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = text[i..].find('@') {
        let at = i + off;
        match read_item(text, at, &mut strings) {
            Some((entry, end)) => {
                out.extend(entry);
                i = end;
            }
            None => i = at + 1,
        }
    }
    out
}

fn skip_space(s: &str, mut i: usize) -> usize {
    while s.as_bytes().get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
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

/// One part of a value at the start of `s`: its text (bare parts looked up in `strings`) and its length.
fn read_piece(s: &str, strings: &[(String, String)]) -> Option<(String, usize)> {
    match s.as_bytes().first()? {
        b'{' => {
            let end = match_brace(s, 0)?;
            Some((s[1..end].to_owned(), end + 1))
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
                    b'"' if depth <= 0 => return Some((s[1..j].to_owned(), j + 1)),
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
            let text = strings
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(bare))
                .map_or_else(|| bare.to_owned(), |(_, v)| v.clone());
            (len > 0).then_some((text, len))
        }
    }
}

/// A value (`a # "b" # {c}`) from `i`: its text and where it ends.
fn read_value(s: &str, i: usize, strings: &[(String, String)]) -> Option<(String, usize)> {
    let (mut text, len) = read_piece(&s[i..], strings)?;
    let mut end = i + len;
    loop {
        let j = skip_space(s, end);
        if s.as_bytes().get(j) != Some(&b'#') {
            return Some((text, end));
        }
        let k = skip_space(s, j + 1);
        let (more, len) = read_piece(&s[k..], strings)?;
        text.push_str(&more);
        end = k + len;
    }
}

/// `name = value` pairs from `i` up to the closing delimiter: (fields, index of the delimiter).
fn read_fields(
    s: &str,
    mut i: usize,
    close: u8,
    strings: &[(String, String)],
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
        let (value, end) = read_value(s, skip_space(s, eq + 1), strings)?;
        let name = s[i..name_end].to_ascii_lowercase();
        if !fields.iter().any(|(n, _)| *n == name) {
            fields.push((name, squash(&value)));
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
            let (fields, end) = read_fields(s, open + 1, close, strings)?;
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
            if key_end == key_start {
                return None;
            }
            let (fields, end) = read_fields(s, key_end, close, strings)?;
            let entry = Entry {
                kind,
                key: s[key_start..key_end].to_owned(),
                fields,
                raw: s[at..=end].to_owned(),
            };
            Some((Some(entry), end + 1))
        }
    }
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
