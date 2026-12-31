//! The import's five questions, one view each.

use bagel_core::files::adopt;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{CourseQ, ImportFolder, OTHER, OtherQ, TermQ};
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
                "Bagel reads its term folders (Y1T1, or Year 1 with Semester 1 in it) and the course folders inside them. Nothing is moved or renamed.",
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
            .when(bagel_core::sync::is_on(&db(cx)).unwrap_or(false), |c| {
                c.child(ui::muted(
                    "Import on one computer only: the others get it through sync.",
                    t,
                ))
            })
    }

    fn terms_step(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(question("What is each term called?", t))
            .child(ui::muted(
                "Bagel suggests names from the folder names. A term already in Bagel with the same year and name is used, not added twice. Dates are optional, but only a term with dates can be the current one. They come from bagel-setup.txt when the folder has one.",
                t,
            ))
            .children(self.setup_notes(t, cx));
        for (i, q) in self.terms.iter().enumerate() {
            col = col.child(self.term_row(i, q, t, cx));
            if !q.dated() {
                let date = |what: &str, i| {
                    let field = div().w(px(116.)).child(Input::new(i));
                    [ui::muted(what.to_owned(), t), field]
                };
                col = col.child(
                    div()
                        .pl(px(TERM + 8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .children(date("Starts", &q.starts))
                        .children(date("Ends", &q.ends)),
                );
            }
            for d in &q.dates_text {
                col = col.child(div().pl(px(TERM + 8.)).child(ui::muted(d.clone(), t)));
            }
        }
        col
    }

    /// A term's folder with its name: as text when Bagel has the term, else to fill in.
    fn term_row(&self, i: usize, q: &TermQ, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let row = div().flex().flex_wrap().items_center().gap(px(8.)).child(
            div()
                .w(px(TERM))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(q.short()),
        );
        let switch = |label: String, other: bool, cx: &mut Context<Self>| {
            ui::ghost(("which-term", i), None, &label, t).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.terms[i].other = other;
                    this.look_again(cx);
                },
            ))
        };
        if let Some(k) = q.known.as_ref().filter(|_| !q.other) {
            return row
                .child(
                    div()
                        .flex_grow(1.)
                        .child(format!("{} · {}", k.year, k.name)),
                )
                .child(ui::muted("already in Bagel", t))
                .child(switch("A different term".into(), true, cx));
        }
        let (year, name) = q.called(cx);
        let had = (self.have.iter()).any(|(hy, hn)| {
            (hy.to_lowercase(), hn.to_lowercase()) == (year.to_lowercase(), name.to_lowercase())
        });
        let inside = self.courses.iter().filter(|c| c.term == i).count();
        let folders = format!(
            "{inside} course folder{}",
            if inside == 1 { "" } else { "s" }
        );
        row.child(div().w(px(150.)).child(Input::new(&q.year)))
            .child(div().w(px(140.)).child(Input::new(&q.name)))
            .child(ui::muted(
                if had {
                    "already in Bagel".to_owned()
                } else {
                    folders
                },
                t,
            ))
            .when_some(q.known.as_ref(), |r, k| {
                r.child(switch(format!("Use {} · {}", k.year, k.name), false, cx))
            })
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
            } else if g.now.is_none() {
                "Letters in the folder's files are read with it.".to_owned()
            } else {
                "Its grade bands replace yours, and letters in the folder's files are read with it."
                    .to_owned()
            };
            if !g.bands.is_empty() {
                why = format!(
                    "{why} The folder has bands of its own: {}.",
                    g.bands.join(", ")
                );
            }
            why += &g.changes;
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
                                this.look_again(cx);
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
        let hidden = |c: &CourseQ| c.quiet || (c.before && !c.add);
        for (ti, term) in self.terms.iter().enumerate() {
            let rows: Vec<_> = self
                .courses
                .iter()
                .enumerate()
                .filter(|(_, c)| c.term == ti && (self.unfold || !hidden(c)))
                .collect();
            if rows.is_empty() {
                continue;
            }
            col = col.child(ui::label(term.short(), t));
            col = col.child(headings(true, t));
            for (ci, c) in rows {
                let me = cx.entity();
                col = col.child(
                    div()
                        .id(("course-q", ci))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().w(px(ANSWER)).flex_none().child(ui::seg(
                            "add",
                            &["Add", "Skip"],
                            usize::from(!c.add),
                            t,
                            move |i, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.courses[ci].add = i == 0;
                                    this.look_again(cx);
                                });
                            },
                        )))
                        .child(
                            div()
                                .w(px(FOLDER))
                                .flex_none()
                                .truncate()
                                .child(ui::muted(c.folder.clone(), t)),
                        )
                        .when(c.add, |r| r.children(fields(c, t))),
                );
                for n in c.notes.iter().filter(|_| c.add) {
                    col = col.child(div().pl(px(ANSWER + 8.)).child(ui::muted(n.clone(), t)));
                }
            }
        }
        let n = self.courses.iter().filter(|c| hidden(c)).count();
        let mut col = col.children(self.fold(n, "already in Bagel or skipped before", t, cx));
        if self.courses.is_empty() {
            col = col.child(ui::muted(
                "No folder names look like course codes. The next step asks about every folder.",
                t,
            ));
        }
        col
    }

    /// "4 folders already in Bagel": the ones an import again has nothing to ask about.
    fn fold(
        &self,
        n: usize,
        what: &str,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        let text = format!("{} {what}", crate::screens::count(n, "folder"));
        let glyph = if self.unfold { "chd" } else { "chr" };
        (n > 0).then(|| {
            ui::ghost("fold", Some(glyph), &text, t).on_click(cx.listener(|this, _, _, cx| {
                this.unfold = !this.unfold;
                cx.notify();
            }))
        })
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
        let hidden = |o: &&OtherQ| o.before && o.answer == 0;
        let shown = self.others.iter().enumerate();
        for (oi, o) in shown.filter(|(_, o)| self.unfold || !hidden(o)) {
            let me = cx.entity();
            // a course is inside a term
            let inside = o.places.iter().all(|p| p.course.is_some());
            let offered: Vec<&str> = (OTHER.iter().copied())
                .filter(|a| inside || *a != "Course")
                .collect();
            let at = o.answer - usize::from(!inside && o.answer > 0);
            let terms: Vec<String> = o
                .places
                .iter()
                .map(|p| {
                    p.term
                        .map_or_else(|| "top level".to_owned(), |i| self.terms[i].short())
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
                    .child(ui::seg("answer", &offered, at, t, move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            // without "Course", the ones after it stand one place earlier
                            this.others[oi].answer = i + usize::from(!inside && i > 0);
                            this.look_again(cx);
                        });
                    })),
            );
            // answered "Course": the same fields as on the Courses step, for each place
            let places = (o.places.iter().zip(&terms)).filter(|_| o.answer == 1);
            for (i, (p, term)) in places.enumerate() {
                let Some(c) = &p.course else { continue };
                if i == 0 {
                    col = col.child(headings(false, t));
                }
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(FOLDER))
                                .flex_none()
                                .truncate()
                                .child(ui::muted(term.clone(), t)),
                        )
                        .children(fields(c, t)),
                );
                for n in &c.notes {
                    col = col.child(div().pl(px(FOLDER + 8.)).child(ui::muted(n.clone(), t)));
                }
            }
        }
        let n = self.others.iter().filter(hidden).count();
        let mut col = col.children(self.fold(n, "skipped before", t, cx));
        if self.others.is_empty() {
            col = col.child(ui::muted(
                "Every folder is a course. Nothing else to ask.",
                t,
            ));
        }
        col
    }
}

impl TermQ {
    /// Its folder, in a narrow place.
    fn short(&self) -> String {
        match self.found.folder.as_str() {
            "" => "At the top".to_owned(),
            f => f.to_owned(),
        }
    }
}

const TERM: f32 = 130.;

/// Widths of a course row, which fits the smallest window's 586 px on one line.
const ANSWER: f32 = 96.;
const FOLDER: f32 = 110.;
const CODE: f32 = 116.;
const CREDITS: f32 = 60.;

/// What stands above the fields of the course rows.
fn headings(answer: bool, t: &BagelTheme) -> Div {
    let name = |s: &str| ui::muted(s.to_owned(), t);
    div()
        .flex()
        .gap(px(8.))
        .when(answer, |r| r.child(div().w(px(ANSWER)).flex_none()))
        .child(
            name(if answer { "Folder" } else { "Term" })
                .w(px(FOLDER))
                .flex_none(),
        )
        .child(name("Code").w(px(CODE)).flex_none())
        .child(name("Name").flex_1())
        .child(name("Credits").w(px(CREDITS)).flex_none())
}

/// Code, name and credits; as text where Bagel has the course already.
fn fields(c: &CourseQ, t: &BagelTheme) -> [Div; 3] {
    let known = c.known.as_ref();
    let text = |s: String| ui::muted(s, t).truncate();
    let input = |i| div().child(Input::new(i));
    [
        match known.filter(|k| k.by_folder) {
            Some(k) => text(k.code.clone()),
            None => input(&c.code),
        }
        .w(px(CODE))
        .flex_none(),
        match known {
            Some(k) => text(k.name.clone()),
            None => input(&c.name),
        }
        .flex_1()
        .min_w_0(),
        match known {
            Some(k) => text(k.credits.to_string()),
            None => input(&c.credits),
        }
        .w(px(CREDITS))
        .flex_none(),
    ]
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
    let word = if term.is_some() { "exams" } else { "Exams" };
    let exams = (d.exams).map(|(s, e)| format!("{word} {} to {}", day(s), day(e)));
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
