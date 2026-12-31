//! The course page's Lectures and Tutorials tabs, and its Course guide and Course notes slots
//! (owner request, 10 December 2026). A tab shows the files in the organised subfolder of that
//! name and in every folder or file linked with its tag; a slot shows the links with its tag.

use std::path::PathBuf;
use std::time::SystemTime;

use bagel_core::links::{self, Link};
use bagel_core::rusqlite::Connection;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::CoursePage;
use crate::screens::files::{self, ago, short_path};
use crate::theme::BagelTheme;
use crate::ui;

/// The most files one folder lists.
const SHOWN: usize = 200;

/// One folder (or linked file) on a tab and the files in it, newest first.
pub struct Shelf {
    pub path: PathBuf,
    pub files: Vec<(PathBuf, SystemTime)>,
}

/// Whether an organised subfolder's name means this tab.
fn means(tag: &str, name: &str) -> bool {
    let n = name.to_lowercase();
    if tag == links::LECTURES {
        n.contains("lect") || n.contains("講義") || n.contains("讲义")
    } else {
        n.contains("tut") || n.contains("習題") || n.contains("习题")
    }
}

/// The tab's folders: the organised subfolder, then everything linked with the tag.
fn folders(conn: &Connection, course_id: i64, linked: &[Link], tag: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(Some(dir)) = bagel_core::files::course_dir(conn, course_id) {
        let subs = bagel_core::files::subfolders(conn).unwrap_or_default();
        dirs.extend(subs.iter().filter(|s| means(tag, s)).map(|s| dir.join(s)));
    }
    dirs.extend(
        linked
            .iter()
            .filter(|l| !l.missing && l.tags.iter().any(|t| t == tag))
            .map(|l| l.path.clone()),
    );
    dirs.dedup();
    dirs
}

/// What is in them. Every folder is walked, so not on the UI thread.
fn read(dirs: Vec<PathBuf>) -> Vec<Shelf> {
    dirs.into_iter()
        .filter(|p| p.exists())
        .map(|path| {
            let mut files: Vec<_> = if path.is_file() {
                std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .map_or_default(|m| vec![(path.clone(), m)])
            } else {
                links::walk(&path)
                    .into_iter()
                    .filter(|(p, _)| {
                        !p.file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with(['.', '~']))
                    })
                    .collect()
            };
            files.sort_by_key(|f| std::cmp::Reverse(f.1));
            Shelf { path, files }
        })
        .collect()
}

impl CoursePage {
    /// Lectures or Tutorials: each folder with its files, then a row to link another.
    pub(super) fn shelf_tab(
        &self,
        tag: &'static str,
        word: &'static str,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let shelves = if tag == links::LECTURES {
            &self.lectures
        } else {
            &self.tutorials
        };
        let add: &'static str = if tag == links::LECTURES {
            "Link a lectures folder or file"
        } else {
            "Link a tutorials folder or file"
        };
        let mut col = div().flex().flex_col().gap(px(10.));
        if self.reading.is_none() && shelves.is_empty() {
            col = col.child(ui::muted(
                format!(
                    "No {word} yet. Link the folder where you keep them; Bagel lists what is in it, newest first."
                ),
                t,
            ));
        }
        let root = bagel_core::files::root(&crate::shell::db(cx))
            .ok()
            .flatten()
            .or_else(|| {
                bagel_core::settings::get(&crate::shell::db(cx), bagel_core::settings::BASE_FOLDER)
                    .ok()
                    .flatten()
                    .map(PathBuf::from)
            });
        for (si, shelf) in shelves.iter().enumerate() {
            let shown = root
                .as_ref()
                .and_then(|r| shelf.path.strip_prefix(r).ok())
                .map_or_else(|| short_path(&shelf.path), |p| p.display().to_string());
            let open = shelf.path.clone();
            let head = ui::row(t, shelf.files.is_empty())
                .child(ui::ui_icon("folder", 15., t.faint))
                .child(
                    div()
                        .flex_grow(1.)
                        .min_w_0()
                        .truncate()
                        .child(ui::muted(shown, t)),
                )
                .child(
                    ui::ghost(("open-shelf", si), Some("ext"), "Open", t)
                        .on_click(move |_, _, cx| cx.open_with_system(&open)),
                );
            let n = shelf.files.len();
            let mut p = ui::panel(t).child(head);
            for (fi, (path, modified)) in shelf.files.iter().take(SHOWN).enumerate() {
                let open = path.clone();
                let name = path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned());
                let inside = path
                    .parent()
                    .and_then(|d| d.strip_prefix(&shelf.path).ok())
                    .map(|d| d.display().to_string())
                    .filter(|d| !d.is_empty());
                let (glyph, hue) = files::glyph("file", path);
                let (k, _) = t.hue(hue);
                p = p.child(
                    div()
                        .id(("shelf-file", si * 10_000 + fi))
                        .map(|d| ui::press(d, name.clone(), t))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.subtle))
                        .child(
                            ui::row(t, fi + 1 == n)
                                .child(ui::ui_icon(glyph, 14., k))
                                .child(div().flex_grow(1.).min_w_0().truncate().child(name))
                                .when_some(inside, |r, d| r.child(ui::muted(d, t)))
                                .child(ui::muted(ago(*modified), t)),
                        )
                        .on_click(move |_, _, cx| cx.open_with_system(&open)),
                );
            }
            if n > SHOWN {
                p = p.child(ui::row(t, true).child(ui::muted(
                    format!("The newest {SHOWN} of {n} files are listed. Open the folder to see the rest."),
                    t,
                )));
            }
            col = col.child(p);
        }
        let tagged: Vec<Link> = self
            .links
            .iter()
            .filter(|l| l.tags.iter().any(|x| x == tag))
            .cloned()
            .collect();
        col.child(files::card_tagged(&tagged, add, Some(tag), t, cx))
    }

    /// The Course guide and Course notes slots above the tabs.
    pub(super) fn slots(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let slot = |tag: &'static str,
                    title: &'static str,
                    add: &'static str,
                    hint: &'static str,
                    cx: &mut Context<Self>| {
            let list: Vec<Link> = self
                .links
                .iter()
                .filter(|l| l.tags.iter().any(|x| x == tag))
                .cloned()
                .collect();
            div()
                .flex_1()
                // room for a name beside its buttons; two that don't fit are stacked
                .min_w(px(340.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .items_baseline()
                        .child(ui::label(title, t))
                        .when(list.is_empty(), |d| d.child(ui::muted(hint, t))),
                )
                .child(files::card_tagged(&list, add, Some(tag), t, cx))
        };
        div()
            .flex()
            .flex_wrap()
            .gap(px(14.))
            .child(slot(
                links::GUIDE,
                "Course guide",
                "Link the course guide",
                "the outline or handbook page",
                cx,
            ))
            .child(slot(
                links::NOTES,
                "Course notes",
                "Link your notes",
                "a Spectrum project, a folder or a file",
                cx,
            ))
    }
}

impl CoursePage {
    /// Reads both tabs' folders in the background; what was read before shows until then.
    pub(super) fn read_shelves(&mut self, id: i64, cx: &mut Context<Self>) {
        let conn = crate::shell::db(cx);
        let [lectures, tutorials] =
            [links::LECTURES, links::TUTORIALS].map(|tag| folders(&conn, id, &self.links, tag));
        let work = cx.background_spawn(async move { (read(lectures), read(tutorials)) });
        // a read still going on for the page as it was is dropped
        self.reading = Some(cx.spawn(async move |this, cx| {
            let shelves = work.await;
            this.update(cx, |this, cx| {
                (this.lectures, this.tutorials) = shelves;
                this.reading = None;
                cx.notify();
            })
            .ok();
        }));
    }
}

/// The course's links, for the Notes tab: everything without a place of its own.
pub fn loose(list: &[Link]) -> Vec<Link> {
    list.iter()
        .filter(|l| !l.tags.iter().any(|t| links::PLACES.contains(&t.as_str())))
        .cloned()
        .collect()
}
