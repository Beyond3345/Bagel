//! The CV (render 7): the Records tab with the profile, sections, records, skills and languages;
//! and the Letters, Applications and People tabs. Bagel records the CV; Spectrum typesets it
//! (see `application`). What is typed is saved on the way out (`leave`).

mod apps_import;
mod attach;
mod confirm;
mod fields;
mod import;
mod keys;
mod leave;
mod letter;
mod list;
mod organise;
mod profile;
mod record;
mod section;
mod sheets;
pub mod show;
mod tabs;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bagel_core::cv::{
    self, Application, Attachment, Contact, Entry, Letter, Person, Profile, Section, Skill,
};
use bagel_core::search;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use apps_import::AppsSheet;
pub use attach::{clear_opened, files_panel, keep_opened_private};
pub use confirm::{ask_first, second_click};
use fields::{fill, fill_area, text, uid};
use import::ImportSheet;
pub use leave::{Left, guard, may_leave};
use leave::{Part, Values};
use letter::LetterSheet;
pub use show::{joined, size, span};

pub use super::count;
pub use tabs::{day, letter_tag, status_tag};

use super::application::ExportSheet;
use crate::form::Unsaved;
use crate::shell::{CvAt, Nav, Page, Route, db};
use crate::theme::BagelTheme;
use crate::ui::{self, Problem};

/// A record in the list: how many earlier roles and files it has.
struct Listed {
    entry: Entry,
    roles: u32,
    files: u32,
}

/// The chosen record with what the detail shows.
struct Shown {
    entry: Entry,
    section: Section,
    roles: Vec<Entry>,
    files: Vec<Attachment>,
    used: Vec<Application>,
    /// The records of the same month, or without dates: its order among them can be changed.
    alike: Vec<i64>,
}

/// A blank form on the right instead of the chosen thing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum New {
    /// "Add": what to add.
    Choose,
    Record(i64),
    Role(i64),
    Section,
    Person,
    Application,
}

/// Emitted by the CV's sheets when they close; `true` when something changed.
pub struct Closed(pub bool);

#[allow(clippy::struct_excessive_bools)] // independent switches of one screen
pub struct CvPage {
    at: CvAt,
    new: Option<New>,
    profile: Option<Profile>,
    /// The profile's photo, read once with the rest of the page.
    photo: Option<Arc<Image>>,
    contacts: Vec<Contact>,
    sections: Vec<Section>,
    records: HashMap<i64, Vec<Listed>>,
    skills: HashMap<i64, Vec<Skill>>,
    open: HashSet<i64>,
    /// Records and skills matching the search, `(is_skill, id)`; `None` with an empty search.
    hits: Option<HashSet<(bool, i64)>>,
    record: Option<Shown>,
    letters: Vec<Letter>,
    people: Vec<Person>,
    apps: Vec<Application>,
    search: Entity<InputState>,
    /// Text fields shared by whichever form is showing; each form sets their placeholders.
    fields: [Entity<InputState>; 6],
    areas: [Entity<TextareaState>; 2],
    /// A form's choice: a contact's kind, a new section's kind, an application's kind.
    pick: usize,
    /// "now" on a record; the side column on a section.
    flag: bool,
    /// The contact or skill being edited in its add row.
    editing: Option<i64>,
    letter_sheet: Option<(Entity<LetterSheet>, [Subscription; 2])>,
    /// The application the letter was opened from: closing the letter goes back to it.
    pub letter_for: Option<i64>,
    import_sheet: Option<(Entity<ImportSheet>, [Subscription; 2])>,
    apps_sheet: Option<(Entity<AppsSheet>, [Subscription; 2])>,
    export_sheet: Option<(Entity<ExportSheet>, Subscription)>,
    /// The form's text when it was last filled or saved.
    clean: Values,
    /// Asking about what was typed in a form that Escape would close.
    asking: Unsaved,
    /// "Move to another section" is showing its sections.
    moving: bool,
    show_finished: bool,
    problem: Option<Problem>,
    original: bool,
    /// The page's own scroll, and the detail's beside the list.
    scroll: ScrollHandle,
    side: ScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<Nav> for CvPage {}

impl Page for CvPage {
    fn read_again(&mut self, _: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.load(cx);
        // a blank form with nothing typed in it stays too
        if self.new.is_none() && self.leave(window, cx) {
            let at = match self.at {
                CvAt::Record(id) if cv::entry(&db(cx), id).is_err() => CvAt::Records,
                at => at,
            };
            self.choose(at, window, cx);
        }
        true
    }
}

/// The top of every CV screen: the four tabs, always in the same place, and any problem, which
/// stays in view however far the page is scrolled. `inside` is a page within the tab (one
/// application), where the tab itself leads back to its list.
pub fn bar<V: EventEmitter<Nav>>(
    on: usize,
    inside: bool,
    problem: Option<Div>,
    t: &BagelTheme,
    me: Entity<V>,
) -> Div {
    let tabs = ui::seg(
        "cv-tabs",
        &["Records", "Letters", "Applications", "People"],
        on,
        t,
        move |i, _, cx| {
            if i != on || inside {
                let at = [
                    CvAt::Records,
                    CvAt::Letters(None),
                    CvAt::Applications,
                    CvAt::People(None),
                ][i];
                me.update(cx, |_, cx| cx.emit(Nav::Go(Route::Cv(at))));
            }
        },
    );
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(20.))
        .py(px(10.))
        .border_b_1()
        .border_color(t.line)
        .child(div().flex().child(tabs))
        .children(problem)
}

/// Below this the list and the detail are too narrow side by side: they are stacked.
fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(1000.)
}

impl CvPage {
    pub fn new(at: CvAt, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search records"));
        let fields = [(); 6].map(|()| cx.new(|cx| InputState::new(window, cx)));
        let areas = [(); 2].map(|()| crate::form::area("", window, cx));
        let subs = vec![
            cx.subscribe(&search, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.find(cx);
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.save_on_quit(cx);
                async {}
            }),
        ];
        guard(cx, Self::leaving);
        let mut me = Self {
            at,
            new: None,
            profile: None,
            photo: None,
            contacts: Vec::new(),
            sections: Vec::new(),
            records: HashMap::new(),
            skills: HashMap::new(),
            open: HashSet::new(),
            hits: None,
            record: None,
            letters: Vec::new(),
            people: Vec::new(),
            apps: Vec::new(),
            search,
            fields,
            areas,
            pick: 0,
            flag: false,
            editing: None,
            letter_sheet: None,
            letter_for: None,
            import_sheet: None,
            apps_sheet: None,
            export_sheet: None,
            clean: Values::default(),
            asking: Unsaved::default(),
            moving: false,
            show_finished: false,
            problem: None,
            original: false,
            scroll: ScrollHandle::new(),
            side: ScrollHandle::new(),
            _subs: subs,
        };
        me.load(cx);
        me.choose(at, window, cx);
        if at == CvAt::Records {
            // opened on the list, not on the thing chosen in it
            me.scroll = ScrollHandle::new();
        } else {
            // where the detail is, is known once the page was drawn
            me.show_top(at, window);
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        match std::env::var("BAGEL_OPEN").as_deref() {
            Ok("import") => me.open_import(window, cx),
            _ => {
                if let CvAt::Letters(Some(id)) = me.at {
                    me.open_letter(Some(id), window, cx);
                }
            }
        }
        me
    }

    /// Reloads everything the list and the tabs show.
    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            self.profile = cv::profile(&conn)?;
            self.photo = cv::photo(&conn)?.map(|bytes| {
                let format = if bytes.starts_with(b"\x89PNG") {
                    ImageFormat::Png
                } else {
                    ImageFormat::Jpeg
                };
                Arc::new(Image::from_bytes(format, bytes))
            });
            self.contacts = cv::contacts(&conn)?;
            self.sections = cv::sections(&conn)?;
            self.records.clear();
            self.skills.clear();
            let counts = cv::counts(&conn)?;
            for s in &self.sections {
                if s.kind == "skills" {
                    self.skills.insert(s.id, cv::skills(&conn, s.id)?);
                    continue;
                }
                let mut list = Vec::new();
                for entry in cv::entries(&conn, s.id)? {
                    let (roles, files) = counts.get(&entry.id).copied().unwrap_or_default();
                    list.push(Listed {
                        entry,
                        roles,
                        files,
                    });
                }
                self.records.insert(s.id, list);
            }
            self.letters = cv::letters(&conn)?;
            self.people = cv::people(&conn)?;
            self.apps = cv::applications(&conn)?;
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        self.find(cx);
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let q = self.search.read(cx).value();
        self.hits = if q.trim().is_empty() {
            None
        } else {
            let conn = db(cx);
            let hits = search::search(&conn, &q);
            let hits = hits.map_err(|e| self.problem = Some(e.into())).ok();
            hits.map(|hits| {
                hits.into_iter()
                    .filter_map(|h| match h.area.as_str() {
                        "cv_entry" => {
                            // an earlier role is listed with the record above it
                            let above = cv::entry(&conn, h.row_id).ok().and_then(|e| e.parent_id);
                            Some((false, above.unwrap_or(h.row_id)))
                        }
                        "cv_skill" => Some((true, h.row_id)),
                        _ => None,
                    })
                    .collect()
            })
        };
        cx.notify();
    }

    /// Shows something in the detail and fills its form.
    fn choose(&mut self, at: CvAt, window: &mut Window, cx: &mut Context<Self>) {
        // the Records tab opens on its first record, else the profile
        let at = match at {
            CvAt::Records => self
                .sections
                .iter()
                .find_map(|s| self.records.get(&s.id)?.first())
                .map_or(CvAt::Profile, |l| CvAt::Record(l.entry.id)),
            at => at,
        };
        if self.at != at || self.new.is_some() {
            self.show_top(at, window);
        }
        self.at = at;
        cx.emit(Nav::At(Route::Cv(at)));
        self.new = None;
        self.editing = None;
        self.problem = None;
        self.record = None;
        self.moving = false;
        match at {
            CvAt::Profile => self.fill_profile(window, cx),
            CvAt::Record(id) => self.show_record(id, window, cx),
            CvAt::Section(id) => {
                self.open.insert(id);
                self.fill_section(id, window, cx);
            }
            CvAt::People(id) => {
                self.fill_person(id, window, cx);
                if id.is_some() {
                    self.focus_field(0, window, cx);
                }
            }
            CvAt::Records | CvAt::Letters(_) | CvAt::Applications => {}
        }
        self.mark(Part::Main, cx);
        self.mark(Part::Row, cx);
        cx.notify();
    }

    /// What is about to open is shown from its top: beside the list, below it in a narrow window,
    /// or above the list of its tab.
    fn show_top(&self, at: CvAt, window: &Window) {
        self.side.set_offset(gpui_kit::Point::default());
        let on_tab = matches!(at, CvAt::Letters(_) | CvAt::Applications | CvAt::People(_));
        if narrow(window) && !on_tab {
            self.scroll.scroll_to_top_of_item(1);
        } else {
            self.scroll.set_offset(gpui_kit::Point::default());
        }
    }

    /// Opens a blank form, saving the one before it.
    fn start(&mut self, new: New, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        self.problem = None;
        self.editing = None;
        match new {
            New::Record(_) | New::Role(_) => self.fill_record(None, window, cx),
            New::Section => {
                fill(
                    &self.fields[0],
                    "",
                    "Section title, for example Experience",
                    window,
                    cx,
                );
                self.pick = 0;
                self.flag = false;
            }
            New::Person => self.fill_person(None, window, cx),
            New::Application => self.fill_new_application(window, cx),
            New::Choose => {}
        }
        self.new = Some(new);
        self.show_top(self.at, window);
        self.mark(Part::Main, cx);
        match new {
            New::Choose => {}
            // Place comes first there; a role shows none
            New::Record(_) => self.focus_field(1, window, cx),
            _ => self.focus_field(0, window, cx),
        }
        cx.notify();
    }

    /// After a change: reload, show `at`, and tell the shell.
    fn done(&mut self, r: bagel_core::Result<CvAt>, window: &mut Window, cx: &mut Context<Self>) {
        match r {
            Ok(at) => {
                self.load(cx);
                self.choose(at, window, cx);
                cx.emit(Nav::Changed);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// The Records tab's detail: a blank form, or the chosen profile, record or section.
    fn detail(&self, t: &BagelTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        match (self.new, self.at) {
            (Some(New::Choose), _) => self.add_menu(t, cx),
            (Some(New::Section), _) => self.new_section(t, cx),
            (Some(New::Record(_) | New::Role(_)), _) => self.record_form(None, t, window, cx),
            (_, CvAt::Profile) => self.profile_view(t, cx),
            (_, CvAt::Section(id)) => self.section_view(id, t, cx),
            (_, CvAt::Record(_)) => match &self.record {
                Some(s) => self.record_view(s, t, window, cx),
                None => div(),
            },
            _ => div().child(ui::muted(
                "Choose a record, or the profile, to see it here.",
                t,
            )),
        }
    }
}

impl Render for CvPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.new.is_some()
            || self.letter_sheet.is_some()
            || self.import_sheet.is_some()
            || self.apps_sheet.is_some()
            || self.export_sheet.is_some()
            || self.changed(leave::Part::Main, cx)
            || self.changed(leave::Part::Row, cx)
        {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let narrow = narrow(window);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let tab = match self.at {
            CvAt::Letters(_) => 1,
            CvAt::Applications => 2,
            CvAt::People(_) => 3,
            _ => 0,
        };
        let problem = self
            .problem
            .as_ref()
            .map(|p| ui::error_box("cv-err", p, self.original, &t, toggle));
        let page = if tab == 0 {
            let left = self.list(&t, window, cx);
            let right = div()
                .id("cv-detail")
                .flex_grow(1.)
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .px(px(20.))
                .py(px(16.))
                .when(!narrow, |d| {
                    d.h_full().overflow_y_scroll().track_scroll(&self.side)
                })
                .child(self.detail(&t, window, cx));
            div()
                .id("cv")
                .size_full()
                .flex()
                .when(narrow, |d| {
                    d.flex_col().overflow_y_scroll().track_scroll(&self.scroll)
                })
                .child(
                    div()
                        .id("cv-list")
                        .flex()
                        .flex_col()
                        .gap(px(9.))
                        .px(px(12.))
                        .py(px(14.))
                        .when(!narrow, |d| {
                            d.w(px(300.))
                                .flex_none()
                                .h_full()
                                .overflow_y_scroll()
                                .border_r_1()
                                .border_color(t.line)
                        })
                        .when(narrow, |d| d.border_b_1().border_color(t.line))
                        .child(left),
                )
                .child(right)
        } else {
            super::main_column()
                .id("cv")
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(self.tab_heading(tab, &t))
                .child(self.tab_body(tab, &t, window, cx))
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(bar(tab, false, problem, &t, cx.entity()))
            .child(div().flex_1().min_h_0().child(page))
            .when_some(
                self.export_sheet.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
            .when_some(
                self.letter_sheet.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
            .when_some(
                self.import_sheet.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
            .when_some(
                self.apps_sheet.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
    }
}
