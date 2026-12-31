//! A compact `chrono::NaiveDate` month-grid calendar picker for due dates.

use std::rc::Rc;

use bagel_core::courses;
use bagel_core::rusqlite::Connection;
use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnchoredPositionMode, App, Bounds, BoxShadow, ClickEvent, Div, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, RenderOnce, Role,
    Stateful, StatefulInteractiveElement as _, Styled as _, Window, anchored, deferred, div, point,
    px, size,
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
    /// The day the arrow keys are on; its month shows.
    at: NaiveDate,
    /// The keyboard has moved it, so it is marked.
    keys: bool,
}

/// Where a calendar goes: another month by its buttons, or as far as a key takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Go {
    Months(i32),
    Key { months: i32, days: i64 },
}

/// What a key does in the days: arrows a day or a week, Page Up and Down a month.
fn key(name: &str) -> Option<Go> {
    let (months, days) = match name {
        "left" => (0, -1),
        "right" => (0, 1),
        "up" => (0, -7),
        "down" => (0, 7),
        "pageup" => (-1, 0),
        "pagedown" => (1, 0),
        _ => return None,
    };
    Some(Go::Key { months, days })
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
            at: base,
            keys: false,
        }
    }

    #[cfg(test)]
    pub fn month(self) -> NaiveDate {
        self.at.with_day(1).unwrap()
    }

    pub fn shift(&mut self, go: Go) {
        let (months, days) = match go {
            Go::Months(n) => (n, 0),
            Go::Key { months, days } => {
                self.keys = true;
                (months, days)
            }
        };
        let by = chrono::Months::new(months.unsigned_abs());
        // 31 January and a month is 28 February
        let month = if months < 0 {
            self.at.checked_sub_months(by)
        } else {
            self.at.checked_add_months(by)
        };
        let to = month.and_then(|d| d.checked_add_signed(chrono::Duration::days(days)));
        self.at = to.unwrap_or(self.at);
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

/// The days, which take the keyboard as the calendar opens: it is drawn over the page, so Tab
/// would come to it after everything else.
#[derive(IntoElement)]
struct Days(&'static str, Stateful<Div>);

impl RenderOnce for Days {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state((self.0, 1000_u64), cx, |window, cx| {
            let focus = cx.focus_handle().tab_index(0).tab_stop(true);
            focus.focus(window, cx);
            focus
        });
        self.1.track_focus(focus.read(cx))
    }
}

/// The month's name between its two buttons, and Today.
fn header(
    id_prefix: &'static str,
    at: NaiveDate,
    t: &BagelTheme,
    on_shift: impl Fn(Go, &mut Window, &mut App) + 'static + Clone,
    on_pick: impl Fn(NaiveDate, &mut Window, &mut App) + 'static,
) -> Div {
    let today = Local::now().date_naive();
    let prev = on_shift.clone();
    let next = on_shift;
    let pick_today = on_pick;
    let month_label = format!(
        "{} {}",
        MONTHS[usize::try_from(at.month() - 1).unwrap_or(0)],
        at.year()
    );

    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(
            ui::ghost((id_prefix, 1001_u64), None, "‹", t)
                .px(px(7.))
                .on_click(move |_, w, cx| prev(Go::Months(-1), w, cx)),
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
                .on_click(move |_, w, cx| next(Go::Months(1), w, cx)),
        )
        .child(
            ui::ghost((id_prefix, 1003_u64), None, "Today", t)
                .px(px(7.))
                .on_click(move |_, w, cx| pick_today(today, w, cx)),
        )
}

/// Renders a compact month calendar card.
pub fn view(
    id_prefix: &'static str,
    state: CalendarState,
    selected: Option<NaiveDate>,
    t: &BagelTheme,
    on_shift: impl Fn(Go, &mut Window, &mut App) + 'static + Clone,
    on_pick: impl Fn(NaiveDate, &mut Window, &mut App) + 'static + Clone,
) -> Div {
    let today = Local::now().date_naive();
    let (blue, blue_fill) = t.hue(Hue::Blue);
    let (at, year, month) = (state.at, state.at.year(), state.at.month());
    let first = at.with_day(1).unwrap_or(at);
    let offset = first.weekday().num_days_from_monday();
    let total_days = days_in_month(year, month);

    let header = header(id_prefix, at, t, on_shift.clone(), on_pick.clone());
    let choose = on_pick.clone();

    let weekday_row = div().flex().gap(px(2.)).children(WEEKDAYS.iter().map(|d| {
        div()
            .w(px(30.))
            .text_center()
            .text_size(px(11.))
            .text_color(t.faint)
            .child(*d)
    }));

    // one Tab stop for all days
    let name = format!("{}, arrow keys move", at.format("%-d %B %Y"));
    let mut weeks = ui::control(div().id((id_prefix, 1000_u64)), Role::Grid, name, t)
        .rounded(px(6.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_key_down(move |e, w, cx| {
            let stroke = &e.keystroke;
            if stroke.modifiers.modified() {
                return;
            }
            if let Some(go) = key(&stroke.key) {
                on_shift(go, w, cx);
            } else if matches!(stroke.key.as_str(), "enter" | "space") {
                choose(at, w, cx);
            } else {
                return;
            }
            cx.stop_propagation();
        });
    let ring = BoxShadow::new(px(0.), px(0.), t.accent)
        .spread_radius(px(1.5))
        .inset();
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
            let Some(date) = NaiveDate::from_ymd_opt(year, month, day) else {
                continue;
            };
            let is_selected = selected == Some(date);
            let is_today = date == today;
            let is_at = state.keys && date == at;
            let name = date.format("%-d %B %Y").to_string();
            let pick = on_pick.clone();
            row = row.child(
                div()
                    .id((id_prefix, u64::from(day)))
                    .debug_selector(|| name.clone())
                    .role(Role::GridCell)
                    .aria_label(name)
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
                    .when(is_at, |d| d.shadow(vec![ring.clone()]))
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
        .child(Days(id_prefix, weeks))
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
            (c.at.year(), c.at.month())
        };
        assert_eq!(opens("2 Oct"), (2020, 10));
        assert_eq!(courses::due_day(&conn, id, "2 Oct"), day(10, 2));
        assert_eq!(opens("2021-03-04"), (2021, 3));
        assert_eq!(opens(""), (2020, 12), "the term is over");
    }

    #[test]
    fn keys_move_by_day_week_and_month() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let mut c = CalendarState {
            at: day(2026, 12, 31),
            keys: false,
        };
        for (name, to) in [
            ("right", day(2027, 1, 1)),
            ("up", day(2026, 12, 25)),
            ("down", day(2027, 1, 1)),
            ("left", day(2026, 12, 31)),
            ("pagedown", day(2027, 1, 31)),
            ("pagedown", day(2027, 2, 28)),
            ("pageup", day(2027, 1, 28)),
        ] {
            c.shift(key(name).unwrap());
            assert_eq!(c.at, to, "{name}");
        }
        assert!(key("a").is_none());
    }
}
