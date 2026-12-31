//! The title bar (36 px, like Spectrum's) and the status bar (28 px).

use bagel_core::{courses, cv, settings, study};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Global, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Busy, CvAt, Route, Shell, db};
use crate::theme::BagelTheme;
use crate::ui::{self, non_drag};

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
    /// A message in the status bar.
    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.status = text.into();
        cx.notify();
    }

    /// Undoes the last removal or status change and shows the page as it is again.
    pub fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match crate::undo::run(cx) {
            Some(Ok(note)) => {
                self.say(note, cx);
                crate::sync::soon(cx);
                self.refresh(window, cx);
            }
            Some(Err(e)) => self.say(ui::plain(&e), cx),
            None => {}
        }
    }

    /// Data changed outside the page (another device, or Undo): the lists here and the open page
    /// are read again, unless something open on it would be lost. The status bar then offers
    /// "Reload". Settings stays: it reads the data on every frame, and would lose the sync code
    /// just shown and any question.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload(cx);
        if self.route.is_none_or(|r| r == Route::Settings) {
            return;
        }
        let typing = window.context_stack().iter().any(|c| c.contains("Input"));
        if typing || cx.default_global::<Busy>().0 {
            self.stale = true;
            return cx.notify();
        }
        Self::settled(window, cx, |me, window, cx| {
            let Some(route) = me.route.filter(|r| *r != Route::Settings) else {
                return;
            };
            let kept = me
                .read_again
                .clone()
                .is_some_and(|again| again(me.term, window, cx));
            if !kept {
                return me.open(route, None, window, cx);
            }
            me.stale = false;
            cx.notify();
        });
    }

    /// "Reload": the page in place if nothing on it is open, else new from its start.
    fn reload_page(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if cx.default_global::<Busy>().0 {
            self.go(route, window, cx);
        } else {
            self.refresh(window, cx);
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
        let palette = non_drag(ui::press(div().id("palette"), "Search or run a command", t))
            .w(px(340.))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line_strong)
            .bg(t.panel)
            .text_size(px(12.))
            .text_color(t.faint)
            .cursor_pointer()
            .hover(|s| s.border_color(t.faint))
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
                    non_drag(ui::icon_ghost("back", "chl", "Back", t))
                        .when(self.before.is_empty(), |b| b.opacity(0.4))
                        .on_click(cx.listener(|this, _, w, cx| this.back(w, cx))),
                )
                .child(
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
                    non_drag(ui::icon_ghost(
                        "sidebar",
                        "panel",
                        "Show or hide the sidebar",
                        t,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar = !this.sidebar;
                        let hidden = (!this.sidebar).then_some("1");
                        if let Err(e) = settings::set(&db(cx), settings::NO_SIDEBAR, hidden) {
                            tracing::error!(original = e.original(), "the sidebar isn't kept");
                        }
                        cx.notify();
                    })),
                )
            })
            .child(div().w(px(4.)));
        crate::menu::title_bar()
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
        div()
            .h(px(28.))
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
                match crate::root::lock_file(cx) {
                    Err(_) => "The lock's file can't be read",
                    Ok(s) if s.encrypted => "Locked on open · encrypted",
                    Ok(s) if s.on => "Lock on · not encrypted",
                    Ok(_) => "Lock off · not encrypted",
                },
                t,
            ))
            .child(item("spectrum", self.spectrum, t))
            .when_some(crate::sync::notice(cx), |s, n| {
                let look = n.ends_with(crate::sync::LOOK);
                let update = n == crate::sync::UPDATE;
                s.child(link("sync", "sync", n, t).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if look {
                            this.open_settings("Sync", window, cx);
                        } else if update {
                            this.open_settings("About", window, cx);
                        } else {
                            crate::sync::now(cx);
                        }
                    },
                )))
            })
            .when_some(self.route.filter(|_| self.stale), |s, route| {
                s.child(
                    link("reload", "sync", "This page has changed · Reload".into(), t).on_click(
                        cx.listener(move |this, _, w, cx| {
                            this.reload_page(route, w, cx);
                        }),
                    ),
                )
            })
            .when_some(crate::undo::offered(cx), |s, (what, n)| {
                let text = SharedString::from(format!("{what} · Undo"));
                let icon = ui::ui_icon("undo", 13., t.mute);
                s.child(
                    item_link("undo", text.clone(), t)
                        .text_color(t.mute)
                        .child(crate::motion::pop(icon, ("undo-pop", n)))
                        .child(text)
                        .on_click(cx.listener(|this, _, w, cx| this.undo_last(w, cx))),
                )
            })
            .when(!self.status.is_empty(), |s| {
                // cut only when nothing else gives way, and whole under the pointer
                let said = div()
                    .id("status-said")
                    .min_w_0()
                    .text_color(t.mute)
                    .truncate()
                    .child(self.status.clone());
                s.child(ui::whole(said, self.status.clone()))
            })
            .child(div().ml_auto())
            .when(update.read(cx).updated, |s| {
                let text = format!("Updated to {} · What's new", bagel_core::update::CURRENT);
                let update = update.clone();
                s.child(
                    link("updated", "check", text.into(), t).on_click(cx.listener(
                        move |this, _, window, cx| {
                            update.update(cx, |u, _| (u.updated, u.show_notes) = (false, true));
                            this.open_settings("About", window, cx);
                        },
                    )),
                )
            })
            .when_some(update.read(cx).notice(), |s, notice| {
                s.child(
                    link("update", "sync", notice, t)
                        .flex_shrink(50.)
                        .min_w_0()
                        .text_color(t.mute)
                        .on_click(move |_, _, cx| update.update(cx, crate::update::Updates::act)),
                )
            })
            .child(div().flex_none().child(match self.records {
                1 => SharedString::from("1 record"),
                n => format!("{n} records").into(),
            }))
    }
}

/// A status bar item that only informs: in a narrow window it is cut short, so that the links and
/// the record count stay whole.
fn item(glyph: &str, text: &'static str, t: &BagelTheme) -> gpui_kit::Div {
    div()
        .flex_shrink(50.)
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(ui::ui_icon(glyph, 13., t.faint))
        .child(div().min_w_0().truncate().child(text))
}

/// A status bar item that does something when pressed.
fn link(
    id: &'static str,
    glyph: &str,
    text: SharedString,
    t: &BagelTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    item_link(id, text.clone(), t)
        .child(ui::ui_icon(glyph, 13., t.faint))
        .child(div().min_w_0().truncate().child(text))
}

/// `link` before its icon and words.
fn item_link(
    id: &'static str,
    name: SharedString,
    t: &BagelTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    ui::press(div().id(id), name, t)
        .h_full()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.))
        .cursor_pointer()
        .hover(|s| s.text_color(t.text))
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

/// Placeholder view before the first screen is shown.
pub(super) struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
