//! A term's deadlines as a calendar file, for a phone's calendar. Each keeps its UID, so a file
//! saved later updates the same events.

use std::fmt::Write as _;

use chrono::{Days, Local, NaiveDateTime, TimeZone, Utc};
use rusqlite::Connection;

use crate::{Result, courses};

const DAY: &str = "%Y%m%d";

/// What is pending in the term and in the projects, and the exam period, as an .ics file; and how
/// many deadlines are in it.
pub fn export(conn: &Connection, term_id: i64, now: NaiveDateTime) -> Result<(String, usize)> {
    let stamp = utc(now);
    // a calendar keeps the event with the higher number
    let sequence = now.and_utc().timestamp() / 60;
    let mut out = String::new();
    let mut line = |text: &str| fold(&mut out, text);
    line("BEGIN:VCALENDAR");
    line("VERSION:2.0");
    line("PRODID:-//Bagel//Deadlines//EN");
    line("X-WR-CALNAME:Bagel");
    let mut n = 0;
    for a in courses::term_assessments(conn, term_id)? {
        let Some(due) = a.due_at().filter(|_| a.status == "pending") else {
            continue;
        };
        let course = courses::course(conn, a.course_id)?;
        let at = utc(due);
        n += 1;
        line("BEGIN:VEVENT");
        line(&format!("UID:{}", uid(a.id)));
        line(&format!("DTSTAMP:{stamp}"));
        line(&format!("SEQUENCE:{sequence}"));
        line(&format!("DTSTART:{at}"));
        line(&format!("DTEND:{at}"));
        line(&format!(
            "SUMMARY:{}",
            escape(&format!("{}: {}", course.short(), a.title))
        ));
        line("BEGIN:VALARM");
        line("ACTION:DISPLAY");
        line("DESCRIPTION:Due tomorrow");
        line("TRIGGER:-P1D");
        line("END:VALARM");
        line("END:VEVENT");
    }
    let term = courses::terms(conn)?.into_iter().find(|t| t.id == term_id);
    if let Some((from, to)) = term.and_then(|t| t.exams) {
        line("BEGIN:VEVENT");
        line(&format!("UID:bagel-exams-{term_id}@bagel"));
        line(&format!("DTSTAMP:{stamp}"));
        line(&format!("SEQUENCE:{sequence}"));
        line(&format!("DTSTART;VALUE=DATE:{}", from.format(DAY)));
        line(&format!(
            "DTEND;VALUE=DATE:{}",
            (to + Days::new(1)).format(DAY)
        ));
        line("SUMMARY:Exam period");
        line("END:VEVENT");
    }
    line("END:VCALENDAR");
    Ok((out, n))
}

fn uid(assessment: i64) -> String {
    format!("bagel-{assessment}@bagel")
}

/// The assessment an exported event stands for.
pub(super) fn from_uid(uid: &str) -> Option<i64> {
    let id = uid.strip_prefix("bagel-")?.strip_suffix("@bagel")?;
    id.parse().ok()
}

/// A time here as UTC, which a calendar shows right in any country.
fn utc(at: NaiveDateTime) -> String {
    let at = (Local.from_local_datetime(&at).earliest())
        .map_or(at, |t| t.with_timezone(&Utc).naive_utc());
    at.format("%Y%m%dT%H%M%SZ").to_string()
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\\' | ',' | ';' => out.extend(['\\', c]),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// One line, broken so that none is over 75 bytes, never inside a character.
fn fold(out: &mut String, text: &str) {
    let mut width = 0;
    for c in text.chars() {
        if width + c.len_utf8() > 74 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    let _ = write!(out, "\r\n");
}
