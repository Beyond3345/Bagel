//! Months as people write them, stored as `YYYY-MM`: a record's dates, typed or found in an
//! imported line.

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
    const WORDS: [&str; 13] = [
        "present", "now", "current", "today", "ongoing", "date", "to date", "至今", "迄今", "目前",
        "今", "現在", "现在",
    ];
    WORDS.contains(&s.trim().to_lowercase().as_str())
}

/// The first month of a record, and its last month or `present`.
pub(super) type Span = (String, Option<String>);

/// The dashes, tildes and arrows people put between two dates.
const RANGE_MARKS: [char; 13] = [
    '–', '—', '-', '－', '−', '‐', '‑', '~', '～', '〜', '〰', '→', '⟶',
];

/// A month in imported text. A number is one only when it is joined to its year (`9/2026`): in
/// "Semester 1, 2026" and "IELTS 8 2024" it counts something else.
fn written_month(s: &str) -> Option<String> {
    let clear = |c: char| c.is_alphabetic() || matches!(c, '-' | '/' | '.');
    parse_month(s).filter(|_| s.contains(clear))
}

/// `Sep 2025 – Present`, `Jun to Aug 2026` or one month, as `(starts, ends)`.
fn span(s: &str) -> Option<Span> {
    // the longest way to write two months is shorter; a very long line would take seconds
    if s.chars().nth(60).is_some() {
        return None;
    }
    if let Some(one) = written_month(s) {
        return Some((one, None));
    }
    let marks = s.match_indices(RANGE_MARKS);
    let words = [" to ", " until ", " till ", " through ", "至", "/"]
        .into_iter()
        .flat_map(|w| s.match_indices(w));
    marks.chain(words).find_map(|(i, mark)| {
        // "--" is one mark
        let side = |t: &str| {
            t.trim_matches(|c: char| c.is_whitespace() || RANGE_MARKS.contains(&c))
                .to_owned()
        };
        range(&side(&s[..i]), &side(&s[i + mark.len()..]))
    })
}

/// The dates between two sides of a range mark. The year may be said once: "Jun to Aug 2026",
/// "Dec to Feb 2026", "2025年6月至8月".
fn range(left: &str, right: &str) -> Option<Span> {
    if is_present(right) {
        return written_month(left).map(|starts| (starts, Some("present".into())));
    }
    let lone = |s: &str| {
        let number = s.strip_suffix('月').and_then(digits);
        named(s).or(number).filter(|m| (1..=12).contains(m))
    };
    let year = |month: &str| digits(&month[..4]);
    let (starts, ends) = match (written_month(left), written_month(right)) {
        (Some(starts), Some(ends)) => (starts, ends),
        (Some(starts), None) => {
            let (m, y) = (lone(right)?, year(&starts)?);
            let ends = format!("{y}-{m:02}");
            let next = format!("{}-{m:02}", y + 1);
            let ends = if ends < starts { next } else { ends };
            (starts, ends)
        }
        (None, Some(ends)) => {
            let (m, y) = (lone(left)?, year(&ends)?);
            let starts = format!("{y}-{m:02}");
            let before = format!("{}-{m:02}", y - 1);
            (if starts > ends { before } else { starts }, ends)
        }
        (None, None) => return None,
    };
    (starts <= ends).then_some((starts, Some(ends)))
}

/// Dates that are all of `s`; a dash with nothing after it (`Sep 2025 –`) means "until now".
fn whole(s: &str) -> Option<Span> {
    span(s).or_else(|| {
        let open = s.trim_end().strip_suffix(RANGE_MARKS)?;
        written_month(open).map(|starts| (starts, Some("present".into())))
    })
}

/// Whether the text before a date goes on into it, so that the date is only a part of what the
/// line says: a day (`1 Sep 2025`, `30/06/2026`), a year, or a word such as "expected". Before one
/// month alone, also a range mark: it is the end of a range whose start couldn't be read. Before a
/// month in figures, also a word that is counted: "Semester 1/2026".
fn cut_short(before: &str, date: &str, alone: bool) -> bool {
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
    const COUNTED: [&str; 14] = [
        "semester",
        "sem",
        "term",
        "trimester",
        "quarter",
        "year",
        "batch",
        "level",
        "grade",
        "phase",
        "part",
        "class",
        "group",
        "score",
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
        || date.starts_with(|c: char| c.is_ascii_digit()) && COUNTED.contains(&word.as_str())
        || ["預計", "预计", "預期", "预期", "學期", "学期"]
            .iter()
            .any(|w| before.ends_with(w))
        || alone && (before.ends_with(RANGE_MARKS) || before.ends_with('至'))
}

/// What stands between a title and its dates.
fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(c, ',' | '|' | '·' | '(' | '（' | '[' | ':' | '：' | '，')
        || RANGE_MARKS.contains(&c)
}

/// Takes the dates out of a line: `Tutor, Sep 2025 – Jun 2026` is `Tutor` and the two months. They
/// may stand at its end, at its start, or between two separators. `None` when the line has no
/// clear month there (years alone stay in the title).
pub(super) fn dated(line: &str) -> Option<(String, Span)> {
    let line = line.trim_matches(|c: char| c.is_whitespace() || c == '|');
    let ended = line.strip_suffix(['.', '。']).unwrap_or(line);
    at_end(ended)
        .or_else(|| at_end(without_note(ended)?).filter(|(_, dates)| dates.1.is_some()))
        .or_else(|| between(line))
        .or_else(|| at_start(line))
}

/// `Tutor, Jan 2024 – May 2024 (5 months)` without the length at its end, or without "(expected)".
fn without_note(line: &str) -> Option<&str> {
    let (dates, note) = match line.strip_suffix(')') {
        Some(l) => l.rsplit_once('(')?,
        None => line.rsplit_once('·')?,
    };
    let notes = [
        "month",
        "months",
        "mo",
        "mos",
        "year",
        "years",
        "yr",
        "yrs",
        "expected",
        "anticipated",
    ];
    let known = |w: &str| digits(w).is_some() || notes.contains(&w.to_lowercase().as_str());
    let mut words = note.split_whitespace().peekable();
    (words.peek().is_some() && words.all(known)).then(|| dates.trim_end())
}

fn at_end(line: &str) -> Option<(String, Span)> {
    let bare = line.strip_suffix([')', '）', ']']).unwrap_or(line);
    let mut before = ' ';
    for (i, c) in bare.char_indices() {
        let starts_word = !before.is_ascii_alphanumeric() && !c.is_whitespace();
        before = c;
        if !starts_word {
            continue;
        }
        if let Some(dates) = whole(&bare[i..]) {
            if cut_short(&bare[..i], &bare[i..], dates.1.is_none()) {
                return None;
            }
            let title = bare[..i].trim_end_matches(is_separator);
            // a bracket that didn't close the dates belongs to the title
            if bare.len() != line.len() && !bare[title.len()..i].contains(['(', '（', '[']) {
                return None;
            }
            return Some((title.to_owned(), dates));
        }
    }
    None
}

/// `Tutor, Jan 2024 – May 2024, Bright Centre`: the part between two separators that is dates and
/// nothing else.
fn between(line: &str) -> Option<(String, Span)> {
    let mut start = 0;
    let cuts = line.char_indices().filter(|(i, c)| {
        matches!(c, '\t' | '|' | ',' | '，' | ':' | '：' | '\u{3000}')
            || line[*i..].starts_with("  ")
    });
    let cuts = cuts.map(|(i, c)| (i, i + c.len_utf8()));
    for (cut, next) in cuts.chain([(line.len(), line.len())]) {
        let part = line[start..cut].trim();
        let inner = [('(', ')'), ('（', '）'), ('[', ']')]
            .into_iter()
            .find_map(|(open, close)| part.strip_prefix(open)?.strip_suffix(close));
        let part = inner.unwrap_or(part);
        if let Some(dates) = whole(part)
            && !cut_short(&line[..start], part, dates.1.is_none())
        {
            let title = line[..start].trim_end_matches(is_separator);
            let rest = line[cut..].trim_start_matches(is_separator);
            let comma = if title.is_empty() || rest.is_empty() {
                ""
            } else {
                ", "
            };
            return Some((format!("{title}{comma}{rest}"), dates));
        }
        start = next;
    }
    None
}

/// `Sep 2025 – Jun 2026 Tutor`: only a range, since "May 2025 report" is a title.
fn at_start(line: &str) -> Option<(String, Span)> {
    let cuts = line
        .char_indices()
        .take(60)
        .filter(|(_, c)| c.is_whitespace());
    let (at, dates) = cuts
        .filter_map(|(i, _)| Some((i, span(&line[..i])?)))
        .filter(|(_, dates)| dates.1.is_some())
        .last()?;
    let title = line[at..].trim_start_matches(is_separator);
    // "Jun 2026 – Jan" with a year after it is only a part of what the line says
    (!title.is_empty() && !title.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| (title.to_owned(), dates))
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
    fn dates_anywhere_in_a_line() {
        let t = |s: &str| dated(s).map(|(t, (a, b))| format!("{t}|{a}|{}", b.unwrap_or_default()));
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
        for mark in [
            "－", "～", "−", "‐", "‑", "〜", "→", "--", "to", "until", "till", "through", "/",
        ] {
            is(
                &format!("Tutor, Jun 2025 {mark} Aug 2025"),
                "Tutor|2025-06|2025-08",
            );
        }
        for end in [
            "– Ongoing",
            "to date",
            "till now",
            "–",
            "– Present.",
            "– Present (3 months)",
            "– Present · 3 mos",
            "– Present (expected)",
        ] {
            is(&format!("Tutor, Jun 2025 {end}"), "Tutor|2025-06|present");
        }
        is("實習 2025年6月至8月", "實習|2025-06|2025-08");
        is("實習 2025年6月 – 迄今", "實習|2025-06|present");
        is("Intern, Dec 2025 – Feb", "Intern|2025-12|2026-02");
        is(
            "Tutor, Jan 2024 – May 2024, HKU",
            "Tutor, HKU|2024-01|2024-05",
        );
        is(
            "| Tutor | Jan 2024 – May 2024 | HKU |",
            "Tutor, HKU|2024-01|2024-05",
        );
        is(
            "Jan 2024 – May 2024: Tutor, HKU",
            "Tutor, HKU|2024-01|2024-05",
        );
        is(
            "Sep 2025 – Jun 2026  Tutor, HKU",
            "Tutor, HKU|2025-09|2026-06",
        );
        is(
            "August 2002 – Present European manager",
            "European manager|2002-08|present",
        );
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
            // a number that counts something else is no month
            "Semester 1, 2026",
            "Semester 1/2026",
            "Batch 3-2024",
            "IELTS 8 2024",
            "Piano Grade 8, 2022",
            "May 2025 report on beams",
            "Sep 2025 – European project",
        ] {
            assert_eq!(t(s), None, "{s}");
        }
    }
}
