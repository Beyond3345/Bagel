//! The Library's Material view (render 5): items by course, folded, and the chosen item's detail.

mod detail;
mod form;
pub mod keep;
mod pickers;
mod same;
mod several;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bagel_core::courses::{self, Course};
use bagel_core::library::{self, CourseGroup, Item};
use bagel_core::links;
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, ExternalPaths, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use super::{left_at, more};
use crate::assets;
use crate::shell::{Nav, Page, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};
use detail::UsedIn;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    View,
    Add,
    Edit(i64),
}

/// The list as the page was left (`left_at`).
#[derive(Clone, Default)]
struct ListAt {
    search: SharedString,
    only: Option<&'static str>,
    open: HashSet<Option<i64>>,
    shown: usize,
    scroll: ScrollHandle,
}

#[allow(clippy::struct_excessive_bools)] // each is a question or a state of its own
pub struct LibraryPage {
    /// The item the page was opened on.
    opened_on: Option<i64>,
    groups: Vec<CourseGroup>,
    courses: HashMap<i64, Course>,
    all_courses: Vec<Course>,
    /// What each is called here (`courses::names`).
    names: HashMap<i64, String>,
    /// Open sections, by course; `None` is "No course".
    open: HashSet<Option<i64>>,
    /// The most rows of one group shown at once.
    shown: usize,
    /// Items matching the search, or `None` with an empty search.
    hits: Option<HashSet<i64>>,
    /// The one kind listed, when one is chosen.
    only: Option<&'static str>,
    same: several::Open<same::SameSheet>,
    several: several::Open<several::SeveralSheet>,
    selected: Option<Item>,
    used_in: Vec<UsedIn>,
    refs: usize,
    search: Entity<InputState>,
    notes: Entity<TextareaState>,
    mode: Mode,
    kind: usize,
    file: Option<PathBuf>,
    /// Course to link this item to straight from the Add/Edit form.
    form_courses: Vec<i64>,
    /// 0 = Link without moving, 1 = Copy to course folder, 2 = Move to course folder.
    file_action: usize,
    file_sub: usize,
    /// Title, creators, year, link, keywords.
    fields: [Entity<InputState>; 5],
    form_notes: Entity<TextareaState>,
    form_bib: Entity<TextareaState>,
    /// The entry the form was opened with.
    bib_was: String,
    /// The form as it was opened, to tell whether something in it is unsaved.
    opened: Option<keep::Draft>,
    /// Where the list is scrolled to.
    list_scroll: ScrollHandle,
    /// Where the detail or the form is scrolled to.
    scroll: ScrollHandle,
    closing: crate::form::Unsaved,
    /// The form came back from a page that was left with unsaved changes.
    back: bool,
    /// Save was clicked and the form's file is on its way to a course's folder.
    placing: bool,
    /// Delete was clicked: asking before it goes.
    confirm_delete: bool,
    /// Saves the notes after a pause in typing.
    saving: Option<Task<()>>,
    problem: Option<Problem>,
    original: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Nav> for LibraryPage {}

impl Page for LibraryPage {
    fn read_again(&mut self, _: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.load(cx);
        if let Some(id) = self.selected.as_ref().map(|it| it.id) {
            if library::item(&db(cx), id).is_ok() {
                self.select(id, window, cx);
            } else {
                self.put_notes_aside(cx);
                self.selected = None;
            }
        }
        true
    }
}

impl LibraryPage {
    pub fn new(item: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let refreshed = Self::take_over(item, cx);
        // opened on an item, the list is about that one
        let at: ListAt = item.map_or_else(|| left_at::last(cx), |_| ListAt::default());
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search the Library")
                .default_value(at.search)
        });
        let notes = crate::form::area(
            "Plain text, saved as you type. Notes are included in search.",
            window,
            cx,
        );
        let fields = [
            "Title",
            "Authors, or the publisher of a standard",
            "Year",
            "Link, for example https://…",
            "Keywords, separated by commas",
        ]
        .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)));
        let form_notes = crate::form::area("Your notes", window, cx);
        let form_bib = crate::form::area("@book{key, title = {...}, ...}", window, cx);
        let subs = vec![
            cx.on_release(Self::leave),
            cx.on_app_quit(|this, cx| {
                this.leave(cx);
                async {}
            }),
            cx.subscribe(&search, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.shown = more::FIRST;
                    this.find(cx);
                }
            }),
            cx.subscribe_in(&notes, window, |this, _, e: &InputEvent, w, cx| match e {
                InputEvent::Change => this.save_notes_soon(w, cx),
                InputEvent::Blur => this.save_notes(w, cx),
                _ => {}
            }),
        ];
        let mut me = Self {
            opened_on: item,
            groups: Vec::new(),
            courses: HashMap::new(),
            all_courses: Vec::new(),
            names: HashMap::new(),
            open: at.open,
            hits: None,
            only: at.only,
            same: None,
            several: None,
            selected: None,
            used_in: Vec::new(),
            refs: 0,
            search,
            notes,
            mode: Mode::View,
            kind: 0,
            file: None,
            form_courses: Vec::new(),
            file_action: 0,
            file_sub: 0,
            fields,
            form_notes,
            form_bib,
            bib_was: String::new(),
            opened: None,
            list_scroll: at.scroll,
            scroll: ScrollHandle::new(),
            closing: crate::form::Unsaved::default(),
            back: false,
            placing: false,
            shown: at.shown.max(more::FIRST),
            confirm_delete: false,
            saving: None,
            problem: None,
            original: false,
            _subs: subs,
        };
        me.load(cx);
        if let Some(first) = me.groups.first().filter(|_| me.open.is_empty()) {
            me.open.insert(first.course_id);
        }
        if let Some(id) = item {
            me.select(id, window, cx);
        }
        me.bring_back(item.filter(|_| !refreshed), window, cx);
        me
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            self.groups = library::by_course(&conn)?;
            self.names = courses::names(&conn)?;
            self.all_courses.clear();
            for term in courses::terms(&conn)? {
                for c in courses::courses(&conn, term.id)? {
                    self.courses.insert(c.id, c.clone());
                    self.all_courses.push(c);
                }
            }
            self.all_courses.extend(courses::projects(&conn)?);
            for id in self.groups.iter().filter_map(|g| g.course_id) {
                if let std::collections::hash_map::Entry::Vacant(e) = self.courses.entry(id) {
                    e.insert(courses::course(&conn, id)?);
                }
            }
            self.refs = library::reference_count(&conn)?;
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        // the last of its kind is gone, and its chip with it
        let has = |k: &&str| {
            self.groups
                .iter()
                .any(|g| g.items.iter().any(|i| i.kind == *k))
        };
        self.only = self.only.filter(has);
        self.find(cx);
    }

    fn name(&self, course: i64) -> String {
        self.names.get(&course).cloned().unwrap_or_default()
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let q = self.search.read(cx).value();
        match library::matching(&db(cx), &q) {
            Ok(hits) => self.hits = hits,
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// Shows an item: its uses, the Spectrum folder of each assessment, and its notes.
    fn select(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let was = (self.selected.as_ref().map(|it| it.id)).filter(|_| self.mode == Mode::View);
        let lost = self.put_notes_aside(cx);
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<(Item, Vec<UsedIn>)> {
            let it = library::item(&conn, id)?;
            let used = library::uses(&conn, id)?
                .into_iter()
                .map(|at| {
                    let Some(a) = at.assessment_id else {
                        return Ok(UsedIn {
                            at,
                            assessment: None,
                            spectrum: None,
                        });
                    };
                    let spectrum = links::assessment_links(&conn, a)?
                        .into_iter()
                        .find(|l| l.kind == "spectrum" && !l.missing)
                        .map(|l| l.path);
                    Ok(UsedIn {
                        at,
                        assessment: Some(courses::assessment(&conn, a)?),
                        spectrum,
                    })
                })
                .collect::<bagel_core::Result<_>>()?;
            Ok((it, used))
        })();
        match r {
            Ok((it, used)) => {
                let notes = it.notes.clone().unwrap_or_default();
                self.notes
                    .update(cx, |s, cx| s.set_value(notes, window, cx));
                self.open.extend(used.iter().map(|u| u.at.course_id));
                if used.is_empty() {
                    self.open.insert(None);
                }
                self.selected = Some(it);
                self.used_in = used;
                self.problem = lost.map(|p| Problem {
                    plain: format!(
                        "{} The notes you typed are kept, and shown when you next open the Library.",
                        p.plain
                    )
                    .into(),
                    ..p
                });
            }
            Err(e) => {
                self.selected = None;
                self.problem = Some(e.into());
            }
        }
        self.mode = Mode::View;
        if self.selected.as_ref().map(|it| it.id) != was {
            self.scroll.set_offset(gpui_kit::Point::default());
        }
        cx.notify();
    }

    /// In a narrow window, from an item to the list again.
    fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.problem = self.put_notes_aside(cx);
        self.selected = None;
        cx.notify();
    }

    fn list(&self, t: &BagelTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap(px(9.));
        let selected = self.selected.as_ref().map(|i| i.id);
        let mut any = false;
        for g in &self.groups {
            let items: Vec<&Item> = g
                .items
                .iter()
                .filter(|i| self.hits.as_ref().is_none_or(|h| h.contains(&i.id)))
                .filter(|i| self.only.is_none_or(|k| i.kind == k))
                .collect();
            if items.is_empty() {
                continue;
            }
            any = true;
            let key = g.course_id;
            let gid = key.map_or(0, |k| u64::try_from(k).unwrap_or_default() + 1);
            let narrowed = self.hits.is_some() || self.only.is_some();
            let open = narrowed || self.open.contains(&key);
            let course = key.and_then(|k| self.courses.get(&k));
            let name = key.map_or_else(|| "No course".into(), |k| self.name(k));
            let header = div()
                .id(("group", gid))
                .map(|d| ui::press(d, name.clone(), t))
                .min_h(px(28.))
                .my(px(-4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.faint)
                .cursor_pointer()
                .child(ui::ui_icon(if open { "chd" } else { "chr" }, 13., t.faint))
                .when_some(course, |d, c| {
                    let (k, _) = t.hue(hue_of(c.hue.as_deref()));
                    d.child(ui::icon(assets::course_icon(c.icon_or_default()), 13., k))
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{name} · {}", items.len())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.open.remove(&key) {
                        this.open.insert(key);
                    }
                    cx.notify();
                }));
            col = col.child(header);
            if !open {
                continue;
            }
            let n = items.len();
            // the one selected always shows, however far down
            let far = |i: usize, it: &Item| i >= self.shown && selected != Some(it.id);
            let rows = (items.into_iter().enumerate()).filter(|(i, it)| !far(*i, it));
            let panel = ui::panel(t)
                .id(("group-items", gid))
                .children(rows.map(|(i, it)| {
                    let id = it.id;
                    let detail = [it.creators.clone(), Some(kind_name(&it.kind))]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" · ");
                    ui::row(t, i + 1 == n)
                        .id(("item", u64::try_from(id).unwrap_or_default()))
                        .map(|d| ui::press(d, it.title.clone(), t))
                        .cursor_pointer()
                        .when(i == 0, |r| r.rounded_t(ui::INSIDE))
                        .when(selected == Some(id), |r| r.bg(t.subtle))
                        .hover(|r| r.bg(t.subtle))
                        .child(ui::badge_at(kind_icon(&it.kind), Hue::Green, 24., t))
                        .child(ui::title_detail(it.title.clone(), detail, t))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.unless_unsaved(cx, |this, cx| this.select(id, w, cx));
                        }))
                }))
                .when(n > self.shown, |p| {
                    p.child(more::show_more(("more", gid), t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.shown += more::FIRST;
                            cx.notify();
                        },
                    )))
                });
            // a group opened by hand reveals; groups a search or a kind opens appear at once
            col = if narrowed {
                col.child(panel)
            } else {
                col.child(crate::motion::reveal(
                    ("group-reveal", gid),
                    panel,
                    window,
                    cx,
                ))
            };
        }
        if self.hits.is_some() && !any {
            col = col.child(ui::muted("Nothing in the Library matches that search.", t));
        } else if self.groups.is_empty() {
            col = col.child(ui::muted(
                "The Library is empty. Add a book, paper or standard, drop files here, or paste BibTeX in References.",
                t,
            ));
        }
        col
    }
}

/// "Past paper" from `past_paper`.
pub fn kind_name(kind: &str) -> String {
    ui::kind_word(&kind.replace('_', " "))
}

/// Each Library kind's line icon.
pub fn kind_icon(kind: &str) -> SharedString {
    match kind {
        "paper" => assets::ui_icon("file"),
        "link" => assets::ui_icon("link"),
        "other" => assets::ui_icon("clip"),
        "standard" => assets::course_icon("scales"),
        "datasheet" => assets::course_icon("chip"),
        "slides" => assets::course_icon("presentation"),
        "past_paper" => assets::course_icon("exam"),
        _ => assets::course_icon("book"),
    }
}

/// A course by `name`, in its hue with its icon.
pub fn course_chip(c: &Course, name: String, t: &BagelTheme) -> Div {
    let (k, fill) = t.hue(hue_of(c.hue.as_deref()));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .px(px(8.))
        .py(px(1.))
        .rounded(px(99.))
        .bg(fill)
        .text_color(k)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(ui::icon(assets::course_icon(c.icon_or_default()), 12., k))
        .child(name)
}

/// The switch between the Library's two views: "Material | References · N".
pub fn views<V: EventEmitter<Nav>>(refs: bool, n: usize, t: &BagelTheme, me: Entity<V>) -> Div {
    let label = format!("References · {n}");
    ui::seg(
        "views",
        &["Material", &label],
        usize::from(refs),
        t,
        move |i, _, cx| {
            if (i == 1) != refs {
                let to = if i == 1 {
                    Route::References
                } else {
                    Route::Library(None)
                };
                me.update(cx, |_, cx| cx.emit(Nav::Go(to)));
            }
        },
    )
}

impl Render for LibraryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = self.same.is_some() || self.several.is_some();
        if sheet || !matches!(self.mode, Mode::View) {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        // below this the list and the detail are too narrow side by side: one of them shows
        let narrow = window.viewport_size().width < px(1000.);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let over = t.subtle;
        let left = div()
            .id("lib-list")
            .track_scroll(&self.list_scroll)
            .flex()
            .flex_col()
            .gap(px(9.))
            .px(px(12.))
            .py(px(14.))
            .when(!narrow, |d| {
                d.w(px(320.))
                    .flex_none()
                    .h_full()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(t.line)
            })
            .when(narrow, |d| d.size_full().overflow_y_scroll())
            .child(div().flex().child(views(false, self.refs, &t, cx.entity())))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().flex_grow(1.).min_w_0().child(
                            Input::new(&self.search)
                                .prefix(ui::ui_icon("search", 14., t.faint))
                                .cleanable(true),
                        ),
                    )
                    .child(
                        ui::button("add", Some("plus"), "Add", &t).on_click(cx.listener(
                            |this, _, w, cx| {
                                this.unless_unsaved(cx, |this, cx| {
                                    this.open_form(Mode::Add, w, cx);
                                });
                            },
                        )),
                    ),
            )
            .children(self.kind_filter(&t, cx))
            .child(self.list(&t, window, cx))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(over))
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, w, cx| {
                this.add_several(dropped.paths(), w, cx);
            }));
        let body = match (self.mode, self.selected.as_ref()) {
            (Mode::Add | Mode::Edit(_), _) => self.form(&t, cx),
            (Mode::View, Some(it)) => self.detail(it, &t, cx),
            (Mode::View, None) => div().child(ui::muted(
                "Choose an item to see where it is used, where to find it and your notes.",
                &t,
            )),
        };
        let right = div()
            .id("lib-detail")
            .flex_grow(1.)
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(11.))
            .px(px(20.))
            .py(px(16.))
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(narrow && self.mode == Mode::View, |d| {
                d.child(
                    div().flex().child(
                        ui::ghost("lib-back", None, "Back to the list", &t)
                            .on_click(cx.listener(|this, _, _, cx| this.back_to_list(cx))),
                    ),
                )
            })
            .child(body);
        // outside what scrolls, so it is seen from anywhere in a long form
        let problem = self.problem.as_ref().map(|p| {
            let b = ui::error_box("lib-err", p, self.original, &t, toggle);
            div().flex_none().px(px(20.)).pt(px(12.)).child(b)
        });
        let detail = self.mode != Mode::View || self.selected.is_some();
        let page = div()
            .size_full()
            .flex()
            .when(!narrow || !detail, |d| d.child(left))
            .when(!narrow || detail, |d| d.child(right));
        let page = self.closing.above(
            page,
            &t,
            Self::close_form,
            |this, _, _| this.closing.keep(),
            cx,
        );
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .children(problem)
            .child(div().flex_1().min_h_0().child(page))
            .children(self.same.as_ref().map(|(s, _)| s.clone()))
            .children(self.several.as_ref().map(|(s, _)| s.clone()))
    }
}

#[cfg(test)]
mod tests;
