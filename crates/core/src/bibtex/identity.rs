//! Spectrum's duplicate rule: what a work is known by (DOI, ISBN, arXiv id, first author, title, year).

use super::Entry;
use super::tex::normalise_title;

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

/// Both known, and not the same.
fn differ(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && a != b
}

fn agree(a: &str, b: &str) -> bool {
    !a.is_empty() && a == b
}

/// Spectrum's duplicate rule, stricter where it joined two works: `new` is the work `existing` is
/// when they share a DOI, ISBN or arXiv id, or the normalised title and year. A shared title under
/// two different DOIs also needs the same first author; under two different ISBNs or first authors
/// it is two works. A missing year counts as shared only beside a DOI or ISBN.
pub fn same_work(existing: &Identity, new: &Identity) -> bool {
    let e = existing;
    let known = [&e.doi, &e.isbn, &new.doi, &new.isbn];
    agree(&e.doi, &new.doi)
        || agree(&e.isbn, &new.isbn)
        || agree(&e.arxiv, &new.arxiv)
        || (agree(&e.title, &new.title)
            && e.year == new.year
            && (!e.year.is_empty() || known.iter().any(|k| !k.is_empty()))
            && (!differ(&e.doi, &new.doi) || agree(&e.first_author, &new.first_author))
            && !differ(&e.isbn, &new.isbn)
            && !differ(&e.first_author, &new.first_author))
}

/// Whether the entry now under a citation key is another work than the one it held: the key was
/// reused. A corrected typo or a filled-in field is still the same work; so is an added subtitle,
/// or one title under another first author, when the year is the same too. In doubt it is another
/// work: a reference listed twice loses nothing, one written over another does.
pub fn key_reused(old: &Identity, new: &Identity) -> bool {
    if agree(&old.doi, &new.doi) || agree(&old.isbn, &new.isbn) || agree(&old.arxiv, &new.arxiv) {
        return false;
    }
    let ids_differ = differ(&old.doi, &new.doi)
        || differ(&old.isbn, &new.isbn)
        || differ(&old.arxiv, &new.arxiv);
    if ids_differ {
        // a corrected DOI or ISBN, when nothing else moved
        return !(agree(&old.title, &new.title) && agree(&old.first_author, &new.first_author));
    }
    let same_year = old.year == new.year;
    let same_author = old.first_author.is_empty()
        || new.first_author.is_empty()
        || typo(&old.first_author, &new.first_author);
    if agree(&old.title, &new.title) {
        return !same_author && !same_year;
    }
    let same_title = old.title.is_empty()
        || new.title.is_empty()
        || typo(&old.title, &new.title)
        || (same_year && extended(&old.title, &new.title));
    !(same_title && same_author)
}

/// One title is the other with more words after it.
fn extended(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short)
        .is_some_and(|rest| rest.starts_with(' '))
}

/// The same words but for a slip or two inside them.
fn typo(a: &str, b: &str) -> bool {
    a.split(' ').count() == b.split(' ').count()
        && a.split(' ').zip(b.split(' ')).all(|(a, b)| slip(a, b))
}

/// One word mistyped: a letter in a word of four or more, two in one of eight or more. A number is
/// never a slip (a volume, a year), and Chinese, written without spaces, says too much in one
/// character for a short title to be one.
fn slip(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let len = a.len().max(b.len());
    let both = || a.iter().chain(&b);
    let allowed = if both().any(|c| c.is_numeric()) {
        0
    } else if both().any(|c| *c >= '\u{2e80}') {
        len / 8
    } else {
        (len / 4).min(2)
    };
    edits(&a, &b) <= allowed
}

/// Letters to add, drop or change to turn `a` into `b` (Levenshtein).
fn edits(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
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
        .map_or_default(|i| s[i..i + 4].to_owned())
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
