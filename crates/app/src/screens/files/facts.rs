//! What a link row shows that has to be read from disk: names, icons, file times. A linked folder can
//! hold thousands of entries, so it is walked off the UI thread when its row first shows and again
//! once the numbers are old, never on every redraw.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bagel_core::links::{self, FileTime, Freshness, Link};
use gpui_kit::{App, AppContext as _, Context, EntityId, Global};

use super::link_name;
use crate::shell::db;
use crate::theme::Hue;
use crate::ui::Problem;

const CODE: &[&str] = &[
    "py", "ipynb", "r", "m", "jl", "c", "cpp", "h", "rs", "js", "ts", "java", "go", "sh",
];
const CAD: &[&str] = &[
    "dwg", "dxf", "step", "stp", "iges", "igs", "stl", "f3d", "sldprt", "sldasm", "3dm", "skp",
    "ifc", "rvt", "fcstd",
];
const SHEET: &[&str] = &["xlsx", "xls", "xlsm", "csv", "tsv", "ods", "numbers"];

/// The colour of a file with the plain file icon, by its extension.
fn file_hue(p: &Path) -> Hue {
    let ext = p.extension().unwrap_or_default().to_string_lossy();
    match ext.to_lowercase().as_str() {
        "pdf" => Hue::Red,
        "doc" | "docx" | "pages" | "odt" | "rtf" | "md" | "markdown" | "txt" => Hue::Blue,
        "tex" | "typ" | "cls" | "sty" => Hue::Olive,
        "bib" | "ris" => Hue::Green,
        "ppt" | "pptx" | "key" | "odp" => Hue::Orange,
        "png" | "jpg" | "jpeg" | "heic" | "gif" | "webp" | "tif" | "tiff" | "svg" => Hue::Magenta,
        _ => Hue::Grey,
    }
}

/// Code, CAD and spreadsheets have an icon of their own; a folder of them shows it too.
fn ext_class(p: &Path) -> Option<(&'static str, Hue)> {
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    let e = ext.as_str();
    if CODE.contains(&e) {
        Some(("code", Hue::Cyan))
    } else if CAD.contains(&e) {
        Some(("cube", Hue::Purple))
    } else if SHEET.contains(&e) {
        Some(("table", Hue::Emerald))
    } else {
        None
    }
}

/// The icon for a link: Spectrum's mark, or by what the file is (code, CAD, spreadsheet). A folder
/// takes the class of its first recognised file at the top level, so a Python folder shows code.
pub fn glyph(kind: &str, path: &Path) -> (&'static str, Hue) {
    if kind == "spectrum" {
        return ("spectrum", Hue::Orange);
    }
    if kind == links::WEB {
        return ("link", Hue::Blue);
    }
    if kind == "file" {
        return ext_class(path).unwrap_or_else(|| ("file", file_hue(path)));
    }
    // ponytail: top level only, first 200 entries; a deep walk is not worth it for an icon
    std::fs::read_dir(path)
        .ok()
        .and_then(|d| d.flatten().take(200).find_map(|e| ext_class(&e.path())))
        .unwrap_or(("folder", Hue::Grey))
}

/// How long the numbers count as fresh; older ones stay on screen while they are read again.
const FRESH: Duration = Duration::from_secs(30);

pub(super) struct Fact {
    path: PathBuf,
    pub name: String,
    pub glyph: (&'static str, Hue),
    pub fresh: Freshness,
    /// Removing the link can take its file to the Trash.
    pub takes: bool,
}

#[derive(Default)]
struct Facts {
    /// The page they were read for; another page starts afresh.
    page: Option<EntityId>,
    known: HashMap<i64, Fact>,
    /// When each link was last asked for.
    asked: HashMap<i64, Instant>,
    /// The link whose removal is being asked about.
    asking: Option<i64>,
    /// Why the last relink or removal failed, shown under its row.
    failed: Option<(i64, Problem)>,
    /// Its original message shows instead of the plain one.
    original: bool,
}

impl Global for Facts {}

/// Reads the links whose numbers are missing or old in the background, then redraws `V`.
pub(super) fn read<V: 'static>(list: &[Link], cx: &mut Context<V>) {
    let (now, page) = (Instant::now(), cx.entity_id());
    let facts = cx.default_global::<Facts>();
    if facts.page != Some(page) {
        *facts = Facts {
            page: Some(page),
            ..Facts::default()
        };
    }
    let old: Vec<Link> = list
        .iter()
        .filter(|l| {
            facts
                .asked
                .get(&l.id)
                .is_none_or(|at| now.duration_since(*at) > FRESH)
        })
        .cloned()
        .collect();
    if old.is_empty() {
        return;
    }
    facts.asked.extend(old.iter().map(|l| (l.id, now)));
    // read once for the whole list, compared off the UI thread; unknown means only unlinked
    let uses = bagel_core::files::uses(&db(cx)).ok();
    let task = cx.background_spawn(async move {
        old.into_iter()
            .map(|l| {
                let fresh = if l.kind == links::WEB || l.missing {
                    Freshness::default()
                } else if l.kind == "file" {
                    let at = std::fs::metadata(&l.path).and_then(|m| m.modified()).ok();
                    Freshness {
                        newest: at.map(|modified| FileTime {
                            path: l.path.clone(),
                            modified,
                        }),
                        ..Freshness::default()
                    }
                } else {
                    links::freshness(&l.path)
                };
                let fact = Fact {
                    takes: uses.as_ref().is_some_and(|u| u.takes(&l)),
                    name: link_name(&l),
                    glyph: glyph(&l.kind, &l.path),
                    path: l.path,
                    fresh,
                };
                (l.id, fact)
            })
            .collect::<Vec<_>>()
    });
    cx.spawn(async move |this, cx| {
        let read = task.await;
        this.update(cx, |_, cx| {
            let facts = cx.default_global::<Facts>();
            if facts.page == Some(page) {
                facts.known.extend(read);
            }
            cx.notify();
        })
        .ok();
    })
    .detach();
}

/// What is known about a link, unless it has been pointed elsewhere since.
pub(super) fn of<'a>(l: &Link, cx: &'a App) -> Option<&'a Fact> {
    let fact = cx.try_global::<Facts>()?.known.get(&l.id)?;
    (fact.path == l.path).then_some(fact)
}

/// Everything is read again: a link was added, renamed, relinked or removed.
pub(super) fn clear(cx: &mut App) {
    cx.default_global::<Facts>().asked.clear();
}

pub(super) fn ask(id: i64, cx: &mut App) {
    let f = cx.default_global::<Facts>();
    f.asking = Some(id);
    f.failed = None;
}

pub(super) fn forget_question(cx: &mut App) {
    cx.default_global::<Facts>().asking = None;
}

pub(super) fn asking(id: i64, cx: &App) -> bool {
    cx.try_global::<Facts>()
        .is_some_and(|f| f.asking == Some(id))
}

/// A relink or removal is done, or failed.
pub(super) fn answered(id: i64, e: Option<bagel_core::Error>, cx: &mut App) {
    let f = cx.default_global::<Facts>();
    f.asking = None;
    f.failed = e.map(|e| (id, e.into()));
    f.original = false;
    clear(cx);
}

/// The link's problem, and whether to show its original message.
pub(super) fn problem(id: i64, cx: &App) -> Option<(&Problem, bool)> {
    let f = cx.try_global::<Facts>()?;
    let (failed, p) = f.failed.as_ref()?;
    (*failed == id).then_some((p, f.original))
}

pub(super) fn toggle_original(cx: &mut App) {
    let f = cx.default_global::<Facts>();
    f.original = !f.original;
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_type_has_its_colour() {
        let of = |n: &str| glyph("file", Path::new(n));
        assert_eq!(of("a.PDF"), ("file", Hue::Red));
        assert_eq!(of("a.csv"), ("table", Hue::Emerald));
        assert_eq!(of("a.py"), ("code", Hue::Cyan));
        assert_eq!(of("noext"), ("file", Hue::Grey));
    }
}
