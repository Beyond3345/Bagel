//! In the edit panel: whether an assessment counts by itself, as a bonus, or among the best few.

use std::collections::BTreeSet;

use bagel_core::Error;
use bagel_core::courses::{self, Assessment, Counts};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::AssessmentPage;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

const BEST: usize = 2;

/// What the edit panel holds about it.
pub(super) struct Counting {
    /// 0: by itself, 1: a bonus, `BEST`: of a group.
    how: usize,
    /// The group's name, and how many of it count.
    group: [Entity<InputState>; 2],
    /// The others in the group.
    with: BTreeSet<i64>,
    /// The course's other work, to choose from.
    others: Vec<Assessment>,
}

/// How it is saved, as the form compares it: how, the group's name, how many count, the others.
pub(super) fn texts(a: &Assessment, cx: &App) -> [String; 4] {
    if a.bonus {
        return ["1".into(), String::new(), String::new(), String::new()];
    }
    let (Some(name), Some(keep)) = (a.best_group.clone(), a.keep_best) else {
        return ["0".into(), String::new(), String::new(), String::new()];
    };
    let list = courses::assessments(&db(cx), a.course_id).unwrap_or_default();
    let with = (list.iter())
        .filter(|x| x.id != a.id && x.best_group == a.best_group)
        .map(|x| x.id);
    [
        BEST.to_string(),
        name,
        keep.to_string(),
        joined(&with.collect()),
    ]
}

fn joined(ids: &BTreeSet<i64>) -> String {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    ids.join(",")
}

fn ids(text: &str) -> impl Iterator<Item = i64> {
    text.split(',').filter_map(|id| id.parse().ok())
}

/// The four texts as what is saved.
pub(super) fn read(how: &str, name: String, keep: &str, with: &str) -> bagel_core::Result<Counts> {
    Ok(match how {
        "1" => Counts::Bonus,
        "2" => Counts::Best {
            name,
            keep: keep.parse().map_err(|_| {
                Error::Rule("Enter how many of the group count: a whole number, 1 or more.".into())
            })?,
            with: ids(with).collect(),
        },
        _ => Counts::Each,
    })
}

impl Counting {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AssessmentPage>) -> Self {
        let group =
            ["Quizzes", "8"].map(|hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint)));
        Self {
            how: 0,
            group,
            with: BTreeSet::new(),
            others: Vec::new(),
        }
    }

    pub(super) fn open(
        &mut self,
        a: &Assessment,
        window: &mut Window,
        cx: &mut Context<AssessmentPage>,
    ) {
        let [how, name, keep, with] = texts(a, cx);
        self.how = how.parse().unwrap_or_default();
        self.with = ids(&with).collect();
        for (input, v) in self.group.iter().zip([name, keep]) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.others = courses::assessments(&db(cx), a.course_id).unwrap_or_default();
        self.others.retain(|x| x.id != a.id);
    }

    pub(super) fn texts(&self, cx: &App) -> [String; 4] {
        let [name, keep] = [0, 1].map(|i| {
            if self.how == BEST {
                self.group[i].read(cx).value().trim().to_owned()
            } else {
                String::new()
            }
        });
        let with = if self.how == BEST {
            joined(&self.with)
        } else {
            String::new()
        };
        [self.how.to_string(), name, keep, with]
    }
}

impl AssessmentPage {
    /// Another way to count. A new group starts with the work of the same kind.
    fn count_as(&mut self, how: usize, window: &mut Window, cx: &mut Context<Self>) {
        let counts = &mut self.counts;
        counts.how = how;
        if how == BEST && counts.with.is_empty() {
            let kind = courses::KINDS[self.kind];
            let same = |x: &&Assessment| x.kind == kind && x.best_group.is_none() && !x.bonus;
            counts.with = counts.others.iter().filter(same).map(|x| x.id).collect();
            let [name, keep] = &counts.group;
            if name.read(cx).value().is_empty() {
                name.update(cx, |s, cx| s.set_value(ui::kind_word(kind), window, cx));
            }
            keep.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    pub(super) fn counts_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let counts = &self.counts;
        let me = cx.entity();
        let about = match counts.how {
            0 => return self.counts_row(t, cx),
            1 => "Its marks come on top: the other weights still add up to 100%.",
            _ => {
                "The weight is what one of them counts. Those at 0% get the same weight. The lowest marks beyond the best few are left out."
            }
        };
        let chips = counts.others.iter().map(|x| {
            let (id, on) = (x.id, counts.with.contains(&x.id));
            let me = me.clone();
            let key = ("in-group", u64::try_from(id).unwrap_or_default());
            ui::check(div().id(key), on, x.title.clone(), t)
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(9.))
                .min_h(px(28.))
                .max_w(px(220.))
                .rounded(px(99.))
                .border_1()
                .text_size(px(11.5))
                .cursor_pointer()
                .border_color(if on { t.line_strong } else { t.line })
                .text_color(if on { t.text } else { t.mute })
                .hover(|s| s.bg(t.subtle))
                .when(on, |d| {
                    d.bg(t.subtle).child(ui::ui_icon("check", 12., t.mute))
                })
                .child(div().min_w_0().truncate().child(x.title.clone()))
                .on_click(move |_, _, cx| {
                    me.update(cx, |this, cx| {
                        if !this.counts.with.remove(&id) {
                            this.counts.with.insert(id);
                        }
                        cx.notify();
                    });
                })
        });
        let chips: Vec<_> = chips.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.counts_row(t, cx))
            .child(ui::muted(about, t))
            .when(counts.how == BEST, |d| {
                d.child(div().flex().flex_wrap().gap(px(6.)).children(chips))
            })
    }

    /// The choice, and beside it the group's name and number.
    fn counts_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let counts = &self.counts;
        let me = cx.entity();
        let [name, keep] = &counts.group;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(ui::muted("Counts", t))
            .child(ui::seg(
                "edit-counts",
                &["By its weight", "As a bonus", "If among the best"],
                counts.how,
                t,
                move |i, window, cx| me.update(cx, |this, cx| this.count_as(i, window, cx)),
            ))
            .when(counts.how == BEST, |r| {
                r.child(div().w(px(56.)).child(Input::new(keep)))
                    .child(ui::muted(format!("of {} in", counts.with.len() + 1), t))
                    .child(div().w(px(130.)).child(Input::new(name)))
            })
    }
}
