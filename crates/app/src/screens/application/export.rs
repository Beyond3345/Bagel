//! The export sheet (render 9): the format, the style (Bagel's plain one or a style folder of
//! yours), the folder, and a count of what will be written. Export, then open the folder in
//! Spectrum. The style is copied once; later exports rewrite only the data file.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use bagel_core::cv::{self, Export, Format, Printing};
use bagel_core::rusqlite::Connection;
use bagel_core::settings;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _,
    Window, div, hsla, px,
};

use crate::form;
use crate::screens::cv::{Closed, count, joined};
use crate::screens::files::{Say, open_in_spectrum, short_path};
use crate::shell::{Nav, db};
use crate::theme::Hue;
use crate::ui::{self, Problem};

#[allow(clippy::struct_excessive_bools)] // independent switches of one sheet
pub struct ExportSheet {
    /// So that Escape reaches the sheet, which has no field.
    focus: FocusHandle,
    /// `None` exports the full CV.
    id: Option<i64>,
    format: Format,
    style: Option<PathBuf>,
    folder: Option<PathBuf>,
    /// The folder is a new one inside the folder that was picked, which holds other files.
    inside: bool,
    print: Printing,
    /// The application has letters, so there are people to print.
    referees: bool,
    /// An application with no record ticked.
    no_records: bool,
    /// Letters and symbols of the CV that the plain LaTeX style can't print.
    missing: String,
    /// "3 records · 6 skills · 3 languages", or why nothing can be exported yet.
    counts: Result<String, Problem>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for ExportSheet {}

/// Where the full CV was last exported to, on this computer.
const FULL_CV: &str = "ui.cv_folder";

/// Set when the full CV prints Chinese dates.
const CHINESE: &str = "cv.chinese";

/// The application's folder, or a new one beside Spectrum's projects.
fn folder(id: Option<i64>, conn: &Connection) -> Option<PathBuf> {
    if id.is_none()
        && let Ok(Some(f)) = settings::get(conn, FULL_CV)
        && Path::new(&f).is_dir()
    {
        return Some(f.into());
    }
    let one_drive = std::env::var_os("OneDrive").filter(|_| cfg!(windows));
    let parent = parent(&std::env::home_dir()?, one_drive.map(PathBuf::from));
    cv::suggest_folder(conn, id, &parent).ok()
}

/// Spectrum's folder of projects, else the documents. Spectrum keeps its folder in the home folder
/// when the documents are in iCloud or `OneDrive`.
fn parent(home: &Path, one_drive: Option<PathBuf>) -> PathBuf {
    let docs = home.join("Documents");
    let synced = one_drive.map(|d| d.join("Documents"));
    let places = || synced.iter().chain([&docs]);
    places()
        .map(|d| d.join("Spectrum"))
        .chain([home.join("Spectrum")])
        .find(|d| d.is_dir())
        .or_else(|| places().find(|d| d.is_dir()).cloned())
        .unwrap_or_else(|| docs.clone())
}

impl ExportSheet {
    pub fn new(id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let conn = db(cx);
        let today = chrono::Local::now().date_naive();
        let app = id.and_then(|id| cv::application(&conn, id).ok());
        let print = app.map_or_else(
            || Printing {
                chinese: settings::get(&conn, CHINESE).is_ok_and(|v| v.is_some()),
                referees: false,
            },
            |a| a.print,
        );
        let letters = id.and_then(|id| cv::application_letters(&conn, id).ok());
        let referees = letters.is_some_and(|l| !l.is_empty());
        let document = cv::document(&conn, id, today, print);
        let missing = document
            .as_ref()
            .map_or_else(|_| String::new(), cv::missing_letters);
        let no_records = id.is_some() && document.as_ref().is_ok_and(|d| d.counts().0 == 0);
        let counts = document
            .map(|d| {
                let (records, skills, languages) = d.counts();
                joined([
                    Some(count(records, "record")),
                    Some(count(skills, "skill")),
                    Some(count(languages, "language")),
                ])
            })
            .map_err(Problem::from);
        let folder = folder(id, &conn);
        let format = match &folder {
            Some(f) if f.join(cv::DATA_TYPST).exists() && !f.join(cv::DATA_LATEX).exists() => {
                Format::Typst
            }
            _ => Format::Latex,
        };
        Self {
            focus,
            id,
            format,
            style: None,
            folder,
            inside: false,
            missing,
            no_records,
            print,
            referees,
            counts,
            problem: None,
            original: false,
        }
    }

    fn pick(style: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                if style {
                    this.style = Some(path);
                    this.problem = None;
                } else {
                    match cv::new_folder(&db(cx), this.id, &path) {
                        Ok(folder) => {
                            this.inside = folder != path;
                            this.folder = Some(folder);
                            this.problem = None;
                        }
                        Err(e) => this.problem = Some(e.into()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Keeps what to print for the next export too.
    fn set_print(&mut self, print: Printing, cx: &mut Context<Self>) {
        let conn = db(cx);
        let kept = match self.id {
            Some(id) => cv::set_printing(&conn, id, print),
            None => settings::set(&conn, CHINESE, print.chinese.then_some("1")),
        };
        match kept {
            Ok(()) => self.print = print,
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let e = Export {
            folder: &folder,
            format: self.format,
            style: self.style.as_deref(),
            application: self.id,
            today: chrono::Local::now().date_naive(),
            print: self.print,
        };
        match cv::export(&db(cx), &e) {
            Ok(_) => {
                if self.id.is_none() {
                    let path = folder.to_string_lossy();
                    if let Err(e) = settings::set(&db(cx), FULL_CV, Some(&path)) {
                        tracing::warn!(%e, "the full CV's folder was not remembered");
                    }
                }
                cx.emit(Closed(true));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl ExportSheet {
    /// After the export: says what was written and opens the folder in Spectrum. The page does
    /// this, not the sheet: the sheet is gone by the time Spectrum may fail to start.
    pub fn say_and_open<V: EventEmitter<Nav>>(sheet: &Entity<Self>, cx: &mut Context<V>) {
        let me = sheet.read(cx);
        let Some(folder) = me.folder.clone() else {
            return;
        };
        let data = folder.join(me.format.data_file());
        let kept = match cv::own_photo(&db(cx), &folder) {
            Ok(Some(p)) => {
                format!(
                    " The folder's own {p} was kept. Delete it and export again to get the new one."
                )
            }
            _ => String::new(),
        };
        cx.emit(Nav::Say(
            format!("Wrote {}.{kept}", short_path(&data)).into(),
        ));
        let page = cx.entity();
        let say: Say = Rc::new(move |text, cx| {
            let text = format!("The export is written, but Spectrum didn't open. {text}");
            page.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
        });
        open_in_spectrum(folder, say, cx);
    }
}

impl Render for ExportSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let toggle = {
            let me = me.clone();
            move |_: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        let me2 = me.clone();
        let (green, _) = t.hue(Hue::Emerald);
        let data = self.format.data_file();
        let first = self.folder.as_ref().is_none_or(|f| !f.join(data).exists());
        let holds = if self.id.is_some() {
            "The folder holds the CV, the cover letter, and letter and CV: compile the one you need."
        } else {
            "Every record, skill and language is included. Compile cv."
        };
        let (k, fill) = t.hue(Hue::Grey);
        let style_row = |on: bool, glyph: &str, title: String, detail: String| {
            ui::row(&t, false)
                .when(on, |r| r.bg(t.subtle))
                .child(
                    div()
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .bg(fill)
                        .child(ui::ui_icon(glyph, 14., k)),
                )
                .child(ui::title_detail(title, detail, &t))
        };
        let format_word = match self.format {
            Format::Latex => "LaTeX",
            Format::Typst => "Typst",
        };
        let styles = ui::panel(&t)
            .child(
                div()
                    .id("st-built-in")
                    .map(|d| ui::choice(d, self.style.is_none(), "Plain one-column", &t))
                    .cursor_pointer()
                    .child(style_row(
                        self.style.is_none(),
                        "file",
                        "Plain one-column".into(),
                        format!("Built in · {format_word} · CV, cover letter, and letter and CV"),
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.style = None;
                        cx.notify();
                    })),
            )
            .child(
                style_row(
                    self.style.is_some(),
                    "folder",
                    self.style.as_ref().and_then(|s| s.file_name()).map_or_else(
                        || "Your style folder".to_owned(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    self.style.as_deref().map_or_else(
                        || format!("A folder of yours whose files read {data}"),
                        short_path,
                    ),
                )
                .border_b_0()
                .child(
                    ui::button("st-choose", Some("folder"), "Choose folder", &t)
                        .on_click(cx.listener(|_, _, w, cx| Self::pick(true, w, cx))),
                ),
            );
        let own_style = ui::panel(&t).child(
            style_row(
                true,
                "folder",
                "The folder's own".into(),
                "Copied there by an earlier export".into(),
            )
            .border_b_0()
            .child(
                ui::button("st-again", None, "Start again in a new folder", &t).on_click(
                    cx.listener(|this, _, _, cx| {
                        let Some(folder) = &this.folder else { return };
                        match cv::folder_beside(&db(cx), this.id, folder) {
                            Ok(new) => {
                                this.folder = Some(new);
                                this.inside = false;
                                this.problem = None;
                            }
                            Err(e) => this.problem = Some(e.into()),
                        }
                        cx.notify();
                    }),
                ),
            ),
        );
        let counts = match &self.counts {
            Ok(c) => c.clone(),
            Err(p) => p.plain.to_string(),
        };
        let can = self.counts.is_ok() && self.folder.is_some();
        let note = |text: String| {
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(ui::ui_icon("info", 13., t.faint))
                .child(ui::muted(text, &t).min_w_0())
        };
        let body = div()
            .id("export-body")
            .flex_shrink(1.)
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
                    .gap(px(8.))
                    .child(div().flex_grow(1.).child(ui::label("Format", &t)))
                    .child(ui::seg(
                        "ex-format",
                        &["LaTeX", "Typst"],
                        usize::from(self.format == Format::Typst),
                        &t,
                        move |i, _, cx| {
                            me.update(cx, |this, cx| {
                                this.format = if i == 1 { Format::Typst } else { Format::Latex };
                                cx.notify();
                            });
                        },
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).child(ui::label("Dates and letter wording", &t)))
                    .child(ui::seg(
                        "ex-language",
                        &["English", "Chinese"],
                        usize::from(self.print.chinese),
                        &t,
                        move |i, _, cx| {
                            me2.update(cx, |this, cx| {
                                let print = Printing { chinese: i == 1, ..this.print };
                                this.set_print(print, cx);
                            });
                        },
                    )),
            )
            .when(self.referees, |d| {
                let on = self.print.referees;
                d.child(
                    div()
                        .id("ex-referees")
                        .map(|d| ui::check(d, on, "Print the referees", &t))
                        .min_h(px(28.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .child(ui::ui_icon(if on { "boxc" } else { "box" }, 15., if on { green } else { t.faint }))
                        .child("Print the people of this application's letters as referees")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let print = Printing { referees: !this.print.referees, ..this.print };
                            this.set_print(print, cx);
                        })),
                )
            })
            .child(ui::label("Style", &t))
            .child(if first { styles } else { own_style })
            .child(ui::label("Folder", &t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::ui_icon("folder", 15., t.faint))
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .child(self.folder.as_deref().map_or_else(|| "Choose a folder".to_owned(), short_path)),
                    )
                    .child(
                        ui::ghost("ex-folder", None, "Change", &t)
                            .on_click(cx.listener(|_, _, w, cx| Self::pick(false, w, cx))),
                    ),
            )
            .when(self.inside, |d| {
                d.child(note("The folder you chose holds other files, so the export gets a new folder inside it.".into()))
            })
            .child(note(if first {
                format!(
                    "The style is copied once and is yours to edit. Only {data} is rewritten when you export again, and the photo while it is still Bagel's copy. {holds}"
                )
            } else {
                format!("This folder was exported before: only {data} is rewritten, and the photo while it is still Bagel's copy. Your edits in Spectrum stay.")
            }))
            .when(self.no_records, |d| {
                d.child(note("No record is ticked for this application, so the CV has only your profile, skills and languages.".into()))
            })
            .when(self.format == Format::Latex && self.style.is_none() && !self.missing.is_empty(), |d| {
                let letters: Vec<String> = self.missing.chars().map(String::from).collect();
                d.child(note(format!(
                    "The plain LaTeX style can't print these, and would leave them out: {}. Choose Typst, which prints them.",
                    letters.join(" ")
                )))
            })
            .when_some(self.problem.as_ref(), |d, p| d.child(ui::error_box("ex-err", p, self.original, &t, toggle)));
        let card = ui::panel(&t)
            .w(px(520.))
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
                    .child(div().flex_grow(1.).font_weight(FontWeight::SEMIBOLD).child(
                        if self.id.is_some() {
                            "Export to Spectrum"
                        } else {
                            "Export full CV to Spectrum"
                        },
                    ))
                    .child(
                        ui::ghost("ex-cancel", None, "Cancel", &t)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed(false)))),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(ui::muted(counts, &t).flex_grow(1.).truncate())
                    .when(can, |d| {
                        d.child(
                            ui::button("ex-go", Some("spectrum"), "Export and open", &t)
                                .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                        )
                    }),
            );
        let escape = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.emit(Closed(false));
        form::on_escape(div(), escape, cx)
            .track_focus(&self.focus)
            .id("export-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("export-card", window, cx)
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_go_beside_spectrums_projects() {
        let home = std::env::temp_dir().join(format!("bagel-home-{}", std::process::id()));
        let (docs, cloud) = (home.join("Documents"), home.join("OneDrive"));
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(cloud.join("Documents")).unwrap();
        assert_eq!(parent(&home, None), docs);
        let synced = cloud.join("Documents");
        assert_eq!(parent(&home, Some(cloud.clone())), synced);
        std::fs::create_dir(home.join("Spectrum")).unwrap();
        assert_eq!(parent(&home, None), home.join("Spectrum"));
        std::fs::create_dir(docs.join("Spectrum")).unwrap();
        assert_eq!(parent(&home, None), docs.join("Spectrum"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
