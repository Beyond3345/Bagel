//! Term folders in people's own words: `Year 1/Semester 1`, `Year 1 Sem 2`, `2025-26/Fall`,
//! `大一/上學期`.

use std::path::Path;

use super::{FoundTerm, course_code, dirs, inside, term_name};

/// The year in a folder's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Year {
    /// The year of study.
    Of(u32),
    /// The calendar year it starts in; its place among the others says which year of study.
    From(u32),
}

const YEARS: [&str; 3] = ["year", "yr", "y"];
const TERMS: [&str; 6] = ["semester", "sem", "term", "trimester", "tri", "quarter"];
const ORDINALS: [&str; 6] = ["first", "second", "third", "fourth", "fifth", "sixth"];
const CHINESE: &str = "一二三四五六七八";

/// The words, numbers and Chinese characters of a name, in lower case.
fn parts(name: &str) -> Vec<String> {
    let kind = |c: char| match c {
        c if c.is_ascii_digit() => 1,
        c if c.is_ascii_alphabetic() => 2,
        c if c.is_alphanumeric() => 3,
        _ => 0,
    };
    let mut out: Vec<String> = Vec::new();
    let mut last = 0;
    for c in name.to_lowercase().chars() {
        let k = kind(c);
        match out.last_mut() {
            Some(word) if k == last && k != 3 && k != 0 => word.push(c),
            _ if k != 0 => out.push(c.into()),
            _ => {}
        }
        last = k;
    }
    out
}

/// The year and the term a name gives, when it says nothing else.
fn place(name: &str) -> Option<(Option<Year>, Option<u32>)> {
    let parts = parts(name);
    let mut rest: Vec<&str> = parts.iter().map(String::as_str).collect();
    let (mut year, mut term) = (None, None);
    let small = |s: &str| s.parse::<u32>().ok().filter(|n| (1..=12).contains(n));
    let nth = |s: &str| ORDINALS.iter().position(|o| *o == s).and_then(count);
    let hanzi = |s: &str| (CHINESE.chars().position(|c| s == c.to_string())).and_then(count);
    while !rest.is_empty() {
        let used = match rest[..] {
            [w, n, ..] if YEARS.contains(&w) && small(n).is_some() => {
                year = small(n).map(Year::Of);
                2
            }
            [n, "st" | "nd" | "rd" | "th", w, ..] if small(n).is_some() => {
                if YEARS.contains(&w) {
                    year = small(n).map(Year::Of);
                } else if TERMS.contains(&w) {
                    term = small(n);
                } else {
                    return None;
                }
                3
            }
            [o, w, ..] if nth(o).is_some() && YEARS.contains(&w) => {
                year = nth(o).map(Year::Of);
                2
            }
            [o, w, ..] if nth(o).is_some() && TERMS.contains(&w) => {
                term = nth(o);
                2
            }
            [w, n, ..] if (TERMS.contains(&w) || w == "s" || w == "t") && small(n).is_some() => {
                term = small(n);
                2
            }
            [w, ..] if season(w).is_some() => {
                term = season(w);
                1 + usize::from(rest.get(1).is_some_and(|w| TERMS.contains(w)))
            }
            // 2025, 2025-26, 2025/2026
            [y, ref after @ ..] if y.len() == 4 && (y.starts_with("19") || y.starts_with("20")) => {
                let from = y.parse().ok()?;
                year.get_or_insert(Year::From(from));
                let next = |n: &&str| {
                    let n: Option<u32> = n.parse().ok();
                    n == Some(from + 1) || n == Some((from + 1) % 100)
                };
                1 + usize::from(after.first().is_some_and(next))
            }
            ["大", n, ..] if hanzi(n).is_some() => {
                year = hanzi(n).map(Year::Of);
                2
            }
            ["第", ref after @ ..] => {
                let (n, w) = (after.first()?, after.get(1..)?);
                let n = hanzi(n).or_else(|| small(n));
                n?;
                match *w {
                    ["學" | "学", "年", ..] => {
                        year = n.map(Year::Of);
                        4
                    }
                    ["學" | "学", "期", ..] => {
                        term = n;
                        4
                    }
                    _ => return None,
                }
            }
            [n, "年", "級" | "级", ..] if hanzi(n).is_some() => {
                year = hanzi(n).map(Year::Of);
                3
            }
            [w @ ("上" | "下"), "學" | "学", "期", ..] => {
                term = Some(if w == "上" { 1 } else { 2 });
                3
            }
            ["學" | "学", "年", ..] if year.is_some() => 2,
            _ => return None,
        };
        rest.drain(..used.min(rest.len()));
    }
    (year.is_some() || term.is_some()).then_some((year, term))
}

fn count(at: usize) -> Option<u32> {
    u32::try_from(at + 1).ok()
}

/// Its place in a year that starts in autumn. Winter is the second term in some places and a short
/// one between terms in others.
fn season(w: &str) -> Option<u32> {
    match w {
        "fall" | "autumn" => Some(1),
        "spring" => Some(2),
        "summer" => Some(3),
        _ => None,
    }
}

/// The term folders at the top of `root` and in its year folders, and the other folders there.
/// Course folders at the top come as a term without a folder, which the user names.
pub(super) fn terms(root: &Path) -> (Vec<FoundTerm>, Vec<String>) {
    let mut found: Vec<(Year, FoundTerm)> = Vec::new();
    let (mut others, mut loose) = (Vec::new(), Vec::new());
    let mut add = |year: Year, term: u32, folder: String, names: Option<(String, String)>| {
        let term = FoundTerm {
            inside: inside(root, &folder),
            folder,
            year: 0,
            term,
            names,
        };
        found.push((year, term));
    };
    for name in dirs(root) {
        if let Some((year, term)) = term_name(&name) {
            add(Year::Of(year), term, name, None);
            continue;
        }
        match place(&name) {
            Some((year, Some(term))) => add(year.unwrap_or(Year::Of(1)), term, name, None),
            Some((Some(year), None)) => {
                let all = dirs(&root.join(&name));
                let term = |sub: &str| place(sub).and_then(|(_, term)| term);
                if all.iter().any(|sub| term(sub).is_some()) {
                    for sub in all {
                        let path = format!("{name}/{sub}");
                        match term(&sub) {
                            Some(t) => add(year, t, path, Some((name.clone(), sub))),
                            None => others.push(path),
                        }
                    }
                } else if all.iter().any(|sub| course_code(sub).is_some()) {
                    // a year's courses without terms
                    add(year, 1, name, None);
                } else {
                    others.push(name);
                }
            }
            _ if course_code(&name).is_some() => loose.push(name),
            _ => others.push(name),
        }
    }
    let mut from: Vec<u32> = (found.iter())
        .filter_map(|(y, _)| match y {
            Year::From(y) => Some(*y),
            Year::Of(_) => None,
        })
        .collect();
    from.sort_unstable();
    from.dedup();
    let mut out: Vec<FoundTerm> = (found.into_iter())
        .map(|(year, term)| FoundTerm {
            year: match year {
                Year::Of(n) => n,
                Year::From(y) => from
                    .iter()
                    .position(|f| *f == y)
                    .and_then(count)
                    .unwrap_or(1),
            },
            ..term
        })
        .collect();
    out.sort_by_key(|t| (t.year, t.term));
    if !loose.is_empty() {
        // ponytail: one term for all of them; "Move to another term" sorts out the rest
        let mut term = FoundTerm {
            folder: String::new(),
            year: 1,
            term: 1,
            inside: inside(root, ""),
            names: None,
        };
        term.inside.retain(|f| loose.contains(&f.folder));
        out.push(term);
    }
    (out, others)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_peoples_own_words() {
        let (of, from) = (|n| Some(Year::Of(n)), |y| Some(Year::From(y)));
        for (name, is) in [
            ("Year 1", Some((of(1), None))),
            ("Year1 Semester2", Some((of(1), Some(2)))),
            ("yr 2 - Sem 1", Some((of(2), Some(1)))),
            ("2nd Year, 1st Term", Some((of(2), Some(1)))),
            ("Second year", Some((of(2), None))),
            ("Semester 2", Some((None, Some(2)))),
            ("S1", Some((None, Some(1)))),
            ("2025-26", Some((from(2025), None))),
            ("2025/2026 Spring Semester", Some((from(2025), Some(2)))),
            ("Fall 2025", Some((from(2025), Some(1)))),
            ("大一上學期", Some((of(1), Some(1)))),
            ("第二學年", Some((of(2), None))),
            ("三年级 第2学期", Some((of(3), Some(2)))),
            ("2025-26學年", Some((from(2025), None))),
            ("Year 1 photos", None),
            ("Semester notes", None),
            ("Spring cleaning", None),
            ("COMP1080", None),
            ("第一次", None),
            ("Robocon 2026", None),
            ("", None),
        ] {
            assert_eq!(place(name), is, "{name}");
        }
    }
}
