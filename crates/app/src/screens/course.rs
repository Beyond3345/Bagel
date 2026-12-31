//! One course: its standing, every assessment in one table, the add row, a pasted-table import,
//! and the icon and colour picker.

mod folder;
mod forms;
mod gone;
mod material;
mod picker;
mod place;
mod shelf;
mod standing;
mod table;
mod unsaved;

use bagel_core::courses::{self, Assessment, Course};
use bagel_core::grades::{self, Standing};
use bagel_core::links::{self, Link, Owner};
use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce};
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::files::{self, HasFiles, sheet::LinkSheet};
use super::{cv, final_words, main_column};
use crate::form::{self, Unsaved};
use crate::shell::{Nav, db};
use crate::theme::Hue;
use crate::ui::{self, Problem, hue_of};
use picker::Picker;
use standing::trim;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Assessments,
    Lectures,
    Tutorials,
    Notes,
    Library,
}

impl Tab {
    /// Its icon and hue.
    fn mark(self) -> (gpui_kit::SharedString, Hue) {
        use crate::assets::{course_icon, ui_icon};
        match self {
            Self::Assessments => (ui_icon("check"), Hue::Blue),
            Self::Lectures => (course_icon("presentation"), Hue::Amber),
            Self::Tutorials => (ui_icon("pen"), Hue::Green),
            Self::Notes => (ui_icon("folder"), Hue::Purple),
            Self::Library => (ui_icon("library"), Hue::Teal),
        }
    }
}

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
    /// Pretend scores being tried on "not yet" rows, by assessment; never saved.
    trials: Vec<(i64, Entity<InputState>)>,
    picker: Option<Entity<Picker>>,
    tab: Tab,
    links: Vec<Link>,
    lectures: Vec<shelf::Shelf>,
    tutorials: Vec<shelf::Shelf>,
    /// The folders of both are being read.
    reading: Option<gpui_kit::Task<()>>,
    material: Vec<bagel_core::library::Item>,
    pick_library: bool,
    lib_search: Entity<InputState>,
    all_library: Vec<bagel_core::library::Item>,
    /// What the picker's search finds; `None` before anything is typed.
    lib_hits: Option<std::collections::HashSet<i64>>,
    /// The items only an assessment here uses, with its title.
    only_by: std::collections::HashMap<i64, String>,
    sheet: Option<(Entity<LinkSheet>, gpui_kit::Subscription)>,
    /// A file chosen with Add file, waiting for its subfolder.
    pending_file: Option<std::path::PathBuf>,
    /// What bagel-course.txt would add, waiting for a yes.
    pending_read: Option<String>,
    sub: usize,
    problem: Option<Problem>,
    scroll: ScrollHandle,
    original: bool,
    /// Remove was clicked on a course with this many assessments: asking before removing them.
    confirm_remove: Option<usize>,
    /// The terms to move the course to are shown in the edit panel.
    moving: bool,
    /// The row just acted on (marked done, added): its icon pops once.
    pulse: Option<i64>,
    /// The kind chosen in a project's edit panel, an index into `PROJECT_KINDS`.
    project_kind: usize,
    /// The importance picked for a new project deadline, an index into `next::IMPORTANCE`.
    importance: usize,
    subs: Vec<gpui_kit::Subscription>,
    /// The open panel's fields as they were, and the same for the add row.
    unsaved: Unsaved,
    adding: Unsaved,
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
        let project = courses::course(&db(cx), id).is_ok_and(|c| c.is_project());
        let add = [
            input(
                if project {
                    "Deadline, e.g. Round 1 submission"
                } else {
                    "Title, e.g. Quiz 3"
                },
                window,
                cx,
            ),
            input("Weight %", window, cx),
            input("Due, e.g. 11 Dec", window, cx),
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(forms::DUE_TIME)
                    .default_value(forms::DUE_TIME)
            }),
        ];
        let wam = bagel_core::study::scale(&db(cx)).ok().flatten() == Some(grades::Scale::Wam);
        let (target, last) = if wam {
            ("80", "Final mark")
        } else {
            ("80 or 4.0", "Final grade")
        };
        let edit = ["Code", "Name", "Credits", target, last].map(|ph| input(ph, window, cx));
        let paste = cx.new(|cx| TextareaState::new(window, cx).placeholder("Paste the assessment table from the course outline: title, weight and due date on each line."));
        let lib_search = input("Search the Library to add", window, cx);
        let subs = vec![cx.subscribe(&lib_search, |this: &mut Self, _, e, cx| {
            if matches!(e, InputEvent::Change) {
                this.search_library(cx);
            }
        })];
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
            trials: Vec::new(),
            picker: None,
            tab: Tab::Assessments,
            links: Vec::new(),
            lectures: Vec::new(),
            tutorials: Vec::new(),
            reading: None,
            material: Vec::new(),
            pick_library: false,
            lib_search,
            all_library: Vec::new(),
            lib_hits: None,
            only_by: std::collections::HashMap::new(),
            sheet: None,
            pending_file: None,
            pending_read: None,
            sub: 0,
            problem: None,
            scroll: ScrollHandle::new(),
            original: false,
            confirm_remove: None,
            moving: false,
            pulse: None,
            project_kind: 0,
            importance: 1,
            subs,
            unsaved: Unsaved::default(),
            adding: Unsaved::default(),
        };
        me.adding = Unsaved::opened(form::values(&me.add, cx));
        me.load(id, cx);
        cv::guard(cx, Self::leaving);
        me
    }

    fn id(&self) -> i64 {
        self.course.as_ref().map_or(0, |c| c.id)
    }

    fn is_project(&self) -> bool {
        self.course.as_ref().is_some_and(Course::is_project)
    }

    fn load(&mut self, id: i64, cx: &mut Context<Self>) {
        super::files::follow_projects(cx);
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            self.course = Some(courses::course(&conn, id)?);
            self.list = courses::assessments(&conn, id)?;
            // a row marked or removed meanwhile has nothing to try, nor has a finished course
            let over = self.course.as_ref().is_some_and(|c| c.grade.is_some());
            let open = |id| !over && self.list.iter().any(|a| a.id == id && a.score.is_none());
            self.trials.retain(|(id, _)| open(*id));
            self.standing = Some(courses::standing(&conn, id)?);
            self.links = links::links(&conn, Owner::Course(id))?;
            self.read_shelves(id, cx);
            self.material = bagel_core::library::by_course(&conn)?
                .into_iter()
                .find(|g| g.course_id == Some(id))
                .map_or_default(|g| g.items);
            self.only_by = bagel_core::library::only_by_assessments(&conn, id)?;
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
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    /// What was read, or nothing and the page says why.
    fn or_say<T: Default>(&mut self, r: bagel_core::Result<T>) -> T {
        r.unwrap_or_else(|e| {
            self.problem.get_or_insert_with(|| e.into());
            T::default()
        })
    }

    /// Shows a problem and scrolls to it: under the open panel at the top, else at the end,
    /// below the add row.
    fn fail(&mut self, e: impl Into<Problem>, cx: &mut Context<Self>) {
        self.problem = Some(e.into());
        if self.panel == Panel::None {
            self.scroll.scroll_to_bottom();
        } else {
            // the page's children: the header, the panel, the problem
            self.scroll.scroll_to_item(2);
        }
        cx.notify();
    }
}

impl Render for CoursePage {
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(1000.);
        if self.panel != Panel::None
            || self.sheet.is_some()
            || self.picker.is_some()
            || self.pending_file.is_some()
            || self.pending_read.is_some()
            || self.confirm_remove.is_some()
            || !self.trials.is_empty()
            || self.adding.changed(&form::values(&self.add, cx))
        {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let Some(c) = self.course.clone() else {
            return main_column()
                .child(ui::muted("This course no longer exists.", &t))
                .into_any_element();
        };
        let bands = self.or_say(bagel_core::study::bands(&db(cx)));
        let left = self.list.iter().filter(|a| a.status == "pending").count();
        let detail = if c.is_project() {
            vec![
                format!(
                    "{}{}",
                    if c.archived { "Archived " } else { "" },
                    ui::project_word(&c.kind)
                ),
                format!("{left} deadline{} to go", if left == 1 { "" } else { "s" }),
            ]
        } else {
            let terms = self.or_say(courses::terms(&db(cx)));
            let term = terms.iter().find(|t| Some(t.id) == c.term_id);
            [
                Some(c.code.clone()),
                term.map(|t| format!("{} {}", t.year, t.name)),
                Some(super::credits(c.credits)),
                c.target
                    .map(|tg| format!("target {}", grades::target_label(tg, &bands))),
                c.grade.as_deref().map(final_words),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
        }
        .join(" · ");
        let badge = div()
            .id("badge")
            .map(|d| ui::press(d, "Change the icon and colour", &t))
            .cursor_pointer()
            .child(ui::badge(
                c.icon_or_default(),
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
                    .flex_1()
                    .min_w_0()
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
            .when(!c.is_project(), |h| {
                h.child(
                    ui::ghost("paste", Some("clip"), "Paste a table", &t).on_click(cx.listener(
                        |this, _, w, cx| {
                            let open = this.panel == Panel::Paste;
                            if this.close(cx) && !open {
                                this.show(Panel::Paste, w, cx);
                            }
                        },
                    )),
                )
            })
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
        let files_in = |v: &Vec<shelf::Shelf>| v.iter().map(|s| s.files.len()).sum::<usize>();
        let mut tabs: Vec<(Tab, String)> = vec![(
            Tab::Assessments,
            if c.is_project() {
                "Deadlines".into()
            } else {
                "Assessments".into()
            },
        )];
        if !c.is_project() {
            tabs.push((
                Tab::Lectures,
                format!("Lectures · {}", files_in(&self.lectures)),
            ));
            tabs.push((
                Tab::Tutorials,
                format!("Tutorials · {}", files_in(&self.tutorials)),
            ));
        }
        tabs.push((
            Tab::Notes,
            format!("Notes and files · {}", shelf::loose(&self.links).len()),
        ));
        tabs.push((Tab::Library, format!("Library · {}", self.material.len())));
        let tab_kinds: Vec<Tab> = tabs.iter().map(|(k, _)| *k).collect();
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
                        "The header and the Total row are skipped. The kind is guessed from each title.",
                        &t,
                    )),
            );
        let problem = self
            .problem
            .as_ref()
            .map(|p| ui::error_box("course-err", p, self.original, &t, toggle));
        let (at_top, at_end) = if self.panel == Panel::None {
            (None, problem)
        } else {
            (problem, None)
        };
        // `overflow_y_scrollbar` with our own handle, for `fail`. The reveals must not shrink.
        let page = main_column()
            .id("course")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(head)
            .when(self.panel == Panel::Edit, |m| {
                let panel = self.edit_panel(&t, cx);
                let panel = crate::motion::reveal("edit-reveal", panel, window, cx);
                m.child(self.panel(panel, &t, cx))
            })
            .when(self.panel == Panel::Paste, |m| {
                let panel = crate::motion::reveal("paste-reveal", paste, window, cx);
                m.child(self.panel(panel, &t, cx))
            })
            .children(at_top)
            .child(self.tiles(&t, cx))
            .when(!c.is_project(), |m| m.child(self.slots(&t, cx)))
            .child(div().flex().child(ui::tabs(
                "course-tab",
                &tabs.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>(),
                &tabs.iter().map(|(k, _)| k.mark()).collect::<Vec<_>>(),
                tabs.iter().position(|(k, _)| *k == self.tab).unwrap_or(0),
                &t,
                move |i, _, cx| {
                    let kind = tab_kinds.get(i).copied().unwrap_or(Tab::Assessments);
                    tab_me.update(cx, |this, cx| {
                        this.tab = kind;
                        cx.notify();
                    });
                },
            )))
            .when(self.tab == Tab::Assessments, |m| {
                m.child(self.table(narrow, &t, cx))
                    .children(self.trying(&t, cx))
                    .child(self.add_row(&t, cx))
                    .children(self.each_grade(&bands, &t, cx))
            })
            .when(self.tab == Tab::Lectures, |m| {
                m.children(self.gone_bar(&t, cx)).child(self.shelf_tab(
                    links::LECTURES,
                    "lectures",
                    &t,
                    cx,
                ))
            })
            .when(self.tab == Tab::Tutorials, |m| {
                m.children(self.gone_bar(&t, cx)).child(self.shelf_tab(
                    links::TUTORIALS,
                    "tutorials",
                    &t,
                    cx,
                ))
            })
            .when(self.tab == Tab::Library, |m| {
                m.child(self.material_panel(&t, cx))
            })
            .when(self.tab == Tab::Notes, |m| {
                let loose = shelf::loose(&self.links);
                m.child(self.folder_bar(&t, cx))
                    .child(files::card(
                        &loose,
                        "Link notes, a folder or a file",
                        &t,
                        cx,
                    ))
                    .child(ui::muted(
                        if c.is_project() {
                            "Link anything this needs, including files from your courses."
                        } else {
                            "Everything linked here also shows on each assessment of this course."
                        },
                        &t,
                    ))
            })
            .children(at_end);
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(ScrollBounce::new("course-bounce", &self.scroll, page))
                    .vertical_scrollbar(&self.scroll),
            )
            .when_some(self.picker.clone(), |d, picker| {
                let close = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.picker = None;
                    cx.notify();
                };
                let over = div().absolute().inset_0().child(picker);
                d.child(form::on_escape(over, close, cx))
            })
            .when_some(
                self.sheet.as_ref().map(|(s, _)| s.clone()),
                ParentElement::child,
            )
            .into_any_element()
    }
}
