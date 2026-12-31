//! Today's smaller panels: the week ahead, today's classes, application deadlines and grades so far.

use bagel_core::rusqlite::Connection;
use bagel_core::settings;
use bagel_core::timetable::{self, Class};
use chrono::Duration;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, relative,
};

use super::{Today, days_left, percent, short_date};
use crate::assets;
use crate::screens::{at_time, files};
use crate::shell::{Nav, Route, Start, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, hue_of};

impl Today {
    /// Linked files worked on lately, newest first; a click opens one.
    pub(super) fn continue_working(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut p = ui::panel(t);
        let Some(working) = &self.working else {
            return p.child(ui::row(t, true).child(ui::muted("Reading your files…", t)));
        };
        if working.is_empty() {
            return p.child(ui::row(t, true).child(ui::muted(
                "Link a folder or file to an assessment and it shows here.",
                t,
            )));
        }
        let me = cx.entity();
        let n = working.len();
        for (i, work) in working.iter().enumerate() {
            let (link, (glyph, hue)) = (&work.link, work.glyph);
            let (k, fill) = t.hue(hue);
            let (path, missing, owner) = (
                link.path.clone(),
                link.missing,
                match link.owner {
                    bagel_core::links::Owner::Course(id) => Route::Course(id),
                    bagel_core::links::Owner::Assessment(id) => Route::Assessment(id),
                },
            );
            let spectrum = link.kind == "spectrum" || link.spectrum_id.is_some();
            let me = me.clone();
            p = p.child(
                div()
                    .id(("work", i))
                    .map(|d| ui::press(d, work.name.clone(), t))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .child(
                        ui::row(t, i + 1 == n)
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .bg(fill)
                                    .child(ui::ui_icon(glyph, 14., k)),
                            )
                            .child(ui::title_detail(work.name.clone(), work.detail(), t)),
                    )
                    .on_click(move |_, _, cx| {
                        if missing {
                            // where its row has Relink
                            me.update(cx, |_, cx| cx.emit(Nav::Go(owner)));
                        } else if spectrum {
                            let me = me.clone();
                            let say: files::Say = std::rc::Rc::new(move |text, cx| {
                                me.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
                            });
                            files::open_in_spectrum(path.clone(), say, cx);
                        } else {
                            files::open_path(&path, files::say_on(&me), cx);
                        }
                    }),
            );
        }
        p
    }

    /// Seven days side by side leave room for a word or two, so the course comes first.
    pub(super) fn week_strip(
        &self,
        narrow: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let today = self.now.date();
        div().flex().gap(px(6.)).children((0..7).map(|i| {
            let day = today + Duration::days(i);
            let mut cell = div()
                .flex_1()
                .min_w_0()
                .min_h(px(52.))
                .px(px(if narrow { 3. } else { 8. }))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .bg(t.panel)
                .border_1()
                .border_color(if i == 0 { t.accent } else { t.line })
                .rounded(px(9.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.mute)
                        .child(day.format("%a %-d").to_string()),
                );
            if i == 0 {
                cell = cell.child(ui::muted("Today", t));
            }
            for a in self
                .week
                .iter()
                .filter(|a| a.due_at().is_some_and(|d| d.date() == day))
            {
                let (code, _, hue) = self.identity(a.course_id);
                let id = a.id;
                let name = format!("{code} {}", a.title);
                let at = a.due_at().map_or_default(at_time);
                cell = cell.child(
                    div()
                        .id(("week", u64::try_from(id).unwrap_or_default()))
                        .map(|d| ui::press(d, name.clone(), t))
                        // 28 px to hit; with the gap, one pill's area ends where the next starts
                        .min_h(px(28.))
                        .my(px(-2.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .map(|d| ui::whole(d, format!("{name}{at}")))
                        .child(
                            ui::tag(name, Some(hue), t)
                                .max_w_full()
                                .overflow_hidden()
                                .when(narrow, |d| d.px(px(5.))),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(Nav::Go(Route::Assessment(id)));
                        })),
                );
            }
            cell
        }))
    }

    /// Says once that a lost computer takes the backups with it.
    pub(super) fn backup_line(t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        ui::panel(t).flex_none().child(
            ui::row(t, true)
                .child(ui::ui_icon("info", 15., t.faint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(ui::muted("Your backups are on this computer only.", t)),
                )
                .child(
                    ui::ghost("backup-folder", Some("folder"), "Choose a folder", t).on_click(
                        cx.listener(|_, _, _, cx| {
                            cx.emit(Nav::Start(Route::Settings, Start::BackUp));
                        }),
                    ),
                )
                .child(
                    ui::ghost("backup-close", None, "Not now", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            let r = settings::set(&db(cx), settings::BACKUP_LINE, Some("1"));
                            this.problem = r.err().map(Into::into);
                            this.backups_here = false;
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    pub(super) fn read_week_classes(&self, conn: &Connection) -> bagel_core::Result<Vec<Class>> {
        let today = self.now.date();
        timetable::classes_between(conn, today, today + Duration::days(6))
    }

    /// Today's classes or, unfolded, those of seven days; else when the next one is.
    pub(super) fn classes_part(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Div> {
        let week = self.week_classes.as_ref();
        if week.is_none() && self.classes.is_empty() && self.next_classes.is_empty() {
            return Vec::new();
        }
        let head = if week.is_some() {
            "Classes in the next 7 days"
        } else if self.classes.is_empty() {
            "Classes"
        } else {
            "Classes today"
        };
        let fold = if week.is_some() {
            "Only today"
        } else {
            "Next 7 days"
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(ui::label(head, t))
            .child(ui::ghost("class-week", None, fold, t).on_click(cx.listener(
                |this, _, _, cx| {
                    this.week_classes = if this.week_classes.is_some() {
                        None
                    } else {
                        match this.read_week_classes(&db(cx)) {
                            Ok(list) => Some(list),
                            Err(e) => {
                                this.problem = Some(e.into());
                                None
                            }
                        }
                    };
                    cx.notify();
                },
            )));
        let list = week.unwrap_or(&self.classes);
        let mut out = vec![head];
        if !list.is_empty() {
            out.push(self.classes(list, t, cx));
        }
        if week.is_none() {
            out.extend(self.next_class(t, cx));
        }
        out
    }

    /// Classes of one day or more: time, title and room, in the course's colour.
    fn classes(&self, list: &[Class], t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let n = list.len();
        let days = self.week_classes.is_some();
        ui::panel(t).children(list.iter().enumerate().map(|(i, c)| {
            let (_, icon, hue) = c.course_id.map_or_else(
                || (String::new(), "cal".to_owned(), Hue::Blue),
                |id| self.identity(id),
            );
            let badge = if c.course_id.is_some() {
                ui::badge(&icon, hue, 24., t)
            } else {
                ui::badge_at(assets::ui_icon("cal"), hue, 24., t)
            };
            let mut time = format!("{}–{}", c.starts.format("%H:%M"), c.ends.format("%H:%M"));
            if days {
                time = format!("{} {time}", c.starts.format("%a %-d"));
            }
            let past = c.ends < self.now;
            ui::row(t, i + 1 == n)
                .id(("class", i))
                .when(past, |r| r.opacity(0.55))
                .when_some(c.course_id, |r, id| {
                    ui::press(r, c.title.clone(), t)
                        .cursor_pointer()
                        .hover(|r| r.bg(t.subtle))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(Nav::Go(Route::Course(id)));
                        }))
                })
                .child(
                    div()
                        .w(px(if days { 128. } else { 84. }))
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(t.mute)
                        .child(time),
                )
                .child(badge)
                .child(ui::title_detail(
                    c.title.clone(),
                    c.location.clone().unwrap_or_default(),
                    t,
                ))
        }))
    }

    /// With no class left today: when the next one is, and how many more that day has.
    fn next_class(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let c = self.next_classes.first()?;
        let course = (c.course_id).filter(|id| self.courses.contains_key(id));
        let name = course.map_or_else(|| c.title.clone(), |id| self.identity(id).0);
        let place = c.location.as_ref().map_or_default(|l| format!(", {l}"));
        let more = match self.next_classes.len() - 1 {
            0 => String::new(),
            n => format!(" · {n} more that day"),
        };
        let text = format!(
            "Next class: {} · {name} {}–{}{place}{more}",
            short_date(c.starts.date()),
            c.starts.format("%H:%M"),
            c.ends.format("%H:%M"),
        );
        Some(
            ui::panel(t).child(
                ui::row(t, true)
                    .id("next-class")
                    .when_some(course, |r, id| {
                        ui::press(r, text.clone(), t)
                            .cursor_pointer()
                            .hover(|r| r.bg(t.subtle))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Nav::Go(Route::Course(id)));
                            }))
                    })
                    .child(ui::ui_icon("cal", 15., t.faint))
                    .child(ui::muted(text, t).truncate()),
            ),
        )
    }

    /// Applications still being prepared that are due in the next 30 days or overdue.
    pub(super) fn deadlines(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let n = self.deadlines.len();
        let mut p = ui::panel(t);
        for (i, (letters, a)) in self.deadlines.iter().enumerate() {
            let id = a.id;
            let due = a
                .due
                .as_deref()
                .and_then(|d| chrono::NaiveDateTime::parse_from_str(d, "%Y-%m-%dT%H:%M").ok());
            let late = due.is_some_and(|d| d < self.now);
            let when = due.map_or_else(String::new, |d| {
                if late {
                    format!("was due {}{}", d.format("%a %-d %b %Y"), at_time(d))
                } else {
                    format!(
                        "{}{} · {}",
                        short_date(d.date()),
                        at_time(d),
                        days_left(d, self.now)
                    )
                }
            });
            let when = match letters {
                0 => when,
                1 => format!("{when} · 1 letter to come"),
                n => format!("{when} · {n} letters to come"),
            };
            let (word, hue) = if late {
                ("Overdue".to_owned(), Some(Hue::Red))
            } else {
                crate::screens::cv::status_tag(&a.status)
            };
            p = p.child(
                ui::row(t, i + 1 == n)
                    .id(("deadline", u64::try_from(id).unwrap_or_default()))
                    .map(|d| ui::press(d, a.title.clone(), t))
                    .cursor_pointer()
                    .hover(|r| r.bg(t.subtle))
                    .child(ui::badge_at(assets::ui_icon("award"), Hue::Magenta, 24., t))
                    .child(ui::title_detail(a.title.clone(), when, t))
                    .child(ui::tag(word, hue, t))
                    .child(
                        ui::ghost(
                            ("sent", u64::try_from(id).unwrap_or_default()),
                            None,
                            "Mark submitted",
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let done = crate::undo::record("Status changed", cx, |conn| {
                                bagel_core::cv::set_application_status(conn, id, "submitted")
                            });
                            this.reload(cx);
                            if let Err(e) = done {
                                this.problem = Some(e.into());
                            }
                        })),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Nav::Go(Route::Application(id)));
                    })),
            );
        }
        p
    }

    // percentages fit an f32 exactly enough for a 6 px bar
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(super) fn grades(&self, t: &BagelTheme) -> impl IntoElement + use<> {
        let mut p = ui::panel(t).p(px(12.)).gap(px(10.));
        let marked: Vec<_> = self
            .grades
            .iter()
            .filter_map(|(c, s)| s.map(|s| (c, s)))
            .collect();
        if marked.is_empty() {
            p = p.child(ui::muted(
                "No marks yet. Enter a score on an assessment to see it here.",
                t,
            ));
        }
        for (c, so_far) in marked {
            let (k, _) = t.hue(hue_of(c.hue.as_deref()));
            let of = c.target.map_or_default(|tg| format!(" of {tg}"));
            let bar = div()
                .relative()
                .w_full()
                .h(px(6.))
                .rounded(px(3.))
                .bg(t.subtle)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative((so_far / 100.0).clamp(0.0, 1.0) as f32))
                        .rounded(px(3.))
                        .bg(k)
                        .opacity(0.8),
                )
                .when_some(c.target, |b, tg| {
                    b.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left(relative(tg as f32 / 100.0))
                            .w(px(2.))
                            .h(px(12.))
                            .rounded(px(1.))
                            .bg(t.text),
                    )
                });
            p = p.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.code.clone()),
                            )
                            .child(ui::muted(format!("{}{of}", percent(so_far)), t)),
                    )
                    .child(bar),
            );
        }
        if let Some((label, value)) = &self.gpa {
            p = p.child(
                div()
                    .flex()
                    .pt(px(9.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(t.mute)
                            .child(label.clone()),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(value.clone())),
            );
        }
        p
    }
}
