//! The screens the shell shows. Each emits `Nav` to move or to report a change.

pub mod application;
pub mod assessment;
pub mod course;
pub mod courses;
pub mod cv;
pub mod files;
pub mod import_folder;
pub mod library;
pub mod projects;
pub mod references;
pub mod settings;
pub mod setup;
pub mod today;

use bagel_core::grades;
use chrono::{Datelike as _, NaiveDate, NaiveDateTime};
use gpui_kit::{Div, FontWeight, ParentElement as _, SharedString, Styled as _, div, px};

use crate::theme::BagelTheme;

/// A typed `YYYY-MM-DD`, or `None` when left empty.
pub fn parse_date(s: &str) -> bagel_core::Result<Option<NaiveDate>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    bagel_core::dates::parse_due(s).map(|d| NaiveDate::parse_from_str(&d[..10], "%Y-%m-%d").ok())
}

/// A term as the forms show it: year, name, start, end, and the exam period's two dates.
pub fn term_texts(t: &bagel_core::courses::Term) -> [String; 6] {
    let day = |d: Option<chrono::NaiveDate>| d.map_or_default(|d| d.format("%Y-%m-%d").to_string());
    [
        t.year.clone(),
        t.name.clone(),
        day(t.starts),
        day(t.ends),
        day(t.exams.map(|e| e.0)),
        day(t.exams.map(|e| e.1)),
    ]
}

/// A term as typed in `[name, starts, ends, exams from, exams to]`: both exam dates or neither.
pub fn term_input(year: &str, v: &[String]) -> bagel_core::Result<bagel_core::courses::TermInput> {
    let field = |i: usize| v.get(i).map_or("", String::as_str);
    let name = field(0).trim();
    let exams = match (parse_date(field(3))?, parse_date(field(4))?) {
        (Some(a), Some(b)) => Some((a, b)),
        (None, None) => None,
        _ => {
            return Err(bagel_core::Error::Rule(format!(
                "Give both exam dates for {name}, or leave both empty."
            )));
        }
    };
    Ok(bagel_core::courses::TermInput {
        year: year.into(),
        name: name.into(),
        starts: parse_date(field(1))?,
        ends: parse_date(field(2))?,
        exams,
    })
}

/// "Wed 9 Dec", and the year when it isn't this one.
pub fn short_date(d: NaiveDate) -> String {
    format!("{} {}", d.format("%a"), day_month(d))
}

/// "9 Dec", and the year when it isn't this one.
pub fn day_month(d: NaiveDate) -> String {
    let this = chrono::Local::now().year();
    let form = if d.year() == this {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    d.format(form).to_string()
}

/// " 12:00" after a deadline's day; nothing when it is the end of the day.
pub fn at_time(due: NaiveDateTime) -> String {
    let time = due.format(" %H:%M").to_string();
    if time == " 23:59" {
        String::new()
    } else {
        time
    }
}

/// "Tomorrow", "3 days", "Today", or "5 h" when due within the day.
pub fn days_left(due: NaiveDateTime, now: NaiveDateTime) -> String {
    match (due.date() - now.date()).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        n => format!("{n} days"),
    }
}

/// A screen's heading row: title, muted detail, then whatever the caller adds on the right.
pub fn heading(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    t: &BagelTheme,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(t.mute)
                .child(detail.into()),
        )
        .child(div().flex_grow(1.))
}

/// The screen's padded column (`.main`).
pub fn main_column() -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(px(14.))
        .px(px(20.))
        .py(px(18.))
}

/// A course's final grade in words: "final B+", or how a course without a grade ended.
pub fn final_words(grade: &str) -> String {
    match grade {
        grades::PASS => "passed".into(),
        grades::FAIL => "failed".into(),
        grades::WITHDRAWN => "withdrawn".into(),
        _ => format!("final {grade}"),
    }
}

/// "1 record", "3 records".
pub fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// "1 credit", "3 credits", "7.5 credits".
pub fn credits(n: f64) -> String {
    format!(
        "{n} credit{}",
        if (n - 1.0).abs() < 1e-9 { "" } else { "s" }
    )
}

/// "75.7%" or "74%".
pub fn percent(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if (r - r.round()).abs() < 1e-9 {
        format!("{r:.0}%")
    } else {
        format!("{r:.1}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let d = |s| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
        assert_eq!(
            days_left(d("2026-12-09T23:59"), d("2026-12-08T10:00")),
            "Tomorrow"
        );
        assert_eq!(
            days_left(d("2026-12-11T09:00"), d("2026-12-08T10:00")),
            "3 days"
        );
        let this = chrono::Local::now().date_naive();
        assert_eq!(day_month(this), this.format("%-d %b").to_string());
        assert_eq!(short_date(d("2020-12-09T23:59").date()), "Wed 9 Dec 2020");
        assert_eq!(percent(75.66), "75.7%");
        assert_eq!(percent(74.0), "74%");
        assert_eq!(
            [0, 1, 2].map(|n| count(n, "course")),
            ["0 courses", "1 course", "2 courses"]
        );
        assert_eq!(
            [1.0, 1.5, 3.0].map(credits),
            ["1 credit", "1.5 credits", "3 credits"]
        );
        assert_eq!(final_words("B+"), "final B+");
        assert_eq!(final_words(grades::PASS), "passed");
    }
}
