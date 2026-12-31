//! The Records tab's list: search and Add, the profile row, then each section with its records or
//! skills, folded by section.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{CvPage, New, count, span, uid};
use crate::shell::CvAt;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

impl CvPage {
    #[allow(clippy::too_many_lines)] // the list read top to bottom: profile, then each section
    pub(super) fn list(
        &self,
        t: &BagelTheme,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut col = div().flex().flex_col().gap(px(9.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div().flex_grow(1.).min_w_0().child(
                        Input::new(&self.search)
                            .prefix(ui::ui_icon("search", 14., t.faint))
                            .cleanable(true),
                    ),
                )
                .child(
                    ui::button("cv-add", Some("plus"), "Add", t)
                        .on_click(cx.listener(|this, _, w, cx| this.start(New::Choose, w, cx))),
                ),
        );
        let profile_on = self.at == CvAt::Profile && self.new.is_none();
        let who = self.profile.as_ref().map_or_else(
            || "Not filled in yet: the letterhead of every export".to_owned(),
            |p| {
                format!(
                    "{} · {}",
                    p.name,
                    count(self.contacts.len(), "contact line")
                )
            },
        );
        col = col.child(
            ui::panel(t).child(
                ui::row(t, true)
                    .id("cv-profile")
                    .map(|d| ui::press(d, "Your details", t))
                    .cursor_pointer()
                    .rounded(px(10.))
                    .when(profile_on, |r| r.bg(t.subtle))
                    .hover(|r| r.bg(t.subtle))
                    .child(ui::badge_at(
                        crate::assets::ui_icon("user"),
                        Hue::Magenta,
                        24.,
                        t,
                    ))
                    .child(ui::title_detail("Profile and contact lines", who, t))
                    .child(ui::ui_icon("chr", 14., t.faint))
                    .on_click(cx.listener(|this, _, w, cx| this.visit(CvAt::Profile, w, cx))),
            ),
        );
        let chosen = match (self.new, self.at) {
            (None, CvAt::Record(id)) => self
                .record
                .as_ref()
                .map(|s| s.entry.parent_id.unwrap_or(id)),
            _ => None,
        };
        let mut drawn = false;
        for s in &self.sections {
            let records: Vec<_> = self
                .records
                .get(&s.id)
                .into_iter()
                .flatten()
                .filter(|l| {
                    self.hits
                        .as_ref()
                        .is_none_or(|h| h.contains(&(false, l.entry.id)))
                })
                .collect();
            let skills: Vec<_> = self
                .skills
                .get(&s.id)
                .into_iter()
                .flatten()
                .filter(|k| self.hits.as_ref().is_none_or(|h| h.contains(&(true, k.id))))
                .collect();
            let n = records.len() + skills.len();
            if self.hits.is_some() && n == 0 {
                continue;
            }
            drawn = true;
            let id = s.id;
            let open = self.hits.is_some() || self.open.contains(&id);
            let on = self.new.is_none() && self.at == CvAt::Section(id);
            col = col.child(
                div()
                    .id(("cv-sec", uid(id)))
                    .map(|d| ui::press(d, s.title.clone(), t))
                    // 28 px to hit, without spreading the list
                    .min_h(px(28.))
                    .my(px(-4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { t.text } else { t.faint })
                    .cursor_pointer()
                    .hover(|d| d.text_color(t.text))
                    .child(ui::ui_icon(if open { "chd" } else { "chr" }, 13., t.faint))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{} · {n}", s.title)),
                    )
                    .child(div().flex_grow(1.))
                    .when(s.side, |d| d.child(ui::tag("side column", None, t)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.open.remove(&id) && this.at == CvAt::Section(id) {
                            cx.notify();
                        } else {
                            this.visit(CvAt::Section(id), w, cx);
                        }
                    })),
            );
            if !open || n == 0 {
                continue;
            }
            let mut p = ui::panel(t);
            for (i, l) in records.iter().enumerate() {
                let rid = l.entry.id;
                let detail = [l.entry.place.clone(), Some(span(&l.entry))]
                    .into_iter()
                    .flatten()
                    .filter(|d| !d.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                p = p.child(
                    ui::row(t, i + 1 == n)
                        .id(("cv-rec", uid(rid)))
                        .map(|d| ui::press(d, l.entry.title.clone(), t))
                        .cursor_pointer()
                        .when(i == 0, |r| r.rounded_t(ui::INSIDE))
                        .when(chosen == Some(rid), |r| r.bg(t.subtle))
                        .hover(|r| r.bg(t.subtle))
                        .child(ui::title_detail(l.entry.title.clone(), detail, t))
                        .when(l.roles > 0, |r| {
                            r.child(ui::tag(format!("{} roles", l.roles + 1), None, t))
                        })
                        .when(l.files > 0, |r| r.child(ui::ui_icon("clip", 14., t.faint)))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.visit(CvAt::Record(rid), w, cx);
                        })),
                );
            }
            for (i, k) in skills.iter().enumerate() {
                let detail = match (k.rating, &k.note) {
                    (Some(r), _) => format!("{r} / 10"),
                    (None, Some(n)) => n.clone(),
                    (None, None) => String::new(),
                };
                p = p.child(
                    ui::row(t, records.len() + i + 1 == n)
                        .id(("cv-skill", uid(k.id)))
                        .map(|d| ui::press(d, k.name.clone(), t))
                        .cursor_pointer()
                        .when(records.is_empty() && i == 0, |r| r.rounded_t(ui::INSIDE))
                        .hover(|r| r.bg(t.subtle))
                        .child(
                            div()
                                .flex_grow(1.)
                                .min_w_0()
                                .truncate()
                                .child(k.name.clone()),
                        )
                        .child(ui::muted(detail, t).flex_none().max_w(px(140.)).truncate())
                        .on_click({
                            let skill = (*k).clone();
                            cx.listener(move |this, _, w, cx| {
                                this.visit(CvAt::Section(id), w, cx);
                                if this.at == CvAt::Section(id) {
                                    this.fill_skill_row(Some(&skill), w, cx);
                                }
                            })
                        }),
                );
            }
            // a section opened by hand reveals; sections a search opens appear at once, and so do all
            // in a narrow window, where the detail below would move away
            col = if self.hits.is_none() && !super::narrow(window) {
                col.child(crate::motion::reveal(
                    ("sec-reveal", uid(id)),
                    p,
                    window,
                    cx,
                ))
            } else {
                col.child(p)
            };
        }
        if self.hits.is_some() && !drawn {
            col = col.child(ui::muted("No record or skill matches that search.", t));
        } else if self.sections.is_empty() {
            col = col.child(ui::muted(
                "No sections yet. Add one, such as Experience, or import a CV you already have.",
                t,
            ));
        }
        col
    }

    /// "Add": a record in a section, a skill, a section, or an imported CV.
    pub(super) fn add_menu(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (entries, skills): (Vec<_>, Vec<_>) =
            self.sections.iter().partition(|s| s.kind == "entries");
        let chips = |list: Vec<&bagel_core::cv::Section>, skill: bool, cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(list.into_iter().map(|s| {
                    let id = s.id;
                    ui::button(
                        (if skill { "add-skill-in" } else { "add-rec-in" }, uid(id)),
                        Some("plus"),
                        &s.title,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if skill {
                            this.visit(CvAt::Section(id), w, cx);
                        } else {
                            this.start(New::Record(id), w, cx);
                        }
                    }))
                }))
        };
        let mut p = ui::panel(t).p(px(14.)).gap(px(12.)).child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Add to your CV"),
        );
        if !entries.is_empty() {
            p = p.child(ui::field("A record in", chips(entries, false, cx), t));
        }
        if !skills.is_empty() {
            p = p.child(ui::field(
                "A skill or language in",
                chips(skills, true, cx),
                t,
            ));
        }
        p.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    ui::button("add-section", Some("plus"), "A new section", t)
                        .on_click(cx.listener(|this, _, w, cx| this.start(New::Section, w, cx))),
                )
                .child(
                    ui::button("import", Some("file"), "Import a CV file", t)
                        .on_click(cx.listener(|this, _, w, cx| this.open_import(w, cx))),
                )
                .child(
                    ui::ghost("add-cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, w, cx| {
                            let at = this.at;
                            this.choose(at, w, cx);
                        },
                    )),
                ),
        )
        .child(ui::muted(
            "Import reads a .docx, .txt or .md CV: headings become sections and bullets become \
             a record's lines. You see the result before anything is added.",
            t,
        ))
    }
}
