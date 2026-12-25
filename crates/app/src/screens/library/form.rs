//! Adding and editing an item: kind, title, creators, year, link, file, keywords and notes; and
//! deleting one, where the core refuses while the entry is still in a project's `.bib`.

use std::path::{Path, PathBuf};

use bagel_core::Error;
use bagel_core::files;
use bagel_core::library::{self, Item, ItemInput, KINDS};
use bagel_core::links::Owner;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{LibraryPage, Mode};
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

/// Takes back a file put in a course folder when saving failed: Bagel's record still has the old
/// place. Says where the file is if that fails too.
pub(super) fn undo_place(e: Error, src: &Path, dest: &Path, moved: bool) -> Error {
    let undone = if moved {
        std::fs::rename(dest, src).or_else(|_| {
            // another disk
            std::fs::copy(dest, src)?;
            std::fs::remove_file(dest)
        })
    } else {
        std::fs::remove_file(dest)
    };
    match undone {
        Ok(()) => e,
        Err(_) => Error::Rule(format!("{e} The file is now at {}.", dest.display())),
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
                    i.year.map_or_default(|y| y.to_string()),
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
        let bibtex = it
            .as_ref()
            .and_then(|i| i.bibtex.clone())
            .unwrap_or_default();
        self.form_bib
            .update(cx, |s, cx| s.set_value(bibtex, window, cx));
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
        self.confirm_delete = false;
        self.back = false;
        self.opened = Some(self.draft(cx));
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
            let bibtex = self.form_bib.read(cx).value();
            // the item, its entry and its course are saved together or not at all
            let saved = (|| {
                let tx = conn.unchecked_transaction()?;
                let id = match self.mode {
                    Mode::Edit(id) => {
                        library::update_item(&conn, id, &input)?;
                        library::set_bibtex(&conn, id, &bibtex)?;
                        id
                    }
                    _ => library::add_item(&conn, &input)?,
                };
                if prev_course != target_course {
                    if let Some(old) = prev_course {
                        library::remove_use(&conn, id, Owner::Course(old))?;
                    }
                    let linked = library::uses(&conn, id)?
                        .iter()
                        .any(|u| u.assessment_id.is_none() && u.course_id == target_course);
                    if let Some(cid) = target_course.filter(|_| !linked) {
                        library::add_use(&conn, id, Owner::Course(cid), None)?;
                    }
                }
                tx.commit()?;
                Ok(id)
            })();
            saved.map_err(|e| match placed {
                Some((src, dest, moved)) => undo_place(e, &src, &dest, moved),
                None => e,
            })
        })();
        match r {
            Ok(id) => {
                self.mode = Mode::View;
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
                let title = self.selected.take().map_or_default(|i| i.title);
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

    /// "Delete", then a question that says what goes with it.
    fn delete_row(&self, id: i64, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(8.));
        if !self.confirm_delete {
            return row.child(
                ui::ghost("delete-item", None, "Delete", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm_delete = true;
                        cx.notify();
                    },
                )),
            );
        }
        let file = self.selected.as_ref().and_then(|i| i.file.clone());
        let organised = files::root(&db(cx)).ok().flatten();
        let what = match file.filter(|f| f.is_file()) {
            None => "Delete this item and its notes?".to_owned(),
            Some(f) => {
                let name = f.file_name().unwrap_or_default().to_string_lossy();
                let then = if organised.is_some_and(|r| f.starts_with(r)) {
                    "goes to the Trash if it is in a course folder and nothing else in Bagel uses it"
                } else {
                    "stays where it is"
                };
                format!("Delete this item and its notes? The file {name} {then}.")
            }
        };
        let (red, _) = t.hue(crate::theme::Hue::Red);
        row.child(
            div()
                .min_w_0()
                .text_size(px(12.))
                .text_color(red)
                .child(what),
        )
        .child(
            ui::button("delete-yes", None, "Delete", t)
                .on_click(cx.listener(move |this, _, _, cx| this.delete(id, cx))),
        )
        .child(
            ui::ghost("delete-no", None, "Keep it", t).on_click(cx.listener(|this, _, _, cx| {
                this.confirm_delete = false;
                cx.notify();
            })),
        )
    }

    /// The item's BibTeX entry, or why it can't be changed here.
    fn bib_field(&self, t: &BagelTheme) -> Div {
        let followed = self
            .used_in
            .iter()
            .filter(|u| u.at.in_bib)
            .find_map(|u| u.at.bib_file.as_deref());
        match followed {
            Some(file) => ui::field(
                "BibTeX",
                ui::muted(
                    format!("The entry follows {file}. Change it there in Spectrum."),
                    t,
                ),
                t,
            ),
            None => ui::field(
                "BibTeX · a change here also sets the title, authors, year and link",
                div()
                    .h(px(110.))
                    .child(Textarea::new(&self.form_bib).h_full()),
                t,
            ),
        }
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
            .when(self.back, |f| {
                f.child(ui::muted(
                    "These changes weren't saved when you left. Save them, or choose Cancel to drop them.",
                    t,
                ))
            })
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
            .when(editing.is_some(), |f| f.child(self.bib_field(t)))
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
                    .when_some(editing, |r, id| {
                        r.child(self.delete_row(id, t, cx).flex_1().min_w_0())
                    }),
            )
    }
}
