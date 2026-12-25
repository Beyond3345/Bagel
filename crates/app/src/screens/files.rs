//! Working files: any linked folder or file (a Spectrum project, notes, a Word report, a Python or
//! CAD folder), drawn as one row with its nickname, tags, freshness, Open, Edit, reveal, and
//! "not found" with Relink. Shared by Assessment, Course and Today.

mod facts;
pub mod sheet;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use bagel_core::links::{self, FileTime, Link, Owner};
use bagel_core::spectrum;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _,
    IntoElement as _, ParentElement as _, PathPromptOptions, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use crate::shell::{Nav, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;
use facts::Fact;
use sheet::{LinkSheet, SheetClosed};

/// Reloads the owning screen after a relink, rename or removal, or shows why it failed by the link.
type Refresh = Rc<dyn Fn(i64, bagel_core::Result<()>, &mut App)>;
/// Puts a message in the status bar.
pub type Say = Rc<dyn Fn(String, &mut App)>;
/// Opens the naming step for a link.
type EditLink = Rc<dyn Fn(&Link, &mut Window, &mut App)>;

/// "40 min ago", "yesterday", "23 Oct".
pub fn ago(t: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(t)
        .map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "yesterday".into(),
        _ => chrono::DateTime::<chrono::Local>::from(t)
            .format("%-d %b")
            .to_string(),
    }
}

/// The nickname, else the folder or file name.
fn plain_name(l: &Link) -> String {
    l.label.clone().unwrap_or_else(|| {
        l.path.file_name().map_or_else(
            || l.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    })
}

/// The name a row shows: the nickname, else Spectrum's project name, else the folder or file.
pub fn link_name(l: &Link) -> String {
    if l.label.is_some() || (l.kind != "spectrum" && l.kind != "notes") {
        return plain_name(l);
    }
    registry()
        .into_iter()
        .find(|p| l.spectrum_id.as_deref() == Some(p.id.as_str()) || p.path == l.path)
        .map_or_else(|| plain_name(l), |p| p.name)
}

const CODE: &[&str] = &[
    "py", "ipynb", "r", "m", "jl", "c", "cpp", "h", "rs", "js", "ts", "java", "go", "sh",
];
const CAD: &[&str] = &[
    "dwg", "dxf", "step", "stp", "iges", "igs", "stl", "f3d", "sldprt", "sldasm", "3dm", "skp",
    "ifc", "rvt", "fcstd",
];
const SHEET: &[&str] = &["xlsx", "xls", "xlsm", "csv", "tsv", "ods", "numbers"];

fn ext_class(p: &Path) -> Option<(&'static str, Hue)> {
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    let e = ext.as_str();
    if CODE.contains(&e) {
        Some(("code", Hue::Blue))
    } else if CAD.contains(&e) {
        Some(("cube", Hue::Purple))
    } else if SHEET.contains(&e) {
        Some(("table", Hue::Green))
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
    if kind == "file" {
        return ext_class(path).unwrap_or(("file", Hue::Grey));
    }
    // ponytail: top level only, first 200 entries; a deep walk is not worth it for an icon
    std::fs::read_dir(path)
        .ok()
        .and_then(|d| d.flatten().take(200).find_map(|e| ext_class(&e.path())))
        .unwrap_or(("folder", Hue::Grey))
}

/// Spectrum's project list, or empty when Spectrum is not installed or its format is unknown.
pub fn registry() -> Vec<spectrum::Project> {
    spectrum::data_dir()
        .map(|d| d.join("registry.json"))
        .and_then(|f| spectrum::read_registry(&f).ok())
        .map_or_default(|r| r.projects)
}

/// `~/Documents/x` for a path under the home folder.
pub fn short_path(p: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if p.starts_with(&home) => {
            format!("~/{}", p.strip_prefix(&home).unwrap_or(p).display())
        }
        _ => p.display().to_string(),
    }
}

/// The detail line: what it is and how fresh, e.g. "Spectrum project · main.tex edited 40 min ago · PDF built 38 min ago".
fn detail(l: &Link, fact: Option<&Fact>) -> String {
    let what = match (l.kind.as_str(), &l.from_course) {
        ("notes", Some(code)) => format!("Course notes, linked from {code}"),
        (_, Some(code)) => format!("Linked from {code}"),
        ("spectrum", _) => "Spectrum project".into(),
        ("notes", _) => "Course notes".into(),
        ("folder", _) => "Linked folder".into(),
        _ => "Linked file".into(),
    };
    let Some(fact) = fact.filter(|_| l.kind != "file") else {
        return what;
    };
    let f = &fact.fresh;
    let name = |t: &FileTime| {
        t.path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned())
    };
    let mut parts = vec![what];
    match (&f.source, &f.newest) {
        (Some(s), _) => parts.push(format!("{} edited {}", name(s), ago(s.modified))),
        (None, Some(n)) => parts.push(format!("{} {}", name(n), ago(n.modified))),
        _ => parts.push("empty".into()),
    }
    if let Some(p) = &f.pdf {
        parts.push(format!("PDF built {}", ago(p.modified)));
    }
    parts.join(" · ")
}

/// Opens a folder in Spectrum on a background thread; a failure reaches the status bar via `say`.
pub fn open_in_spectrum(path: PathBuf, say: Say, cx: &mut App) {
    let task = cx
        .background_executor()
        .spawn(async move { spectrum::open_folder(&path) });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            cx.update(|cx| say(e.to_string(), cx));
        }
    })
    .detach();
}

/// What a row needs from its screen.
struct Row<'a> {
    fact: Option<&'a Fact>,
    /// Remove was clicked on this one: asking what to do with its file.
    asking: bool,
    refresh: Refresh,
    say: Say,
    edit: EditLink,
}

/// One working-file row.
fn link_row(l: &Link, row: Row, t: &BagelTheme) -> Div {
    let Row {
        fact,
        asking,
        refresh,
        say,
        edit,
    } = row;
    let id = u64::try_from(l.id).unwrap_or_default();
    let path = l.path.clone();
    let name = fact.map_or_else(|| plain_name(l), |f| f.name.clone());
    let (glyph, hue) = fact.map_or(("folder", Hue::Grey), |f| f.glyph);
    let (k, fill) = t.hue(hue);
    let mark = div()
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .bg(fill)
        .child(ui::ui_icon(glyph, 14., k));
    let row = ui::row(t, false).child(mark);
    if l.missing {
        let (red, _) = t.hue(Hue::Red);
        let what = if l.kind == "file" {
            "File not found"
        } else {
            "Folder not found"
        };
        return row
            .child(
                ui::title_detail(
                    name,
                    format!(
                        "{what}: {}. Relink it to where it is now.",
                        short_path(&path)
                    ),
                    t,
                )
                .text_color(red),
            )
            .child(relink_button(id, l, t, refresh.clone()))
            .child(remove_button(id, l, false, t, refresh));
    }
    let row = row.child(name_and_detail(l, name, detail(l, fact), t));
    let spectrumish = l.kind == "spectrum" || (l.kind == "notes" && l.spectrum_id.is_some());
    let open: gpui_kit::AnyElement = if spectrumish {
        let p = path.clone();
        ui::button(("open", id), None, "Open in Spectrum", t)
            .on_click(move |_, _, cx| open_in_spectrum(p.clone(), say.clone(), cx))
            .into_any_element()
    } else {
        let p = path.clone();
        ui::ghost(("open", id), None, "Open", t)
            .on_click(move |_, _, cx| cx.open_with_system(&p))
            .into_any_element()
    };
    let owned = l.from_course.is_none();
    let this = l.clone();
    let main = row
        .child(open)
        .when(owned, |r| {
            r.child(
                ui::ghost(("edit", id), Some("pen"), "", t)
                    .px(px(0.))
                    .on_click(move |_, window, cx| edit(&this, window, cx)),
            )
        })
        .child(
            ui::ghost(("reveal", id), Some("folder"), "", t)
                .px(px(0.))
                .on_click(move |_, _, cx| cx.reveal_path(&path)),
        )
        .child(remove_button(
            id,
            l,
            fact.is_some_and(|f| f.takes),
            t,
            refresh.clone(),
        ));
    if asking {
        div()
            .child(main.border_b_0())
            .child(ask_row(id, l.id, t, refresh))
    } else {
        main
    }
}

/// "Also move the file to the Trash?", under the row it is about.
fn ask_row(id: u64, link_id: i64, t: &BagelTheme, refresh: Refresh) -> Div {
    let trash = refresh.clone();
    ui::row(t, false)
        .flex_wrap()
        .pt(px(0.))
        .child(
            div()
                .flex_grow(1.)
                .child(ui::muted("Move the file to the Trash too?", t)),
        )
        .child(
            ui::ghost(("unlink-cancel", id), None, "Cancel", t).on_click(|_, _, cx| {
                facts::forget_question(cx);
                cx.refresh_windows();
            }),
        )
        .child(
            ui::button(("unlink-only", id), None, "Unlink only", t).on_click(move |_, _, cx| {
                let r = bagel_core::files::remove_link(&db(cx), link_id, false);
                refresh(link_id, r, cx);
            }),
        )
        .child(
            ui::button(("unlink-trash", id), None, "Move to Trash", t).on_click(move |_, _, cx| {
                let r = bagel_core::files::remove_link(&db(cx), link_id, true);
                trash(link_id, r, cx);
            }),
        )
}

fn relink_button(id: u64, l: &Link, t: &BagelTheme, refresh: Refresh) -> gpui_kit::Stateful<Div> {
    let (link_id, is_file) = (l.id, l.kind == "file");
    ui::button(("relink", id), None, "Relink", t).on_click(move |_, _, cx| {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: is_file,
            directories: !is_file,
            multiple: false,
            prompt: Some("Relink".into()),
        });
        let refresh = refresh.clone();
        cx.spawn(async move |cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            let Some(p) = p.into_iter().next() else {
                return;
            };
            cx.update(|cx| {
                let r = links::relink(&db(cx), link_id, &p);
                refresh(link_id, r, cx);
            });
        })
        .detach();
    })
}

/// The name with its tag chips beside it, so the detail line keeps the row's full width.
fn name_and_detail(l: &Link, name: String, detail: String, t: &BagelTheme) -> Div {
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .truncate()
                .min_w_0()
                .child(name),
        )
        .children(l.tags.iter().take(3).map(|tag| {
            ui::tag(tag.clone(), None, t)
                .max_w(px(90.))
                .text_size(px(11.))
        }));
    div()
        .flex_grow(1.)
        .min_w_0()
        .flex()
        .flex_col()
        .child(title)
        .child(ui::muted(detail, t).truncate())
}

/// Unlinks at once, or first asks about a file only this link uses in an organised course folder
/// (`takes`). Anything else on disk is never touched. A course link shown on an assessment is
/// removed on the course.
fn remove_button(id: u64, l: &Link, takes: bool, t: &BagelTheme, refresh: Refresh) -> Div {
    let link_id = l.id;
    div().flex_none().when(l.from_course.is_none(), |d| {
        let label = if takes { "Remove" } else { "Unlink" };
        d.child(
            ui::ghost(("unlink", id), None, label, t).on_click(move |_, _, cx| {
                if takes {
                    facts::ask(link_id, cx);
                    return cx.refresh_windows();
                }
                let r = bagel_core::files::remove_link(&db(cx), link_id, false);
                refresh(link_id, r, cx);
            }),
        )
    })
}

/// The last row of a working-files card: "+ Link a Spectrum project, folder or file".
pub fn add_row(text: &'static str, t: &BagelTheme) -> gpui_kit::Stateful<Div> {
    div()
        .id(SharedString::from(text))
        .cursor_pointer()
        .hover(|s| s.bg(t.subtle))
        .child(
            ui::row(t, true)
                .child(ui::ui_icon("plus", 15., t.faint))
                .child(div().text_color(t.faint).child(text)),
        )
}

/// A screen that lists working files and hosts the link sheet (Assessment, Course).
pub trait HasFiles: EventEmitter<Nav> + Sized + 'static {
    /// Who new links belong to and the name the sheet matches projects against.
    fn owner(&self) -> Option<(Owner, String)>;
    fn sheet(&mut self) -> &mut Option<(Entity<LinkSheet>, Subscription)>;
    /// Reload after a link changed.
    fn reload(&mut self, cx: &mut Context<Self>);
}

/// Opens the link sheet over the screen: a new link, or the naming step for `editing`.
pub fn open_sheet<V: HasFiles>(
    v: &mut V,
    editing: Option<&Link>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    open_tagged(v, editing, None, window, cx);
}

/// `open_sheet`, with a tag every new link gets.
pub fn open_tagged<V: HasFiles>(
    v: &mut V,
    editing: Option<&Link>,
    tag: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let Some((owner, title)) = v.owner() else {
        return;
    };
    let sheet = cx.new(|cx| {
        let s = LinkSheet::new(owner, &title, window, cx).tagged(tag);
        match editing {
            Some(l) => s.editing(l, window, cx),
            None => s,
        }
    });
    let sub = cx.subscribe(&sheet, |this: &mut V, _, e: &SheetClosed, cx| {
        *this.sheet() = None;
        if e.0 {
            facts::clear(cx);
            this.reload(cx);
        }
        cx.notify();
    });
    *v.sheet() = Some((sheet, sub));
    cx.notify();
}

/// The working-files card: one row per link, then the add row.
pub fn card<V: HasFiles>(
    list: &[Link],
    add: &'static str,
    t: &BagelTheme,
    cx: &mut Context<V>,
) -> Div {
    card_tagged(list, add, None, t, cx)
}

/// `card`, where the add row's new links get `tag`.
pub fn card_tagged<V: HasFiles>(
    list: &[Link],
    add: &'static str,
    tag: Option<&'static str>,
    t: &BagelTheme,
    cx: &mut Context<V>,
) -> Div {
    let me = cx.entity();
    let refresh: Refresh = {
        let me = me.clone();
        Rc::new(move |id, r, cx| {
            facts::answered(id, r.err(), cx);
            me.update(cx, HasFiles::reload);
        })
    };
    let say: Say = {
        let me = me.clone();
        Rc::new(move |text, cx| me.update(cx, |_, cx| cx.emit(Nav::Say(text.into()))))
    };
    let edit: EditLink = Rc::new(move |l, window, cx| {
        me.update(cx, |this, cx| open_sheet(this, Some(l), window, cx));
    });
    facts::read(list, cx);
    let mut p = ui::panel(t);
    for l in list {
        let row = Row {
            fact: facts::of(l, cx),
            asking: facts::asking(l.id, cx),
            refresh: refresh.clone(),
            say: say.clone(),
            edit: edit.clone(),
        };
        p = p
            .child(link_row(l, row, t))
            .when_some(facts::problem(l.id, cx), |p, (e, original)| {
                p.child(div().p(px(8.)).child(ui::error_box(
                    "link-err",
                    e,
                    original,
                    t,
                    |_, cx| facts::toggle_original(cx),
                )))
            });
    }
    p.child(
        add_row(add, t).on_click(cx.listener(move |this, _, window, cx| {
            open_tagged(this, None, tag, window, cx);
        })),
    )
}
