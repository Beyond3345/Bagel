//! The sidebar: the main places, the chosen term's courses and the projects in a part that
//! scrolls; Settings and Lock now stay at the bottom.

use bagel_core::courses;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CvAt, Route, Shell};
use crate::theme::BagelTheme;
use crate::theme::Hue;
use crate::ui::{self, hue_of};

impl Shell {
    fn pick_term(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.picked = (self.default_term() != Some(id)).then_some(id);
        self.reload(cx);
        let route = match self.route {
            Some(Route::Courses) => Route::Courses,
            _ => Route::Today,
        };
        self.go(route, window, cx);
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
        let term_label: SharedString = self.term().map_or("No term".into(), |t| {
            format!("{} · {}", t.year, t.name).into()
        });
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
                ui::press(div().id("term-switch"), format!("Term: {term_label}"), t)
                    .aria_expanded(self.term_menu)
                    .h(px(28.))
                    .flex_none()
                    .rounded(px(8.))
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
            .child(side)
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
