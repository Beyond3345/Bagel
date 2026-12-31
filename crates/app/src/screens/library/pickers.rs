//! The form's choices: the kind, the course, and where a file goes in the course's folder.

use bagel_core::courses::Course;
use bagel_core::library::KINDS;
use bagel_core::{files, links};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{LibraryPage, kind_icon, kind_name};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// A round chip, `el` saying what sort of control it is; `hue` colours the one chosen.
pub(super) fn chip(
    el: Stateful<Div>,
    on: bool,
    icon: Option<SharedString>,
    hue: Option<(Hsla, Hsla)>,
    name: impl Into<SharedString>,
    t: &BagelTheme,
) -> Stateful<Div> {
    let (k, fill) = hue.unwrap_or((t.text, t.subtle));
    el.flex()
        .items_center()
        .gap(px(5.))
        .px(px(9.))
        .min_h(px(28.))
        .rounded(px(99.))
        .border_1()
        .text_size(px(11.5))
        .cursor_pointer()
        .when(on, |s| {
            s.bg(fill)
                .border_color(if hue.is_some() { k } else { t.line_strong })
                .text_color(k)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!on, |s| {
            s.border_color(t.line)
                .text_color(t.mute)
                .hover(|s| s.bg(t.subtle))
        })
        .children(icon.map(|i| ui::icon(i, 12., if on { k } else { t.mute })))
        .child(name.into())
}

/// The kinds to choose one of; `pick` gets its place in `KINDS`.
pub(super) fn kind_chips<V: 'static>(
    chosen: usize,
    t: &BagelTheme,
    cx: &mut Context<V>,
    pick: fn(&mut V, usize),
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(KINDS.iter().enumerate().map(|(i, k)| {
            let el = ui::choice(div().id(("kind", i)), i == chosen, kind_name(k), t);
            chip(el, i == chosen, Some(kind_icon(k)), None, kind_name(k), t).on_click(cx.listener(
                move |this, _, _, cx| {
                    pick(this, i);
                    cx.notify();
                },
            ))
        }))
}

/// A course's chip, in its hue when chosen.
pub(super) fn course_pick(
    el: Stateful<Div>,
    on: bool,
    c: &Course,
    name: String,
    t: &BagelTheme,
) -> Stateful<Div> {
    let hue = t.hue(ui::hue_of(c.hue.as_deref()));
    let icon = crate::assets::course_icon(c.icon_or_default());
    chip(el, on, Some(icon), Some(hue), name, t)
}

impl LibraryPage {
    pub(super) fn kinds(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        kind_chips(self.kind, t, cx, |this, i| this.kind = i)
    }

    /// The kinds the Library has, above the list, when there is more than one: one narrows the list
    /// to it, and lets go at a second click.
    pub(super) fn kind_filter(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let has = |k: &str| {
            self.groups
                .iter()
                .any(|g| g.items.iter().any(|i| i.kind == k))
        };
        let kinds: Vec<&'static str> = KINDS.into_iter().filter(|k| has(k)).collect();
        (kinds.len() > 1).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(kinds.into_iter().enumerate().map(|(i, k)| {
                    let on = self.only == Some(k);
                    let el = ui::check(div().id(("only", i)), on, kind_name(k), t);
                    chip(el, on, Some(kind_icon(k)), None, kind_name(k), t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.only = (!on).then_some(k);
                            this.shown = crate::screens::more::FIRST;
                            cx.notify();
                        },
                    ))
                }))
        })
    }

    pub(super) fn course_picker(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.));
        let none_on = self.form_courses.is_empty();
        let none = ui::choice(div().id("course-none"), none_on, "No course", t);
        row = row.child(
            chip(none, none_on, None, None, "No course", t).on_click(cx.listener(
                |this, _, _, cx| {
                    this.form_courses.clear();
                    this.file_action = 0;
                    cx.notify();
                },
            )),
        );
        for c in &self.all_courses {
            let cid = c.id;
            let on = self.form_courses.contains(&cid);
            if c.is_project() && c.archived && !on {
                continue;
            }
            let id = ("course-pick", u64::try_from(cid).unwrap_or_default());
            let el = ui::check(div().id(id), on, self.name(cid), t);
            row = row.child(
                course_pick(el, on, c, self.name(cid), t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if on {
                            this.form_courses.retain(|c| *c != cid);
                        } else {
                            this.form_courses.push(cid);
                        }
                        cx.notify();
                    },
                )),
            );
        }
        row
    }

    /// The course whose folder the file can go into: the first chosen one that has a folder. None
    /// when the file already is in the folder of one of them.
    pub(super) fn file_course(&self, cx: &gpui_kit::App) -> Option<(i64, String)> {
        let file = self.file.as_ref()?;
        let conn = db(cx);
        let dirs: Vec<_> = (self.form_courses.iter())
            .filter(|c| !matches!(files::gone(&conn, **c), Ok(Some(_))))
            .filter_map(|c| Some((*c, files::course_dir(&conn, *c).ok()??)))
            .collect();
        if dirs.iter().any(|(_, dir)| links::inside(dir, file)) {
            return None;
        }
        let id = dirs.first()?.0;
        let c = self.all_courses.iter().find(|c| c.id == id)?;
        Some((id, c.short().to_owned()))
    }

    pub(super) fn file_placement(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let (course, code) = self.file_course(cx)?;
        let conn = db(cx);
        let subs = files::course_subfolders(&conn, course).unwrap_or_default();
        let me_act = cx.entity();
        let me_sub = cx.entity();
        let mut box_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(ui::seg(
                "lib-file-act",
                &["Link without moving", "Copy to folder", "Move to folder"],
                self.file_action,
                t,
                move |i, _, cx| {
                    me_act.update(cx, |this, cx| {
                        this.file_action = i;
                        cx.notify();
                    });
                },
            ));
        if self.file_action > 0 && !subs.is_empty() {
            let names: Vec<&str> = subs.iter().map(String::as_str).collect();
            let chosen = self.file_sub.min(subs.len().saturating_sub(1));
            box_row = box_row.child(ui::muted("into", t)).child(ui::seg(
                "lib-file-sub",
                &names,
                chosen,
                t,
                move |i, _, cx| {
                    me_sub.update(cx, |this, cx| {
                        this.file_sub = i;
                        cx.notify();
                    });
                },
            ));
        }
        if self.file_action > 0 && self.form_courses.len() > 1 {
            box_row = box_row.child(ui::muted(format!("of {code}"), t));
        }
        Some(box_row)
    }
}
