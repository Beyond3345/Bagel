//! The title bar (36 px, like Spectrum's) and the status bar (26 px).

use bagel_core::{courses, cv, study};
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, FontWeight, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CvAt, Route, Shell, db};
use crate::theme::BagelTheme;
use crate::ui::{self, hue_of, non_drag};

pub const TITLE_BAR_HEIGHT: f32 = 36.;

/// The Settings section last shown, so that a refresh and "Run setup again" come back to it.
#[derive(Default)]
struct Pane(usize);
impl Global for Pane {}

pub fn settings_pane(cx: &App) -> usize {
    cx.try_global::<Pane>().map_or(0, |p| p.0)
}

pub fn remember_pane(pane: usize, cx: &mut App) {
    cx.default_global::<Pane>().0 = pane;
}

/// Where a request to go somewhere leads. Until the first-run questions are answered only
/// Settings opens, to restore or join; everything else leads back to them.
pub(super) fn reachable(route: Route, cx: &App) -> Route {
    if route == Route::Settings || matches!(study::scale(&db(cx)), Ok(Some(_))) {
        route
    } else {
        Route::Setup
    }
}

impl Shell {
    /// Another device changed data: reload, and rebuild the open screen from the new data unless
    /// a field there is being typed in (it shows the new data when next opened).
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(cx);
        let typing = window.focused(cx).is_some_and(|f| f != self.focus);
        if let Some(route) = self.route.filter(|_| !typing) {
            self.go(route, window, cx);
        }
    }

    pub(super) fn crumb(&self, cx: &App) -> SharedString {
        let conn = db(cx);
        match self.route {
            None => "Welcome".into(),
            Some(Route::Today) => "Today".into(),
            Some(Route::Courses) => "Courses".into(),
            Some(Route::Course(id)) => courses::course(&conn, id).map_or("Course".into(), |c| {
                let place = if c.is_project() {
                    "Projects"
                } else {
                    "Courses"
                };
                format!("{place} › {}", c.short()).into()
            }),
            Some(Route::Projects) => "Projects".into(),
            Some(Route::Setup) => "Settings › Setup".into(),
            Some(Route::ImportFolder) => "Settings › Import a folder".into(),
            Some(Route::Assessment(id)) => courses::assessment(&conn, id)
                .and_then(|a| Ok((courses::course(&conn, a.course_id)?, a)))
                .map_or("Assessment".into(), |(c, a)| {
                    format!("{} › {}", c.short(), a.title).into()
                }),
            // the selected item changes inside the page, so the crumb names only the view
            Some(Route::Library(_)) => "Library".into(),
            Some(Route::References) => "Library › References".into(),
            Some(Route::Settings) => "Settings".into(),
            Some(Route::Cv(at)) => match at {
                CvAt::Letters(_) => "CV › Letters",
                CvAt::Applications => "CV › Applications",
                CvAt::People(_) => "CV › People",
                _ => "CV › Records",
            }
            .into(),
            Some(Route::Application(id)) => cv::application(&conn, id)
                .map_or("CV › Applications".into(), |a| {
                    format!("CV › Applications › {}", a.title).into()
                }),
        }
    }

    pub(super) fn title_bar(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let set_up = self.route.is_some();
        let palette = non_drag(div().id("palette"))
            .w(px(340.))
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .text_size(px(12.))
            .text_color(t.faint)
            .cursor_pointer()
            .hover(|s| s.border_color(t.line_strong))
            .on_click(cx.listener(|this, _, w, cx| this.open_palette(w, cx)))
            .child(ui::ui_icon("search", 14., t.faint))
            .child("Search or run a command")
            .child(
                div()
                    .ml_auto()
                    .px(px(5.))
                    .border_1()
                    .border_color(t.line)
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .child(if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl K"
                    }),
            );
        let row = div()
            .w(px(0.))
            .flex_grow(1.)
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.))
            // room for the window buttons on macOS
            .when(cfg!(target_os = "macos"), |r| r.pl(px(72.)))
            .when(set_up, |r| {
                r.child(
                    non_drag(ui::ghost("home", Some("home"), "Home", t))
                        .on_click(cx.listener(|this, _, w, cx| this.go(Route::Today, w, cx))),
                )
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.mute)
                    .truncate()
                    .child(self.crumb(cx)),
            )
            .child(div().flex_grow(1.))
            .when(set_up, |r| r.child(palette))
            .child(div().flex_grow(1.))
            .when(set_up, |r| {
                r.child(
                    non_drag(ui::ghost("sidebar", Some("panel"), "", t)).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.sidebar = !this.sidebar;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().w(px(4.)));
        TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(t.bg)
            .border_color(t.line)
            .child(row)
    }

    pub(super) fn status_bar(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let update = crate::update::updates(cx);
        let spectrum = bagel_core::spectrum::data_dir()
            .map(|d| d.join("registry.json"))
            .is_some_and(|f| bagel_core::spectrum::read_registry(&f).is_ok());
        div()
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(12.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .text_color(t.faint)
            .child(item(
                "lock",
                match crate::root::lock_state(cx) {
                    s if s.encrypted => "Locked on open · encrypted",
                    s if s.on => "Lock on · not encrypted",
                    _ => "Lock off · not encrypted",
                },
                t,
            ))
            .child(item(
                "spectrum",
                if spectrum {
                    "Spectrum connected"
                } else {
                    "Spectrum not found"
                },
                t,
            ))
            .when_some(crate::sync::notice(cx), |s, n| {
                s.child(
                    div()
                        .id("sync")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text))
                        .child(ui::ui_icon("sync", 13., t.faint))
                        .child(n)
                        .on_click(|_, _, cx| crate::sync::now(cx)),
                )
            })
            .when(!self.status.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(t.mute)
                        .truncate()
                        .child(self.status.clone()),
                )
            })
            .child(div().ml_auto())
            .when_some(update.read(cx).notice(), |s, notice| {
                s.child(
                    div()
                        .id("update")
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_color(t.mute)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.text))
                        .child(ui::ui_icon("sync", 13., t.faint))
                        .child(notice)
                        .on_click(move |_, _, cx| update.update(cx, crate::update::Updates::act)),
                )
            })
            .child(SharedString::from(format!("{} records", self.records)))
    }
}

fn item(glyph: &str, text: &'static str, t: &BagelTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(ui::ui_icon(glyph, 13., t.faint))
        .child(text)
}

/// `BAGEL_OPEN=course:3` (or `assessment:7`, `courses`, `library`, `library:2`, `references`,
/// `cv`, `cv:profile`, `record:4`, `section:2`, `letters`, `letter:1`, `applications`, `people`,
/// `application:1`, `export:1`, `import`, `settings`, `settings:3`, `palette`) opens a screen at launch: for visual
/// checks, where the window may not repaint after a click.
pub(super) fn start_route() -> Route {
    let v = std::env::var("BAGEL_OPEN").unwrap_or_default();
    let (name, n) = v
        .split_once(':')
        .map_or((v.as_str(), None), |(a, b)| (a, b.parse::<i64>().ok()));
    match (name, n) {
        ("courses", _) => Route::Courses,
        ("projects", _) => Route::Projects,
        ("setup", _) => Route::Setup,
        ("import-folder", _) => Route::ImportFolder,
        ("library", n) => Route::Library(n),
        ("references", _) => Route::References,
        ("settings", _) => Route::Settings,
        ("course", Some(n)) => Route::Course(n),
        ("assessment", Some(n)) => Route::Assessment(n),
        ("cv", _) if v == "cv:profile" => Route::Cv(CvAt::Profile),
        ("cv" | "import", _) => Route::Cv(CvAt::Records),
        ("record", Some(n)) => Route::Cv(CvAt::Record(n)),
        ("section", Some(n)) => Route::Cv(CvAt::Section(n)),
        ("letters", _) => Route::Cv(CvAt::Letters(None)),
        ("letter", n) => Route::Cv(CvAt::Letters(n)),
        ("applications", _) => Route::Cv(CvAt::Applications),
        ("people", n) => Route::Cv(CvAt::People(n)),
        ("application" | "export", Some(n)) => Route::Application(n),
        _ => Route::Today,
    }
}

/// One sidebar destination: its icon, name and an optional count.
pub(super) fn nav_item(
    id: &'static str,
    glyph: &str,
    text: &'static str,
    on: bool,
    count: Option<usize>,
    t: &BagelTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (k, fill) = t.hue(crate::theme::Hue::Blue);
    div()
        .id(id)
        .h(px(29.))
        .px(px(9.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(9.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .cursor_pointer()
        .when(on, |s| {
            s.bg(fill).text_color(k).font_weight(FontWeight::SEMIBOLD)
        })
        .when(!on, |s| s.text_color(t.text).hover(|s| s.bg(t.subtle)))
        .child(ui::ui_icon(glyph, 15., if on { k } else { t.mute }))
        .child(text)
        .when_some(count.filter(|&n| n > 0), |s, n| {
            s.child(
                div()
                    .ml_auto()
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(SharedString::from(n.to_string())),
            )
        })
}

/// Placeholder view before the first screen is shown.
pub(super) struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Shell {
    /// One course or project under its heading in the sidebar.
    pub(super) fn side_course(
        c: &courses::Course,
        selected: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let (id, hue) = (c.id, hue_of(c.hue.as_deref()));
        let (k, fill) = t.hue(hue);
        let fallback = if c.is_project() { "flag" } else { "book" };
        div()
            .id(("side-course", u64::try_from(id).unwrap_or_default()))
            .h(px(26.))
            .pl(px(26.))
            .pr(px(9.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .text_size(px(12.))
            .cursor_pointer()
            .when(selected, |s| {
                s.bg(fill)
                    .text_color(t.text)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!selected, |s| {
                s.text_color(t.mute).hover(|s| s.bg(t.subtle))
            })
            .child(ui::icon(
                crate::assets::course_icon(c.icon.as_deref().unwrap_or(fallback)),
                14.,
                k,
            ))
            .child(
                div()
                    .truncate()
                    .child(SharedString::from(c.short().to_owned())),
            )
            .on_click(cx.listener(move |this, _, w, cx| this.go(Route::Course(id), w, cx)))
    }
}
