//! The data file: `cv-data.tex` calling the contract's macros, or `cv.json` for Typst.

use std::fmt::Write;

use serde_json::{Value, json};

use super::Document;
use crate::cv::months::month_year;
use crate::cv::{Entry, EntryLink};
use crate::latex::escape;
use crate::links::with_scheme;

/// The letter's text to start from; `comment` starts a comment in this format.
pub fn body(comment: &str, chinese: bool) -> String {
    let (greeting, note, here, close) = if chinese {
        (
            "敬啟者：",
            "在這裡寫你的信。Bagel 只建立這個檔案一次，以後不會再改動。",
            "在這裡寫你的信。",
            "此致",
        )
    } else {
        (
            "Dear Sir or Madam,",
            "Write your letter here. Bagel created this file once and never writes to it again.",
            "Write your letter here.",
            "Yours faithfully,",
        )
    };
    format!("{greeting}\n\n{comment} {note}\n{here}\n\n{close}\n")
}

/// `2026年9月 – 至今`.
fn chinese_dates(e: &Entry) -> Option<String> {
    let month = |d: &str| {
        let (y, m) = d.split_once('-')?;
        Some(format!("{y}年{}月", m.parse::<u32>().ok()?))
    };
    let from = month(e.starts.as_deref()?)?;
    let end = match e.ends.as_deref() {
        Some("present") => Some("至今".to_owned()),
        Some(end) => month(end),
        None => None,
    };
    Some(match end {
        Some(end) => format!("{from} – {end}"),
        None => from,
    })
}

/// Text after `\item` or `\\`, which would read a leading `[` (or `*` after `\\`) as their own.
fn guarded(s: &str) -> String {
    let text = escape(s);
    if text.trim_start().starts_with(['[', '*']) {
        format!("{{}}{text}")
    } else {
        text
    }
}

/// A URL inside `\href`'s argument: only the characters TeX itself would misread.
fn escape_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            // an address has no such characters: they are written as numbers there
            '{' => out.push_str(r"\%7B"),
            '}' => out.push_str(r"\%7D"),
            '\\' => out.push_str(r"\%5C"),
            '%' | '#' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {}
            _ => out.push(c),
        }
    }
    out
}

/// Whether the plain LaTeX style's fonts, Latin Modern and a Chinese one, have this character.
fn latex_prints(c: char) -> bool {
    matches!(c,
        '\0'..='\u{24f}'
        | '\u{300}'..='\u{332}'
        | '\u{391}'..='\u{3a9}'
        | '\u{1e00}'..='\u{1eff}'
        | '\u{2010}'..='\u{2011}' | '–' | '—' | '‘'..='‚' | '“'..='„' | '†'..='•' | '…' | '‰' | '‹' | '›'
        | '€' | '℃' | '№' | '™' | '←'..='↓' | '−' | '√' | '∞'
        // Chinese and Japanese
        | '\u{2e80}'..='\u{312f}'
        | '\u{31a0}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}')
}

/// The letters and symbols the plain LaTeX style would leave out without a word: Korean, Cyrillic,
/// Arabic, ✓. Each once, the first few.
pub fn missing_letters(doc: &Document) -> String {
    let mut out = String::new();
    for c in latex(doc, None).chars() {
        if !latex_prints(c) && !out.contains(c) && out.chars().count() < 6 {
            out.push(c);
        }
    }
    out
}

fn latex_links(links: &[EntryLink]) -> String {
    links
        .iter()
        .map(|l| {
            format!(
                r"\href{{{}}}{{{}}}",
                escape_url(&with_scheme(&l.url).unwrap_or_default()),
                escape(&l.label)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `\daterange{Sep}{2026}{Present}`, `\daterange{Sep}{2025}{\monthyear{Aug}{2026}}`, or
/// `\monthyear{Mar}{2026}` for a single month.
/// In Chinese the finished text: the styles' macros put the month before the year.
fn latex_dates(e: &Entry, chinese: bool) -> String {
    if chinese {
        return chinese_dates(e).unwrap_or_default();
    }
    let Some((m, y)) = e.starts.as_deref().and_then(month_year) else {
        return String::new();
    };
    match e.ends.as_deref() {
        Some("present") => format!(r"\daterange{{{m}}}{{{y}}}{{Present}}"),
        Some(end) => match month_year(end) {
            Some((em, ey)) => format!(r"\daterange{{{m}}}{{{y}}}{{\monthyear{{{em}}}{{{ey}}}}}"),
            None => format!(r"\monthyear{{{m}}}{{{y}}}"),
        },
        None => format!(r"\monthyear{{{m}}}{{{y}}}"),
    }
}

fn latex_when(e: &Entry, chinese: bool) -> String {
    if e.links.is_empty() {
        latex_dates(e, chinese)
    } else {
        latex_links(&e.links)
    }
}

fn latex_column(doc: &Document, side: bool) -> String {
    let mut out = String::new();
    for s in doc.sections.iter().filter(|s| s.section.side == side) {
        let _ = write!(out, "\n  \\cvsection{{{}}}", escape(&s.section.title));
        for (e, earlier) in &s.records {
            let _ = write!(
                out,
                "\n  \\entry{{{}}}{{{}}}{{{}}}",
                escape(&e.title),
                latex_when(e, doc.chinese),
                escape(e.place.as_deref().unwrap_or_default())
            );
            if e.bullets.is_empty() && earlier.is_empty() {
                continue;
            }
            out.push_str("\n  \\begin{itemize}");
            for b in &e.bullets {
                let _ = write!(out, "\n    \\item {}", guarded(b));
            }
            for r in earlier {
                let _ = write!(
                    out,
                    "\n    \\role{{{}}}{{{}}}",
                    escape(&r.title),
                    latex_when(r, doc.chinese)
                );
                for b in &r.bullets {
                    let _ = write!(out, "\n    \\item {}", guarded(b));
                }
            }
            out.push_str("\n  \\end{itemize}");
        }
        for k in &s.skills {
            let _ = match k.rating {
                Some(r) => {
                    let _ = write!(out, "\n  \\skill{{{}}}{{{r}}}", escape(&k.name));
                    k.note
                        .as_deref()
                        .map_or(Ok(()), |n| write!(out, "\n  \\skillnote{{{}}}", escape(n)))
                }
                None => write!(
                    out,
                    "\n  \\cvlanguage{{{}}}{{{}}}",
                    escape(&k.name),
                    escape(k.note.as_deref().unwrap_or_default())
                ),
            };
        }
    }
    out
}

/// A macro body that starts on the next line: `%` ends the first line, unless the body is empty
/// (a lone `%` would comment out the closing brace).
fn block(items: &str) -> String {
    if items.is_empty() {
        String::new()
    } else {
        format!("%{items}")
    }
}

fn command(out: &mut String, name: &str, body: &str) {
    let _ = writeln!(out, "\\newcommand{{\\{name}}}{{{body}}}");
}

/// `cv-data.tex`. Every macro is always defined, so a style compiles with any of them empty;
/// `\cvphoto` is defined only when there is a photo (test it with `\ifdefined`). `photo_sha` marks
/// the photo file as Bagel's own copy.
pub fn latex(doc: &Document, photo_sha: Option<&str>) -> String {
    let p = &doc.profile;
    let mut out = String::from(
        "% cv-data.tex: written by Bagel on every export. Edit the template, not this file.\n",
    );
    command(&mut out, "cvname", &escape(&p.name));
    command(
        &mut out,
        "cvnamealt",
        &escape(p.name_alt.as_deref().unwrap_or_default()),
    );
    command(
        &mut out,
        "cvheadline",
        &escape(p.headline.as_deref().unwrap_or_default()),
    );
    command(
        &mut out,
        "cvsummary",
        &escape(p.summary.as_deref().unwrap_or_default()),
    );
    if let Some(photo) = &doc.photo {
        command(&mut out, "cvphoto", photo);
    }
    if let Some(sha) = photo_sha {
        let _ = writeln!(out, "% Bagel's copy of the photo: {sha}");
    }
    // styles copied before skill notes were printed don't define it; they go on compiling
    if doc
        .sections
        .iter()
        .flat_map(|s| &s.skills)
        .any(|k| k.rating.is_some() && k.note.is_some())
    {
        out.push_str("\\providecommand{\\skillnote}[1]{}\n");
    }
    let contacts: Vec<String> = doc
        .contacts
        .iter()
        .map(|c| {
            format!(
                "\n  \\contact{{{}}}{{{}}}{{{}}}",
                c.kind,
                escape(&c.label),
                escape_url(&c.href())
            )
        })
        .collect();
    command(&mut out, "cvcontacts", &block(&contacts.join("%")));
    command(&mut out, "cvmain", &block(&latex_column(doc, false)));
    command(&mut out, "cvside", &block(&latex_column(doc, true)));
    let letter = doc.letter.as_ref();
    let recipient = letter.map_or_else(String::new, |l| {
        l.recipient
            .iter()
            .map(|r| guarded(r))
            .collect::<Vec<_>>()
            .join(r"\\")
    });
    command(&mut out, "letterrecipient", &recipient);
    command(
        &mut out,
        "letterdate",
        &letter.map_or_else(String::new, |l| escape(&l.date)),
    );
    command(
        &mut out,
        "lettersubject",
        &letter.map_or_else(String::new, |l| escape(&l.subject)),
    );
    out
}

fn json_dates(e: &Entry, chinese: bool) -> Value {
    if chinese {
        return chinese_dates(e).map_or(Value::Null, Value::String);
    }
    let Some((m, y)) = e.starts.as_deref().and_then(month_year) else {
        return Value::Null;
    };
    let end = match e.ends.as_deref() {
        Some("present") => Some("Present".to_owned()),
        Some(end) => month_year(end).map(|(m, y)| format!("{m} {y}")),
        None => None,
    };
    Value::String(match end {
        Some(end) => format!("{m} {y} – {end}"),
        None => format!("{m} {y}"),
    })
}

fn json_entry(e: &Entry, chinese: bool) -> Value {
    json!({
        "title": e.title,
        "place": e.place,
        "starts": e.starts,
        "ends": e.ends,
        "dates": json_dates(e, chinese),
        "links": e.links.iter().map(|l| json!({"label": l.label, "url": with_scheme(&l.url)})).collect::<Vec<_>>(),
        "lines": e.bullets,
    })
}

/// `cv.json`: the same content for a Typst style. JSON needs no escaping.
pub fn json(doc: &Document, photo_sha: Option<&str>) -> String {
    let column = |side: bool| -> Vec<Value> {
        doc.sections
            .iter()
            .filter(|s| s.section.side == side)
            .map(|s| {
                json!({
                    "title": s.section.title,
                    "kind": s.section.kind,
                    "entries": s.records.iter().map(|(e, earlier)| {
                        let mut v = json_entry(e, doc.chinese);
                        v["roles"] = earlier.iter().map(|r| json_entry(r, doc.chinese)).collect();
                        v
                    }).collect::<Vec<_>>(),
                    "skills": s.skills.iter().map(|k| json!({
                        "name": k.name, "rating": k.rating, "note": k.note,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect()
    };
    let p = &doc.profile;
    let value = json!({
        "name": p.name,
        "name_alt": p.name_alt,
        "headline": p.headline,
        "summary": p.summary,
        "photo": doc.photo,
        "photo_sha256": photo_sha,
        "contacts": doc.contacts.iter().map(|c| json!({
            "kind": c.kind, "text": c.label, "url": c.href(),
        })).collect::<Vec<_>>(),
        "main": column(false),
        "side": column(true),
        "letter": doc.letter.as_ref().map(|l| json!({
            "recipient": l.recipient, "date": l.date, "subject": l.subject,
        })),
    });
    serde_json::to_string_pretty(&value).unwrap_or_default()
}
