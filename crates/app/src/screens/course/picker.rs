//! Icon and colour for a course (render 10): suggestions from the course name first, a search
//! over every icon, the twelve hues, and a preview drawn as lists draw it.

use bagel_core::courses::{self, Course, CourseInput};
use bagel_core::icons::{self, Icon};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, hsla, px,
};

use super::CoursePage;
use crate::shell::db;
use crate::theme::Hue;
use crate::ui::{self, hue_of};

pub struct Picker {
    name: String,
    code: String,
    all: Vec<Icon>,
    suggested: Vec<String>,
    icon: String,
    hue: Hue,
    search: Entity<InputState>,
    _sub: gpui_kit::Subscription,
}

/// Emitted with the choice when the user presses Done.
impl EventEmitter<(String, Hue)> for Picker {}

impl Picker {
    pub fn new(c: &Course, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let all = icons::index();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(format!(
                "Search {} icons, e.g. \"soil\" or \"circuit\"",
                all.len()
            ))
        });
        search.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
        Self {
            name: c.name.clone(),
            code: c.code.clone(),
            suggested: icons::suggest(&c.name),
            icon: c.icon.clone().unwrap_or_else(|| "book".into()),
            hue: hue_of(c.hue.as_deref()),
            all,
            search,
            _sub: sub,
        }
    }

    /// Suggestions first, then every other icon; a search filters by name, label or group.
    fn shown(&self, cx: &Context<Self>) -> Vec<String> {
        let q = self.search.read(cx).value().trim().to_lowercase();
        if !q.is_empty() {
            return self
                .all
                .iter()
                .filter(|i| {
                    [&i.id, &i.label, &i.group]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&q))
                })
                .map(|i| i.id.clone())
                .collect();
        }
        let mut out = self.suggested.clone();
        out.extend(
            self.all
                .iter()
                .map(|i| i.id.clone())
                .filter(|id| !self.suggested.contains(id)),
        );
        out
    }
}

impl Render for Picker {
    #[allow(clippy::too_many_lines)] // one sheet's layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let (k, fill) = t.hue(self.hue);
        let shown = self.shown(cx);
        let label = if self.search.read(cx).value().trim().is_empty() && !self.suggested.is_empty()
        {
            "Suggested from the course name, then every icon"
        } else {
            "Icons"
        };
        let grid = div()
            .id("grid")
            .h(px(176.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(shown.into_iter().map(|id| {
                let on = id == self.icon;
                let pick = id.clone();
                div()
                    .id(gpui_kit::SharedString::from(format!("ic-{id}")))
                    .map(|d| ui::choice(d, on, id.replace(['-', '_'], " "), &t))
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .border_1()
                    .cursor_pointer()
                    .when(on, |s| s.bg(fill).border_color(k))
                    .when(!on, |s| {
                        s.border_color(gpui_kit::transparent_black())
                            .hover(|s| s.bg(t.subtle))
                    })
                    .child(ui::icon(
                        crate::assets::course_icon(&id),
                        22.,
                        if on { k } else { t.mute },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.icon.clone_from(&pick);
                        cx.notify();
                    }))
            }));
        let swatches = div().flex().gap(px(6.)).children(Hue::ALL.map(|h| {
            let (hk, hf) = t.hue(h);
            let on = h == self.hue;
            div()
                .id(h.slot())
                .map(|d| ui::choice(d, on, h.slot(), &t))
                .size(px(28.))
                .rounded(px(14.))
                .bg(hf)
                .border_2()
                .border_color(if on { hk } else { hf })
                .cursor_pointer()
                .child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(10.)).rounded(px(5.)).bg(hk)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hue = h;
                    cx.notify();
                }))
        }));
        let card = ui::panel(&t)
            .w(px(492.))
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Icon and colour for {}", self.code)),
                    )
                    .child(div().flex_grow(1.))
                    .child(ui::button("done", None, "Done", &t).on_click(
                        cx.listener(|this, _, _, cx| cx.emit((this.icon.clone(), this.hue))),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(14.))
                    .child(Input::new(&self.search))
                    .child(ui::label(label, &t))
                    .child(grid)
                    .child(ui::label("Colour", &t))
                    .child(swatches)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .pt(px(6.))
                            .child(ui::badge(&self.icon, self.hue, 36., &t))
                            .child(ui::title_detail(
                                self.name.clone(),
                                "Preview, as it appears in lists",
                                &t,
                            )),
                    ),
            );
        // the overlay swallows clicks: nothing under it reacts while the picker is open
        div()
            .id("picker-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_center()
            .justify_center()
            .child(ui::sheet_card("picker-card", window, cx).child(card))
    }
}

impl CoursePage {
    pub(super) fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let picker = cx.new(|cx| Picker::new(&c, window, cx));
        let sub = cx.subscribe(&picker, |this, _, (icon, hue): &(String, Hue), cx| {
            if let Some(c) = this.course.clone() {
                let conn = db(cx);
                // read again: another computer may have changed the rest meanwhile
                let r = courses::course(&conn, c.id).and_then(|c| {
                    let input = CourseInput {
                        icon: Some(icon.clone()),
                        hue: Some(hue.slot().into()),
                        ..courses::input_of(&c)
                    };
                    courses::update_course(&conn, c.id, &input)
                });
                this.picker = None;
                this.done(r, cx);
            }
        });
        self.subs.push(sub);
        self.picker = Some(picker);
        cx.notify();
    }
}
