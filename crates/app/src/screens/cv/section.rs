//! A section: its title, main or side column and place in the order; for a skills section, its
//! skills rated out of ten and languages with a note.

use bagel_core::Error;
use bagel_core::cv::{self, SECTION_KINDS};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};

use super::{CvPage, New, fill, text};
use crate::shell::{CvAt, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

impl CvPage {
    pub(super) fn fill_section(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.sections.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.flag = s.side;
        fill(&self.fields[0], s.title, "Section title", window, cx);
        self.fill_skill_row(None, window, cx);
    }

    fn fill_skill_row(
        &mut self,
        skill: Option<&cv::Skill>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let [_, name, rating, note, ..] = &self.fields;
        fill(
            name,
            skill.map(|s| s.name.clone()).unwrap_or_default(),
            "Skill or language",
            window,
            cx,
        );
        fill(
            rating,
            skill
                .and_then(|s| s.rating)
                .map(|r| r.to_string())
                .unwrap_or_default(),
            "0–10",
            window,
            cx,
        );
        fill(
            note,
            skill.and_then(|s| s.note.clone()).unwrap_or_default(),
            "Note, for example Mother tongue",
            window,
            cx,
        );
        self.editing = skill.map(|s| s.id);
    }

    fn save_section(&mut self, id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let title = text(&self.fields[0], cx);
        let conn = db(cx);
        let r = match id {
            Some(id) => cv::update_section(&conn, id, &title, self.flag).map(|()| id),
            None => cv::add_section(&conn, &title, SECTION_KINDS[self.pick], self.flag),
        };
        self.done(r.map(CvAt::Section), window, cx);
    }

    fn move_section(&mut self, id: i64, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids: Vec<i64> = self.sections.iter().map(|s| s.id).collect();
        let Some(i) = ids.iter().position(|s| *s == id) else {
            return;
        };
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        let Some(j) = j.filter(|j| *j < ids.len()) else {
            return;
        };
        ids.swap(i, j);
        let r = cv::reorder_sections(&db(cx), &ids).map(|()| CvAt::Section(id));
        self.done(r, window, cx);
    }

    fn save_skill(&mut self, section: i64, window: &mut Window, cx: &mut Context<Self>) {
        let [_, name, rating, note, ..] = &self.fields;
        let (name, rating, note) = (text(name, cx), text(rating, cx), text(note, cx));
        let conn = db(cx);
        let r = (|| {
            let rating = match rating.as_str() {
                "" => None,
                r => Some(r.parse::<u8>().map_err(|_| {
                    Error::Rule(
                        "Enter the rating as a whole number from 0 to 10, or leave it empty."
                            .into(),
                    )
                })?),
            };
            let note = Some(note.as_str()).filter(|n| !n.is_empty());
            match self.editing {
                Some(id) => cv::update_skill(&conn, id, &name, rating, note),
                None => cv::add_skill(&conn, section, &name, rating, note).map(|_| ()),
            }
        })();
        self.done(r.map(|()| CvAt::Section(section)), window, cx);
    }

    fn move_skill(
        &mut self,
        section: i64,
        i: usize,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut ids: Vec<i64> = self
            .skills
            .get(&section)
            .into_iter()
            .flatten()
            .map(|s| s.id)
            .collect();
        let j = if up { i.checked_sub(1) } else { Some(i + 1) };
        let Some(j) = j.filter(|j| *j < ids.len()) else {
            return;
        };
        ids.swap(i, j);
        let r = cv::reorder_skills(&db(cx), &ids).map(|()| CvAt::Section(section));
        self.done(r, window, cx);
    }

    /// Title and column, shared by a new section and an existing one.
    fn section_fields(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(px(8.))
            .child(
                ui::field("Title", Input::new(&self.fields[0]), t)
                    .flex_grow(1.)
                    .min_w(px(220.)),
            )
            .child(ui::field(
                "Column",
                ui::seg(
                    "s-side",
                    &["Main", "Side"],
                    usize::from(self.flag),
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.flag = i == 1;
                            cx.notify();
                        });
                    },
                ),
                t,
            ))
    }

    pub(super) fn new_section(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        ui::panel(t)
            .p(px(14.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("New section"))
            .child(self.section_fields(t, cx))
            .child(ui::field(
                "It holds",
                div().flex().child(ui::seg(
                    "s-kind",
                    &["Records", "Skills and languages"],
                    self.pick,
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.pick = i;
                            cx.notify();
                        });
                    },
                )),
                t,
            ))
            .child(ui::muted(
                "A two-column style puts side sections in its narrow column. The order you set \
                 here is the order they print in.",
                t,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("s-add", Some("check"), "Add section", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save_section(None, w, cx))),
                    )
                    .child(
                        ui::ghost("s-cancel", None, "Cancel", t).on_click(cx.listener(
                            |this, _, w, cx| {
                                let at = this.at;
                                this.choose(at, w, cx);
                            },
                        )),
                    ),
            )
    }

    #[allow(clippy::too_many_lines)] // the section and its skills, read top to bottom
    pub(super) fn section_view(&self, id: i64, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let Some(sec) = self.sections.iter().find(|x| x.id == id) else {
            return div().child(ui::muted("That section no longer exists.", t));
        };
        let skills = sec.kind == "skills";
        let n = if skills {
            self.skills.get(&id).map_or(0, Vec::len)
        } else {
            self.records.get(&id).map_or(0, Vec::len)
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::badge("layers", Hue::Emerald, 36., t))
                    .child(
                        div()
                            .min_w_0()
                            .flex_grow(1.)
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(sec.title.clone()),
                            )
                            .child(ui::muted(
                                format!(
                                    "{} · {n} · {} column",
                                    if skills {
                                        "Skills and languages"
                                    } else {
                                        "Records"
                                    },
                                    if sec.side { "side" } else { "main" }
                                ),
                                t,
                            )),
                    )
                    .child(ui::ghost("s-up", Some("chu"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_section(id, true, w, cx)),
                    ))
                    .child(ui::ghost("s-down", Some("chd"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_section(id, false, w, cx)),
                    )),
            )
            .child(self.section_fields(t, cx))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("s-save", Some("check"), "Save section", t).on_click(
                            cx.listener(move |this, _, w, cx| this.save_section(Some(id), w, cx)),
                        ),
                    )
                    .when(!skills, |d| {
                        d.child(
                            ui::button("s-rec", Some("plus"), "Add a record", t).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.start(New::Record(id), w, cx);
                                }),
                            ),
                        )
                    })
                    .child(div().flex_grow(1.))
                    .child(
                        ui::ghost("s-del", None, "Remove section", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                let r = cv::remove_section(&db(cx), id).map(|()| CvAt::Records);
                                this.done(r, w, cx);
                            },
                        )),
                    ),
            );
        if !skills {
            return col.child(ui::muted(
                "Records sort newest first, ongoing ones on top. Choose one in the list to edit it.",
                t,
            ));
        }
        let list = self.skills.get(&id).cloned().unwrap_or_default();
        let mut p = ui::panel(t);
        for (i, k) in list.iter().enumerate() {
            let skill = k.clone();
            let detail = match (k.rating, &k.note) {
                (Some(r), Some(n)) => format!("{r} / 10 · {n}"),
                (Some(r), None) => format!("{r} / 10"),
                (None, Some(n)) => n.clone(),
                (None, None) => String::new(),
            };
            let kid = k.id;
            p = p.child(
                ui::row(t, false)
                    .when(self.editing == Some(kid), |r| r.bg(t.subtle))
                    .child(ui::title_detail(k.name.clone(), detail, t))
                    .when_some(k.rating, |r, v| r.child(bar(v, t)))
                    .child(ui::ghost(("k-up", i), Some("chu"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_skill(id, i, true, w, cx)),
                    ))
                    .child(ui::ghost(("k-down", i), Some("chd"), "", t).on_click(
                        cx.listener(move |this, _, w, cx| this.move_skill(id, i, false, w, cx)),
                    ))
                    .child(
                        ui::ghost(("k-edit", i), Some("pen"), "", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                this.fill_skill_row(Some(&skill), w, cx);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        ui::ghost(("k-del", i), None, "Remove", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                let r = cv::remove_skill(&db(cx), kid).map(|()| CvAt::Section(id));
                                this.done(r, w, cx);
                            },
                        )),
                    ),
            );
        }
        let [_, name, rating, note, ..] = &self.fields;
        let editing = self.editing.is_some();
        p = p.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .child(div().flex_grow(1.).min_w(px(160.)).child(Input::new(name)))
                .child(div().w(px(64.)).child(Input::new(rating)))
                .child(div().flex_grow(1.).min_w(px(180.)).child(Input::new(note)))
                .child(
                    ui::button(
                        "k-save",
                        Some(if editing { "check" } else { "plus" }),
                        if editing { "Save" } else { "Add" },
                        t,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.save_skill(id, w, cx))),
                )
                .when(editing, |r| {
                    r.child(
                        ui::ghost("k-cancel", None, "Cancel", t).on_click(cx.listener(
                            move |this, _, w, cx| {
                                this.fill_skill_row(None, w, cx);
                                cx.notify();
                            },
                        )),
                    )
                }),
        );
        col = col
            .child(ui::label(format!("Skills and languages · {}", list.len()), t))
            .child(p)
            .child(ui::muted(
                "A skill takes a rating out of ten; a language takes a note instead. Both are optional.",
                t,
            ));
        col
    }
}

/// A rating out of ten as a thin bar.
fn bar(v: u8, t: &BagelTheme) -> Div {
    let (k, fill) = t.hue(Hue::Emerald);
    div()
        .w(px(60.))
        .h(px(5.))
        .flex_none()
        .rounded(px(3.))
        .bg(fill)
        .child(
            div()
                .h_full()
                .rounded(px(3.))
                .bg(k)
                .w(px(6. * f32::from(v.min(10)))),
        )
}
