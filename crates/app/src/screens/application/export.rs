//! The export sheet (render 9): the format, the style (Bagel's plain one or a style folder of
//! yours), the folder, and a count of what will be written. Export, then open the folder in
//! Spectrum. The style is copied once; later exports rewrite only the data file.

use std::path::PathBuf;

use bagel_core::cv::{self, Export, Format};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, Window, div, hsla, px,
};

use crate::screens::cv::Closed;
use crate::screens::files::{open_in_spectrum, short_path};
use crate::shell::{Nav, db};
use crate::theme::Hue;
use crate::ui::{self, Problem};

pub struct ExportSheet {
    id: i64,
    format: Format,
    style: Option<PathBuf>,
    folder: Option<PathBuf>,
    /// "3 records · 6 skills · 3 languages", or why nothing can be exported yet.
    counts: Result<String, Problem>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for ExportSheet {}
impl EventEmitter<Nav> for ExportSheet {}

/// A folder name from a title: `faculty-of-engineering-scholarship-2027`.
fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

impl ExportSheet {
    pub fn new(id: i64, folder: Option<PathBuf>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let conn = db(cx);
        let today = chrono::Local::now().date_naive();
        let counts = cv::document(&conn, Some(id), today)
            .map(|d| {
                let (records, skills, languages) = d.counts();
                format!("{records} records · {skills} skills · {languages} languages")
            })
            .map_err(Problem::from);
        // a new folder goes beside Spectrum's projects, named after the application
        let folder = folder.or_else(|| {
            let title = cv::application(&conn, id).ok()?.title;
            let docs = PathBuf::from(std::env::var_os("HOME")?).join("Documents");
            let spectrum = docs.join("Spectrum");
            Some(if spectrum.is_dir() { spectrum } else { docs }.join(slug(&title)))
        });
        let format = match &folder {
            Some(f) if f.join(cv::DATA_TYPST).exists() && !f.join(cv::DATA_LATEX).exists() => {
                Format::Typst
            }
            _ => Format::Latex,
        };
        Self {
            id,
            format,
            style: None,
            folder,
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
                } else {
                    this.folder = Some(path);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let e = Export {
            folder: &folder,
            format: self.format,
            style: self.style.as_deref(),
            application: Some(self.id),
            today: chrono::Local::now().date_naive(),
        };
        match cv::export(&db(cx), &e) {
            Ok(data) => {
                let me = cx.entity();
                let say: crate::screens::files::Say = std::rc::Rc::new(move |text, cx| {
                    me.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
                });
                open_in_spectrum(folder, say, cx);
                cx.emit(Nav::Say(format!("Wrote {}.", short_path(&data)).into()));
                cx.emit(Closed(true));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for ExportSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let data = self.format.data_file();
        let first = self.folder.as_ref().is_none_or(|f| !f.join(data).exists());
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
                        || "A Spectrum template folder that reads the data file".to_owned(),
                        short_path,
                    ),
                )
                .border_b_0()
                .child(
                    ui::button("st-choose", Some("folder"), "Choose folder", &t)
                        .on_click(cx.listener(|_, _, w, cx| Self::pick(true, w, cx))),
                ),
            );
        let counts = match &self.counts {
            Ok(c) => c.clone(),
            Err(p) => p.plain.to_string(),
        };
        let can = self.counts.is_ok() && self.folder.is_some();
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
            .child(ui::label("Style", &t))
            .child(styles)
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
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(ui::ui_icon("info", 13., t.faint))
                    .child(ui::muted(
                        if first {
                            format!(
                                "The style is copied once and is yours to edit. Only {data} is rewritten when you export again. The folder holds the CV, the cover letter, and letter and CV: compile the one you need."
                            )
                        } else {
                            format!("This folder was exported before: only {data} is rewritten. Your edits in Spectrum stay.")
                        },
                        &t,
                    )),
            )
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
                    .child(
                        div()
                            .flex_grow(1.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Export to Spectrum"),
                    )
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
        div()
            .id("export-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .justify_center()
            .p(px(16.))
            .child(
                div()
                    .id("export-card")
                    .occlude()
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn slug() {
        assert_eq!(
            super::slug("Faculty of Engineering Scholarship, 2027"),
            "faculty-of-engineering-scholarship-2027"
        );
    }
}
