//! Shared pieces drawn the way the plan's renders draw them: plain bordered buttons, panels,
//! rows, tags, course badges, segmented choices and the plain-language error box.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Svg, Window, div, px, svg,
};

use crate::assets;
use crate::theme::{BagelTheme, Hue};

pub fn theme(cx: &App) -> BagelTheme {
    cx.global::<BagelTheme>().clone()
}

/// Title-bar controls are non-drag regions: blocking the mouse keeps the bar's drag area out of
/// the hit test (the Windows caption test), and preventing default stops the bar's window move.
pub fn non_drag(el: Stateful<Div>) -> Stateful<Div> {
    el.occlude()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

pub fn icon(path: SharedString, size: f32, colour: Hsla) -> Svg {
    svg()
        .path(path)
        .size(px(size))
        .flex_none()
        .text_color(colour)
}

pub fn ui_icon(name: &str, size: f32, colour: Hsla) -> Svg {
    icon(assets::ui_icon(name), size, colour)
}

/// Plain bordered button on the panel colour: never filled, never a gradient.
pub fn button(
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    label: &str,
    t: &BagelTheme,
) -> Stateful<Div> {
    base(id, glyph, label, t)
        .border_color(t.line)
        .bg(t.panel)
        .text_color(t.text)
        .hover(|s| s.border_color(t.line_strong))
}

/// Borderless until hovered; the title bar's and quiet actions' button.
pub fn ghost(
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    label: &str,
    t: &BagelTheme,
) -> Stateful<Div> {
    base(id, glyph, label, t)
        .border_color(gpui_kit::transparent_black())
        .text_color(t.mute)
        .hover(|s| s.bg(t.subtle))
}

fn base(
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    label: &str,
    t: &BagelTheme,
) -> Stateful<Div> {
    // 28 pt: macOS's regular control height, the smallest comfortable target (Fitts's law)
    let mut b = div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .rounded(px(8.))
        .border_1()
        .text_size(px(12.))
        .cursor_pointer();
    if let Some(g) = glyph {
        b = b.child(ui_icon(g, 14., t.mute));
    }
    if label.is_empty() {
        // icon only: square, at least as wide as it is tall
        b = b.min_w(px(28.)).justify_center();
    } else {
        b = b.child(SharedString::from(label.to_owned()));
    }
    b
}

/// A text action inside a row ("Mark done", "not yet"): padded, so the hit area is larger than
/// the words (Fitts's law), with a hover background like a ghost button.
pub fn text_action(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    t: &BagelTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(6.))
        .py(px(3.))
        .mx(px(-6.))
        .rounded(px(5.))
        .text_color(t.mute)
        .cursor_pointer()
        .hover(|s| s.bg(t.subtle).text_color(t.accent))
        .child(text.into())
}

/// Section label above a panel (`.lab`).
pub fn label(text: impl Into<SharedString>, t: &BagelTheme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.faint)
        .min_w_0()
        // no chevron: these labels don't fold, and a chevron says they do (Jakob's law)
        .child(div().min_w_0().truncate().child(text.into()))
}

pub fn panel(t: &BagelTheme) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(t.panel)
        .border_1()
        .border_color(t.line)
        .rounded(px(10.))
}

/// One row of a panel; the caller drops the bottom border on the last row with `last`.
pub fn row(t: &BagelTheme, last: bool) -> Div {
    let r = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(9.));
    if last {
        r
    } else {
        r.border_b_1().border_color(t.line)
    }
}

/// Title over a muted detail line, growing to fill the row.
pub fn title_detail(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    t: &BagelTheme,
) -> Div {
    div()
        .flex_grow(1.)
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(title.into()),
        )
        .child(muted(detail, t).truncate())
}

pub fn muted(text: impl Into<SharedString>, t: &BagelTheme) -> Div {
    div()
        .min_w_0()
        .text_size(px(11.5))
        .text_color(t.mute)
        .child(text.into())
}

/// A pill in a hue, or neutral with `None`.
pub fn tag(text: impl Into<SharedString>, hue: Option<Hue>, t: &BagelTheme) -> Div {
    let (k, c) = hue.map_or((t.mute, t.subtle), |h| t.hue(h));
    div()
        .flex_none()
        .truncate()
        .px(px(8.))
        .py(px(1.))
        .rounded(px(99.))
        .bg(c)
        .text_color(k)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

/// The course identity: its icon on its hue (`.ci`), `size` 24 in lists, 36 in headers.
pub fn badge(icon_id: &str, hue: Hue, size: f32, t: &BagelTheme) -> Div {
    badge_at(assets::course_icon(icon_id), hue, size, t)
}

/// A badge around any icon path: a Library kind's icon may be an interface icon.
pub fn badge_at(path: SharedString, hue: Hue, size: f32, t: &BagelTheme) -> Div {
    let (k, _) = t.hue(hue);
    badge_around(icon(path, size * 0.6, k), hue, size, t)
}

/// A badge whose icon pops once (`motion::pop`) when `key` changes.
pub fn badge_pop(icon_id: &str, hue: Hue, size: f32, key: SharedString, t: &BagelTheme) -> Div {
    let (k, _) = t.hue(hue);
    let glyph = icon(assets::course_icon(icon_id), size * 0.6, k);
    badge_around(crate::motion::pop(glyph, key), hue, size, t)
}

fn badge_around(glyph: impl IntoElement, hue: Hue, size: f32, t: &BagelTheme) -> Div {
    let (_, c) = t.hue(hue);
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if size > 30. { 10. } else { 7. }))
        .bg(c)
        .child(glyph)
}

/// A segmented choice. `on_pick` gets the index picked.
pub fn seg(
    id: &'static str,
    items: &[&str],
    selected: usize,
    t: &BagelTheme,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let (sel, text, mute) = (t.subtle, t.text, t.mute);
    div()
        .flex()
        .flex_none()
        .border_1()
        .border_color(t.line)
        .rounded(px(8.))
        .overflow_hidden()
        .bg(t.panel)
        .children(items.iter().enumerate().map(|(i, item)| {
            let on = i == selected;
            let f = on_pick.clone();
            div()
                .id((id, i))
                .px(px(11.))
                .py(px(3.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |s| {
                    s.bg(sel).text_color(text).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |s| s.text_color(mute).hover(|s| s.bg(sel)))
                .child(SharedString::from((*item).to_owned()))
                .on_click(move |_: &ClickEvent, w, cx| f(i, w, cx))
        }))
}

/// An error in plain language with its fix, and the raw message behind a Plain / Original switch.
#[derive(Clone, Debug)]
pub struct Problem {
    pub plain: SharedString,
    pub original: SharedString,
}

impl From<bagel_core::Error> for Problem {
    fn from(e: bagel_core::Error) -> Self {
        Self {
            plain: e.to_string().into(),
            original: e.original().into(),
        }
    }
}

impl From<anyhow::Error> for Problem {
    fn from(e: anyhow::Error) -> Self {
        Self {
            plain:
                "Something went wrong. Try again; if it keeps happening, show the original message."
                    .into(),
            original: format!("{e:#}").into(),
        }
    }
}

pub fn error_box(
    id: &'static str,
    p: &Problem,
    show_original: bool,
    t: &BagelTheme,
    on_toggle: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Div {
    let (red, _) = t.hue(Hue::Red);
    // the toggle flips whichever form Settings opens on
    let show_original = show_original != t.original_errors;
    let text = if show_original && p.original != p.plain {
        p.original.clone()
    } else {
        p.plain.clone()
    };
    let mut b = div()
        .flex()
        .items_start()
        .gap(px(9.))
        .px(px(11.))
        .py(px(8.))
        .border_1()
        .border_color(red)
        .rounded(px(9.))
        .bg(t.panel)
        .child(ui_icon("alert", 15., red))
        .child(div().flex_grow(1.).min_w_0().text_size(px(12.)).child(text));
    if p.original != p.plain {
        b = b.child(seg(
            id,
            &["Plain", "Original"],
            usize::from(show_original),
            t,
            move |i, w, cx| {
                if (i == 1) != show_original {
                    on_toggle(w, cx);
                }
            },
        ));
    }
    b
}

/// A labelled form field: the label in small faint type above the control.
pub fn field(name: &str, control: impl IntoElement, t: &BagelTheme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.faint)
                .child(SharedString::from(name.to_owned())),
        )
        .child(control)
}

/// Course hue from the stored slot, falling back to blue.
pub fn hue_of(slot: Option<&str>) -> Hue {
    slot.and_then(Hue::from_slot).unwrap_or(Hue::Blue)
}

/// The icon for an assessment kind. Lab and Project reuse the test tube and the flag.
pub fn kind_icon(kind: &str) -> &str {
    match kind {
        "lab" => "tube",
        "project" => "flag",
        k => k,
    }
}

/// "Assignment" from "assignment".
/// "Project", "Society" or "Competition".
pub fn project_word(kind: &str) -> &'static str {
    match kind {
        "society" => "Society",
        "competition" => "Competition",
        _ => "Project",
    }
}

pub fn kind_word(kind: &str) -> String {
    let mut c = kind.chars();
    c.next()
        .map_or_default(|f| f.to_uppercase().chain(c).collect())
}
