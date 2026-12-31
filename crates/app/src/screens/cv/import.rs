//! Import a CV you already have: choose a .docx, .txt or .md file, see what it becomes, then add
//! it. Headings become sections and bullets become a record's lines. Each record can be left out;
//! the ones the CV has already start that way,
//! and so do those that differ from what it has.

use std::path::PathBuf;

use bagel_core::cv::{self, Imported, There, Top};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, ExternalPaths, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _,
    Styled as _, Window, div, hsla, px,
};

use super::show::month;
use super::{Closed, count, joined};
use crate::form;
use crate::screens::files::short_path;
use crate::shell::{Nav, db};
use crate::theme::Hue;
use crate::ui::{self, Problem};

pub struct ImportSheet {
    /// So that Escape reaches the sheet, which has no field.
    focus: FocusHandle,
    file: Option<PathBuf>,
    parsed: Vec<Imported>,
    /// The name and contact lines that the profile lacks, and whether to add them.
    top: Top,
    add_top: bool,
    /// Move what follows a title's first comma to the place.
    places: bool,
    /// For each record of `parsed`: what the CV has of it.
    there: Vec<Vec<There>>,
    /// For each record of `parsed`: add it.
    on: Vec<Vec<bool>>,
    /// The record whose lines are showing.
    shown: Option<(usize, usize)>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for ImportSheet {}
impl EventEmitter<Nav> for ImportSheet {}

impl ImportSheet {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            focus,
            file: None,
            parsed: Vec::new(),
            top: Top::default(),
            add_top: true,
            places: false,
            there: Vec::new(),
            on: Vec::new(),
            shown: None,
            problem: None,
            original: false,
        }
    }

    fn choose(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Read".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = paths.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| this.read(file, cx)).ok();
        })
        .detach();
    }

    fn read(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.top = Top::default();
        let read = cv::parse_file(&file).and_then(|mut p| {
            let top = cv::take_top(&mut p);
            self.top = cv::top_news(&db(cx), &top)?;
            cv::already_there(&db(cx), &p).map(|there| (p, there))
        });
        match read {
            Ok((parsed, there)) => {
                self.on = there
                    .iter()
                    .map(|s| s.iter().map(|t| *t == There::No).collect())
                    .collect();
                (self.parsed, self.there) = (parsed, there);
                self.problem = None;
            }
            Err(e) => {
                self.parsed.clear();
                self.on.clear();
                self.there.clear();
                self.problem = Some(e.into());
            }
        }
        self.shown = None;
        self.file = Some(file);
        cx.notify();
    }

    /// What is ticked.
    fn chosen(&self) -> Vec<Imported> {
        self.parsed
            .iter()
            .zip(&self.on)
            .map(|(s, on)| Imported {
                title: s.title.clone(),
                records: s
                    .records
                    .iter()
                    .zip(on)
                    .filter(|(_, on)| **on)
                    .map(|(r, _)| r.clone())
                    .collect(),
            })
            .filter(|s| !s.records.is_empty())
            .collect()
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let top = if self.add_top {
            self.top.clone()
        } else {
            Top::default()
        };
        let lines = top.contacts.len() + usize::from(top.name.is_some());
        let done = cv::add_imported(&conn, &self.chosen(), self.places)
            .and_then(|r| Ok((r, cv::add_top(&conn, &top)?)));
        match done {
            Ok((r, top)) => {
                let into = match r.sections {
                    0 => String::new(),
                    n => format!(" and {}", count(n, "new section")),
                };
                // the same record can arrive from another computer while the sheet is open
                let skipped = match r.skipped {
                    0 => String::new(),
                    n => format!(" {} in your CV already.", count(n, "record")),
                };
                let profile = match lines {
                    0 => String::new(),
                    n => format!(", and {} to your profile", count(n, "line")),
                };
                let what = format!("Added {}{into}{profile}", count(r.records, "record"));
                cx.emit(Nav::Say(format!("{what}.{skipped}").into()));
                let added = r.added;
                crate::undo::offer(what, cx, move |conn| {
                    Ok(
                        match cv::remove_imported(conn, &added)? + cv::remove_top(conn, &top)? {
                            0 => None,
                            n => Some(format!(
                                "Undone, except {} changed since.",
                                count(n, "item")
                            )),
                        },
                    )
                });
                cx.emit(Closed(true));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for ImportSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let (green, _) = t.hue(Hue::Emerald);
        let tick = |on: bool| {
            let (glyph, colour) = if on {
                ("boxc", green)
            } else {
                ("box", t.faint)
            };
            ui::ui_icon(glyph, 15., colour)
        };
        let records: usize = self.on.iter().flatten().filter(|on| **on).count();
        let check: usize = (self.parsed.iter())
            .map(|s| s.records.iter().filter(|r| cv::doubtful(r, s)).count())
            .sum();
        let (amber, _) = t.hue(Hue::Amber);
        let mut preview = div().flex().flex_col().gap(px(8.));
        let mine: Vec<&str> = (self.top.name.iter().map(String::as_str))
            .chain(self.top.contacts.iter().map(|(_, text)| &**text))
            .collect();
        let profile = !mine.is_empty();
        if profile {
            let on = self.add_top;
            preview = preview.child(ui::label("Your profile", &t)).child(
                ui::panel(&t).child(
                    ui::row(&t, true)
                        .id("imp-top")
                        .map(|d| ui::check(d, on, "Name and contact lines", &t))
                        .cursor_pointer()
                        .hover(|r| r.bg(t.subtle))
                        .child(tick(on))
                        .child(div().min_w_0().flex_1().child(mine.join(" · ")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.add_top ^= true;
                            cx.notify();
                        })),
                ),
            );
        }
        let mut all = self.parsed.iter().flat_map(|s| &s.records);
        if let Some((title, place)) = all.find_map(cv::ImportedRecord::split_place) {
            let on = self.places;
            preview = preview.child(
                div()
                    .id("imp-places")
                    .map(|d| ui::check(d, on, "Places after the first comma", &t))
                    .min_h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .child(tick(on))
                    .child(div().min_w_0().flex_1().child(format!(
                        "What follows the first comma is the place: \u{201c}{title}\u{201d} at \u{201c}{place}\u{201d}"
                    )))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.places ^= true;
                        cx.notify();
                    })),
            );
        }
        for (i, s) in self.parsed.iter().enumerate() {
            let mut p = ui::panel(&t);
            let n = s.records.len();
            for (j, r) in s.records.iter().enumerate() {
                let on = self.on[i][j];
                let dates = r.starts.as_deref().map(|s| match r.ends.as_deref() {
                    Some("present") => format!("{} to now", month(s)),
                    Some(e) => format!("{} to {}", month(s), month(e)),
                    None => month(s),
                });
                let lines = (!r.lines.is_empty()).then(|| count(r.lines.len(), "line"));
                // adding would skip it, so it can't be ticked
                let have = self.there[i][j] == There::Same;
                let there = match self.there[i][j] {
                    There::No => None,
                    There::Same => Some("in your CV already".to_owned()),
                    There::Changed => Some("differs from your CV".to_owned()),
                };
                let open = self.shown == Some((i, j));
                p = p.child(
                    ui::row(&t, j + 1 == n && !open)
                        .id(("imp-rec", i * 10_000 + j))
                        .py(px(6.))
                        .child(tick(on))
                        .child(
                            div()
                                .flex_grow(1.)
                                .min_w_0()
                                .truncate()
                                .when(!on, |d| d.text_color(t.faint))
                                .child(r.title.clone()),
                        )
                        .when(cv::doubtful(r, s), |d| {
                            d.child(div().flex_none().text_color(amber).child("check"))
                        })
                        .child(ui::muted(joined([dates, lines, there]), &t).flex_none())
                        .when(!r.lines.is_empty(), |d| {
                            let (glyph, word) = if open {
                                ("chu", "Hide the lines")
                            } else {
                                ("chd", "Show the lines")
                            };
                            d.child(
                                ui::icon_ghost(("imp-lines", i * 10_000 + j), glyph, word, &t)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation(); // the row ticks the record
                                        this.shown = (!open).then_some((i, j));
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(!have, |d| {
                            ui::check(d, on, r.title.clone(), &t)
                                .cursor_pointer()
                                .hover(|r| r.bg(t.subtle))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.on[i][j] ^= true;
                                    cx.notify();
                                }))
                        }),
                );
                if open {
                    let lines = r.lines.iter().map(|l| ui::muted(format!("• {l}"), &t));
                    p = p.child(
                        ui::row(&t, j + 1 == n).child(
                            div()
                                .pl(px(23.))
                                .flex()
                                .flex_col()
                                .min_w_0()
                                .children(lines),
                        ),
                    );
                }
            }
            let new = self.there[i].iter().filter(|t| **t != There::Same).count();
            let all = new > 0 && self.on[i].iter().filter(|on| **on).count() == new;
            preview = preview
                .child(
                    div()
                        .id(("imp-sec", i))
                        .map(|d| ui::check(d, all, s.title.clone(), &t))
                        .h(px(28.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .child(tick(all))
                        .child(ui::label(format!("{} · {n}", s.title), &t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            for (on, there) in this.on[i].iter_mut().zip(&this.there[i]) {
                                *on = !all && *there != There::Same;
                            }
                            cx.notify();
                        })),
                )
                .child(p);
        }
        let body = div()
            .id("import-body")
            .flex_shrink(1.)
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::ui_icon("file", 15., t.faint))
                    .child(
                        ui::muted(
                            self.file
                                .as_deref()
                                .map_or_else(|| "No file chosen".to_owned(), short_path),
                            &t,
                        )
                        .flex_grow(1.)
                        .truncate(),
                    )
                    .child(
                        ui::button("imp-choose", Some("folder"), "Choose file", &t)
                            .on_click(cx.listener(|_, _, w, cx| Self::choose(w, cx))),
                    ),
            )
            .when_some(self.problem.as_ref(), |d, p| {
                d.child(ui::error_box("imp-err", p, self.original, &t, toggle))
            })
            .when(self.file.is_none(), |d| {
                d.child(ui::muted(
                    "Choose a .docx, .txt or .md CV, or drop one here. Headings become sections, other lines become \
                     records, and bullets become a record's lines. You choose what is added.",
                    &t,
                ))
            })
            .when(
                self.file.is_some()
                    && self.parsed.is_empty()
                    && !profile
                    && self.problem.is_none(),
                |d| d.child(ui::muted("Nothing to import was found in that file.", &t)),
            )
            .when(check > 0, |d| {
                d.child(ui::muted(
                    format!(
                        "{} marked \u{201c}check\u{201d}: the file didn't make clear what is a title and \
                         what is a date or a line.",
                        count(check, "record")
                    ),
                    &t,
                ))
            })
            .child(preview);
        let card = ui::panel(&t)
            .w(px(540.))
            .max_h_full()
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex_grow(1.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Import a CV file"),
                    )
                    .child(
                        ui::ghost("imp-cancel", None, "Cancel", &t)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed(false)))),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(
                        ui::muted(
                            format!(
                                "{} chosen · a section with the same name is reused",
                                count(records, "record")
                            ),
                            &t,
                        )
                        .flex_grow(1.)
                        .truncate(),
                    )
                    .when(records > 0 || (profile && self.add_top), |d| {
                        d.child(
                            ui::button("imp-add", Some("plus"), "Add to CV", &t)
                                .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                        )
                    }),
            );
        let escape = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.emit(Closed(false));
        form::on_escape(div(), escape, cx)
            .track_focus(&self.focus)
            .id("import-scrim")
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, _, cx| {
                if let Some(file) = dropped.paths().first() {
                    this.read(file.clone(), cx);
                }
            }))
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("import-card", window, cx)
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}
