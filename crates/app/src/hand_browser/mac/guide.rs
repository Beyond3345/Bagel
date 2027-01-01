//! What the page may do: the chosen files, alerts, and which pages load.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{
    DefinedClass as _, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSModalResponse,
    NSModalResponseAbort, NSPopUpButton, NSView, NSWindow, NSWindowDelegate,
};
use objc2_foundation::{
    NSArray, NSData, NSError, NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLAuthenticationChallenge, NSURLAuthenticationMethodHTTPBasic,
    NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodNTLM, NSURLCredential,
    NSURLErrorCancelled, NSURLErrorCannotFindHost, NSURLErrorClientCertificateRequired,
    NSURLErrorNotConnectedToInternet, NSURLErrorSecureConnectionFailed, NSURLErrorTimedOut,
    NSURLSessionAuthChallengeDisposition,
};
use objc2_web_kit::{
    WKFrameInfo, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKOpenPanelParameters, WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};

use super::{Keep, OPEN, TAKEN, page::PromptField, url_allowed};

pub(super) const LOADING: &str = "Loading…";
const NOT_SECURE: &str = "Bagel only opens secure web pages (https).";
const NO_DOWNLOADS: &str = "This window can't download files. Use your own browser for that.";
const NO_POPUPS: &str = "The page needs a second window. Use your own browser for this one.";
const NO_SIGN_IN: &str = "This page asks for its password in a pop-up, which this window doesn't have. Use your own browser.";
const COPY_GONE: &str = "Bagel's copy of the file is gone. Open this page from Bagel again.";
const NOT_KEPT: &str = "This page can't be kept. Take a screenshot of it instead.";
const STOPPED: &str = "The page stopped. Press ⌘R to load it again.";

/// `WebKit`'s "frame load interrupted": the link turned out to be a download, or was refused.
const LOAD_INTERRUPTED: isize = 102;

/// Why a page didn't load, and what to do about it.
#[allow(non_upper_case_globals)] // Apple's names
pub(super) fn load_error(code: isize) -> &'static str {
    match code {
        LOAD_INTERRUPTED => NO_DOWNLOADS,
        NSURLErrorNotConnectedToInternet => "You're offline. Connect, then press ⌘R.",
        NSURLErrorCannotFindHost => "This address doesn't exist. Check the link in Bagel.",
        NSURLErrorTimedOut => "The page took too long. Press ⌘R to try again.",
        NSURLErrorClientCertificateRequired..=NSURLErrorSecureConnectionFailed => {
            "The connection isn't secure, so the page wasn't opened."
        }
        _ => "The page can't load. Press ⌘R to try again, or use your own browser.",
    }
}

pub(super) struct GuideState {
    files: Vec<PathBuf>,
    keep: Keep,
    /// The page got a file and no page has loaded since: it may still be uploading.
    uploading: Cell<bool>,
    /// The host of the page on screen, not of one still loading: a page must not be able to show
    /// another site's name.
    host: RefCell<String>,
    note: RefCell<String>,
}

define_class!(
    // SAFETY: NSObject has no subclassing rules, and Guide doesn't implement Drop.
    /// Answers the page and the window: the chosen files, alerts, which pages may load.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = GuideState]
    pub(super) struct Guide;

    // SAFETY: NSObjectProtocol has no rules of its own.
    unsafe impl NSObjectProtocol for Guide {}

    // SAFETY: the signature matches the protocol.
    unsafe impl NSWindowDelegate for Guide {
        /// Closing (the red button, ⌘W) stops an upload, so it asks first.
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, window: &NSWindow) -> bool {
            let uploading = self.ivars().uploading.get();
            if uploading {
                self.ask_to_close(window);
            }
            !uploading
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _: &NSNotification) {
            // closed by hand: AppKit is still using the window, so it goes at the end of the event
            if let Some(window) = OPEN.take() {
                window.setDelegate(None);
                // as `close`: an alert that waits behind another gets its answer
                for sheet in window.sheets() {
                    window.endSheet_returnCode(&sheet, NSModalResponseAbort);
                }
                let _ = Retained::autorelease_ptr(window);
            }
        }
    }

    // SAFETY: the signatures match the protocol; every decision handler is called exactly once.
    unsafe impl WKNavigationDelegate for Guide {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            page: &WKWebView,
            action: &WKNavigationAction,
            decision: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: getters on a live action.
            let (main, url, download) = unsafe {
                (
                    // no target frame: a new window, which loads in this one
                    action.targetFrame().is_none_or(|f| f.isMainFrame()),
                    action.request().URL(),
                    action.shouldPerformDownload(),
                )
            };
            let refused = if download {
                Some(NO_DOWNLOADS)
            } else if main && !url.is_some_and(|u| url_allowed(&u)) {
                Some(NOT_SECURE)
            } else {
                None
            };
            if let Some(why) = refused {
                self.say(page, why);
                decision.call((WKNavigationActionPolicy::Cancel,));
            } else {
                decision.call((WKNavigationActionPolicy::Allow,));
            }
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, page: &WKWebView, _: Option<&WKNavigation>) {
            self.say(page, LOADING);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, page: &WKWebView, _: Option<&WKNavigation>) {
            // SAFETY: a getter; at this moment it is the page now on screen.
            let host = unsafe { page.URL() }.and_then(|u| u.host());
            *self.ivars().host.borrow_mut() = host.map_or_default(|h| h.to_string());
            self.show(page);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, page: &WKWebView, _: Option<&WKNavigation>) {
            self.ivars().uploading.set(false);
            if *self.ivars().note.borrow() == LOADING {
                self.say(page, "");
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_to_open(&self, page: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(page, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_part_way(&self, page: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(page, error);
        }

        /// Certificates are checked by the system. A password the browser itself would ask for is
        /// never typed into Bagel: the page is told no, and the subtitle says what to do.
        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenged(
            &self,
            page: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            answer: &DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
        ) {
            let method = challenge.protectionSpace().authenticationMethod();
            // SAFETY: Foundation's constant strings.
            let password = unsafe {
                [
                    NSURLAuthenticationMethodHTTPBasic,
                    NSURLAuthenticationMethodHTTPDigest,
                    NSURLAuthenticationMethodNTLM,
                ]
            }
            .iter()
            .any(|m| method.isEqualToString(m));
            let how = if password {
                self.say(page, NO_SIGN_IN);
                NSURLSessionAuthChallengeDisposition::RejectProtectionSpace
            } else {
                NSURLSessionAuthChallengeDisposition::PerformDefaultHandling
            };
            answer.call((how, std::ptr::null_mut()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn stopped(&self, page: &WKWebView) {
            self.say(page, STOPPED);
        }
    }

    // SAFETY: the signatures match the protocol; every completion handler is called exactly once.
    unsafe impl WKUIDelegate for Guide {
        /// The page's "choose file" button. The Mac's own file list is never shown: a page that
        /// takes several files gets all of them, another gets the one picked from them.
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_file(
            &self,
            page: &WKWebView,
            wants: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let files = &self.ivars().files;
            // SAFETY: a getter on live parameters.
            if files.len() < 2 || unsafe { wants.allowsMultipleSelection() } {
                self.give(page, files, done);
            } else {
                self.ask_which(page, done);
            }
        }

        /// A link that wants a new window loads in this one, where the same rules hold.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(
            &self,
            page: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: a getter on a live action.
            let request = unsafe { action.request() };
            // an empty window that a script fills in, or a form whose contents WebKit left out
            let blank = request
                .URL()
                .and_then(|u| u.host())
                .is_none_or(|h| h.is_empty());
            let lost_form = request
                .HTTPMethod()
                .is_some_and(|m| m.to_string() == "POST")
                && request.HTTPBody().is_none()
                && request.HTTPBodyStream().is_none();
            if blank || lost_form {
                self.say(page, NO_POPUPS);
            } else {
                // SAFETY: `decide` has already allowed this request, and is asked again.
                unsafe { page.loadRequest(&request) };
            }
            None
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(
            &self,
            page: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn()>,
        ) {
            let done = done.copy();
            self.ask(page, message, frame, &["OK"], None, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            page: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(Bool)>,
        ) {
            let done = done.copy();
            self.ask(page, message, frame, &["OK", "Cancel"], None, move |ok| {
                done.call((Bool::new(ok),));
            });
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            page: &WKWebView,
            message: &NSString,
            text: Option<&NSString>,
            frame: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let done = done.copy();
            let empty = NSString::new();
            let field = PromptField::new(self.mtm(), text.unwrap_or(&empty));
            let typed = field.clone();
            self.ask(
                page,
                message,
                frame,
                &["OK", "Cancel"],
                Some(&field),
                move |ok| {
                    let text = typed.stringValue();
                    let answer = if ok {
                        Retained::as_ptr(&text).cast_mut()
                    } else {
                        std::ptr::null_mut()
                    };
                    done.call((answer,));
                },
            );
        }
    }
);

impl Guide {
    pub(super) fn uploading(&self) -> bool {
        self.ivars().uploading.get()
    }

    pub(super) fn new(
        mtm: MainThreadMarker,
        files: &[PathBuf],
        home: &NSURL,
        keep: Keep,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(GuideState {
            files: files.to_vec(),
            keep,
            uploading: Cell::new(false),
            host: RefCell::new(home.host().map_or_default(|h| h.to_string())),
            note: RefCell::default(),
        });
        // SAFETY: NSObject's `init` has this signature.
        unsafe { msg_send![super(this), init] }
    }

    /// Has the whole page made into a PDF and kept: the receipt, once the page shows it.
    pub(super) fn keep_page(&self, page: &WKWebView) {
        let (me, shown) = (self.retain(), page.retain());
        let made = RcBlock::new(move |pdf: *mut NSData, _: *mut NSError| {
            // SAFETY: WebKit passes a live object, or nil when it failed.
            let pdf = unsafe { pdf.as_ref() }.map_or_default(NSData::to_vec);
            let note = if pdf.is_empty() {
                NOT_KEPT.to_owned()
            } else {
                (me.ivars().keep)(&pdf).map_or_else(|e| e, |()| "Kept this page as proof.".into())
            };
            me.say(&shown, &note);
        });
        // SAFETY: no settings means the whole page; WebKit copies the block and calls it once, on
        // the main thread.
        unsafe { page.createPDFWithConfiguration_completionHandler(None, &made) };
    }

    /// Answers a "choose file" button.
    fn give(
        &self,
        page: &WKWebView,
        files: &[PathBuf],
        done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
    ) {
        let urls: Vec<_> = (files.iter())
            .filter(|f| f.is_file())
            .filter_map(NSURL::from_file_path)
            .collect();
        // all or none: a page must not get half of what it shows as handed in
        if urls.is_empty() || urls.len() < files.len() {
            done.call((std::ptr::null_mut(),));
            return self.say(page, COPY_GONE);
        }
        let list = NSArray::from_retained_slice(&urls);
        self.ivars().uploading.set(true);
        TAKEN.with_borrow_mut(|t| t.extend_from_slice(files));
        done.call((Retained::as_ptr(&list).cast_mut(),));
        self.say(page, &format!("The page got {}.", quoted(files)));
    }

    /// The page takes one file here, and there are several: asks which, the first one it hasn't
    /// got yet chosen.
    fn ask_which(&self, page: &WKWebView, done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>) {
        let Some(window) = page.window() else {
            return done.call((std::ptr::null_mut(),));
        };
        let files = &self.ivars().files;
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(300., 26.));
        let list = NSPopUpButton::initWithFrame_pullsDown(self.mtm().alloc(), frame, false);
        for file in files {
            list.addItemWithTitle(&NSString::from_str(&file_name(file)));
        }
        let next = TAKEN.with_borrow(|t| files.iter().position(|f| !t.contains(f)));
        list.selectItemAtIndex(isize::try_from(next.unwrap_or(0)).unwrap_or(0));
        let (me, page, done, chosen) = (self.retain(), page.retain(), done.copy(), list.clone());
        sheet(
            self.mtm(),
            &window,
            "Which file goes here?",
            &NSString::from_str("The page takes one file at this place."),
            &["Use this file", "Cancel"],
            Some(&list),
            move |r| {
                let at = usize::try_from(chosen.indexOfSelectedItem()).ok();
                let file = at.and_then(|i| me.ivars().files.get(i));
                match file.filter(|_| r == NSAlertFirstButtonReturn) {
                    Some(file) => me.give(&page, std::slice::from_ref(file), &done),
                    None => done.call((std::ptr::null_mut(),)),
                }
            },
        );
    }

    /// The subtitle: always the page's host, then a note.
    pub(super) fn say(&self, page: &WKWebView, note: &str) {
        note.clone_into(&mut self.ivars().note.borrow_mut());
        self.show(page);
    }

    fn show(&self, page: &WKWebView) {
        let Some(window) = page.window() else { return };
        let (host, note) = (self.ivars().host.borrow(), self.ivars().note.borrow());
        let text = if note.is_empty() {
            host.clone()
        } else {
            format!("{host} · {note}")
        };
        window.setSubtitle(&NSString::from_str(&text));
    }

    fn ask_to_close(&self, window: &NSWindow) {
        let text = format!(
            "The page got {}, but no page has loaded since. If it is still uploading, closing stops it. Look for the page's own confirmation first.",
            TAKEN.with_borrow(|t| quoted(t))
        );
        let closing = window.retain();
        sheet(
            self.mtm(),
            window,
            "Close the hand-in page?",
            &NSString::from_str(&text),
            &["Keep open", "Close"],
            None,
            move |r| {
                if r == NSAlertSecondButtonReturn {
                    closing.close();
                }
            },
        );
    }

    fn failed(&self, page: &WKWebView, error: &NSError) {
        let code = error.code();
        // cancelled: another page took over. Interrupted after a refusal: already explained.
        let explained = {
            let note = self.ivars().note.borrow();
            *note == NO_SIGN_IN || (code == LOAD_INTERRUPTED && *note == NOT_SECURE)
        };
        if code != NSURLErrorCancelled && !explained {
            self.say(page, load_error(code));
        }
    }

    pub(super) fn refuse_file(&self, page: &WKWebView) {
        self.say(
            page,
            &format!(
                "Only {} can be handed in here.",
                quoted(&self.ivars().files)
            ),
        );
    }

    /// A page's alert or question, as a sheet, with a field to type in for a prompt. `done` gets
    /// whether the first button was clicked.
    fn ask(
        &self,
        page: &WKWebView,
        message: &NSString,
        frame: &WKFrameInfo,
        buttons: &[&str],
        field: Option<&NSView>,
        done: impl Fn(bool) + 'static,
    ) {
        let Some(window) = page.window() else {
            return done(false);
        };
        // SAFETY: getters on a live frame.
        let host = unsafe { frame.securityOrigin().host() }.to_string();
        let host = if host.is_empty() {
            self.ivars().host.borrow().clone()
        } else {
            host
        };
        sheet(
            self.mtm(),
            &window,
            &format!("{host} says"),
            message,
            buttons,
            field,
            move |r| done(r == NSAlertFirstButtonReturn),
        );
    }
}

fn file_name(file: &std::path::Path) -> String {
    file.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

/// “report.pdf” and “code.zip”; more than three by their number.
pub(super) fn quoted(files: &[PathBuf]) -> String {
    let mut names: Vec<String> = Vec::new();
    for f in files {
        let name = format!("“{}”", file_name(f));
        // one the page asked for twice
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.as_slice() {
        [] => "a file".into(),
        [one] => one.clone(),
        [first @ .., last] if first.len() < 3 => format!("{} and {last}", first.join(", ")),
        _ => format!("{} files", names.len()),
    }
}

/// A question on the hand-in window. `done` gets which button ended it.
fn sheet(
    mtm: MainThreadMarker,
    window: &NSWindow,
    title: &str,
    text: &NSString,
    buttons: &[&str],
    field: Option<&NSView>,
    done: impl Fn(NSModalResponse) + 'static,
) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(text);
    for button in buttons {
        alert.addButtonWithTitle(&NSString::from_str(button));
    }
    if let Some(field) = field {
        alert.setAccessoryView(Some(field));
        alert.window().setInitialFirstResponder(Some(field));
    }
    let answered = RcBlock::new(done);
    alert.beginSheetModalForWindow_completionHandler(window, Some(&answered));
}
