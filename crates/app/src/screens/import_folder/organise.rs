//! The import's last step and what it did.

use std::fmt::Write as _;

use bagel_core::files::{self, adopt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::ImportFolder;
use super::steps::question;
use crate::screens::main_column;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

impl ImportFolder {
    pub(super) fn organise_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let home = (self.home.as_deref()).map(crate::screens::files::short_path);
        // organised already: it goes on, nothing to ask
        let same = home.is_some() && self.stands == adopt::Root::Same;
        let elsewhere = home.filter(|_| self.stands == adopt::Root::Other);
        let (yes, no) = match &elsewhere {
            Some(home) => (
                "Organise this folder instead",
                format!("Keep organising {home}"),
            ),
            None => ("Yes, organise it", "No, just link the folders".to_owned()),
        };
        // a term's folder in a year's folder, or no term's at all
        let apart =
            (self.terms.iter()).any(|t| t.found.folder.is_empty() || t.found.folder.contains('/'));
        let why = match &elsewhere {
            Some(home) if self.organise => format!(
                "New files go here from now on, and courses you already have get new folders here. {home} is left as it is, with the files in it."
            ),
            Some(home) => format!(
                "The imported courses and projects link to their folders here. New files you add still go to {home}."
            ),
            None if self.organise && apart => "Bagel makes its own folder for each term (Y1T1), and new files go there. The folders you have stay where they are, linked to their courses.".to_owned(),
            None if self.organise => "New terms and courses you add get a folder here, and Add file on a course puts files in it. Existing folders keep their names.".to_owned(),
            None => "Each course and project links to its folder where it is. You can turn organising on later in Settings.".to_owned(),
        };
        let a = &self.shown;
        let many = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let mut ready = format!(
            "Ready to add {}, {} and {}.",
            many(a.terms, "term"),
            many(a.courses, "course"),
            many(a.projects, "project")
        );
        if a.matched > 0 {
            let _ = write!(ready, " {} already in Bagel.", a.matched);
        }
        let files = a.from_files();
        if !files.is_empty() {
            let _ = write!(ready, " From {} files: {files}.", adopt::COURSE_FILE);
        }
        let refused =
            (!a.problems.is_empty()).then(|| format!("Can't use: {}", a.problems.join(" \u{b7} ")));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question(
                if same {
                    "Bagel organises this folder"
                } else {
                    "Should Bagel organise this folder from now on?"
                },
                t,
            ))
            .when(!same, |c| {
                c.child(div().flex().child(ui::seg(
                    "organise",
                    &[yes, no.as_str()],
                    usize::from(!self.organise),
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.organise = i == 0;
                            this.look_again(cx);
                        });
                    },
                )))
            })
            .child(ui::muted(why, t))
            .when(self.organise, |c| c.children(self.subfolder_choice(t, cx)))
            .child(div().h(px(1.)).bg(t.line))
            .child(ui::muted(ready, t))
            .when_some(refused, |c, r| c.child(ui::muted(r, t)))
    }

    /// All the subfolders set in Settings, the first two of them, or none.
    fn subfolder_choice(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let set = files::subfolders(&db(cx)).unwrap_or_default();
        let mut offered = vec![(set.join(", "), 0)];
        if set.len() > 2 {
            offered.push((set[..2].join(", "), 1));
        }
        offered.push(("None".to_owned(), 2));
        let names: Vec<&str> = offered.iter().map(|(n, _)| n.as_str()).collect();
        let at = (offered.iter()).position(|(_, s)| *s == self.subs);
        let picks: Vec<usize> = offered.iter().map(|(_, s)| *s).collect();
        let me = cx.entity();
        (!set.is_empty()).then(|| {
            ui::field(
                "Missing subfolders to add in these course folders (Settings keeps its own list for new courses)",
                div().flex().child(ui::seg(
                    "subs",
                    &names,
                    at.unwrap_or(0),
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.subs = picks[i];
                            cx.notify();
                        });
                    },
                )),
                t,
            )
        })
    }
}

impl ImportFolder {
    /// What the import added and skipped.
    pub(super) fn done_view(
        a: &adopt::Added,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let line = format!(
            "Added {} term{}, {} course{} and {} project{}{}.",
            a.terms,
            if a.terms == 1 { "" } else { "s" },
            a.courses,
            if a.courses == 1 { "" } else { "s" },
            a.projects,
            if a.projects == 1 { "" } else { "s" },
            if a.matched > 0 {
                format!("; {} already in Bagel got their folders", a.matched)
            } else {
                String::new()
            }
        );
        let from_files = Some(a.from_files())
            .filter(|l| !l.is_empty())
            .map(|l| format!("From {} files: {l}.", adopt::COURSE_FILE));
        let setup: Vec<String> = [
            a.grading.then(|| "the grading system".to_owned()),
            (a.dated > 0).then(|| {
                format!(
                    "dates for {} term{}",
                    a.dated,
                    if a.dated == 1 { "" } else { "s" }
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let setup = (!setup.is_empty())
            .then(|| format!("From {}: {}.", adopt::SETUP_FILE, setup.join(" and ")));
        let skipped =
            (!a.problems.is_empty()).then(|| format!("Skipped: {}", a.problems.join(" · ")));
        main_column()
                .child(crate::screens::heading("Import a folder", "", t))
                .child(
                    ui::panel(t)
                        .p(px(16.))
                        .gap(px(10.))
                        .child(question("Done", t))
                        .child(ui::muted(line, t))
                        .when_some(setup, |c, l| c.child(ui::muted(l, t)))
                        .when_some(from_files, |c, l| c.child(ui::muted(l, t)))
                        .when_some(skipped, |c, l| c.child(ui::muted(l, t)))
                        .child(ui::muted(
                            "Check each term's dates on the Courses page, and add what is missing from each course outline.",
                            t,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::button("to-courses", None, "Go to Courses", t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Courses))),
                                ))
                                .child(ui::ghost("to-projects", None, "Go to Projects", t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Projects))),
                                )),
                        ),
                )
                .into_any_element()
    }
}
