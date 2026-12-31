//! How the hand-in panel looks: the file, its warnings, the link, and the check at the end.

use std::path::PathBuf;

use bagel_core::handin::Check;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{AssessmentPage, Out, Panel, drop_copy};
use crate::screens::cv::show::size;
use crate::screens::day_month;
use crate::screens::files::{add_row, ago, open_path, say_on, short_path, show_path};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// "23 Dec at 14:05" from the stored `2026-12-23T14:05`.
fn when(at: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M").map_or_else(
        |_| at.to_owned(),
        |d| format!("{} at {}", day_month(d.date()), d.format("%H:%M")),
    )
}

/// Something to look at that doesn't stop the hand-in.
fn caution(text: String, t: &BagelTheme) -> Div {
    let (amber, soft) = t.hue(Hue::Amber);
    div()
        .flex()
        .items_start()
        .gap(px(9.))
        .px(px(11.))
        .py(px(8.))
        .rounded(px(9.))
        .bg(soft)
        .child(ui::ui_icon("alert", 15., amber))
        .child(div().flex_1().min_w_0().text_size(px(12.)).child(text))
}

impl AssessmentPage {
    /// "Handed in report.pdf on 23 Dec at 14:05", once something was.
    pub(in super::super) fn handed_line(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (name, at) = self.handin.info.handed.as_ref()?;
        let pending = self.a.as_ref().is_some_and(|a| a.status == "pending");
        let verb = if pending || self.handin.info.before {
            "Last handed in through Bagel:"
        } else {
            "Handed in"
        };
        let say = say_on(&cx.entity());
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .child(ui::muted(format!("{verb} {name} on {}", when(at)), t))
                .when(self.handin.kept.is_none(), |d| {
                    d.child(ui::muted(
                        "The copy isn't on this computer, or was changed.",
                        t,
                    ))
                })
                .when_some(self.handin.kept.clone(), |d, copy| {
                    d.child(
                        ui::text_action("show-copy", "Show the copy", t)
                            .flex_none()
                            .text_size(px(11.5))
                            .on_click(move |_, _, cx| {
                                show_path(&copy, &say, cx);
                            }),
                    )
                })
                // while pending, the page's own Hand in button does this
                .when(!pending && self.handin.panel.is_none(), |d| {
                    d.child(
                        ui::text_action("hand-in-again", "Hand in again", t)
                            .flex_none()
                            .text_size(px(11.5))
                            .on_click(cx.listener(|this, _, w, cx| this.toggle_handin(w, cx))),
                    )
                }),
        )
    }

    pub(in super::super) fn handin_panel(
        &self,
        panel: &Panel,
        problem: Option<Div>,
        done_word: &'static str,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = self.a.as_ref().map_or(0, |a| a.id);
        let out = cx.try_global::<Out>();
        let staged = out
            .and_then(|o| o.staged.get(&id))
            .map(|s| (s.name.clone(), s.outdated()));
        let copying = out.is_some_and(|o| o.copying.contains(&id));
        let open = if copying {
            "Copying the file…"
        } else {
            "Open hand-in page"
        };
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .children(problem)
            .child(match &panel.chosen {
                Some(c) => Self::chosen_file(c, t, cx),
                None => Self::file_list(&panel.files, t, cx),
            })
            .child(ui::field("Hand-in page", Input::new(&panel.link), t))
            .when_some(panel.same.as_ref(), |p, other| {
                p.child(caution(
                    format!("{other} uses this same page. Check that the link is the right one."),
                    t,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        ui::button("open-page", Some("ext"), open, t)
                            .when(copying, |b| b.opacity(0.5))
                            .on_click(cx.listener(|this, _, _, cx| this.open_page(false, cx))),
                    )
                    .child(
                        ui::ghost("own-browser", None, "Use my own browser", t)
                            .on_click(cx.listener(|this, _, _, cx| this.open_page(true, cx))),
                    )
                    .child(div().flex_grow(1.))
                    .child(
                        ui::ghost("close-handin", None, "Close", t)
                            .on_click(cx.listener(|this, _, w, cx| this.toggle_handin(w, cx))),
                    ),
            )
            .when_some(staged, |p, (name, outdated)| {
                p.when(outdated, |p| {
                    p.child(caution(
                        format!("{name} was changed after Bagel copied it, so the page has the older version. To hand in the new one, open the hand-in page again."),
                        t,
                    ))
                })
                .child(
                    div()
                        .pt(px(10.))
                        .border_t_1()
                        .border_color(t.line)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.))
                                .text_size(px(12.))
                                .child(format!("Check that the page shows {name} as submitted.")),
                        )
                        .child(ui::button("handed", Some("check"), done_word, t).on_click(
                            cx.listener(|this, _, _, cx| this.set_status("submitted", cx)),
                        ))
                        .child(
                            ui::ghost("not-handed", None, "I didn't hand it in", t).on_click(
                                cx.listener(move |_, _, _, cx| {
                                    drop_copy(id, cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                )
            })
    }

    fn file_list(files: &[PathBuf], t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut list = ui::panel(t);
        for (i, path) in files.iter().enumerate() {
            let name = path
                .file_name()
                .map_or_default(|n| n.to_string_lossy().into_owned());
            let folder = path.parent().map_or_default(short_path);
            let changed = std::fs::metadata(path)
                .and_then(|m| m.modified())
                .map_or_else(
                    |_| "not found".to_owned(),
                    |m| format!("changed {}", ago(m)),
                );
            let pick = path.clone();
            list = list.child(
                div()
                    .id(("hand-file", i))
                    .map(|d| ui::press(d, name.clone(), t))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(&pick, cx)))
                    .child(
                        ui::row(t, false)
                            .child(ui::ui_icon("file", 15., t.faint))
                            .child(ui::title_detail(name, format!("{changed} · {folder}"), t)),
                    ),
            );
        }
        let other = if files.is_empty() {
            "Choose a file"
        } else {
            "Choose another file"
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(ui::label("Which file are you handing in?", t))
            .child(list.child(
                add_row(other, t).on_click(cx.listener(|_, _, _, cx| Self::choose_other(cx))),
            ))
    }

    fn chosen_file(c: &Check, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let folder = c.path.parent().map_or_default(short_path);
        let open = c.path.clone();
        let say = say_on(&cx.entity());
        let bytes = size(i64::try_from(c.size).unwrap_or(i64::MAX));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::ui_icon("file", 20., t.mute))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            // the whole name, wrapped: its end tells versions apart
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.name.clone()),
                            )
                            .child(ui::muted(
                                format!("{bytes} · changed {} · {folder}", ago(c.modified)),
                                t,
                            )),
                    )
                    .child(
                        ui::button("check-file", None, "Open and check", t).on_click(
                            move |_, _, cx| {
                                open_path(&open, &say, cx);
                            },
                        ),
                    )
                    .child(
                        ui::ghost("change-file", None, "Change", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(p) = this.handin.panel.as_mut() {
                                    p.chosen = None;
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .children(c.warnings.iter().map(|w| caution(w.clone(), t)))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stored_time_reads_as_a_date() {
        // this year goes without saying
        let year = chrono::Local::now().format("%Y");
        assert_eq!(
            super::when(&format!("{year}-12-03T14:05")),
            "3 Dec at 14:05"
        );
        assert_eq!(super::when("2020-12-03T14:05"), "3 Dec 2020 at 14:05");
        assert_eq!(super::when("soon"), "soon");
    }
}
