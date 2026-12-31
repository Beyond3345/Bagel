//! Leaving a form for another record, tab or screen saves it; if it can't be saved, Bagel stays
//! and says why, with "Discard changes" beside Save. ⌘Q and the
//! close button ask the same (`Root::quit`). Quitting from the Dock or logging out can't wait: a
//! form that can't be saved is lost then.
//! Side actions (a file, a contact line, a skill) read the lists again and leave the fields alone.

use std::rc::Rc;

use bagel_core::Result;
use gpui_kit::{
    App, Context, Div, EventEmitter, Global, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Window, div,
};

use super::{CvPage, New, text};
use crate::shell::{CvAt, Nav};
use crate::theme::BagelTheme;
use crate::ui;

/// How a page answers "may you be replaced?".
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// No: something typed there couldn't be saved, and the page now says so.
    Stay,
    /// Yes, nothing was waiting to be saved.
    Unchanged,
    /// Yes, and what was typed is saved.
    Saved,
}

impl Left {
    /// For the status bar; empty when nothing was saved.
    pub fn note(self) -> SharedString {
        match self {
            Self::Saved => "Saved what you typed.".into(),
            _ => SharedString::default(),
        }
    }

    /// For a page that goes on showing: says it was saved. `false` means stay.
    pub fn say<V: EventEmitter<Nav>>(self, cx: &mut Context<V>) -> bool {
        if self == Self::Saved {
            cx.emit(Nav::Say(self.note()));
        }
        self != Self::Stay
    }
}

type Leave = Rc<dyn Fn(&mut Window, &mut App) -> Left>;

/// The open page's answer to "may the shell replace you?".
struct Guard(Leave);
impl Global for Guard {}

/// The shell asks this before it replaces the page. The page's own events are dropped with it, so
/// the shell shows `Left::note`, and sync hears of the change here.
pub fn may_leave(window: &mut Window, cx: &mut App) -> Left {
    let guard = cx.try_global::<Guard>().map(|g| g.0.clone());
    let left = guard.map_or(Left::Unchanged, |leave| leave(window, cx));
    if left == Left::Saved {
        crate::sync::soon(cx);
    }
    left
}

/// Registers a page's `leave`; the next page's takes its place.
pub fn guard<V: 'static>(
    cx: &mut Context<V>,
    leave: fn(&mut V, &mut Window, &mut Context<V>) -> Left,
) {
    let me = cx.weak_entity();
    cx.set_global(Guard(Rc::new(move |window, cx| {
        // a page that is gone has nothing left to save
        me.update(cx, |page, cx| leave(page, window, cx))
            .unwrap_or(Left::Unchanged)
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
        self.asking.keep();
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

    pub(super) fn write_main(&self, cx: &App) -> Result<CvAt> {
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

    /// Before anything replaces the page: saves its form.
    pub(super) fn leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Left {
        let sheet = self.letter_sheet.as_ref().map(|(s, _)| s.clone());
        let left = sheet.map_or(Left::Unchanged, |s| {
            s.update(cx, |s, cx| s.leaving(window, cx))
        });
        if left == Left::Stay || !self.changed(Part::Main, cx) && !self.changed(Part::Row, cx) {
            return left;
        }
        let r = self.write_changes(cx);
        let left = if r.is_ok() { Left::Saved } else { Left::Stay };
        self.keep(r, cx);
        left
    }

    /// Before another form replaces this one on the same page. `false` means stay.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.leaving(window, cx).say(cx)
    }

    /// The last chance, when Bagel is already quitting: what can be saved is.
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
            // also the one already open, which may be out of view
            self.show_top(at, window);
        }
    }

    /// After a side action: the lists are read again, also when part of it failed, and every
    /// field keeps what is typed in it.
    pub(super) fn keep(&mut self, r: Result<()>, cx: &mut Context<Self>) {
        self.problem = None;
        self.load(cx);
        // a new record that was just saved is the one the page is on, not the one read before it
        let shown = match (self.new, self.at) {
            (None, CvAt::Record(id)) => Some(id),
            _ => self.record.as_ref().map(|s| s.entry.id),
        };
        if let Some(id) = shown {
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
