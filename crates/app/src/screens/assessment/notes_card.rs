//! The notes box: saved while typing and when the page goes away, as the Library's notes are.

use bagel_core::courses;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    App, Context, Div, Entity, ParentElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use super::AssessmentPage;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

const PAUSE: std::time::Duration = std::time::Duration::from_millis(600);

pub(super) struct Notes {
    pub(super) input: Entity<TextareaState>,
    /// As they are saved.
    pub(super) saved: String,
    saving: Option<Task<()>>,
    _sub: Subscription,
}

impl Notes {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AssessmentPage>) -> Self {
        let hint = "Word limit, format, group members, feedback";
        let input = crate::form::area(hint, window, cx);
        let sub = cx.subscribe_in(&input, window, |this, _, e: &InputEvent, w, cx| match e {
            InputEvent::Change => this.save_notes_soon(w, cx),
            InputEvent::Blur => this.save_notes(w, cx),
            _ => {}
        });
        Self {
            input,
            saved: String::new(),
            saving: None,
            _sub: sub,
        }
    }
}

impl AssessmentPage {
    /// Shows the notes as they are saved. Never called with some typed and not saved.
    pub(super) fn show_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        match courses::notes(&db(cx), id) {
            Ok(saved) => {
                self.notes.saved.clone_from(&saved);
                if self.notes.input.read(cx).value().trim() != saved {
                    self.notes
                        .input
                        .update(cx, |s, cx| s.set_value(saved, window, cx));
                }
            }
            Err(e) => self.problem = Some(e.into()),
        }
    }

    pub(super) fn notes_unsaved(&self, cx: &App) -> bool {
        self.notes.input.read(cx).value().trim() != self.notes.saved.trim()
    }

    /// Saves the notes if they changed, and returns them as saved.
    pub(super) fn keep_notes(&mut self, cx: &App) -> Option<bagel_core::Result<String>> {
        let id = self.a.as_ref()?.id;
        if !self.notes_unsaved(cx) {
            return None;
        }
        let text = self.notes.input.read(cx).value();
        let r = courses::set_notes(&db(cx), id, &self.notes.saved, &text);
        if let Ok(saved) = &r {
            self.notes.saved.clone_from(saved);
        }
        Some(r)
    }

    fn save_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.keep_notes(cx) {
            None => return,
            Some(Ok(saved)) => {
                let theirs = saved != self.notes.input.read(cx).value().trim();
                if theirs {
                    self.notes
                        .input
                        .update(cx, |s, cx| s.set_value(saved, window, cx));
                }
                cx.emit(Nav::Say(if theirs {
                    "Notes saved, with those from another computer below yours.".into()
                } else {
                    "Notes saved.".into()
                }));
                crate::sync::soon(cx);
            }
            Some(Err(e)) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn save_notes_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // replacing the task drops the one before it
        self.notes.saving = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update_in(cx, Self::save_notes).ok();
        }));
    }

    pub(super) fn notes_panel(&self, t: &BagelTheme) -> Div {
        ui::panel(t).p(px(4.)).child(
            div()
                .h(px(110.))
                .child(Textarea::new(&self.notes.input).appearance(false).h_full()),
        )
    }
}
