//! A sheet over the whole window for what must be read: a new recovery key, what a restore did,
//! and which copies of the data stay readable after encrypting.

use std::path::PathBuf;

use bagel_core::lock::Secret;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, EventEmitter, FocusHandle, FontWeight, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::screens::files::short_path;
use crate::sheet;
use crate::theme::BagelTheme;
use crate::ui;

pub struct Closed;

#[derive(Default)]
pub struct Told {
    title: &'static str,
    lines: Vec<String>,
    /// Files to look at, each with "Show".
    copies: Vec<PathBuf>,
    /// A recovery key, shown this once.
    key: Option<Secret>,
    /// Whether the key's file was written: where, or why not.
    saved: Option<Result<String, String>>,
    focus: Option<FocusHandle>,
}

impl EventEmitter<Closed> for Told {}

impl Told {
    pub fn new(title: &'static str, lines: Vec<String>) -> Self {
        Self {
            title,
            lines,
            ..Self::default()
        }
    }

    pub fn with_copies(mut self, copies: Vec<PathBuf>) -> Self {
        self.copies = copies;
        self
    }

    pub fn recovery_key(key: Secret) -> Self {
        Self {
            key: Some(key),
            ..Self::new(
                "Your recovery key",
                vec!["This key opens Bagel if you forget your password. It is shown only now. Save it to a file you keep elsewhere, or write it down.".into()],
            )
        }
    }

    /// After encrypting again under a new key.
    pub fn renewed(recovery: Secret) -> Self {
        let mut told = Self::recovery_key(recovery);
        told.title = "Your new recovery key";
        told.lines.insert(0, "Your data has a new key, so older backups and their passwords no longer open it. Your password stays the same. The recovery key you had stopped working for it; older backups still open with what they were made with.".into());
        told
    }

    /// After encryption is turned on.
    pub fn encrypted(copies: Vec<PathBuf>) -> Self {
        let mut told = Self::readable(copies);
        told.title = "The data file is encrypted";
        told
    }

    /// The copies of the data anyone can still read.
    pub fn readable(copies: Vec<PathBuf>) -> Self {
        let lines = if copies.is_empty() {
            vec![
                "No readable copies were found in Bagel's data folder or your backup folder."
                    .into(),
            ]
        } else {
            vec![
                "These copies can still be read without a password. Bagel doesn't delete them: remove the ones you don't need. Handed-in files are never encrypted, because a browser has to read them.".into(),
                "Backups in other folders, or already in a cloud drive's history, aren't listed.".into(),
            ]
        };
        Self::new("Readable copies", lines).with_copies(copies)
    }

    /// Whether it shows a recovery key that isn't in a file yet.
    pub fn holds_key(&self) -> bool {
        self.key.is_some() && !matches!(self.saved, Some(Ok(_)))
    }

    #[cfg(test)]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    fn save_key(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.key.clone() else { return };
        let home = std::env::home_dir().unwrap_or_default();
        let path = cx.prompt_for_new_path(&home, Some("Bagel recovery key.txt"));
        cx.spawn_in(window, async move |this, cx| {
            let saved = match path.await {
                Ok(Ok(Some(p))) => {
                    match std::fs::write(&p, format!("Bagel recovery key\n{}\n", key.as_str())) {
                        Ok(()) => Ok(format!("Saved as {}.", short_path(&p))),
                        Err(e) => Err(format!(
                            "The key was not saved: {e}. Choose another place, or write the key down."
                        )),
                    }
                }
                Ok(Err(e)) => Err(format!(
                    "The save window could not open: {e}. Write the key down."
                )),
                // cancelled
                _ => return,
            };
            this.update(cx, |this, cx| {
                this.saved = Some(saved);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn key_box(key: &Secret, t: &BagelTheme) -> Div {
        div()
            .p(px(10.))
            .rounded(px(8.))
            .bg(t.subtle)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(15.))
            .child(key.as_str().to_owned())
    }
}

impl Render for Told {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let focus = self
            .focus
            .get_or_insert_with(|| {
                // once: the page underneath may not get the keys
                let f = cx.focus_handle();
                window.focus(&f, cx);
                f
            })
            .clone();
        let is_key = self.key.is_some();
        let body = sheet::body()
            .children(self.lines.iter().map(|l| ui::muted(l.clone(), &t)))
            .children(self.key.as_ref().map(|k| Self::key_box(k, &t)))
            .children(self.copies.iter().enumerate().map(|(i, p)| {
                let path = p.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .child(short_path(p)),
                    )
                    .child(
                        ui::ghost(("show-copy", i), Some("folder"), "Show", &t)
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
            }))
            .children(self.saved.as_ref().map(|s| match s {
                Ok(done) => ui::muted(done.clone(), &t),
                Err(e) => sheet::error(e.clone(), &t),
            }))
            .child(
                sheet::buttons()
                    .when(is_key, |d| {
                        d.child(
                            ui::ghost("key-save", Some("file"), "Save to file", &t)
                                .on_click(cx.listener(|this, _, w, cx| this.save_key(w, cx))),
                        )
                    })
                    .child(
                        ui::button(
                            "told-done",
                            None,
                            if is_key { "I have saved it" } else { "Done" },
                            &t,
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Closed))),
                    ),
            );
        // Escape doesn't close a recovery key: it can't be shown again
        let me = cx.entity();
        let escape = (!is_key).then_some(move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |_, cx| cx.emit(Closed));
        });
        sheet::sheet(self.title, body, &focus, escape, &t, cx)
    }
}
