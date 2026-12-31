//! A table pasted from the course outline: what it becomes, while it is typed, and adding it.

use bagel_core::{Error, import};
use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursePage, Panel};
use crate::screens::{count, due_text};
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// What the pasted text becomes, read once as it changes.
#[derive(Default)]
pub(super) struct Shown {
    read: import::Preview,
    /// The column chosen as the due date, of two or more with dates.
    due: Option<usize>,
}

impl CoursePage {
    /// Reads the pasted text again; a choice of column goes when the columns do.
    pub(super) fn read_paste(&mut self, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value();
        let read = |due| import::preview(&db(cx), self.id(), &text, due);
        let mut due = self.pasted.due;
        let mut r = read(due);
        if due.is_some_and(|at| (r.as_ref()).is_ok_and(|p| p.dates.iter().all(|d| d.0 != at))) {
            due = None;
            r = read(None);
        }
        self.pasted = Shown {
            due,
            read: self.or_say(r),
        };
        cx.notify();
    }

    /// Opens the panel, or closes it.
    pub fn open_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.panel == Panel::Paste;
        if self.close(cx) && !open {
            self.show(Panel::Paste, window, cx);
        }
    }

    pub(super) fn import_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value();
        let added = match import::add_table(&db(cx), self.id(), &text, self.pasted.due) {
            Ok(added) => added,
            Err(e) => return self.done(Err(e), cx),
        };
        let said = format!("Added {}", count(added.rows.len(), "assessment"));
        self.panel = Panel::None;
        self.paste.update(cx, |s, cx| s.set_value("", window, cx));
        self.pasted = Shown::default();
        self.done(Ok(()), cx);
        let rows = added.rows;
        crate::undo::offer(said.clone(), cx, move |conn| {
            Ok(match import::remove_added(conn, &rows)? {
                0 => None,
                n => Some(format!(
                    "Undone, except {} changed since.",
                    count(n, "assessment")
                )),
            })
        });
        // on the page, not only in the status bar: an unread time leaves an exam due at 23:59
        if !added.unused.is_empty() {
            self.fail(
                Error::Rule(format!(
                    "{said}. Some cells were not used. Check these rows, and their due times:\n{}",
                    added.unused.join("\n")
                )),
                cx,
            );
        }
    }

    pub(super) fn paste_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let read = &self.pasted.read;
        let empty = self.paste.read(cx).value().trim().is_empty();
        ui::panel(t)
            .p(px(12.))
            .gap(px(8.))
            .child(div().h(px(120.)).child(Textarea::new(&self.paste).h_full()))
            .when(read.dates.len() > 1, |p| p.child(self.which_date(t, cx)))
            .when(!empty, |p| p.children(self.pasted_rows(t)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        ui::button("paste-add", Some("plus"), "Add these", t)
                            .on_click(cx.listener(|this, _, w, cx| this.import_paste(w, cx))),
                    )
                    .child(ui::muted(self.paste_note(empty), t)),
            )
    }

    /// Beside the button: how it is read, then what it adds up to.
    fn paste_note(&self, empty: bool) -> String {
        let read = &self.pasted.read;
        let wrong = read.rows.iter().filter(|r| r.row.is_err()).count();
        if empty {
            "The header and the Total row are skipped. The kind is guessed from each title.".into()
        } else if let Some(why) = read.problem {
            why.into()
        } else if wrong > 0 {
            format!("Correct {} above first.", count(wrong, "row"))
        } else {
            format!(
                "{} · the course's weights are then {}% in all",
                count(read.rows.len(), "assessment"),
                read.total
            )
        }
    }

    /// Two columns have dates, such as "Released" and "Due": which one counts.
    fn which_date(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let dates = self.pasted.read.dates.clone();
        let names: Vec<&str> = dates.iter().map(|(_, name)| name.as_str()).collect();
        // before a choice, the one the rows were read with
        let on = self.pasted.due.or(self.pasted.read.due);
        let selected = (dates.iter().position(|(at, _)| Some(*at) == on)).unwrap_or(dates.len());
        let me = cx.entity();
        let columns: Vec<usize> = dates.iter().map(|(at, _)| *at).collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(ui::muted("The due date is", t))
            .child(ui::seg(
                "paste-due",
                &names,
                selected,
                t,
                move |i, _, cx| {
                    me.update(cx, |this, cx| {
                        this.pasted.due = columns.get(i).copied();
                        this.read_paste(cx);
                    });
                },
            ))
    }

    /// One line per row: what it becomes, or what to correct.
    fn pasted_rows(&self, t: &BagelTheme) -> Option<Div> {
        let rows = &self.pasted.read.rows;
        let (red, _) = t.hue(Hue::Red);
        let line = || div().flex().items_center().gap(px(8.)).py(px(3.));
        let shown = rows.iter().map(|r| match &r.row {
            Err(why) => line()
                .items_start()
                .child(ui::ui_icon("alert", 14., red))
                .child(div().min_w_0().text_size(px(12.)).child(why.clone())),
            Ok(a) => {
                let glyph = crate::assets::course_icon(ui::kind_icon(&a.kind));
                let due = chrono::NaiveDateTime::parse_from_str(&a.due, "%Y-%m-%dT%H:%M");
                line()
                    .child(ui::icon(glyph, 14., t.hue(ui::kind_hue(&a.kind)).0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(a.title.clone()))
                            .children(r.unused.as_ref().map(|u| {
                                let cells = u.split_once(": ").map_or(u.as_str(), |(_, c)| c);
                                ui::muted(format!("Not used: {cells}"), t)
                            })),
                    )
                    .child(div().w(px(50.)).flex_none().child(format!("{}%", a.weight)))
                    .child(
                        div()
                            .w(px(150.))
                            .flex_none()
                            .text_color(t.mute)
                            .child(due.map_or_else(|_| a.due.clone(), due_text)),
                    )
            }
        });
        (!rows.is_empty()).then(|| div().flex().flex_col().text_size(px(12.)).children(shown))
    }
}
