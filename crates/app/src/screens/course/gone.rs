//! The course's folder isn't where Bagel has it: choosing the real one, or making a new one.

use std::path::{Path, PathBuf};

use bagel_core::{files, sync};
use gpui_kit::{
    Context, Div, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::CoursePage;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

/// `Y1T2/COMP1080`: a folder as it is called inside the University folder.
pub(super) fn in_root(root: Option<&Path>, dir: &Path) -> PathBuf {
    root.and_then(|r| dir.strip_prefix(r).ok())
        .unwrap_or(dir)
        .to_path_buf()
}

impl CoursePage {
    fn take_folder(&mut self, dir: &Path, cx: &mut Context<Self>) {
        let r = files::choose_folder(&db(cx), self.id(), dir);
        let ok = r.is_ok();
        self.done(r, cx);
        if ok {
            cx.emit(Nav::Say("The course has its folder again.".into()));
        }
    }

    fn pick_folder(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            let Some(p) = p.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| this.take_folder(&p, cx)).ok();
        })
        .detach();
    }

    /// Shown in place of the folder bar, and on the Lectures and Tutorials tabs, while the
    /// course's folder isn't there.
    pub(super) fn gone_bar(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let conn = db(cx);
        let gone = files::gone(&conn, self.id()).ok()??;
        let root = files::root(&conn).ok().flatten();
        let name = in_root(root.as_deref(), &gone);
        // the drive may still be bringing it, so making another isn't the first thing offered
        let said = if sync::is_on(&conn).unwrap_or(false) {
            format!(
                "The folder {} isn't on this computer yet. Your drive may still be bringing it. If it was renamed or moved, choose it.",
                name.display()
            )
        } else {
            format!(
                "The folder {} isn't there. Choose it, or make a new one.",
                name.display()
            )
        };
        let mut row = div().flex().flex_wrap().items_center().gap(px(8.));
        // read again at each drawing, but only while the folder is missing
        let found = files::stray_folders(&conn, self.id()).unwrap_or_default();
        for (i, dir) in found.into_iter().enumerate() {
            let at = in_root(root.as_deref(), &dir);
            let label = if dir.parent() == gone.parent() {
                format!("Use {}", at.display())
            } else {
                format!("Move {} here", at.display())
            };
            row = row.child(
                ui::ghost(("stray-folder", i), Some("folder"), &label, t)
                    .on_click(cx.listener(move |this, _, _, cx| this.take_folder(&dir, cx))),
            );
        }
        Some(
            ui::panel(t)
                .p(px(10.))
                .gap(px(8.))
                .child(ui::muted(said, t))
                .child(
                    row.child(
                        ui::ghost("choose-folder", Some("folder"), "Choose folder", t)
                            .on_click(cx.listener(|_, _, w, cx| Self::pick_folder(w, cx))),
                    )
                    .child(
                        ui::ghost("make-folder", Some("plus"), "Make a new one", t).on_click(
                            cx.listener(|this, _, _, cx| {
                                let r = files::ensure_course(&db(cx), this.id());
                                this.done(r.map(|_| ()), cx);
                            }),
                        ),
                    ),
                ),
        )
    }
}
