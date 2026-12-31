//! Removing a course or project, with its folder or without, and merging one that was added twice.

use std::path::PathBuf;

use bagel_core::{courses, files, links};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

use super::CoursePage;
use crate::screens::count;
use crate::screens::files::short_path;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

/// Remove was clicked: what would go with it.
pub(super) struct Removing {
    assessments: usize,
    /// The course's own folder.
    folder: Option<PathBuf>,
    /// How many files are in it, once counted.
    files: Option<usize>,
}

impl CoursePage {
    /// The first click on Remove: asks, saying what goes with it.
    fn ask_remove(&mut self, cx: &mut Context<Self>) {
        let (conn, id) = (db(cx), self.id());
        let read = courses::assessment_count(&conn, id)
            .and_then(|n| Ok((n, files::removable_folder(&conn, id)?)));
        match read {
            Ok((assessments, folder)) => {
                if let Some(dir) = folder.clone() {
                    // a large folder, or one in a cloud drive, takes a while
                    let count = cx.background_spawn(async move { links::walk(&dir).len() });
                    cx.spawn(async move |this, cx| {
                        let n = count.await;
                        this.update(cx, |this, cx| {
                            if let Some(r) = this.confirm_remove.as_mut() {
                                r.files = Some(n);
                                cx.notify();
                            }
                        })
                        .ok();
                    })
                    .detach();
                }
                self.confirm_remove = Some(Removing {
                    assessments,
                    folder,
                    files: None,
                });
            }
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn remove(&mut self, with_folder: bool, cx: &mut Context<Self>) {
        let (back, what) = if self.is_project() {
            (Route::Projects, "Project removed")
        } else {
            (Route::Courses, "Course removed")
        };
        let id = self.id();
        let kept = self
            .confirm_remove
            .as_ref()
            .and_then(|r| r.folder.as_ref())
            .map(|d| format!("{what}. Its folder {} stays.", short_path(d)));
        let gone = |c: &_| {
            if with_folder {
                files::remove_course(c, id, true)
            } else {
                courses::remove_course(c, id, true).map(|()| kept)
            }
        };
        match crate::undo::record(what, cx, gone) {
            Ok(note) => {
                self.course = None;
                cx.emit(Nav::Changed);
                cx.emit(note.map_or(Nav::Go(back), |n| Nav::GoSay(back, n.into())));
            }
            Err(e) => self.fail(e, cx),
        }
    }

    /// "Remove course", then a question that says what goes with it.
    pub(super) fn remove_row(&self, label: &str, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let Some(r) = &self.confirm_remove else {
            return div().child(
                ui::ghost("remove-c", None, label, t)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_remove(cx))),
            );
        };
        let (red, _) = t.hue(crate::theme::Hue::Red);
        let mut question = if r.assessments > 0 {
            let (what, marks) = if self.is_project() {
                ("deadline", "")
            } else {
                ("assessment", "marks and ")
            };
            let all = count(r.assessments, what);
            format!("{label}? Its {all} and their {marks}links go too.")
        } else {
            format!("{label}? Its links go too.")
        };
        if let Some(dir) = &r.folder {
            let holds = r
                .files
                .map_or_else(|| "its files".to_owned(), |n| count(n, "file"));
            question = format!("{question} Its folder {} holds {holds}.", short_path(dir));
        }
        let has_folder = r.folder.is_some();
        let keep_folder = if has_folder {
            "Remove, keep the folder"
        } else {
            "Remove"
        };
        div()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(red)
                    .child(question),
            )
            .child(
                ui::button("remove-all", None, keep_folder, t)
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(!has_folder, cx))),
            )
            .when(has_folder, |d| {
                d.child(
                    ui::ghost("remove-folder", None, "Remove, folder to Trash", t)
                        .on_click(cx.listener(|this, _, _, cx| this.remove(true, cx))),
                )
            })
            .child(
                ui::ghost("remove-keep", None, "Cancel", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm_remove = None;
                        cx.notify();
                    },
                )),
            )
    }

    /// For "COMP1080 (2)", as sync names a course that was added on two computers.
    pub(super) fn merge_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.id();
        let (into, name) = files::twin(&db(cx), files::Folder::Course(id)).ok()??;
        let label = format!("Merge into {name}");
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(ui::muted(
                    format!(
                        "Added twice? Everything in here goes to {name}, and this one is removed."
                    ),
                    t,
                ))
                .child(ui::ghost("merge-c", None, &label, t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        // it closes the panel, so what is typed there is asked about first
                        if !this.close(cx) {
                            return;
                        }
                        let merge = |c: &_| files::merge_course(c, id, into);
                        match crate::undo::record("Courses merged", cx, merge) {
                            Ok(note) => {
                                this.course = None;
                                cx.emit(Nav::Changed);
                                let said = note.unwrap_or_else(|| format!("Merged into {name}."));
                                cx.emit(Nav::GoSay(Route::Course(into), said.into()));
                            }
                            Err(e) => this.fail(e, cx),
                        }
                    },
                ))),
        )
    }
}
