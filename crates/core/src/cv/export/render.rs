//! The data file: `cv-data.tex` calling the contract's macros, or `cv.json` for Typst.

use std::fmt::Write;

use serde_json::{Value, json};

use super::Document;
use crate::cv::{Entry, EntryLink};
use crate::latex::escape;

pub const LATEX_BODY: &str = "Dear Sir or Madam,\n\n\
% Write your letter here. Bagel created this file once and never writes to it again.\n\
Write your letter here.\n\nYours faithfully,\n";
pub const TYPST_BODY: &str = "Dear Sir or Madam,\n\n\
// Write your letter here. Bagel created this file once and never writes to it again.\n\
Write your letter here.\n\nYours faithfully,\n";

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2026-09` → `("Sep", "2026")`.
fn month_year(s: &str) -> Option<(&'static str, &str)> {
    let month: usize = s.get(5..7)?.parse().ok()?;
    Some((MONTHS.get(month.checked_sub(1)?)?, s.get(..4)?))
}

/// A URL inside `\href`'s argument: only the characters TeX itself would misread.
fn escape_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '#' | '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn latex_links(links: &[EntryLink]) -> String {
    links
        .iter()
        .map(|l| format!(r"\href{{{}}}{{{}}}", escape_url(&l.url), escape(&l.label)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `\daterange{Sep}{2026}{Present}`, `\daterange{Sep}{2025}{\monthyear{Aug}{2026}}`, or
/// `\monthyear{Mar}{2026}` for a single month.
fn latex_dates(e: &Entry) -> String {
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

fn latex_when(e: &Entry) -> String {
    if e.links.is_empty() {
        latex_dates(e)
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
                latex_when(e),
                escape(e.place.as_deref().unwrap_or_default())
            );
            if e.bullets.is_empty() && earlier.is_empty() {
                continue;
            }
            out.push_str("\n  \\begin{itemize}");
            for b in &e.bullets {
                let _ = write!(out, "\n    \\item {}", escape(b));
            }
            for r in earlier {
                let _ = write!(
                    out,
                    "\n    \\role{{{}}}{{{}}}",
                    escape(&r.title),
                    latex_when(r)
                );
                for b in &r.bullets {
                    let _ = write!(out, "\n    \\item {}", escape(b));
                }
            }
            out.push_str("\n  \\end{itemize}");
        }
        for k in &s.skills {
            let _ = match k.rating {
                Some(r) => write!(out, "\n  \\skill{{{}}}{{{r}}}", escape(&k.name)),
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
/// `\cvphoto` is defined only when there is a photo (test it with `\ifdefined`).
pub fn latex(doc: &Document) -> String {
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
            .map(|r| escape(r))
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

fn json_dates(e: &Entry) -> Value {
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

fn json_entry(e: &Entry) -> Value {
    json!({
        "title": e.title,
        "place": e.place,
        "starts": e.starts,
        "ends": e.ends,
        "dates": json_dates(e),
        "links": e.links.iter().map(|l| json!({"label": l.label, "url": l.url})).collect::<Vec<_>>(),
        "lines": e.bullets,
    })
}

/// `cv.json`: the same content for a Typst style. JSON needs no escaping.
pub fn json(doc: &Document) -> String {
    let column = |side: bool| -> Vec<Value> {
        doc.sections
            .iter()
            .filter(|s| s.section.side == side)
            .map(|s| {
                json!({
                    "title": s.section.title,
                    "kind": s.section.kind,
                    "entries": s.records.iter().map(|(e, earlier)| {
                        let mut v = json_entry(e);
                        v["roles"] = earlier.iter().map(json_entry).collect();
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
