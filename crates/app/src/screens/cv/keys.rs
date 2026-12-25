//! Enter and Escape in the CV's forms. Enter saves the form, or the row under it that adds a
//! contact or a skill. Escape closes a blank form, a person or the row's edit; the profile, a
//! section and a record are pages, which nothing closes.

use gpui_kit::{Context, Div, Window};

use super::{CvPage, New, Part};
use crate::form;
use crate::shell::CvAt;
use crate::theme::BagelTheme;

impl CvPage {
    pub(super) fn focus_field(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.fields[i].update(cx, |s, cx| s.focus(window, cx));
    }

    /// Save, or Add, of the form showing.
    pub(super) fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.new, self.at) {
            (Some(New::Application), _) => self.add_application(cx),
            // these two keep what is typed in the row under them
            (None, CvAt::Profile) => self.save_profile(cx),
            (None, CvAt::Section(id)) => self.save_section(id, cx),
            _ => {
                let r = self.write_main(cx);
                self.done(r, window, cx);
            }
        }
    }

    pub(super) fn cancel_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = match self.at {
            CvAt::People(_) => CvAt::People(None),
            at => at,
        };
        self.choose(at, window, cx);
    }

    fn escape_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closes = self.new.is_some() || matches!(self.at, CvAt::People(Some(_)));
        let unchanged = !self.changed(Part::Main, cx);
        if closes && self.asking.may_close_if(unchanged) {
            self.cancel_form(window, cx);
        }
        cx.notify();
    }

    fn save_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = if let CvAt::Section(id) = self.at {
            self.save_skill(id, window, cx);
            1
        } else {
            self.save_contact(window, cx);
            3
        };
        // ready for the next one
        if self.problem.is_none() {
            self.focus_field(first, window, cx);
        }
    }

    fn cancel_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let CvAt::Section(_) = self.at {
            self.fill_skill_row(None, window, cx);
        } else {
            self.fill_contact(None, window, cx);
        }
    }

    fn escape_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unchanged = !self.changed(Part::Row, cx);
        if self.asking.may_close_if(unchanged) {
            self.cancel_row(window, cx);
        }
        cx.notify();
    }

    pub(super) fn form_keys(el: Div, cx: &Context<Self>) -> Div {
        form::keys(el, Self::save_form, Self::escape_form, cx)
    }

    pub(super) fn row_keys(el: Div, cx: &Context<Self>) -> Div {
        form::keys(el, Self::save_row, Self::escape_row, cx)
    }

    pub(super) fn question(&self, t: &BagelTheme, cx: &Context<Self>) -> Option<Div> {
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.asking.keep();
        self.asking.question(t, Self::cancel_form, keep, cx)
    }

    pub(super) fn row_question(&self, t: &BagelTheme, cx: &Context<Self>) -> Option<Div> {
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.asking.keep();
        self.asking.question(t, Self::cancel_row, keep, cx)
    }
}
