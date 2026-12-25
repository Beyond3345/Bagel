//! Months as people write them, stored as `YYYY-MM`: a record's dates, typed or found at the end
//! of an imported line.

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2026-09` → `("Sep", "2026")`.
pub(super) fn month_year(s: &str) -> Option<(&'static str, &str)> {
    let month: usize = s.get(5..7)?.parse().ok()?;
    Some((SHORT.get(month.checked_sub(1)?)?, s.get(..4)?))
}

/// `Sep`, `Sept`, `September`, any case, with or without a full stop.
fn named(word: &str) -> Option<usize> {
    let w = word.trim_end_matches('.').to_lowercase();
    (w.len() >= 3)
        .then(|| MONTHS.iter().position(|m| m.starts_with(&w)))
        .flatten()
        .or_else(|| (w == "sept").then_some(8))
        .map(|i| i + 1)
}

fn digits(s: &str) -> Option<usize> {
    (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `2026-09`, `2026-9`, `2026/9`, `9/2026`, `Sep 2026`, `September, 2026` or `2026年9月`, as
/// `2026-09`. The year always has four digits, so which part is the month is never in doubt.
pub(super) fn parse_month(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('月').replace(['年', ','], " ");
    let parts: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '/' | '.'))
        .filter(|p| !p.is_empty())
        .collect();
    let [a, b] = parts.as_slice() else {
        return None;
    };
    let (year, month) = if a.len() == 4 && a.starts_with(|c: char| c.is_ascii_digit()) {
        (a, b)
    } else {
        (b, a)
    };
    let year = digits(year).filter(|y| (1900..=2100).contains(y))?;
    let month = named(month)
        .or_else(|| digits(month).filter(|_| month.len() <= 2))
        .filter(|m| (1..=12).contains(m))?;
    Some(format!("{year}-{month:02}"))
}

/// "present", "now" and their like: a record that goes on.
pub(super) fn is_present(s: &str) -> bool {
    ["present", "now", "current", "today", "至今", "現在", "现在"]
        .contains(&s.trim().to_lowercase().as_str())
}

/// `Sep 2025 – Present`, `Jun to Aug 2026` or one month, as `(starts, ends)`.
fn span(s: &str) -> Option<(String, Option<String>)> {
    if let Some(one) = parse_month(s) {
        return Some((one, None));
    }
    for sep in ["–", "—", "~", "至", " to ", " - ", "-"] {
        for (i, _) in s.match_indices(sep) {
            let (left, right) = (s[..i].trim(), s[i + sep.len()..].trim());
            // the 至 of 至今 belongs to the word
            let right = if sep == "至" && right == "今" {
                "至今"
            } else {
                right
            };
            if is_present(right) {
                if let Some(starts) = parse_month(left) {
                    return Some((starts, Some("present".into())));
                }
                continue;
            }
            let Some(ends) = parse_month(right) else {
                continue;
            };
            // "Jun to Aug 2026", "Dec to Feb 2026": the year is said once, for the end
            let starts = parse_month(left).or_else(|| {
                let (m, year) = (named(left)?, digits(&ends[..4])?);
                let same_year = format!("{year}-{m:02}");
                Some(if same_year <= ends {
                    same_year
                } else {
                    format!("{}-{m:02}", year - 1)
                })
            });
            if let Some(starts) = starts.filter(|s| *s <= ends) {
                return Some((starts, Some(ends)));
            }
        }
    }
    None
}

/// Whether the text before a date goes on into it, so that the date is only a part of what the
/// line says: a day (`1 Sep 2025`, `30/06/2026`), a year, or a word such as "expected". Before one
/// month alone, also a range mark: it is the end of a range whose start couldn't be read.
fn cut_short(before: &str, alone: bool) -> bool {
    const WORDS: [&str; 21] = [
        "to",
        "until",
        "till",
        "through",
        "from",
        "since",
        "by",
        "before",
        "after",
        "early",
        "mid",
        "late",
        "end",
        "expected",
        "anticipated",
        "graduating",
        "graduation",
        "st",
        "nd",
        "rd",
        "th",
    ];
    let before = before.trim_end();
    let word = before
        .rsplit(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or_default()
        .to_lowercase();
    before
        .trim_end_matches(['/', '.', '-'])
        .ends_with(|c: char| c.is_ascii_digit())
        || before.ends_with('/')
        || WORDS.contains(&word.as_str())
        || ["預計", "预计", "預期", "预期"]
            .iter()
            .any(|w| before.ends_with(w))
        || alone && before.ends_with(['–', '—', '-', '~', '至'])
}

/// Splits the dates off the end of a line: `Tutor, Sep 2025 – Jun 2026` is `Tutor` and the two
/// months. `None` when the line doesn't end in a clear month (years alone stay in the title).
pub(super) fn trailing(line: &str) -> Option<(String, String, Option<String>)> {
    let line = line.trim();
    let bare = line.strip_suffix([')', '）', ']']).unwrap_or(line);
    let mut before = ' ';
    for (i, c) in bare.char_indices() {
        let starts_word = !before.is_ascii_alphanumeric() && !c.is_whitespace();
        before = c;
        if !starts_word {
            continue;
        }
        if let Some((starts, ends)) = span(&bare[i..]) {
            if cut_short(&bare[..i], ends.is_none()) {
                return None;
            }
            let title = bare[..i].trim_end_matches(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        ',' | '|' | '·' | '(' | '（' | '[' | '-' | '–' | '—' | ':' | '，'
                    )
            });
            // a bracket that didn't close the dates belongs to the title
            if bare.len() != line.len() && !bare[title.len()..i].contains(['(', '（', '[']) {
                return None;
            }
            return Some((title.to_owned(), starts, ends));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_in_any_reasonable_form() {
        for s in [
            "2026-09",
            "2026-9",
            "2026/09",
            "2026.9",
            "09/2026",
            "Sep 2026",
            "sept. 2026",
            "September, 2026",
            "2026 Sep",
            "2026年9月",
        ] {
            assert_eq!(parse_month(s).as_deref(), Some("2026-09"), "{s}");
        }
        for s in [
            "",
            "2026",
            "Sep",
            "13/2026",
            "2026-00",
            "09/26",
            "Se 2026",
            "9 Sep 2026",
            "1026-09",
        ] {
            assert_eq!(parse_month(s), None, "{s}");
        }
    }

    #[test]
    fn dates_at_the_end_of_a_line() {
        let t = |s: &str| trailing(s).map(|(t, a, b)| format!("{t}|{a}|{}", b.unwrap_or_default()));
        let is = |s: &str, want: &str| assert_eq!(t(s).as_deref(), Some(want), "{s}");
        is("Tutor, Sep 2025 – Jun 2026", "Tutor|2025-09|2026-06");
        is("Tutor (Jun to Aug 2026)", "Tutor|2026-06|2026-08");
        is(
            "Site intern\t2026-06 - present",
            "Site intern|2026-06|present",
        );
        is("學會主席 2025年9月至今", "學會主席|2025-09|present");
        is("Dean's list 05/2026", "Dean's list|2026-05|");
        is("Mar 2026-May 2026", "|2026-03|2026-05");
        is("Tutor, Dec to Feb 2026", "Tutor|2025-12|2026-02");
        is("Tutor - Sep 2025 – Jun 2026", "Tutor|2025-09|2026-06");
        is("Rank 3 (Jun 2026)", "Rank 3|2026-06|");
        for s in [
            "BEng 2024 - 2028",
            "Dismay 2026",
            "Jun 2026 – Jan 2026 report 3",
            "Tutor",
            "Room 12",
            "Award (Hong Kong), May 2026)",
            // the start can't be read: the end is never taken for it
            "BEng Civil Engineering, 2024 – Jun 2026",
            "Tutor, 1 Sep 2025 – 30 Jun 2026",
            "Tutor, 1 Sep 2025 – Jun 2026",
            "Tutor, 1st Sep 2025 – Jun 2026",
            "Tutor, 01/09/2025 – 30/06/2026",
            "Tutor, 01-09-2025 – 30-06-2026",
            "Intern, Summer 2025 – Jun 2026",
            "BEng, expected Jun 2028",
            "學士 2024年至2028年6月",
        ] {
            assert_eq!(t(s), None, "{s}");
        }
    }
}
