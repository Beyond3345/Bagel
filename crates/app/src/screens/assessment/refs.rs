//! The References card (render 4) and its add sheet. With a linked Spectrum project the list
//! follows the project's `.bib` (read on load, "Sync now" re-reads it); adding appends to that
//! file and the sheet says which one first. Without a project the list is kept in Bagel.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bagel_core::library::{self, Item, Use};
use bagel_core::links::{Link, Owner};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, hsla, px,
};

use super::AssessmentPage;
use crate::form::{self, Unsaved};
use crate::screens::files::{ago, short_path};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem};

/// The `.bib` an assessment follows, and what the last read did; `None` when it failed.
pub struct Bib {
    pub path: PathBuf,
    pub read: Option<(SystemTime, library::Synced)>,
}

/// The `.bib` of the assessment's own Spectrum project, when it has one.
pub fn project_bib(links: &[Link]) -> Option<PathBuf> {
    links
        .iter()
        .find(|l| {
            l.from_course.is_none()
                && !l.missing
                && (l.kind == "spectrum" || l.spectrum_id.is_some())
        })
        .map(|l| bagel_core::bibtex::choose_bib(&l.path))
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || "references.bib".into(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Emitted when the add sheet closes; `true` when something was added.
pub struct RefsClosed(pub bool);

impl AssessmentPage {
    pub(super) fn sync(&mut self, aid: i64, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        let mut read = Ok(());
        // one that can't be read is still followed, and doesn't hide the references already saved
        self.bib = project_bib(&self.links).map(|path| Bib {
            read: library::sync_project_bib(&conn, aid, &path)
                .map(|synced| (SystemTime::now(), synced))
                .map_err(|e| read = Err(e))
                .ok(),
            path,
        });
        self.refs = library::assessment_references(&conn, aid)?;
        read
    }

    /// "Sync now": reads the `.bib` again even if it looks unchanged.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let aid = self.a.as_ref().map_or(0, |a| a.id);
        let r = library::forget_bib_reads(&db(cx), aid);
        self.done(r, cx);
    }

    pub(super) fn open_refs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aid) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let bib = self.bib.as_ref().map(|b| b.path.clone());
        let sheet = cx.new(|cx| RefSheet::new(aid, bib, window, cx));
        let sub = cx.subscribe(&sheet, |this, _, e: &RefsClosed, cx| {
            this.ref_sheet = None;
            if e.0 {
                this.done(Ok(()), cx);
            }
            cx.notify();
        });
        self.ref_sheet = Some((sheet, sub));
        cx.notify();
    }

    pub(super) fn refs_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut p = ui::panel(t);
        if let Some(b) = &self.bib {
            let file = file_name(&b.path);
            let (icon, hue, title, detail) = match &b.read {
                Some((at, s)) => {
                    let what = if s.changed {
                        format!(
                            "{} added, {} matched, {} removed",
                            s.added, s.matched, s.removed
                        )
                    } else {
                        "nothing changed".to_owned()
                    };
                    (
                        "sync",
                        Hue::Emerald,
                        format!("Synced with {file}"),
                        format!("Read {} · {what}", ago(*at)),
                    )
                }
                None => (
                    "alert",
                    Hue::Amber,
                    format!("Couldn't read {file}"),
                    "These are the references saved before. Check the file, then sync again."
                        .to_owned(),
                ),
            };
            p = p.child(
                ui::row(t, false)
                    .child(ui::ui_icon(icon, 15., t.hue(hue).0))
                    .child(ui::title_detail(title, detail, t))
                    .child(
                        ui::ghost("sync-now", None, "Sync now", t)
                            .on_click(cx.listener(|this, _, _, cx| this.read_again(cx))),
                    ),
            );
        }
        let following = self.bib.is_some();
        let aid = self.a.as_ref().map_or(0, |a| a.id);
        for (it, u) in &self.refs {
            p = p.child(ref_row(it, u, following, aid, t, cx));
        }
        p.child(
            div()
                .id("add-ref")
                .map(|d| ui::press(d, "Add from Library or paste BibTeX", t))
                .cursor_pointer()
                .hover(|s| s.bg(t.subtle))
                .child(
                    ui::row(t, true)
                        .child(ui::ui_icon("plus", 15., t.faint))
                        .child(
                            div()
                                .text_color(t.faint)
                                .child("Add from Library or paste BibTeX"),
                        ),
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_refs(window, cx))),
        )
    }
}

fn ref_row(
    it: &Item,
    u: &Use,
    following: bool,
    aid: i64,
    t: &BagelTheme,
    cx: &mut Context<AssessmentPage>,
) -> Div {
    let id = u64::try_from(it.id).unwrap_or_default();
    let item_id = it.id;
    let unlink = ui::ghost(("unlink-ref", id), None, "Unlink", t).on_click(cx.listener(
        move |this, _, _, cx| {
            let r = crate::undo::record("Unlinked", cx, |c| {
                library::remove_use(c, item_id, Owner::Assessment(aid))
            });
            this.done(r, cx);
        },
    ));
    let removed = following && !u.in_bib;
    if removed {
        let (amber, fill) = t.hue(Hue::Amber);
        return ui::row(t, false)
            .child(
                div()
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .bg(fill)
                    .child(ui::ui_icon("alert", 14., amber)),
            )
            .child(ui::title_detail(
                it.title.clone(),
                format!(
                    "Removed from {} · kept in Library",
                    u.bib_file.as_deref().unwrap_or("the .bib")
                ),
                t,
            ))
            .child(unlink);
    }
    let detail = [u.cite_key.clone(), Some(it.kind.replace('_', " "))]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    ui::row(t, false)
        .child(ui::ui_icon("file", 15., t.faint))
        .child(
            div()
                .id(("open-ref", id))
                .map(|d| ui::press(d, it.title.clone(), t))
                .flex_grow(1.)
                .min_w_0()
                .cursor_pointer()
                .child(ui::title_detail(it.title.clone(), detail, t))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(Nav::Go(Route::Library(Some(item_id))));
                })),
        )
        // a use that came from the .bib would come back on the next read
        .when(!following || u.bib_file.is_none(), |r| r.child(unlink))
}

/// "Add from Library or paste BibTeX".
pub struct RefSheet {
    aid: i64,
    bib: Option<PathBuf>,
    items: Vec<Item>,
    search: Entity<InputState>,
    paste: Entity<TextareaState>,
    unsaved: Unsaved,
    /// Something went in although the rest of a paste didn't: the page has to reload on Cancel too.
    added: bool,
    problem: Option<Problem>,
    original: bool,
    _sub: Subscription,
}

impl EventEmitter<RefsClosed> for RefSheet {}

impl RefSheet {
    fn new(aid: i64, bib: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the Library"));
        let paste = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("@book{key, title = {...}, ...}"));
        let sub = cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify());
        let (items, problem) = match library::items(&db(cx)) {
            Ok(items) => (items, None),
            Err(e) => (Vec::new(), Some(e.into())),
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
            search,
            paste,
            unsaved: Unsaved::default(),
            added: false,
            problem,
            original: false,
            _sub: sub,
        }
    }

    /// Into the project's `.bib` when there is one, else a use kept in Bagel.
    fn add(&self, item_id: i64, cx: &Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        if let Some(bib) = &self.bib {
            return library::add_reference_to_project(&conn, item_id, self.aid, bib).map(|_| ());
        }
        let key = library::item(&conn, item_id)?
            .bibtex
            .and_then(|b| bagel_core::bibtex::parse(&b).into_iter().next())
            .map(|e| e.key);
        library::add_use(&conn, item_id, Owner::Assessment(self.aid), key.as_deref())
    }

    fn finish(&mut self, r: bagel_core::Result<()>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => cx.emit(RefsClosed(true)),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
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
        cx.emit(RefsClosed(self.added));
    }

    fn add_pasted(&mut self, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value().to_string();
        let r = library::paste_bibtex(&db(cx), &text).and_then(|p| {
            // one that can't go in doesn't hold back the rest
            let mut first = Ok(());
            for id in p.added.iter().chain(&p.already) {
                match self.add(*id, cx) {
                    Ok(()) => self.added = true,
                    Err(e) if first.is_ok() => first = Err(e),
                    Err(_) => {}
                }
            }
            first
        });
        self.finish(r, cx);
    }
}

impl Render for RefSheet {
    #[allow(clippy::too_many_lines)] // the sheet, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let q = self.search.read(cx).value().trim().to_lowercase();
        let rows: Vec<_> = self
            .items
            .iter()
            .filter(|i| {
                q.is_empty()
                    || i.title.to_lowercase().contains(&q)
                    || i.creators
                        .as_deref()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&q)
            })
            .take(30)
            .map(|i| {
                let id = i.id;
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
                    .when(!blocked, |r| {
                        r.child(
                            ui::button(
                                ("add", u64::try_from(id).unwrap_or_default()),
                                None,
                                "Add",
                                &t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let r = this.add(id, cx);
                                    this.finish(r, cx);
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
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                div()
                    .h(px(36.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex_grow(1.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Add a reference"),
                    )
                    .child(
                        ui::ghost("cancel-ref", None, "Cancel", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.close(w, cx))),
                    ),
            )
            .child(
                div()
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
                    .when_some(self.problem.as_ref(), |c, p| {
                        c.child(ui::error_box("ref-err", p, self.original, &t, toggle))
                    })
                    .when(!self.items.is_empty(), |c| {
                        c.child(Input::new(&self.search)).child(
                            ui::panel(&t)
                                .id("lib-items")
                                .max_h(px(190.))
                                .overflow_y_scroll()
                                .children(rows),
                        )
                    })
                    .when(self.items.is_empty(), |c| {
                        c.child(ui::muted("The Library is empty. Paste a BibTeX entry below to add the first reference.", &t))
                    })
                    .child(ui::label("Or paste BibTeX", &t))
                    .child(div().h(px(90.)).child(Textarea::new(&self.paste).h_full()))
                    .child(
                        div().flex().justify_end().child(
                            ui::button("add-pasted", Some("plus"), "Add pasted", &t)
                                .on_click(cx.listener(|this, _, _, cx| this.add_pasted(cx))),
                        ),
                    )
                    .children(self.unsaved.question(
                        &t,
                        Self::close,
                        |this, _, _| this.unsaved.keep(),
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
            .justify_center()
            .pt(px(40.))
            .px(px(16.))
            .child(ui::sheet_card("ref-card", window, cx).child(card))
    }
}
