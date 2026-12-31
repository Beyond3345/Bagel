//! Hand in: choose the file, see what looks wrong with it, then open the hand-in page in a window
//! that can only give that file. Nothing is recorded until the student marks it submitted.

mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bagel_core::courses;
use bagel_core::handin::{self, Check, HandIn, Staged};
use bagel_core::{Error, Result};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, PathPromptOptions, Subscription, Window};

use super::AssessmentPage;
use crate::hand_browser;
use crate::root::{DataDir, is_locked};
use crate::shell::db;

/// Copies given to a hand-in page and not yet marked submitted, by assessment. Global, because the
/// hand-in window stays open while Bagel moves to another screen.
#[derive(Default)]
struct Out {
    /// With the file each copy was made from.
    staged: HashMap<i64, (Staged, PathBuf)>,
    /// The assessment the hand-in window was opened for.
    window: Option<i64>,
}
impl gpui_kit::Global for Out {}

/// Closes the hand-in window (Bagel is locking, or its file went in).
pub fn close_window(cx: &mut App) {
    cx.default_global::<Out>().window = None;
    // in a task: AppKit may call back into GPUI, which must not be in the middle of an update
    cx.spawn(async |_| hand_browser::close()).detach();
}

/// Forgets the copy that is out for this assessment.
pub(super) fn forget(id: i64, cx: &mut App) {
    let out = cx.default_global::<Out>();
    out.staged.remove(&id);
    if out.window == Some(id) {
        close_window(cx);
    }
}

/// Every "Mark submitted" goes through here, so a copy that is out is always recorded with it.
pub fn set_status(id: i64, status: &str, cx: &mut App) -> Result<()> {
    let a = courses::assessment(&db(cx), id)?;
    // a deadline or an exam is done, not submitted
    let done = a.takes_place() || courses::course(&db(cx), a.course_id)?.is_project();
    let what = match (status, done) {
        ("pending", true) => "Marked not done",
        ("pending", false) => "Marked not submitted",
        (_, true) => "Marked done",
        (_, false) => "Marked submitted",
    };
    let staged = cx.default_global::<Out>().staged.get(&id).cloned();
    match staged.filter(|_| status == "submitted") {
        Some((staged, _)) => {
            let dir = cx.global::<DataDir>().0.clone();
            crate::undo::record(what, cx, |c| handin::record(c, &dir, id, &staged))?;
            forget(id, cx);
            Ok(())
        }
        None => crate::undo::record(what, cx, |c| courses::set_status(c, id, status)),
    }
}

/// What the assessment page keeps about handing in.
#[derive(Default)]
pub(super) struct State {
    pub(super) info: HandIn,
    kept: Option<PathBuf>,
    pub panel: Option<Panel>,
}

impl State {
    pub fn load(&mut self, id: i64, cx: &App) -> Result<()> {
        let info = handin::get(&db(cx), id)?;
        // finding the kept copy reads the whole file, so only when the record changed
        if info != self.info {
            self.kept = handin::kept(&cx.global::<DataDir>().0, id, &info);
            self.info = info;
        }
        Ok(())
    }
}

pub(super) struct Panel {
    files: Vec<PathBuf>,
    chosen: Option<Check>,
    link: Entity<InputState>,
    /// Another assessment handed in on the page in `link`.
    same: Option<String>,
    copying: bool,
    _sub: Subscription,
}

impl AssessmentPage {
    /// Opens the panel again when a copy is still out, after coming back to this page.
    pub(super) fn resume_handin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let out = cx.default_global::<Out>().staged.get(&id);
        let Some(from) = out.map(|(_, from)| from.clone()) else {
            return;
        };
        self.toggle_handin(window, cx);
        if self.handin.panel.is_some() {
            // nobody asked for a file yet: one that is gone just leaves the list
            self.problem = None;
            if let Ok(check) = handin::check(&db(cx), id, &from) {
                self.set_chosen(check);
            }
        }
    }

    pub(super) fn toggle_handin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.handin.panel.take().is_some() {
            return;
        }
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let files = match handin::candidates(&db(cx), id) {
            Ok(files) => files,
            Err(e) => {
                self.problem = Some(e.into());
                return;
            }
        };
        let url = self.handin.info.url.clone().unwrap_or_default();
        let link = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Paste the link of the hand-in page")
                .default_value(url)
        });
        let sub = cx.subscribe(&link, |this, _, e: &InputEvent, cx| match e {
            InputEvent::Change => this.check_link(cx),
            InputEvent::PressEnter { .. } => {
                let r = this.save_link(cx).map(|_| ());
                this.done(r, cx);
            }
            // half a link is no error yet; the buttons say what is wrong with it
            InputEvent::Blur => drop(this.save_link(cx)),
            InputEvent::Focus => {}
        });
        // choosing is deliberate unless there is nothing to choose between
        let only = files.first().filter(|_| files.len() == 1).cloned();
        self.handin.panel = Some(Panel {
            files,
            chosen: None,
            link,
            same: None,
            copying: false,
            _sub: sub,
        });
        self.check_link(cx);
        if let Some(only) = only {
            self.choose(&only, cx);
        }
    }

    // ponytail: hashes on the main thread, a blink for a report. Move it to the background (it
    // needs the database) if people hand in files of several hundred MB.
    fn choose(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        match handin::check(&db(cx), id, path) {
            Ok(check) => self.set_chosen(check),
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn set_chosen(&mut self, check: Check) {
        let Some(panel) = self.handin.panel.as_mut() else {
            return;
        };
        if !panel.files.contains(&check.path) {
            panel.files.push(check.path.clone());
        }
        panel.chosen = Some(check);
        self.problem = None;
    }

    fn choose_other(cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            if let Some(p) = p.into_iter().next() {
                this.update(cx, |this, cx| this.choose(&p, cx)).ok();
            }
        })
        .detach();
    }

    fn check_link(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(panel)) = (&self.a, self.handin.panel.as_mut()) else {
            return;
        };
        let url = handin::parse_url(&panel.link.read(cx).value());
        // kept as soon as it is a whole link, so leaving the page can't lose it
        if let Ok(url) = &url
            && self.handin.info.url.as_ref() != Some(url)
            && handin::set_url(&db(cx), a.id, url).is_ok()
        {
            self.handin.info.url = Some(url.clone());
        }
        panel.same = url
            .and_then(|url| handin::same_page(&db(cx), a.id, &url))
            .unwrap_or_default();
        cx.notify();
    }

    /// Keeps the typed link with the assessment; an emptied box forgets it.
    fn save_link(&mut self, cx: &mut Context<Self>) -> Result<String> {
        let (Some(a), Some(panel)) = (&self.a, &self.handin.panel) else {
            return Ok(String::new());
        };
        let text = panel.link.read(cx).value().trim().to_owned();
        let url = if text.is_empty() {
            text
        } else {
            handin::parse_url(&text)?
        };
        if url != self.handin.info.url.as_deref().unwrap_or_default() {
            handin::set_url(&db(cx), a.id, &url)?;
            self.done(Ok(()), cx);
        }
        Ok(url)
    }

    /// Copies the chosen file alone, then opens the hand-in page: in Bagel's window, or in the
    /// system browser with the copy's folder beside it.
    fn open_page(&mut self, own_browser: bool, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        if self.handin.panel.as_ref().is_none_or(|p| p.copying) {
            return;
        }
        let r = (|| {
            let chosen = self.handin.panel.as_ref().and_then(|p| p.chosen.as_ref());
            let Some(file) = chosen.map(|c| c.path.clone()) else {
                return Err(Error::Rule("Choose the file to hand in first.".into()));
            };
            let url = self.save_link(cx)?;
            handin::parse_url(&url)?; // an empty box
            // again: it may have changed since it was chosen
            Ok((url, handin::check(&db(cx), a.id, &file)?))
        })();
        let (url, file) = match r {
            Ok((url, check)) => {
                let file = check.path.clone();
                if let Some(p) = self.handin.panel.as_mut() {
                    p.chosen = Some(check);
                    p.copying = true;
                }
                self.problem = None;
                (url, file)
            }
            Err(e) => return self.fail(e, cx),
        };
        cx.notify();
        let dir = cx.global::<DataDir>().0.clone();
        let id = a.id;
        cx.spawn(async move |this, cx| {
            // it may still offer the copy that is about to be replaced
            hand_browser::close();
            let staged = cx
                .background_spawn(async move { handin::stage(&dir, id, &file).map(|s| (s, file)) })
                .await;
            let problem = match staged {
                Ok((staged, from)) => {
                    let locked = cx.update(|cx| is_locked(cx));
                    let title = format!("Hand in {} · {}", staged.name, a.title);
                    let opened =
                        !own_browser && !locked && hand_browser::open(&url, &staged.path, &title);
                    cx.update(|cx| {
                        if !opened && !locked {
                            cx.open_url(&url);
                            cx.reveal_path(&staged.path);
                        }
                        let out = cx.default_global::<Out>();
                        out.window = opened.then_some(id);
                        out.staged.insert(id, (staged, from));
                    });
                    None
                }
                Err(e) => Some(e),
            };
            this.update(cx, |this, cx| {
                if let Some(p) = this.handin.panel.as_mut() {
                    p.copying = false;
                }
                if let Some(e) = problem {
                    this.fail(e, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
