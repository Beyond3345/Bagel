//! Closing the page's panels and leaving the page without losing what was typed.

use gpui_kit::{Context, Div, IntoElement, ParentElement as _, Styled as _, Window, div, px};

use super::{CoursePage, Panel, forms::DUE_TIME};
use crate::form::{self, Unsaved};
use crate::screens::cv::Left;
use crate::screens::files::HasFiles as _;
use crate::theme::BagelTheme;

impl CoursePage {
    /// What the open panel holds now.
    pub(super) fn in_panel(&self, cx: &Context<Self>) -> Vec<String> {
        match self.panel {
            Panel::None => Vec::new(),
            Panel::Paste => vec![self.paste.read(cx).value().to_string()],
            Panel::Edit => {
                let mut v = form::values(&self.edit, cx);
                v.push(self.project_kind.to_string());
                v
            }
        }
    }

    /// Opens a panel, filled already, with the keyboard in its first field.
    pub(super) fn show(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = panel;
        self.problem = None;
        self.unsaved = Unsaved::opened(self.in_panel(cx));
        match panel {
            Panel::None => {}
            Panel::Paste => self.paste.update(cx, |s, cx| s.focus(window, cx)),
            Panel::Edit => {
                let first = usize::from(self.is_project());
                self.edit[first].update(cx, |s, cx| s.focus(window, cx));
            }
        }
        cx.notify();
    }

    /// Closes the open panel, or asks when something in it isn't saved. `false` means it asks.
    pub(super) fn close(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.in_panel(cx);
        let closes = self.panel == Panel::None || self.unsaved.may_close(&now);
        if closes {
            self.panel = Panel::None;
            self.problem = None;
        } else {
            // the page's children: the header, the panel
            self.scroll.scroll_to_item(1);
        }
        cx.notify();
        closes
    }

    /// Escape answers the innermost thing open.
    pub(super) fn escape(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_remove.take().is_none() {
            self.close(cx);
        }
        cx.notify();
    }

    pub(super) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste.update(cx, |s, cx| s.set_value("", window, cx));
        self.panel = Panel::None;
        self.problem = None;
        cx.notify();
    }

    /// An open panel with its keys, and the question under it while it is asked.
    pub(super) fn panel(&self, panel: impl IntoElement, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let save = match self.panel {
            Panel::Paste => Self::import_paste,
            _ => Self::save_edit,
        };
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.unsaved.keep();
        let col = div().flex_none().flex().flex_col().gap(px(8.));
        form::keys(col, save, Self::escape, cx)
            .child(panel)
            .children(self.unsaved.question(t, Self::discard, keep, cx))
    }

    /// Empties the add row.
    pub(super) fn clear_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = None;
        self.importance = 1;
        self.due_cal = None;
        self.adding.keep();
        for (input, empty) in self.add.iter().zip(["", "", "", DUE_TIME]) {
            input.update(cx, |s, cx| s.set_value(empty, window, cx));
        }
    }

    /// Before another page replaces this one.
    pub(super) fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        // removed: there is nothing left to save into
        if self.course.is_none() {
            return Left::Unchanged;
        }
        if self.sheet_asks(cx) {
            return Left::Stay;
        }
        // nothing is lost with it, and it would cover a question on the page
        *self.sheet() = None;
        if !self.close(cx) {
            return Left::Stay;
        }
        let row = form::values(&self.add, cx);
        if self.adding.may_close(&row) {
            return Left::Unchanged;
        }
        self.tab = super::Tab::Assessments;
        self.scroll.scroll_to_bottom();
        Left::Stay
    }
}
