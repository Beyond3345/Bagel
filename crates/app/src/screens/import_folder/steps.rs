//! The import's five questions, one view each.

use bagel_core::files::{self, adopt};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{ImportFolder, OTHER};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl ImportFolder {
    pub(super) fn step_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        match self.step {
            0 => self.folder_step(t, cx),
            1 => self.terms_step(t, cx),
            2 => self.courses_step(t, cx),
            3 => self.others_step(t, cx),
            _ => self.organise_step(t, cx),
        }
    }

    fn folder_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("Which folder holds your university work?", t))
            .child(ui::muted(
                "Bagel reads its term folders (Y1T1, Y1T2, Y2T1…) and the folders inside them. Nothing is moved or renamed.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        ui::button("choose-root", Some("folder"), "Choose folder", t)
                            .on_click(cx.listener(|_, _, w, cx| Self::choose(w, cx))),
                    )
                    .child(ui::muted(
                        self.root.as_deref().map_or_else(
                            || "No folder chosen".to_owned(),
                            crate::screens::files::short_path,
                        ),
                        t,
                    )),
            )
    }

    fn terms_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("What is each term called?", t))
            .child(ui::muted(
                "Bagel suggests names from the folder names. A term already in Bagel with the same year and name is used, not added twice. Dates come from bagel-setup.txt when the folder has one, or can be set later on the Courses page.",
                t,
            ))
            .children(self.setup_notes(t, cx));
        for (i, q) in self.terms.iter().enumerate() {
            let n = self.courses.iter().filter(|c| c.term == i).count();
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(70.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(q.found.folder.clone()),
                    )
                    .child(div().w(px(110.)).child(Input::new(&q.year)))
                    .child(div().w(px(140.)).child(Input::new(&q.name)))
                    .child(ui::muted(
                        q.known.as_ref().map_or_else(
                            || format!("{n} course folder{}", if n == 1 { "" } else { "s" }),
                            |k| format!("already in Bagel as {k}"),
                        ),
                        t,
                    )),
            );
            for d in &q.dates_text {
                col = col.child(div().pl(px(78.)).child(ui::muted(d.clone(), t)));
            }
        }
        col
    }

    /// What bagel-setup.txt says about the whole folder: lines that can't be read, and the choice
    /// of its grading system when Bagel has another.
    fn setup_notes(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Vec<Div> {
        let mut out = Vec::new();
        if !self.setup_problems.is_empty() {
            out.push(ui::error_box(
                "setup-problems",
                &bagel_core::Error::Rule(format!(
                    "These lines of {} can't be used. Fix them and choose the folder again, or go on without them. {}",
                    adopt::SETUP_FILE,
                    self.setup_problems.join(" \u{b7} ")
                ))
                .into(),
                false,
                t,
                |_, _| {},
            ));
        }
        if let Some(g) = &self.grading {
            let me = cx.entity();
            let theirs = format!("{} from the folder", g.file.scale.name());
            let ours = (g.now.as_ref()).map_or("Not now".to_owned(), |n| format!("Keep {n}"));
            let mut why = if g.file.bands.is_empty() {
                "WAM averages the marks and has no grade bands: any you have are removed, and letters in the folder's files can't be read.".to_owned()
            } else if !g.bands.is_empty() {
                format!("The folder has other bands: {}.", g.bands.join(", "))
            } else if g.now.is_none() {
                "Letters in the folder's files are read with it.".to_owned()
            } else {
                "Its grade bands replace yours, and letters in the folder's files are read with it."
                    .to_owned()
            };
            if g.graded > 0 {
                why = format!(
                    "{why} {} course{} already in Bagel with a final grade can count differently.",
                    g.graded,
                    if g.graded == 1 { "" } else { "s" }
                );
            }
            out.push(ui::field(
                "Grading system",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().flex().child(ui::seg(
                        "grading",
                        &[theirs.as_str(), ours.as_str()],
                        usize::from(!g.take),
                        t,
                        move |i, _, cx| {
                            me.update(cx, |this, cx| {
                                if let Some(g) = &mut this.grading {
                                    g.take = i == 0;
                                }
                                cx.notify();
                            });
                        },
                    )))
                    .child(ui::muted(why, t)),
                t,
            ));
        }
        out
    }

    fn courses_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("Which of these are courses?", t))
            .child(ui::muted(
                "These folder names look like course codes. Add a name if you like; an empty name uses the code. Each course keeps the folder it has. Each also gets what is new in its bagel-course.txt: icon, colour, target, grade, assessments, marks and files. A final grade marks unfinished assessments as handed in; nothing else you have is changed.",
                t,
            ));
        if !self.unread.is_empty() {
            col = col.child(ui::error_box(
                "unread",
                &bagel_core::Error::Rule(format!(
                    "These files can't be read, so nothing in them is imported. Fix them and choose the folder again, or go on without them. {}",
                    self.unread.join(" ")
                ))
                .into(),
                false,
                t,
                |_, _| {},
            ));
        }
        for (ti, term) in self.terms.iter().enumerate() {
            let rows: Vec<_> = self
                .courses
                .iter()
                .enumerate()
                .filter(|(_, c)| c.term == ti)
                .collect();
            if rows.is_empty() {
                continue;
            }
            col = col.child(ui::label(term.found.folder.clone(), t));
            for (ci, c) in rows {
                let me = cx.entity();
                col = col.child(
                    div()
                        .id(("course-q", ci))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::seg(
                            "add",
                            &["Add", "Skip"],
                            usize::from(!c.add),
                            t,
                            move |i, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.courses[ci].add = i == 0;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(
                            div()
                                .w(px(150.))
                                .min_w_0()
                                .truncate()
                                .child(ui::muted(c.folder.clone(), t)),
                        )
                        .when(c.add, |r| {
                            r.child(div().w(px(120.)).child(Input::new(&c.code)))
                                .child(
                                    div()
                                        .flex_grow(1.)
                                        .min_w(px(140.))
                                        .child(Input::new(&c.name)),
                                )
                                .child(div().w(px(60.)).child(Input::new(&c.credits)))
                        }),
                );
                for n in c.source.notes.iter().filter(|_| c.add) {
                    col = col.child(div().pl(px(120.)).child(ui::muted(n.clone(), t)));
                }
            }
        }
        if self.courses.is_empty() {
            col = col.child(ui::muted(
                "No folder names look like course codes. The next step asks about every folder.",
                t,
            ));
        }
        col
    }

    fn others_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("And these folders?", t))
            .child(ui::muted(
                "A society, project or competition runs across terms: it gets deadlines without weights and links to its folders. A folder that appears in several terms becomes one project with all of them. Skip anything that isn't for Bagel.",
                t,
            ));
        for (oi, o) in self.others.iter().enumerate() {
            let me = cx.entity();
            let terms: Vec<String> = o
                .places
                .iter()
                .map(|p| {
                    p.term.map_or_else(
                        || "top level".to_owned(),
                        |i| self.terms[i].found.folder.clone(),
                    )
                })
                .collect();
            col = col.child(
                div()
                    .id(("other-q", oi))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .w(px(180.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(o.name.clone()),
                            )
                            .child(ui::muted(terms.join(", "), t)),
                    )
                    .child(ui::seg("answer", &OTHER, o.answer, t, move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.others[oi].answer = i;
                            cx.notify();
                        });
                    })),
            );
            // answered "Course": what each place's bagel-course.txt adds
            for (p, term) in o.places.iter().zip(&terms).filter(|_| o.answer == 1) {
                for n in p.source.iter().flat_map(|s| &s.notes) {
                    let n = if terms.len() > 1 {
                        format!("{term}: {n}")
                    } else {
                        n.clone()
                    };
                    col = col.child(div().pl(px(188.)).child(ui::muted(n, t)));
                }
            }
        }
        if self.others.is_empty() {
            col = col.child(ui::muted(
                "Every folder is a course. Nothing else to ask.",
                t,
            ));
        }
        col
    }

    fn organise_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let me2 = cx.entity();
        let set = files::subfolders(&db(cx)).unwrap_or_default().join(", ");
        let (courses, projects) = (
            self.courses.iter().filter(|c| c.add).count()
                + self
                    .others
                    .iter()
                    .filter(|o| o.answer == 1)
                    .map(|o| o.places.len())
                    .sum::<usize>(),
            self.others.iter().filter(|o| o.answer >= 2).count(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("Should Bagel organise this folder from now on?", t))
            .child(div().flex().child(ui::seg(
                "organise",
                &["Yes, organise it", "No, just link the folders"],
                usize::from(!self.organise),
                t,
                move |i, _, cx| {
                    me.update(cx, |this, cx| {
                        this.organise = i == 0;
                        cx.notify();
                    });
                },
            )))
            .child(ui::muted(
                if self.organise {
                    "New terms and courses you add get a folder here, and Add file on a course puts files in it. Existing folders keep their names."
                } else {
                    "Each course and project links to its folder where it is. You can turn organising on later in Settings."
                },
                t,
            ))
            .when(self.organise, |c| {
                c.child(ui::field(
                    "Missing subfolders to add in these course folders (Settings keeps its own list for new courses)",
                    div().flex().child(ui::seg(
                        "subs",
                        &[set.as_str(), "Lectures, Tutorials", "None"],
                        self.subs,
                        t,
                        move |i, _, cx| {
                            me2.update(cx, |this, cx| {
                                this.subs = i;
                                cx.notify();
                            });
                        },
                    )),
                    t,
                ))
            })
            .child(div().h(px(1.)).bg(t.line))
            .child(ui::muted(
                format!(
                    "Ready to add {} term{}, {courses} course{} and {projects} project{} (anything already in Bagel is matched, not repeated).",
                    self.terms.len(),
                    if self.terms.len() == 1 { "" } else { "s" },
                    if courses == 1 { "" } else { "s" },
                    if projects == 1 { "" } else { "s" },
                ),
                t,
            ))
    }
}

/// "Mon 1 Sep to Sat 20 Dec 2025, exams from Tue 9 Dec to Sat 20 Dec 2025".
pub(super) fn dates_line(d: &adopt::TermDates) -> Option<String> {
    let day = crate::screens::short_date;
    let term = match (d.starts, d.ends) {
        (Some(s), Some(e)) => Some(format!("{} to {}", day(s), day(e))),
        (Some(s), None) => Some(format!("Starts {}", day(s))),
        (None, Some(e)) => Some(format!("Ends {}", day(e))),
        (None, None) => None,
    };
    let exams = (d.exams).map(|(s, e)| format!("exams {} to {}", day(s), day(e)));
    let parts: Vec<String> = term.into_iter().chain(exams).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub(super) fn question(text: &str, t: &BagelTheme) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text)
        .child(text.to_owned())
}
