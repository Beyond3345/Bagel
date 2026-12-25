//! Small helpers for the fields the CV's forms share.

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{App, Entity, Window};

/// Sets a shared field's text and placeholder.
pub fn fill(
    input: &Entity<InputState>,
    value: impl Into<String>,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let (value, placeholder) = (value.into(), placeholder.to_owned());
    input.update(cx, |s, cx| {
        s.set_placeholder(placeholder, window, cx);
        s.set_value(value, window, cx);
    });
}

pub fn fill_area(
    area: &Entity<TextareaState>,
    value: impl Into<String>,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let (value, placeholder) = (value.into(), placeholder.to_owned());
    area.update(cx, |s, cx| {
        s.set_placeholder(placeholder, window, cx);
        s.set_value(value, window, cx);
    });
}

/// A row id as an element key.
pub fn uid(id: i64) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

/// A field's trimmed text.
pub fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
}
