//! The window: title bar, sidebar, the current screen and the status bar. Screens tell the shell
//! where to go with `Nav`; the shell owns the route, the chosen term and the sidebar's lists.

mod chrome;

use std::rc::Rc;

use bagel_core::courses::{self, Course, Term};
use bagel_core::rusqlite::Connection;
use bagel_core::{calendar, study};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, FontWeight, Global,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use crate::palette::{Act, Chosen, Palette};
use crate::screens::{
    application::ApplicationPage, assessment::AssessmentPage, course::CoursePage,
    courses::CoursesPage, cv::CvPage, library::LibraryPage, references::ReferencesPage,
    setup::Setup, today::Today,
};
use crate::theme::BagelTheme;
use crate::ui;
use chrome::{Blank, nav_item};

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

/// What a screen asks of the shell.
pub enum Nav {
    Go(Route),
    /// Data changed: reload the sidebar and status bar.
    Changed,
    /// Show a short message in the status bar.
    Say(SharedString),
    /// `Go`, then `Say`: going anywhere clears the message and drops the old page's events.
    GoSay(Route, SharedString),
}

pub struct Shell {
    route: Option<Route>,
    screen: AnyView,
    term: Option<i64>,
    terms: Vec<Term>,
    courses: Vec<Course>,
    projects: Vec<Course>,
    term_menu: bool,
    sidebar: bool,
    status: SharedString,
    records: i64,
    library: usize,
    palette: Option<(Entity<Palette>, Subscription)>,
    focus: FocusHandle,
    subscriptions: Vec<Subscription>,
}

gpui_kit::actions!(bagel, [OpenPalette, OpenSettings]);

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = cx.observe_window_appearance(window, |_, _, cx| BagelTheme::follow_system(cx));
        let mut shell = Self {
            route: None,
            screen: cx.new(|_| Blank).into(),
            term: None,
            terms: Vec::new(),
            courses: Vec::new(),
            projects: Vec::new(),
            term_menu: false,
            sidebar: true,
            status: SharedString::default(),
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

    /// A message in the status bar.
    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = text.into();
        cx.notify();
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

    fn show<V: Render + EventEmitter<Nav>>(
        &mut self,
        view: &Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.subscribe_in(view, window, |this, _, nav: &Nav, window, cx| match nav {
            Nav::Go(route) => this.go(*route, window, cx),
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
        cx.notify();
    }

    pub fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_none() {
            self.reload(cx);
        }
        self.route = Some(route);
        self.term_menu = false;
        self.status = SharedString::default();
        let term = self.term;
        match route {
            Route::Today => {
                let v = cx.new(|cx| Today::new(term, window, cx));
                self.show(&v, window, cx);
            }
            Route::Courses => {
                let v = cx.new(|cx| CoursesPage::new(term, window, cx));
                self.show(&v, window, cx);
            }
            Route::Course(id) => {
                let v = cx.new(|cx| CoursePage::new(id, window, cx));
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
                let v = cx.new(|cx| crate::screens::settings::SettingsPage::new(window, cx));
                self.show(&v, window, cx);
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

    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route.is_none() || self.palette.is_some() {
            return;
        }
        let palette = cx.new(|cx| Palette::new(window, cx));
        let sub = cx.subscribe_in(
            &palette,
            window,
            |this, _, Chosen(act): &Chosen, window, cx| {
                this.palette = None;
                window.focus(&this.focus, cx);
                match act {
                    Some(Act::Go(route)) => this.go(*route, window, cx),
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

    fn pick_term(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.term = Some(id);
        self.reload(cx);
        let route = match self.route {
            Some(Route::Courses) => Route::Courses,
            _ => Route::Today,
        };
        self.go(route, window, cx);
    }

    #[allow(clippy::too_many_lines)] // the sidebar's items, read top to bottom
    fn sidebar(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = |r: Route| self.route == Some(r);
        let open_course = match self.route {
            Some(Route::Course(c)) => Some(c),
            Some(Route::Assessment(a)) => courses::assessment(&db(cx), a).ok().map(|a| a.course_id),
            _ => None,
        };
        let course_on = |id: i64| open_course == Some(id);
        let term_label: SharedString = self.term().map_or("No term".into(), |t| {
            format!("{} · {}", t.year, t.name).into()
        });
        let mut side = div()
            .w(px(200.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(8.))
            .py(px(10.))
            .border_r_1()
            .border_color(t.line)
            .child(
                nav_item("nav-today", "home", "Today", on(Route::Today), None, t)
                    .on_click(cx.listener(|this, _, w, cx| this.go(Route::Today, w, cx))),
            )
            .child(
                nav_item(
                    "nav-courses",
                    "courses",
                    "Courses",
                    on(Route::Courses),
                    Some(self.courses.len()),
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Courses, w, cx))),
            )
            .child(
                div()
                    .id("term-switch")
                    .h(px(22.))
                    .pl(px(26.))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.faint)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text))
                    .child(term_label)
                    .child(ui::ui_icon("chd", 12., t.faint))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.term_menu = !this.term_menu;
                        cx.notify();
                    })),
            );
        if self.term_menu {
            side = side.child(ui::panel(t).mx(px(4.)).py(px(4.)).children(
                self.terms.iter().rev().map(|term| {
                    let id = term.id;
                    div()
                        .id(("term", u64::try_from(id).unwrap_or_default()))
                        .px(px(10.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .when(Some(id) == self.term, |s| {
                            s.font_weight(FontWeight::SEMIBOLD)
                        })
                        .hover(|s| s.bg(t.subtle))
                        .child(SharedString::from(format!("{} · {}", term.year, term.name)))
                        .on_click(cx.listener(move |this, _, w, cx| this.pick_term(id, w, cx)))
                }),
            ));
        }
        for c in &self.courses {
            side = side.child(Self::side_course(c, course_on(c.id), t, cx));
        }
        side = side.child(
            nav_item(
                "nav-projects",
                "flag",
                "Projects",
                on(Route::Projects),
                Some(self.projects.len()),
                t,
            )
            .on_click(cx.listener(|this, _, w, cx| this.go(Route::Projects, w, cx))),
        );
        for c in &self.projects {
            side = side.child(Self::side_course(c, course_on(c.id), t, cx));
        }
        side.child(self.library_item(t, cx))
            .child(
                nav_item(
                    "nav-cv",
                    "award",
                    "CV",
                    matches!(self.route, Some(Route::Cv(_) | Route::Application(_))),
                    None,
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Cv(CvAt::Records), w, cx))),
            )
            .child(div().flex_grow(1.))
            .child(div().h(px(1.)).mx(px(4.)).my(px(6.)).bg(t.line))
            .child(
                nav_item(
                    "nav-settings",
                    "sliders",
                    "Settings",
                    self.route == Some(Route::Settings),
                    None,
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Settings, w, cx))),
            )
            .child({
                let on = crate::root::lock_state(cx).on;
                nav_item("nav-lock", "lock", "Lock now", false, None, t)
                    .when(!on, |n| n.opacity(0.45))
                    .when(on, |n| {
                        n.on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(crate::root::LockNow), cx);
                        })
                    })
            })
    }

    fn library_item(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let on = matches!(self.route, Some(Route::Library(_) | Route::References));
        nav_item(
            "nav-library",
            "library",
            "Library",
            on,
            Some(self.library),
            t,
        )
        .on_click(cx.listener(|this, _, w, cx| this.go(Route::Library(None), w, cx)))
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let set_up = self.route.is_some();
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
            .on_action(cx.listener(|this, _: &OpenPalette, w, cx| this.open_palette(w, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, w, cx| {
                this.go(Route::Settings, w, cx);
            }))
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(12.5))
            .font(BagelTheme::ui_font())
            .child(self.title_bar(&t, cx))
            .child(body)
            .when(set_up, |w| w.child(self.status_bar(&t, cx)))
            .when_some(
                self.palette.as_ref().map(|(p, _)| p.clone()),
                ParentElement::child,
            )
    }
}
