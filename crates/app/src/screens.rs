//! The screens the shell shows. Each emits `Nav` to move or to report a change.

pub mod add_row;
pub mod application;
pub mod assessment;
pub mod course;
pub mod courses;
pub mod cv;
pub mod files;
pub mod import_folder;
mod left_at;
pub mod library;
mod more;
pub mod projects;
pub mod references;
pub mod settings;
pub mod setup;
pub mod today;

use bagel_core::dates::{self, Year};
use bagel_core::grades;
use chrono::{Datelike as _, NaiveDate, NaiveDateTime};
use gpui_kit::{Div, FontWeight, ParentElement as _, SharedString, Styled as _, div, px};

use crate::theme::BagelTheme;

/// A typed date, or `None` when left empty. `year` is for one typed without its year.
pub fn parse_date(s: &str, year: Year) -> bagel_core::Result<Option<NaiveDate>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    dates::parse_due_in(s, year).map(|d| NaiveDate::parse_from_str(&d[..10], "%Y-%m-%d").ok())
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

/// A term's first and last day as typed. Without a year the start is the nearest such day, so a term
/// that is running can be added, and the end is the next one after it.
pub fn term_dates(
    starts: &str,
    ends: &str,
) -> bagel_core::Result<(Option<NaiveDate>, Option<NaiveDate>)> {
    let from = parse_date(starts, Year::nearest())?;
    let to = parse_date(ends, from.map_or_else(Year::nearest, Year::Next))?;
    Ok((from, to))
}

/// A term as typed in `[name, starts, ends, exams from, exams to]`: both exam dates or neither.
pub fn term_input(year: &str, v: &[String]) -> bagel_core::Result<bagel_core::courses::TermInput> {
    let field = |i: usize| v.get(i).map_or("", String::as_str);
    let name = field(0).trim();
    let (starts, ends) = term_dates(field(1), field(2))?;
    let inside = match (starts.or(ends), ends.or(starts)) {
        (Some(from), Some(to)) => Year::Around(from, to),
        _ => Year::nearest(),
    };
    let exams = match (parse_date(field(3), inside)?, parse_date(field(4), inside)?) {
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
        starts,
        ends,
        exams,
    })
}

/// "Wed 9 Dec", and the year when it isn't this one.
pub fn short_date(d: NaiveDate) -> String {
    format!("{} {}", d.format("%a"), day_month(d))
}

/// "Wed 9 Dec", with the time when it isn't the end of the day: "Wed 9 Dec 17:00".
pub fn due_text(d: NaiveDateTime) -> String {
    format!("{}{}", short_date(d.date()), at_time(d))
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

/// "5 h" or "40 min" on the day itself, else "Tomorrow" or "3 days".
pub fn days_left(due: NaiveDateTime, now: NaiveDateTime) -> String {
    match (due.date() - now.date()).num_days() {
        0 => match (due - now).num_minutes().max(1) {
            m @ ..60 => format!("{m} min"),
            m => format!("{} h", m / 60),
        },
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

/// A mark that is needed: up to the next tenth, so that reaching it is enough.
pub fn needed_percent(v: f64) -> String {
    percent((v * 10.0 - 1e-6).ceil() / 10.0)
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
    fn a_term_typed_without_years_is_the_nearest() {
        let today = chrono::Local::now().date_naive();
        let day = |back: i64| today - chrono::Duration::days(back);
        let typed = |d: NaiveDate| d.format("%-d %b").to_string();
        // a term that is running, then one that ended last week, and one still to come
        for (from, to) in [(100, -20), (120, 7), (-30, -150)] {
            let v = ["Term 1".into(), typed(day(from)), typed(day(to))];
            let exams = [typed(day(to + 14)), typed(day(to + 1))];
            let t = term_input("Year 1", &[v.as_slice(), &exams].concat()).unwrap();
            assert_eq!((t.starts, t.ends), (Some(day(from)), Some(day(to))));
            assert_eq!(t.exams, Some((day(to + 14), day(to + 1))));
        }
    }

    #[test]
    fn labels() {
        let d = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
        assert_eq!(
            days_left(d("2026-12-09T23:59"), d("2026-12-08T10:00")),
            "Tomorrow"
        );
        assert_eq!(
            days_left(d("2026-12-11T09:00"), d("2026-12-08T10:00")),
            "3 days"
        );
        for (now, left) in [("09:00", "14 h"), ("23:19", "40 min"), ("23:59", "1 min")] {
            let now = d(&format!("2026-12-09T{now}"));
            assert_eq!(days_left(d("2026-12-09T23:59"), now), left);
        }
        let this = chrono::Local::now().date_naive();
        assert_eq!(day_month(this), this.format("%-d %b").to_string());
        assert_eq!(short_date(d("2020-12-09T23:59").date()), "Wed 9 Dec 2020");
        assert_eq!(due_text(d("2020-12-09T23:59")), "Wed 9 Dec 2020");
        assert_eq!(due_text(d("2020-12-09T17:00")), "Wed 9 Dec 2020 17:00");
        // this year goes without saying
        let five = this.and_hms_opt(17, 0, 0).unwrap();
        assert_eq!(due_text(five), this.format("%a %-d %b 17:00").to_string());
        assert_eq!(percent(75.66), "75.7%");
        assert_eq!(percent(74.0), "74%");
        assert_eq!(
            [82.31, 82.3, 99.97, 74.0].map(needed_percent),
            ["82.4%", "82.3%", "100%", "74%"]
        );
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
