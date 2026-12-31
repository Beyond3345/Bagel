//! What an item's entry says beyond its fields: its web page, the words a search finds it by, and
//! where a project cites it differently.

use super::{Item, Use, bib::said};
use crate::bibtex::{self, Entry, Identity};

fn entry(text: Option<&str>) -> Option<Entry> {
    bibtex::parse(text?).into_iter().next()
}

/// The item's link, or else the page its entry names: by DOI, by arXiv number, or an address under
/// `howpublished` or `note`. Read each time and not saved, so a corrected DOI is followed.
pub fn web_page(it: &Item) -> Option<String> {
    if it.url.is_some() {
        return it.url.clone();
    }
    let e = entry(it.bibtex.as_deref())?;
    let id = bibtex::identity(&e);
    if !id.doi.is_empty() {
        // old DOIs hold signs an address can't
        let doi = id.doi.replace('%', "%25");
        let doi = doi.replace('<', "%3C").replace('>', "%3E");
        return Some(format!("https://doi.org/{}", doi.replace('"', "%22")));
    }
    if !id.arxiv.is_empty() {
        return Some(format!("https://arxiv.org/abs/{}", id.arxiv));
    }
    ["howpublished", "note"].iter().find_map(|field| {
        let text = bibtex::plain_url(e.get(field));
        let from = text.find("https://").or_else(|| text.find("http://"))?;
        let end = |c: char| c.is_whitespace() || "<>{}\"，。；）".contains(c);
        let url = text[from..].split(end).next()?;
        Some(url.trim_end_matches(['.', ',', ';', ')']).to_owned())
    })
}

/// What a search finds an item by, besides where it is used: also "Godel" for Gödel, and an ISBN
/// with or without its dashes.
pub(super) fn search_text(it: &Item) -> Vec<String> {
    let mut text = vec![it.title.clone(), it.kind.replace('_', " ")];
    text.extend(it.creators.clone());
    text.extend(it.year.map(|y| y.to_string()));
    text.extend(it.keywords.iter().cloned());
    text.extend(it.notes.clone());
    text.extend(it.url.clone());
    let file = it.file.as_ref().and_then(|f| f.file_name());
    text.extend(file.map(|n| n.to_string_lossy().into_owned()));
    if let Some(e) = entry(it.bibtex.as_deref()) {
        let id = bibtex::identity(&e);
        let isbn = e.get("isbn").to_owned();
        let digits: String = isbn.chars().filter(char::is_ascii_alphanumeric).collect();
        text.extend([e.key, id.doi, id.arxiv, id.isbn, isbn, digits]);
    }
    let words = it.keywords.join(" ");
    let folded = [
        Some(it.title.as_str()),
        it.creators.as_deref(),
        it.notes.as_deref(),
        Some(words.as_str()),
    ];
    text.extend(folded.into_iter().flatten().map(bibtex::normalise_title));
    text
}

/// "2016", "“Soil mechanics”, by Craig, R": how a project's entry differs from the item in the
/// year, the title or the first author. `None` when it says the same.
pub fn cited_as(it: &Item, u: &Use) -> Option<String> {
    let theirs = entry(u.entry.as_deref())?;
    let own: Identity = entry(it.bibtex.as_deref()).map_or_else(
        || {
            let year = it.year.map_or_default(|y| y.to_string());
            let who = it.creators.as_deref().unwrap_or_default();
            bibtex::typed_identity(&it.title, who, &year, "")
        },
        |e| bibtex::identity(&e),
    );
    let (said, id) = (said(&theirs), bibtex::identity(&theirs));
    let mut parts = Vec::new();
    if let (Some(a), Some(b)) = (it.year, said.year)
        && a != b
    {
        parts.push(b.to_string());
    }
    if let Some(title) = said.title
        && bibtex::normalise_title(&title) != bibtex::normalise_title(&it.title)
    {
        parts.push(format!("“{title}”"));
    }
    if let Some(who) = said.creators
        && !own.first_author.is_empty()
        && id.first_author != own.first_author
    {
        parts.push(format!("by {who}"));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}
