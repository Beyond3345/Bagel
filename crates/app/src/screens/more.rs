//! A long list, some rows at a time: drawing thousands at once makes scrolling and typing stutter.

use gpui_kit::{Div, ElementId, Stateful};

use crate::theme::BagelTheme;
use crate::ui;

/// How many rows show at first, and how many each "Show more" adds.
pub const FIRST: usize = 150;

pub fn show_more(id: impl Into<ElementId>, t: &BagelTheme) -> Stateful<Div> {
    ui::ghost(id, None, "Show more", t)
}
