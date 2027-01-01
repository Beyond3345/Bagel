//! Several files added to the Library at once: chosen in Add, or dropped on the list. A short list
//! with their titles, one kind and one course for all.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bagel_core::courses::Course;
use bagel_core::library::{self, KINDS};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, hsla, px,
};

use super::pickers::{chip, course_pick, kind_chips};
use super::{LibraryPage, Mode};
use crate::form::{self, Unsaved};
use crate::shell::{Nav, db};
use crate::ui::{self, Problem};

/// Emitted when the sheet closes: the items added, their course, and what was left out.
pub(super) struct Several {
    added: Vec<i64>,
    course: Option<i64>,
}

pub(super) struct SeveralSheet {
    /// Each file and its title.
    files: Vec<(PathBuf, Entity<InputState>)>,
    /// Said when some of what was given isn't listed.
    left_out: Option<String>,
    kind: usize,
    course: Option<i64>,
    /// With what each is called here.
    courses: Vec<(Course, String)>,
    unsaved: Unsaved,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Several> for SeveralSheet {}

/// `Exam_2025-final.pdf` → "Exam 2025-final".
fn title_of(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let title = stem.replace('_', " ");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The files to add, and what to say of the rest: folders, and files the Library links to already.
fn sorted_out(given: &[PathBuf], had: &[PathBuf]) -> (Vec<PathBuf>, Option<String>) {
    let real = |p: &PathBuf| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
    let mut seen: HashSet<PathBuf> = had.iter().map(real).collect();
    let (mut files, mut folders, mut there) = (Vec::new(), 0, 0);
    for p in given {
        if !p.is_file() {
            folders += 1;
        } else if seen.insert(real(p)) {
            files.push(p.clone());
        } else {
            there += 1;
        }
    }
    let mut say = Vec::new();
    match there {
        0 => {}
        1 => say.push("1 file is in the Library already.".to_owned()),
        n => say.push(format!("{n} files are in the Library already.")),
    }
    if folders > 0 {
        say.push("Folders are left out: choose the files in them.".to_owned());
    }
    (files, (!say.is_empty()).then(|| say.join(" ")))
}

impl SeveralSheet {
    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let files: Vec<(PathBuf, String)> = (self.files.iter())
            .map(|(p, title)| (p.clone(), title.read(cx).value().to_string()))
            .collect();
        match library::add_files(&db(cx), &files, KINDS[self.kind], self.course) {
            Ok(added) => cx.emit(Several {
                added,
                course: self.course,
            }),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    fn titles(&self, cx: &Context<Self>) -> Vec<String> {
        let titles = self.files.iter().map(|(_, t)| t.clone());
        form::values(&titles.collect::<Vec<_>>(), cx)
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.titles(cx);
        if self.unsaved.may_close(&now) {
            self.close(window, cx);
        }
        cx.notify();
    }

    #[allow(clippy::unused_self)] // an action of the form
    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(Several {
            added: Vec::new(),
            course: None,
        });
    }
}

impl Render for SeveralSheet {
    #[allow(clippy::too_many_lines)] // the sheet, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let n = self.files.len();
        let rows: Vec<_> = (self.files.iter().enumerate())
            .map(|(i, (path, title))| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                ui::row(&t, i + 1 == n)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(Input::new(title))
                            .child(ui::muted(name.into_owned(), &t).truncate()),
                    )
                    .child(ui::ghost(("leave-out", i), None, "Leave out", &t).on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.files.remove(i);
                            if this.files.is_empty() {
                                this.close(w, cx);
                            }
                            cx.notify();
                        }),
                    ))
            })
            .collect();
        let none = ui::choice(
            div().id("no-course"),
            self.course.is_none(),
            "No course",
            &t,
        );
        let mut courses = div().flex().flex_wrap().gap(px(6.)).child(
            chip(none, self.course.is_none(), None, None, "No course", &t).on_click(cx.listener(
                |this, _, _, cx| {
                    this.course = None;
                    cx.notify();
                },
            )),
        );
        for (c, name) in &self.courses {
            let (id, on) = (c.id, self.course == Some(c.id));
            let el = div().id(("for-course", u64::try_from(id).unwrap_or_default()));
            let el = ui::choice(el, on, name.clone(), &t);
            courses = courses.child(course_pick(el, on, c, name.clone(), &t).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.course = Some(id);
                    cx.notify();
                }),
            ));
        }
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let add = if n == 1 {
            "Add 1 file".to_owned()
        } else {
            format!("Add {n} files")
        };
        let kinds = kind_chips(self.kind, &t, cx, |this: &mut Self, i| this.kind = i);
        let card = ui::panel(&t)
            .w(px(560.))
            .max_w_full()
            .max_h_full()
            .child(
                div()
                    .id("several-body")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(16.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Add files to the Library"),
                    )
                    .child(ui::muted(
                        "The files stay where they are; Bagel only links them.",
                        &t,
                    ))
                    .children(self.left_out.clone().map(|s| ui::muted(s, &t)))
                    .child(ui::field("Kind, for all of them", kinds, &t))
                    .when(!self.courses.is_empty(), |c| {
                        c.child(ui::field("Course, for all of them", courses, &t))
                    })
                    .child(ui::field("Titles", ui::panel(&t).children(rows), &t)),
            )
            // always in sight, however many files
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .when_some(self.problem.as_ref(), |c, p| {
                        c.child(ui::error_box("several-err", p, self.original, &t, toggle))
                    })
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                ui::button("several-add", Some("check"), &add, &t)
                                    .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                            )
                            .child(
                                ui::ghost("several-cancel", None, "Cancel", &t)
                                    .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                            ),
                    )
                    .children(self.unsaved.question(
                        &t,
                        Self::close,
                        |this, _, _| this.unsaved.keep(),
                        cx,
                    )),
            );
        form::keys(div(), Self::save, Self::escape, cx)
            .id("several-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("several-card", window, cx)
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}

impl LibraryPage {
    /// Choose file in the form: one goes into the form, more open the list for several. An item
    /// being edited has one file.
    pub(super) fn choose_files(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (me, mode) = (cx.weak_entity(), self.mode);
        let used = move |files: Vec<PathBuf>, window: &mut Window, cx: &mut gpui_kit::App| {
            let used = me.update(cx, |this, cx| {
                // another item's form may be open by now
                if this.mode != mode {
                    return false;
                }
                match files.as_slice() {
                    [one] => {
                        this.file = Some(one.clone());
                        cx.notify();
                    }
                    many => this.add_several(many, window, cx),
                }
                true
            });
            if !used.unwrap_or_default() {
                crate::pick::unused(window, cx);
            }
        };
        if mode == Mode::Add {
            crate::pick::many(true, "Choose", window, cx, used);
        } else {
            crate::pick::one(true, "Choose", window, cx, move |f, w, cx| {
                used(vec![f], w, cx);
            });
        }
    }

    /// Opens the list for files chosen in the form or dropped on the page.
    pub(super) fn add_several(
        &mut self,
        given: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.several.is_some() || self.same.is_some() || given.is_empty() {
            return;
        }
        let had: Vec<PathBuf> = (self.groups.iter().flat_map(|g| &g.items))
            .filter_map(|i| i.file.clone())
            .collect();
        let (files, left_out) = sorted_out(given, &had);
        if files.is_empty() {
            return cx.emit(Nav::Say(left_out.unwrap_or_default().into()));
        }
        let courses: Vec<(Course, String)> = (self.all_courses.iter())
            .filter(|c| !(c.is_project() && c.archived))
            .map(|c| (c.clone(), self.name(c.id)))
            .collect();
        // chosen from the form: its kind and course hold for all
        let in_form = self.mode == Mode::Add;
        let kind = if in_form { self.kind } else { 0 };
        let course = self.form_courses.first().copied().filter(|_| in_form);
        let files: Vec<(PathBuf, Entity<InputState>)> = (files.into_iter())
            .map(|p| {
                let title = title_of(&p);
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("Title")
                        .default_value(title)
                });
                (p, input)
            })
            .collect();
        let titles = files.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>();
        let sheet = cx.new(|cx| SeveralSheet {
            unsaved: Unsaved::opened(form::values(&titles, cx)),
            files,
            left_out,
            kind,
            course,
            courses,
            problem: None,
            original: false,
        });
        let sub = cx.subscribe_in(&sheet, window, |this, _, e: &Several, window, cx| {
            this.several = None;
            if !e.added.is_empty() {
                this.added_several(e, window, cx);
            }
            cx.notify();
        });
        self.several = Some((sheet, sub));
        cx.notify();
    }

    fn added_several(&mut self, e: &Several, _: &mut Window, cx: &mut Context<Self>) {
        // nothing typed in the form behind it: it has done its work
        let empty = |i: &Entity<InputState>| i.read(cx).value().trim().is_empty();
        if self.mode == Mode::Add
            && self.file.is_none()
            && self.fields.iter().all(empty)
            && self.form_notes.read(cx).value().trim().is_empty()
        {
            self.mode = Mode::View;
        }
        self.load(cx);
        self.open.insert(e.course);
        let ids = e.added.clone();
        let what = match ids.len() {
            1 => "1 file added".to_owned(),
            n => format!("{n} files added"),
        };
        crate::undo::offer(what, cx, move |conn| {
            library::remove_added(conn, &ids).map(|()| None)
        });
        cx.emit(Nav::Changed);
    }
}

/// The sheet over the page, and what listens to it.
pub(super) type Open<S> = Option<(Entity<S>, Subscription)>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_files_are_listed_with_readable_titles() {
        let dir = std::env::temp_dir().join(format!("bagel-several-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Week 1")).unwrap();
        let [a, b] = ["Exam_2025__final.pdf", "b.pdf"].map(|n| {
            std::fs::write(dir.join(n), "x").unwrap();
            dir.join(n)
        });
        let given = [a.clone(), a.clone(), b.clone(), dir.join("Week 1")];
        let (files, say) = sorted_out(&given, &[b]);
        assert_eq!(files, std::slice::from_ref(&a));
        let say = say.unwrap();
        assert!(
            say.contains("2 files are in") && say.contains("Folders"),
            "{say}"
        );
        assert_eq!(title_of(&a), "Exam 2025 final");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
