//! Import a CV you already have: choose a .docx, .txt or .md file, see what it becomes, then add
//! it. Headings become sections and bullets become a record's lines.

use std::path::PathBuf;

use bagel_core::cv::{self, Imported};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _, Window, div, hsla, px,
};

use super::Closed;
use crate::screens::files::short_path;
use crate::shell::{Nav, db};
use crate::ui::{self, Problem};

pub struct ImportSheet {
    file: Option<PathBuf>,
    parsed: Vec<Imported>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for ImportSheet {}
impl EventEmitter<Nav> for ImportSheet {}

impl ImportSheet {
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            file: None,
            parsed: Vec::new(),
            problem: None,
            original: false,
        }
    }

    fn choose(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Read".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = paths.await else {
                return;
            };
            let Some(file) = files.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                match cv::parse_file(&file) {
                    Ok(parsed) => {
                        this.parsed = parsed;
                        this.problem = None;
                    }
                    Err(e) => {
                        this.parsed.clear();
                        this.problem = Some(e.into());
                    }
                }
                this.file = Some(file);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        match cv::add_imported(&db(cx), &self.parsed) {
            Ok(r) => {
                cx.emit(Nav::Say(
                    format!(
                        "Imported {} records into {} new sections.",
                        r.records, r.sections
                    )
                    .into(),
                ));
                cx.emit(Closed(true));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for ImportSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let records: usize = self.parsed.iter().map(|s| s.records.len()).sum();
        let mut preview = div().flex().flex_col().gap(px(8.));
        for (i, s) in self.parsed.iter().enumerate() {
            let mut p = ui::panel(&t);
            let n = s.records.len();
            for (j, r) in s.records.iter().enumerate().take(6) {
                let lines = match r.lines.len() {
                    0 => String::new(),
                    1 => "1 line".into(),
                    k => format!("{k} lines"),
                };
                p = p.child(
                    ui::row(&t, j + 1 == n.min(6))
                        .py(px(6.))
                        .child(
                            div()
                                .flex_grow(1.)
                                .min_w_0()
                                .truncate()
                                .child(r.title.clone()),
                        )
                        .child(ui::muted(lines, &t).flex_none()),
                );
            }
            if n > 6 {
                p = p.child(
                    ui::row(&t, true)
                        .py(px(6.))
                        .child(ui::muted(format!("and {} more", n - 6), &t)),
                );
            }
            preview = preview
                .child(ui::label(format!("{} · {n}", s.title), &t).id(("imp-sec", i)))
                .child(p);
        }
        let body = div()
            .id("import-body")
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
                    .child(ui::ui_icon("file", 15., t.faint))
                    .child(
                        ui::muted(
                            self.file.as_deref().map_or_else(|| "No file chosen".to_owned(), short_path),
                            &t,
                        )
                        .flex_grow(1.)
                        .truncate(),
                    )
                    .child(
                        ui::button("imp-choose", Some("folder"), "Choose file", &t)
                            .on_click(cx.listener(|_, _, w, cx| Self::choose(w, cx))),
                    ),
            )
            .when_some(self.problem.as_ref(), |d, p| d.child(ui::error_box("imp-err", p, self.original, &t, toggle)))
            .when(self.file.is_none(), |d| {
                d.child(ui::muted(
                    "Choose a .docx, .txt or .md CV. Headings become sections, other lines become \
                     records, and bullets become a record's lines. Nothing is added until you say so.",
                    &t,
                ))
            })
            .when(self.file.is_some() && self.parsed.is_empty() && self.problem.is_none(), |d| {
                d.child(ui::muted("Nothing to import was found in that file.", &t))
            })
            .child(preview);
        let card = ui::panel(&t)
            .w(px(540.))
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
                    .child(div().flex_grow(1.).font_weight(FontWeight::SEMIBOLD).child("Import a CV file"))
                    .child(ui::ghost("imp-cancel", None, "Cancel", &t).on_click(cx.listener(|_, _, _, cx| cx.emit(Closed(false))))),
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
                    .child(
                        ui::muted(
                            format!(
                                "{} sections · {records} records · a section with the same name is reused",
                                self.parsed.len()
                            ),
                            &t,
                        )
                        .flex_grow(1.)
                        .truncate(),
                    )
                    .when(records > 0, |d| {
                        d.child(ui::button("imp-add", Some("plus"), "Add to CV", &t).on_click(cx.listener(|this, _, _, cx| this.add(cx))))
                    }),
            );
        div()
            .id("import-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .justify_center()
            .p(px(16.))
            .child(
                div()
                    .id("import-card")
                    .occlude()
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}
