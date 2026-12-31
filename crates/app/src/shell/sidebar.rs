//! The sidebar: the main places, the chosen term's courses and the projects in a part that
//! scrolls; Settings and Lock now stay at the bottom.

use bagel_core::courses;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill,
    linear_color_stop, linear_gradient, px,
};

use super::{CvAt, Route, Shell, Start};
use crate::theme::BagelTheme;
use crate::theme::Hue;
use crate::ui::{self, hue_of};

impl Shell {
    fn pick_term(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let route = match self.route {
            Some(Route::Courses) => Route::Courses,
            _ => Route::Today,
        };
        // set once the page may go: one that stays belongs to the term it was in
        self.go_and(route, Some(Start::Term(id)), window, cx);
    }

    #[allow(clippy::too_many_lines)] // the sidebar's items, read top to bottom
    pub(super) fn sidebar(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let on = |r: Route| self.route == Some(r);
        let open_course = self.open_course(cx);
        let course_on = |id: i64| open_course == Some(id);
        // a long year is cut, not the term in it
        let (year, term) = self.term().map_or_else(
            || ("No term".to_owned(), String::new()),
            |t| (t.year.clone(), format!(" · {}", t.name)),
        );
        let mut side = div()
            .id("side-scroll")
            .flex_grow(1.)
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .overflow_y_scroll()
            .child(
                nav_item(
                    "nav-today",
                    "home",
                    "Today",
                    on(Route::Today),
                    None,
                    Hue::Amber,
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Today, w, cx))),
            )
            .child(
                nav_item(
                    "nav-courses",
                    "courses",
                    "Courses",
                    on(Route::Courses),
                    Some(self.courses.len()),
                    Hue::Blue,
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Courses, w, cx))),
            )
            .child(
                ui::press(div().id("term-switch"), format!("Term: {year}{term}"), t)
                    .aria_expanded(self.term_menu)
                    .h(px(28.))
                    .flex_none()
                    .rounded(px(8.))
                    .pl(px(26.))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.faint)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text))
                    .child(div().min_w_0().truncate().child(year))
                    .child(div().flex_none().whitespace_nowrap().child(term))
                    .child(ui::ui_icon("chd", 12., t.faint).ml(px(5.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.term_menu = !this.term_menu;
                        cx.notify();
                    })),
            );
        if self.term_menu {
            side = side.child(ui::panel(t).flex_none().mx(px(4.)).py(px(4.)).children(
                self.terms.iter().rev().map(|term| {
                    let id = term.id;
                    let name = SharedString::from(format!("{} · {}", term.year, term.name));
                    let key = ("term", u64::try_from(id).unwrap_or_default());
                    ui::press(div().id(key), name.clone(), t)
                        .min_h(px(28.))
                        .px(px(10.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .when(Some(id) == self.term, |s| {
                            s.font_weight(FontWeight::SEMIBOLD)
                        })
                        .hover(|s| s.bg(t.subtle))
                        .child(name)
                        .on_click(cx.listener(move |this, _, w, cx| this.pick_term(id, w, cx)))
                }),
            ));
        }
        for c in &self.courses {
            side = side.child(Self::side_course(c, course_on(c.id), t, cx));
        }
        // one of another term, or an archived project, is listed while it is open
        let elsewhere = open_course
            .filter(|id| {
                !self
                    .courses
                    .iter()
                    .chain(&self.projects)
                    .any(|c| c.id == *id)
            })
            .and_then(|id| courses::course(&crate::shell::db(cx), id).ok());
        if let Some(c) = elsewhere.as_ref().filter(|c| !c.is_project()) {
            side = side.child(Self::side_course(c, true, t, cx));
        }
        side = side.child(
            nav_item(
                "nav-projects",
                "flag",
                "Projects",
                on(Route::Projects),
                Some(self.projects.len()),
                Hue::Purple,
                t,
            )
            .on_click(cx.listener(|this, _, w, cx| this.go(Route::Projects, w, cx))),
        );
        for c in &self.projects {
            side = side.child(Self::side_course(c, course_on(c.id), t, cx));
        }
        if let Some(c) = elsewhere.as_ref().filter(|c| c.is_project()) {
            side = side.child(Self::side_course(c, true, t, cx));
        }
        side = side.child(self.library_item(t, cx)).child(
            nav_item(
                "nav-cv",
                "award",
                "CV",
                matches!(self.route, Some(Route::Cv(_) | Route::Application(_))),
                None,
                Hue::Magenta,
                t,
            )
            .on_click(cx.listener(|this, _, w, cx| this.go(Route::Cv(CvAt::Records), w, cx))),
        );
        div()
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
            .children(self.unread.clone().map(|why| {
                let red = t.hue(Hue::Red).0;
                ui::muted(why, t).px(px(8.)).pb(px(6.)).text_color(red)
            }))
            .child(
                div()
                    .relative()
                    .flex_grow(1.)
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(side.track_scroll(&self.side))
                    .child(fade(self.side.clone(), t.bg)),
            )
            .child(div().h(px(1.)).flex_none().mx(px(4.)).my(px(6.)).bg(t.line))
            .child(
                nav_item(
                    "nav-settings",
                    "sliders",
                    "Settings",
                    self.route == Some(Route::Settings),
                    None,
                    Hue::Grey,
                    t,
                )
                .on_click(cx.listener(|this, _, w, cx| this.go(Route::Settings, w, cx))),
            )
            // with the lock off there is nothing to lock: Settings › Security turns it on
            .when(crate::root::lock_state(cx).on, |side| {
                side.child(
                    nav_item("nav-lock", "lock", "Lock now", false, None, Hue::Grey, t).on_click(
                        |_, window, cx| {
                            window.dispatch_action(Box::new(crate::menu::LockNow), cx);
                        },
                    ),
                )
            })
    }

    /// One course or project under its heading in the sidebar.
    fn side_course(
        c: &courses::Course,
        selected: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let (id, hue) = (c.id, hue_of(c.hue.as_deref()));
        let (k, fill) = t.hue(hue);
        let key = ("side-course", u64::try_from(id).unwrap_or_default());
        ui::press(div().id(key), format!("{} {}", c.code, c.name), t)
            .aria_selected(selected)
            .h(px(28.))
            .flex_none()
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
                crate::assets::course_icon(c.icon_or_default()),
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
            Hue::Green,
            t,
        )
        .on_click(cx.listener(|this, _, w, cx| this.go(Route::Library(None), w, cx)))
    }
}

/// The list fades out at its lower edge while there is more of it below.
fn fade(list: ScrollHandle, bg: gpui_kit::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |at, (), window, _| {
            if list.offset().y + list.max_offset().y > px(1.) {
                let clear = linear_color_stop(bg.opacity(0.), 0.);
                let end = linear_color_stop(bg, 1.);
                window.paint_quad(fill(at, linear_gradient(180., clear, end)));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .w_full()
    .h(px(26.))
}

/// One sidebar destination: its icon, name and an optional count.
fn nav_item(
    id: &'static str,
    glyph: &str,
    text: &'static str,
    on: bool,
    count: Option<usize>,
    hue: Hue,
    t: &BagelTheme,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let (k, fill) = t.hue(hue);
    ui::press(div().id(id), text, t)
        .aria_selected(on)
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
        .child(ui::ui_icon(glyph, 15., k))
        .child(text)
        .when_some(count.filter(|&n| n > 0), |s, n| {
            s.child(
                div()
                    .ml_auto()
                    .text_size(px(11.))
                    .text_color(if on { t.mute } else { t.faint })
                    .child(SharedString::from(n.to_string())),
            )
        })
}
