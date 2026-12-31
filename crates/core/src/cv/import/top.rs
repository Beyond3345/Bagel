//! The lines above a CV's first heading: the name and the contact lines, which belong to the
//! profile and not among the records.

use rusqlite::{Connection, params};

use super::headings::known;
use super::{Imported, ImportedRecord};
use crate::Result;
use crate::cv::{Contact, Profile, add_contact, contacts, profile, remove_contact, set_profile};

/// What the top of a CV says about its owner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Top {
    pub name: Option<String>,
    /// A contact line's kind and text.
    pub contacts: Vec<(&'static str, String)>,
}

/// What `add_top` added, to take it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddedTop {
    profile: Option<Profile>,
    contacts: Vec<Contact>,
}

/// An email address, a phone number or a web address, with or without its label ("Email: ...").
fn contact(part: &str) -> Option<(&'static str, String)> {
    let labels = [
        "email",
        "e-mail",
        "mail",
        "phone",
        "tel",
        "telephone",
        "mobile",
        "website",
        "web",
        "linkedin",
        "github",
        "電郵",
        "電話",
        "手機",
        "邮箱",
        "电话",
        "手机",
    ];
    let value = match part.split_once([':', '：']) {
        Some((label, rest)) if labels.contains(&label.trim().to_lowercase().as_str()) => rest,
        _ => part,
    }
    .trim();
    if value.is_empty() || value.contains("](") {
        return None;
    }
    let one_word = !value.contains(char::is_whitespace);
    if one_word
        && value
            .split_once('@')
            .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
    {
        return Some(("email", value.to_owned()));
    }
    let digits = value.chars().filter(char::is_ascii_digit).count();
    if (8..=15).contains(&digits)
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || " +-()".contains(c))
    {
        return Some(("phone", value.to_owned()));
    }
    let low = value.to_lowercase();
    let bare = low
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = bare.split('/').next().unwrap_or_default();
    let named = host.rsplit_once('.').is_some_and(|(name, end)| {
        !name.is_empty() && end.len() >= 2 && end.chars().all(|c| c.is_ascii_alphabetic())
    });
    (one_word && named).then(|| ("link", value.to_owned()))
}

/// A person's name: a few words without digits or marks.
fn is_name(line: &str) -> bool {
    let words = line.split_whitespace().count();
    let plain = |c: char| c.is_alphabetic() || c.is_whitespace() || "-'’.,()".contains(c);
    (1..=6).contains(&words)
        && line.chars().count() <= 50
        && line.chars().all(plain)
        && !known(line)
}

/// Takes the name and the contact lines out of what stands above the first heading. What else is
/// there stays. A CV without headings has no top to tell from the rest.
pub fn take_top(parsed: &mut Vec<Imported>) -> Top {
    let mut top = Top::default();
    let headed = parsed.len() > 1;
    let Some(first) = parsed.first_mut().filter(|s| headed && !known(&s.title)) else {
        return top;
    };
    let mut rest = Vec::new();
    for (i, mut r) in std::mem::take(&mut first.records).into_iter().enumerate() {
        if r.starts.is_some() {
            rest.push(r);
            continue;
        }
        let mut others = Vec::new();
        for part in r.title.split([',', '|', '·', '•', ';']).map(str::trim) {
            match contact(part) {
                Some(c) => top.contacts.push(c),
                None if part.is_empty() => {}
                None => others.push(part.to_owned()),
            }
        }
        r.lines.retain(|l| {
            contact(l).is_none_or(|c| {
                top.contacts.push(c);
                false
            })
        });
        let left = others.join(", ");
        if i == 0 && first.title == "Imported" && r.lines.is_empty() && is_name(&left) {
            top.name = Some(left);
        } else if !left.is_empty() {
            rest.push(ImportedRecord { title: left, ..r });
        } else if !r.lines.is_empty() {
            rest.push(ImportedRecord {
                title: r.lines.remove(0),
                ..r
            });
        }
    }
    // the name as a heading over the contact lines
    if top.name.is_none()
        && !top.contacts.is_empty()
        && is_name(&first.title)
        && first.title != "Imported"
    {
        top.name = Some(std::mem::replace(&mut first.title, "Imported".into()));
    }
    first.records = rest;
    parsed.retain(|s| !s.records.is_empty());
    top
}

/// What of `top` the profile lacks: a name only when it has none, and lines it doesn't show yet.
pub fn news(conn: &Connection, top: &Top) -> Result<Top> {
    let named = profile(conn)?.is_some_and(|p| !p.name.trim().is_empty());
    let have = contacts(conn)?;
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let there = |kind: &str, text: &str| {
        have.iter().any(|c| {
            c.label.eq_ignore_ascii_case(text)
                || kind == "phone" && c.kind == kind && digits(&c.label) == digits(text)
        })
    };
    Ok(Top {
        name: top.name.clone().filter(|_| !named),
        contacts: (top.contacts.iter())
            .filter(|(kind, text)| !there(kind, text))
            .cloned()
            .collect(),
    })
}

/// Adds the name and contact lines to the profile, as far as it lacks them.
pub fn add_top(conn: &Connection, top: &Top) -> Result<AddedTop> {
    crate::links::atomic(conn, || {
        let new = news(conn, top)?;
        let mut added = AddedTop::default();
        if let Some(name) = new.name {
            let p = Profile {
                name,
                ..profile(conn)?.unwrap_or_default()
            };
            set_profile(conn, &p)?;
            added.profile = profile(conn)?;
        }
        let mut ids = Vec::new();
        for (kind, text) in &new.contacts {
            ids.push(add_contact(conn, kind, text, None)?);
        }
        added.contacts = contacts(conn)?;
        added.contacts.retain(|c| ids.contains(&c.id));
        Ok(added)
    })
}

/// Takes them back, except what was changed since. Returns how many stay.
pub fn remove_top(conn: &Connection, added: &AddedTop) -> Result<usize> {
    let mut kept = 0;
    let now = contacts(conn)?;
    for was in &added.contacts {
        match now.iter().find(|c| c.id == was.id) {
            Some(c) if c == was => remove_contact(conn, was.id)?,
            Some(_) => kept += 1,
            None => {}
        }
    }
    if let Some(was) = &added.profile {
        // a profile that has more than the name by now is yours
        let bare = Profile {
            name: was.name.clone(),
            ..Profile::default()
        };
        if *was == bare && profile(conn)?.as_ref() == Some(was) {
            conn.execute("DELETE FROM cv_profile WHERE id = 1", params![])?;
        } else {
            kept += 1;
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cv::import::parse_text;
    use crate::db;

    fn read(text: &str) -> (Top, Vec<String>) {
        let mut parsed = parse_text(text);
        let top = take_top(&mut parsed);
        let left = parsed.iter().flat_map(|s| &s.records);
        (top, left.map(|r| r.title.clone()).collect())
    }

    #[test]
    fn the_top_of_a_cv() {
        let want = Top {
            name: Some("Chan Tai Man".into()),
            contacts: vec![
                ("email", "tm@example.com".into()),
                ("phone", "+852 9123 4567".into()),
                ("link", "linkedin.com/in/tm".into()),
            ],
        };
        for text in [
            "Chan Tai Man\ntm@example.com | +852 9123 4567 | linkedin.com/in/tm\n# Work\nTutor, May 2025",
            "# Chan Tai Man\nEmail: tm@example.com\nPhone: +852 9123 4567\nlinkedin.com/in/tm\n# Work\nTutor, May 2025",
        ] {
            assert_eq!(
                read(text),
                (want.clone(), vec!["Tutor".to_owned()]),
                "{text}"
            );
        }
        // what is no contact stays, and nothing is taken from below a heading
        let (top, left) = read(
            "Chan Tai Man\nHong Kong, tm@example.com\nCivil engineer since 2020\n# Work\nTutor, May 2025",
        );
        assert_eq!(top.contacts.len(), 1);
        assert_eq!(left, ["Hong Kong", "Civil engineer since 2020", "Tutor"]);
        let (top, left) = read("# Work\nTutor, May 2025\n# Skills\nPython\nASP.NET");
        assert_eq!((top, left.len()), (Top::default(), 3));
    }

    #[test]
    fn only_what_the_profile_lacks_and_back_again() {
        let c = db::open_in_memory().unwrap();
        let (top, _) = read("Chan Tai Man\ntm@example.com, 9123 4567\n# Work\nTutor, May 2025");
        let added = add_top(&c, &top).unwrap();
        assert_eq!(profile(&c).unwrap().unwrap().name, "Chan Tai Man");
        assert_eq!(contacts(&c).unwrap().len(), 2);
        assert_eq!(news(&c, &top).unwrap(), Top::default());
        assert_eq!(remove_top(&c, &added).unwrap(), 0);
        assert!(profile(&c).unwrap().is_none() && contacts(&c).unwrap().is_empty());
        // your own name stays
        let me = Profile {
            name: "Me".into(),
            ..Profile::default()
        };
        set_profile(&c, &me).unwrap();
        let added = add_top(&c, &top).unwrap();
        assert_eq!(remove_top(&c, &added).unwrap(), 0);
        assert_eq!(profile(&c).unwrap().unwrap().name, "Me");
    }
}
