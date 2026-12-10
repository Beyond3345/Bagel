//! Settings › Files: the base folder links are stored against and, when the user chooses, the
//! organised University folder made inside it (term, course and subfolders).

use std::path::{Path, PathBuf};

use bagel_core::{files, settings};
use gpui_kit::{
    Context, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _, Styled as _,
    Window, div,
};

use super::{Opt, SettingsPage, opt};
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl SettingsPage {
    pub(super) fn folders(t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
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
            let list = if i == 1 {
                files::CHINESE
            } else {
                files::ENGLISH
            };
            let conn = db(cx);
            let r = files::set_subfolders(&conn, &list.map(String::from))
                .and_then(|()| files::ensure_all(&conn).map(|_| ()));
            this.done(r, cx);
        });
        vec![
            opt(
                "Import a folder",
                "Already keep your work in term folders (Y1T1, Y1T2…)? Bagel reads them and asks what each folder is: courses, societies, projects. Nothing is moved.",
                ui::button("import-folder", Some("folder"), "Import a folder", t).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.emit(crate::shell::Nav::Go(crate::shell::Route::ImportFolder));
                    }),
                ),
            ),
            opt(
                "University folder",
                folder_about,
                ui::button("base", Some("folder"), "Choose folder", t)
                    .on_click(cx.listener(|_, _, window, cx| Self::choose_base(None, window, cx))),
            ),
            opt(
                "Files",
                if on {
                    "Organised: Bagel makes a folder for each term and course (Y1T2 › COMP1080ABC › Lectures). Add file on a course copies or moves a file there. Bagel never deletes a folder."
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
                format!("Made in every course folder: {}.", subs.join(", ")),
                div().flex().child(ui::seg(
                    "subs",
                    &["English", "中文"],
                    usize::from(chinese),
                    t,
                    names,
                )),
            ),
        ]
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
                self.done(r, cx);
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
            let Some(p) = p.into_iter().next() else { return };
            this.update(cx, |this, cx| {
                let conn = db(cx);
                let on = organise.unwrap_or(files::organising(&conn).unwrap_or(false));
                let r = if on {
                    let subs = files::subfolders(&conn).unwrap_or_default();
                    files::turn_on(&conn, &p, &subs)
                } else {
                    match p.to_str() {
                        Some(s) => settings::set(&conn, settings::BASE_FOLDER, Some(s)),
                        None => Err(bagel_core::Error::Rule("That folder's name has characters that aren't valid text. Choose another.".into())),
                    }
                };
                this.done(r, cx);
            })
            .ok();
        })
        .detach();
    }
}
