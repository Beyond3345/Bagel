//! The window's content: title bar, sidebar, the current screen and the status bar. Screens tell the shell
//! where to go with `Nav`; the shell owns the route, the chosen term and the sidebar's lists.

mod chrome;
mod sidebar;

use std::rc::Rc;

use bagel_core::courses::{self, Course, Term};
use bagel_core::rusqlite::Connection;
use bagel_core::{calendar, study};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    Global, InteractiveElement as _, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::palette::{Act, Chosen, Palette};
use crate::screens::cv::{Left, may_leave};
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
    NewAssessment,
    BackUp,
}

/// What a screen asks of the shell.
pub enum Nav {
    Go(Route),
    /// The page itself now shows this: where a reload comes back to.
    At(Route),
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

type ReadAgain = Rc<dyn Fn(Option<i64>, &mut Window, &mut App) -> bool>;

pub struct Shell {
    route: Option<Route>,
    screen: AnyView,
    /// `Page::read_again` of the screen.
    read_again: Option<ReadAgain>,
    term: Option<i64>,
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
    records: i64,
    library: usize,
    palette: Option<(Entity<Palette>, Subscription)>,
    focus: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = cx.observe_window_appearance(window, |_, _, cx| BagelTheme::follow_system(cx));
        let mut shell = Self {
            route: None,
            screen: cx.new(|_| Blank).into(),
            read_again: None,
            term: None,
            terms: Vec::new(),
            courses: Vec::new(),
            projects: Vec::new(),
            term_menu: false,
            sidebar: true,
            side: ScrollHandle::new(),
            status: SharedString::default(),
            stale: false,
            records: 0,
            library: 0,
            palette: None,
            focus: cx.focus_handle(),
            subscriptions: vec![follow],
        };
        window.focus(&shell.focus, cx);
        if matches!(study::scale(&db(cx)), Ok(Some(_))) {
            shell.reload(cx);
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
        let conn = db(cx);
        self.terms = courses::terms(&conn).unwrap_or_default();
        if self
            .term
            .is_none_or(|id| !self.terms.iter().any(|t| t.id == id))
        {
            let dates: Vec<_> = self
                .terms
                .iter()
                .map(|t| (t.id, t.starts, t.ends))
                .collect();
            let today = chrono::Local::now().date_naive();
            self.term = calendar::current_term(&dates, today).or(self.terms.first().map(|t| t.id));
        }
        self.courses = self
            .term
            .and_then(|id| courses::courses(&conn, id).ok())
            .unwrap_or_default();
        self.projects = courses::projects(&conn).unwrap_or_default();
        self.projects.retain(|p| !p.archived);
        self.records = conn
            .query_row(
                "SELECT (SELECT count(*) FROM courses) + (SELECT count(*) FROM assessments)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        self.library = conn
            .query_row("SELECT count(*) FROM library_items", [], |r| {
                r.get::<_, i64>(0)
            })
            .map_or(0, |n| usize::try_from(n).unwrap_or_default());
        cx.notify();
    }

    pub fn term(&self) -> Option<&Term> {
        self.term
            .and_then(|id| self.terms.iter().find(|t| t.id == id))
    }

    #[cfg(test)]
    pub fn on(&self) -> Option<Route> {
        self.route
    }

    fn show<V: Page>(&mut self, view: &Entity<V>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(view, window, |this, _, nav: &Nav, window, cx| match nav {
            Nav::Go(route) => this.go(*route, window, cx),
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

    fn go_and(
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
        // the CV's forms save themselves first, or stay to say why they can't
        let left = may_leave(window, cx);
        if left == Left::Stay {
            return cx.notify();
        }
        if self.route.is_none() {
            self.reload(cx);
        }
        let (route, term) = (chrome::reachable(route, cx), self.term);
        self.route = Some(route);
        self.term_menu = false;
        self.stale = false;
        window.focus(&self.focus, cx);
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
                    _ => {}
                });
                self.show(&v, window, cx);
            }
            Route::Course(id) => {
                let v = cx.new(|cx| CoursePage::new(id, window, cx));
                if start == Some(Start::NewAssessment) {
                    v.update(cx, |v, cx| v.new_assessment(window, cx));
                }
                self.show(&v, window, cx);
            }
            Route::Assessment(id) => {
                let v = cx.new(|cx| AssessmentPage::new(id, window, cx));
                self.show(&v, window, cx);
            }
            Route::Projects => {
                let v = cx.new(|cx| crate::screens::projects::ProjectsPage::new(window, cx));
                self.show(&v, window, cx);
            }
            Route::Setup => {
                let v = cx.new(|cx| Setup::again(window, cx));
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
                self.show(&v, window, cx);
            }
            Route::Application(id) => {
                let v = cx.new(|cx| ApplicationPage::new(id, window, cx));
                self.show(&v, window, cx);
            }
        }
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_none() {
            return;
        }
        if self.palette.is_some() {
            return self.take_focus(window, cx);
        }
        let here = self.open_course(cx);
        let courses: Vec<(i64, String)> = self
            .courses
            .iter()
            .chain(&self.projects)
            .filter(|c| here.is_none_or(|id| id == c.id))
            .map(|c| (c.id, c.short().to_owned()))
            .collect();
        let palette = cx.new(|cx| Palette::new(courses, here.is_some(), window, cx));
        let sub = cx.subscribe_in(
            &palette,
            window,
            |this, _, Chosen(act): &Chosen, window, cx| {
                this.palette = None;
                this.take_focus(window, cx);
                match act {
                    Some(Act::Go(route)) => this.go(*route, window, cx),
                    Some(Act::Start(route, start)) => {
                        this.go_and(*route, Some(*start), window, cx);
                    }
                    Some(Act::Settings(pane)) => this.open_settings(pane, window, cx),
                    Some(Act::SyncNow) if crate::sync::notice(cx).is_none() => {
                        this.open_settings("Sync", window, cx);
                    }
                    Some(Act::SyncNow) => crate::sync::now(cx),
                    Some(Act::LockNow) => {
                        window.dispatch_action(Box::new(crate::menu::LockNow), cx);
                    }
                    Some(Act::ToggleSidebar) => this.sidebar = !this.sidebar,
                    Some(Act::Open(path, true)) => {
                        let me = cx.entity();
                        let say: crate::screens::files::Say = std::rc::Rc::new(move |text, cx| {
                            me.update(cx, |this, cx| {
                                this.status = text.into();
                                cx.notify();
                            });
                        });
                        crate::screens::files::open_in_spectrum(path.clone(), say, cx);
                    }
                    Some(Act::Open(path, false)) => cx.open_with_system(path),
                    None => {}
                }
                cx.notify();
            },
        );
        self.palette = Some((palette, sub));
        cx.notify();
    }

    /// The course or project the page showing belongs to.
    fn open_course(&self, cx: &App) -> Option<i64> {
        match self.route {
            Some(Route::Course(c)) => Some(c),
            Some(Route::Assessment(a)) => courses::assessment(&db(cx), a).ok().map(|a| a.course_id),
            _ => None,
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
