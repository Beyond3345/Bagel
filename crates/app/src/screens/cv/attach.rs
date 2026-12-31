//! Files kept inside the database, on a record, a letter or an application: a row each with
//! Open and Remove, and "Attach a file". Open shows a read-only copy in a private folder.

use bagel_core::cv::{self, Attachment, FileOwner};
use gpui_kit::{
    Context, Div, ExternalPaths, InteractiveElement as _, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window,
};

use super::{ask_first, size};
use crate::screens::files::add_row;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// Reports the result of an attach or remove to the owning view, which reads its files again even
/// after an error: some of several files may have been added.
pub type Done<V> = fn(&mut V, bagel_core::Result<()>, &mut Window, &mut Context<V>);

/// Where opened files are copied to: in Bagel's own folder, which only this user can read.
fn opened(cx: &gpui_kit::App) -> std::path::PathBuf {
    cx.global::<crate::root::DataDir>().0.join("opened")
}

/// Deletes the copies of files opened from the CV: they are readable even when the data is
/// encrypted, so they don't outlive the lock.
pub fn clear_opened(cx: &gpui_kit::App) {
    if let Err(e) = cv::clear_copies(&opened(cx)) {
        tracing::warn!(%e, "a copy of an opened file could not be deleted yet");
    }
}

/// Clears the copies now, at the start, and when Bagel quits.
pub fn keep_opened_private(cx: &gpui_kit::App) {
    clear_opened(cx);
    // before 1.0.0-beta.4 the copies went here, and stayed
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("bagel-files"));
    cx.on_app_quit(|cx| {
        clear_opened(cx);
        async {}
    })
    .detach();
}

/// Saves a file where the user says: it was only ever readable inside Bagel until then.
fn save_one<V: 'static>(
    id: i64,
    name: &str,
    window: &mut Window,
    cx: &mut Context<V>,
    done: Done<V>,
) {
    let home = std::env::home_dir().unwrap_or_default();
    let path = cx.prompt_for_new_path(&home.join("Downloads"), Some(name));
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(path))) = path.await else {
            return;
        };
        this.update_in(cx, |this, window, cx| {
            let r = cv::save_attachment(&db(cx), id, &path);
            done(this, r, window, cx);
        })
        .ok();
    })
    .detach();
}

fn save_all<V: 'static>(owner: FileOwner, window: &mut Window, cx: &mut Context<V>, done: Done<V>) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Save here".into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = paths.await else {
            return;
        };
        let Some(dir) = paths.into_iter().next() else {
            return;
        };
        this.update_in(cx, |this, window, cx| {
            let r = cv::save_attachments(&db(cx), owner, &dir).map(|_| ());
            done(this, r, window, cx);
        })
        .ok();
    })
    .detach();
}

/// Opens a read-only copy of a stored file with the system's app.
fn open(id: i64, cx: &mut gpui_kit::App) -> bagel_core::Result<()> {
    let path = cv::write_attachment(&db(cx), id, &opened(cx))?;
    cx.open_with_system(&path);
    Ok(())
}

pub fn files_panel<V: 'static>(
    owner: FileOwner,
    files: &[Attachment],
    t: &BagelTheme,
    window: &mut Window,
    cx: &mut Context<V>,
    done: Done<V>,
) -> Div {
    let mut p = ui::panel(t);
    for f in files {
        let id = f.id;
        let remove = cx.listener(move |this, _: &gpui_kit::ClickEvent, w, cx| {
            let r = crate::undo::record("File removed", cx, |c| cv::remove_attachment(c, id));
            done(this, r, w, cx);
        });
        p = p.child(
            ui::row(t, false)
                .child(ui::ui_icon("file", 15., t.faint))
                .child(ui::title_detail(
                    f.name.clone(),
                    format!("{} · kept inside Bagel, opens as a copy", size(f.size)),
                    t,
                ))
                .child(
                    ui::ghost(
                        ("f-open", u64::try_from(id).unwrap_or_default()),
                        None,
                        "Open",
                        t,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Err(e) = open(id, cx) {
                            done(this, Err(e), w, cx);
                        }
                    })),
                )
                .child(
                    ui::ghost(
                        ("f-save", u64::try_from(id).unwrap_or_default()),
                        None,
                        "Save a copy",
                        t,
                    )
                    .on_click({
                        let name = f.name.clone();
                        cx.listener(move |_, _, w, cx| save_one(id, &name, w, cx, done))
                    }),
                )
                .child(ask_first(
                    format!("f-del-{id}"),
                    "Remove",
                    String::new(),
                    "Remove",
                    t,
                    window,
                    cx,
                    remove,
                )),
        );
    }
    if files.len() > 1 {
        p = p.child(
            ui::row(t, false).justify_end().child(
                ui::ghost("f-save-all", None, "Save all to a folder", t)
                    .on_click(cx.listener(move |_, _, w, cx| save_all(owner, w, cx, done))),
            ),
        );
    }
    let fill = t.subtle;
    p.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(fill))
        .on_drop(
            cx.listener(move |this, dropped: &ExternalPaths, window, cx| {
                let r = cv::attach_files(&db(cx), owner, dropped.paths());
                done(this, r, window, cx);
            }),
        )
        .child(
            add_row("Attach a file", t).on_click(cx.listener(move |_, _, window, cx| {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some("Attach".into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = paths.await else {
                        return;
                    };
                    this.update_in(cx, |this, window, cx| {
                        let conn = db(cx);
                        let r = cv::attach_files(&conn, owner, &paths);
                        done(this, r, window, cx);
                    })
                    .ok();
                })
                .detach();
            })),
        )
}
