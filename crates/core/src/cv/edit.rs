//! Saving a form over a row that may have changed while the form was open (another computer's sync
//! arrives at any time). Each `edit_*` takes the form as it was filled (`was`) and as it is now,
//! and writes only what differs between the two: everything else keeps its newest saved value,
//! never the older one the form still shows.

use rusqlite::Connection;

use super::{
    ApplicationInput, Contact, Entry, EntryInput, EntryLink, LetterInput, PersonInput, Profile,
    Section, Skill, application, contacts, entry, letter, person, profile, section, set_profile,
    skills::skill, update_application, update_contact, update_entry, update_letter, update_person,
    update_section, update_skill,
};
use crate::{Error, Result};

/// `now` when the form changed it, else what is saved.
fn pick<T: Clone + PartialEq>(saved: T, was: &T, now: &T) -> T {
    if was == now { saved } else { now.clone() }
}

pub fn edit_profile(conn: &Connection, was: &Profile, now: &Profile) -> Result<()> {
    let p = profile(conn)?.unwrap_or_default();
    let p = Profile {
        name: pick(p.name, &was.name, &now.name),
        name_alt: pick(p.name_alt, &was.name_alt, &now.name_alt),
        headline: pick(p.headline, &was.headline, &now.headline),
        summary: pick(p.summary, &was.summary, &now.summary),
        has_photo: p.has_photo,
    };
    set_profile(conn, &p)
}

pub fn edit_contact(conn: &Connection, was: &Contact, now: &Contact) -> Result<()> {
    let c = contacts(conn)?
        .into_iter()
        .find(|c| c.id == now.id)
        .ok_or_else(|| Error::Rule("That contact line no longer exists.".into()))?;
    let kind = pick(c.kind, &was.kind, &now.kind);
    let label = pick(c.label, &was.label, &now.label);
    let url = pick(c.url, &was.url, &now.url);
    update_contact(conn, now.id, &kind, &label, url.as_deref())
}

/// The title and the column; a section's kind stays.
pub fn edit_section(
    conn: &Connection,
    id: i64,
    was: (&str, bool),
    now: (&str, bool),
) -> Result<()> {
    let Section { title, side, .. } = section(conn, id)?;
    let title = pick(title.as_str(), &was.0, &now.0);
    update_section(conn, id, title, pick(side, &was.1, &now.1))
}

pub fn edit_skill(conn: &Connection, was: &Skill, now: &Skill) -> Result<()> {
    let s = skill(conn, now.id)?;
    let name = pick(s.name, &was.name, &now.name);
    let rating = pick(s.rating, &was.rating, &now.rating);
    let note = pick(s.note, &was.note, &now.note);
    update_skill(conn, now.id, &name, rating, note.as_deref())
}

pub fn edit_entry(conn: &Connection, id: i64, was: &EntryInput, now: &EntryInput) -> Result<()> {
    let e: Entry = entry(conn, id)?;
    // a link with no label is read back with its address as the label
    let links = e.links.into_iter().map(|l| EntryLink {
        label: if l.label == l.url {
            String::new()
        } else {
            l.label
        },
        url: l.url,
    });
    let e = EntryInput {
        title: pick(e.title, &was.title, &now.title),
        place: pick(e.place, &was.place, &now.place),
        starts: pick(e.starts, &was.starts, &now.starts),
        ends: pick(e.ends, &was.ends, &now.ends),
        bullets: pick(e.bullets, &was.bullets, &now.bullets),
        links: pick(links.collect(), &was.links, &now.links),
    };
    update_entry(conn, id, &e)
}

pub fn edit_person(conn: &Connection, id: i64, was: &PersonInput, now: &PersonInput) -> Result<()> {
    let p = person(conn, id)?;
    let p = PersonInput {
        name: pick(p.name, &was.name, &now.name),
        role: pick(p.role, &was.role, &now.role),
        organisation: pick(p.organisation, &was.organisation, &now.organisation),
        email: pick(p.email, &was.email, &now.email),
        notes: pick(p.notes, &was.notes, &now.notes),
    };
    update_person(conn, id, &p)
}

pub fn edit_letter(conn: &Connection, id: i64, was: &LetterInput, now: &LetterInput) -> Result<()> {
    let l = letter(conn, id)?;
    let l = LetterInput {
        referee_id: pick(l.referee_id, &was.referee_id, &now.referee_id),
        purpose: pick(l.purpose, &was.purpose, &now.purpose),
        asked_on: pick(l.asked_on, &was.asked_on, &now.asked_on),
        received_on: pick(l.received_on, &was.received_on, &now.received_on),
        notes: pick(l.notes, &was.notes, &now.notes),
        status: pick(l.status, &was.status, &now.status),
    };
    update_letter(conn, id, &l)
}

pub fn edit_application(
    conn: &Connection,
    id: i64,
    was: &ApplicationInput,
    now: &ApplicationInput,
) -> Result<()> {
    let a = application(conn, id)?;
    let a = ApplicationInput {
        kind: pick(a.kind, &was.kind, &now.kind),
        title: pick(a.title, &was.title, &now.title),
        organisation: pick(a.organisation, &was.organisation, &now.organisation),
        due: pick(a.due, &was.due, &now.due),
        description: pick(a.description, &was.description, &now.description),
        recipient: pick(a.recipient, &was.recipient, &now.recipient),
        subject: pick(a.subject, &was.subject, &now.subject),
        status: pick(a.status, &was.status, &now.status),
    };
    update_application(conn, id, &a)
}

#[cfg(test)]
mod tests;
