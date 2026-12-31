//! `WebKit` asks the app which files a page's "choose file" button returns. The answer here is
//! always the files chosen in Bagel: all of them when the page takes several, else the one the
//! student picks from them. File drops and file pastes, the other ways in, are refused.

// AppKit and WebKit are Objective-C. Everything runs on the main thread, which the types enforce
// (`MainThreadMarker`, `MainThreadOnly`); each block says what else it relies on.
#![allow(unsafe_code)]

mod guide;
mod page;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSBackingStoreType, NSModalResponseAbort, NSPasteboard, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{
    WKContentWorld, WKUserScript, WKUserScriptInjectionTime, WKWebViewConfiguration,
    WKWebsiteDataStore,
};

use super::Keep;
use guide::{Guide, LOADING};
use page::PageView;

/// Stops a pasted or dropped file inside the page too, for the ways in that never reach
/// [`PageView`]: the right-click menu's Paste and a page's own Paste button. It runs before the
/// page's scripts, in a world they can't reach.
const REFUSE_FILES: &str = "for (const kind of ['paste', 'drop'])
  window.addEventListener(kind, (e) => {
    const data = e.clipboardData || e.dataTransfer;
    if (e.isTrusted && data && data.files.length) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  }, true);";

thread_local! {
    /// The open window. Closing takes it out first, so nothing is borrowed while `AppKit` runs.
    static OPEN: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
    /// The files the page asked for and got. Kept after the window closes, for the panel's ticks.
    static TAKEN: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// Opens `url` in the hand-in window, replacing the one before. The page can only ever be given
/// `files`. `false` when the window can't open; the caller then uses the system browser. `keep` gets the page as a PDF when the student keeps
/// it.
pub fn open(url: &str, files: &[PathBuf], title: &str, keep: Keep) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(home) = NSURL::URLWithString(&NSString::from_str(url)).filter(|u| url_allowed(u))
    else {
        return false;
    };
    if files.is_empty() || !files.iter().all(|f| f.is_file()) {
        return false;
    }
    close();
    TAKEN.take();

    let guide = Guide::new(mtm, files, &home, keep);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1040., 740.));
    // SAFETY: plain setters and initialisers with valid arguments. The configuration keeps the
    // default data store, so a sign-in lasts.
    let page = unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            mtm.alloc(),
            &NSString::from_str(REFUSE_FILES),
            WKUserScriptInjectionTime::AtDocumentStart,
            false,
            &WKContentWorld::defaultClientWorld(mtm),
        );
        config.userContentController().addUserScript(&script);
        PageView::new(mtm, frame, &config, guide.clone(), home.clone())
    };
    // SAFETY: a standard titled window; `releasedWhenClosed` is off because Rust owns it.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            frame,
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str(title));
    window.setContentMinSize(NSSize::new(480., 360.));
    window.setContentView(Some(&page));
    window.setDelegate(Some(ProtocolObject::from_ref(&*guide)));
    // SAFETY: both delegates are weak; `PageView` owns the guide, so it lives as long as the page.
    unsafe {
        page.setNavigationDelegate(Some(ProtocolObject::from_ref(&*guide)));
        page.setUIDelegate(Some(ProtocolObject::from_ref(&*guide)));
        page.setAllowsBackForwardNavigationGestures(true);
        page.loadRequest(&NSURLRequest::requestWithURL(&home));
    }
    guide.say(&page, LOADING);
    window.center();
    window.makeFirstResponder(Some(&page));
    window.makeKeyAndOrderFront(None);
    OPEN.set(Some(window));
    true
}

/// Closes the hand-in window, if one is open.
pub fn close() {
    let Some(window) = OPEN.take() else { return };
    window.setDelegate(None);
    // an alert still open answers "Cancel", so the page always gets its reply
    for sheet in window.sheets() {
        window.endSheet_returnCode(&sheet, NSModalResponseAbort);
    }
    window.close();
}

/// Keeps the page on screen as a PDF, as ⌘S in the window does. The window's subtitle says how it
/// went.
pub fn keep_page() {
    let page = OPEN.with_borrow(|w| w.as_ref().and_then(|w| w.contentView()));
    if let Some(page) = page.and_then(|v| v.downcast::<PageView>().ok()) {
        page.keep();
    }
}

/// Whether the last page opened here asked for this file and got it. That it arrived whole, only the
/// page can say.
pub fn taken(file: &Path) -> bool {
    TAKEN.with_borrow(|t| t.iter().any(|f| f == file))
}

/// Signs out of every page the hand-in window has shown: its cookies, storage and caches go. The
/// store is Bagel's own, so Safari's sign-ins stay.
pub fn forget_sign_ins() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: the default store and WebKit's own list of data types; the block is copied by WebKit.
    unsafe {
        WKWebsiteDataStore::defaultDataStore(mtm)
            .removeDataOfTypes_modifiedSince_completionHandler(
                &WKWebsiteDataStore::allWebsiteDataTypes(mtm),
                &NSDate::distantPast(),
                &RcBlock::new(|| {}),
            );
    }
}

/// Whether the hand-in window is open (minimised counts).
pub fn is_open() -> bool {
    OPEN.with_borrow(Option::is_some)
}

/// Whether its page got the file and may still be uploading it: closing would stop that.
pub fn uploading() -> bool {
    OPEN.with_borrow(Clone::clone)
        .and_then(|w| w.contentView())
        .and_then(|v| v.downcast::<PageView>().ok())
        .is_some_and(|page| page.uploading())
}

/// Minimises the hand-in window; `false` when it isn't the window in front.
pub fn minimise() -> bool {
    in_front().map(|w| w.miniaturize(None)).is_some()
}

/// Zooms the hand-in window; `false` when it isn't the window in front.
pub fn zoom() -> bool {
    in_front().map(|w| w.zoom(None)).is_some()
}

fn in_front() -> Option<Retained<NSWindow>> {
    OPEN.with_borrow(Clone::clone).filter(|w| w.isMainWindow())
}

/// The pages the window may show: https, and in a debug build a test server on this Mac.
fn allowed(scheme: &str, host: &str, debug: bool) -> bool {
    match scheme {
        "https" => !host.is_empty(),
        "about" => true,
        "http" => debug && host == "localhost",
        _ => false,
    }
}

fn url_allowed(url: &NSURL) -> bool {
    let text = |s: Option<Retained<NSString>>| s.map_or_default(|s| s.to_string().to_lowercase());
    allowed(
        &text(url.scheme()),
        &text(url.host()),
        cfg!(debug_assertions),
    )
}

/// Whether a paste or drop with these pasteboard types could give the page a file. A picture or
/// PDF on its own counts (a copied screenshot becomes a file); beside rich text it is only
/// Word's or Excel's preview of that text.
// ponytail: matches type names by word, which covers file URLs, the old filename lists and every
// kind of file promise. A new type without "file" in its name would need adding.
fn holds_file(types: &[String]) -> bool {
    let has = |words: &[&str]| {
        types
            .iter()
            .any(|t| words.iter().any(|w| t.to_lowercase().contains(w)))
    };
    has(&["file"])
        || (has(&[
            "image", "tiff", "png", "jpeg", "jpg", "gif", "heic", "webp", "pdf",
        ]) && !has(&["rtf", "rich text"]))
}

fn board_holds_file(board: &NSPasteboard) -> bool {
    let types = board.types().map_or_default(|t| t.to_vec());
    holds_file(&types.iter().map(ToString::to_string).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests;
