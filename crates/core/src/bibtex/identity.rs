//! Spectrum's duplicate rule: what a work is known by (DOI, ISBN, arXiv id, first author, title, year).

use super::{Entry, squash};

/// TeX as plain text: braces and `$` gone, `\&` as `&`, accent commands dropped with their letter kept,
/// other commands dropped with their argument's text kept.
// ponytail: covers what bibliography titles and names use; Spectrum ports pylatexenc for the rest
pub fn latex_to_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' | '$' => {}
            '~' => out.push(' '),
            '\\' => match chars.peek().copied() {
                Some(n) if n.is_ascii_alphabetic() => {
                    let mut name = String::new();
                    while let Some(&n) = chars.peek().filter(|c| c.is_ascii_alphabetic()) {
                        name.push(n);
                        chars.next();
                    }
                    while chars.peek() == Some(&' ') {
                        chars.next();
                    }
                    if [
                        "ss", "o", "O", "ae", "AE", "oe", "OE", "aa", "AA", "l", "L", "i", "j",
                    ]
                    .contains(&name.as_str())
                    {
                        out.push_str(&name);
                    }
                }
                Some(n) => {
                    chars.next();
                    if !"'`^\"~=.".contains(n) {
                        out.push(n);
                    }
                }
                None => {}
            },
            _ => out.push(c),
        }
    }
    squash(&out)
}

const FOLD: &[(&str, &str)] = &[
    ("àáâãäåāăą", "a"),
    ("çćĉċč", "c"),
    ("ďđ", "d"),
    ("èéêëēĕėęě", "e"),
    ("ĝğġģ", "g"),
    ("ĥħ", "h"),
    ("ìíîïĩīĭįı", "i"),
    ("ĵ", "j"),
    ("ķ", "k"),
    ("ĺļľŀł", "l"),
    ("ñńņňŉ", "n"),
    ("òóôõöøōŏő", "o"),
    ("ŕŗř", "r"),
    ("śŝşšș", "s"),
    ("ţťŧț", "t"),
    ("ùúûüũūŭůűų", "u"),
    ("ŵ", "w"),
    ("ýÿŷ", "y"),
    ("źżž", "z"),
    ("ß", "ss"),
    ("æ", "ae"),
    ("œ", "oe"),
    ("þ", "th"),
];

/// A title as titles are compared: TeX read, lower case, Latin accents folded, only letters and digits,
/// one space between words.
// ponytail: a table of Latin accents instead of Unicode NFD; add a normalisation crate if other scripts
// with combining marks need matching
pub fn normalise_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in latex_to_text(s).to_lowercase().chars() {
        if !c.is_alphanumeric() {
            gap = true;
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        match FOLD.iter().find(|(from, _)| from.contains(c)) {
            Some((_, to)) => out.push_str(to),
            None => out.push(c),
        }
    }
    out
}

/// What a work is known by, as Spectrum matches entries. Empty when unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub doi: String,
    pub isbn: String,
    pub arxiv: String,
    pub first_author: String,
    pub title: String,
    pub year: String,
}

pub fn identity(e: &Entry) -> Identity {
    let doi = find_doi(e.get("doi"))
        .or_else(|| find_doi(e.get("url")))
        .unwrap_or_default();
    let mut arxiv = doi
        .strip_prefix("10.48550/arxiv.")
        .and_then(arxiv_at)
        .unwrap_or_default();
    let prefix = [e.get("archiveprefix"), e.get("eprinttype")]
        .into_iter()
        .find(|p| !p.is_empty())
        .unwrap_or("")
        .to_lowercase();
    if arxiv.is_empty() && (prefix.is_empty() || prefix.contains("arxiv")) {
        let eprint = e.get("eprint").to_lowercase();
        let eprint = eprint
            .strip_prefix("arxiv:")
            .unwrap_or(&eprint)
            .trim_start();
        arxiv = arxiv_at(eprint).unwrap_or_default();
    }
    if arxiv.is_empty() {
        let text = ["journal", "url", "note", "howpublished", "eprint"]
            .map(|n| e.get(n))
            .join(" ")
            .to_lowercase();
        arxiv = arxiv_in(&text).unwrap_or_default();
    }
    Identity {
        doi,
        isbn: if e.kind == "book" {
            isbn_of(e.get("isbn"))
        } else {
            String::new()
        },
        arxiv,
        first_author: first_author(e.get("author")),
        title: normalise_title(e.get("title")),
        year: four_digits(if e.get("year").is_empty() {
            e.get("date")
        } else {
            e.get("year")
        }),
    }
}

/// Spectrum's duplicate rule: `new` is the work `existing` is when they share a DOI, ISBN or arXiv id, or
/// the normalised title and year; a shared title under two different DOIs also needs the same first author.
pub fn same_work(existing: &Identity, new: &Identity) -> bool {
    let e = existing;
    let doi_or_author_agree = !(!e.doi.is_empty() && !new.doi.is_empty() && e.doi != new.doi)
        || (!e.first_author.is_empty() && e.first_author == new.first_author);
    (!new.doi.is_empty() && e.doi == new.doi)
        || (!new.isbn.is_empty() && e.isbn == new.isbn)
        || (!new.arxiv.is_empty() && e.arxiv == new.arxiv)
        || (!new.title.is_empty()
            && e.title == new.title
            && e.year == new.year
            && doi_or_author_agree)
}

/// The first author's surname, normalised: `Smith, Jane and Doe, John` → `smith`.
fn first_author(authors: &str) -> String {
    let lower = authors.to_ascii_lowercase();
    let first = lower
        .find(" and ")
        .map_or(authors, |k| &authors[..k])
        .trim();
    let surname = first.split(',').next().unwrap_or("");
    let surname = if first.contains(',') { surname } else { first };
    normalise_title(surname)
        .rsplit(' ')
        .next()
        .unwrap_or("")
        .to_owned()
}

fn four_digits(s: &str) -> String {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(3))
        .find(|&i| b[i..i + 4].iter().all(u8::is_ascii_digit))
        .map(|i| s[i..i + 4].to_owned())
        .unwrap_or_default()
}

/// The first DOI in `s`, cleaned and lower case.
fn find_doi(s: &str) -> Option<String> {
    let b = s.as_bytes();
    for (i, _) in s.match_indices("10.") {
        if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') {
            continue;
        }
        let digits = b[i + 3..].iter().take_while(|c| c.is_ascii_digit()).count();
        let slash = i + 3 + digits;
        if !(4..=9).contains(&digits) || b.get(slash) != Some(&b'/') {
            continue;
        }
        let len = s[slash + 1..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>'))
            .unwrap_or(s.len() - slash - 1);
        if len == 0 {
            continue;
        }
        let doi = s[i..=slash + len].split(['?', '#']).next().unwrap_or("");
        let mut doi = doi.to_lowercase();
        for suffix in ["/abstract", "/full", "/pdf", "/epdf", "/html", "/fulltext"] {
            if let Some(d) = doi.strip_suffix(suffix) {
                doi = d.to_owned();
            }
        }
        return Some(
            doi.trim_end_matches(['.', ',', ';', ':', ')', ']', '}', '\''])
                .to_owned(),
        );
    }
    None
}

/// An arXiv id at the start of lower-case `s`, without its version: `2101.00001`, `hep-th/9901001`.
fn arxiv_at(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let digits = |from: usize| {
        b[from.min(b.len())..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    if b.len() >= 9 && digits(0) == 4 && b[4] == b'.' {
        let month: u8 = s[2..4].parse().ok()?;
        let n = digits(5);
        return ((1..=12).contains(&month) && (4..=5).contains(&n)).then(|| s[..5 + n].to_owned());
    }
    let name = s.find(|c: char| !(c.is_ascii_lowercase() || c == '-'))?;
    let mut i = name;
    if b.get(i) == Some(&b'.')
        && b.get(i + 1..i + 3)
            .is_some_and(|x| x.iter().all(u8::is_ascii_lowercase))
    {
        i += 3;
    }
    (name > 0 && b.get(i) == Some(&b'/') && digits(i + 1) == 7).then(|| s[..i + 8].to_owned())
}

/// An arXiv id in lower-case text: `arxiv.org/abs/<id>`, or labelled, `arXiv preprint arXiv:<id>`.
fn arxiv_in(text: &str) -> Option<String> {
    let hits = text
        .match_indices("arxiv")
        .chain(text.match_indices("ar5iv"));
    for (i, _) in hits {
        let rest = &text[i + 5..];
        for path in [".org/abs/", ".org/pdf/", ".org/html/"] {
            if let Some(id) = rest.strip_prefix(path).and_then(arxiv_at) {
                return Some(id);
            }
        }
        let mut r = rest.trim_start();
        r = r.strip_prefix("preprint").unwrap_or(r).trim_start();
        r = r.strip_prefix("arxiv").unwrap_or(r).trim_start();
        r = r.strip_prefix([':', '.']).unwrap_or(r).trim_start();
        if let Some(id) = arxiv_at(r) {
            return Some(id);
        }
    }
    None
}

/// A valid ISBN as ISBN-13 digits, or "".
fn isbn_of(raw: &str) -> String {
    let d: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase();
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if d.len() == 10 && digits(&d[..9]) && (d.ends_with('X') || digits(&d[9..])) {
        let sum: u32 = d
            .chars()
            .zip((1..=10).rev())
            .map(|(c, w)| if c == 'X' { 10 } else { c.to_digit(10).unwrap_or(0) } * w)
            .sum();
        return if sum.is_multiple_of(11) {
            isbn13(&format!("978{}", &d[..9]))
        } else {
            String::new()
        };
    }
    if d.len() == 13
        && digits(&d)
        && (d.starts_with("978") || d.starts_with("979"))
        && isbn13(&d[..12]) == d
    {
        return d;
    }
    String::new()
}

fn isbn13(first12: &str) -> String {
    let sum: u32 = first12
        .chars()
        .enumerate()
        .map(|(i, c)| c.to_digit(10).unwrap_or(0) * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    format!("{first12}{}", (10 - sum % 10) % 10)
}
