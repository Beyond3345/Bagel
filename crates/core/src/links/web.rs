//! Web pages among the links: a course page, slides on a website, an online quiz.
//!
//! One is stored as a `file` with its address for a path, and is `WEB` only once read. A kind of
//! its own would mean rebuilding the table, and an older Bagel on another computer would keep the
//! link waiting, unseen. As it is, that one lists the page as a file it can't find.

use super::with_scheme;
use crate::{Error, Result};

/// `Link::kind` of a web page.
pub const WEB: &str = "web";

/// Whether what is stored for a link is a web address. No stored path has `//` after a name.
/// Only these two schemes: an address can arrive by sync, and others can start programs.
pub fn is_web(stored: &str) -> bool {
    stored
        .split_once("://")
        .is_some_and(|(s, _)| s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http"))
}

/// A typed web address, whole, or why it isn't one.
pub fn web_address(typed: &str) -> Result<String> {
    with_scheme(typed)
        .filter(|url| {
            let host = url.split_once("://").map_or("", |(_, rest)| rest);
            let host = host.split(['/', '?', '#']).next().unwrap_or_default();
            is_web(url)
                && host.contains('.')
                && !host.starts_with('.')
                && !host.contains('@')
                && !url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        })
        .ok_or_else(|| {
            Error::Rule(
                "That isn't a web address. Copy it from the browser, like https://www.example.edu/course."
                    .into(),
            )
        })
}
