//! Strict due dates. Stored as `YYYY-MM-DDTHH:MM`; a bare date means 23:59.

use chrono::{NaiveDate, NaiveDateTime};

use crate::{Error, Result};

const FORMAT_HINT: &str = "Enter the date as YYYY-MM-DD, or YYYY-MM-DD HH:MM for a time.";

/// Parses what a user typed into the stored form.
pub fn parse_due(input: &str) -> Result<String> {
    let s = input.trim();
    let (date, time) = match s.len() {
        10 => (s, "23:59"),
        16 if matches!(s.as_bytes()[10], b' ' | b'T') => (&s[..10], &s[11..]),
        _ => return Err(Error::Rule(FORMAT_HINT.into())),
    };
    if !shape(date, "dddd-dd-dd") || !shape(time, "dd:dd") {
        return Err(Error::Rule(FORMAT_HINT.into()));
    }
    let text = format!("{date}T{time}");
    NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M")
        .map(|_| text)
        .map_err(|_| Error::Rule("That date doesn't exist. Check the month and day.".into()))
}

/// Fixes the Python original's timestamps (`2026_12_05_T22:05`) on import.
pub fn fix_legacy(input: &str) -> Result<String> {
    let s = input.trim();
    if !shape(s, "dddd_dd_dd_Tdd:dd") {
        return Err(Error::Rule(format!("'{s}' is not a uniToolkit timestamp.")));
    }
    parse_due(&format!("{} {}", s[..10].replace('_', "-"), &s[12..]))
}

/// Whether a date string names a real day (`YYYY-MM-DD`).
pub fn is_date(s: &str) -> bool {
    shape(s, "dddd-dd-dd") && NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// `d` is an ASCII digit, anything else must match exactly. chrono alone accepts `2026-1-5`.
fn shape(s: &str, pattern: &str) -> bool {
    s.len() == pattern.len()
        && s.bytes().zip(pattern.bytes()).all(|(c, p)| {
            if p == b'd' {
                c.is_ascii_digit()
            } else {
                c == p
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_three_forms() {
        assert_eq!(parse_due("2026-10-25").unwrap(), "2026-10-25T23:59");
        assert_eq!(parse_due(" 2026-12-05 09:30 ").unwrap(), "2026-12-05T09:30");
        assert_eq!(parse_due("2026-12-05T09:30").unwrap(), "2026-12-05T09:30");
    }

    #[test]
    fn refuses_impossible_and_loose_dates() {
        assert!(
            parse_due("2026-99-99")
                .unwrap_err()
                .to_string()
                .starts_with("That date doesn't exist")
        );
        assert!(parse_due("2026-02-29").is_err());
        assert!(parse_due("2028-02-29").is_ok());
        assert!(parse_due("2026-12-05 24:00").is_err());
        for bad in [
            "2026-1-5",
            "abcdefghij",
            "2026/12/05",
            "",
            "2026-12-05X09:30",
        ] {
            assert!(
                parse_due(bad)
                    .unwrap_err()
                    .to_string()
                    .starts_with("Enter the date"),
                "{bad}"
            );
        }
    }

    #[test]
    fn fixes_legacy_timestamps() {
        assert_eq!(fix_legacy("2026_12_05_T22:05").unwrap(), "2026-12-05T22:05");
        assert!(fix_legacy("2026-12-05").is_err());
    }
}
