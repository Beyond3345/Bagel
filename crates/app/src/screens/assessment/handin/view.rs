//! How the hand-in panel looks: the files, their warnings, the link, and the check at the end.

use std::path::PathBuf;

use bagel_core::handin::{self, Check, Out};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{AssessmentPage, OpenFor, Panel, copying, forget};
use crate::hand_browser;
use crate::root::DataDir;
use crate::screens::cv::show::size;
use crate::screens::day_month;
use crate::screens::files::{add_row, ago, open_path, say_on, short_path, show_path};
use crate::shell::db;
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
    /// "Handed in report.pdf, code.zip on 23 Dec at 14:05", once something was.
    pub(in super::super) fn handed_line(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (first, at) = self.handin.info.handed.as_ref()?;
        let files = &self.handin.info.files;
        let names = if files.is_empty() {
            first.clone()
        } else {
            let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
            names.join(", ")
        };
        let pending = self.a.as_ref().is_some_and(|a| a.status == "pending");
        let verb = if pending || self.handin.info.before {
            "Last handed in through Bagel:"
        } else {
            "Handed in"
        };
        let say = std::rc::Rc::new(say_on(&cx.entity()));
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .child(ui::muted(format!("{verb} {names} on {}", when(at)), t))
                .when(self.handin.kept.len() < files.len(), |d| {
                    let one = if files.len() > 1 {
                        "A copy"
                    } else {
                        "The copy"
                    };
                    d.child(ui::muted(
                        format!("{one} isn't on this computer, or was changed."),
                        t,
                    ))
                })
                .children(self.handin.kept.iter().enumerate().map(|(i, copy)| {
                    let name = copy
                        .file_name()
                        .map_or_default(|n| n.to_string_lossy().into_owned());
                    let word = if files.len() > 1 {
                        format!("Show {name}")
                    } else {
                        "Show the copy".into()
                    };
                    let (copy, say) = (copy.clone(), say.clone());
                    ui::text_action(("show-copy", i), word, t)
                        .flex_none()
                        .text_size(px(11.5))
                        .on_click(move |_, _, cx| {
                            show_path(&copy, &*say, cx);
                        })
                }))
                .when_some(self.handin.receipt.clone(), |d, (page, at)| {
                    let word = format!("Show the receipt of {}", when(&at));
                    d.child(
                        ui::text_action("show-receipt", word, t)
                            .flex_none()
                            .text_size(px(11.5))
                            .on_click(move |_, _, cx| cx.reveal_path(&page)),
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
        let copying = self.a.as_ref().is_some_and(|a| copying(a.id, cx));
        let open = if copying {
            "Copying…"
        } else {
            "Open hand-in page"
        };
        // the word limit and the format, where they are checked last
        let notes = bagel_core::courses::first_lines(&self.notes.saved, 3).join("\n");
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .children(problem)
            .when(!notes.is_empty(), |p| {
                p.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(9.))
                        .child(ui::ui_icon("info", 15., t.mute))
                        .child(div().flex_1().min_w_0().child(ui::muted(notes, t))),
                )
            })
            .children(
                (panel.chosen.iter().enumerate())
                    .map(|(i, c)| Self::chosen_file(i, c, &panel.chosen, t, cx)),
            )
            .when(panel.chosen.is_empty() || panel.adding, |p| {
                p.child(Self::file_list(panel, t, cx))
            })
            .when(!panel.chosen.is_empty(), |p| {
                let word = if panel.adding {
                    "Don't add another"
                } else {
                    "Add another file"
                };
                p.child(div().flex().child(
                    ui::ghost("add-another", (!panel.adding).then_some("plus"), word, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(p) = this.handin.panel.as_mut() {
                                p.adding = !p.adding;
                            }
                            cx.notify();
                        }),
                    ),
                ))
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
            .when_some(self.handin.out.as_ref(), |p, out| {
                p.child(self.check_row(out, done_word, t, cx))
            })
    }

    /// The end of a hand-in: what the page should show by now, and whether it did.
    fn check_row(
        &self,
        out: &Out,
        done_word: &'static str,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (green, _) = t.hue(Hue::Emerald);
        let taken: Vec<bool> = (out.files.iter())
            .map(|f| hand_browser::taken(&f.path))
            .collect();
        let what = match out.files.as_slice() {
            [one] => one.name.clone(),
            several => format!("these {} files", several.len()),
        };
        let text = format!(
            "Check that the page shows {what} as submitted. Copied on {}.",
            when(&out.at)
        );
        let list = (out.files.len() > 1 || taken[0]).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(out.files.iter().zip(&taken).map(|(f, taken)| {
                    let (icon, hue, says) = if *taken {
                        ("check", green, format!("{} · the page got it", f.name))
                    } else {
                        ("file", t.faint, f.name.clone())
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::ui_icon(icon, 14., hue))
                        .child(div().min_w_0().text_size(px(12.)).child(says))
                }))
        });
        let old = (out.files.iter()).filter(|f| f.outdated()).map(|f| {
            caution(
                format!("{} was changed after Bagel copied it, so the page has the older version. To hand in the new one, open the hand-in page again.", f.name),
                t,
            )
        });
        let open = hand_browser::is_open()
            && cx.try_global::<OpenFor>().and_then(|o| o.0) == self.a.as_ref().map(|a| a.id);
        // one kept since these copies were made is of this hand-in
        let receipt = self.handin.receipt.as_ref().filter(|(_, at)| *at >= out.at);
        let proof = (open || receipt.is_some()).then(|| {
            let says = receipt.map_or_else(
                || "When it shows your hand-in, keep the page as a PDF: a receipt counts in a dispute. It is a plain file, also when your data is encrypted.".to_owned(),
                |(_, at)| format!("You kept the page on {}.", when(at)),
            );
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w(px(220.)).child(ui::muted(says, t)))
                .when(open, |d| {
                    d.child(
                        ui::ghost("keep-page", None, "Keep this page", t)
                            .on_click(|_, _, _| hand_browser::keep_page()),
                    )
                })
        });
        let keys = open.then(|| {
            ui::muted(
                "In the hand-in window: ⌘[ goes back, ⌘+ and ⌘− change the size, ⌘S keeps the page.",
                t,
            )
        });
        div()
            .pt(px(10.))
            .border_t_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(old)
            .children(list)
            .children(proof)
            .children(keys)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .text_size(px(12.))
                            .child(text),
                    )
                    .child(
                        ui::button("handed", Some("check"), done_word, t).on_click(
                            cx.listener(|this, _, _, cx| this.set_status("submitted", cx)),
                        ),
                    )
                    .child(
                        ui::ghost("not-handed", None, "I didn't hand it in", t)
                            .on_click(cx.listener(|this, _, _, cx| this.not_handed_in(cx))),
                    ),
            )
    }

    /// "I didn't hand it in": the copies that were out go.
    fn not_handed_in(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        forget(id, cx);
        let dir = cx.global::<DataDir>().0.clone();
        let r = handin::drop_out(&db(cx), &dir, id);
        self.done(r, cx);
    }

    fn file_list(panel: &Panel, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (more, chosen) = (panel.more, &panel.chosen);
        let files: Vec<&PathBuf> = (panel.files.iter())
            .filter(|f| chosen.iter().all(|c| c.path != **f))
            .collect();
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
            let pick = PathBuf::clone(path);
            list = list.child(
                div()
                    .id(("hand-file", i))
                    .map(|d| ui::press(d, name.clone(), t))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose(&pick, cx);
                    }))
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
            .child(ui::label(
                if chosen.is_empty() {
                    "Which file are you handing in?"
                } else {
                    "Which file goes in with it?"
                },
                t,
            ))
            .child(list.child(
                add_row(other, t).on_click(cx.listener(|_, _, w, cx| Self::choose_other(w, cx))),
            ))
            .when(more > 0, |d| {
                let text =
                    format!("{more} more not listed. Use \u{201c}{other}\u{201d} for one of them.");
                d.child(ui::muted(text, t))
            })
    }

    fn chosen_file(
        i: usize,
        c: &Check,
        all: &[Check],
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let away = if all.len() > 1 { "Remove" } else { "Change" };
        let folder = c.path.parent().map_or_default(short_path);
        let (open, path) = (c.path.clone(), c.path.clone());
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
                        ui::button(("check-file", i), None, "Open and check", t).on_click(
                            move |_, _, cx| {
                                open_path(&open, &say, cx);
                            },
                        ),
                    )
                    .child(
                        ui::ghost(("change-file", i), None, away, t).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(p) = this.handin.panel.as_mut() {
                                    p.chosen.retain(|c| c.path != path);
                                }
                                cx.notify();
                            },
                        )),
                    ),
            )
            .children(c.warnings_among(all).iter().map(|w| caution(w.clone(), t)))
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
