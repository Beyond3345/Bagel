//! One course: its standing, every assessment in one table, the add row, a pasted-table import,
//! and the icon and colour picker.

mod folder;
mod forms;
mod picker;
mod table;

use bagel_core::courses::{self, Assessment, Course, CourseInput};
use bagel_core::grades::{self, Standing};
use bagel_core::links::{self, Link, Owner};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

use super::files::{self, HasFiles, sheet::LinkSheet};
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
    add: [Entity<InputState>; 4],
    due_cal: Option<crate::calendar::CalendarState>,
    edit: [Entity<InputState>; 5],
    paste: Entity<TextareaState>,
    panel: Panel,
    /// A pretend score being tried on one "not yet" row; never saved.
    trial: Option<i64>,
    trial_input: Entity<InputState>,
    picker: Option<Entity<Picker>>,
    /// 0 Assessments, 1 Notes and folders, 2 Library.
    tab: usize,
    links: Vec<Link>,
    material: Vec<bagel_core::library::Item>,
    pick_library: bool,
    lib_search: Entity<InputState>,
    all_library: Vec<bagel_core::library::Item>,
    sheet: Option<(Entity<LinkSheet>, gpui_kit::Subscription)>,
    /// A file chosen with Add file, waiting for its subfolder.
    pending_file: Option<std::path::PathBuf>,
    sub: usize,
    problem: Option<Problem>,
    original: bool,
    subs: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<Nav> for CoursePage {}

impl HasFiles for CoursePage {
    fn owner(&self) -> Option<(Owner, String)> {
        self.course
            .as_ref()
            .map(|c| (Owner::Course(c.id), format!("{} {}", c.code, c.name)))
    }
    fn sheet(&mut self) -> &mut Option<(Entity<LinkSheet>, gpui_kit::Subscription)> {
        &mut self.sheet
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.done(Ok(()), cx);
    }
}

impl CoursePage {
    pub fn new(id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |ph: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let add = [
            input("Title, e.g. Quiz 3", window, cx),
            input("Weight %", window, cx),
            input("Due YYYY-MM-DD", window, cx),
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("23:59")
                    .default_value("23:59")
            }),
        ];
        let edit =
            ["Code", "Name", "Credits", "80 or 4.0", "Final grade"].map(|ph| input(ph, window, cx));
        let paste = cx.new(|cx| TextareaState::new(window, cx).placeholder("Paste the assessment table from the course outline: title, weight and due date on each line."));
        let trial_input = input("Score", window, cx);
        let lib_search = input("Search the Library to add", window, cx);
        let subs = vec![
            cx.subscribe(&trial_input, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&lib_search, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe_in(&add[2], window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                }
            }),
            cx.subscribe_in(&add[3], window, |this, _, e: &InputEvent, window, cx| {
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
            due_cal: None,
            edit,
            paste,
            panel: Panel::None,
            trial: None,
            trial_input,
            picker: None,
            tab: 0,
            links: Vec::new(),
            material: Vec::new(),
            pick_library: false,
            lib_search,
            all_library: Vec::new(),
            sheet: None,
            pending_file: None,
            sub: 0,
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
            self.links = links::links(&conn, Owner::Course(id))?;
            self.material = bagel_core::library::by_course(&conn)?
                .into_iter()
                .find(|g| g.course_id == Some(id))
                .map(|g| g.items)
                .unwrap_or_default();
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

    fn remove(&mut self, cx: &mut Context<Self>) {
        match bagel_core::files::remove_course(&db(cx), self.id()) {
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

    pub(super) fn open_library_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.all_library = bagel_core::library::items(&db(cx)).unwrap_or_default();
        self.lib_search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.tab = 2;
        self.pick_library = true;
        cx.notify();
    }

    /// Library items used in this course or its assessments; a click opens the item in the Library.
    fn material_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut p = ui::panel(t);
        if self.material.is_empty() {
            p = p.child(ui::row(t, false).child(ui::muted(
                "Nothing from the Library is linked to this course yet.",
                t,
            )));
        }
        let cid = self.id();
        for (i, it) in self.material.iter().enumerate() {
            let id = it.id;
            let detail = [
                it.creators.clone(),
                it.year.map(|y| y.to_string()),
                Some(super::library::kind_name(&it.kind)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            p =
                p.child(
                    ui::row(t, false)
                        .child(
                            div()
                                .id(("material", i))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .flex_grow(1.)
                                .min_w_0()
                                .cursor_pointer()
                                .child(ui::icon(super::library::kind_icon(&it.kind), 15., t.faint))
                                .child(ui::title_detail(it.title.clone(), detail, t))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(Nav::Go(Route::Library(Some(id))));
                                })),
                        )
                        .child(ui::ghost(("unlink-mat", i), None, "Unlink", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let r = bagel_core::library::remove_use(
                                    &db(cx),
                                    id,
                                    Owner::Course(cid),
                                );
                                this.done(r, cx);
                            }),
                        )),
                );
        }
        p = p.child(
            div()
                .id("course-add-lib")
                .cursor_pointer()
                .hover(|s| s.bg(t.subtle))
                .child(
                    ui::row(t, true)
                        .child(ui::ui_icon("plus", 15., t.faint))
                        .child(div().text_color(t.faint).child("Add from Library")),
                )
                .on_click(cx.listener(|this, _, w, cx| this.open_library_picker(w, cx))),
        );
        if !self.pick_library {
            return p;
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(p)
            .child(self.library_picker(cid, t, cx))
    }

    fn library_picker(&self, cid: i64, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let query = self.lib_search.read(cx).value().trim().to_lowercase();
        let linked: std::collections::HashSet<i64> = self.material.iter().map(|i| i.id).collect();
        let choices: Vec<&bagel_core::library::Item> = self
            .all_library
            .iter()
            .filter(|it| !linked.contains(&it.id))
            .filter(|it| {
                query.is_empty()
                    || it.title.to_lowercase().contains(&query)
                    || it
                        .creators
                        .as_deref()
                        .is_some_and(|c| c.to_lowercase().contains(&query))
                    || it
                        .keywords
                        .iter()
                        .any(|k| k.to_lowercase().contains(&query))
            })
            .take(12)
            .collect();
        let picker = ui::panel(t).p(px(12.)).gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_grow(1.).child(Input::new(&self.lib_search)))
                .child(
                    ui::ghost("close-lib-pick", None, "Close", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.pick_library = false;
                            cx.notify();
                        },
                    )),
                ),
        );
        if choices.is_empty() {
            return picker.child(ui::muted(
                if self.all_library.is_empty() {
                    "Your Library is empty. Add an item in Library first."
                } else if query.is_empty() {
                    "Every Library item is already linked to this course."
                } else {
                    "No unlinked Library item matches that search."
                },
                t,
            ));
        }
        let count = choices.len();
        let mut list = ui::panel(t);
        for (idx, it) in choices.into_iter().enumerate() {
            let item_id = it.id;
            let sub = [
                it.creators.clone(),
                it.year.map(|y| y.to_string()),
                Some(super::library::kind_name(&it.kind)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            list = list.child(
                ui::row(t, idx + 1 == count)
                    .child(ui::icon(super::library::kind_icon(&it.kind), 15., t.faint))
                    .child(ui::title_detail(it.title.clone(), sub, t))
                    .child(
                        ui::button(("pick-lib-it", idx), Some("plus"), "Add", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let res = bagel_core::library::add_use(
                                    &db(cx),
                                    item_id,
                                    Owner::Course(cid),
                                    None,
                                );
                                this.done(res, cx);
                            }),
                        ),
                    ),
            );
        }
        picker.child(list)
    }

    fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let Some((s, pretend)) = self.shown_standing(cx) else {
            return div();
        };
        let bands = bagel_core::study::bands(&db(cx)).unwrap_or_default();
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
                    format!("to finish on {}", grades::target_label(tg, &bands))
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
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(1000.);
        let t = ui::theme(cx);
        let Some(c) = self.course.clone() else {
            return main_column()
                .child(ui::muted("This course no longer exists.", &t))
                .into_any_element();
        };
        let bands = bagel_core::study::bands(&db(cx)).unwrap_or_default();
        let detail = [
            Some(c.code.clone()),
            Some(format!("{} credits", c.credits)),
            c.target
                .map(|tg| format!("target {}", grades::target_label(tg, &bands))),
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
        let tab_me = cx.entity();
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
            .child(div().flex().child(ui::seg(
                "course-tab",
                &[
                    "Assessments",
                    &format!("Notes and folders · {}", self.links.len()),
                    &format!("Library · {}", self.material.len()),
                ],
                self.tab,
                &t,
                move |i, _, cx| {
                    tab_me.update(cx, |this, cx| {
                        this.tab = i;
                        cx.notify();
                    });
                },
            )))
            .when(self.tab == 0, |m| {
                m.child(self.table(narrow, &t, cx))
                    .child(self.add_row(&t, cx))
            })
            .when(self.tab == 2, |m| m.child(self.material_panel(&t, cx)))
            .when(self.tab == 1, |m| {
                m.child(self.folder_bar(&t, cx))
                    .child(files::card(
                        &self.links,
                        "Link notes, a folder or a file",
                        &t,
                        cx,
                    ))
                    .child(ui::muted(
                        "Everything linked here also shows on each assessment of this course.",
                        &t,
                    ))
            })
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("course-err", p, self.original, &t, toggle))
            });
        div()
            .size_full()
            .relative()
            .child(page)
            .when_some(self.picker.clone(), ParentElement::child)
            .when_some(
                self.sheet.as_ref().map(|(s, _)| s.clone()),
                ParentElement::child,
            )
            .into_any_element()
    }
}
