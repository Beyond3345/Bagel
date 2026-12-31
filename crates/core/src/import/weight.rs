//! A weight as course outlines write it: `10%`, `10 percent`, `2 x 5%`, `10% (best 4 of 5)`.

use super::columns::is_percent;
use crate::grades;
use crate::{Error, Result};

pub(crate) fn weight_cell(cell: &str) -> Option<Result<f64>> {
    weight_note(cell).map(|(w, _)| w)
}

/// The weight, and what in the cell the user should see it was read from: a note after it, or the
/// whole cell of a product. A cell with other words ("10% bonus quiz", "top 20%") is no weight.
pub(super) fn weight_note(cell: &str) -> Option<(Result<f64>, Option<&str>)> {
    let times = |c: char| matches!(c, 'x' | 'X' | '\u{d7}' | '*');
    let product = cell.split_once(times).and_then(|(n, one)| {
        let n = n.trim().parse::<u8>().ok().filter(|n| *n > 0)?;
        Some((n, one.trim_start()))
    });
    let (count, one) = product.unwrap_or((1, cell));
    let end = one
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-')))
        .unwrap_or(one.len());
    let number = one[..end].replace(',', ".").parse::<f64>().ok()?;
    let after = one[end..].trim_start();
    let note = after.strip_prefix(is_percent).or_else(|| {
        ["percent", "per cent"].iter().find_map(|w| {
            let (sign, rest) = after.split_at_checked(w.len())?;
            sign.eq_ignore_ascii_case(w).then_some(rest)
        })
    })?;
    let note = note.trim();
    let words = note
        .trim_start_matches(['(', '[', '\u{ff08}', ' '])
        .to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|w| words.starts_with(w));
    // "5% each", "5% x 4": how much all of them count isn't certain
    let each = starts(&["each", "per "])
        || (words.strip_prefix(times))
            .is_some_and(|w| w.trim_start().starts_with(|c: char| c.is_ascii_digit()));
    if each {
        return Some((
            Err(Error::Rule(format!(
                "\u{201c}{cell}\u{201d} is for one piece of work. Write a row for each, or the \
                 weight of all of them, like 20%."
            ))),
            None,
        ));
    }
    let known = note.is_empty()
        || note.starts_with(|c: char| !c.is_alphanumeric() && !"-\u{2013}\u{2014}/%".contains(c))
        || starts(&["of ", "best ", "total", "overall"]);
    if !known {
        return None;
    }
    let weight = grades::parse_weight(&(number * f64::from(count)).to_string())
        .map_err(|_| Error::Rule("the weight must be from 0% to 100%.".into()));
    let note = if weight.is_err() {
        None
    } else if count > 1 {
        Some(cell)
    } else {
        Some(note).filter(|n| n.chars().any(char::is_alphanumeric))
    };
    Some((weight, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_as_outlines_write_them() {
        let read = |cell| weight_note(cell).map(|(w, note)| (w.ok(), note));
        for (cell, weight, note) in [
            ("10%", 10.0, None),
            ("12,5 %", 12.5, None),
            ("10\u{ff05}", 10.0, None),
            ("10 percent", 10.0, None),
            ("10%*", 10.0, None),
            ("10% (best 4 of 5)", 10.0, Some("(best 4 of 5)")),
            ("30% of final grade", 30.0, Some("of final grade")),
            ("2 x 5%", 10.0, Some("2 x 5%")),
            ("3\u{d7}3.3%", 9.9, Some("3\u{d7}3.3%")),
        ] {
            assert_eq!(read(cell), Some((Some(weight), note)), "{cell}");
        }
        for cell in ["5% each", "5% (each)", "5% x 4", "120%", "-5%", "30 x 5%"] {
            assert_eq!(read(cell), Some((None, None)), "{cell}");
        }
        for cell in [
            "10",
            "top 20%",
            "10% bonus quiz",
            "10%-15%",
            "x 5%",
            "5% 6%",
            "Exam",
        ] {
            assert_eq!(read(cell), None, "{cell}");
        }
    }
}
