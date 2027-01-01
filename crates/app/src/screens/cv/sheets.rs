//! The sheets over the CV: import, a reference letter, and the export of the full CV.

use gpui_kit::{AppContext as _, Context, Window};

use super::{AppsSheet, Closed, CvPage, ImportSheet, LetterSheet};
use crate::screens::application::ExportSheet;
use crate::shell::{CvAt, Nav, Route, Start};

impl CvPage {
    /// The import sheet over the page.
    pub(super) fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        let sheet = cx.new(|cx| ImportSheet::new(window, cx));
        let sub = cx.subscribe_in(&sheet, window, |this, _, e: &Closed, window, cx| {
            this.import_sheet = None;
            if e.0 {
                this.load(cx);
                this.choose(CvAt::Records, window, cx);
                cx.emit(Nav::Changed);
            }
            cx.notify();
        });
        let say = cx.subscribe(&sheet, |_, _, nav: &Nav, cx| {
            if let Nav::Say(text) = nav {
                cx.emit(Nav::Say(text.clone()));
            }
        });
        self.import_sheet = Some((sheet, [sub, say]));
        cx.notify();
    }

    /// The sheet that imports applications, over the page.
    pub(super) fn open_apps_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        let sheet = cx.new(|cx| AppsSheet::new(window, cx));
        let sub = cx.subscribe_in(&sheet, window, |this, _, e: &Closed, window, cx| {
            this.apps_sheet = None;
            if e.0 {
                this.load(cx);
                this.choose(CvAt::Applications, window, cx);
                cx.emit(Nav::Changed);
            }
            cx.notify();
        });
        let say = cx.subscribe(&sheet, |_, _, nav: &Nav, cx| {
            if let Nav::Say(text) = nav {
                cx.emit(Nav::Say(text.clone()));
            }
        });
        self.apps_sheet = Some((sheet, [sub, say]));
        cx.notify();
    }

    /// The letter sheet (render 9): `None` asks for a new letter.
    pub(super) fn open_letter(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet = cx.new(|cx| LetterSheet::new(id, window, cx));
        let sub = cx.subscribe(&sheet, |this, _, e: &Closed, cx| {
            this.letter_sheet = None;
            // it was opened from elsewhere on this letter: coming back must not open it again
            this.at = CvAt::Letters(None);
            cx.emit(Nav::At(Route::Cv(this.at)));
            if e.0 {
                this.load(cx);
                cx.emit(Nav::Changed);
            }
            if let Some(id) = this.letter_for.take() {
                cx.emit(Nav::Start(Route::Application(id), Start::Back));
            }
            cx.notify();
        });
        let go = cx.subscribe(&sheet, |_, _, nav: &Nav, cx| {
            if let Nav::Go(to) = nav {
                cx.emit(Nav::Go(*to));
            }
        });
        self.letter_sheet = Some((sheet, [sub, go]));
        cx.notify();
    }

    /// The export sheet for the whole CV, with no application and no letter.
    pub(super) fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        let sheet = cx.new(|cx| ExportSheet::new(None, window, cx));
        let sub = cx.subscribe(&sheet, |this, sheet, e: &Closed, cx| {
            this.export_sheet = None;
            if e.0 {
                ExportSheet::say_and_open(&sheet, cx);
            }
            cx.notify();
        });
        self.export_sheet = Some((sheet, sub));
        cx.notify();
    }
}
