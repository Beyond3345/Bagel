//! The course's Library material: items used in this course or its assessments, and the picker
//! that links more.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement as _, ParentElement,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use bagel_core::links::Owner;

use super::CoursePage;
use crate::screens::library;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

/// Library items shown at once in the picker.
const SHOWN: usize = 12;

impl CoursePage {
    pub(super) fn open_library_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.all_library = match bagel_core::library::items(&db(cx)) {
            Ok(all) => all,
            Err(e) => return self.fail(e, cx),
        };
        self.lib_search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.tab = super::Tab::Library;
        self.pick_library = true;
        self.search_library(cx);
    }

    /// Finds what the Library's own search finds.
    pub(super) fn search_library(&mut self, cx: &mut Context<Self>) {
        let query = self.lib_search.read(cx).value();
        match bagel_core::library::matching(&db(cx), &query) {
            Ok(hits) => self.lib_hits = hits,
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    /// Library items used in this course or its assessments; a click opens the item in the Library.
    pub(super) fn material_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut p = ui::panel(t);
        if self.material.is_empty() {
            p = p.child(ui::row(t, false).child(ui::muted(
                "Nothing from the Library is linked to this course yet.",
                t,
            )));
        }
        let cid = self.id();
        for (i, it) in self.material.iter().enumerate() {
            let id = it.id;
            let detail = [
                it.creators.clone(),
                it.year.map(|y| y.to_string()),
                Some(library::kind_name(&it.kind)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            p = p.child(
                ui::row(t, false)
                    .child(
                        div()
                            .id(("material", i))
                            .map(|d| ui::press(d, it.title.clone(), t))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .flex_grow(1.)
                            .min_w_0()
                            .cursor_pointer()
                            .child(ui::icon(library::kind_icon(&it.kind), 15., t.faint))
                            .child(ui::title_detail(it.title.clone(), detail, t))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Nav::Go(Route::Library(Some(id))));
                            })),
                    )
                    .child(if let Some(work) = self.only_by.get(&id) {
                        // only that page can unlink it
                        ui::muted(format!("From {work}"), t)
                            .max_w(px(180.))
                            .truncate()
                            .into_any_element()
                    } else {
                        ui::ghost(("unlink-mat", i), None, "Unlink", t)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let r = crate::undo::record("Unlinked", cx, |c| {
                                    bagel_core::library::remove_use(c, id, Owner::Course(cid))
                                });
                                this.done(r, cx);
                            }))
                            .into_any_element()
                    }),
            );
        }
        p = p.child(
            div()
                .id("course-add-lib")
                .map(|d| ui::press(d, "Add from Library", t))
                .cursor_pointer()
                .hover(|s| s.bg(t.subtle))
                .child(
                    ui::row(t, true)
                        .child(ui::ui_icon("plus", 15., t.faint))
                        .child(div().text_color(t.faint).child("Add from Library")),
                )
                .on_click(cx.listener(|this, _, w, cx| this.open_library_picker(w, cx))),
        );
        if !self.pick_library {
            return p;
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(p)
            .child(self.library_picker(cid, t, cx))
    }

    fn library_picker(&self, cid: i64, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let linked: std::collections::HashSet<i64> = self.material.iter().map(|i| i.id).collect();
        let choices: Vec<&bagel_core::library::Item> = self
            .all_library
            .iter()
            .filter(|it| !linked.contains(&it.id))
            .filter(|it| (self.lib_hits.as_ref()).is_none_or(|h| h.contains(&it.id)))
            .collect();
        let picker = ui::panel(t).p(px(12.)).gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_grow(1.).child(Input::new(&self.lib_search)))
                .child(
                    ui::ghost("close-lib-pick", None, "Close", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.pick_library = false;
                            cx.notify();
                        },
                    )),
                ),
        );
        if choices.is_empty() {
            return picker.child(ui::muted(
                if self.all_library.is_empty() {
                    "Your Library is empty. Add an item in Library first."
                } else if self.lib_hits.is_none() {
                    "Every Library item is already linked to this course."
                } else {
                    "No unlinked Library item matches that search."
                },
                t,
            ));
        }
        let found = choices.len();
        let count = found.min(SHOWN);
        let more = (found > count).then(|| {
            ui::muted(
                format!("{} more. Type to narrow the list.", found - count),
                t,
            )
        });
        let mut list = ui::panel(t);
        for (idx, it) in choices.into_iter().take(SHOWN).enumerate() {
            let item_id = it.id;
            let sub = [
                it.creators.clone(),
                it.year.map(|y| y.to_string()),
                Some(library::kind_name(&it.kind)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            list = list.child(
                ui::row(t, idx + 1 == count)
                    .child(ui::icon(library::kind_icon(&it.kind), 15., t.faint))
                    .child(ui::title_detail(it.title.clone(), sub, t))
                    .child(
                        ui::button(("pick-lib-it", idx), Some("plus"), "Add", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let res = bagel_core::library::add_use(
                                    &db(cx),
                                    item_id,
                                    Owner::Course(cid),
                                    None,
                                );
                                this.done(res, cx);
                            }),
                        ),
                    ),
            );
        }
        picker.child(list).children(more)
    }
}
