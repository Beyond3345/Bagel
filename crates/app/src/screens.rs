//! The screens the shell shows. Each emits `Nav` to move or to report a change.

pub mod application;
pub mod assessment;
pub mod course;
pub mod courses;
pub mod cv;
pub mod files;
pub mod library;
pub mod references;
pub mod settings;
pub mod setup;
pub mod today;

use chrono::{NaiveDate, NaiveDateTime};
use gpui_kit::{Div, FontWeight, ParentElement as _, SharedString, Styled as _, div, px};

use crate::theme::BagelTheme;

/// "Wed 9 Dec"
pub fn short_date(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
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
        assert_eq!(short_date(d("2026-12-09T23:59").date()), "Wed 9 Dec");
        assert_eq!(percent(75.66), "75.7%");
        assert_eq!(percent(74.0), "74%");
    }
}
