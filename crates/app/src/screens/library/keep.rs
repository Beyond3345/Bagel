//! Typed text is never lost: notes are saved while typing and when the page goes away, and a form
//! left half filled is there again when the Library is next opened.

use std::path::PathBuf;
use std::time::Duration;

use bagel_core::library;
use gpui_kit::{App, Context, Global, WeakEntity, Window};

use super::{LibraryPage, Mode};
use crate::shell::{Nav, db};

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
}

/// The page showing, and the form a page before it was left with.
#[derive(Default)]
struct Kept {
    page: Option<WeakEntity<LibraryPage>>,
    draft: Option<Draft>,
}
impl Global for Kept {}

impl LibraryPage {
    /// Has the page before this one save first: the shell makes the new page before it drops the old.
    pub(super) fn take_over(cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let old = cx.default_global::<Kept>().page.replace(me);
        if let Some(old) = old.and_then(|p| p.upgrade()) {
            old.update(cx, |old, cx| old.leave(cx));
        }
    }

    /// The page is going away.
    pub(super) fn leave(&mut self, cx: &mut App) {
        if let Some(Err(e)) = self.keep_notes(cx) {
            tracing::error!(%e, "can't save the Library notes");
        }
        if self.unsaved(cx) {
            cx.default_global::<Kept>().draft = Some(self.draft(cx));
            self.mode = Mode::View;
        }
    }

    /// Opens the form a page before this one was left with, unless this page is about another item.
    pub(super) fn bring_back(
        &mut self,
        item: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = &mut cx.default_global::<Kept>().draft;
        let Some(mut draft) = kept.take_if(|d| match d.mode {
            Mode::Edit(id) => item.is_none_or(|i| i == id),
            _ => item.is_none(),
        }) else {
            return;
        };
        if let Mode::Edit(id) = draft.mode {
            self.select(id, window, cx);
            if self.selected.is_none() {
                // deleted meanwhile: what was typed can still be added
                draft.mode = Mode::Add;
            }
        }
        self.open_form(draft.mode, window, cx);
        for (input, v) in self.fields.iter().zip(draft.fields) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.form_notes
            .update(cx, |s, cx| s.set_value(draft.notes, window, cx));
        self.form_bib
            .update(cx, |s, cx| s.set_value(draft.bibtex, window, cx));
        self.kind = draft.kind;
        self.file = draft.file;
        self.form_course = draft.form_course;
        self.file_action = draft.file_action;
        self.file_sub = draft.file_sub;
        self.back = true;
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
