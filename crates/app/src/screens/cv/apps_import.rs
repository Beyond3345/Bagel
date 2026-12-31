//! Import applications from a `bagel-applications.txt`: choose the file, see what each one adds
//! and what couldn't be read, then add the ticked ones.

use std::path::PathBuf;

use bagel_core::cv::{self, ApplicationSeen, ApplicationsFile};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _,
    Window, div, hsla, px,
};

use super::{Closed, count, joined, status_tag};
use crate::form;
use crate::screens::files::short_path;
use crate::shell::{Nav, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem};

pub struct AppsSheet {
    /// So that Escape reaches the sheet, which has no field.
    focus: FocusHandle,
    path: Option<PathBuf>,
    file: ApplicationsFile,
    /// For each application of `file`: what adding it does, and whether to.
    seen: Vec<ApplicationSeen>,
    on: Vec<bool>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for AppsSheet {}
impl EventEmitter<Nav> for AppsSheet {}

/// Whether adding it changes anything.
fn useful(s: &ApplicationSeen) -> bool {
    !s.known || !s.news.is_empty()
}

impl AppsSheet {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            focus,
            path: None,
            file: ApplicationsFile::default(),
            seen: Vec::new(),
            on: Vec::new(),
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
            let Some(path) = files.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                let read = cv::read_applications(&path)
                    .and_then(|f| cv::preview_applications(&db(cx), &f).map(|seen| (f, seen)));
                (this.file, this.seen, this.problem) = match read {
                    Ok((file, seen)) => (file, seen, None),
                    Err(e) => (ApplicationsFile::default(), Vec::new(), Some(e.into())),
                };
                this.on = this.seen.iter().map(useful).collect();
                this.path = Some(path);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let done = cv::add_applications(&db(cx), &self.file, &self.on);
        match done {
            Ok(seen) => {
                let new = seen.iter().filter(|s| !s.known).count();
                let filled = seen.iter().filter(|s| s.known && useful(s)).count();
                let mut said = Vec::new();
                if new > 0 {
                    said.push(format!("Added {}.", count(new, "application")));
                }
                if filled > 0 {
                    said.push(format!("Completed {}.", count(filled, "application")));
                }
                cx.emit(Nav::Say(said.join(" ").into()));
                cx.emit(Closed(true));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// One application: its tick and title, what it brings, and what couldn't be used.
    fn row(&self, i: usize, t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Stateful<Div> {
        let (a, seen, on) = (&self.file.applications[i].input, &self.seen[i], self.on[i]);
        let can = useful(seen);
        let (green, _) = t.hue(Hue::Emerald);
        let (glyph, colour) = if on {
            ("boxc", green)
        } else {
            ("box", t.faint)
        };
        let due = a
            .due
            .as_deref()
            .map(|d| format!("due {}", d.replace('T', " ")));
        let detail = joined([Some(ui::kind_word(&a.kind)), a.organisation.clone(), due]);
        let news = match (seen.known, seen.news.is_empty()) {
            (true, true) => Some("In Bagel already, nothing new".to_owned()),
            (true, false) => Some(format!("In Bagel already. Adds {}", seen.news.join(", "))),
            (false, true) => None,
            (false, false) => Some(format!("With {}", seen.news.join(", "))),
        };
        let (word, hue) = status_tag(&a.status);
        ui::row(t, i + 1 == self.seen.len())
            .id(("app-imp", i))
            .items_start()
            .py(px(8.))
            .child(ui::ui_icon(glyph, 15., colour))
            .child(
                div()
                    .flex_grow(1.)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .when(!on, |d| d.text_color(t.faint))
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(detail, t))
                    .children(news.map(|n| ui::muted(n, t)))
                    .children(seen.problems.iter().map(|p| {
                        ui::muted(format!("Not used: {p}"), t).text_color(t.hue(Hue::Amber).0)
                    })),
            )
            // the status in the file isn't used for one Bagel has
            .when(!seen.known, |d| d.child(ui::tag(word, hue, t)))
            .when(can, |d| {
                ui::check(d, on, a.title.clone(), t)
                    .cursor_pointer()
                    .hover(|r| r.bg(t.subtle))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.on[i] ^= true;
                        cx.notify();
                    }))
            })
    }

    fn body(&self, t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Stateful<Div> {
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let path = self
            .path
            .as_deref()
            .map_or_else(|| "No file chosen".to_owned(), short_path);
        let rows: Vec<_> = (0..self.seen.len()).map(|i| self.row(i, t, cx)).collect();
        div()
            .id("apps-import-body")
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
                    .child(ui::muted(path, t).flex_grow(1.).truncate())
                    .child(
                        ui::button("app-imp-choose", Some("folder"), "Choose file", t)
                            .on_click(cx.listener(|_, _, w, cx| Self::choose(w, cx))),
                    ),
            )
            .when_some(self.problem.as_ref(), |d, p| {
                d.child(ui::error_box("app-imp-err", p, self.original, t, toggle))
            })
            .when(self.path.is_none(), |d| {
                d.child(ui::muted(
                    "Choose a bagel-applications.txt: a list of jobs and scholarships with their \
                     deadlines, adverts and files. An agent can write one with \
                     Bagel's guide for agents. You see everything before it is added.",
                    t,
                ))
            })
            .children(
                self.file
                    .problems
                    .iter()
                    .map(|p| ui::muted(format!("Not used: {p}"), t)),
            )
            .when(!rows.is_empty(), |d| d.child(ui::panel(t).children(rows)))
    }
}

impl Render for AppsSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let chosen = self.on.iter().filter(|on| **on).count();
        let title = div()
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
                    .child("Import applications"),
            )
            .child(
                ui::ghost("app-imp-cancel", None, "Cancel", &t)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed(false)))),
            );
        let foot = div()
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
                        "{} chosen · files are copied into Bagel",
                        count(chosen, "application")
                    ),
                    &t,
                )
                .flex_grow(1.)
                .truncate(),
            )
            .when(chosen > 0, |d| {
                d.child(
                    ui::button("app-imp-add", Some("plus"), "Add", &t)
                        .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                )
            });
        let card = ui::panel(&t)
            .w(px(580.))
            .max_h_full()
            .rounded(px(12.))
            .overflow_hidden()
            .child(title)
            .child(self.body(&t, cx))
            .child(foot);
        let escape = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.emit(Closed(false));
        form::on_escape(div(), escape, cx)
            .track_focus(&self.focus)
            .id("apps-import-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("apps-import-card", window, cx)
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}
