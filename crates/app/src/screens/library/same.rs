//! "Same as another item": the sheet that finds the other one and makes the two one.

use std::collections::HashSet;

use bagel_core::library::{self, Item};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, hsla, px,
};

use super::{LibraryPage, kind_name};
use crate::form;
use crate::shell::{Nav, db};
use crate::ui::{self, Problem};

/// Items listed at once.
const SHOWN: usize = 30;

/// Emitted when the sheet closes; true when the two became one.
pub(super) struct SameClosed(bool);

pub(super) struct SameSheet {
    keep: Item,
    /// Every other item, those most like it first.
    items: Vec<Item>,
    hits: Option<HashSet<i64>>,
    /// The one picked: asking before the two become one.
    picked: Option<Item>,
    search: Entity<InputState>,
    problem: Option<Problem>,
    original: bool,
    _sub: Subscription,
}

impl EventEmitter<SameClosed> for SameSheet {}

fn words(s: &str) -> HashSet<String> {
    let lower = s.to_lowercase();
    let all = lower.split(|c: char| !c.is_alphanumeric());
    all.filter(|w| w.len() > 2).map(str::to_owned).collect()
}

impl SameSheet {
    fn new(keep: Item, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the Library"));
        let sub = cx.subscribe(&search, |this: &mut Self, search, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                match library::matching(&db(cx), &search.read(cx).value()) {
                    Ok(hits) => this.hits = hits,
                    Err(e) => this.problem = Some(e.into()),
                }
                this.picked = None;
                cx.notify();
            }
        });
        search.update(cx, |s, cx| s.focus(window, cx));
        let (mut items, problem) = match library::items(&db(cx)) {
            Ok(items) => (items, None),
            Err(e) => (Vec::new(), Some(e.into())),
        };
        items.retain(|i| i.id != keep.id);
        let mine = words(&keep.title);
        items
            .sort_by_cached_key(|i| std::cmp::Reverse(words(&i.title).intersection(&mine).count()));
        Self {
            keep,
            items,
            hits: None,
            picked: None,
            search,
            problem,
            original: false,
            _sub: sub,
        }
    }

    #[allow(clippy::unused_self)] // an action of the form
    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SameClosed(false));
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picked.take().is_none() {
            self.close(window, cx);
        }
        cx.notify();
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        let Some(other) = self.picked.as_ref().map(|i| i.id) else {
            return;
        };
        let keep = self.keep.id;
        match crate::undo::record("Items made one", cx, |c| library::merge(c, keep, other)) {
            Ok(()) => cx.emit(SameClosed(true)),
            Err(e) => {
                self.problem = Some(e.into());
                self.picked = None;
                cx.notify();
            }
        }
    }

    /// What becomes of the one picked.
    fn question(&self, other: &Item) -> String {
        let mut say = format!(
            "Make “{}” part of “{}”? Its uses, notes and keywords move here, and so does what is missing here, such as its file, link or BibTeX.",
            other.title, self.keep.title
        );
        if let (Some(_), Some(file)) = (&self.keep.file, &other.file) {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let file = format!(
                "Its file {name} stays where it is, but the Library no longer links to it."
            );
            say = format!("{say} {file}");
        }
        say
    }
}

impl Render for SameSheet {
    #[allow(clippy::too_many_lines)] // the sheet, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let found: Vec<&Item> = (self.items.iter())
            .filter(|i| self.hits.as_ref().is_none_or(|h| h.contains(&i.id)))
            .collect();
        let more = found.len().saturating_sub(SHOWN);
        let none = found.is_empty();
        let picked = self.picked.as_ref().map(|i| i.id);
        let rows: Vec<_> = (found.into_iter().take(SHOWN))
            .map(|i| {
                let detail = [
                    i.creators.clone(),
                    i.year.map(|y| y.to_string()),
                    Some(kind_name(&i.kind).to_lowercase()),
                ];
                let detail: Vec<String> = detail.into_iter().flatten().collect();
                let it = i.clone();
                let on = picked == Some(i.id);
                let el = div().id(("same", u64::try_from(i.id).unwrap_or_default()));
                ui::choice(el, on, i.title.clone(), &t)
                    .cursor_pointer()
                    .when(on, |r| r.bg(t.subtle))
                    .hover(|r| r.bg(t.subtle))
                    .child(ui::row(&t, false).child(ui::title_detail(
                        i.title.clone(),
                        detail.join(" · "),
                        &t,
                    )))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.picked = Some(it.clone());
                        this.problem = None;
                        cx.notify();
                    }))
            })
            .collect();
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let card = ui::panel(&t)
            .w(px(520.))
            .max_w_full()
            .max_h_full()
            .p(px(16.))
            .gap(px(10.))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Same as another item"),
            )
            .child(ui::muted(
                format!(
                    "Choose the item that is the same work as “{}”.",
                    self.keep.title
                ),
                &t,
            ))
            .child(Input::new(&self.search).prefix(ui::ui_icon("search", 14., t.faint)))
            .child(
                ui::panel(&t)
                    .id("same-items")
                    .min_h(px(60.))
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .when(none, |p| {
                        p.child(ui::row(&t, true).child(ui::muted("No other item here.", &t)))
                    })
                    .children(rows),
            )
            .when(more > 0, |c| {
                c.child(ui::muted(
                    format!("{more} more. Type to narrow the list."),
                    &t,
                ))
            })
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("same-err", p, self.original, &t, toggle))
            })
            .when_some(self.picked.as_ref(), |c, it| {
                c.child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .child(self.question(it)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .when(self.picked.is_some(), |r| {
                        r.child(
                            ui::button("same-yes", Some("check"), "Make them one", &t)
                                .on_click(cx.listener(|this, _, _, cx| this.join(cx))),
                        )
                    })
                    .child(
                        ui::ghost("same-cancel", None, "Cancel", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    ),
            );
        form::on_escape(div(), Self::escape, cx)
            .id("same-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("same-card", window, cx)
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}

impl LibraryPage {
    pub(super) fn open_same(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_notes(window, cx);
        let Some(it) = self.selected.clone() else {
            return;
        };
        let id = it.id;
        let sheet = cx.new(|cx| SameSheet::new(it, window, cx));
        let sub = cx.subscribe_in(
            &sheet,
            window,
            move |this, _, e: &SameClosed, window, cx| {
                this.same = None;
                if e.0 {
                    // read again before the notes on screen could be saved over the joined ones
                    this.selected = None;
                    this.load(cx);
                    this.select(id, window, cx);
                    cx.emit(Nav::Changed);
                }
                cx.notify();
            },
        );
        self.same = Some((sheet, sub));
        cx.notify();
    }
}
