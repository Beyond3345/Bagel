//! How the CV shows dates and file sizes.

use bagel_core::cv::Entry;

/// "Sep 2026" from `2026-09`.
pub fn month(s: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let m = s
        .get(5..7)
        .and_then(|m| m.parse::<usize>().ok())
        .and_then(|m| MONTHS.get(m.checked_sub(1)?));
    match (m, s.get(..4)) {
        (Some(m), Some(y)) => format!("{m} {y}"),
        _ => s.to_owned(),
    }
}

/// A record's dates as the list shows them: "Sep 2026 to now", "Jun to Aug 2026".
pub fn span(e: &Entry) -> String {
    let Some(s) = e.starts.as_deref() else {
        return String::new();
    };
    match e.ends.as_deref() {
        None => month(s),
        Some("present") => format!("{} to now", month(s)),
        Some(end) if end.get(..4) == s.get(..4) && end != s => {
            format!("{} to {}", &month(s)[..3], month(end))
        }
        Some(end) if end == s => month(s),
        Some(end) => format!("{} to {}", month(s), month(end)),
    }
}

/// "1 record", "3 records".
pub fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// The parts that say something, with a dot between them.
pub fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "96 KB", "1.2 MB".
pub fn size(bytes: i64) -> String {
    #[allow(clippy::cast_precision_loss)] // a file size shown to one decimal
    let b = bytes as f64;
    if b < 1024. * 1024. {
        format!("{:.0} KB", (b / 1024.).ceil())
    } else {
        format!("{:.1} MB", b / 1024. / 1024.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_sizes() {
        let e = |s: Option<&str>, end: Option<&str>| Entry {
            id: 1,
            section_id: 1,
            parent_id: None,
            title: "x".into(),
            place: None,
            starts: s.map(Into::into),
            ends: end.map(Into::into),
            bullets: Vec::new(),
            links: Vec::new(),
            assessment_id: None,
        };
        assert_eq!(
            span(&e(Some("2026-09"), Some("present"))),
            "Sep 2026 to now"
        );
        assert_eq!(
            span(&e(Some("2026-06"), Some("2026-08"))),
            "Jun to Aug 2026"
        );
        assert_eq!(
            span(&e(Some("2025-09"), Some("2026-08"))),
            "Sep 2025 to Aug 2026"
        );
        assert_eq!(span(&e(Some("2026-03"), None)), "Mar 2026");
        assert_eq!(span(&e(None, None)), "");
        assert_eq!(
            [0, 1, 2].map(|n| count(n, "line")),
            ["0 lines", "1 line", "2 lines"]
        );
        assert_eq!(
            joined([Some(String::new()), None, Some("1 line".into())]),
            "1 line"
        );
        assert_eq!(size(96 * 1024), "96 KB");
        assert_eq!(size(1_300_000), "1.2 MB");
    }
}
