use objc2::ClassType as _;

use super::guide::{Guide, load_error};
use super::page::{PageView, PromptField};
use super::{allowed, holds_file};

#[test]
fn only_https_pages_open() {
    assert!(allowed("https", "learn.example.edu", false));
    assert!(!allowed("https", "", false));
    for scheme in ["http", "file", "ftp", "mailto", "javascript", "data", ""] {
        assert!(!allowed(scheme, "learn.example.edu", true), "{scheme}");
    }
    assert!(allowed("http", "localhost", true));
    assert!(!allowed("http", "localhost", false));
    assert!(!allowed("http", "localhost.example.edu", true));
}

#[test]
fn files_are_refused_and_text_is_not() {
    let held =
        |types: &[&str]| holds_file(&types.iter().map(ToString::to_string).collect::<Vec<_>>());
    for file in [
        "public.file-url",
        "NSFilenamesPboardType",
        "com.apple.pasteboard.promised-file-url",
        "com.apple.NSFilePromiseItemMetaData",
        "public.png",
        "com.adobe.pdf",
    ] {
        assert!(held(&[file, "public.utf8-plain-text"]), "{file}");
    }
    assert!(!held(&[]));
    assert!(!held(&[
        "public.utf8-plain-text",
        "public.html",
        "public.url"
    ]));
    // text copied from Word brings a picture of itself
    assert!(!held(&["public.rtf", "com.adobe.pdf", "public.tiff"]));
    assert!(held(&["public.rtf", "public.file-url"]));
}

#[test]
fn certificate_errors_say_so() {
    for code in -1206..=-1200 {
        assert!(load_error(code).contains("isn't secure"), "{code}");
    }
    assert!(!load_error(-1004).contains("isn't secure"));
}

/// Registering a class makes objc2 compare every method with Apple's protocol, in debug builds.
#[test]
fn the_page_and_window_methods_have_apples_signatures() {
    assert!(Guide::class().superclass().is_some());
    assert!(PageView::class().superclass().is_some());
    assert!(PromptField::class().superclass().is_some());
}
