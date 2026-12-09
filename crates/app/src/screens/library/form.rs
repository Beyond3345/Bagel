//! Adding and editing an item: kind, title, creators, year, link, file, keywords and notes; and
//! deleting one, where the core refuses while the entry is still in a project's `.bib`.

use std::path::PathBuf;

use bagel_core::Error;
use bagel_core::files;
use bagel_core::library::{self, Item, ItemInput, KINDS};
use bagel_core::links::Owner;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{LibraryPage, Mode, kind_icon, kind_name};
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

/// What the form would save for an item as it is now.
pub(super) fn input_of(it: &Item) -> ItemInput {
    ItemInput {
        kind: it.kind.clone(),
        title: it.title.clone(),
        creators: it.creators.clone(),
        year: it.year,
        url: it.url.clone(),
        file: it.file.clone(),
        notes: it.notes.clone(),
        keywords: it.keywords.clone(),
    }
}

impl LibraryPage {
    pub(super) fn open_form(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.save_notes(cx);
        let it = match mode {
            Mode::Edit(_) => self.selected.clone(),
            _ => None,
        };
        let values = it.as_ref().map_or_else(
            || [const { String::new() }; 5],
            |i| {
                [
                    i.title.clone(),
                    i.creators.clone().unwrap_or_default(),
                    i.year.map(|y| y.to_string()).unwrap_or_default(),
                    i.url.clone().unwrap_or_default(),
                    i.keywords.join(", "),
                ]
            },
        );
        for (input, v) in self.fields.iter().zip(values) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        let notes = it
            .as_ref()
            .and_then(|i| i.notes.clone())
            .unwrap_or_default();
        self.form_notes
            .update(cx, |s, cx| s.set_value(notes, window, cx));
        self.kind = it
            .as_ref()
            .and_then(|i| KINDS.iter().position(|k| *k == i.kind))
            .unwrap_or(0);
        self.file = it.and_then(|i| i.file);
        self.form_course = match mode {
            Mode::Edit(_) => self
                .used_in
                .iter()
                .find(|u| u.at.assessment_id.is_none())
                .and_then(|u| u.at.course_id),
            _ => None,
        };
        self.file_action = 0;
        self.file_sub = 0;
        self.mode = mode;
        self.problem = None;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, creators, year, url, keywords] = self
            .fields
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let conn = db(cx);
        let target_course = self.form_course;
        let file_action = self.file_action;
        let file_sub = self.file_sub;
        let prev_course = match self.mode {
            Mode::Edit(_) => self
                .used_in
                .iter()
                .find(|u| u.at.assessment_id.is_none())
                .and_then(|u| u.at.course_id),
            _ => None,
        };
        let r = (|| -> bagel_core::Result<i64> {
            let year = if year.is_empty() {
                None
            } else {
                Some(year.parse::<i32>().map_err(|_| {
                    Error::Rule(
                        "Enter the year as four digits, for example 2017, or leave it empty."
                            .into(),
                    )
                })?)
            };
            let mut placed: Option<(PathBuf, PathBuf, bool)> = None;
            let final_file = match (&self.file, target_course) {
                (Some(src), Some(cid)) if file_action > 0 && src.is_file() => {
                    let move_it = file_action == 2;
                    let subs = files::subfolders(&conn)?;
                    let sub = subs.get(file_sub).cloned().unwrap_or_default();
                    let dest = files::place(&conn, src, cid, &sub, move_it)?;
                    if dest != *src {
                        placed = Some((src.clone(), dest.clone(), move_it));
                    }
                    Some(dest)
                }
                (f, _) => f.clone(),
            };
            let input = ItemInput {
                kind: KINDS[self.kind].into(),
                title,
                creators: Some(creators),
                year,
                url: Some(url),
                file: final_file,
                notes: Some(self.form_notes.read(cx).value().to_string()),
                keywords: vec![keywords],
            };
            let saved = match self.mode {
                Mode::Edit(id) => library::update_item(&conn, id, &input).map(|()| id),
                _ => library::add_item(&conn, &input),
            };
            let id = match saved {
                Ok(id) => id,
                Err(e) => {
                    if let Some((src, dest, move_it)) = placed {
                        let _ = if move_it {
                            std::fs::rename(&dest, &src)
                        } else {
                            std::fs::remove_file(&dest)
                        };
                    }
                    return Err(e);
                }
            };
            if prev_course != target_course {
                if let Some(old) = prev_course {
                    let _ = library::remove_use(&conn, id, Owner::Course(old));
                }
                if let Some(cid) = target_course {
                    let _ = library::add_use(&conn, id, Owner::Course(cid), None);
                }
            }
            Ok(id)
        })();
        match r {
            Ok(id) => {
                self.load(cx);
                self.select(id, window, cx);
                cx.emit(Nav::Changed);
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        match bagel_core::files::remove_item(&db(cx), id) {
            Ok(()) => {
                let title = self.selected.take().map(|i| i.title).unwrap_or_default();
                self.used_in.clear();
                self.mode = Mode::View;
                self.problem = None;
                self.load(cx);
                cx.emit(Nav::Changed);
                cx.emit(Nav::Say(
                    format!("Deleted '{title}' from the Library.").into(),
                ));
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// Asks for one file, then hands it to `then`.
    pub(super) fn pick_file(
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = paths.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| then(this, file, window, cx))
                .ok();
        })
        .detach();
    }

    fn kinds(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(KINDS.iter().enumerate().map(|(i, k)| {
                let on = i == self.kind;
                div()
                    .id(("kind", i))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(9.))
                    .py(px(2.))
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

    fn course_picker(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.));
        let none_on = self.form_course.is_none();
        row = row.child(
            div()
                .id("course-none")
                .px(px(9.))
                .py(px(2.))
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
                    this.form_course = None;
                    this.file_action = 0;
                    cx.notify();
                })),
        );
        for c in &self.all_courses {
            let cid = c.id;
            let on = self.form_course == Some(cid);
            let (k, fill) = t.hue(ui::hue_of(c.hue.as_deref()));
            row = row.child(
                div()
                    .id(("course-pick", u64::try_from(cid).unwrap_or_default()))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(9.))
                    .py(px(2.))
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
                    .child(c.code.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.form_course = Some(cid);
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn file_placement(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let cid = self.form_course?;
        let file = self.file.as_ref()?;
        let conn = db(cx);
        let dir = files::course_dir(&conn, cid).ok()??;
        if file.starts_with(&dir) {
            return None;
        }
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
        Some(box_row)
    }

    pub(super) fn form(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let editing = match self.mode {
            Mode::Edit(id) => Some(id),
            _ => None,
        };
        let [title, creators, year, url, keywords] = &self.fields;
        let file_text = self.file.as_ref().map_or_else(
            || "No file linked. The file stays where it is; Bagel only links it.".to_owned(),
            |f| f.display().to_string(),
        );
        let file_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ui::ui_icon("file", 15., t.faint))
            .child(ui::muted(file_text, t).flex_grow(1.).truncate())
            .child(
                ui::button("choose-file", Some("folder"), "Choose file", t).on_click(cx.listener(
                    |_, _, w, cx| {
                        Self::pick_file(w, cx, |this, path, _, cx| {
                            this.file = Some(path);
                            cx.notify();
                        });
                    },
                )),
            )
            .when(self.file.is_some(), |r| {
                r.child(
                    ui::ghost("clear-file", None, "Clear", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.file = None;
                            cx.notify();
                        },
                    )),
                )
            });
        ui::panel(t)
            .p(px(14.))
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if editing.is_some() {
                        "Edit item"
                    } else {
                        "Add to the Library"
                    }),
            )
            .child(ui::field("Kind", self.kinds(t, cx), t))
            .when(!self.all_courses.is_empty(), |f| {
                f.child(ui::field("Course", self.course_picker(t, cx), t))
            })
            .child(ui::field("Title", Input::new(title), t))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::field("Authors or publisher", Input::new(creators), t)
                            .flex_grow(1.)
                            .min_w_0(),
                    )
                    .child(
                        ui::field("Year", Input::new(year), t)
                            .w(px(80.))
                            .flex_none(),
                    ),
            )
            .child(ui::field("Link", Input::new(url), t))
            .child(ui::field("File", file_row, t))
            .when_some(self.file_placement(t, cx), |f, p| {
                f.child(ui::field("Course folder", p, t))
            })
            .child(ui::field("Keywords", Input::new(keywords), t))
            .child(ui::field(
                "Notes",
                div()
                    .h(px(80.))
                    .child(Textarea::new(&self.form_notes).h_full()),
                t,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-item", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                    )
                    .child(
                        ui::ghost("cancel-item", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.mode = Mode::View;
                                this.problem = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_grow(1.))
                    .when_some(editing, |r, id| {
                        r.child(
                            ui::ghost("delete-item", None, "Delete", t)
                                .on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))),
                        )
                    }),
            )
    }
}
