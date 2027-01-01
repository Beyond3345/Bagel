//! The application's cards: the advert and its keyword chips, the records by tier with their
//! ticks, the reference letters, and the Spectrum folder.

use bagel_core::cv::{self, Application, Tier};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::ApplicationPage;
use crate::assets;
use crate::screens::cv::{count, day, joined, letter_tag, span};
use crate::screens::files::{add_row, ago, open_in_spectrum, short_path};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

fn uid(id: i64) -> u64 {
    u64::try_from(id).unwrap_or_default()
}

impl ApplicationPage {
    pub(super) fn advert(&self, a: &Application, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (green, fill) = t.hue(Hue::Emerald);
        let mut chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(ui::muted("Keywords found", t));
        for (i, k) in self.found.found.iter().enumerate() {
            let word = k.clone();
            chips = chips.child(
                div()
                    .id(("chip", i))
                    .map(|d| ui::press(d, format!("Remove keyword {k}"), t))
                    .min_h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .pl(px(8.))
                    .pr(px(5.))
                    .rounded(px(99.))
                    .bg(fill)
                    .text_color(green)
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child(k.clone())
                    .child(ui::icon(assets::course_icon("cross"), 10., green))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(app) = &this.app else { return };
                        let mut words = app.left_out.clone();
                        words.push(word.clone());
                        this.leave_out(&words, w, cx);
                    })),
            );
        }
        if self.found.found.is_empty() {
            chips = chips.child(ui::muted("none yet", t));
        }
        let text = a.description.clone().unwrap_or_else(|| {
            "No advert yet. Choose Edit and paste what they ask for; the match ranks your records \
             against it."
                .into()
        });
        // about what the folded box holds
        let long = text.chars().count() > 400 || text.lines().count() > 6;
        let fold = long && !self.whole_advert;
        ui::panel(t)
            .px(px(12.))
            .py(px(10.))
            .gap(px(8.))
            .child(ui::muted(text, t).when(fold, |d| d.max_h(px(110.)).overflow_hidden()))
            .when(long, |p| {
                let label = if fold { "Show all" } else { "Show less" };
                p.child(
                    div().flex().child(
                        ui::text_action("advert-fold", label, t)
                            .ml(px(0.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.whole_advert ^= true;
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(chips)
            .children(self.missing(t, cx))
            .when(!a.left_out.is_empty(), |p| {
                p.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            ui::muted(format!("Removed: {}", a.left_out.join(", ")), t)
                                .flex_grow(1.)
                                .truncate(),
                        )
                        .child(
                            ui::ghost("put-back", None, "Put back", t)
                                .on_click(cx.listener(|this, _, w, cx| this.leave_out(&[], w, cx))),
                        ),
                )
            })
    }

    /// The advert's words that nothing on the CV says, the first few until asked for all.
    fn missing(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        const FEW: usize = 8;
        let all = &self.found.missing;
        let (first, rest) = all.split_at(all.len().min(FEW));
        let shown = if self.show_missing { all } else { first };
        (!all.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    ui::muted(format!("Not in your CV: {}", shown.join(", ")), t)
                        .flex_1()
                        .min_w_0(),
                )
                .when(!rest.is_empty(), |d| {
                    let label = if self.show_missing {
                        "Show fewer".to_owned()
                    } else {
                        format!("{} more", rest.len())
                    };
                    d.child(ui::ghost("missing", None, &label, t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.show_missing = !this.show_missing;
                            cx.notify();
                        },
                    )))
                })
        })
    }

    /// "Tick the most related" and "Untick all", each only when it would change something.
    fn tick_buttons(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let best: Vec<i64> = (self.found.records.iter())
            .filter(|r| r.tier == Tier::Most)
            .map(|r| r.entry.id)
            .collect();
        let news = best.iter().any(|id| !self.ticked.contains(id));
        div()
            .flex()
            .flex_none()
            .gap(px(4.))
            .when(news, |d| {
                d.child(
                    ui::ghost("tick-best", None, "Tick the most related", t).on_click(cx.listener(
                        move |this, _, w, cx| {
                            let mut ids: Vec<i64> = this.ticked.iter().copied().collect();
                            ids.extend(best.iter().filter(|id| !this.ticked.contains(id)));
                            this.tick(&ids, w, cx);
                        },
                    )),
                )
            })
            .when(!self.ticked.is_empty(), |d| {
                d.child(
                    ui::ghost("untick", None, "Untick all", t)
                        .on_click(cx.listener(|this, _, w, cx| this.tick(&[], w, cx))),
                )
            })
    }

    #[allow(clippy::too_many_lines)] // the tiers, read top to bottom
    pub(super) fn records(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (green, _) = t.hue(Hue::Emerald);
        let all = &self.found.records;
        let ticked = all
            .iter()
            .filter(|r| self.ticked.contains(&r.entry.id))
            .count();
        let unrelated = all.iter().filter(|r| r.tier == Tier::NotRelated).count();
        let shown: Vec<_> = all
            .iter()
            .filter(|r| {
                self.show_unrelated
                    || r.tier != Tier::NotRelated
                    || self.ticked.contains(&r.entry.id)
            })
            .collect();
        let mut p = ui::panel(t);
        let conn = db(cx);
        for (i, r) in shown.iter().enumerate() {
            let (eid, on) = (r.entry.id, self.ticked.contains(&r.entry.id));
            let tier = match r.tier {
                Tier::Most => "Most related",
                Tier::Semi => "Semi-related",
                Tier::NotRelated => "Not related",
            };
            let files = cv::attachments(&conn, cv::FileOwner::Entry(eid)).map_or(0, |f| f.len());
            let detail = joined([
                Some(tier.to_owned()),
                Some(r.section.clone()),
                Some(span(&r.entry)),
            ]);
            let id = self.id;
            p = p.child(
                ui::row(t, i + 1 == shown.len())
                    .child(
                        div()
                            .id(("tick", uid(eid)))
                            .map(|d| ui::check(d, on, format!("Include {}", r.entry.title), t))
                            .size(px(28.))
                            .m(px(-6.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(ui::ui_icon(
                                if on { "boxc" } else { "box" },
                                15.,
                                if on { green } else { t.faint },
                            ))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                let r = cv::include_entry(&db(cx), id, eid, !on);
                                this.done(r, w, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(("rec", uid(eid)))
                            .map(|d| ui::press(d, r.entry.title.clone(), t))
                            .flex_grow(1.)
                            .min_w_0()
                            .cursor_pointer()
                            .child(ui::title_detail(r.entry.title.clone(), detail, t))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Nav::Go(Route::Cv(CvAt::Record(eid))));
                            })),
                    )
                    .when(files > 0, |d| d.child(ui::ui_icon("clip", 14., t.faint)))
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .text_size(px(11.5))
                            .when(r.tier == Tier::Most, |d| {
                                d.font_weight(FontWeight::SEMIBOLD)
                            })
                            .text_color(if r.tier == Tier::Most { t.text } else { t.mute })
                            .child(format!("score {}", r.score)),
                    ),
            );
        }
        if all.is_empty() {
            p = p.child(ui::row(t, true).child(ui::muted(
                "No records yet. Add them in the CV's Records tab.",
                t,
            )));
        }
        let fold = if unrelated == 0 {
            String::new()
        } else if self.show_unrelated {
            "Hide the records that are not related.".into()
        } else {
            format!(
                "{} not related and folded away. Show.",
                count(unrelated, "record")
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(ui::label(
                        format!("Records to include · {ticked} of {} ticked", all.len()),
                        t,
                    ))
                    .child(self.tick_buttons(t, cx)),
            )
            // all may be folded away: no empty box then
            .when(!shown.is_empty() || all.is_empty(), |d| d.child(p))
            .when(!fold.is_empty(), |d| {
                d.child(
                    div()
                        .id("fold")
                        .map(|d| ui::press(d, fold.clone(), t))
                        .min_h(px(28.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child(ui::muted(fold, t))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_unrelated = !this.show_unrelated;
                            cx.notify();
                        })),
                )
            })
            .child(ui::muted(
                "Your profile, skills and languages are always included.",
                t,
            ))
    }

    pub(super) fn letters_card(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let id = self.id;
        let mut p = ui::panel(t);
        for l in &self.letters {
            let lid = l.id;
            let when = match (&l.received_on, &l.asked_on) {
                (Some(d), _) => format!("received {}", day(d)),
                (None, Some(d)) => format!("asked {}", day(d)),
                _ => String::new(),
            };
            let detail = [l.purpose.clone().unwrap_or_default(), when]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let (word, hue) = letter_tag(&l.status);
            p = p.child(
                ui::row(t, false)
                    .child(ui::badge_at(assets::ui_icon("mail"), Hue::Magenta, 24., t))
                    .child(
                        div()
                            .id(("open-letter", uid(lid)))
                            .map(|d| ui::press(d, format!("Letter from {}", l.referee), t))
                            .flex_grow(1.)
                            .min_w_0()
                            .cursor_pointer()
                            .child(ui::title_detail(l.referee.clone(), detail, t))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Nav::Go(Route::Cv(CvAt::Letters(Some(lid)))));
                            })),
                    )
                    .child(ui::tag(word, hue, t))
                    .child(
                        ui::ghost(("drop-letter", uid(lid)), None, "Remove", t).on_click(
                            cx.listener(move |this, _, w, cx| {
                                let r = cv::include_letter(&db(cx), id, lid, false);
                                this.done(r, w, cx);
                            }),
                        ),
                    ),
            );
        }
        if let Some(others) = &self.picking {
            for l in others {
                let lid = l.id;
                p = p.child(
                    ui::row(t, false)
                        .bg(t.subtle)
                        .child(ui::title_detail(
                            l.referee.clone(),
                            l.purpose.clone().unwrap_or_default(),
                            t,
                        ))
                        .child(
                            ui::button(("use-letter", uid(lid)), Some("plus"), "Include", t)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.picking = None;
                                    let r = cv::include_letter(&db(cx), id, lid, true);
                                    this.done(r, w, cx);
                                })),
                        ),
                );
            }
            if others.is_empty() {
                p = p.child(ui::row(t, false).child(ui::muted(
                    "No other letters. Ask for one in the Letters tab.",
                    t,
                )));
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(ui::label(
                format!("Reference letters · {}", self.letters.len()),
                t,
            ))
            .child(
                p.child(
                    add_row(
                        if self.picking.is_some() {
                            "Done choosing"
                        } else {
                            "Add a letter from the Letters tab"
                        },
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.picking = match this.picking {
                            Some(_) => None,
                            None => cv::letters(&db(cx)).ok().map(|all| {
                                all.into_iter()
                                    .filter(|l| !this.letters.iter().any(|m| m.id == l.id))
                                    .collect()
                            }),
                        };
                        cx.notify();
                    })),
                ),
            )
    }

    pub(super) fn spectrum_card(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (k, fill) = t.hue(Hue::Orange);
        let icon = div()
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .bg(fill)
            .child(ui::ui_icon("spectrum", 14., k));
        let Some(folder) = self.folder.clone() else {
            return ui::panel(t).child(ui::row(t, true).child(icon).child(ui::muted(
                "Not exported yet. Export to Spectrum writes a folder, links it here and opens it.",
                t,
            )));
        };
        let exported = ["cv-data.tex", "cv.json"]
            .iter()
            .filter_map(|f| {
                std::fs::metadata(folder.join(f))
                    .and_then(|m| m.modified())
                    .ok()
            })
            .max()
            .map_or_else(
                || "folder not found".to_owned(),
                |m| format!("exported {}", ago(m)),
            );
        let name = folder
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        ui::panel(t).child(
            ui::row(t, true)
                .child(icon)
                .child(ui::title_detail(
                    name,
                    format!("{} · {exported}", short_path(&folder)),
                    t,
                ))
                .child(
                    ui::button("open-spectrum", None, "Open in Spectrum", t).on_click(cx.listener(
                        move |_, _, _, cx| {
                            let me = cx.entity();
                            let say: crate::screens::files::Say =
                                std::rc::Rc::new(move |text, cx| {
                                    me.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
                                });
                            open_in_spectrum(folder.clone(), say, cx);
                        },
                    )),
                ),
        )
    }
}
