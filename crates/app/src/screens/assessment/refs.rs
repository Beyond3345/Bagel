//! The References card (render 4). With a linked Spectrum project the list
//! follows the project's `.bib` (read on load, "Sync now" re-reads it); adding appends to that
//! file and the sheet says which one first. Without a project the list is kept in Bagel.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bagel_core::library::{self, Item, Use};
use bagel_core::links::{self, Link, Owner};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::AssessmentPage;
use super::ref_sheet::{RefSheet, RefsClosed};
use crate::screens::files::{ago, short_path};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// The `.bib` files an assessment follows, and what the last read did; `None` when it failed.
pub struct Bib {
    /// The first is the one an add goes to.
    paths: Vec<PathBuf>,
    /// The project they were chosen from.
    root: PathBuf,
    pub read: Option<(SystemTime, library::Synced)>,
}

/// The assessment's own Spectrum project, when it has one that is there.
fn project(links: &[Link]) -> Option<&Path> {
    own_projects(links)
        .find(|l| !l.missing)
        .map(|l| l.path.as_path())
}

/// Its own links to Spectrum projects, there or not.
fn own_projects(links: &[Link]) -> impl Iterator<Item = &Link> {
    links
        .iter()
        .filter(|l| l.from_course.is_none() && l.is_project())
}

/// The `.bib` a reference added to an assessment goes into, looked up now: the project may have moved
/// or loads another file since the page was read. `None` keeps it in Bagel.
pub(super) fn target(aid: i64, cx: &App) -> bagel_core::Result<Option<PathBuf>> {
    let links = links::links(&db(cx), Owner::Assessment(aid))?;
    if let Some(root) = project(&links) {
        return Ok(bagel_core::bibtex::project_bibs(root).into_iter().next());
    }
    match own_projects(&links).next() {
        None => Ok(None),
        Some(gone) => Err(bagel_core::Error::Rule(format!(
            "The project folder {} isn't there. Relink the project under Working files, or unlink it to keep the references in Bagel.",
            short_path(&gone.path)
        ))),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || "references.bib".into(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl AssessmentPage {
    pub(super) fn sync(&mut self, aid: i64, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        let mut read = Ok(());
        // choosing reads every source in the project, so not again after each click on the page
        let known = self.bib.take();
        // one that can't be read is still followed, and doesn't hide the references already saved
        self.bib = project(&self.links).map(|root| {
            let paths = known
                .filter(|b| b.root == root && b.paths.iter().all(|p| p.exists()))
                .map_or_else(|| bagel_core::bibtex::project_bibs(root), |b| b.paths);
            Bib {
                read: library::sync_project_bibs(&conn, aid, &paths)
                    .map(|synced| (SystemTime::now(), synced))
                    .map_err(|e| read = Err(e))
                    .ok(),
                root: root.to_path_buf(),
                paths,
            }
        });
        self.refs = library::assessment_references(&conn, aid)?;
        read
    }

    /// Back in this window, perhaps from Spectrum: what was written there shows at once.
    pub(super) fn window_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aid) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        if !window.is_window_active() || self.bib.is_none() {
            return;
        }
        self.bib = None;
        if let Err(e) = self.sync(aid, cx) {
            self.problem = Some(e.into());
        }
        cx.notify();
    }

    /// "Sync now": reads the `.bib` again even if it looks unchanged.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let aid = self.a.as_ref().map_or(0, |a| a.id);
        let r = library::forget_bib_reads(&db(cx), aid);
        self.bib = None;
        self.done(r, cx);
    }

    pub(super) fn open_refs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aid) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let sheet = cx.new(|cx| RefSheet::new(aid, window, cx));
        let sub = cx.subscribe(&sheet, |this, _, e: &RefsClosed, cx| {
            this.ref_sheet = None;
            if e.added {
                this.done(Ok(()), cx);
            }
            if !e.say.is_empty() {
                cx.emit(Nav::Say(e.say.clone()));
            }
            cx.notify();
        });
        self.ref_sheet = Some((sheet, sub));
        cx.notify();
    }

    pub(super) fn refs_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut p = ui::panel(t);
        if let Some(b) = &self.bib {
            let file = match b.paths.as_slice() {
                [one] => file_name(one),
                [one, two] => format!("{} and {}", file_name(one), file_name(two)),
                many => format!("{} reference files", many.len()),
            };
            let notes = b.read.as_ref().map_or_default(|(_, s)| s.notes.clone());
            let (icon, hue, title, detail) = match &b.read {
                Some((_, s)) if s.missing && b.paths.len() == 1 => (
                    "info",
                    Hue::Blue,
                    format!("No {file} yet"),
                    "The first reference you add makes it.".to_owned(),
                ),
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
            p = p.children(notes.into_iter().map(|note| {
                ui::row(t, false)
                    .child(ui::ui_icon("alert", 15., t.hue(Hue::Amber).0))
                    .child(ui::muted(note, t).flex_1())
            }));
        }
        // also while its folder isn't found: what is in its file then stays listed as it was
        let following = own_projects(&self.links).next().is_some();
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
