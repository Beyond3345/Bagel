//! The selected item: its tags, "Used in", "Where to find it" and "Your notes".

use std::path::{Path, PathBuf};

use bagel_core::courses::Assessment;
use bagel_core::library::{self, Item, Use};
use bagel_core::rusqlite::Connection;
use bagel_core::{files, links};
use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{LibraryPage, Mode, course_chip, kind_icon, kind_name};
use crate::assets;
use crate::screens::files::place_then;
use crate::screens::short_date;
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// One "Used in" row: the use, its assessment when it has one, and that assessment's Spectrum folder.
pub(super) struct UsedIn {
    pub at: Use,
    pub assessment: Option<Assessment>,
    pub spectrum: Option<PathBuf>,
}

fn id_of(n: i64) -> u64 {
    u64::try_from(n).unwrap_or_default()
}

/// Links an item to a file, and leaves the rest as it is saved by now.
fn set_file(conn: &Connection, id: i64, file: &Path) -> bagel_core::Result<()> {
    let mut input = library::input_of(&library::item(conn, id)?);
    input.file = Some(file.to_path_buf());
    library::update_item(conn, id, &input)
}

/// "70" or "72.5".
fn num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

/// "CIVL2101 · due Fri 11 Dec · pending", "CIVL2101 · graded 70 / 100".
fn use_detail(it: &Item, u: &UsedIn) -> String {
    let mut parts: Vec<String> = u.at.course_code.iter().cloned().collect();
    if let Some(a) = &u.assessment {
        if let Some(s) = a.score {
            parts.push(format!("graded {} / {}", num(s), num(a.max_score)));
        } else {
            if let Some(d) = a.due_at() {
                parts.push(format!("due {}", short_date(d.date())));
            }
            parts.push(a.status.clone());
        }
    }
    if let (Some(file), false) = (&u.at.bib_file, u.at.in_bib) {
        parts.push(format!("removed from {file} · kept in Library"));
    }
    if let Some(other) = library::cited_as(it, &u.at) {
        parts.push(format!("cites it as {other}"));
    }
    parts.join(" · ")
}

impl LibraryPage {
    pub(super) fn detail(&self, it: &Item, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let sub = [it.creators.clone(), it.year.map(|y| y.to_string())]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let edit = Mode::Edit(it.id);
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(ui::badge_at(kind_icon(&it.kind), Hue::Green, 36., t))
            .child(
                div()
                    .flex_grow(1.)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(it.title.clone()),
                    )
                    .child(ui::muted(sub, t)),
            )
            .child(
                ui::ghost("edit", None, "Edit", t)
                    .on_click(cx.listener(move |this, _, w, cx| this.open_form(edit, w, cx))),
            );
        let mut seen = Vec::new();
        let chips = self
            .used_in
            .iter()
            .filter_map(|u| u.at.course_id)
            .filter(|c| {
                let new = !seen.contains(c);
                seen.push(*c);
                new
            })
            .filter_map(|c| self.courses.get(&c))
            .map(|c| course_chip(c, self.name(c.id), t));
        let tags = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(ui::tag(kind_name(&it.kind), Some(Hue::Green), t))
            .children(chips)
            .children(it.keywords.iter().map(|k| ui::dot_tag(k, t)));
        div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(head)
            .child(tags)
            .child(ui::label("Used in", t))
            .child(self.used_panel(it, t, cx))
            .child(ui::label("Where to find it", t))
            .child(self.where_panel(it, t, cx))
            .child(ui::label("Your notes", t))
            .child(
                ui::panel(t).p(px(4.)).child(
                    div()
                        .h(px(110.))
                        .child(Textarea::new(&self.notes).appearance(false).h_full()),
                ),
            )
            .child(
                div().flex().px(px(6.)).child(
                    ui::text_action("same-as", "Same as another item…", t)
                        .text_size(px(11.5))
                        .on_click(cx.listener(|this, _, w, cx| this.open_same(w, cx))),
                ),
            )
    }

    fn used_panel(&self, it: &Item, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        if self.used_in.is_empty() {
            return ui::panel(t).child(ui::row(t, true).child(ui::muted(
                "Not used in any work yet. Pick a course with Edit, or add it from a course's Library tab.",
                t,
            )));
        }
        let n = self.used_in.len();
        let (orange, _) = t.hue(Hue::Orange);
        ui::panel(t).children(self.used_in.iter().enumerate().map(|(i, u)| {
            let (glyph, title, to) = match (&u.assessment, u.at.course_id) {
                (Some(a), _) => (
                    ui::kind_icon(&a.kind).to_owned(),
                    a.title.clone(),
                    Some(Route::Assessment(a.id)),
                ),
                (None, Some(c)) => (
                    "book".to_owned(),
                    self.courses
                        .get(&c)
                        .map_or_else(|| "Course".to_owned(), |c| c.name.clone()),
                    Some(Route::Course(c)),
                ),
                (None, None) => ("book".to_owned(), "Unknown work".to_owned(), None),
            };
            let key = id_of(i64::try_from(i).unwrap_or_default());
            let spectrum: Option<PathBuf> = u.spectrum.clone();
            ui::row(t, i + 1 == n)
                .child(ui::icon(assets::course_icon(&glyph), 15., t.faint))
                .child(
                    div()
                        .id(("use", key))
                        .flex_grow(1.)
                        .min_w_0()
                        .child(ui::title_detail(title.clone(), use_detail(it, u), t))
                        .when_some(to, |d, to| {
                            ui::press(d, title, t)
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(to))))
                        }),
                )
                .when_some(spectrum, |r, path| {
                    r.child(
                        ui::button(("spectrum", key), None, "", t)
                            .child(ui::ui_icon("spectrum", 14., orange))
                            .child("Open in Spectrum")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                Self::open_in_spectrum(path.clone(), cx);
                            })),
                    )
                })
                .child(ui::ui_icon("chr", 15., t.faint))
        }))
    }

    fn where_panel(&self, it: &Item, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<Div> = Vec::new();
        if let Some(url) = library::web_page(it) {
            let open = url.clone();
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::ui_icon("link", 15., t.faint))
                    .child(div().flex_grow(1.).min_w_0().truncate().child(url))
                    .child(
                        ui::ghost("open-url", Some("ext"), "Open link", t)
                            .on_click(move |_, _, cx| cx.open_url(&open)),
                    ),
            );
        }
        if let Some(path) = it.file.clone() {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let folder = path.parent().map_or_default(|p| p.display().to_string());
            let (red, _) = t.hue(Hue::Red);
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(ui::ui_icon(
                    "file",
                    15.,
                    if it.file_missing { red } else { t.faint },
                ))
                .child(ui::title_detail(
                    name,
                    if it.file_missing {
                        format!("File not found · was in {folder}")
                    } else {
                        folder
                    },
                    t,
                ));
            if it.file_missing {
                row = row.child(
                    ui::button("relink", Some("link"), "Relink", t)
                        .on_click(cx.listener(|this, _, w, cx| this.relink(w, cx))),
                );
            } else {
                let (a, b) = (path.clone(), path);
                let say = crate::screens::files::say_on(&cx.entity());
                let say_too = say.clone();
                row = row
                    .child(
                        ui::ghost("open-file", None, "Open", t).on_click(move |_, _, cx| {
                            crate::screens::files::open_path(&a, &say, cx);
                        }),
                    )
                    .child(
                        ui::ghost("reveal-file", Some("folder"), "Show", t).on_click(
                            move |_, _, cx| {
                                crate::screens::files::show_path(&b, &say_too, cx);
                            },
                        ),
                    );
            }
            rows.push(row);
            if !it.file_missing
                && let Some(m) = self.move_row(it, t, cx)
            {
                rows.push(m);
            }
        }
        if rows.is_empty() {
            rows.push(div().child(ui::muted(
                "No link or file yet. Add one with Edit; files stay where they are.",
                t,
            )));
        }
        let n = rows.len();
        ui::panel(t).children(
            rows.into_iter()
                .enumerate()
                .map(|(i, r)| ui::row(t, i + 1 == n).child(r.flex_grow(1.).min_w_0())),
        )
    }

    fn open_in_spectrum(path: PathBuf, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move { bagel_core::spectrum::open_folder(&path) });
        cx.spawn(async move |this, cx| {
            let r = task.await;
            this.update(cx, |this, cx| match r {
                Ok(()) => cx.emit(Nav::Say("Opened the project in Spectrum.".into())),
                Err(e) => {
                    this.problem = Some(e.into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// "Move into COMP1080ABC/Lectures", or another of its folders, for an item used by a course whose
    /// folder Bagel organises, when the file is not in that course's folder yet. Moves only on click.
    fn move_row(&self, it: &Item, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let file = it.file.clone()?;
        let (course, code) = self
            .used_in
            .iter()
            .find_map(|u| Some((u.at.course_id?, u.at.course_code.clone()?)))?;
        let conn = db(cx);
        let dir = files::course_dir(&conn, course).ok()??;
        // nor into a folder made anew where the course's own should be
        if links::inside(&dir, &file) || files::gone(&conn, course).ok()?.is_some() {
            return None;
        }
        let subs = files::course_subfolders(&conn, course).ok()?;
        let mut row = div().flex().flex_wrap().items_center().gap(px(8.)).child(
            div()
                .flex_grow(1.)
                .child(ui::muted(format!("Keep it with {code}'s files:"), t)),
        );
        for (i, sub) in subs.into_iter().enumerate() {
            let (id, file) = (it.id, file.clone());
            let label = format!("Move into {code}/{sub}");
            row = row.child(
                ui::ghost(("move-into", i), Some("folder"), &label, t).on_click(cx.listener(
                    move |this, _, w, cx| match files::placing(&db(cx), &file, course, &sub, true) {
                        Ok(placing) => {
                            let from = file.clone();
                            place_then(
                                placing,
                                w,
                                cx,
                                move |conn, dest| {
                                    set_file(conn, id, dest).map(|()| dest.to_path_buf())
                                },
                                move |this, r, w, cx| {
                                    let r = r.map(|dest| {
                                        crate::undo::offer("File moved", cx, move |conn| {
                                            files::move_back(conn, &from, &dest).map(|()| None)
                                        });
                                    });
                                    this.moved(id, r, w, cx);
                                },
                            );
                        }
                        Err(e) => this.moved(id, Err(e), w, cx),
                    },
                )),
            );
        }
        Some(row)
    }

    fn moved(
        &mut self,
        id: i64,
        r: bagel_core::Result<()>,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.selected.as_ref().is_some_and(|it| it.id == id);
        match r {
            // another item, or a form, opened meanwhile stays
            Ok(()) if here && self.mode == Mode::View => self.select(id, window, cx),
            Ok(()) => {}
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// Points a missing file at its new place.
    fn relink(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected.as_ref().map(|it| it.id) else {
            return;
        };
        let me = cx.weak_entity();
        crate::pick::one(true, "Choose", window, cx, move |path, window, cx| {
            let r = set_file(&db(cx), id, &path);
            crate::pick::done(&me, r, window, cx, move |this, r, window, cx| match r {
                // another item may be shown by now
                Ok(()) if this.mode == Mode::View => {
                    if let Some(shown) = this.selected.as_ref().map(|it| it.id) {
                        this.select(shown, window, cx);
                    }
                }
                Ok(()) => {
                    // a form opened while choosing stays, and saves this file too
                    if this.mode == Mode::Edit(id) {
                        this.file = Some(path);
                    }
                    cx.notify();
                }
                Err(e) => {
                    this.problem = Some(e.into());
                    cx.notify();
                }
            });
        });
    }
}
