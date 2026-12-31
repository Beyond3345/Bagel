//! The order of the references, and copying what is shown.

use bagel_core::library::Reference;

/// As the switch shows them.
pub(super) const ORDERS: [&str; 4] = ["Title", "Author", "Year", "Newest"];

/// Puts references that come by title in one of the `ORDERS`; those that lack it stand last.
pub(super) fn sort(list: &mut [&Reference], order: usize) {
    let who = |r: &Reference| r.item.creators.as_ref().map(|c| c.to_lowercase());
    match order {
        1 => list.sort_by_key(|r| (who(r).is_none(), who(r))),
        2 => list.sort_by_key(|r| std::cmp::Reverse(r.item.year)),
        // ids count up with time
        3 => list.sort_by_key(|r| std::cmp::Reverse(r.item.id)),
        _ => {}
    }
}

/// Every entry shown, as one text to paste, and what to say about it.
pub(super) fn copy_all(list: &[&Reference]) -> (String, String) {
    let entries: Vec<&str> = (list.iter())
        .filter_map(|r| r.item.bibtex.as_deref())
        .map(str::trim)
        .collect();
    let mut keys: Vec<String> = list.iter().map(|r| r.key.to_lowercase()).collect();
    keys.sort_unstable();
    let twice = keys.windows(2).find(|k| k[0] == k[1] && !k[0].is_empty());
    let mut said = match entries.len() {
        1 => "Copied 1 BibTeX entry.".to_owned(),
        n => format!("Copied {n} BibTeX entries."),
    };
    if let Some([key, ..]) = twice {
        said = format!("{said} More than one has the key {key}: change one before you cite it.");
    }
    (entries.join("\n\n") + "\n", said)
}

#[cfg(test)]
mod tests {
    use bagel_core::{db, library};

    use super::*;

    #[test]
    fn references_sort_and_copy() {
        let c = db::open_in_memory().unwrap();
        library::paste_bibtex(
            &c,
            "@book{b, title={Beams}, author={Young, T}, year={1990}}
             @book{a, title={Arches}, year={2001}}
             @book{B, title={Cables}, author={Ash, K}}",
        )
        .unwrap();
        let all = library::references(&c, library::Filter::All, "").unwrap();
        let by = |order| {
            let mut list: Vec<&Reference> = all.iter().collect();
            sort(&mut list, order);
            let titles: String = list.iter().map(|r| &r.item.title[..1]).collect();
            titles
        };
        assert_eq!([by(0), by(1), by(2)], ["ABC", "CBA", "ABC"]);
        assert_eq!(by(3).len(), 3);
        let list: Vec<&Reference> = all.iter().collect();
        let (text, said) = copy_all(&list);
        assert_eq!(bagel_core::bibtex::parse(&text).len(), 3);
        assert!(said.starts_with("Copied 3") && said.contains("the key b"));
        assert_eq!(copy_all(&list[..1]).1, "Copied 1 BibTeX entry.");
    }
}
