//! The form's choices: the kind, the course, and where a file goes in the course's folder.

use bagel_core::library::KINDS;
use bagel_core::{files, links};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{LibraryPage, kind_icon, kind_name};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl LibraryPage {
    pub(super) fn kinds(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(KINDS.iter().enumerate().map(|(i, k)| {
                let on = i == self.kind;
                ui::choice(div().id(("kind", i)), on, kind_name(k), t)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(9.))
                    .min_h(px(28.))
                    .rounded(px(99.))
                    .border_1()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(on, |s| {
                        s.bg(t.subtle)
                            .border_color(t.line_strong)
                            .text_color(t.text)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!on, |s| {
                        s.border_color(t.line)
                            .text_color(t.mute)
                            .hover(|s| s.bg(t.subtle))
                    })
                    .child(ui::icon(
                        kind_icon(k),
                        12.,
                        if on { t.text } else { t.mute },
                    ))
                    .child(kind_name(k))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.kind = i;
                        cx.notify();
                    }))
            }))
    }

    pub(super) fn course_picker(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.));
        let none_on = self.form_courses.is_empty();
        row = row.child(
            ui::choice(div().id("course-none"), none_on, "No course", t)
                .flex()
                .items_center()
                .px(px(9.))
                .min_h(px(28.))
                .rounded(px(99.))
                .border_1()
                .text_size(px(11.5))
                .cursor_pointer()
                .when(none_on, |s| {
                    s.bg(t.subtle)
                        .border_color(t.line_strong)
                        .text_color(t.text)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!none_on, |s| {
                    s.border_color(t.line)
                        .text_color(t.mute)
                        .hover(|s| s.bg(t.subtle))
                })
                .child("No course")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.form_courses.clear();
                    this.file_action = 0;
                    cx.notify();
                })),
        );
        for c in &self.all_courses {
            let cid = c.id;
            let on = self.form_courses.contains(&cid);
            if c.is_project() && c.archived && !on {
                continue;
            }
            let (k, fill) = t.hue(ui::hue_of(c.hue.as_deref()));
            row = row.child(
                ui::check(
                    div().id(("course-pick", u64::try_from(cid).unwrap_or_default())),
                    on,
                    c.short().to_owned(),
                    t,
                )
                .flex()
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
                        .border_color(k)
                        .text_color(k)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |s| {
                    s.border_color(t.line)
                        .text_color(t.mute)
                        .hover(|s| s.bg(t.subtle))
                })
                .child(ui::icon(
                    crate::assets::course_icon(c.icon.as_deref().unwrap_or("book")),
                    12.,
                    if on { k } else { t.mute },
                ))
                .child(c.short().to_owned())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if on {
                        this.form_courses.retain(|c| *c != cid);
                    } else {
                        this.form_courses.push(cid);
                    }
                    cx.notify();
                })),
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
        let (_, code) = self.file_course(cx)?;
        let conn = db(cx);
        let subs = files::subfolders(&conn).unwrap_or_default();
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
