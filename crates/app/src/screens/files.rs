//! Working files: any linked folder or file (a Spectrum project, notes, a Word report, a Python or
//! CAD folder), drawn as one row with its nickname, tags, freshness, Open, Edit, reveal, and
//! "not found" with Relink. Shared by Assessment, Course and Today.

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
use sheet::{LinkSheet, SheetClosed};

/// Reloads the owning screen after a relink, rename or removal.
pub type Refresh = Rc<dyn Fn(&mut App)>;
/// Puts a message in the status bar.
pub type Say = Rc<dyn Fn(String, &mut App)>;
/// Opens the naming step for a link.
pub type EditLink = Rc<dyn Fn(&Link, &mut Window, &mut App)>;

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

/// The name a row shows: the nickname, else Spectrum's project name, else the folder or file.
pub fn link_name(l: &Link) -> String {
    if let Some(label) = &l.label {
        return label.clone();
    }
    let file_name = l.path.file_name().map_or_else(
        || l.path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    if l.kind != "spectrum" && l.kind != "notes" {
        return file_name;
    }
    registry()
        .into_iter()
        .find(|p| l.spectrum_id.as_deref() == Some(p.id.as_str()) || p.path == l.path)
        .map_or(file_name, |p| p.name)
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
fn detail(l: &Link) -> String {
    let what = match (l.kind.as_str(), &l.from_course) {
        ("notes", Some(code)) => format!("Course notes, linked from {code}"),
        (_, Some(code)) => format!("Linked from {code}"),
        ("spectrum", _) => "Spectrum project".into(),
        ("notes", _) => "Course notes".into(),
        ("folder", _) => "Linked folder".into(),
        _ => "Linked file".into(),
    };
    if l.kind == "file" {
        return what;
    }
    let f = links::freshness(&l.path);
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

/// One working-file row. `refresh` reloads the owning screen after a relink or removal; `say` puts
/// a message in the status bar.
pub fn link_row(
    l: &Link,
    last: bool,
    t: &BagelTheme,
    refresh: Refresh,
    say: Say,
    edit: EditLink,
    takes: bool,
) -> Div {
    let id = u64::try_from(l.id).unwrap_or_default();
    let (path, link_id) = (l.path.clone(), l.id);
    let spectrumish = l.kind == "spectrum" || (l.kind == "notes" && l.spectrum_id.is_some());
    let (glyph, hue) = glyph(&l.kind, &path);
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
    let mut row = ui::row(t, last).child(mark);
    if l.missing {
        let (red, _) = t.hue(Hue::Red);
        let what = if l.kind == "file" {
            "File not found"
        } else {
            "Folder not found"
        };
        let relink = refresh.clone();
        let is_file = l.kind == "file";
        return row
            .child(
                ui::title_detail(
                    link_name(l),
                    format!(
                        "{what}: {}. Relink it to where it is now.",
                        short_path(&path)
                    ),
                    t,
                )
                .text_color(red),
            )
            .child(
                ui::button(("relink", id), None, "Relink", t).on_click(move |_, _, cx| {
                    let paths = cx.prompt_for_paths(PathPromptOptions {
                        files: is_file,
                        directories: !is_file,
                        multiple: false,
                        prompt: Some("Relink".into()),
                    });
                    let relink = relink.clone();
                    // a restore or encrypting meanwhile closes this data; the link's id means
                    // nothing in the data opened after it
                    let conn = Rc::downgrade(&db(cx));
                    cx.spawn(async move |cx| {
                        let Ok(Ok(Some(p))) = paths.await else { return };
                        let Some(p) = p.into_iter().next() else {
                            return;
                        };
                        cx.update(|cx| {
                            let Some(conn) = conn.upgrade() else { return };
                            let _ = links::relink(&conn, link_id, &p);
                            relink(cx);
                        });
                    })
                    .detach();
                }),
            )
            .child(remove_button(
                id,
                link_id,
                l.from_course.is_some(),
                takes,
                t,
                refresh,
            ));
    }
    row = row.child(name_and_detail(l, t));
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
    let reveal = path.clone();
    let owned = l.from_course.is_none();
    let this = l.clone();
    row.child(open)
        .when(owned, |r| {
            r.child(
                div()
                    .id(("edit", id))
                    .cursor_pointer()
                    .child(ui::ui_icon("pen", 15., t.faint))
                    .on_click(move |_, window, cx| edit(&this, window, cx)),
            )
        })
        .child(
            div()
                .id(("reveal", id))
                .cursor_pointer()
                .child(ui::ui_icon("folder", 15., t.faint))
                .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
        )
        .child(remove_button(
            id,
            link_id,
            l.from_course.is_some(),
            takes,
            t,
            refresh,
        ))
}

/// The name with its tag chips beside it, so the detail line keeps the row's full width.
fn name_and_detail(l: &Link, t: &BagelTheme) -> Div {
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
                .child(link_name(l)),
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
        .child(ui::muted(detail(l), t).truncate())
}

/// Unlinks. A file inside an organised course folder goes to the Trash with it (the button says so);
/// anything else on disk is never touched. A course link shown on an assessment is removed on the course.
fn remove_button(
    id: u64,
    link_id: i64,
    inherited: bool,
    takes: bool,
    t: &BagelTheme,
    refresh: Refresh,
) -> Div {
    div().when(!inherited, |d| {
        let label = if takes { "Move to Trash" } else { "Unlink" };
        d.child(
            ui::ghost(("unlink", id), None, label, t).on_click(move |_, _, cx| {
                let _ = bagel_core::files::remove_link(&db(cx), link_id);
                refresh(cx);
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
        Rc::new(move |cx| me.update(cx, HasFiles::reload))
    };
    let say: Say = {
        let me = me.clone();
        Rc::new(move |text, cx| me.update(cx, |_, cx| cx.emit(Nav::Say(text.into()))))
    };
    let edit: EditLink = Rc::new(move |l, window, cx| {
        me.update(cx, |this, cx| open_sheet(this, Some(l), window, cx));
    });
    let mut p = ui::panel(t);
    let conn = db(cx);
    for l in list {
        p = p.child(link_row(
            l,
            false,
            t,
            refresh.clone(),
            say.clone(),
            edit.clone(),
            bagel_core::files::link_takes_file(&conn, l),
        ));
    }
    p.child(
        add_row(add, t).on_click(cx.listener(move |this, _, window, cx| {
            open_tagged(this, None, tag, window, cx);
        })),
    )
}
