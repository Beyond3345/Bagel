//! A term on the Courses page: open with its courses, or folded to one row.

use super::*;
use crate::screens;

impl CoursesPage {
    fn course_row(
        &self,
        c: &Course,
        last: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = c.id;
        let result = c.grade.as_ref().map_or_else(
            || {
                self.so_far
                    .get(&id)
                    .copied()
                    .flatten()
                    .map_or("not yet".into(), |p| format!("{} so far", percent(p)))
            },
            |g| final_words(g),
        );
        div()
            .id(("course", u64::try_from(id).unwrap_or_default()))
            .map(|d| ui::press(d, format!("{} {}", c.code, c.name), t))
            .cursor_pointer()
            .hover(|s| s.bg(t.subtle))
            .child(
                ui::row(t, last)
                    .py(px(6.))
                    .child(ui::badge(
                        c.icon_or_default(),
                        hue_of(c.hue.as_deref()),
                        24.,
                        t,
                    ))
                    .child(
                        div()
                            .w(px(104.))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(c.code.clone()),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .child(c.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(74.))
                            .flex_none()
                            .text_size(px(11.5))
                            .text_color(t.mute)
                            .child(screens::credits(c.credits)),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(result),
                    ),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Course(id)))))
    }

    pub(super) fn term_block(
        &self,
        term: &Term,
        list: &[Course],
        folds: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = term.id;
        let credits = grades::total(list.iter().map(|c| c.credits));
        let mut facts = Vec::new();
        if let (Some(s), Some(e)) = (term.starts, term.ends) {
            facts.push(format!(
                "{} to {}",
                s.format("%-d %b"),
                e.format("%-d %b %Y")
            ));
        }
        if let Some((a, b)) = term.exams {
            facts.push(format!(
                "exams {} to {}",
                a.format("%-d %b"),
                b.format("%-d %b")
            ));
        }
        if list.is_empty() {
            facts.push("no courses yet".into());
        } else {
            facts.extend([count(list.len(), "course"), screens::credits(credits)]);
        }
        let name = div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(term.name.clone());
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(if folds {
                // opened by hand from its row, so it closes the same way
                div()
                    .id(("unfold", u64::try_from(id).unwrap_or_default()))
                    .map(|d| ui::press(d, format!("Close {}", term.name), t))
                    .aria_expanded(true)
                    .min_h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(ui::ui_icon("chd", 15., t.faint))
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open.remove(&id);
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                name.into_any_element()
            })
            .when(Some(id) == self.current, |h| {
                h.child(ui::tag("Current", Some(crate::theme::Hue::Blue), t))
            })
            .child(facts_line(facts, t))
            .children(Self::grades_button(term, list, t, cx))
            .child(
                ui::ghost(
                    ("edit-term", u64::try_from(id).unwrap_or_default()),
                    Some("pen"),
                    "Edit",
                    t,
                )
                .on_click(cx.listener(move |this, _, w, cx| this.edit_term(id, w, cx))),
            )
            .child(
                ui::ghost(
                    ("add-in", u64::try_from(id).unwrap_or_default()),
                    Some("plus"),
                    "Add course",
                    t,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.add_course(id, w, cx);
                })),
            );
        let n = list.len();
        let mut block = div().flex().flex_col().gap(px(8.)).child(head);
        if n > 0 {
            block = block.child(
                ui::panel(t).children(
                    list.iter()
                        .enumerate()
                        .map(|(i, c)| self.course_row(c, i + 1 == n, t, cx)),
                ),
            );
        }
        block
    }

    pub(super) fn folded_term(
        term: &Term,
        list: &[Course],
        is_last: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = term.id;
        let gpa = study::gpa(&db(cx), list)
            .ok()
            .flatten()
            .map_or_else(String::new, |(s, g)| {
                format!("{} {}", s.word(), average(s, &g))
            });
        let credits = grades::total(list.iter().map(|c| c.credits));
        div()
            .id(("fold", u64::try_from(id).unwrap_or_default()))
            .map(|d| ui::press(d, format!("{} {}", term.year, term.name), t))
            .cursor_pointer()
            .child(
                ui::row(t, is_last)
                    .py(px(7.))
                    .child(ui::ui_icon("chr", 15., t.faint))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(term.name.clone()),
                    )
                    .child(
                        ui::muted(
                            format!(
                                "{} · {}",
                                count(list.len(), "course"),
                                screens::credits(credits)
                            ),
                            t,
                        )
                        .flex_grow(1.),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(gpa)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open.insert(id);
                cx.notify();
            }))
    }
}

/// Facts with a dot between them. In a narrow window the line breaks between two, never inside one.
fn facts_line(facts: Vec<String>, t: &BagelTheme) -> Div {
    let last = facts.len().saturating_sub(1);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_wrap()
        .gap_x(px(4.))
        .children(facts.into_iter().enumerate().map(|(i, fact)| {
            let dot = if i < last { " ·" } else { "" };
            ui::muted(format!("{fact}{dot}"), t).whitespace_nowrap()
        }))
}
