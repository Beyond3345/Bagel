//! Shared pieces drawn the way the plan's renders draw them: plain bordered buttons, panels,
//! rows, tags, course badges, segmented choices and the plain-language error box.

use gpui_kit::accesskit::Role;
use gpui_kit::base::{FocusTrapElement as _, active_focus_trap};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, BoxShadow, ClickEvent, Div, ElementId, FocusHandle, FontWeight, Global, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Svg, Window, div, px, svg,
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

/// Makes a clickable element a real control: Tab reaches it, Return and Space press it (GPUI turns
/// them into clicks), a ring shows while the keyboard is in use, and a screen reader gets a role
/// and a name.
pub fn control(
    el: Stateful<Div>,
    role: Role,
    name: impl Into<SharedString>,
    t: &BagelTheme,
) -> Stateful<Div> {
    // inside the edge, so a clipped parent (a segmented choice, a list) still shows it whole
    let ring = BoxShadow::new(px(0.), px(0.), t.accent)
        .spread_radius(px(2.))
        .inset();
    let name = name.into();
    el.debug_selector(|| name.to_string()) // tests find a control by its name
        .tab_index(0)
        .role(role)
        .aria_label(name)
        .focus_visible(move |s| s.shadow(vec![ring]))
}

/// A control that acts: a row, a link, an icon.
pub fn press(el: Stateful<Div>, name: impl Into<SharedString>, t: &BagelTheme) -> Stateful<Div> {
    control(el, Role::Button, name, t)
}

/// A control that is one of several, `on` when it is the one chosen: a chip, a segment.
pub fn choice(
    el: Stateful<Div>,
    on: bool,
    name: impl Into<SharedString>,
    t: &BagelTheme,
) -> Stateful<Div> {
    control(el, Role::RadioButton, name, t).aria_toggled(on.into())
}

/// A box that is ticked or not; `name` says what it is for, not its state.
pub fn check(
    el: Stateful<Div>,
    on: bool,
    name: impl Into<SharedString>,
    t: &BagelTheme,
) -> Stateful<Div> {
    control(el, Role::CheckBox, name, t).aria_toggled(on.into())
}

/// Plain bordered button on the panel colour: never filled, never a gradient.
pub fn button(
    id: impl Into<ElementId>,
    glyph: Option<&str>,
    label: &str,
    t: &BagelTheme,
) -> Stateful<Div> {
    base(id, glyph, label, t)
        .border_color(t.line_strong)
        .bg(t.panel)
        .text_color(t.text)
        .hover(|s| s.border_color(t.faint))
}

/// A ghost button that is only an icon: `name` is its tooltip and what a screen reader says.
pub fn icon_ghost(
    id: impl Into<ElementId>,
    glyph: &str,
    name: &'static str,
    t: &BagelTheme,
) -> Stateful<Div> {
    named(ghost(id, Some(glyph), "", t), name)
}

/// A bordered button that is only an icon: `name` is its tooltip and what a screen reader says.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: &str,
    name: &'static str,
    t: &BagelTheme,
) -> Stateful<Div> {
    named(button(id, Some(glyph), "", t), name)
}

fn named(b: Stateful<Div>, name: &'static str) -> Stateful<Div> {
    b.debug_selector(|| name.to_owned())
        .aria_label(name)
        .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
}

/// Hovering over `el` shows the whole of a text that may be cut in it.
pub fn whole(el: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    el.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// A file's name on one line. Without room for all of it, it is cut before its end, so that
/// "report v3.docx" and "report v4.docx" still differ.
pub fn file_name(name: &str) -> Div {
    cut_before(name, tail_at(name))
}

/// `text` on one line, where what is from byte `end` on always shows.
pub fn cut_before(text: &str, end: usize) -> Div {
    let (start, end) = text.split_at(end);
    div()
        .min_w_0()
        .flex()
        .child(div().min_w_0().truncate().child(start.to_owned()))
        .child(div().flex_none().whitespace_nowrap().child(end.to_owned()))
}

/// Where the part that always shows begins: the type and the four letters before it.
fn tail_at(name: &str) -> usize {
    let dot = name.rfind('.').filter(|d| name.len() - d <= 6);
    let stem = &name[..dot.unwrap_or(name.len())];
    stem.char_indices().rev().nth(3).map_or(0, |(i, _)| i)
}

/// The end of a list that shows only its first rows.
pub fn more(n: usize, t: &BagelTheme) -> Option<Div> {
    (n > 0).then(|| muted(format!("{n} more. Type to narrow the list."), t))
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
    let mut b = press(div().id(id), label.to_owned(), t)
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
    let text = text.into();
    press(div().id(id), text.clone(), t)
        .px(px(6.))
        // 28 px to hit, without making its row taller
        .py(px(6.))
        .my(px(-3.))
        .mx(px(-6.))
        .rounded(px(5.))
        .text_color(t.mute)
        .cursor_pointer()
        .hover(|s| s.bg(t.subtle).text_color(t.accent))
        .child(text)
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

/// The corners just inside a panel's border: for a highlighted first row (`row` does the last).
pub const INSIDE: gpui_kit::Pixels = px(9.);

pub fn panel(t: &BagelTheme) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(t.panel)
        .border_1()
        .border_color(t.line)
        .rounded(px(10.))
}

/// The sheet drawn over the page, if one is. The shell forgets it before every frame, as it does
/// `Busy`, and gives it the keyboard whenever the focused control goes away.
#[derive(Default)]
pub struct OpenSheet(pub Option<FocusHandle>);
impl Global for OpenSheet {}

/// The box around a sheet's card. Tab stays inside it: everything on the page behind is a Tab
/// stop too, and the scrim only stops the mouse. A sheet with no field of its own to start in
/// gets the keyboard as it opens.
pub fn sheet_card(
    id: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> impl gpui_kit::ParentElement + gpui_kit::Styled + IntoElement + use<> {
    let focus = window
        .use_keyed_state((ElementId::from(id), "focus"), cx, |window, cx| {
            let focus = cx.focus_handle();
            let mine = focus.clone();
            window.defer(cx, move |window, cx| {
                if active_focus_trap(window, cx).is_none() {
                    mine.focus(window, cx);
                }
            });
            focus
        })
        .read(cx)
        .clone();
    cx.set_global(OpenSheet(Some(focus.clone())));
    div().occlude().focus_trap(id, &focus)
}

/// One row of a panel; the caller drops the bottom border on the last row with `last`. That row is
/// round like the panel, or its highlight would cover the panel's corners.
pub fn row(t: &BagelTheme, last: bool) -> Div {
    let r = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(9.));
    if last {
        r.rounded_b(INSIDE)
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
    let detail: SharedString = detail.into();
    let line = muted(detail.clone(), t).truncate();
    title_over(title, whole_if_long(line, &detail, 60))
}

/// `title_detail` with a second line made by the caller.
pub fn title_over(title: impl Into<SharedString>, below: Div) -> Div {
    let title: SharedString = title.into();
    let line = div()
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .child(title.clone());
    div()
        .flex_grow(1.)
        .min_w_0()
        .flex()
        .flex_col()
        .child(whole_if_long(line, &title, 30))
        .child(below)
}

/// `line` with all of `text` on hover when it has more than `fits` letters.
// ponytail: counts letters instead of measuring, so a long one in a wide row shows it too
pub fn whole_if_long(line: Div, text: &SharedString, fits: usize) -> Div {
    if text.chars().count() <= fits {
        return line;
    }
    div()
        .min_w_0()
        .child(whole(line.id(text.clone()), text.clone()))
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
    tabs(id, items, &[], selected, t, on_pick)
}

/// `seg` for places rather than choices: each item has its icon and hue.
pub fn tabs(
    id: &'static str,
    items: &[&str],
    marks: &[(SharedString, Hue)],
    selected: usize,
    t: &BagelTheme,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let (grey, mute) = (t.subtle, t.mute);
    div()
        .flex()
        .flex_none()
        .border_1()
        .border_color(t.line_strong)
        .rounded(px(8.))
        .overflow_hidden()
        .bg(t.panel)
        .children(items.iter().enumerate().map(|(i, item)| {
            let on = i == selected;
            let f = on_pick.clone();
            let name = SharedString::from((*item).to_owned());
            let mark = marks.get(i).cloned();
            let (text, sel) = mark.as_ref().map_or((t.text, grey), |(_, h)| t.hue(*h));
            choice(div().id((id, i)), on, name.clone(), t)
                .min_h(px(28.))
                .px(px(11.))
                // the frame clips to a rectangle, so its ends are rounded themselves
                .when(i == 0, |s| s.rounded_l(px(7.)))
                .when(i + 1 == items.len(), |s| s.rounded_r(px(7.)))
                .flex()
                .items_center()
                .text_size(px(12.))
                .cursor_pointer()
                .when(on, |s| {
                    s.bg(sel).text_color(text).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |s| s.text_color(mute).hover(|s| s.bg(grey)))
                .gap(px(5.))
                .children(mark.map(|(path, _)| icon(path, 13., text)))
                .child(name)
                .on_click(move |_: &ClickEvent, w, cx| f(i, w, cx))
        }))
}

/// An error in plain language with its fix, and the raw message behind a Plain / Original switch.
#[derive(Clone, Debug)]
pub struct Problem {
    pub plain: SharedString,
    pub original: SharedString,
}

/// An error's plain words, for a place with no "Original" of its own: that goes to the log.
pub fn plain(e: &bagel_core::Error) -> String {
    tracing::error!(original = e.original(), "shown to the user");
    e.to_string()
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
        .debug_selector(|| "problem".into())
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

/// An assessment kind's hue: its icon has the same colour in every list.
pub fn kind_hue(kind: &str) -> Hue {
    match kind {
        "quiz" => Hue::Amber,
        "test" => Hue::Orange,
        "exam" => Hue::Red,
        "lab" => Hue::Teal,
        "assignment" => Hue::Blue,
        "project" => Hue::Purple,
        "presentation" => Hue::Magenta,
        _ => Hue::Grey,
    }
}

/// A tag's hue, from its name, so each tag keeps its colour everywhere.
fn tag_hue(name: &str) -> Hue {
    const HUES: [Hue; 8] = [
        Hue::Teal,
        Hue::Orange,
        Hue::Magenta,
        Hue::Olive,
        Hue::Cyan,
        Hue::Amber,
        Hue::Purple,
        Hue::Green,
    ];
    let sum = (name.to_lowercase().bytes()).fold(0_usize, |h, b| {
        h.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    HUES[sum % HUES.len()]
}

/// A tag the user wrote: neutral, with a dot in its own hue.
pub fn dot_tag(name: &str, t: &BagelTheme) -> Div {
    let dot = div()
        .size(px(6.))
        .flex_none()
        .rounded(px(3.))
        .bg(t.hue(tag_hue(name)).0);
    tag("", None, t)
        .flex()
        .items_center()
        .gap(px(5.))
        .child(dot)
        .child(div().min_w_0().truncate().child(name.to_owned()))
}

/// "Project", "Society" or "Competition".
pub fn project_word(kind: &str) -> &'static str {
    match kind {
        "society" => "Society",
        "competition" => "Competition",
        _ => "Project",
    }
}

/// "Assignment" from "assignment".
pub fn kind_word(kind: &str) -> String {
    let mut c = kind.chars();
    c.next()
        .map_or_default(|f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cut_file_name_keeps_its_end() {
        let end = |s: &str| s[super::tail_at(s)..].to_owned();
        assert_eq!(end("Lab report v3.docx"), "t v3.docx");
        assert_eq!(end("報告書第三版.pdf"), "書第三版.pdf");
        assert_eq!(end("Kickstart 2026"), "2026");
        assert_eq!(end("a.pdf"), "a.pdf");
    }
}
