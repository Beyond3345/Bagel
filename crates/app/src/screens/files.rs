//! Working files: any linked folder or file (a Spectrum project, notes, a Word report, a Python or
//! CAD folder), drawn as one row with its nickname, tags, freshness, Open, Edit, reveal, and
//! "not found" with Relink. Shared by Assessment, Course and Today.

mod facts;
mod open;
mod place;
pub mod sheet;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use bagel_core::links::{self, FileTime, Link, Owner};
use bagel_core::spectrum;
use chrono::NaiveDateTime;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};

use crate::shell::{Nav, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;
use facts::Fact;
pub use facts::glyph;
pub use open::{open_path, say_on, show_path};
pub use place::place_then;
use sheet::{LinkSheet, SheetClosed};

/// Reloads the owning screen after a relink, rename or removal, or shows why it failed by the link.
type Refresh = Rc<dyn Fn(i64, bagel_core::Result<()>, &mut App)>;
/// Puts a message in the status bar.
pub type Say = Rc<dyn Fn(String, &mut App)>;
/// Opens the naming step for a link.
type EditLink = Rc<dyn Fn(&Link, &mut Window, &mut App)>;

/// "40 min ago", "5 h ago", "yesterday", "23 Oct", and the year when it isn't this one.
pub fn ago(t: SystemTime) -> String {
    let local = |t| chrono::DateTime::<chrono::Local>::from(t).naive_local();
    ago_at(local(t), local(SystemTime::now()))
}

fn ago_at(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let past = (now - t).num_seconds();
    match past {
        ..60 => "just now".into(),
        60..3600 => format!("{} min ago", past / 60),
        3600..43_200 => format!("{} h ago", past / 3600),
        _ => match (now.date() - t.date()).num_days() {
            0 => format!("{} h ago", past / 3600),
            1 => "yesterday".into(),
            _ => super::day_month(t.date()),
        },
    }
}

/// The nickname, else the folder or file name.
fn plain_name(l: &Link) -> String {
    l.label.clone().unwrap_or_else(|| place_name(&l.path))
}

/// The folder or file name; a web address without what every one starts with.
fn place_name(p: &Path) -> String {
    let whole = p.display().to_string();
    match whole.split_once("://").filter(|_| links::is_web(&whole)) {
        Some((_, page)) => page.trim_start_matches("www.").trim_end_matches('/').into(),
        None => (p.file_name()).map_or(whole, |n| n.to_string_lossy().into_owned()),
    }
}

/// Opens a file or folder with its app, a web page in the browser.
pub fn open(path: &Path, cx: &App) {
    match path.to_str().filter(|p| links::is_web(p)) {
        Some(url) => cx.open_url(url),
        None => cx.open_with_system(path),
    }
}

/// The name a row shows: the nickname, else Spectrum's project name, else the folder or file.
pub fn link_name(l: &Link) -> String {
    let listed = l.label.is_none() && (l.kind == "spectrum" || l.kind == "notes");
    name_among(l, &if listed { registry() } else { Vec::new() })
}

/// `link_name` with Spectrum's list already read.
pub fn name_among(l: &Link, projects: &[spectrum::Project]) -> String {
    if l.label.is_some() || (l.kind != "spectrum" && l.kind != "notes") {
        return plain_name(l);
    }
    projects
        .iter()
        .find(|p| p.path == l.path)
        .or_else(|| (projects.iter()).find(|p| l.spectrum_id.as_ref() == Some(&p.id)))
        .map_or_else(|| plain_name(l), |p| p.name.clone())
}

/// Spectrum's project list, or empty when Spectrum is not installed or its format is unknown.
pub fn registry() -> Vec<spectrum::Project> {
    read_registry().and_then(Result::ok).unwrap_or_default()
}

/// The same list, or why it can't be read; `None` without Spectrum.
pub fn read_registry() -> Option<bagel_core::Result<Vec<spectrum::Project>>> {
    let file = spectrum::data_dir()?.join("registry.json");
    let list = || spectrum::read_registry(&file).map(|r| r.projects);
    file.is_file().then(list)
}

/// Points links at where Spectrum has moved their projects; before a page reads its links.
pub fn follow_projects(cx: &App) {
    if let Err(e) = links::follow_projects(&db(cx), &registry()) {
        tracing::error!(original = e.original(), "projects weren't looked up");
    }
}

/// `~/Documents/x` for a path under the home folder.
pub fn short_path(p: &Path) -> String {
    std::env::home_dir()
        .and_then(|home| Some(Path::new("~").join(p.strip_prefix(home).ok()?)))
        .map_or_else(|| p.display().to_string(), |p| p.display().to_string())
}

/// The detail line: what it is and how fresh, e.g. "Spectrum project · main.tex edited 40 min ago · PDF built 38 min ago".
fn detail(l: &Link, fact: Option<&Fact>) -> String {
    let what = match (l.kind.as_str(), &l.from_course) {
        ("notes", Some(code)) => format!("Course notes, linked from {code}"),
        (_, Some(code)) => format!("Linked from {code}"),
        ("spectrum", _) => "Spectrum project".into(),
        ("notes", _) => "Course notes".into(),
        ("folder", _) => "Linked folder".into(),
        (links::WEB, _) if l.label.is_some() => format!("Web page · {}", place_name(&l.path)),
        (links::WEB, _) => "Web page".into(),
        _ => "Linked file".into(),
    };
    let Some(fact) = fact.filter(|_| l.kind != links::WEB) else {
        return what;
    };
    let f = &fact.fresh;
    if l.kind == "file" {
        let at = f.newest.as_ref().map(|n| ago(n.modified));
        return at.map_or(what.clone(), |at| format!("{what} · changed {at}"));
    }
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
    /// Shown in its place on the course page (Course guide, Lectures…): the places' tags go unsaid.
    placed: bool,
    refresh: Refresh,
    say: Say,
    edit: EditLink,
}

/// One working-file row.
fn link_row(l: &Link, row: Row, t: &BagelTheme) -> Div {
    let Row {
        fact,
        asking,
        placed,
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
    let row = row.child(name_and_detail(l, name, detail(l, fact), placed, t));
    let (link_id, say_gone) = (l.id, say.clone());
    let (gone, shown) = (refresh.clone(), refresh.clone());
    let spectrumish = l.kind == "spectrum" || (l.kind == "notes" && l.spectrum_id.is_some());
    let open: gpui_kit::AnyElement = if spectrumish {
        let p = path.clone();
        ui::button(("open", id), None, "Open in Spectrum", t)
            .on_click(move |_, _, cx| open_in_spectrum(p.clone(), say.clone(), cx))
            .into_any_element()
    } else {
        let p = path.clone();
        ui::ghost(("open", id), None, "Open", t)
            .on_click(move |_, _, cx| {
                if p.to_str().is_some_and(links::is_web) {
                    return self::open(&p, cx);
                }
                // gone: the row then says so, with Relink
                if !open_path(&p, |text, cx| say(text, cx), cx) {
                    gone(link_id, Ok(()), cx);
                }
            })
            .into_any_element()
    };
    let owned = l.from_course.is_none();
    let this = l.clone();
    let main = row
        .child(open)
        .when(owned, |r| {
            r.child(
                ui::icon_ghost(("edit", id), "pen", "Edit", t)
                    .px(px(0.))
                    .on_click(move |_, window, cx| edit(&this, window, cx)),
            )
        })
        .when(l.kind != links::WEB, |r| {
            r.child(
                ui::icon_ghost(("reveal", id), "folder", "Show in its folder", t)
                    .px(px(0.))
                    .on_click(move |_, _, cx| {
                        if !show_path(&path, |text, cx| say_gone(text, cx), cx) {
                            shown(link_id, Ok(()), cx);
                        }
                    }),
            )
        })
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

fn unlink(id: i64, with_file: bool, cx: &mut gpui_kit::App) -> bagel_core::Result<()> {
    crate::undo::record("Link removed", cx, |c| {
        bagel_core::files::remove_link(c, id, with_file)
    })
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
                let r = unlink(link_id, false, cx);
                refresh(link_id, r, cx);
            }),
        )
        .child(
            ui::button(("unlink-trash", id), None, "Move to Trash", t).on_click(move |_, _, cx| {
                let r = unlink(link_id, true, cx);
                trash(link_id, r, cx);
            }),
        )
}

fn relink_button(id: u64, l: &Link, t: &BagelTheme, refresh: Refresh) -> gpui_kit::Stateful<Div> {
    let (link_id, is_file) = (l.id, l.kind == "file");
    ui::button(("relink", id), None, "Relink", t).on_click(move |_, window, cx| {
        let refresh = refresh.clone();
        crate::pick::one(is_file, "Relink", window, cx, move |p, window, cx| {
            let r = links::relink(&db(cx), link_id, &p);
            refresh(link_id, r, cx);
            // the page may have been left and opened again meanwhile
            crate::root::reload(window, cx);
        });
    })
}

/// The name with its tag chips beside it, so the detail line keeps the row's full width.
fn name_and_detail(l: &Link, name: String, detail: String, placed: bool, t: &BagelTheme) -> Div {
    let tags = (l.tags.iter()).filter(|tag| !placed || !links::PLACES.contains(&tag.as_str()));
    let title = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .min_w_0()
        .child(ui::whole(
            ui::file_name(&name)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .id(("link-name", u64::try_from(l.id).unwrap_or_default())),
            name,
        ))
        .children(
            tags.take(3)
                .map(|tag| ui::dot_tag(tag, t).max_w(px(90.)).text_size(px(11.))),
        );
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
                let r = unlink(link_id, false, cx);
                refresh(link_id, r, cx);
            }),
        )
    })
}

/// The last row of a working-files card: "+ Link a Spectrum project, folder, file or web page".
pub fn add_row(text: &'static str, t: &BagelTheme) -> gpui_kit::Stateful<Div> {
    div()
        .id(SharedString::from(text))
        .map(|d| ui::press(d, text, t))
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
    /// Whether the open sheet holds something unsaved; then it asks about it.
    fn sheet_asks(&mut self, cx: &mut Context<Self>) -> bool {
        let sheet = self.sheet().as_ref().map(|(s, _)| s.clone());
        sheet.is_some_and(|s| s.update(cx, LinkSheet::asks))
    }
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
            placed: tag.is_some(),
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

#[cfg(test)]
mod tests {
    use super::ago_at;

    #[test]
    fn a_web_page_is_named_by_its_address() {
        let name = |p: &str| super::place_name(std::path::Path::new(p));
        assert_eq!(name("https://www.example.edu/aa100/"), "example.edu/aa100");
        assert_eq!(name("/home/a/Lab 1.pdf"), "Lab 1.pdf");
    }

    #[test]
    fn ages_go_by_the_calendar() {
        let at = |s: &str| s.parse().unwrap();
        let now = at("2020-10-23T10:00:00");
        for (t, words) in [
            ("2020-10-23T09:59:30", "just now"),
            ("2020-10-23T09:20:00", "40 min ago"),
            ("2020-10-22T23:00:00", "11 h ago"),
            ("2020-10-22T09:00:00", "yesterday"),
            // within 48 hours, but two days ago
            ("2020-10-21T12:00:00", "21 Oct 2020"),
        ] {
            assert_eq!(ago_at(at(t), now), words, "{t}");
        }
    }
}
