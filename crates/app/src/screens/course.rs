//! One course: its standing, every assessment in one table, the add row, a pasted-table import,
//! and the icon and colour picker.

mod picker;

use bagel_core::courses::{self, Assessment, AssessmentInput, Course, CourseInput, KINDS};
use bagel_core::grades::{self, Standing};
use bagel_core::{Error, import};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

use super::{main_column, percent};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};
use picker::Picker;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    None,
    Edit,
    Paste,
}

pub struct CoursePage {
    course: Option<Course>,
    list: Vec<Assessment>,
    standing: Option<Standing>,
    kind: Option<usize>,
    add: [Entity<InputState>; 3],
    edit: [Entity<InputState>; 5],
    paste: Entity<TextareaState>,
    panel: Panel,
    /// A pretend score being tried on one "not yet" row; never saved.
    trial: Option<i64>,
    trial_input: Entity<InputState>,
    picker: Option<Entity<Picker>>,
    problem: Option<Problem>,
    original: bool,
    subs: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<Nav> for CoursePage {}

impl CoursePage {
    pub fn new(id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |ph: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let add = [
            input("Title, e.g. Quiz 3", window, cx),
            input("Weight %", window, cx),
            input("Due YYYY-MM-DD", window, cx),
        ];
        let edit =
            ["Code", "Name", "Credits", "Target %", "Final grade"].map(|ph| input(ph, window, cx));
        let paste = cx.new(|cx| TextareaState::new(window, cx).placeholder("Paste the assessment table from the course outline: title, weight and due date on each line."));
        let trial_input = input("Score", window, cx);
        let subs = vec![
            cx.subscribe(&trial_input, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe_in(&add[2], window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                }
            }),
        ];
        let mut me = Self {
            course: None,
            list: Vec::new(),
            standing: None,
            kind: None,
            add,
            edit,
            paste,
            panel: Panel::None,
            trial: None,
            trial_input,
            picker: None,
            problem: None,
            original: false,
            subs,
        };
        me.load(id, cx);
        me
    }

    fn id(&self) -> i64 {
        self.course.as_ref().map_or(0, |c| c.id)
    }

    fn load(&mut self, id: i64, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            self.course = Some(courses::course(&conn, id)?);
            self.list = courses::assessments(&conn, id)?;
            self.standing = Some(courses::standing(&conn, id)?);
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
    }

    fn done(&mut self, r: bagel_core::Result<()>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => {
                self.problem = None;
                self.load(self.id(), cx);
                cx.emit(Nav::Changed);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, weight, due] = self
            .add
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let kind = self
            .kind
            .map_or_else(|| import::kind_from_title(&title), |k| KINDS[k]);
        let r = weight
            .trim_end_matches('%')
            .parse::<u32>()
            .map_err(|_| Error::Rule("Enter the weight as a whole percentage, for example 15. Use 0 for work that does not count.".into()))
            .and_then(|weight| {
                let input = AssessmentInput { kind: kind.into(), title, weight, due, max_score: None };
                courses::add_assessment(&db(cx), self.id(), &input).map(|_| ())
            });
        let ok = r.is_ok();
        self.done(r, cx);
        if ok {
            self.kind = None;
            for i in &self.add {
                i.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
    }

    fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let values = [
            c.code,
            c.name,
            c.credits.to_string(),
            c.target.map(|t| t.to_string()).unwrap_or_default(),
            c.grade.unwrap_or_default(),
        ];
        for (input, v) in self.edit.iter().zip(values) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.panel = if self.panel == Panel::Edit {
            Panel::None
        } else {
            Panel::Edit
        };
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let [code, name, credits, target, grade] = self
            .edit
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            let credits = credits
                .parse::<u32>()
                .ok()
                .filter(|c| *c > 0)
                .ok_or_else(|| {
                    Error::Rule("Credits must be a whole number above 0, for example 3.".into())
                })?;
            let target = if target.is_empty() {
                None
            } else {
                Some(
                    target
                        .trim_end_matches('%')
                        .parse::<u32>()
                        .ok()
                        .filter(|t| *t <= 100)
                        .ok_or_else(|| {
                            Error::Rule(
                                "The target is a percentage from 0 to 100, or leave it empty."
                                    .into(),
                            )
                        })?,
                )
            };
            courses::update_course(
                &conn,
                c.id,
                &CourseInput {
                    code,
                    name,
                    credits,
                    target,
                    icon: c.icon.clone(),
                    hue: c.hue.clone(),
                },
            )?;
            courses::set_final_grade(&conn, c.id, Some(grade.as_str()).filter(|g| !g.is_empty()))
        })();
        if r.is_ok() {
            self.panel = Panel::None;
        }
        self.done(r, cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        match courses::remove_course(&db(cx), self.id()) {
            Ok(()) => {
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Courses));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    fn import_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value();
        let rows = import::parse_table(&text);
        let bad: Vec<String> = rows
            .iter()
            .filter_map(|r| r.as_ref().err().cloned())
            .collect();
        if let Some(first) = bad.first() {
            self.problem = Some(
                Error::Rule(format!(
                    "{} line(s) could not be read. The first: {first}",
                    bad.len()
                ))
                .into(),
            );
            return cx.notify();
        }
        let good: Vec<AssessmentInput> = rows.into_iter().filter_map(Result::ok).collect();
        let r = import::add_pasted(&db(cx), self.id(), &good).map(|n| {
            cx.emit(Nav::Say(
                format!("Added {n} assessments from the pasted table.").into(),
            ));
        });
        if r.is_ok() {
            self.panel = Panel::None;
            self.paste.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.done(r, cx);
    }

    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let picker = cx.new(|cx| Picker::new(&c, window, cx));
        let sub = cx.subscribe(&picker, |this, _, (icon, hue): &(String, Hue), cx| {
            if let Some(c) = this.course.clone() {
                let input = CourseInput {
                    code: c.code,
                    name: c.name,
                    credits: c.credits,
                    target: c.target,
                    icon: Some(icon.clone()),
                    hue: Some(hue.slot().into()),
                };
                let r = courses::update_course(&db(cx), c.id, &input);
                this.picker = None;
                this.done(r, cx);
            }
        });
        self.subs.push(sub);
        self.picker = Some(picker);
        cx.notify();
    }

    /// Standing with the trial score in place, when one is typed.
    fn shown_standing(&self, cx: &Context<Self>) -> Option<(Standing, bool)> {
        let c = self.course.as_ref()?;
        let trial = self.trial.and_then(|id| {
            let v = self
                .trial_input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()?;
            Some((id, v))
        });
        match trial {
            Some((id, v)) => {
                let marks: Vec<_> = self
                    .list
                    .iter()
                    .map(|a| {
                        if a.id == id {
                            grades::Mark {
                                score: Some(v),
                                ..a.mark()
                            }
                        } else {
                            a.mark()
                        }
                    })
                    .collect();
                Some((grades::standing(&marks, c.target), true))
            }
            None => self.standing.as_ref().map(|s| (Standing { ..*s }, false)),
        }
    }

    fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let Some((s, pretend)) = self.shown_standing(cx) else {
            return div();
        };
        let target = self.course.as_ref().and_then(|c| c.target);
        let marked = 100 - s.remaining;
        let note = if pretend {
            " · trying a score, not saved"
        } else {
            ""
        };
        div()
            .flex()
            .gap(px(14.))
            .child(tile(
                "So far",
                s.so_far.map_or("not yet".into(), percent),
                &format!("on {marked}% of the course{note}"),
                t,
            ))
            .child(tile(
                &format!("Needed on the remaining {}%", s.remaining),
                s.needed.map_or("–".into(), percent),
                &target.map_or("set a target to see this".into(), |tg| {
                    format!("to finish on {tg}%")
                }),
                t,
            ))
            .child(tile(
                "Banked",
                format!("{} of 100", (s.banked * 10.0).round() / 10.0),
                "marks already secured",
                t,
            ))
    }

    #[allow(clippy::too_many_lines)] // the table, column by column
    fn table(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let th = |s: &'static str, w: f32| div().w(px(w)).flex_none().child(s);
        let head = div()
            .flex()
            .gap(px(10.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.faint)
            .child(div().w(px(18.)).flex_none())
            .child(div().flex_grow(1.).child("Assessment"))
            .child(th("Kind", 86.))
            .child(th("Weight", 62.))
            .child(th("Due", 104.))
            .child(th("Status", 86.))
            .child(
                div()
                    .w(px(70.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child("Score"),
            );
        let n = self.list.len();
        let now = chrono::Local::now().naive_local();
        let mut p = ui::panel(t).child(head);
        if n == 0 {
            p = p.child(ui::row(t, true).child(ui::muted(
                "No assessments yet. Add one below, or paste the table from the course outline.",
                t,
            )));
        }
        for (i, a) in self.list.iter().enumerate() {
            let id = a.id;
            let (status, hue) = match a.status.as_str() {
                "graded" => ("Graded", Some(Hue::Emerald)),
                "submitted" => ("Submitted", Some(Hue::Purple)),
                _ if a.due_at().is_some_and(|d| d < now) => ("Overdue", Some(Hue::Red)),
                _ if a.due_at().is_some_and(|d| (d - now).num_days() < 7) => {
                    ("Pending", Some(Hue::Blue))
                }
                _ => ("Upcoming", None),
            };
            let due = a.due_at().map_or_else(
                || a.due.clone(),
                |d| {
                    if d.format("%H:%M").to_string() == "23:59" {
                        d.format("%-d %b").to_string()
                    } else {
                        d.format("%-d %b %H:%M").to_string()
                    }
                },
            );
            let score: gpui_kit::AnyElement = match a.score {
                Some(s) => div()
                    .child(format!("{} / {}", trim(s), trim(a.max_score)))
                    .into_any_element(),
                None if self.trial == Some(id) => div()
                    .w(px(70.))
                    .child(Input::new(&self.trial_input))
                    .into_any_element(),
                None => div()
                    .id(("try", u64::try_from(id).unwrap_or_default()))
                    .text_color(t.mute)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.accent))
                    .child("not yet")
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.trial = Some(id);
                        this.trial_input.update(cx, |s, cx| s.set_value("", w, cx));
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .into_any_element(),
            };
            p = p.child(
                div()
                    .id(("row", u64::try_from(id).unwrap_or_default()))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .child(
                        ui::row(t, i + 1 == n)
                            .child(ui::icon(
                                crate::assets::course_icon(ui::kind_icon(&a.kind)),
                                15.,
                                t.faint,
                            ))
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(a.title.clone()),
                            )
                            .child(
                                div()
                                    .w(px(86.))
                                    .flex_none()
                                    .text_color(t.mute)
                                    .child(ui::kind_word(&a.kind)),
                            )
                            .child(div().w(px(62.)).flex_none().child(format!("{}%", a.weight)))
                            .child(div().w(px(104.)).flex_none().text_color(t.mute).child(due))
                            .child(div().w(px(86.)).flex_none().child(ui::tag(status, hue, t)))
                            .child(
                                div()
                                    .w(px(70.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(score),
                            ),
                    )
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(id)))),
                    ),
            );
        }
        p
    }

    fn add_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let guess = import::kind_from_title(&self.add[0].read(cx).value());
        let selected = self
            .kind
            .unwrap_or_else(|| KINDS.iter().position(|k| *k == guess).unwrap_or(0));
        let words: Vec<String> = KINDS.iter().map(|k| ui::kind_word(k)).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        ui::panel(t)
            .p(px(10.))
            .gap(px(8.))
            .child(ui::seg("kind", &words, selected, t, move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.kind = Some(i);
                    cx.notify();
                });
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).child(Input::new(&self.add[0])))
                    .child(div().w(px(80.)).child(Input::new(&self.add[1])))
                    .child(div().w(px(150.)).child(Input::new(&self.add[2])))
                    .child(
                        ui::button("add-a", Some("plus"), "Add", t)
                            .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
                    ),
            )
    }

    fn edit_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let names = ["Code", "Name", "Credits", "Target %", "Final grade"];
        let widths = [110., 0., 70., 80., 90.];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(
                div().flex().gap(px(8.)).items_end().children(self.edit.iter().zip(names).zip(widths).map(|((input, name), w)| {
                    let f = ui::field(name, Input::new(input), t);
                    if w > 0. { f.w(px(w)).flex_none() } else { f.flex_grow(1.) }
                })),
            )
            .child(ui::muted("Enter the final grade when the term is over (a letter such as B+, or the mark for WAM). GPA then uses it instead of the marks so far.", t))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(ui::button("save-c", Some("check"), "Save", t).on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))))
                    .child(ui::ghost("cancel-c", None, "Cancel", t).on_click(cx.listener(|this, _, _, cx| {
                        this.panel = Panel::None;
                        cx.notify();
                    })))
                    .child(div().flex_grow(1.))
                    .child(ui::ghost("remove-c", None, "Remove course", t).on_click(cx.listener(|this, _, _, cx| this.remove(cx)))),
            )
    }
}

fn trim(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

fn tile(label: &str, value: String, detail: &str, t: &BagelTheme) -> Div {
    ui::panel(t)
        .flex_1()
        .px(px(12.))
        .py(px(10.))
        .child(ui::muted(label.to_owned(), t))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(ui::muted(detail.to_owned(), t))
}

impl Render for CoursePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let Some(c) = self.course.clone() else {
            return main_column()
                .child(ui::muted("This course no longer exists.", &t))
                .into_any_element();
        };
        let detail = [
            Some(c.code.clone()),
            Some(format!("{} credits", c.credits)),
            c.target.map(|tg| format!("target {tg}%")),
            c.grade.as_ref().map(|g| format!("final {g}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let badge = div()
            .id("badge")
            .cursor_pointer()
            .child(ui::badge(
                c.icon.as_deref().unwrap_or("book"),
                hue_of(c.hue.as_deref()),
                36.,
                &t,
            ))
            .on_click(cx.listener(|this, _, w, cx| this.open_picker(w, cx)));
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(badge)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(c.name.clone()),
                    )
                    .child(ui::muted(detail, &t)),
            )
            .child(div().flex_grow(1.))
            .child(
                ui::ghost("paste", Some("clip"), "Paste a table", &t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.panel = if this.panel == Panel::Paste {
                            Panel::None
                        } else {
                            Panel::Paste
                        };
                        cx.notify();
                    },
                )),
            )
            .child(
                ui::ghost("edit", None, "Edit", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_edit(w, cx))),
            );
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let paste = ui::panel(&t)
            .p(px(12.))
            .gap(px(8.))
            .child(div().h(px(120.)).child(Textarea::new(&self.paste).h_full()))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("paste-add", Some("plus"), "Add these", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.import_paste(w, cx))),
                    )
                    .child(ui::muted(
                        "Header and total rows are skipped. The kind is guessed from each title.",
                        &t,
                    )),
            );
        let page = main_column()
            .id("course")
            .overflow_y_scroll()
            .child(head)
            .when(self.panel == Panel::Edit, |m| {
                m.child(self.edit_panel(&t, cx))
            })
            .when(self.panel == Panel::Paste, |m| m.child(paste))
            .child(self.tiles(&t, cx))
            .child(self.table(&t, cx))
            .child(self.add_row(&t, cx))
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("course-err", p, self.original, &t, toggle))
            });
        div()
            .size_full()
            .relative()
            .child(page)
            .when_some(self.picker.clone(), ParentElement::child)
            .into_any_element()
    }
}
