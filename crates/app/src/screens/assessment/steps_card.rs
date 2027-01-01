//! The Steps card: tick, rename in place, move and remove steps, and add one at the end.

use bagel_core::steps::{self, Step};
use gpui_kit::component::input::{Input, InputEvent, InputState, Paste};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px,
};

use super::AssessmentPage;
use crate::form;
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// The step being renamed: its words are a field.
pub(super) struct Editing {
    id: i64,
    input: Entity<InputState>,
    _sub: Subscription,
}

impl AssessmentPage {
    /// A list pasted into the field is as many steps; one line goes into the field as always.
    fn paste_steps(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let text = (cx.read_from_clipboard()).and_then(|c| c.text());
        let text = text.unwrap_or_default();
        let lines = steps::listed(&text);
        let Some(a) = self.a.as_ref().filter(|_| lines.len() > 1) else {
            return;
        };
        cx.stop_propagation();
        let r = steps::add_steps(&db(cx), a.id, &lines);
        let r = r.map(|ids| {
            crate::undo::offer(format!("{} steps added", ids.len()), cx, move |conn| {
                for id in &ids {
                    steps::remove_step(conn, *id)?;
                }
                Ok(None)
            });
        });
        self.done(r, cx);
    }

    fn rename_step(&mut self, step: &Step, window: &mut Window, cx: &mut Context<Self>) {
        self.save_step(false, cx);
        let text = step.text.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&input, |this, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => this.save_step(true, cx),
            InputEvent::Blur => this.save_step(false, cx),
            _ => {}
        });
        self.step_edit = Some(Editing {
            id: step.id,
            input,
            _sub: sub,
        });
        cx.notify();
    }

    /// Saves the renamed step. Left empty by clicking away, it keeps its old words; Return says why.
    pub(super) fn save_step(&mut self, entered: bool, cx: &mut Context<Self>) {
        let Some(edit) = self.step_edit.take() else {
            return;
        };
        let text = edit.input.read(cx).value();
        let old = self.steps.iter().find(|s| s.id == edit.id);
        if old.is_none_or(|s| s.text == text.trim()) || (!entered && text.trim().is_empty()) {
            return cx.notify();
        }
        let r = steps::rename_step(&db(cx), edit.id, &text);
        if r.is_err() {
            let left = self.a.as_ref().map(|a| steps::steps(&db(cx), a.id));
            match left {
                // removed on another computer: a field that can't be saved would hold the page
                Some(Ok(left)) if left.iter().all(|s| s.id != edit.id) => self.steps = left,
                _ => self.step_edit = Some(edit),
            }
        }
        self.done(r, cx);
    }

    /// The page is going away (a shortcut, a lock, quitting) with no click elsewhere first.
    pub(super) fn keep_step(&mut self, cx: &mut App) {
        if let Some(Err(e)) = self.keep_notes(cx) {
            tracing::error!(original = e.original(), "can't save the notes");
        }
        let Some(edit) = self.step_edit.take() else {
            return;
        };
        let text = edit.input.read(cx).value();
        let old = self.steps.iter().find(|s| s.id == edit.id);
        if text.trim().is_empty() || old.is_none_or(|s| s.text == text.trim()) {
            return;
        }
        if let Err(e) = steps::rename_step(&db(cx), edit.id, &text) {
            tracing::error!(%e, "can't save the renamed step");
        }
    }

    pub(super) fn steps_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let n = self.steps.len();
        ui::panel(t)
            .children(
                self.steps
                    .iter()
                    .enumerate()
                    .map(|(i, s)| self.step_row(s, (i > 0, i + 1 < n), t, cx)),
            )
            .child(
                ui::row(t, true)
                    .child(ui::ui_icon("plus", 15., t.faint))
                    .child(
                        div()
                            .flex_grow(1.)
                            .debug_selector(|| "Add a step".into())
                            .capture_action(cx.listener(Self::paste_steps))
                            .child(Input::new(&self.new_step).appearance(false)),
                    ),
            )
    }

    /// `can_move`: up, down.
    fn step_row(
        &self,
        s: &Step,
        can_move: (bool, bool),
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (id, done) = (s.id, s.done);
        let key = u64::try_from(id).unwrap_or_default();
        let (green, _) = t.hue(Hue::Emerald);
        let tick = ui::ui_icon(
            if done { "boxc" } else { "box" },
            15.,
            if done { green } else { t.faint },
        );
        let tick = if self.pulse_step == Some(id) {
            let key = format!("pop-step-{id}-{done}");
            crate::motion::pop(tick, gpui_kit::SharedString::from(key)).into_any_element()
        } else {
            tick.into_any_element()
        };
        let edit = self.step_edit.as_ref().filter(|e| e.id == id);
        let words = if let Some(e) = edit {
            let escape = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.step_edit = None;
                cx.notify();
            };
            form::on_escape(div(), escape, cx)
                .child(Input::new(&e.input))
                .into_any_element()
        } else {
            let step = s.clone();
            ui::press(
                div().id(("step-text", key)),
                format!("Rename {}", s.text),
                t,
            )
            .min_h(px(28.))
            .flex()
            .items_center()
            .cursor_text()
            .when(done, |d| d.text_color(t.mute))
            .child(div().min_w_0().child(s.text.clone()))
            .on_click(cx.listener(move |this, _, w, cx| this.rename_step(&step, w, cx)))
            .into_any_element()
        };
        let move_button =
            |id_name: &'static str, glyph, up: bool, can: bool, cx: &mut Context<Self>| {
                let name = if up { "Move up" } else { "Move down" };
                ui::icon_ghost((id_name, key), glyph, name, t)
                    .px(px(0.))
                    .when(!can, |b| b.opacity(0.3).cursor_default())
                    .when(can, |b| {
                        b.on_click(cx.listener(move |this, e, _, cx| {
                            let id = crate::clicks::item(id, e, cx);
                            let r = steps::move_step(&db(cx), id, up);
                            this.done(r, cx);
                        }))
                    })
            };
        ui::row(t, false)
            .child(
                ui::check(div().id(("step", key)), done, s.text.clone(), t)
                    .cursor_pointer()
                    .p(px(6.))
                    .m(px(-6.))
                    .child(tick)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pulse_step = Some(id);
                        let r = steps::set_done(&db(cx), id, !done);
                        this.done(r, cx);
                    })),
            )
            .child(div().flex_grow(1.).min_w_0().child(words))
            .when(can_move.0 || can_move.1, |r| {
                r.child(
                    div()
                        .flex()
                        .flex_none()
                        .child(move_button("step-up", "chu", true, can_move.0, cx))
                        .child(move_button("step-down", "chd", false, can_move.1, cx)),
                )
            })
            .child(
                ui::ghost(("del-step", key), None, "Remove", t).on_click(cx.listener(
                    move |this, e, _, cx| {
                        // the list closes up: a double-click would remove the next step too
                        if crate::screens::cv::second_click(e) {
                            return;
                        }
                        let r =
                            crate::undo::record("Step removed", cx, |c| steps::remove_step(c, id));
                        this.done(r, cx);
                    },
                )),
            )
    }
}
