//! Typed text is never lost: notes are saved while typing and when the page goes away, and a form
//! left half filled is there again when the Library is next opened.

use std::path::PathBuf;
use std::time::Duration;

use bagel_core::library::{self, Item, ItemInput, KINDS};
use bagel_core::links::Owner;
use bagel_core::{Error, pick};
use gpui_kit::{App, Context, Global, WeakEntity, Window};

use super::{LibraryPage, Mode};
use crate::screens::cv::{self, Left};
use crate::screens::left_at;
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
    /// The courses and projects it is linked to.
    form_courses: Vec<i64>,
    file_action: usize,
    file_sub: usize,
    fields: [String; 5],
    notes: String,
    pub(super) bibtex: String,
    /// The entry the form was first opened with: only a change to it is saved.
    pub(super) bib_was: String,
}

impl Draft {
    /// What this draft, opened as `was`, changed; the rest as the form shows it `now`.
    fn over(self, was: &Self, now: Self) -> Self {
        let bib = self.bibtex != self.bib_was;
        Self {
            mode: self.mode,
            kind: pick(now.kind, &was.kind, &self.kind),
            file: pick(now.file, &was.file, &self.file),
            form_courses: {
                let mut all = now.form_courses;
                all.retain(|c| self.form_courses.contains(c) || !was.form_courses.contains(c));
                let added = (self.form_courses.iter())
                    .filter(|c| !was.form_courses.contains(c) && !all.contains(c))
                    .copied()
                    .collect::<Vec<_>>();
                all.extend(added);
                all
            },
            file_action: self.file_action,
            file_sub: self.file_sub,
            fields: std::array::from_fn(|i| {
                pick(now.fields[i].clone(), &was.fields[i], &self.fields[i])
            }),
            notes: library::merge_notes(&now.notes, &was.notes, &self.notes),
            bibtex: if bib { self.bibtex } else { now.bibtex },
            bib_was: if bib { self.bib_was } else { now.bib_was },
        }
    }

    /// Links the item to the courses and projects chosen since the form was `opened`, and unlinks
    /// those let go.
    pub(super) fn save_courses(
        &self,
        conn: &bagel_core::rusqlite::Connection,
        id: i64,
        opened: Option<&Self>,
    ) -> bagel_core::Result<()> {
        let was = opened.map_or(&[][..], |d| &d.form_courses);
        for old in was.iter().filter(|c| !self.form_courses.contains(c)) {
            library::remove_use(conn, id, Owner::Course(*old))?;
        }
        let uses = library::uses(conn, id)?;
        for new in self.form_courses.iter().filter(|c| !was.contains(c)) {
            let linked = |u: &library::Use| u.assessment_id.is_none() && u.course_id == Some(*new);
            if !uses.iter().any(linked) {
                library::add_use(conn, id, Owner::Course(*new), None)?;
            }
        }
        Ok(())
    }

    /// The item these fields make.
    pub(super) fn input(&self) -> bagel_core::Result<ItemInput> {
        let [title, creators, year, url, keywords] =
            self.fields.each_ref().map(|f| f.trim().to_owned());
        let year = if year.is_empty() {
            None
        } else {
            Some(year.parse().map_err(|_| {
                Error::Rule(
                    "Enter the year as four digits, for example 2017, or leave it empty.".into(),
                )
            })?)
        };
        Ok(ItemInput {
            kind: KINDS[self.kind].into(),
            title,
            creators: Some(creators),
            year,
            url: Some(url),
            file: self.file.clone(),
            notes: Some(self.notes.clone()),
            keywords: vec![keywords],
        })
    }
}

/// A form a page was left with.
struct Waiting {
    draft: Draft,
    /// As it was opened.
    was: Draft,
    /// What kept it from being saved.
    why: Option<Problem>,
}

/// The page showing, and the forms and notes pages before it were left with, the last one at the
/// end. Opening that form takes it.
#[derive(Default)]
struct Kept {
    page: Option<WeakEntity<LibraryPage>>,
    waiting: Vec<Waiting>,
}
impl Global for Kept {}

/// Whether the Library showing has a form with something unsaved in it.
pub fn form_open(cx: &App) -> bool {
    cx.try_global::<Kept>()
        .and_then(|k| k.page.as_ref()?.upgrade())
        .is_some_and(|p| p.read(cx).unsaved(cx))
}

/// Whether a form left before waits for the Library to be opened. Quitting would lose it.
pub fn form_waiting(cx: &App) -> bool {
    cx.try_global::<Kept>()
        .is_some_and(|k| !k.waiting.is_empty())
}

/// The person chose to lose them.
pub fn drop_waiting(cx: &mut App) {
    cx.default_global::<Kept>().waiting.clear();
}

impl LibraryPage {
    /// Has the page before this one save first: the shell makes the new page before it drops the old.
    /// True when that page was open on the same `item` and left a form, as when synced changes rebuild
    /// it: then the form is still the one being filled in, whatever it is for.
    pub(super) fn take_over(item: Option<i64>, cx: &mut Context<Self>) -> bool {
        cv::guard(cx, |this, window, cx| {
            this.save_notes(window, cx);
            Left::Unchanged
        });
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
        let at = super::ListAt {
            search: self.search.read(cx).value(),
            only: self.only,
            open: self.open.clone(),
            shown: self.shown,
            scroll: self.list_scroll.clone(),
        };
        left_at::keep(at, cx);
        self.put_notes_aside(cx);
        if self.unsaved(cx) {
            let draft = self.draft(cx);
            if let Some(was) = self.opened.take() {
                let why = None;
                cx.default_global::<Kept>()
                    .waiting
                    .push(Waiting { draft, was, why });
            }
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
        let was = self.draft_of(Mode::Edit(it.id), Some(&it));
        let mut draft = was.clone();
        draft.notes = self.notes.read(cx).value().to_string();
        cx.default_global::<Kept>().waiting.push(Waiting {
            draft,
            was,
            why: Some(problem.clone()),
        });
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
            Some(id) => waiting.iter().rposition(|w| w.draft.mode == Mode::Edit(id)),
            None => waiting.len().checked_sub(1),
        };
        let Some(at) = found else {
            return;
        };
        let mut mode = waiting[at].draft.mode;
        if let Mode::Edit(id) = mode {
            self.select(id, window, cx);
            if self.selected.is_none() {
                // deleted meanwhile: what was typed can still be added
                mode = Mode::Add;
                let waiting = &mut cx.default_global::<Kept>().waiting;
                let mut form = waiting.remove(at);
                form.draft.mode = mode;
                waiting.push(form);
            }
        }
        self.open_form(mode, window, cx);
    }

    /// Puts what waits for the form just opened into it.
    pub(super) fn fill_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.mode;
        let waiting = &mut cx.default_global::<Kept>().waiting;
        let Some(at) = waiting.iter().rposition(|w| w.draft.mode == mode) else {
            return;
        };
        let Waiting {
            mut draft,
            was,
            why,
        } = waiting.remove(at);
        if mode != Mode::Add {
            // what wasn't changed in the form is shown as it is by now
            draft = draft.over(&was, self.draft(cx));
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
            form_courses: it.map_or_default(|_| {
                self.used_in
                    .iter()
                    .filter(|u| u.at.assessment_id.is_none())
                    .filter_map(|u| u.at.course_id)
                    .collect()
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
        self.form_courses = d.form_courses;
        self.file_action = d.file_action;
        self.file_sub = d.file_sub;
    }

    pub(super) fn draft(&self, cx: &App) -> Draft {
        Draft {
            mode: self.mode,
            kind: self.kind,
            file: self.file.clone(),
            form_courses: self.form_courses.clone(),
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

    /// Saves the notes if they changed, and returns them as saved: with the notes another computer
    /// wrote meanwhile, if it did. `None` when there was nothing to save.
    fn keep_notes(&mut self, cx: &App) -> Option<bagel_core::Result<String>> {
        let it = self.selected.as_mut()?;
        let text = self.notes.read(cx).value();
        let was = it.notes.as_deref().unwrap_or_default();
        if text.trim() == was.trim() {
            return None;
        }
        let r = library::set_notes(&db(cx), it.id, was, &text);
        if let Ok(saved) = &r {
            it.notes = Some(saved.clone()).filter(|n| !n.is_empty());
        }
        Some(r)
    }

    pub(super) fn save_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.keep_notes(cx) {
            None => return,
            Some(Ok(saved)) if saved != self.notes.read(cx).value().trim() => {
                self.notes
                    .update(cx, |s, cx| s.set_value(saved, window, cx));
                cx.emit(Nav::Say(
                    "Notes saved, with those from another computer below yours.".into(),
                ));
            }
            Some(Ok(_)) => cx.emit(Nav::Say("Notes saved.".into())),
            Some(Err(e)) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// The notes changed: save them once the typing pauses.
    pub(super) fn save_notes_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // replacing the task drops the one before it
        self.saving = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update_in(cx, Self::save_notes).ok();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_brought_back_keeps_only_what_was_typed() {
        let was = Draft {
            mode: Mode::Edit(1),
            kind: 0,
            file: None,
            form_courses: vec![1, 2],
            file_action: 0,
            file_sub: 0,
            fields: ["Soil", "Ann", "2017", "", "clay"].map(String::from),
            notes: "Old".into(),
            bibtex: "@book{a}".into(),
            bib_was: "@book{a}".into(),
        };
        let mut typed = was.clone();
        typed.fields[0] = "Soil mechanics".into();
        typed.form_courses = vec![2, 3];
        // the other computer's change arrived while the form waited
        let mut now = was.clone();
        now.notes = "Long new notes".into();
        now.form_courses.push(4);
        now.bibtex = "@book{b}".into();
        now.bib_was = "@book{b}".into();
        let back = typed.over(&was, now.clone());
        assert_eq!(back.fields[0], "Soil mechanics");
        assert_eq!(back.form_courses, [2, 4, 3]);
        assert!(back.notes == now.notes && back.bibtex == now.bibtex);
        assert_eq!(back.bib_was, now.bib_was);
        assert_eq!(back.input().unwrap().year, Some(2017));
    }
}
