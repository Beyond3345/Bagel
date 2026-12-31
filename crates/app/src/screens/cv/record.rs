//! One record: title, place, two dates with "now", one line for each thing you did, a project's
//! links, earlier roles stacked under it, its files and the applications that use it.

use bagel_core::cv::{self, EntryInput, EntryLink, FileOwner};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::leave::Values;
use super::show::month;
use super::{
    CvPage, New, Shown, ask_first, count, files_panel, fill, fill_area, joined, span, uid,
};
use crate::screens::{at_time, day_month};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// The record a form's values describe.
fn input(v: &Values) -> EntryInput {
    let [title, place, starts, ends, _, _, bullets, links] = &v.text;
    let split = |s: &str| -> Vec<String> {
        s.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    };
    EntryInput {
        title: title.clone(),
        place: Some(place.clone()),
        starts: Some(starts.clone()),
        ends: Some(if v.flag {
            "present".to_owned()
        } else {
            ends.clone()
        }),
        bullets: split(bullets),
        links: split(links).into_iter().map(|l| link(&l)).collect(),
    }
}

/// Whether a word can be a web address: "example.com/me", "mailto:me@example.com".
fn is_address(word: &str) -> bool {
    let inside = word.trim_matches(['.', ':']);
    !word.contains(' ') && inside.contains(['.', ':'])
}

/// A line of the links field: a name and an address, in either order, or an address alone.
fn link(line: &str) -> EntryLink {
    let (label, url) = match (line.split_once(' '), line.rsplit_once(' ')) {
        (Some((first, rest)), Some((_, last))) if !is_address(last) && is_address(first) => {
            (rest, first)
        }
        (_, Some((rest, last))) => (rest, last),
        _ => ("", line),
    };
    EntryLink {
        label: label.trim().into(),
        url: url.into(),
    }
}

impl CvPage {
    pub(super) fn read_record(id: i64, cx: &App) -> bagel_core::Result<Shown> {
        let conn = db(cx);
        let entry = cv::entry(&conn, id)?;
        Ok(Shown {
            section: cv::section(&conn, entry.section_id)?,
            alike: cv::alike(&conn, &entry)?,
            roles: cv::roles(&conn, id)?,
            files: cv::attachments(&conn, FileOwner::Entry(id))?,
            used: cv::used_in(&conn, entry.parent_id.unwrap_or(id), false)?,
            entry,
        })
    }

    pub(super) fn show_record(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match Self::read_record(id, cx) {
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
        fill(
            starts,
            get(|e| e.starts.as_deref().map(month)),
            "e.g. Sep 2026",
            window,
            cx,
        );
        fill(
            ends,
            get(|e| e.ends.as_deref().filter(|d| *d != "present").map(month)),
            "e.g. Jun 2027",
            window,
            cx,
        );
        fill_area(
            &self.areas[0],
            e.map_or_default(|e| e.bullets.join("\n")),
            "One line for each thing you did",
            window,
            cx,
        );
        let links = e.map_or_default(|e| {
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
        });
        fill_area(
            &self.areas[1],
            links,
            "A project's links, one per line: the label, then the address",
            window,
            cx,
        );
        self.flag = e.is_some_and(cv::Entry::present);
    }

    pub(super) fn write_record(&self, cx: &App) -> bagel_core::Result<i64> {
        let typed = self.now(cx);
        let now = input(&typed);
        // only when the links were changed: an old wrong one must not stop the rest being saved
        if typed.text[7] != self.clean.text[7] && now.links.iter().any(|l| !is_address(&l.url)) {
            return Err(bagel_core::Error::Rule(
                "Write each link as a name and its address, for example Code https://example.com."
                    .into(),
            ));
        }
        let conn = db(cx);
        match (self.new, self.at) {
            (Some(New::Record(section)), _) => cv::add_entry(&conn, section, &now),
            (Some(New::Role(parent)), _) => cv::add_role(&conn, parent, &now),
            (_, CvAt::Record(id)) => {
                cv::edit_entry(&conn, id, &input(&self.clean), &now).map(|()| id)
            }
            _ => Err(bagel_core::Error::Rule(
                "Choose the record again, then save it.".into(),
            )),
        }
    }

    /// The editable fields, for a record shown (`Some`) or a new one.
    #[allow(clippy::too_many_lines)] // the record's form, read top to bottom
    pub(super) fn record_form(
        &self,
        id: Option<i64>,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let [title, place, starts, ends, ..] = &self.fields;
        let (green, _) = t.hue(Hue::Emerald);
        let now = self.flag;
        let remove = id.map(|id| {
            let yes = cx.listener(move |this, _: &ClickEvent, w, cx| this.remove_record(id, w, cx));
            ask_first(
                format!("r-del-{id}"),
                "Remove record",
                self.removal_question(),
                "Remove",
                t,
                window,
                cx,
                yes,
            )
        });
        let role = match (self.new, &self.record) {
            (Some(new), _) => matches!(new, New::Role(_)),
            (None, Some(s)) => s.entry.parent_id.is_some() && s.entry.place.is_none(),
            _ => false,
        };
        let heading = match self.new {
            Some(New::Role(_)) => Some("New earlier role at the same place"),
            Some(New::Record(_)) => Some("New record"),
            _ => None,
        };
        Self::form_keys(div(), cx)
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
            // no style prints a place of its own for an earlier role: it is the newest one's
            .when(!role, |d| d.child(ui::field("Place", Input::new(place), t)))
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
                            .child(ui::field("From", Input::new(starts), t).w(px(120.)))
                            .child(ui::muted("to", t).pb(px(6.)))
                            .when(!now, |d| {
                                d.child(ui::field("Until", Input::new(ends), t).w(px(120.)))
                            })
                            .child(
                                div()
                                    .id("now")
                                    .map(|d| ui::check(d, now, "Still going on", t))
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
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        ui::button("r-save", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save_form(w, cx))),
                    )
                    .children(self.discard(t, cx))
                    .when(id.is_none(), |d| {
                        d.child(
                            ui::ghost("r-cancel", None, "Cancel", t)
                                .on_click(cx.listener(|this, _, w, cx| this.cancel_form(w, cx))),
                        )
                    })
                    .child(div().flex_grow(1.))
                    .children(remove),
            )
            .children(self.question(t, cx))
    }

    #[allow(clippy::too_many_lines)] // the record, its roles, files and uses, read top to bottom
    pub(super) fn record_view(
        &self,
        s: &Shown,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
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
                    .child(ui::badge("briefcase", Hue::Magenta, 36., t))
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
                    .when(s.alike.len() > 1, |d| {
                        let arrow = |key: &'static str, glyph, name, up| {
                            ui::icon_ghost(key, glyph, name, t).on_click(cx.listener(
                                move |this, e, _, cx| {
                                    let id = crate::clicks::item(id, e, cx);
                                    let r = cv::shift_entry(&db(cx), id, up);
                                    this.keep(r, cx);
                                },
                            ))
                        };
                        d.child(arrow("r-up", "chu", "Move up in its month", true))
                            .child(arrow("r-down", "chd", "Move down in its month", false))
                    })
                    .when_some(e.parent_id, |d, parent| {
                        d.child(
                            ui::ghost("to-parent", Some("chu"), "Newest role", t).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.visit(CvAt::Record(parent), w, cx);
                                }),
                            ),
                        )
                    })
                    .when(e.parent_id.is_none(), |d| {
                        d.child(ui::ghost("r-move", None, "Move", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.moving = !this.moving;
                                cx.notify();
                            },
                        )))
                    }),
            )
            .when(self.moving, |d| {
                d.child(self.move_menu(id, s.section.id, t, cx))
            })
            .when_some(e.assessment_id, |d, a| {
                d.child(
                    div()
                        .id("from-assessment")
                        .map(|d| ui::press(d, "Open the graded assessment", t))
                        .min_h(px(28.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child(ui::muted("Saved from a graded assessment · open it", t))
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(a)))),
                        ),
                )
            })
            .child(self.record_form(Some(id), t, window, cx));
        if e.parent_id.is_none() {
            let mut roles = ui::panel(t);
            for r in &s.roles {
                let rid = r.id;
                roles = roles.child(
                    ui::row(t, false)
                        .id(("role", uid(rid)))
                        .map(|d| ui::press(d, r.title.clone(), t))
                        .cursor_pointer()
                        .hover(|d| d.bg(t.subtle))
                        .child(ui::title_detail(
                            r.title.clone(),
                            joined([Some(span(r)), Some(count(r.bullets.len(), "line"))]),
                            t,
                        ))
                        .child(ui::ui_icon("chr", 14., t.faint))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.visit(CvAt::Record(rid), w, cx);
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
                .due_at()
                .map_or_default(|d| format!(" · due {}{}", day_month(d.date()), at_time(d)));
            used = used.child(
                ui::row(t, i + 1 == s.used.len())
                    .id(("used", i))
                    .map(|d| ui::press(d, a.title.clone(), t))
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
                            window,
                            cx,
                            |this: &mut Self, r, _, cx| this.keep(r, cx),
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

#[cfg(test)]
mod tests {
    use super::link;

    #[test]
    fn a_link_is_read_in_either_order() {
        let read = |line: &str| {
            let l = link(line);
            (l.label, l.url)
        };
        let is = |label: &str, url: &str| (label.to_owned(), url.to_owned());
        assert_eq!(
            read("My code example.com/me"),
            is("My code", "example.com/me")
        );
        assert_eq!(
            read("https://example.com My code"),
            is("My code", "https://example.com")
        );
        assert_eq!(read("example.com Site:"), is("Site:", "example.com"));
        assert_eq!(read("example.com"), is("", "example.com"));
        assert_eq!(read("My code"), is("My", "code"));
    }
}
