//! The course's folder in the organised University folder: where it is, Open folder, Add file
//! (copied or moved into a subfolder, then linked), and renaming the folder after the code changes.

use std::path::Path;

use bagel_core::files::adopt;
use bagel_core::files::{self, Folder};
use bagel_core::links::{self, Owner};
use bagel_core::rusqlite::Connection;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::CoursePage;
use super::gone::in_root;
use crate::screens::files::place_then;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursePage {
    /// Asks before adding anything from bagel-course.txt; with nothing new, says so at once.
    fn ask_reread(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let rows = adopt::file_of(&conn, self.id())
            .and_then(|(dir, f)| adopt::look(&conn, self.id(), &dir, &f))
            .map(|a| a.news);
        match rows {
            Ok(rows) if rows.is_empty() => self.reread(cx),
            Ok(rows) => {
                self.problem = None;
                self.pending_read = Some(rows.join(", "));
                cx.notify();
            }
            Err(e) => self.done(Err(e), cx),
        }
    }

    fn reread_question(new: &str, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(ui::muted(
                format!(
                    "New in {}: {new}. An assessment you renamed in Bagel is listed as new; adding it again counts it twice.",
                    adopt::COURSE_FILE
                ),
                t,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("reread-add", Some("plus"), "Add these", t)
                            .on_click(cx.listener(|this, _, _, cx| this.reread(cx))),
                    )
                    .child(ui::ghost("reread-cancel", None, "Cancel", t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.pending_read = None;
                            cx.notify();
                        }),
                    )),
            )
    }

    /// Reads bagel-course.txt again; what it couldn't use shows on the page.
    fn reread(&mut self, cx: &mut Context<Self>) {
        self.pending_read = None;
        let r = adopt::reread(&db(cx), self.id());
        let added = r.as_ref().ok().cloned();
        self.done(r.map(|_| ()), cx);
        let Some(added) = added else { return };
        let from_file = added.from_files();
        let said = if from_file.is_empty() {
            format!("Nothing new in {}.", adopt::COURSE_FILE)
        } else {
            format!("Added {from_file}.")
        };
        if !added.problems.is_empty() {
            self.problem = Some(
                bagel_core::Error::Rule(format!("{said} Skipped: {}", added.problems.join(" · ")))
                    .into(),
            );
        }
        cx.emit(Nav::Say(said.into()));
    }

    fn pick_file(window: &mut Window, cx: &mut Context<Self>) {
        crate::pick::here(true, "Choose", window, cx, |this, p, _, cx| {
            this.pending_file = Some(p);
            cx.notify();
        });
    }

    fn put(&mut self, move_it: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.pending_file.take() else {
            return;
        };
        let conn = db(cx);
        let id = self.id();
        let placing = files::course_subfolders(&conn, id).and_then(|subs| {
            let sub = subs.get(self.sub).cloned().unwrap_or_default();
            files::placing(&conn, &file, id, &sub, move_it)
        });
        let placing = match placing {
            Ok(placing) => placing,
            Err(e) => return self.done(Err(e), cx),
        };
        cx.notify();
        let from = file.clone();
        let link = move |conn: &Connection, dest: &Path| {
            // the course may have had it linked where it was: that link followed the file
            let mine = links::links(conn, Owner::Course(id))?;
            let had = mine.iter().any(|l| links::same_place(&l.path, dest));
            let added = if dest != file && had {
                None
            } else {
                Some(links::add_link(
                    conn,
                    Owner::Course(id),
                    "file",
                    dest,
                    None,
                )?)
            };
            Ok((dest.to_path_buf(), added))
        };
        place_then(placing, window, cx, link, move |this, r, _, cx| {
            let r = r.map(|(dest, added)| {
                // a copy is taken away with Remove beside it
                if !move_it || dest == from {
                    return;
                }
                crate::undo::offer("File moved", cx, move |conn| {
                    files::move_back(conn, &from, &dest)?;
                    if let Some(id) = added {
                        links::remove_link(conn, id)?;
                    }
                    Ok(None)
                });
            });
            this.done(r, cx);
        });
    }

    /// Shown above the course's links when Bagel organises a University folder.
    #[allow(clippy::too_many_lines)] // the bar, then its rename and Add file rows
    pub(super) fn folder_bar(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        if let Some(gone) = self.gone_bar(t, cx) {
            return gone;
        }
        let conn = db(cx);
        let dir = match files::course_dir(&conn, self.id()) {
            Ok(Some(dir)) => dir,
            Ok(None) => return div(),
            // no name is chosen for its folder while the University folder is away
            Err(e) => return ui::panel(t).p(px(10.)).child(ui::muted(e.to_string(), t)),
        };
        let code = self.course.as_ref().map(|c| files::folder_name(&c.code));
        let current = dir.file_name().map(|n| n.to_string_lossy().into_owned());
        // an adopted folder such as "ELEC 1010SEF" is the same code; only a real change asks, and
        // not while another course has this folder too
        let rename = code.filter(|c| {
            current.as_deref().is_none_or(|cur| {
                bagel_core::courses::normalise_code(files::plain_name(cur))
                    != bagel_core::courses::normalise_code(c)
            }) && !files::folder_shared(&conn, Folder::Course(self.id())).unwrap_or(true)
        });
        let shown = in_root(files::root(&conn).ok().flatten().as_deref(), &dir);
        let mut bar = ui::panel(t).p(px(10.)).gap(px(8.)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(ui::ui_icon("folder", 15., t.faint))
                .child(
                    div()
                        .flex_grow(1.)
                        .min_w_0()
                        .child(ui::muted(format!("Course folder · {}", shown.display()), t)),
                )
                .child(
                    ui::ghost("open-folder", Some("ext"), "Open folder", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            // not made again while the University folder is away
                            let dir = files::ensure_course(&db(cx), this.id());
                            match dir {
                                Ok(Some(dir)) => cx.open_with_system(&dir),
                                Ok(None) => {}
                                Err(e) => this.done(Err(e), cx),
                            }
                        },
                    )),
                )
                .when(dir.join(adopt::COURSE_FILE).exists(), |b| {
                    b.child(
                        ui::ghost("reread", Some("sync"), "Read bagel-course.txt", t)
                            .on_click(cx.listener(|this, _, _, cx| this.ask_reread(cx))),
                    )
                })
                .child(
                    ui::ghost("add-from-lib", Some("library"), "Add from Library", t)
                        .on_click(cx.listener(|this, _, w, cx| this.open_library_picker(w, cx))),
                )
                .child(
                    ui::ghost("add-file", Some("plus"), "Add file", t)
                        .on_click(cx.listener(|_, _, w, cx| Self::pick_file(w, cx))),
                ),
        );
        if let Some(new) = &self.pending_read {
            bar = bar.child(Self::reread_question(new, t, cx));
        }
        if let Some(new) = rename {
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).min_w_0().child(ui::muted(
                        format!(
                            "The course code changed; the folder is still called {}.",
                            current.unwrap_or_default()
                        ),
                        t,
                    )))
                    .child(
                        ui::ghost("rename-folder", None, &format!("Rename folder to {new}"), t)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let r =
                                    files::rename_folder(&db(cx), Folder::Course(this.id()), &new);
                                this.done(r.map(|_| ()), cx);
                            })),
                    ),
            );
        }
        let Some(file) = self.pending_file.as_ref() else {
            return bar;
        };
        let subs = files::course_subfolders(&conn, self.id()).unwrap_or_default();
        let name = file
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let me = cx.entity();
        let names: Vec<&str> = subs.iter().map(String::as_str).collect();
        let pick = ui::seg(
            "put-sub",
            &names,
            self.sub.min(subs.len().saturating_sub(1)),
            t,
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.sub = i;
                    cx.notify();
                });
            },
        );
        let warn = files::name_problem(&name)
            .map(|clean| format!("“{name}” may not sync to every drive; {clean} would."));
        let sub = subs.get(self.sub).map_or_default(|s| files::folder_name(s));
        let long = match files::check_path(&dir.join(sub).join(&name)) {
            Ok(warn) => warn,
            Err(e) => Some(e.to_string()),
        };
        bar.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(ui::muted(format!("Put {name} in"), t))
                .child(pick)
                .child(div().flex_grow(1.))
                .child(
                    ui::button("copy-in", None, "Copy in", t)
                        .on_click(cx.listener(|this, _, w, cx| this.put(false, w, cx))),
                )
                .child(
                    ui::ghost("move-in", None, "Move in", t)
                        .on_click(cx.listener(|this, _, w, cx| this.put(true, w, cx))),
                )
                .child(
                    ui::ghost("put-cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.pending_file = None;
                            cx.notify();
                        },
                    )),
                ),
        )
        .children([warn, long].into_iter().flatten().map(|w| ui::muted(w, t)))
    }
}
