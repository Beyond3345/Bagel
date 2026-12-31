//! A compact `chrono::NaiveDate` month-grid calendar picker for due dates.

use std::rc::Rc;

use bagel_core::courses;
use bagel_core::rusqlite::Connection;
use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnchoredPositionMode, App, Bounds, ClickEvent, Div, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, anchored, deferred, div, point, px, size,
};

use crate::theme::{BagelTheme, Hue};
use crate::ui;

const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Clone, Copy, Debug)]
pub struct CalendarState {
    pub year: i32,
    pub month: u32,
}

impl CalendarState {
    /// Opens on the month of the day typed in a course's form; without one, on today's, or on
    /// the course's term when that is over or still to come.
    pub fn for_due(conn: &Connection, course_id: i64, text: &str) -> Self {
        let base = courses::due_day(conn, course_id, text).unwrap_or_else(|| {
            let today = Local::now().date_naive();
            let term = courses::course(conn, course_id)
                .ok()
                .and_then(|c| c.term_id);
            let terms = courses::terms(conn).unwrap_or_default();
            let term = terms.into_iter().find(|t| Some(t.id) == term);
            let (starts, ends) = term.map_or((None, None), |t| (t.starts, t.ends));
            starts
                .filter(|s| today < *s)
                .or(ends.filter(|e| today > *e))
                .unwrap_or(today)
        });
        Self {
            year: base.year(),
            month: base.month(),
        }
    }

    pub fn shift(&mut self, delta: i32) {
        let total = self.year * 12 + i32::try_from(self.month - 1).unwrap_or(0) + delta;
        self.year = total.div_euclid(12);
        self.month = u32::try_from(total.rem_euclid(12)).unwrap_or(0) + 1;
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let Some(first) = NaiveDate::from_ymd_opt(year, month, 1) else {
        return 30;
    };
    let Some(next) = NaiveDate::from_ymd_opt(ny, nm, 1) else {
        return 30;
    };
    u32::try_from((next - first).num_days()).unwrap_or(30)
}

/// The button that opens and closes a calendar. The mouse acts as it goes down, before the open
/// popover hears the same press and closes; Return and Space arrive as a click.
pub fn button(
    id: &'static str,
    t: &BagelTheme,
    toggle: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let toggle = Rc::new(toggle);
    let press = toggle.clone();
    ui::icon_button(id, "cal", "Choose a date", t)
        .on_mouse_down(MouseButton::Left, move |_, w, cx| toggle(&(), w, cx))
        .on_click(move |e, w, cx| {
            if matches!(e, ClickEvent::Keyboard(_)) {
                press(&(), w, cx);
            }
        })
}

/// Floats a calendar under the 28 pt button it belongs to, over the page, so opening it never
/// pushes the form apart; it opens above when there is no room below. Put it in a `relative`
/// wrapper around its [`button`], which toggles from the state it was drawn with. A click anywhere
/// else closes it.
pub fn popover(cal: Div, on_close: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    // measured from the calendar's own place, which is right under the button
    let button = Bounds::new(point(px(0.), px(-28.)), size(px(28.), px(28.)));
    deferred(
        anchored()
            .position_mode(AnchoredPositionMode::Local)
            .attach(button, Anchor::BottomRight)
            .anchor(Anchor::TopRight)
            .offset(point(px(0.), px(4.)))
            .snap_to_window_with_margin(px(8.))
            .child(
                cal.occlude()
                    .on_mouse_down_out(move |_, w, cx| on_close(w, cx)),
            ),
    )
    .with_priority(1)
}

/// Renders a compact month calendar card.
pub fn view(
    id_prefix: &'static str,
    state: CalendarState,
    selected: Option<NaiveDate>,
    t: &BagelTheme,
    on_shift: impl Fn(i32, &mut Window, &mut App) + 'static + Clone,
    on_pick: impl Fn(NaiveDate, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let today = Local::now().date_naive();
    let (blue, blue_fill) = t.hue(Hue::Blue);
    let first = NaiveDate::from_ymd_opt(state.year, state.month, 1).unwrap_or(today);
    let offset = first.weekday().num_days_from_monday();
    let total_days = days_in_month(state.year, state.month);

    let prev = on_shift.clone();
    let next = on_shift;
    let pick_today = on_pick.clone();
    let month_label = format!(
        "{} {}",
        MONTHS[usize::try_from(state.month - 1).unwrap_or(0)],
        state.year
    );

    let header = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(
            ui::ghost((id_prefix, 1001_u64), None, "‹", t)
                .px(px(7.))
                .on_click(move |_, w, cx| prev(-1, w, cx)),
        )
        .child(
            div()
                .flex_grow(1.)
                .text_center()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(month_label),
        )
        .child(
            ui::ghost((id_prefix, 1002_u64), None, "›", t)
                .px(px(7.))
                .on_click(move |_, w, cx| next(1, w, cx)),
        )
        .child(
            ui::ghost((id_prefix, 1003_u64), None, "Today", t)
                .px(px(7.))
                .on_click(move |_, w, cx| pick_today(today, w, cx)),
        );

    let weekday_row = div().flex().gap(px(2.)).children(WEEKDAYS.iter().map(|d| {
        div()
            .w(px(30.))
            .text_center()
            .text_size(px(11.))
            .text_color(t.faint)
            .child(*d)
    }));

    let mut weeks = div().flex().flex_col().gap(px(2.));
    let cells = offset + total_days;
    let rows = cells.div_ceil(7);
    for r in 0..rows {
        let mut row = div().flex().gap(px(2.));
        for c in 0..7 {
            let idx = r * 7 + c;
            if idx < offset || idx >= offset + total_days {
                row = row.child(div().w(px(30.)).h(px(28.)));
                continue;
            }
            let day = idx - offset + 1;
            let Some(date) = NaiveDate::from_ymd_opt(state.year, state.month, day) else {
                continue;
            };
            let is_selected = selected == Some(date);
            let is_today = date == today;
            let pick = on_pick.clone();
            row = row.child(
                div()
                    .id((id_prefix, u64::from(day)))
                    .map(|d| ui::press(d, date.format("%-d %B %Y").to_string(), t))
                    .w(px(30.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .border_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(is_selected, |d| {
                        d.bg(blue_fill)
                            .border_color(blue)
                            .text_color(blue)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!is_selected && is_today, |d| {
                        d.border_color(t.line_strong)
                            .text_color(t.text)
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(|s| s.bg(t.subtle))
                    })
                    .when(!is_selected && !is_today, |d| {
                        d.border_color(gpui_kit::transparent_black())
                            .text_color(t.text)
                            .hover(|s| s.bg(t.subtle))
                    })
                    .child(day.to_string())
                    .on_click(move |_, w, cx| pick(date, w, cx)),
            );
        }
        weeks = weeks.child(row);
    }

    ui::panel(t)
        .w(px(244.))
        .p(px(10.))
        .gap(px(6.))
        .child(header)
        .child(weekday_row)
        .child(weeks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_the_day_typed_or_the_term() {
        let conn = bagel_core::db::open_in_memory().unwrap();
        let day = |m, d| NaiveDate::from_ymd_opt(2020, m, d);
        let term = courses::add_term(&conn, "Year 1", "Term 1", day(9, 1), day(12, 20)).unwrap();
        let input = courses::CourseInput {
            code: "AA100".into(),
            name: "Statics".into(),
            credits: 3.0,
            ..Default::default()
        };
        let id = courses::add_course(&conn, term, &input).unwrap();
        let opens = |text| {
            let c = CalendarState::for_due(&conn, id, text);
            (c.year, c.month)
        };
        assert_eq!(opens("2 Oct"), (2020, 10));
        assert_eq!(courses::due_day(&conn, id, "2 Oct"), day(10, 2));
        assert_eq!(opens("2021-03-04"), (2021, 3));
        assert_eq!(opens(""), (2020, 12), "the term is over");
    }
}
