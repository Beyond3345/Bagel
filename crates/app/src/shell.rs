//! The window's content: title bar, sidebar, the current screen and the status bar. Screens tell the shell
//! where to go with `Nav`; the shell owns the route, the chosen term and the sidebar's lists.

mod chrome;
mod searching;
mod sidebar;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use bagel_core::courses::{self, Course, Term};
use bagel_core::rusqlite::Connection;
use bagel_core::{settings, study};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    Global, InteractiveElement as _, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::palette::Palette;
use crate::screens::cv::Left;
use crate::screens::{
    application::ApplicationPage, assessment::AssessmentPage, course::CoursePage,
    courses::CoursesPage, cv::CvPage, library::LibraryPage, references::ReferencesPage,
    setup::Setup, today::Today,
};
use crate::theme::BagelTheme;
use crate::ui;
use crate::window::save_typed;
use chrome::Blank;
pub use chrome::{remember_pane, settings_pane};

/// The open database, shared by every screen.
pub struct Db(pub Rc<Connection>);

impl Global for Db {}

pub fn db(cx: &App) -> Rc<Connection> {
    cx.global::<Db>().0.clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Today,
    Courses,
    Course(i64),
    Assessment(i64),
    /// Projects, societies and competitions.
    Projects,
    /// The first-run questions again, from Settings.
    Setup,
    /// "Import this folder": a University folder read and added after the user's answers.
    ImportFolder,
    /// The Library's Material view, with an item selected or not.
    Library(Option<i64>),
    /// The Library's References view.
    References,
    Settings,
    /// The CV's Records, Letters, Applications and People tabs.
    Cv(CvAt),
    /// One application (render 8).
    Application(i64),
}

/// Where in the CV: a tab and what is chosen in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CvAt {
    /// The Records tab with the first record chosen.
    Records,
    Profile,
    Record(i64),
    /// A section's settings, and its skills for a skills section.
    Section(i64),
    /// With a letter's sheet open.
    Letters(Option<i64>),
    Applications,
    People(Option<i64>),
}

/// Whether the page showing has something open that a rebuild would lose.
#[derive(Default)]
struct Busy(bool);
impl Global for Busy {}

/// A page calls this while it draws an open sheet, form, wizard or unsaved text: changes from
/// another device then wait for "Reload" in the status bar instead of rebuilding the page. The
/// shell forgets it before every frame, so there is nothing to undo.
pub fn busy(cx: &mut App) {
    cx.default_global::<Busy>().0 = true;
}

/// Something a page starts with, chosen in the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    NewCourse,
    ImportTimetable,
    /// The final grades of this term.
    FinalGrades(i64),
    NewAssessment,
    /// Setup with the terms of the year after the latest.
    NewYear,
    /// The panel for a table from the course outline.
    PasteTable,
    /// The assessment's hand-in panel, open.
    HandIn,
    BackUp,
    /// Shows this term from then on.
    Term(i64),
    /// The page before this one: it leaves the list of those to go back to.
    Back,
}

/// What a screen asks of the shell.
pub enum Nav {
    Go(Route),
    /// The page itself now shows this: where a reload comes back to.
    At(Route),
    /// `Go`, with something started there.
    Start(Route, Start),
    /// It is another day: perhaps in another term.
    NewDay,
    /// Data changed: reload the sidebar and status bar.
    Changed,
    /// Show a short message in the status bar.
    Say(SharedString),
    /// `Go`, then `Say`: going anywhere clears the message and drops the old page's events.
    GoSay(Route, SharedString),
}

/// A page the shell shows.
pub trait Page: Render + EventEmitter<Nav> {
    /// The data was changed by Undo or another computer: reads it again and keeps the place, that
    /// is the tab, the search, what is unfolded and how far it is scrolled. `false` builds the page
    /// new, as when what it shows is gone. Never called with something unsaved in it.
    /// `term` is the one chosen in the sidebar.
    fn read_again(
        &mut self,
        _term: Option<i64>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> bool {
        false
    }
}

/// How many pages Back remembers.
const MOST_BACK: usize = 50;

type ReadAgain = Rc<dyn Fn(Option<i64>, &mut Window, &mut App) -> bool>;

pub struct Shell {
    route: Option<Route>,
    /// The pages before this one, the last at the end.
    before: Vec<Route>,
    screen: AnyView,
    /// `Page::read_again` of the screen.
    read_again: Option<ReadAgain>,
    term: Option<i64>,
    /// The term picked in the sidebar; without one, `term` follows the calendar.
    picked: Option<i64>,
    terms: Vec<Term>,
    courses: Vec<Course>,
    projects: Vec<Course>,
    term_menu: bool,
    sidebar: bool,
    /// Where the sidebar's list is scrolled to.
    side: ScrollHandle,
    status: SharedString,
    /// The data changed under the page while it was busy; it still shows the old data.
    stale: bool,
    /// Why the sidebar's lists couldn't be read; they show what they had.
    unread: Option<SharedString>,
    records: i64,
    library: usize,
    /// Whether Spectrum's project list can be read, in the status bar's words.
    spectrum: &'static str,
    palette: Option<(Entity<Palette>, Subscription)>,
    /// What had the keyboard when it opened.
    before_palette: Option<FocusHandle>,
    focus: FocusHandle,
    /// The page's own part of the window: Tab goes on from here after a page change.
    content: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = cx.observe_window_appearance(window, |_, _, cx| BagelTheme::follow_system(cx));
        let mut shell = Self {
            route: None,
            before: Vec::new(),
            screen: cx.new(|_| Blank).into(),
            read_again: None,
            term: None,
            picked: None,
            terms: Vec::new(),
            courses: Vec::new(),
            projects: Vec::new(),
            term_menu: false,
            sidebar: !matches!(settings::get(&db(cx), settings::NO_SIDEBAR), Ok(Some(_))),
            side: ScrollHandle::new(),
            status: SharedString::default(),
            stale: false,
            unread: None,
            records: 0,
            library: 0,
            spectrum: "",
            palette: None,
            before_palette: None,
            focus: cx.focus_handle(),
            content: cx.focus_handle(),
            subscriptions: vec![follow],
        };
        window.focus(&shell.focus, cx);
        if matches!(study::scale(&db(cx)), Ok(Some(_))) {
            shell.reload(cx);
            crate::update::greet(cx);
            shell.go(chrome::start_route(), window, cx);
            if std::env::var("BAGEL_OPEN").is_ok_and(|v| v == "palette") {
                shell.open_palette(window, cx);
            }
        } else {
            let setup = cx.new(|cx| Setup::new(window, cx));
            shell.show(&setup, window, cx);
        }
        shell
    }

    /// Reloads terms, the chosen term's courses and the record count.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.spectrum = bagel_core::spectrum::data_dir()
            .map(|d| d.join("registry.json"))
            .filter(|f| bagel_core::spectrum::read_registry(f).is_ok())
            .map_or("Spectrum not found", |_| "Spectrum connected");
        let read = self.read(&db(cx));
        self.unread = read.err().map(|e| {
            tracing::error!(original = e.original(), "the sidebar's lists can't be read");
            format!("Lists here may be old or empty. {e}").into()
        });
        cx.notify();
    }

    fn read(&mut self, conn: &bagel_core::rusqlite::Connection) -> bagel_core::Result<()> {
        self.terms = courses::terms(conn)?;
        self.picked = (self.picked).filter(|id| self.terms.iter().any(|t| t.id == *id));
        self.term = self.picked.or_else(|| self.default_term());
        self.courses = match self.term {
            Some(id) => courses::courses(conn, id)?,
            None => Vec::new(),
        };
        self.projects = courses::projects(conn)?;
        self.projects.retain(|p| !p.archived);
        self.records = conn.query_row(
            "SELECT (SELECT count(*) FROM courses) + (SELECT count(*) FROM assessments)",
            [],
            |r| r.get(0),
        )?;
        let library: i64 =
            conn.query_row("SELECT count(*) FROM library_items", [], |r| r.get(0))?;
        self.library = usize::try_from(library).unwrap_or_default();
        Ok(())
    }

    fn default_term(&self) -> Option<i64> {
        courses::default_term(&self.terms, chrono::Local::now().date_naive())
    }

    #[cfg(test)]
    pub fn route(&self) -> Option<Route> {
        self.route
    }

    pub fn term(&self) -> Option<&Term> {
        self.term
            .and_then(|id| self.terms.iter().find(|t| t.id == id))
    }

    #[cfg(test)]
    pub fn searching(&self) -> bool {
        self.palette.is_some()
    }

    fn show<V: Page>(&mut self, view: &Entity<V>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(view, window, |this, _, nav: &Nav, window, cx| match nav {
            Nav::Go(route) => this.go(*route, window, cx),
            Nav::Start(route, start) => this.go_and(*route, Some(*start), window, cx),
            Nav::NewDay => {
                let before = this.term;
                this.reload(cx);
                if this.term != before {
                    this.refresh(window, cx);
                }
            }
            Nav::At(route) => this.route = Some(*route),
            Nav::GoSay(route, text) => {
                this.go(*route, window, cx);
                this.status = text.clone();
            }
            Nav::Changed => {
                this.reload(cx);
                crate::sync::soon(cx);
            }
            Nav::Say(text) => {
                this.status = text.clone();
                cx.notify();
            }
        });
        // keep the appearance observer; replace the previous screen's subscription
        self.subscriptions.truncate(1);
        self.subscriptions.push(sub);
        self.screen = view.clone().into();
        let page = view.clone();
        self.read_again = Some(Rc::new(move |term, window, cx| {
            page.update(cx, |page, cx| page.read_again(term, window, cx))
        }));
        cx.notify();
    }

    /// Moves to a screen, once a field being typed in on this one has saved.
    pub fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.go_and(route, None, window, cx);
    }

    /// `go` from the menu bar or a shortcut: nothing until the first-run questions are answered,
    /// which have no way back.
    pub fn jump(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_some() {
            self.go(route, window, cx);
        }
    }

    /// The page before this one.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // one that was removed since can lead to the page showing
        while self.before.last().is_some_and(|r| Some(*r) == self.route) {
            self.before.pop();
        }
        if let Some(route) = self.before.last().copied() {
            self.go_and(route, Some(Start::Back), window, cx);
        }
    }

    #[cfg(test)]
    pub fn page_has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.content.contains_focused(window, cx)
    }

    pub(crate) fn go_and(
        &mut self,
        route: Route,
        start: Option<Start>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = SharedString::default();
        self.replace(route, start, window, cx);
    }

    /// Opens a page in place of the one showing, once that one has saved. Where the focus is now
    /// says nothing: a quick click takes it from a field before the field hears of it.
    fn replace(
        &mut self,
        route: Route,
        start: Option<Start>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // nothing to save at launch or in the first-run questions
        if self.route.is_none() {
            return self.open(route, start, window, cx);
        }
        Self::settled(window, cx, move |me, window, cx| {
            me.open(route, start, window, cx);
        });
    }

    /// `then`, once a field being typed in has saved.
    fn settled(
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let me = cx.entity();
        window.defer(cx, move |window, cx| {
            save_typed(window, cx);
            window.defer(cx, move |window, cx| {
                me.update(cx, |me, cx| then(me, window, cx));
            });
        });
    }

    /// Settings, at the section with this name.
    pub fn open_settings(&mut self, pane: &str, window: &mut Window, cx: &mut Context<Self>) {
        remember_pane(crate::screens::settings::pane(pane), cx);
        self.jump(Route::Settings, window, cx);
    }

    /// Gives the keyboard to the palette while it is open, else to an open sheet, else to the shell.
    pub fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match &self.palette {
            Some((palette, _)) => palette.focus_handle(cx),
            None => cx
                .default_global::<ui::OpenSheet>()
                .0
                .clone()
                .unwrap_or_else(|| self.focus.clone()),
        };
        window.focus(&focus, cx);
    }

    fn open(
        &mut self,
        route: Route,
        start: Option<Start>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // a page that stays shows its question, which the palette would cover
        self.close_palette(window, cx);
        self.term_menu = false;
        // the CV's forms save themselves first, or stay to say why they can't
        let me = cx.weak_entity();
        let left = crate::form::may_leave_then(window, cx, move |window, cx| {
            let _ = me.update(cx, |me, cx| me.go_and(route, start, window, cx));
        });
        if left == Left::Stay {
            return cx.notify();
        }
        if let Some(Start::Term(id)) = start {
            self.picked = (self.default_term() != Some(id)).then_some(id);
            self.reload(cx);
        }
        // a new term may have started since the last page
        if self.route.is_none() || matches!(route, Route::Today | Route::Courses) {
            self.reload(cx);
        }
        let (route, term) = (chrome::reachable(route, cx), self.term);
        if start == Some(Start::Back) {
            self.before.pop();
        } else if let Some(was) = self.route.filter(|was| *was != route) {
            self.before.push(was);
            let over = self.before.len().saturating_sub(MOST_BACK);
            self.before.drain(..over);
        }
        self.route = Some(route);
        // the sidebar's first and last rows may be out of sight in a small window
        match route {
            Route::Today | Route::Courses => self.side.set_offset(gpui_kit::Point::default()),
            Route::Library(_) | Route::References | Route::Cv(_) | Route::Application(_) => {
                self.side.scroll_to_bottom();
            }
            _ => {}
        }
        self.stale = false;
        window.focus(&self.content, cx);
        if left == Left::Saved {
            self.status = left.note();
        }
        match route {
            Route::Today => {
                let v = cx.new(|cx| Today::new(term, window, cx));
                self.show(&v, window, cx);
            }
            Route::Courses => {
                let v = cx.new(|cx| CoursesPage::new(term, window, cx));
                v.update(cx, |v, cx| match start {
                    Some(Start::NewCourse) => v.new_course(window, cx),
                    Some(Start::ImportTimetable) => CoursesPage::import_timetable(window, cx),
                    Some(Start::FinalGrades(term)) => v.enter_grades(term, window, cx),
                    _ => {}
                });
                self.show(&v, window, cx);
            }
            Route::Course(id) => {
                let v = cx.new(|cx| CoursePage::new(id, window, cx));
                v.update(cx, |v, cx| match start {
                    Some(Start::NewAssessment) => v.new_assessment(window, cx),
                    Some(Start::PasteTable) => v.open_paste(window, cx),
                    _ => {}
                });
                self.show(&v, window, cx);
            }
            Route::Assessment(id) => {
                let v = cx.new(|cx| AssessmentPage::new(id, window, cx));
                if start == Some(Start::HandIn) {
                    v.update(cx, |v, cx| v.hand_in(window, cx));
                }
                self.show(&v, window, cx);
            }
            Route::Projects => {
                let v = cx.new(|cx| crate::screens::projects::ProjectsPage::new(window, cx));
                self.show(&v, window, cx);
            }
            Route::Setup => {
                let v = cx.new(|cx| match start {
                    Some(Start::NewYear) => Setup::new_year(window, cx),
                    _ => Setup::again(window, cx),
                });
                self.show(&v, window, cx);
            }
            Route::ImportFolder => {
                let v = cx.new(|cx| crate::screens::import_folder::ImportFolder::new(window, cx));
                self.show(&v, window, cx);
            }
            Route::Library(item) => {
                let v = cx.new(|cx| LibraryPage::new(item, window, cx));
                self.show(&v, window, cx);
            }
            Route::References => {
                let v = cx.new(|cx| ReferencesPage::new(window, cx));
                self.show(&v, window, cx);
            }
            Route::Settings => {
                if start == Some(Start::BackUp) {
                    remember_pane(crate::screens::settings::pane("Backup"), cx);
                }
                let v = cx.new(|cx| crate::screens::settings::SettingsPage::new(window, cx));
                // shown first, so the page's messages arrive
                self.show(&v, window, cx);
                if start == Some(Start::BackUp) {
                    v.update(cx, |v, cx| v.back_up_now(window, cx));
                }
            }
            Route::Cv(at) => {
                let v = cx.new(|cx| CvPage::new(at, window, cx));
                if let (CvAt::Letters(Some(_)), Some(Route::Application(id))) =
                    (at, self.before.last())
                {
                    v.update(cx, |v, _| v.letter_for = Some(*id));
                }
                self.show(&v, window, cx);
            }
            Route::Application(id) => {
                let v = cx.new(|cx| ApplicationPage::new(id, window, cx));
                self.show(&v, window, cx);
            }
        }
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // the page draws after this and says so again if it is
        cx.default_global::<Busy>().0 = false;
        let t = ui::theme(cx);
        let set_up = self.route.is_some();
        let me = cx.weak_entity();
        let body = div()
            .flex_grow(1.)
            .min_h_0()
            .flex()
            .when(set_up && self.sidebar, |b| b.child(self.sidebar(&t, cx)))
            .child(
                div()
                    .track_focus(&self.content)
                    .flex_grow(1.)
                    .min_w_0()
                    .h_full()
                    .child(self.screen.clone()),
            );
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(12.5))
            .font(BagelTheme::ui_font())
            .child(crate::clicks::watch(move |cx| {
                let shell = me.upgrade()?;
                let shell = shell.read(cx);
                Some((shell.screen.clone(), shell.palette.is_some()))
            }))
            .child(self.title_bar(&t, cx))
            .child(body)
            .when(set_up, |w| w.child(self.status_bar(&t, cx)))
            .when_some(
                self.palette.as_ref().map(|(p, _)| p.clone()),
                ParentElement::child,
            )
    }
}
