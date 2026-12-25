//! What was typed is never dropped without a word. Leaving a form (for another record, tab or
//! screen, or by quitting) saves it; if it can't be saved, Bagel stays and says why, with
//! "Discard changes" beside Save. Side actions (a file, a contact line, a skill) read the lists
//! again and leave the fields alone.

use std::rc::Rc;

use bagel_core::Result;
use gpui_kit::{
    App, Context, Div, Global, ParentElement as _, StatefulInteractiveElement as _, Window, div,
};

use super::{CvPage, New, text};
use crate::shell::{CvAt, Nav};
use crate::theme::BagelTheme;
use crate::ui;

type Leave = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// The open page's answer to "may the shell replace you?".
struct Guard(Leave);
impl Global for Guard {}

/// The shell asks this before it replaces the page. `false`: something typed there couldn't be
/// saved, and the page now says so.
pub fn may_leave(window: &mut Window, cx: &mut App) -> bool {
    let guard = cx.try_global::<Guard>().map(|g| g.0.clone());
    guard.is_none_or(|leave| leave(window, cx))
}

/// Registers a page's `leave`; the next page's takes its place.
pub fn guard<V: 'static>(
    cx: &mut Context<V>,
    leave: fn(&mut V, &mut Window, &mut Context<V>) -> bool,
) {
    let me = cx.weak_entity();
    cx.set_global(Guard(Rc::new(move |window, cx| {
        // a page that is gone has nothing left to save
        me.update(cx, |page, cx| leave(page, window, cx))
            .unwrap_or(true)
    })));
}

/// The two parts of a form: its own fields, and the row under it that adds a contact or a skill.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Main,
    Row,
}

/// The shared fields' values: now, or when their form was filled or saved.
#[derive(Default)]
pub(super) struct Values {
    /// `fields`, then `areas`, trimmed.
    pub text: [String; 8],
    pub flag: bool,
    pub pick: usize,
}

impl CvPage {
    /// Which of `fields` (0 to 5) and `areas` (6 and 7) the form showing uses.
    fn uses(&self, part: Part) -> &'static [usize] {
        let (main, row): (&[usize], &[usize]) = match (self.new, self.at) {
            (Some(New::Section), _) => (&[0], &[]),
            (Some(New::Person), _) | (None, CvAt::People(Some(_))) => (&[0, 1, 2, 3, 6], &[]),
            (Some(New::Application), _) => (&[0, 1, 2], &[]),
            (Some(New::Record(_) | New::Role(_)), _) | (None, CvAt::Record(_)) => {
                (&[0, 1, 2, 3, 6, 7], &[])
            }
            (None, CvAt::Profile) => (&[0, 1, 2, 6], &[3, 4]),
            (None, CvAt::Section(_)) => (&[0], &[1, 2, 3]),
            _ => (&[], &[]),
        };
        if part == Part::Main { main } else { row }
    }

    fn typed(&self, i: usize, cx: &App) -> String {
        match i {
            0..6 => text(&self.fields[i], cx),
            _ => self.areas[i - 6].read(cx).value().trim().to_owned(),
        }
    }

    /// What the form holds now; `clean` is what it was filled with.
    pub(super) fn now(&self, cx: &App) -> Values {
        Values {
            text: std::array::from_fn(|i| self.typed(i, cx)),
            flag: self.flag,
            pick: self.pick,
        }
    }

    /// The part now holds what is saved.
    pub(super) fn mark(&mut self, part: Part, cx: &App) {
        for &i in self.uses(part) {
            self.clean.text[i] = self.typed(i, cx);
        }
        match part {
            Part::Main => self.clean.flag = self.flag,
            Part::Row => self.clean.pick = self.pick,
        }
    }

    pub(super) fn changed(&self, part: Part, cx: &App) -> bool {
        let fields = self.uses(part);
        // a choice alone counts only on something that exists; on a blank form it is no work yet
        let choice = match part {
            Part::Main => {
                matches!(self.at, CvAt::Record(_) | CvAt::Section(_))
                    && self.new.is_none()
                    && self.flag != self.clean.flag
            }
            Part::Row => self.editing.is_some() && self.pick != self.clean.pick,
        };
        choice
            || fields
                .iter()
                .any(|&i| self.typed(i, cx) != self.clean.text[i])
    }

    /// Writes what was typed and not saved yet; where the form is afterwards.
    fn write_changes(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.changed(Part::Main, cx) {
            let at = self.write_main(cx)?;
            self.at = at;
            self.new = None;
            self.mark(Part::Main, cx);
        }
        if self.changed(Part::Row, cx) {
            self.write_row(cx)?;
            self.mark(Part::Row, cx);
        }
        Ok(())
    }

    fn write_main(&self, cx: &App) -> Result<CvAt> {
        match (self.new, self.at) {
            (Some(New::Record(_) | New::Role(_)), _) | (None, CvAt::Record(_)) => {
                self.write_record(cx).map(CvAt::Record)
            }
            (Some(New::Section), _) => self.write_section(None, cx).map(CvAt::Section),
            (None, CvAt::Section(id)) => self.write_section(Some(id), cx).map(CvAt::Section),
            (Some(New::Person), _) | (None, CvAt::People(Some(_))) => {
                self.write_person(cx).map(|id| CvAt::People(Some(id)))
            }
            (Some(New::Application), _) => self.write_application(cx).map(|_| CvAt::Applications),
            (None, CvAt::Profile) => self.write_profile(cx).map(|()| CvAt::Profile),
            _ => Ok(self.at),
        }
    }

    fn write_row(&self, cx: &App) -> Result<()> {
        match self.at {
            CvAt::Section(id) => self.write_skill(id, cx),
            _ => self.write_contact(cx),
        }
    }

    /// Before anything replaces the form: saves it. `false` means it couldn't be, and the page
    /// shows why.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some((sheet, _)) = &self.letter_sheet
            && !sheet.clone().update(cx, |s, cx| s.leave(window, cx))
        {
            return false;
        }
        if !self.changed(Part::Main, cx) && !self.changed(Part::Row, cx) {
            return true;
        }
        let r = self.write_changes(cx);
        let saved = r.is_ok();
        self.keep(r, cx);
        if saved {
            crate::sync::soon(cx);
            cx.emit(Nav::Say("Saved what you typed.".into()));
        }
        saved
    }

    /// Quitting can't stop to ask: what can be saved is.
    pub(super) fn save_on_quit(&mut self, cx: &mut Context<Self>) {
        if let Some((sheet, _)) = &self.letter_sheet {
            sheet.clone().update(cx, super::LetterSheet::save_on_quit);
        }
        if let Err(e) = self.write_changes(cx) {
            tracing::warn!(%e, "a CV form was not saved on quitting");
        }
    }

    /// Shows something else in the CV, saving the form first.
    pub(super) fn visit(&mut self, at: CvAt, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave(window, cx) {
            self.choose(at, window, cx);
        }
    }

    /// After a side action: the lists are read again, also when part of it failed, and every
    /// field keeps what is typed in it.
    pub(super) fn keep(&mut self, r: Result<()>, cx: &mut Context<Self>) {
        self.problem = None;
        self.load(cx);
        if let Some(id) = self.record.as_ref().map(|s| s.entry.id) {
            match Self::read_record(id, cx) {
                Ok(s) => self.record = Some(s),
                Err(e) => self.problem = Some(e.into()),
            }
        }
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        cx.emit(Nav::Changed);
        cx.notify();
    }

    /// "Discard changes", beside a form's Save while it holds something unsaved.
    pub(super) fn discard(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let unsaved =
            self.new.is_none() && (self.changed(Part::Main, cx) || self.changed(Part::Row, cx));
        unsaved.then(|| {
            div().child(
                ui::ghost("cv-discard", None, "Discard changes", t).on_click(cx.listener(
                    |this, _, w, cx| {
                        let at = this.at;
                        this.choose(at, w, cx);
                    },
                )),
            )
        })
    }
}
