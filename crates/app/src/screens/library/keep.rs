//! Typed text is never lost: notes are saved while typing and when the page goes away, and a form
//! left half filled is there again when the Library is next opened.

use std::path::PathBuf;
use std::time::Duration;

use bagel_core::library::{self, Item, KINDS};
use gpui_kit::{App, Context, Global, WeakEntity, Window};

use super::{LibraryPage, Mode};
use crate::shell::{Nav, db};
use crate::ui::Problem;

/// A pause in typing long enough to save.
const PAUSE: Duration = Duration::from_millis(600);

/// What the Add/Edit form holds.
#[derive(Clone, PartialEq)]
pub(super) struct Draft {
    mode: Mode,
    kind: usize,
    file: Option<PathBuf>,
    form_course: Option<i64>,
    file_action: usize,
    file_sub: usize,
    fields: [String; 5],
    notes: String,
    bibtex: String,
    /// The entry the form was first opened with: only a change to it is saved.
    bib_was: String,
}

/// The page showing, and the forms and notes pages before it were left with, the last one at the end,
/// each with the problem that kept it from being saved. Opening that form takes it.
#[derive(Default)]
struct Kept {
    page: Option<WeakEntity<LibraryPage>>,
    waiting: Vec<(Draft, Option<Problem>)>,
}
impl Global for Kept {}

impl LibraryPage {
    /// Has the page before this one save first: the shell makes the new page before it drops the old.
    /// True when that page was open on the same `item` and left a form, as when synced changes rebuild
    /// it: then the form is still the one being filled in, whatever it is for.
    pub(super) fn take_over(item: Option<i64>, cx: &mut Context<Self>) -> bool {
        let me = cx.weak_entity();
        let kept = cx.default_global::<Kept>();
        let waiting = kept.waiting.len();
        let Some(old) = kept.page.replace(me).and_then(|p| p.upgrade()) else {
            return false;
        };
        old.update(cx, |old, cx| old.leave(cx));
        old.read(cx).opened_on == item && cx.default_global::<Kept>().waiting.len() > waiting
    }

    /// The page is going away.
    pub(super) fn leave(&mut self, cx: &mut App) {
        self.put_notes_aside(cx);
        if self.unsaved(cx) {
            let draft = self.draft(cx);
            cx.default_global::<Kept>().waiting.push((draft, None));
            self.mode = Mode::View;
        }
    }

    /// Saves the notes before their box is used for something else. Notes that can't be saved, for
    /// example of an item deleted on the other computer, wait as an unsaved form.
    pub(super) fn put_notes_aside(&mut self, cx: &mut App) -> Option<Problem> {
        let Err(e) = self.keep_notes(cx)? else {
            return None;
        };
        tracing::error!(%e, "can't save the Library notes");
        let problem = Problem::from(e);
        let it = self.selected.take()?;
        let mut draft = self.draft_of(Mode::Edit(it.id), Some(&it));
        draft.notes = self.notes.read(cx).value().to_string();
        cx.default_global::<Kept>()
            .waiting
            .push((draft, Some(problem.clone())));
        Some(problem)
    }

    /// Opens the form a page before this one was left with, unless this page is about another item.
    pub(super) fn bring_back(
        &mut self,
        item: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = &cx.default_global::<Kept>().waiting;
        let found = match item {
            Some(id) => waiting.iter().rposition(|(d, _)| d.mode == Mode::Edit(id)),
            None => waiting.len().checked_sub(1),
        };
        let Some(at) = found else {
            return;
        };
        let mut mode = waiting[at].0.mode;
        if let Mode::Edit(id) = mode {
            self.select(id, window, cx);
            if self.selected.is_none() {
                // deleted meanwhile: what was typed can still be added
                mode = Mode::Add;
                let waiting = &mut cx.default_global::<Kept>().waiting;
                let (mut draft, why) = waiting.remove(at);
                draft.mode = mode;
                waiting.push((draft, why));
            }
        }
        self.open_form(mode, window, cx);
    }

    /// Puts what waits for the form just opened into it.
    pub(super) fn fill_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.mode;
        let waiting = &mut cx.default_global::<Kept>().waiting;
        let Some(at) = waiting.iter().rposition(|(d, _)| d.mode == mode) else {
            return;
        };
        let (mut draft, why) = waiting.remove(at);
        if mode != Mode::Add && draft.bibtex == draft.bib_was {
            // not changed in the form: show the entry as it is by now
            draft.bibtex = self.form_bib.read(cx).value().to_string();
            draft.bib_was.clone_from(&draft.bibtex);
        }
        self.fill(draft, window, cx);
        self.back = true;
        if why.is_some() {
            self.problem = why;
        }
    }

    /// The form for an item as it is saved; empty without one.
    pub(super) fn draft_of(&self, mode: Mode, it: Option<&Item>) -> Draft {
        let text = |s: Option<&String>| s.cloned().unwrap_or_default();
        let bibtex = text(it.and_then(|i| i.bibtex.as_ref()));
        Draft {
            mode,
            kind: it
                .and_then(|i| KINDS.iter().position(|k| *k == i.kind))
                .unwrap_or(0),
            file: it.and_then(|i| i.file.clone()),
            form_course: it.and_then(|_| {
                self.used_in
                    .iter()
                    .find(|u| u.at.assessment_id.is_none())
                    .and_then(|u| u.at.course_id)
            }),
            file_action: 0,
            file_sub: 0,
            fields: it.map_or_default(|i| {
                [
                    i.title.clone(),
                    text(i.creators.as_ref()),
                    i.year.map_or_default(|y| y.to_string()),
                    text(i.url.as_ref()),
                    i.keywords.join(", "),
                ]
            }),
            notes: text(it.and_then(|i| i.notes.as_ref())),
            bib_was: bibtex.clone(),
            bibtex,
        }
    }

    /// Shows a draft in the form.
    pub(super) fn fill(&mut self, d: Draft, window: &mut Window, cx: &mut Context<Self>) {
        for (input, v) in self.fields.iter().zip(d.fields) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.form_notes
            .update(cx, |s, cx| s.set_value(d.notes, window, cx));
        let changed = d.bibtex != d.bib_was;
        self.form_bib
            .update(cx, |s, cx| s.set_value(d.bibtex, window, cx));
        // as the box holds it, which may write line ends its own way
        self.bib_was = if changed {
            d.bib_was
        } else {
            self.form_bib.read(cx).value().to_string()
        };
        self.mode = d.mode;
        self.kind = d.kind;
        self.file = d.file;
        self.form_course = d.form_course;
        self.file_action = d.file_action;
        self.file_sub = d.file_sub;
    }

    pub(super) fn draft(&self, cx: &App) -> Draft {
        Draft {
            mode: self.mode,
            kind: self.kind,
            file: self.file.clone(),
            form_course: self.form_course,
            file_action: self.file_action,
            file_sub: self.file_sub,
            fields: self
                .fields
                .each_ref()
                .map(|f| f.read(cx).value().to_string()),
            notes: self.form_notes.read(cx).value().to_string(),
            bibtex: self.form_bib.read(cx).value().to_string(),
            bib_was: self.bib_was.clone(),
        }
    }

    /// Whether the open form holds something that isn't saved.
    pub(super) fn unsaved(&self, cx: &App) -> bool {
        self.mode != Mode::View && self.opened.as_ref().is_some_and(|d| *d != self.draft(cx))
    }

    /// A click elsewhere in the page: only when no typed text would go with the form.
    pub(super) fn unless_unsaved(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if self.unsaved(cx) {
            self.problem = Some(
                bagel_core::Error::Rule(
                    "The form has changes that aren't saved. Choose Save or Cancel first.".into(),
                )
                .into(),
            );
            cx.notify();
        } else {
            then(self, cx);
        }
    }

    /// Saves the notes if they changed; `None` when there was nothing to save.
    fn keep_notes(&mut self, cx: &App) -> Option<bagel_core::Result<()>> {
        let it = self.selected.as_mut()?;
        let text = self.notes.read(cx).value();
        if text.trim() == it.notes.as_deref().unwrap_or_default().trim() {
            return None;
        }
        let r = library::set_notes(&db(cx), it.id, &text);
        if r.is_ok() {
            it.notes = Some(text.trim().to_owned()).filter(|n| !n.is_empty());
        }
        Some(r)
    }

    pub(super) fn save_notes(&mut self, cx: &mut Context<Self>) {
        match self.keep_notes(cx) {
            None => return,
            Some(Ok(())) => cx.emit(Nav::Say("Notes saved.".into())),
            Some(Err(e)) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// The notes changed: save them once the typing pauses.
    pub(super) fn save_notes_soon(&mut self, cx: &mut Context<Self>) {
        // replacing the task drops the one before it
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, Self::save_notes).ok();
        }));
    }
}
