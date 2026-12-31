//! Adding and editing an item: kind, title, creators, year, link, file, keywords and notes; and
//! deleting one, where the core refuses while the entry is still in a project's `.bib`.

use std::path::{Path, PathBuf};

use bagel_core::files::{self, Placing};
use bagel_core::library;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, FontWeight, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{LibraryPage, Mode, keep};
use crate::shell::{Db, Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl LibraryPage {
    /// Opens the form for a new item or the selected one, with what was typed in it if a page before
    /// was left without saving.
    pub(super) fn open_form(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.save_notes(window, cx);
        self.confirm_delete = false;
        let it = match mode {
            Mode::Edit(_) => self.selected.as_ref(),
            _ => None,
        };
        let saved = self.draft_of(mode, it);
        self.fill(saved, window, cx);
        self.opened = Some(self.draft(cx));
        self.placing = false;
        self.closing.keep();
        self.fields[0].update(cx, |s, cx| s.focus(window, cx));
        self.back = false;
        self.fill_waiting(window, cx);
        cx.notify();
    }

    fn close_form(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = Mode::View;
        self.placing = false;
        self.problem = None;
        cx.notify();
    }

    /// Escape answers the innermost thing open, and asks before it drops what was typed.
    fn escape_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unchanged = !self.unsaved(cx);
        if !std::mem::take(&mut self.confirm_delete) && self.closing.may_close_if(unchanged) {
            self.close_form(window, cx);
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.placing {
            return;
        }
        let course = self.file_course(cx).map(|c| c.0);
        let (Some(src), Some(course)) = (self.file.clone(), course) else {
            return self.write(None, window, cx);
        };
        // `file_course` is none where the choice isn't shown
        if self.file_action == 0 || !src.is_file() {
            return self.write(None, window, cx);
        }
        let conn = db(cx);
        // a form that can't be saved is said before its file is copied
        let placing = self.draft(cx).input().and_then(|_| {
            let subs = files::subfolders(&conn)?;
            let sub = subs.get(self.file_sub).cloned().unwrap_or_default();
            files::placing(&conn, &src, course, &sub, self.file_action == 2)
        });
        let placing = match placing {
            Ok(placing) => placing,
            Err(e) => {
                self.problem = Some(e.into());
                return cx.notify();
            }
        };
        self.placing = true;
        self.problem = None;
        cx.emit(Nav::Say("Putting the file in its folder…".into()));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let work = placing.clone();
            let carried = cx.background_spawn(async move { work.carry() }).await;
            let dest = carried.as_ref().ok().cloned();
            let taken = this.update_in(cx, |this, window, cx| {
                // the form was closed, or has another file now
                if !this.placing || this.file.as_ref() != Some(&src) || !cx.has_global::<Db>() {
                    return false;
                }
                this.placing = false;
                cx.emit(Nav::Say(gpui_kit::SharedString::default()));
                match carried {
                    Ok(dest) => this.write(Some((&placing, &dest)), window, cx),
                    Err(e) => {
                        this.problem = Some(e.into());
                        cx.notify();
                    }
                }
                true
            });
            if let (Some(dest), Ok(false) | Err(_)) = (dest, taken)
                && let Err(e) = placing.put_back(&dest)
            {
                tracing::error!(original = e.original(), "a file wasn't put back");
            }
        })
        .detach();
    }

    /// Saves the form, with the file where it was `placed`.
    fn write(
        &mut self,
        placed: Option<(&Placing, &Path)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = self.draft(cx);
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<(i64, Option<String>)> {
            if let Some((placing, dest)) = placed {
                placing.keep(&conn, dest)?;
            }
            let undo = |e| match placed {
                Some((placing, dest)) => placing.undo(&conn, e, dest),
                None => e,
            };
            let mut input = draft.input().map_err(undo)?;
            if let Some((_, dest)) = placed {
                input.file = Some(dest.to_path_buf());
            }
            // the item, its entry and its course are saved together or not at all
            let saved = (|| {
                let opened = self.opened.as_ref().map(keep::Draft::input).transpose()?;
                let tx = conn.unchecked_transaction()?;
                let editing = match self.mode {
                    Mode::Edit(id) => opened.as_ref().map(|was| (id, was)),
                    _ => None,
                };
                let (id, followed) =
                    library::save_item(&conn, editing, &input, &draft.bib_was, &draft.bibtex)?;
                draft.save_courses(&conn, id, editing.and(self.opened.as_ref()))?;
                tx.commit()?;
                Ok((id, followed))
            })();
            saved.map_err(undo)
        })();
        match r {
            Ok((id, followed)) => {
                self.mode = Mode::View;
                self.load(cx);
                self.select(id, window, cx);
                cx.emit(Nav::Changed);
                if let Some(file) = followed {
                    cx.emit(Nav::Say(
                        format!(
                            "Saved, but the BibTeX now follows {file}. Change it there in Spectrum."
                        )
                        .into(),
                    ));
                }
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        match crate::undo::record("Library item deleted", cx, |c| {
            bagel_core::files::remove_item(c, id)
        }) {
            Ok(()) => {
                self.selected = None;
                self.used_in.clear();
                self.mode = Mode::View;
                self.problem = None;
                self.load(cx);
                cx.emit(Nav::Changed);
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

    /// The `.bib` that holds the item's entry.
    fn followed(&self) -> Option<&str> {
        self.used_in
            .iter()
            .filter(|u| u.at.in_bib)
            .find_map(|u| u.at.bib_file.as_deref())
    }

    /// The item's BibTeX entry, or why it can't be changed here.
    fn bib_field(&self, t: &BagelTheme) -> Div {
        match self.followed() {
            Some(file) => ui::field(
                "BibTeX",
                ui::muted(
                    format!(
                        "The entry follows {file}. Change it there in Spectrum: when it changes, the title, authors, year and link here follow it."
                    ),
                    t,
                ),
                t,
            ),
            None => ui::field(
                "BibTeX · a change here also sets the title, authors, year and link. A change to those doesn't change it.",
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
        crate::form::keys(ui::panel(t), Self::save, Self::escape_form, cx)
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
            // an item deleted while its form was open is added again with its entry
            .when(editing.is_some() || self.back, |f| {
                f.child(self.bib_field(t))
            })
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
                            |this, _, w, cx| this.close_form(w, cx),
                        )),
                    )
                    .when_some(editing, |r, id| {
                        r.child(self.delete_row(id, t, cx).flex_1().min_w_0())
                    }),
            )
            .children(self.closing.question(
                t,
                Self::close_form,
                |this, _, _| this.closing.keep(),
                cx,
            ))
    }
}
