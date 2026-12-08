//! Files kept inside the database, on a record, a letter or an application: a row each with
//! Open and Remove, and "Attach a file". Open writes a copy to a cache folder and opens that.

use bagel_core::cv::{self, Attachment, FileOwner};
use gpui_kit::{
    Context, Div, ParentElement as _, PathPromptOptions, StatefulInteractiveElement as _, Window,
};

use super::size;
use crate::screens::files::add_row;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// Reports the result of an attach or remove to the owning view.
pub type Done<V> = fn(&mut V, bagel_core::Result<()>, &mut Window, &mut Context<V>);

/// Opens a stored file with the system's app, from a copy in the cache folder.
fn open(id: i64, cx: &mut gpui_kit::App) -> bagel_core::Result<()> {
    let dir = std::env::temp_dir()
        .join("bagel-files")
        .join(id.to_string());
    let path = cv::write_attachment(&db(cx), id, &dir)?;
    cx.open_with_system(&path);
    Ok(())
}

pub fn files_panel<V: 'static>(
    owner: FileOwner,
    files: &[Attachment],
    t: &BagelTheme,
    cx: &mut Context<V>,
    done: Done<V>,
) -> Div {
    let mut p = ui::panel(t);
    for f in files {
        let id = f.id;
        p = p.child(
            ui::row(t, false)
                .child(ui::ui_icon("file", 15., t.faint))
                .child(ui::title_detail(
                    f.name.clone(),
                    format!("{} · kept inside Bagel", size(f.size)),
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
                        ("f-del", u64::try_from(id).unwrap_or_default()),
                        None,
                        "Remove",
                        t,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let r = cv::remove_attachment(&db(cx), id);
                        done(this, r, w, cx);
                    })),
                ),
        );
    }
    p.child(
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
                    let r = paths
                        .iter()
                        .try_for_each(|p| cv::attach_file(&conn, owner, p).map(|_| ()));
                    done(this, r, window, cx);
                })
                .ok();
            })
            .detach();
        })),
    )
}
