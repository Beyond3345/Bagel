//! Settings › Files: the base folder links are stored against and, when the user chooses, the
//! organised University folder made inside it (term, course and subfolders).

use std::path::{Path, PathBuf};

use bagel_core::links::{self, Fit};
use bagel_core::{files, settings};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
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
    /// What Bagel knows of isn't in it; `None` when the question is whether the old one moved.
    unlike: Option<Fit>,
}

impl SettingsPage {
    pub(super) fn folders(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let conn = db(cx);
        let base = settings::get(&conn, settings::BASE_FOLDER).ok().flatten();
        let on = files::organising(&conn).unwrap_or(false);
        let subs = files::subfolders(&conn).unwrap_or_default();
        let is = |list: [&str; 4]| subs.iter().map(String::as_str).eq(list);
        let which = match () {
            () if self.own_subs.is_some() => 2,
            () if is(files::ENGLISH) => 0,
            () if is(files::CHINESE) => 1,
            () => 2,
        };
        let folder_about = base.as_deref().map_or_else(
            || "Choose the folder your university work lives in, such as one inside OneDrive. Links inside it still work on another computer.".to_owned(),
            |b| format!("{}. Links inside it are stored relative to it, so they work on another computer.", short_path(Path::new(b))),
        );
        let mode = Self::pick(cx, |this, i, window, cx| this.organise(i == 1, window, cx));
        let names = Self::pick(cx, |this, i, window, cx| {
            this.own_subs = None;
            this.subs_pending = match i {
                0 => Some(files::ENGLISH.map(String::from).to_vec()),
                1 => Some(files::CHINESE.map(String::from).to_vec()),
                _ => {
                    this.type_subs(window, cx);
                    None
                }
            };
            cx.notify();
        });
        let mut out = vec![
            opt(
                "Import a folder",
                "Already keep your work in folders for each term or course? Bagel reads them and asks what each folder is: courses, societies, projects. Nothing is moved.",
                ui::button("import-folder", Some("folder"), "Import a folder", t).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.emit(crate::shell::Nav::Go(crate::shell::Route::ImportFolder));
                    }),
                ),
            ),
            match (&self.new_base, &base) {
                (Some(new), _) if new.unlike.is_some() => Self::unlike_question(new, t, cx),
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
                    &["English", "中文", "My own"],
                    which,
                    t,
                    names,
                )),
            ),
        ];
        out.extend((self.own_subs.as_ref()).map(|field| Self::own_subs_field(field, t, cx)));
        out.extend((self.subs_pending.as_ref()).map(|list| Self::subs_question(list, t, cx)));
        out
    }

    /// The field for subfolders of the user's own, with the ones there are now.
    fn type_subs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = files::subfolders(&db(cx)).unwrap_or_default().join(", ");
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Lectures, Seminars, Readings")
                .default_value(now)
        });
        field.update(cx, |i, cx| i.focus(window, cx));
        self.own_subs = Some(field);
    }

    fn own_subs_field(field: &Entity<InputState>, t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let read = field.clone();
        let mut o = opt(
            "Your own subfolders",
            "Separate the names with commas. The Lectures and Tutorials tabs of a course show the folders whose name starts with those words; the others are on its Notes and files tab.",
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pt(px(6.))
                .child(div().flex_1().min_w(px(220.)).child(Input::new(field)))
                .child(
                    ui::ghost("own-subs-cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.own_subs = None;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::button("own-subs-ok", None, "Use these", t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let typed = read.read(cx).value().to_string();
                            let list: Vec<String> = typed
                                .split([',', '，', '、', ';', '\n'])
                                .map(str::trim)
                                .filter(|n| !n.is_empty())
                                .map(files::folder_name)
                                .collect();
                            if list.is_empty() {
                                let e = "Give at least one name.".to_owned();
                                return this.done(Err(bagel_core::Error::Rule(e)), cx);
                            }
                            this.problem = None;
                            this.own_subs = None;
                            this.subs_pending = Some(list);
                            cx.notify();
                        },
                    )),
                ),
        );
        o.stack = true;
        o
    }

    /// The folders are made in every course at once, and Bagel doesn't take them away again.
    fn subs_question(list: &[String], t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let chosen = list.to_vec();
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
                            let r = files::set_subfolders(&conn, &chosen)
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

    /// Nothing Bagel has a place for is in the folder: one level too high or low, or another.
    fn unlike_question(new: &NewBase, t: &BagelTheme, cx: &Context<Self>) -> Opt {
        let use_it = |id: &'static str, label: &str, folder: PathBuf, organise: bool| {
            ui::button(id, Some("folder"), label, t).on_click(cx.listener(move |this, _, _, cx| {
                this.new_base = None;
                this.use_base(&folder, organise, true, cx);
            }))
        };
        let mut row = div().flex().flex_wrap().gap(px(8.)).pt(px(6.));
        let about = if let Some(Fit::Instead(dir)) = &new.unlike {
            let at = short_path(dir);
            row = row.child(use_it(
                "base-near",
                &format!("Use {at}"),
                dir.clone(),
                new.organise,
            ));
            format!(
                "Your term folders and linked files are in {at}, not in {}.",
                short_path(&new.folder)
            )
        } else {
            let again = new.organise;
            row = row.child(
                ui::button("base-again", Some("folder"), "Choose another", t).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.new_base = None;
                        Self::choose_base(Some(again), window, cx);
                        cx.notify();
                    }),
                ),
            );
            format!(
                "None of your term folders or linked files are in {}. Choose the same folder as on your other computer: the one with Y1T1 in it.",
                short_path(&new.folder)
            )
        };
        let mut o = opt(
            "Is this your University folder?",
            about,
            row.child(use_it(
                "base-anyway",
                "Use the one I chose",
                new.folder.clone(),
                new.organise,
            ))
            .child(
                ui::ghost("base-unlike-cancel", None, "Cancel", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.new_base = None;
                        cx.notify();
                    },
                )),
            ),
        );
        o.stack = true;
        o
    }

    fn use_base(&mut self, folder: &Path, organise: bool, moved: bool, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = links::set_base(&conn, folder, moved).and_then(|()| {
            if organise {
                files::turn_on(&conn, folder, &files::subfolders(&conn)?)?;
            }
            Ok(())
        });
        self.done(r, cx);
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
        crate::pick::here(false, "Choose", window, cx, move |this, p, _, cx| {
            let conn = db(cx);
            let on = organise.unwrap_or(files::organising(&conn).unwrap_or(false));
            let old = settings::get(&conn, settings::BASE_FOLDER).ok().flatten();
            let different = old
                .as_ref()
                .is_some_and(|o| Path::new(o) != p && Path::new(o).is_dir());
            let unlike = if old.is_some_and(|o| Path::new(&o).is_dir()) {
                None
            } else {
                links::fit(&conn, &p).ok().filter(|f| *f != Fit::Yes)
            };
            let ask = different && links::in_base(&conn).unwrap_or(0) > 0;
            if ask || unlike.is_some() {
                this.problem = None;
                this.new_base = Some(NewBase {
                    folder: p,
                    organise: on,
                    unlike,
                });
                return cx.notify();
            }
            this.use_base(&p, on, true, cx);
        });
    }
}
