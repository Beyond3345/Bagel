//! One record: title, place, two dates with "now", one line for each thing you did, a project's
//! links, earlier roles stacked under it, its files and the applications that use it.

use bagel_core::cv::{self, EntryInput, EntryLink, FileOwner};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CvPage, New, Shown, files_panel, fill, fill_area, span, text};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

impl CvPage {
    pub(super) fn show_record(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<Shown> {
            let entry = cv::entry(&conn, id)?;
            Ok(Shown {
                section: cv::section(&conn, entry.section_id)?,
                roles: cv::roles(&conn, id)?,
                files: cv::attachments(&conn, FileOwner::Entry(id))?,
                used: cv::used_in(&conn, entry.parent_id.unwrap_or(id), false)?,
                entry,
            })
        })();
        match r {
            Ok(s) => {
                self.open.insert(s.section.id);
                self.fill_record(Some(&s.entry), window, cx);
                self.record = Some(s);
            }
            Err(e) => self.problem = Some(e.into()),
        }
    }

    pub(super) fn fill_record(
        &mut self,
        e: Option<&cv::Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [title, place, starts, ends, ..] = &self.fields;
        let get = |f: fn(&cv::Entry) -> Option<String>| e.and_then(f).unwrap_or_default();
        fill(
            title,
            get(|e| Some(e.title.clone())),
            "Title, for example President",
            window,
            cx,
        );
        fill(
            place,
            get(|e| e.place.clone()),
            "Place, for example Civil Engineering Society",
            window,
            cx,
        );
        fill(starts, get(|e| e.starts.clone()), "YYYY-MM", window, cx);
        fill(
            ends,
            get(|e| e.ends.clone().filter(|d| d != "present")),
            "YYYY-MM",
            window,
            cx,
        );
        fill_area(
            &self.areas[0],
            e.map(|e| e.bullets.join("\n")).unwrap_or_default(),
            "One line for each thing you did",
            window,
            cx,
        );
        let links = e
            .map(|e| {
                e.links
                    .iter()
                    .map(|l| {
                        if l.label == l.url {
                            l.url.clone()
                        } else {
                            format!("{} {}", l.label, l.url)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        fill_area(
            &self.areas[1],
            links,
            "A project's links, one per line: the label, then the address",
            window,
            cx,
        );
        self.flag = e.is_some_and(cv::Entry::present);
    }

    fn save_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, place, starts, ends, ..] = &self.fields;
        let lines = |s: String| -> Vec<String> {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let input = EntryInput {
            title: text(title, cx),
            place: Some(text(place, cx)),
            starts: Some(text(starts, cx)),
            ends: Some(if self.flag {
                "present".to_owned()
            } else {
                text(ends, cx)
            }),
            bullets: lines(self.areas[0].read(cx).value().to_string()),
            links: lines(self.areas[1].read(cx).value().to_string())
                .into_iter()
                .map(|l| match l.rsplit_once(' ') {
                    Some((label, url)) => EntryLink {
                        label: label.into(),
                        url: url.into(),
                    },
                    None => EntryLink {
                        label: String::new(),
                        url: l,
                    },
                })
                .collect(),
        };
        let conn = db(cx);
        let r = match (self.new, self.at) {
            (Some(New::Record(section)), _) => cv::add_entry(&conn, section, &input),
            (Some(New::Role(parent)), _) => cv::add_role(&conn, parent, &input),
            (_, CvAt::Record(id)) => cv::update_entry(&conn, id, &input).map(|()| id),
            _ => return,
        };
        self.done(r.map(CvAt::Record), window, cx);
    }

    /// The editable fields, for a record shown (`Some`) or a new one.
    #[allow(clippy::too_many_lines)] // the record's form, read top to bottom
    pub(super) fn record_form(
        &self,
        id: Option<i64>,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let [title, place, starts, ends, ..] = &self.fields;
        let (green, _) = t.hue(Hue::Emerald);
        let now = self.flag;
        let heading = match self.new {
            Some(New::Role(_)) => Some("New earlier role at the same place"),
            Some(New::Record(_)) => Some("New record"),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when_some(heading, |d, h| {
                d.child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(h),
                )
            })
            .child(ui::field("Place", Input::new(place), t))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(8.))
                    .child(
                        ui::field("Title", Input::new(title), t)
                            .flex_grow(1.)
                            .min_w(px(200.)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(8.))
                            .child(ui::field("From", Input::new(starts), t).w(px(96.)))
                            .child(ui::muted("to", t).pb(px(6.)))
                            .when(!now, |d| {
                                d.child(ui::field("Until", Input::new(ends), t).w(px(96.)))
                            })
                            .child(
                                div()
                                    .id("now")
                                    .h(px(28.))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .cursor_pointer()
                                    .child(ui::ui_icon(
                                        if now { "boxc" } else { "box" },
                                        15.,
                                        if now { green } else { t.faint },
                                    ))
                                    .child("now")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.flag = !this.flag;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(ui::label("What you did · one line each", t))
            .child(
                div()
                    .h(px(96.))
                    .child(Textarea::new(&self.areas[0]).h_full()),
            )
            .child(ui::label("Links · shown where the dates would be", t))
            .child(
                div()
                    .h(px(48.))
                    .child(Textarea::new(&self.areas[1]).h_full()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("r-save", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save_record(w, cx))),
                    )
                    .when(id.is_none(), |d| {
                        d.child(
                            ui::ghost("r-cancel", None, "Cancel", t).on_click(cx.listener(
                                |this, _, w, cx| {
                                    let at = this.at;
                                    this.choose(at, w, cx);
                                },
                            )),
                        )
                    })
                    .child(div().flex_grow(1.))
                    .when_some(id, |d, id| {
                        d.child(
                            ui::ghost("r-del", None, "Remove record", t).on_click(cx.listener(
                                move |this, _, w, cx| {
                                    let r = cv::remove_entry(&db(cx), id).map(|()| CvAt::Records);
                                    this.done(r, w, cx);
                                },
                            )),
                        )
                    }),
            )
    }

    #[allow(clippy::too_many_lines)] // the record, its roles, files and uses, read top to bottom
    pub(super) fn record_view(&self, s: &Shown, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let e = &s.entry;
        let id = e.id;
        let detail = match e.parent_id {
            Some(_) => format!("{} · an earlier role", s.section.title),
            None if s.roles.is_empty() => s.section.title.clone(),
            None => format!("{} · {} roles", s.section.title, s.roles.len() + 1),
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::badge("briefcase", Hue::Emerald, 36., t))
                    .child(
                        div()
                            .min_w_0()
                            .flex_grow(1.)
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(e.title.clone()),
                            )
                            .child(ui::muted(detail, t).truncate()),
                    )
                    .when_some(e.parent_id, |d, parent| {
                        d.child(
                            ui::ghost("to-parent", Some("chu"), "Newest role", t).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.choose(CvAt::Record(parent), w, cx);
                                }),
                            ),
                        )
                    }),
            )
            .when_some(e.assessment_id, |d, a| {
                d.child(
                    div()
                        .id("from-assessment")
                        .cursor_pointer()
                        .child(ui::muted("Saved from a graded assessment · open it", t))
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(a)))),
                        ),
                )
            })
            .child(self.record_form(Some(id), t, cx));
        if e.parent_id.is_none() {
            let mut roles = ui::panel(t);
            for r in &s.roles {
                let rid = r.id;
                roles = roles.child(
                    ui::row(t, false)
                        .id(("role", u64::try_from(rid).unwrap_or_default()))
                        .cursor_pointer()
                        .hover(|d| d.bg(t.subtle))
                        .child(ui::title_detail(
                            r.title.clone(),
                            format!("{} · {} lines", span(r), r.bullets.len()),
                            t,
                        ))
                        .child(ui::ui_icon("chr", 14., t.faint))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.choose(CvAt::Record(rid), w, cx);
                        })),
                );
            }
            roles = roles.child(
                crate::screens::files::add_row("Add an earlier role", t)
                    .on_click(cx.listener(move |this, _, w, cx| this.start(New::Role(id), w, cx))),
            );
            col = col
                .child(ui::label(
                    format!("Earlier roles at the same place · {}", s.roles.len()),
                    t,
                ))
                .child(roles);
        }
        let mut used = ui::panel(t);
        for (i, a) in s.used.iter().enumerate() {
            let aid = a.id;
            let due = a
                .due_date()
                .map(|d| format!(" · due {}", d.format("%-d %b")))
                .unwrap_or_default();
            used = used.child(
                ui::row(t, i + 1 == s.used.len())
                    .id(("used", i))
                    .cursor_pointer()
                    .hover(|d| d.bg(t.subtle))
                    .child(ui::ui_icon("award", 15., t.faint))
                    .child(ui::title_detail(
                        a.title.clone(),
                        format!("{}{due}", ui::kind_word(&a.status)),
                        t,
                    ))
                    .child(ui::ui_icon("chr", 14., t.faint))
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Application(aid)))),
                    ),
            );
        }
        if s.used.is_empty() {
            used = used.child(
                ui::row(t, true).child(ui::muted("No application includes this record yet.", t)),
            );
        }
        col.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(14.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(240.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(ui::label(format!("Files · {}", s.files.len()), t))
                        .child(files_panel(
                            FileOwner::Entry(id),
                            &s.files,
                            t,
                            cx,
                            |this: &mut Self, r, w, cx| {
                                let at = this.at;
                                this.done(r.map(|()| at), w, cx);
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(240.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(ui::label(format!("Used in · {}", s.used.len()), t))
                        .child(used),
                ),
        )
    }
}
