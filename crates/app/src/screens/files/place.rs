//! Putting a file into a course's folder while the window stays free.

use std::path::Path;

use bagel_core::files::Placing;
use bagel_core::rusqlite::Connection;
use gpui_kit::{AppContext as _, AsyncApp, Context, EventEmitter, SharedString, Window};

use crate::shell::{Db, Nav, db};

/// `files::place` without holding the window while the file is copied, then `save` for what points
/// at it. That is finished even when the page has gone meanwhile; `done` is not.
pub fn place_then<V: EventEmitter<Nav>, T: 'static>(
    placing: Placing,
    window: &mut Window,
    cx: &mut Context<V>,
    save: impl FnOnce(&Connection, &Path) -> bagel_core::Result<T> + 'static,
    done: impl FnOnce(&mut V, bagel_core::Result<T>, &mut Window, &mut Context<V>) + 'static,
) {
    cx.emit(Nav::Say("Putting the file in its folder…".into()));
    cx.spawn_in(window, async move |this, cx| {
        let work = placing.clone();
        let carried = cx.background_spawn(async move { work.carry() }).await;
        let app: &mut AsyncApp = cx;
        let r = carried.and_then(|dest| {
            app.update(|cx| {
                if !cx.has_global::<Db>() {
                    // locked meanwhile
                    placing.put_back(&dest)?;
                    return Err(bagel_core::Error::Rule(
                        "Bagel was locked, so the file is where it was. Try again.".into(),
                    ));
                }
                let conn = db(cx);
                placing.keep(&conn, &dest)?;
                save(&conn, &dest).map_err(|e| placing.undo(&conn, e, &dest))
            })
        });
        if let Err(e) = &r {
            tracing::error!(original = e.original(), "a file wasn't put in its folder");
        }
        this.update_in(cx, |this, window, cx| {
            cx.emit(Nav::Say(SharedString::default()));
            done(this, r, window, cx);
        })
        .ok();
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use bagel_core::courses::{self, CourseInput};
    use bagel_core::{Error, files};
    use gpui_kit::{Empty, IntoElement, Render, TestAppContext};

    use super::*;

    struct Page(Option<bool>);
    impl EventEmitter<Nav> for Page {}
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Empty
        }
    }

    /// What is saved about a file and where the file is agree, whatever happened while it moved.
    #[gpui_kit::test]
    fn a_file_and_its_record_stay_together(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("bagel-place-then-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("uni")).unwrap();
        let c = bagel_core::db::open_in_memory().unwrap();
        let term = courses::add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
        let soil = CourseInput {
            code: "SOIL1001".into(),
            name: "Soil".into(),
            credits: 3.0,
            ..Default::default()
        };
        let course = courses::add_course(&c, term, &soil).unwrap();
        files::turn_on(&c, &dir.join("uni"), &files::ENGLISH.map(String::from)).unwrap();
        let conn = Rc::new(c);

        for case in ["open", "closed", "refused", "locked"] {
            let file = dir.join(format!("{case}.pdf"));
            std::fs::write(&file, b"x").unwrap();
            let placing = files::placing(&conn, &file, course, "Labs", true).unwrap();
            cx.update(|cx| cx.set_global(Db(conn.clone())));
            let (page, window) = cx.add_window_view(|_, _| Page(None));
            page.update_in(window, |_, window, cx| {
                let key = format!("ui.{case}");
                let save = move |c: &Connection, dest: &Path| {
                    if case == "refused" {
                        return Err(Error::Rule("Refused.".into()));
                    }
                    bagel_core::settings::set(c, &key, Some(&dest.to_string_lossy()))
                };
                place_then(placing, window, cx, save, |p, r, _, _| {
                    p.0 = Some(r.is_ok());
                });
                if case == "closed" {
                    window.remove_window();
                }
                if case == "locked" {
                    cx.remove_global::<Db>();
                }
            });
            window.run_until_parked();
            let saved = bagel_core::settings::get(&conn, &format!("ui.{case}")).unwrap();
            let kept = matches!(case, "open" | "closed");
            assert_eq!(
                saved.is_some_and(|p| Path::new(&p).is_file()),
                kept,
                "{case}"
            );
            assert_eq!(file.exists(), !kept, "{case}");
            if case != "closed" {
                assert_eq!(page.read_with(window, |p, _| p.0), Some(kept), "{case}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
