//! Settings › Files: the base folder links are stored against and, when the user chooses, the
//! organised University folder made inside it (term, course and subfolders).

use std::path::{Path, PathBuf};

use bagel_core::{files, links, settings};
use gpui_kit::{
    Context, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// The folder just chosen, and whether Bagel organises it.
pub(super) struct NewBase {
    folder: PathBuf,
    organise: bool,
}

impl SettingsPage {
    pub(super) fn folders(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let base = settings::get(&conn, settings::BASE_FOLDER).ok().flatten();
        let on = files::organising(&conn).unwrap_or(false);
        let subs = files::subfolders(&conn).unwrap_or_default();
        let chinese = subs.first().map(String::as_str) == Some(files::CHINESE[0]);
        let folder_about = base.as_deref().map_or_else(
            || "Choose the folder your university work lives in, such as one inside OneDrive. Links inside it still work on another computer.".to_owned(),
            |b| format!("{}. Links inside it are stored relative to it, so they work on another computer.", short_path(Path::new(b))),
        );
        let mode = Self::pick(cx, |this, i, window, cx| this.organise(i == 1, window, cx));
        let names = Self::pick(cx, |this, i, _, cx| {
            this.subs_pending = Some(i);
            cx.notify();
        });
        let mut out = vec![
            opt(
                "Import a folder",
                "Already keep your work in term folders (Y1T1, Y1T2…)? Bagel reads them and asks what each folder is: courses, societies, projects. Nothing is moved.",
                ui::button("import-folder", Some("folder"), "Import a folder", t).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.emit(crate::shell::Nav::Go(crate::shell::Route::ImportFolder));
                    }),
                ),
            ),
            match (&self.new_base, &base) {
                (Some(new), Some(old)) => Self::moved_question(new, old, t, cx),
                _ => opt(
                    "University folder",
                    folder_about,
                    ui::button("base", Some("folder"), "Choose folder", t).on_click(
                        cx.listener(|_, _, window, cx| Self::choose_base(None, window, cx)),
                    ),
                ),
            },
            opt(
                "Files",
                if on {
                    "Organised: Bagel makes a folder for each term and course (Y1T2 › COMP1080ABC › Lectures). Add file on a course copies or moves a file there. Removing a course moves its folder to the Trash."
                } else {
                    "Linked where they are: files stay where you keep them; Bagel only links to them."
                },
                div().flex().child(ui::seg(
                    "organise",
                    &["Linked where they are", "Organised"],
                    usize::from(on),
                    t,
                    mode,
                )),
            ),
            opt(
                "Course subfolders",
                format!(
                    "Made in each new course folder: {}. Choosing here adds them to every course.",
                    subs.join(", ")
                ),
                div().flex().child(ui::seg(
                    "subs",
                    &["English", "中文"],
                    usize::from(chinese),
                    t,
                    names,
                )),
            ),
        ];
        out.extend(self.subs_pending.map(|i| Self::subs_question(i, t, cx)));
        out
    }

    /// The folders are made in every course at once, and Bagel doesn't take them away again.
    fn subs_question(pick: usize, t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let list = if pick == 1 {
            files::CHINESE
        } else {
            files::ENGLISH
        };
        opt(
            "Change the subfolders?",
            format!(
                "Bagel makes {} in every course folder. The ones there now stay.",
                list.join(", ")
            ),
            div()
                .flex()
                .gap(px(6.))
                .child(
                    ui::ghost("subs-cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.subs_pending = None;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::button("subs-ok", None, "Change", t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.subs_pending = None;
                            let conn = db(cx);
                            let r = files::set_subfolders(&conn, &list.map(String::from))
                                .and_then(|()| files::fill_all(&conn));
                            this.done(r, cx);
                        },
                    )),
                ),
        )
    }

    /// Both folders exist, so only the user knows whether links inside the old one should follow.
    fn moved_question(new: &NewBase, old: &str, t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let answer = |id: &'static str, label: &str, moved: Option<bool>| {
            ui::button(id, None, label, t).on_click(cx.listener(move |this, _, _, cx| {
                let new = this.new_base.take();
                if let (Some(new), Some(moved)) = (new, moved) {
                    this.use_base(&new.folder, new.organise, moved, cx);
                }
                cx.notify();
            }))
        };
        let mut o = opt(
            "Did this folder move, or is it a different one?",
            format!(
                "You chose {}, but {} is still there and has linked files. If it moved, links follow to the new folder. If it's a different folder, they stay with the old one.",
                short_path(&new.folder),
                short_path(Path::new(old)),
            ),
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .pt(px(6.))
                .child(answer("base-moved", "It moved", Some(true)))
                .child(answer("base-other", "It's a different folder", Some(false)))
                .child(answer("base-cancel", "Cancel", None)),
        );
        o.stack = true;
        o
    }

    fn use_base(&mut self, folder: &Path, organise: bool, moved: bool, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = links::set_base(&conn, folder, moved).and_then(|left| {
            if organise {
                files::turn_on(&conn, folder, &files::subfolders(&conn)?)?;
            }
            Ok(left)
        });
        let left = r.as_ref().ok().copied().unwrap_or(0);
        self.done(r.map(|_| ()), cx);
        if let Some(note) = links::left_behind(left) {
            // changing them here would break them on the other computers
            self.problem = Some(bagel_core::Error::Rule(note).into());
        }
    }

    fn organise(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let conn = db(cx);
        if !on {
            let r = files::turn_off(&conn);
            return self.done(r, cx);
        }
        match settings::get(&conn, settings::BASE_FOLDER) {
            Ok(Some(b)) => {
                let subs = files::subfolders(&conn).unwrap_or_default();
                let r = files::turn_on(&conn, &PathBuf::from(b), &subs);
                self.done(r.map(|_| ()), cx);
            }
            Ok(None) => Self::choose_base(Some(true), window, cx),
            Err(e) => self.done(Err(e), cx),
        }
    }

    /// Picks the base folder; `organise` turns organising on with it.
    fn choose_base(organise: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            let Some(p) = p.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                let conn = db(cx);
                let on = organise.unwrap_or(files::organising(&conn).unwrap_or(false));
                let old = settings::get(&conn, settings::BASE_FOLDER).ok().flatten();
                let ask = old.is_some_and(|o| Path::new(&o) != p && Path::new(&o).is_dir())
                    && links::in_base(&conn).unwrap_or(0) > 0;
                if ask {
                    this.problem = None;
                    this.new_base = Some(NewBase {
                        folder: p,
                        organise: on,
                    });
                    return cx.notify();
                }
                this.use_base(&p, on, true, cx);
            })
            .ok();
        })
        .detach();
    }
}
