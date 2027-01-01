//! What sync changed: fields two computers changed at once, and what another computer removed,
//! with Restore.

use std::cell::RefCell;
use std::rc::Rc;

use bagel_core::sync::{self, Listed, Removed};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::stacked;
use crate::screens::cv::ask_first;
use crate::screens::settings::{Opt, SettingsPage, opt};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

/// How many of a list show before "Show all".
const FEW: usize = 8;

/// Both lists, read again only when `sync::lists_mark` says they changed.
#[derive(Default)]
pub struct Lists {
    read: RefCell<Option<([i64; 4], Rc<Both>)>>,
    all_conflicts: bool,
    all_removed: bool,
}

struct Both {
    conflicts: Vec<Listed>,
    removed: Vec<Removed>,
}

impl Lists {
    /// Back to the first few of each, and read again next time (a name may have changed).
    pub fn fold(&mut self) {
        *self = Self::default();
    }

    fn get(&self, conn: &bagel_core::rusqlite::Connection) -> bagel_core::Result<Rc<Both>> {
        let mark = sync::lists_mark(conn)?;
        let mut read = self.read.borrow_mut();
        if let Some((at, both)) = read.as_ref()
            && *at == mark
        {
            return Ok(both.clone());
        }
        let both = Rc::new(Both {
            conflicts: sync::conflicts(conn)?,
            removed: sync::removed(conn)?,
        });
        *read = Some((mark, both.clone()));
        Ok(both)
    }
}

/// "Show all 23", under a list cut short.
fn more(
    id: &'static str,
    n: usize,
    t: &BagelTheme,
    cx: &Context<SettingsPage>,
    show: fn(&mut Lists),
) -> gpui_kit::Stateful<Div> {
    ui::ghost(id, None, &format!("Show all {n}"), t).on_click(cx.listener(move |this, _, _, cx| {
        show(&mut this.sync.lists);
        cx.notify();
    }))
}

/// The page that shows what a conflict is about, for what has one.
fn page_of(c: &Listed) -> Option<Route> {
    let id = c.row?;
    match c.table.as_str() {
        "courses" => Some(Route::Course(id)),
        "assessments" => Some(Route::Assessment(id)),
        "library_items" => Some(Route::Library(Some(id))),
        "cv_entries" => Some(Route::Cv(CvAt::Record(id))),
        "applications" => Some(Route::Application(id)),
        _ => None,
    }
}

impl SettingsPage {
    pub(super) fn history(
        &self,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Opt> {
        let lists = &self.sync.lists;
        let both = match lists.get(&db(cx)) {
            Ok(both) => both,
            Err(e) => {
                let why = format!("The list of changes couldn't be read. {e}");
                return vec![opt("Changed by sync", why, div())];
            }
        };
        let mut out = Vec::new();
        let n = both.conflicts.len();
        if n > 0 {
            let shown = if lists.all_conflicts { n } else { FEW };
            let rows = both.conflicts.iter().take(shown).enumerate().map(|(i, c)| {
                let id = c.id;
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(ui::muted(
                        format!("{} ({})", c.says(), c.at.replace('T', " ")),
                        t,
                    )))
                    .when_some(page_of(c), |d, page| {
                        d.child(
                            ui::ghost(("open-changed", i), None, "Open", t)
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(page)))),
                        )
                    })
                    .when(c.usable, |d| {
                        d.child(
                            ui::ghost(("use-other", i), None, "Use the other", t).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let take = |c: &_| sync::use_other(c, id);
                                    let r = crate::undo::record("Other value used", cx, take);
                                    this.done(r, cx);
                                }),
                            ),
                        )
                    })
            });
            let list = div().flex().flex_col().gap(px(4.)).children(rows);
            let clear = cx.listener(|this, _, _, cx| {
                let r = sync::clear_conflicts(&db(cx));
                this.done(r, cx);
            });
            let buttons = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .when(shown < n, |d| {
                    d.child(more("more-conflicts", n, t, cx, |l| l.all_conflicts = true))
                })
                .child(ask_first(
                    "clear-conflicts",
                    "Clear the list",
                    format!("Clear all {n}? The replaced values aren't kept anywhere else."),
                    "Clear",
                    t,
                    window,
                    cx,
                    clear,
                ));
            out.push(stacked(
                "Conflicts",
                "Changed on two computers before they synced. Both keep the later change; the other is listed here. Use the other puts it back, here and there.",
                list.child(buttons),
            ));
        }
        let n = both.removed.len();
        if n > 0 {
            let shown = if lists.all_removed { n } else { FEW };
            let mut list = div().w_full().flex().flex_col().gap(px(6.));
            for (i, r) in both.removed.iter().take(shown).enumerate() {
                let id = r.id;
                let (title, about) = if r.name.is_empty() {
                    (r.what.clone(), String::new())
                } else {
                    (r.name.clone(), format!("{} · ", r.what))
                };
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_grow(1.).min_w_0().child(ui::title_detail(
                            title,
                            format!("{about}{}", r.at.replace('T', " ")),
                            t,
                        )))
                        .child(ui::ghost(("restore", i), None, "Restore", t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let r = sync::restore(&db(cx), id);
                                if let Ok(Some(note)) = &r {
                                    cx.emit(Nav::Say(note.clone().into()));
                                }
                                this.done(r.map(drop), cx);
                            }),
                        )),
                );
            }
            if shown < n {
                let all = more("more-removed", n, t, cx, |l| l.all_removed = true);
                list = list.child(div().flex().child(all));
            }
            out.push(stacked(
                "Changed by sync",
                "Removed on another computer in the last 30 days. Restore puts one back here and on the others, with all that went with it.",
                list,
            ));
        }
        out
    }
}
