//! The Library's References view (render 6): every item with a BibTeX entry, searchable, split into
//! All, Cited and Unlinked, each row saying where it was cited; and the "Paste BibTeX" sheet.

use std::collections::{HashMap, HashSet};

use bagel_core::courses::{self, Course};
use bagel_core::library::{self, Filter, Reference};
use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, hsla, px,
};

mod sort;

use super::library::{kind_icon, kind_name, views};
use super::{heading, left_at, main_column, more};
use crate::form::{self, Unsaved};
use crate::screens::cv::Left;
use crate::shell::{Nav, Page, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

const FILTERS: [Filter; 3] = [Filter::All, Filter::Cited, Filter::Unlinked];

/// The list as the page was left (`left_at`).
#[derive(Clone, Default)]
struct ListAt {
    search: SharedString,
    filter: usize,
    order: usize,
    shown: usize,
    scroll: ScrollHandle,
}

pub struct ReferencesPage {
    /// Every reference, read once; a search and the filter only choose among them.
    all: Vec<Reference>,
    /// Items matching the search, or `None` with an empty search.
    hits: Option<HashSet<i64>>,
    filter: usize,
    /// One of `sort::ORDERS`.
    order: usize,
    /// The most rows shown at once.
    shown: usize,
    scroll: ScrollHandle,
    courses: HashMap<i64, Course>,
    search: Entity<InputState>,
    paste: Option<Entity<TextareaState>>,
    unsaved: Unsaved,
    problem: Option<Problem>,
    original: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Nav> for ReferencesPage {}

impl Page for ReferencesPage {
    fn read_again(&mut self, _: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.load(cx);
        true
    }
}

impl ReferencesPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let at: ListAt = left_at::last(cx);
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search title, authors, key, keywords, notes and where it was used")
                .default_value(at.search)
        });
        let subs = vec![
            cx.subscribe(&search, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.shown = more::FIRST;
                    this.find(cx);
                }
            }),
            cx.on_release(|this, cx| {
                let at = ListAt {
                    search: this.search.read(cx).value(),
                    filter: this.filter,
                    order: this.order,
                    shown: this.shown,
                    scroll: this.scroll.clone(),
                };
                left_at::keep(at, cx);
            }),
        ];
        let mut me = Self {
            all: Vec::new(),
            hits: None,
            filter: at.filter,
            order: at.order,
            shown: at.shown.max(more::FIRST),
            scroll: at.scroll,
            courses: HashMap::new(),
            search,
            paste: None,
            unsaved: Unsaved::default(),
            problem: None,
            original: false,
            _subs: subs,
        };
        me.load(cx);
        super::cv::guard(cx, Self::leaving);
        me
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            self.all = library::references(&conn, Filter::All, "")?;
            for term in courses::terms(&conn)? {
                let of = courses::courses(&conn, term.id)?;
                self.courses.extend(of.into_iter().map(|c| (c.id, c)));
            }
            let projects = courses::projects(&conn)?;
            self.courses.extend(projects.into_iter().map(|c| (c.id, c)));
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        self.find(cx);
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        match library::matching(&db(cx), &self.search.read(cx).value()) {
            Ok(hits) => self.hits = hits,
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// The references the search finds, under one of the filters.
    fn found(&self, filter: Filter) -> impl Iterator<Item = &Reference> {
        self.all.iter().filter(move |r| {
            filter.keeps(r) && self.hits.as_ref().is_none_or(|h| h.contains(&r.item.id))
        })
    }

    fn open_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = crate::form::area(
            "Paste one or more BibTeX entries, each starting with @",
            window,
            cx,
        );
        area.update(cx, |s, cx| s.focus(window, cx));
        self.paste = Some(area);
        self.unsaved = Unsaved::opened(vec![String::new()]);
        self.problem = None;
        cx.notify();
    }

    /// Closes the sheet, or asks when something is pasted in it.
    fn escape_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.paste else { return };
        let now = [area.read(cx).value().to_string()];
        if self.unsaved.may_close(&now) {
            self.discard_paste(window, cx);
        }
        cx.notify();
    }

    fn discard_paste(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.paste = None;
        self.problem = None;
        cx.notify();
    }

    /// Before another page replaces this one.
    fn leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Left {
        self.escape_paste(window, cx);
        if self.paste.is_none() {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    fn add_pasted(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.paste else { return };
        let text = area.read(cx).value();
        match library::paste_bibtex(&db(cx), &text) {
            Ok(p) => {
                let (a, b, f) = (p.added.len(), p.already.len(), p.filled.len());
                let mut said = Vec::new();
                if a > 0 {
                    said.push(format!("Added {a} unlinked reference(s)."));
                }
                if f > 0 {
                    said.push(format!("{f} item(s) you had now have their BibTeX."));
                }
                if b > 0 {
                    said.push(format!("{b} already in the Library."));
                }
                let msg = said.join(" ");
                self.problem = None;
                self.load(cx);
                if p.broken.is_empty() {
                    self.paste = None;
                } else {
                    // it stays open for the ones to mend
                    let what = library::cannot_read(&p.broken);
                    self.problem = Some(bagel_core::Error::Rule(what).into());
                }
                cx.emit(Nav::Changed);
                cx.emit(Nav::Say(msg.into()));
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// "Used in" chips in the course hue; each opens its assessment (or course).
    fn chips(&self, r: &Reference, t: &BagelTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = u64::try_from(r.item.id).unwrap_or_default();
        let mut chips = div()
            .id(("chips", key))
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .min_w_0();
        if r.uses.is_empty() {
            chips = chips.child(ui::tag("Unlinked", None, t));
        }
        for (j, u) in r.uses.iter().enumerate() {
            let hue = u
                .course_id
                .and_then(|c| self.courses.get(&c))
                .map(|c| hue_of(c.hue.as_deref()));
            let (label, to) = match (u.assessment_id, u.course_id) {
                (Some(a), _) => (
                    u.assessment_title.clone().unwrap_or_default(),
                    Route::Assessment(a),
                ),
                (None, Some(c)) => (u.course_code.clone().unwrap_or_default(), Route::Course(c)),
                (None, None) => continue,
            };
            chips = chips.child(
                ui::press(div().id(("chip", j)), label.clone(), t)
                    .py(px(5.))
                    .my(px(-5.))
                    .max_w(px(200.))
                    .cursor_pointer()
                    .child(ui::whole_if_long(
                        ui::tag(label.clone(), hue, t).flex_shrink(1.),
                        &label.into(),
                        16,
                    ))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(to)))),
            );
        }
        chips
    }

    fn rows(
        &self,
        list: &[&Reference],
        narrow: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let n = list.len();
        if n == 0 {
            return ui::panel(t).child(ui::row(t, true).child(ui::muted(
                "No references here. Paste BibTeX, or add a reference to an assessment.",
                t,
            )));
        }
        let mut panel = ui::panel(t);
        for (i, r) in list.iter().enumerate().take(self.shown) {
            let it = &r.item;
            let id = it.id;
            let detail = [
                it.creators.clone(),
                it.year.map(|y| y.to_string()),
                Some(kind_name(&it.kind).to_lowercase()),
                Some(it.keywords.join(", ")).filter(|k| !k.is_empty()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let (bib, cite) = (it.bibtex.clone().unwrap_or_default(), r.key.clone());
            let copy = ui::ghost(
                ("copy", u64::try_from(it.id).unwrap_or_default()),
                Some("copy"),
                "Copy BibTeX",
                t,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(bib.clone()));
                cx.emit(Nav::Say(format!("Copied the BibTeX entry {cite}.").into()));
            }));
            let hue = if r.uses.is_empty() {
                Hue::Grey
            } else {
                Hue::Green
            };
            let chips = self.chips(r, t, cx);
            let text = div()
                .flex_grow(1.)
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .id(("ref", u64::try_from(id).unwrap_or_default()))
                        .map(|d| ui::press(d, it.title.clone(), t))
                        .cursor_pointer()
                        .child(ui::title_detail(it.title.clone(), detail, t))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(Nav::Go(Route::Library(Some(id))));
                        })),
                );
            let text = text.when(!r.key.is_empty(), |d| {
                let key = r.key.clone();
                d.child(
                    div().flex().min_w_0().px(px(6.)).child(
                        ui::text_action(
                            ("key", u64::try_from(id).unwrap_or_default()),
                            key.clone(),
                            t,
                        )
                        .aria_label(format!("Copy the key {key}"))
                        .tooltip(|w, cx| Tooltip::new("Copy the key").build(w, cx))
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.5))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
                            cx.emit(Nav::Say(format!("Copied the key {key}.").into()));
                        })),
                    ),
                )
            });
            let row = ui::row(t, i + 1 == n).child(ui::badge_at(kind_icon(&it.kind), hue, 24., t));
            panel = panel.child(if narrow {
                // chips under the title: the row is too narrow to hold them beside it
                row.child(text.child(chips)).child(copy)
            } else {
                row.child(text)
                    .child(chips.max_w(px(360.)).flex_shrink_0().justify_end())
                    .child(copy)
            });
        }
        panel.when(n > self.shown, |p| {
            p.child(
                more::show_more("more-refs", t).on_click(cx.listener(|this, _, _, cx| {
                    this.shown += more::FIRST;
                    cx.notify();
                })),
            )
        })
    }

    /// The count, the order, and "Copy all shown".
    fn tools(&self, count: String, n: usize, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let order = ui::seg("order", &sort::ORDERS, self.order, t, move |i, _, cx| {
            me.update(cx, |this, cx| {
                this.order = i;
                this.shown = more::FIRST;
                cx.notify();
            });
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(ui::label(count, t).flex_grow(1.))
            .when(n > 1, |d| {
                d.child(ui::muted("Sort by", t)).child(order).child(
                    ui::ghost("copy-all", Some("copy"), "Copy all shown", t)
                        .tooltip(|w, cx| Tooltip::new("Copy their BibTeX").build(w, cx))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let mut list: Vec<_> = this.found(FILTERS[this.filter]).collect();
                            sort::sort(&mut list, this.order);
                            let (text, said) = sort::copy_all(&list);
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            cx.emit(Nav::Say(said.into()));
                        })),
                )
            })
    }

    fn sheet(
        &self,
        area: &Entity<TextareaState>,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let card = ui::panel(t)
            .w(px(520.))
            .max_w_full()
            .p(px(16.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Paste BibTeX"))
            .child(ui::muted(
                "Each entry becomes an unlinked reference: a reading list to cite later. Entries the \
                 Library already has (same DOI, or same first author, title and year) are skipped.",
                t,
            ))
            .child(div().h(px(180.)).child(Textarea::new(area).h_full()))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("paste-add", Some("plus"), "Add references", t)
                            .on_click(cx.listener(|this, _, w, cx| this.add_pasted(w, cx))),
                    )
                    .child(ui::ghost("paste-cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, w, cx| this.discard_paste(w, cx),
                    ))),
            )
            .children(self.unsaved.question(
                t,
                Some(Self::add_pasted),
                Self::discard_paste,
                cx,
            ))
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("paste-err", p, self.original, t, Self::toggle(cx)))
            });
        // the overlay swallows clicks: nothing under it reacts while the sheet is open
        form::keys(div(), Self::add_pasted, Self::escape_paste, cx)
            .id("paste-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .p(px(20.))
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_center()
            .justify_center()
            .child(
                ui::sheet_card("paste-card", window, cx)
                    .max_w_full()
                    .child(card),
            )
    }

    fn toggle(
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut gpui_kit::App) + Clone + 'static {
        let me = cx.entity();
        move |_, cx| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        }
    }
}

impl Render for ReferencesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.paste.is_some() {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let narrow = window.viewport_size().width < px(1000.);
        let unlinked = format!("Unlinked · {}", self.found(Filter::Unlinked).count());
        let me = cx.entity();
        let filter = ui::seg(
            "filter",
            &["All", "Cited", &unlinked],
            self.filter,
            &t,
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.filter = i;
                    this.shown = more::FIRST;
                    cx.notify();
                });
            },
        );
        let q = self.search.read(cx).value();
        let mut list: Vec<&Reference> = self.found(FILTERS[self.filter]).collect();
        sort::sort(&mut list, self.order);
        let n = list.len();
        let count = match (q.trim().is_empty(), n) {
            (true, 1) => "1 reference".to_owned(),
            (true, _) => format!("{n} references"),
            (false, 1) => format!("1 reference matches \"{}\"", q.trim()),
            (false, _) => format!("{n} references match \"{}\"", q.trim()),
        };
        let head = heading("References", "", &t)
            .child(views(true, self.all.len(), &t, cx.entity()))
            .child(
                ui::button("paste", Some("plus"), "Paste BibTeX", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_paste(w, cx))),
            );
        let search = div()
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
            .child(filter);
        let page = main_column()
            .h_auto()
            .min_h_full()
            .flex_none()
            .child(head)
            .child(search)
            .when(self.paste.is_none(), |m| {
                m.when_some(self.problem.as_ref(), |m, p| {
                    m.child(ui::error_box("refs-err", p, self.original, &t, Self::toggle(cx)))
                })
            })
            .child(self.tools(count, n, &t, cx))
            .child(self.rows(&list, narrow, &t, cx))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(ui::ui_icon("info", 14., t.faint))
                    .child(ui::muted(
                        "Search covers title, authors, citation key, keywords, notes, link, DOI, ISBN, file \
                         name, and the names of the courses and assessments each reference was used in.",
                        &t,
                    )),
            );
        let page = div()
            .id("references")
            .size_full()
            .flex()
            .flex_col()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(page);
        let page = div()
            .id("references")
            .size_full()
            .flex()
            .flex_col()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(page);
        div()
            .size_full()
            .relative()
            .child(
                // `overflow_y_scrollbar` with our own handle, for coming back to the same rows
                div()
                    .relative()
                    .size_full()
                    .child(ScrollBounce::new("refs-bounce", &self.scroll, page))
                    .vertical_scrollbar(&self.scroll),
            )
            .when_some(self.paste.clone(), |d, area| {
                d.child(self.sheet(&area, &t, window, cx))
            })
    }
}
