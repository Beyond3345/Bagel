//! Hand in: choose the files, see what looks wrong with them, then open the hand-in page in a window
//! that can only give those files. Nothing is recorded until the student marks it submitted.

mod view;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bagel_core::courses;
use bagel_core::handin::{self, Check, HandIn};
use bagel_core::{Error, Result};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Window};

use super::AssessmentPage;
use crate::hand_browser;
use crate::root::{DataDir, is_locked};
use crate::shell::{Db, db};
use crate::ui;
use crate::window::with_main;

/// The assessment the hand-in window was opened for. Global, because that window stays open while
/// Bagel moves to another screen.
#[derive(Default)]
struct OpenFor(Option<i64>);
impl gpui_kit::Global for OpenFor {}

/// Assessments whose copies are being made, also after their page is left.
#[derive(Default)]
struct Copying(HashSet<i64>);
impl gpui_kit::Global for Copying {}

fn copying(id: i64, cx: &App) -> bool {
    cx.try_global::<Copying>()
        .is_some_and(|c| c.0.contains(&id))
}

/// Closes the hand-in window (Bagel is locking, or its file went in).
pub fn close_window(cx: &mut App) {
    cx.default_global::<OpenFor>().0 = None;
    // in a task: AppKit may call back into GPUI, which must not be in the middle of an update
    cx.spawn(async |_| hand_browser::close()).detach();
}

/// Closes the hand-in window if it is this assessment's.
pub(super) fn close_for(id: i64, cx: &mut App) {
    if cx.default_global::<OpenFor>().0 == Some(id) {
        close_window(cx);
    }
}

/// Forgets the copies that are out for this assessment.
pub(super) fn forget(id: i64, cx: &mut App) {
    close_for(id, cx);
    if let Err(e) = handin::forget_out(&db(cx), id) {
        tracing::error!(
            original = e.original(),
            "the copies that are out aren't forgotten"
        );
    }
}

/// Every "Mark submitted" goes through here, so copies that are out are always recorded with
/// it.
pub fn set_status(id: i64, status: &str, cx: &mut App) -> Result<()> {
    let a = courses::assessment(&db(cx), id)?;
    // a deadline or an exam is done, not submitted
    let done = a.takes_place() || courses::course(&db(cx), a.course_id)?.is_project();
    let dir = cx.global::<DataDir>().0.clone();
    let out = match status {
        "submitted" => handin::out(&db(cx), &dir, id)?,
        _ => None,
    };
    let what = match (status, done) {
        ("pending", true) => "Marked not done",
        ("pending", false) => "Marked not submitted",
        // they may have been out since another day, and this may be Today
        (_, true) if out.is_some() => "Marked done, with a copy of what went in",
        (_, false) if out.is_some() => "Marked submitted, with a copy of what went in",
        (_, true) => "Marked done",
        (_, false) => "Marked submitted",
    };
    match out {
        Some(out) => {
            crate::undo::record(what, cx, |c| handin::record(c, &dir, id, &out.files))?;
            forget(id, cx);
            // undone: the next "Mark submitted" is about these files again
            crate::undo::also(cx, move |cx| {
                if let Err(e) = handin::put_back_out(&db(cx), &dir, id, &out.files) {
                    tracing::error!(original = e.original(), "the copies aren't out again");
                }
            });
            Ok(())
        }
        None => crate::undo::record(what, cx, |c| courses::set_status(c, id, status)),
    }
}

/// What the assessment page keeps about handing in.
#[derive(Default)]
pub(super) struct State {
    pub(super) info: HandIn,
    kept: Vec<PathBuf>,
    /// The copies a page was given and that aren't marked submitted yet, also from before Bagel
    /// was last closed.
    pub(super) out: Option<handin::Out>,
    /// The newest hand-in page kept as a PDF, and when.
    receipt: Option<(PathBuf, String)>,
    pub panel: Option<Panel>,
}

impl State {
    pub fn load(&mut self, id: i64, cx: &App) -> Result<()> {
        let dir = &cx.global::<DataDir>().0;
        let info = handin::get(&db(cx), id)?;
        self.out = handin::out(&db(cx), dir, id)?;
        self.receipt = handin::receipt(dir, id);
        // finding the kept copies reads them whole, so only when the record changed
        if info != self.info {
            self.kept = handin::kept(dir, id, &info);
            self.info = info;
        }
        Ok(())
    }
}

pub(super) struct Panel {
    files: Vec<PathBuf>,
    /// Files found and not listed.
    more: usize,
    pub(super) chosen: Vec<Check>,
    /// The list of files is open to add one more to the chosen ones.
    adding: bool,
    link: Entity<InputState>,
    /// Another assessment handed in on the page in `link`.
    same: Option<String>,
    _sub: Subscription,
}

impl Panel {
    fn paths(&self) -> Vec<PathBuf> {
        self.chosen.iter().map(|c| c.path.clone()).collect()
    }

    fn add(&mut self, check: Check) {
        if !self.files.contains(&check.path) {
            self.files.push(check.path.clone());
        }
        self.chosen.push(check);
        self.adding = false;
    }
}

impl AssessmentPage {
    /// Opens the panel again when copies are still out, after coming back to this page or starting
    /// Bagel again.
    pub(super) fn resume_handin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(a), Some(out)) = (&self.a, self.handin.out.clone()) else {
            return;
        };
        let id = a.id;
        self.toggle_handin(window, cx);
        if self.handin.panel.is_some() {
            // nobody asked for a file yet: when one is gone, the list shows what there is
            self.problem = None;
            let files: Result<Vec<Check>> = (out.files.iter())
                .map(|f| handin::check(&db(cx), id, &f.from))
                .collect();
            if let (Ok(files), Some(panel)) = (files, self.handin.panel.as_mut()) {
                panel.chosen.clear();
                for c in files {
                    panel.add(c);
                }
            }
        }
    }

    /// "Hand in" on Today or a course page: here with the panel open.
    pub fn hand_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handin.panel.is_none() {
            self.toggle_handin(window, cx);
        }
    }

    fn receipt_kept(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.a.as_ref().is_some_and(|a| a.id == id) {
            self.handin.receipt = handin::receipt(&cx.global::<DataDir>().0, id);
            cx.notify();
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
        let (files, more) = match handin::candidates(&db(cx), id) {
            Ok(found) => found,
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
        // choosing is deliberate unless there is nothing to choose between, and nothing wrong with it
        let only = files.first().filter(|_| files.len() == 1).cloned();
        self.handin.panel = Some(Panel {
            files,
            more,
            chosen: Vec::new(),
            adding: false,
            link,
            same: None,
            _sub: sub,
        });
        self.check_link(cx);
        let check = only.map(|only| handin::check(&db(cx), id, &only));
        match (check, self.handin.panel.as_mut()) {
            (Some(Ok(check)), Some(panel)) if check.warnings.is_empty() => panel.add(check),
            (Some(Err(e)), _) => self.fail(e, cx),
            _ => {}
        }
    }

    // ponytail: hashes on the main thread, a blink for a report. Move it to the background (it
    // needs the database) if people hand in files of several hundred MB.
    /// Adds the file to the chosen ones. Returns whether it could.
    fn choose(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let (Some(a), Some(panel)) = (&self.a, self.handin.panel.as_mut()) else {
            return false;
        };
        if panel.chosen.iter().any(|c| c.path == path) {
            panel.adding = false;
            cx.notify();
            return true;
        }
        let mut all = panel.paths();
        all.push(path.to_path_buf());
        let r = handin::same_name(&all).and_then(|()| handin::check(&db(cx), a.id, path));
        cx.notify();
        match r {
            Ok(check) => {
                panel.add(check);
                self.problem = None;
                true
            }
            Err(e) => {
                self.fail(e, cx);
                false
            }
        }
    }

    fn choose_other(window: &Window, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        crate::pick::many(true, "Choose", window, cx, move |paths, window, cx| {
            // up to the first that can't go in, which the page then explains
            let chosen = me.update(cx, |this, cx| paths.iter().all(|p| this.choose(p, cx)));
            if chosen.is_err() {
                crate::pick::unused(window, cx);
            }
        });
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

    /// Copies the chosen files alone, then opens the hand-in page: in Bagel's window, or in the
    /// system browser with the copies' folder beside it.
    fn open_page(&mut self, own_browser: bool, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        if self.handin.panel.is_none() || copying(a.id, cx) {
            return;
        }
        let files = self.handin.panel.as_ref().map_or_default(Panel::paths);
        let r = (|| {
            if hand_browser::uploading() {
                return Err(Error::Rule(
                    "The hand-in window may still be uploading a file. Wait for its page's receipt, close that window, then try again."
                        .into(),
                ));
            }
            if files.is_empty() {
                return Err(Error::Rule("Choose the file to hand in first.".into()));
            }
            let url = self.save_link(cx)?;
            handin::parse_url(&url)?; // an empty box
            // again: they may have changed since they were chosen
            let check = |f: &PathBuf| handin::check(&db(cx), a.id, f);
            Ok((url, files.iter().map(check).collect::<Result<Vec<_>>>()?))
        })();
        let url = match r {
            Ok((url, checks)) => {
                if let Some(p) = self.handin.panel.as_mut() {
                    p.chosen = checks;
                    p.adding = false;
                }
                cx.default_global::<Copying>().0.insert(a.id);
                self.problem = None;
                url
            }
            Err(e) => return self.fail(e, cx),
        };
        cx.notify();
        let dir = cx.global::<DataDir>().0.clone();
        let id = a.id;
        let kept_in = dir.clone();
        cx.spawn(async move |this, cx| {
            let at = chrono::Local::now().format("%H:%M");
            // it may still offer the copies that are about to be replaced
            hand_browser::close();
            let staged = cx
                .background_spawn(async move { handin::stage(&dir, id, &files) })
                .await;
            let noted = staged.and_then(|staged| {
                cx.update(|cx| {
                    // locked meanwhile: no page is given anything, so nothing is out
                    let open = !is_locked(cx) && cx.has_global::<Db>();
                    if open {
                        handin::note_out(&db(cx), id, &staged)?;
                    }
                    Ok((staged, open))
                })
            });
            // outside an update, as `close_window` is
            let done = noted.map(|(staged, open)| {
                if !open {
                    return;
                }
                let copies: Vec<PathBuf> = staged.iter().map(|s| s.path.clone()).collect();
                let what = match staged.as_slice() {
                    [one] => one.name.clone(),
                    several => format!("{} files", several.len()),
                };
                let title = format!("Hand in {what} (copied {at}) · {}", a.title);
                let (page, app) = (this.clone(), cx.clone());
                // called by WebKit, outside an update
                let keep = Box::new(move |pdf: &[u8]| {
                    handin::keep_receipt(&kept_in, id, pdf).map_err(|e| e.to_string())?;
                    let page = page.clone();
                    app.spawn(async move |cx| {
                        page.update(cx, |page, cx| page.receipt_kept(id, cx))
                    })
                    .detach();
                    Ok(())
                });
                let opened = !own_browser && hand_browser::open(&url, &copies, &title, keep);
                cx.update(|cx| {
                    if !opened {
                        cx.open_url(&url);
                        cx.reveal_path(&copies[0]);
                    }
                    cx.default_global::<OpenFor>().0 = opened.then_some(id);
                });
            });
            cx.update(|cx| cx.default_global::<Copying>().0.remove(&id));
            let mut done = Some(done);
            this.update(cx, |this, cx| {
                let shown = done.take().unwrap_or(Ok(())).and_then(|()| {
                    if cx.has_global::<Db>() {
                        this.handin.load(id, cx)
                    } else {
                        Ok(())
                    }
                });
                if let Err(e) = shown {
                    this.fail(e, cx);
                }
                cx.notify();
            })
            .ok();
            // the page was left meanwhile
            if let Some(Err(e)) = done {
                let text = format!("{} wasn't opened for hand-in: {}", a.title, ui::plain(&e));
                cx.update(|cx| {
                    with_main(cx, |root, _, cx| {
                        root.with_shell(cx, |shell, cx| shell.say(text, cx));
                    });
                });
            }
        })
        .detach();
    }
}
