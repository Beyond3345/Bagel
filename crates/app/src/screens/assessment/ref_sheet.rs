//! The sheet that adds a reference: one from the Library, or pasted BibTeX.

use std::collections::HashSet;
use std::path::PathBuf;

use bagel_core::library::{self, Item};
use bagel_core::links::Owner;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, hsla, px,
};

use super::refs::target;
use crate::form::{self, Unsaved};
use crate::screens::files::short_path;
use crate::shell::db;
use crate::theme::Hue;
use crate::ui::{self, Problem};

/// Emitted when the add sheet closes.
pub struct RefsClosed {
    pub added: bool,
    /// For the status bar; may be empty.
    pub say: SharedString,
}

/// Items listed at once.
const SHOWN: usize = 30;

/// "Add from Library or paste BibTeX".
pub struct RefSheet {
    aid: i64,
    /// Where an add goes, as it was when the sheet opened; each add looks again.
    bib: Option<PathBuf>,
    items: Vec<Item>,
    /// What the search finds; `None` before anything is typed.
    hits: Option<HashSet<i64>>,
    search: Entity<InputState>,
    paste: Entity<TextareaState>,
    unsaved: Unsaved,
    /// Something went in although the rest of a paste didn't: the page has to reload on Cancel too.
    added: bool,
    /// Library items that are in the list, those added since it opened included.
    done: Vec<i64>,
    problem: Option<Problem>,
    /// The project uses this item's key for another work: the item, and a key that is free.
    taken: Option<(i64, String)>,
    original: bool,
    _sub: Subscription,
}

impl EventEmitter<RefsClosed> for RefSheet {}

impl RefSheet {
    pub fn new(aid: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the Library"));
        let paste = crate::form::area("@book{key, title = {...}, ...}", window, cx);
        let sub = cx.subscribe(&search, |this: &mut Self, search, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let query = search.read(cx).value();
                match library::matching(&db(cx), &query) {
                    Ok(hits) => this.hits = hits,
                    Err(e) => this.problem = Some(e.into()),
                }
                cx.notify();
            }
        });
        let (items, mut problem) = match library::items(&db(cx)) {
            Ok(items) => (items, None),
            Err(e) => (Vec::new(), Some(e.into())),
        };
        let bib = target(aid, cx).unwrap_or_else(|e| {
            problem = Some(e.into());
            None
        });
        // with a .bib, one kept only in Bagel can still go into it
        let done = match library::assessment_references(&db(cx), aid) {
            Ok(used) => (used.into_iter())
                .filter(|(_, u)| bib.is_none() || u.in_bib)
                .map(|(i, _)| i.id)
                .collect(),
            Err(e) => {
                problem = Some(e.into());
                Vec::new()
            }
        };
        if items.is_empty() {
            paste.update(cx, |s, cx| s.focus(window, cx));
        } else {
            search.update(cx, |s, cx| s.focus(window, cx));
        }
        Self {
            aid,
            bib,
            items,
            hits: None,
            search,
            paste,
            unsaved: Unsaved::default(),
            added: false,
            done,
            problem,
            taken: None,
            original: false,
            _sub: sub,
        }
    }

    /// Into the project's `.bib` when there is one, else a use kept in Bagel. Returns the key to
    /// cite, and what to say about it.
    fn add(
        &mut self,
        item_id: i64,
        key: Option<&str>,
        cx: &Context<Self>,
    ) -> bagel_core::Result<(String, String)> {
        let conn = db(cx);
        if let Some(bib) = target(self.aid, cx)? {
            let done = library::add_reference_as(&conn, item_id, self.aid, &bib, key);
            if done.is_err() && self.taken.is_none() {
                let free = library::other_key(&conn, item_id, self.aid, &bib)?;
                self.taken = free.map(|k| (item_id, k));
            }
            let r = done?;
            let say = r.lacks.map_or_default(|parent| {
                format!(
                    "Added {}. It takes details from {parent}, which isn't in the project or the Library: add that entry too.",
                    r.key
                )
            });
            return Ok((r.key, say));
        }
        let key = library::item(&conn, item_id)?
            .bibtex
            .and_then(|b| bagel_core::bibtex::parse(&b).into_iter().next())
            .map(|e| e.key);
        library::add_use(&conn, item_id, Owner::Assessment(self.aid), key.as_deref())?;
        Ok((key.unwrap_or_default(), String::new()))
    }

    fn finish(&mut self, r: bagel_core::Result<String>, cx: &mut Context<Self>) {
        match r {
            Ok(say) => cx.emit(RefsClosed {
                added: true,
                say: say.into(),
            }),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// "Add as hibbeler2017-2": the key that was free, for the one whose own is taken. Then the
    /// rest of what was pasted.
    fn add_as(&mut self, cx: &mut Context<Self>) {
        let Some((id, key)) = self.taken.take() else {
            return;
        };
        let r = self.add(id, Some(&key), cx).map(|(_, say)| say);
        self.added |= r.is_ok();
        if r.is_ok() && !self.paste.read(cx).value().trim().is_empty() {
            self.problem = None;
            self.add_pasted(cx);
        } else {
            self.finish(r, cx);
        }
    }

    /// Whether something is pasted in it; then it asks about it.
    pub fn asks(&mut self, cx: &mut Context<Self>) -> bool {
        let empty = self.paste.read(cx).value().trim().is_empty();
        cx.notify();
        !self.unsaved.may_close_if(empty)
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.asks(cx) {
            self.close(window, cx);
        }
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(RefsClosed {
            added: self.added,
            say: SharedString::default(),
        });
    }

    fn add_pasted(&mut self, cx: &mut Context<Self>) {
        self.taken = None;
        let text = self.paste.read(cx).value().to_string();
        let r = self.add_entries(&text, cx);
        self.finish(r, cx);
    }

    /// One that can't go in, or be read, doesn't hold back the rest, but keeps the sheet open.
    fn add_entries(&mut self, text: &str, cx: &Context<Self>) -> bagel_core::Result<String> {
        let pasted = library::paste_bibtex(&db(cx), text)?;
        let typed: Vec<String> = bagel_core::bibtex::parse(text)
            .into_iter()
            .map(|e| e.key)
            .collect();
        // those of a first try whose rest is being mended
        let listed: Vec<i64> = library::assessment_references(&db(cx), self.aid)?
            .iter()
            .filter(|(_, u)| u.in_bib)
            .map(|(it, _)| it.id)
            .collect();
        let (mut first, mut said) = (Ok(()), Vec::new());
        let had = pasted.already.iter().chain(&pasted.filled);
        for id in pasted.added.iter().chain(had) {
            if listed.contains(id) {
                continue;
            }
            match self.add(*id, None, cx) {
                Ok((key, say)) => {
                    self.added = true;
                    if !say.is_empty() {
                        said.push(say);
                    }
                    if !key.is_empty() && !typed.contains(&key) {
                        said.push(format!("Already in the Library: added as {key}."));
                    }
                }
                Err(e) if first.is_ok() => first = Err(e),
                Err(_) => {}
            }
        }
        first?;
        if !pasted.broken.is_empty() {
            return Err(bagel_core::Error::Rule(library::cannot_read(
                &pasted.broken,
            )));
        }
        Ok(said.join(" "))
    }
}

impl Render for RefSheet {
    #[allow(clippy::too_many_lines)] // the sheet, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let found: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| self.hits.as_ref().is_none_or(|h| h.contains(&i.id)))
            .collect();
        let more = found.len().saturating_sub(SHOWN);
        let rows: Vec<_> = found
            .into_iter()
            .take(SHOWN)
            .map(|i| {
                let id = i.id;
                let done = self.done.contains(&id);
                let blocked = self.bib.is_some() && i.bibtex.is_none();
                let detail = [
                    i.creators.clone(),
                    i.year.map(|y| y.to_string()),
                    Some(i.kind.replace('_', " ")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                ui::row(&t, false)
                    .child(ui::title_detail(
                        i.title.clone(),
                        if blocked {
                            "No BibTeX entry, so it cannot go into a .bib".into()
                        } else {
                            detail
                        },
                        &t,
                    ))
                    .when(done, |r| r.child(ui::tag("Added", Some(Hue::Green), &t)))
                    .when(!blocked && !done, |r| {
                        r.child(
                            ui::button(
                                ("add", u64::try_from(id).unwrap_or_default()),
                                None,
                                "Add",
                                &t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.taken = None;
                                    // open for the next one, and what is pasted stays
                                    match this.add(id, None, cx) {
                                        Ok((_, say)) => {
                                            this.added = true;
                                            this.done.push(id);
                                            let note = bagel_core::Error::Rule(say.clone());
                                            this.problem = (!say.is_empty()).then(|| note.into());
                                        }
                                        Err(e) => this.problem = Some(e.into()),
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                    })
            })
            .collect();
        let target = self.bib.as_ref().map_or_else(
            || "No Spectrum project is linked, so the list is kept in Bagel.".to_owned(),
            |b| {
                format!(
                    "Adds the entry to {}. Every existing line stays as it is.",
                    short_path(b)
                )
            },
        );
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let card = ui::panel(&t)
            .w(px(560.))
            .max_w_full()
            .max_h_full()
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex_grow(1.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Add references"),
                    )
                    .child(
                        ui::ghost("close-refs", None, "Done", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    ),
            )
            .child(
                div()
                    .id("ref-body")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(14.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(ui::ui_icon("info", 13., t.faint))
                            .child(ui::muted(target, &t)),
                    )
                    .when(!self.items.is_empty(), |c| {
                        c.child(Input::new(&self.search)).child(
                            ui::panel(&t)
                                .id("lib-items")
                                .flex_none()
                                .max_h(px(190.))
                                .overflow_y_scroll()
                                .children(rows),
                        )
                        .when(more > 0, |c| {
                            c.child(ui::muted(
                                format!("{more} more. Type to narrow the list."),
                                &t,
                            ))
                        })
                    })
                    .when(self.items.is_empty(), |c| {
                        c.child(ui::muted("The Library is empty. Paste a BibTeX entry below to add the first reference.", &t))
                    })
                    .child(ui::label("Or paste BibTeX", &t))
                    .child(div().h(px(90.)).flex_none().child(Textarea::new(&self.paste).h_full())),
            )
            // always in sight, however small the window
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .when_some(self.problem.as_ref(), |c, p| {
                        c.child(ui::error_box("ref-err", p, self.original, &t, toggle))
                    })
                    .when_some(self.taken.as_ref(), |c, (_, key)| {
                        c.child(
                            div().flex().child(
                                ui::button("add-as", Some("plus"), &format!("Add as {key}"), &t)
                                    .on_click(cx.listener(|this, _, _, cx| this.add_as(cx))),
                            ),
                        )
                    })
                    .child(
                        div().flex().justify_end().child(
                            ui::button("add-pasted", Some("plus"), "Add pasted", &t)
                                .on_click(cx.listener(|this, _, _, cx| this.add_pasted(cx))),
                        ),
                    )
                    .children(self.unsaved.question(
                        &t,
                        Some(|this: &mut Self, _, cx| this.add_pasted(cx)),
                        Self::close,
                        cx,
                    )),
            );
        form::on_escape(div(), Self::escape, cx)
            .id("ref-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .py(px(24.))
            .px(px(16.))
            .child(
                ui::sheet_card("ref-card", window, cx)
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}
