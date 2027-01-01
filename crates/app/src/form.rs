//! What every form does: its first field has the keyboard as it opens, Enter in a one-line field
//! saves, Escape closes, and what was typed goes only when the person says so.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::input::{Enter, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Div, Entity, Global, InteractiveElement,
    KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakFocusHandle, Window, div, px,
};

use crate::screens::cv::{Left, may_leave};
use crate::theme::BagelTheme;
use crate::ui;

type Act<V> = fn(&mut V, &mut Window, &mut Context<V>);

/// A field of several lines. It doesn't bounce at its ends: a bouncing one keeps the whole swipe on
/// a trackpad, and the page under the pointer stops there.
pub fn area(
    hint: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(hint)
            .scroll_bounce(false)
    })
}

/// The text field that had the keyboard before the last click, or before a page was asked to go.
#[derive(Default)]
struct Field(Option<WeakFocusHandle>);
impl Global for Field {}

/// Called before a click or a change of page takes the keyboard from a field.
pub fn remember_field(window: &Window, cx: &mut App) {
    let typing = window.context_stack().iter().any(|c| c.contains("Input"));
    if let Some(focus) = window.focused(cx).filter(|_| typing) {
        cx.set_global(Field(Some(focus.downgrade())));
    }
}

/// "Keep editing": typing goes on where it stopped.
fn back_to_field(window: &mut Window, cx: &mut App) {
    let field = cx.default_global::<Field>().0.clone();
    if let Some(focus) = field.and_then(|f| f.upgrade()) {
        window.focus(&focus, cx);
    }
}

/// Enter and Escape for the form drawn in `el`. Enter counts only in a field (a focused button
/// keeps its own), and in a field of several lines only with Cmd or Ctrl.
pub fn keys<V: 'static, E: InteractiveElement>(
    el: E,
    save: Act<V>,
    escape: Act<V>,
    cx: &Context<V>,
) -> E {
    let el = el.on_action(cx.listener(move |v, _: &Enter, window, cx| save(v, window, cx)));
    on_escape(el, escape, cx)
}

/// Escape alone, for what has nothing to save.
pub fn on_escape<V: 'static, E: InteractiveElement>(el: E, escape: Act<V>, cx: &Context<V>) -> E {
    el.on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
        if e.keystroke.key == "escape" {
            cx.stop_propagation();
            escape(v, window, cx);
        }
    }))
}

pub fn values(inputs: &[Entity<InputState>], cx: &gpui_kit::App) -> Vec<String> {
    let value = |i: &Entity<InputState>| i.read(cx).value().to_string();
    inputs.iter().map(value).collect()
}

/// What a form saves, field by field: what was typed where `now` differs from `was`, as the form
/// opened; else `fresh`, what is saved by now, which another computer may have changed meanwhile.
pub fn over(was: &[String], now: &[String], fresh: Vec<String>) -> Vec<String> {
    let typed = was.iter().zip(now);
    fresh
        .into_iter()
        .zip(typed)
        .map(|(fresh, (was, now))| bagel_core::pick(fresh, was, now))
        .collect()
}

/// What was asked while a form held something unsaved: another page, or Quit.
type Asked = Box<dyn FnOnce(&mut Window, &mut App)>;

/// The number of the question it waits for, and what was asked.
#[derive(Default)]
struct Waiting(Option<(u64, Asked)>);
impl Global for Waiting {}

thread_local! {
    /// How many questions forms have asked: each has its own number.
    static QUESTIONS: Cell<u64> = const { Cell::new(0) };
}

/// Whether the page may go. If a form in it asks first, `then` runs once that question is answered
/// with Save or Discard.
pub fn may_leave_then(
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&mut Window, &mut App) + 'static,
) -> Left {
    let before = QUESTIONS.get();
    let left = may_leave(window, cx);
    let question = QUESTIONS.get();
    let asks = left == Left::Stay && question != before;
    cx.set_global(Waiting(asks.then(|| (question, Box::new(then) as Asked))));
    left
}

/// The page has something to say about what was just saved, or why it can't be: nothing takes its
/// place now.
pub fn stay(cx: &mut App) {
    cx.set_global(Waiting::default());
}

/// After Save or Discard answered `question`: goes on with what was asked, unless the same form
/// (`asking`) still holds something unsaved, and so couldn't be saved.
fn go_on(question: u64, asking: Rc<Cell<u64>>, window: &mut Window, cx: &mut App) {
    let waiting = &mut cx.default_global::<Waiting>().0;
    let Some((_, then)) = waiting.take_if(|(of, _)| *of == question) else {
        return;
    };
    // once the page has heard from the form
    window.defer(cx, move |window, cx| {
        if may_leave(window, cx) == Left::Stay && asking.replace(0) != 0 {
            return window.refresh();
        }
        then(window, cx);
    });
}

/// What an open form held when it opened, and whether it is asking about what changed since.
#[derive(Default)]
pub struct Unsaved {
    was: Vec<String>,
    /// The number of the question it asks; 0 while it asks nothing.
    asking: Rc<Cell<u64>>,
}

impl Unsaved {
    pub fn opened(was: Vec<String>) -> Self {
        Self {
            was,
            ..Self::default()
        }
    }

    /// See `over`.
    pub fn over(&self, now: &[String], fresh: Vec<String>) -> Vec<String> {
        over(&self.was, now, fresh)
    }

    pub fn changed(&self, now: &[String]) -> bool {
        self.was != now
    }

    /// Whether the form, holding `now`, can close with nothing lost. If not, it asks.
    pub fn may_close(&mut self, now: &[String]) -> bool {
        self.may_close_if(!self.changed(now))
    }

    /// The same for a form that knows by itself whether it is `unchanged`.
    pub fn may_close_if(&mut self, unchanged: bool) -> bool {
        if unchanged {
            self.keep();
        } else {
            QUESTIONS.set(QUESTIONS.get() + 1);
            self.asking.set(QUESTIONS.get());
        }
        unchanged
    }

    pub fn keep(&self) {
        self.asking.set(0);
    }

    /// `page` with the question above it, outside what scrolls, so it is seen from anywhere in it.
    pub fn above<V: 'static>(
        &self,
        page: impl gpui_kit::IntoElement,
        t: &BagelTheme,
        save: Option<Act<V>>,
        discard: Act<V>,
        cx: &Context<V>,
    ) -> Div {
        let asked = self.question(t, save, discard, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(asked.map(|q| div().flex_none().px(px(20.)).pt(px(12.)).child(q)))
            .child(div().relative().flex_1().min_h_0().child(page))
    }

    /// The question, while it is asked. `save` is the form's own, where one call saves all of it;
    /// `discard` closes the form.
    pub fn question<V: 'static>(
        &self,
        t: &BagelTheme,
        save: Option<Act<V>>,
        discard: Act<V>,
        cx: &Context<V>,
    ) -> Option<Div> {
        let click = |act: Act<V>| {
            let asking = self.asking.clone();
            cx.listener(move |v, _: &ClickEvent, window, cx| {
                let question = asking.replace(0);
                act(v, window, cx);
                cx.notify();
                go_on(question, asking.clone(), window, cx);
            })
        };
        let asking = self.asking.clone();
        (asking.get() != 0).then(|| {
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(t.hue(crate::theme::Hue::Red).0)
                        .child("What you typed here isn't saved."),
                )
                .children(
                    save.map(|save| {
                        ui::button("unsaved-save", None, "Save", t).on_click(click(save))
                    }),
                )
                .child(
                    ui::button("unsaved-keep", None, "Keep editing", t).on_click(cx.listener(
                        move |_, _: &ClickEvent, window, cx| {
                            asking.set(0);
                            stay(cx);
                            back_to_field(window, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::ghost("unsaved-drop", None, "Discard changes", t).on_click(click(discard)),
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Unsaved;

    #[test]
    fn a_form_saves_only_what_was_typed() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let saved = super::over(&v("AA100 3 80"), &v("AA101 3 80"), v("AA100 4 90"));
        assert_eq!(saved, v("AA101 4 90"));
    }

    #[test]
    fn a_form_asks_only_about_what_changed() {
        let v = |s: &str| vec![s.to_owned(), "3".to_owned()];
        let mut form = Unsaved::opened(v("Statics"));
        assert!(form.may_close(&v("Statics")) && form.asking.get() == 0);
        assert!(!form.may_close(&v("Statics 2")) && form.asking.get() != 0);
        // typed back to what it was: nothing to lose, so no question either
        assert!(form.may_close(&v("Statics")) && form.asking.get() == 0);
    }
}
