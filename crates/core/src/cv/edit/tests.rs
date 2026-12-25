use super::*;
use crate::cv::{
    add_application, add_contact, add_entry, add_letter, add_person, add_section, add_skill, skills,
};
use crate::{db, sync};

/// Computer B holds a form filled before A's change arrived; saving it must not undo that change.
#[test]
fn a_form_opened_before_a_sync_keeps_what_arrived() {
    let device = || {
        let c = db::open_in_memory().unwrap();
        sync::install(&c).unwrap();
        c
    };
    let send = |from: &Connection, id: &str, to: &Connection, to_id: &str, ms: u64| {
        let ops = sync::flush(from, id, ms).unwrap();
        sync::apply(to, &ops, to_id).unwrap();
    };
    let (a, b) = (device(), device());
    let form = ApplicationInput {
        kind: "scholarship".into(),
        title: "Faculty scholarship".into(),
        due: Some("2027-01-15".into()),
        status: "drafting".into(),
        ..ApplicationInput::default()
    };
    let id = add_application(&a, &form).unwrap();
    send(&a, "aaaa", &b, "bbbb", 1_000);

    let submitted = ApplicationInput {
        status: "submitted".into(),
        ..form.clone()
    };
    edit_application(&a, id, &form, &submitted).unwrap();
    send(&a, "aaaa", &b, "bbbb", 2_000);
    let typed = ApplicationInput {
        organisation: Some("Faculty of Engineering".into()),
        ..form.clone()
    };
    edit_application(&b, id, &form, &typed).unwrap();
    send(&b, "bbbb", &a, "aaaa", 3_000);

    for c in [&a, &b] {
        let now = application(c, id).unwrap();
        assert_eq!(now.status, "submitted");
        assert_eq!(now.organisation.as_deref(), Some("Faculty of Engineering"));
        assert_eq!(now.due.as_deref(), Some("2027-01-15T23:59"));
    }
}

/// The same for each other form: `was` is out of date in one field, `now` changes another.
#[test]
fn only_changed_fields_of_the_profile_and_its_rows_are_written() {
    let c = db::open_in_memory().unwrap();

    let was = Profile {
        name: "Chan".into(),
        ..Profile::default()
    };
    edit_profile(&c, &Profile::default(), &was).unwrap();
    let there = Profile {
        headline: Some("Civil Engineering".into()),
        ..was.clone()
    };
    set_profile(&c, &there).unwrap();
    let now = Profile {
        name: "Chan Tai Man".into(),
        ..was.clone()
    };
    edit_profile(&c, &was, &now).unwrap();
    let p = profile(&c).unwrap().unwrap();
    assert_eq!(
        (p.name.as_str(), p.headline.as_deref()),
        ("Chan Tai Man", Some("Civil Engineering"))
    );

    let id = add_contact(&c, "link", "example.com", None).unwrap();
    let was = contacts(&c).unwrap()[0].clone();
    update_contact(
        &c,
        id,
        "link",
        "example.com",
        Some("https://example.com/me"),
    )
    .unwrap();
    let now = Contact {
        label: "My site".into(),
        ..was.clone()
    };
    edit_contact(&c, &was, &now).unwrap();
    let saved = &contacts(&c).unwrap()[0];
    assert_eq!(saved.label, "My site");
    assert_eq!(saved.url.as_deref(), Some("https://example.com/me"));

    let work = add_section(&c, "Work", "entries", false).unwrap();
    update_section(&c, work, "Work", true).unwrap();
    edit_section(&c, work, ("Work", false), ("Experience", false)).unwrap();
    let s = section(&c, work).unwrap();
    assert_eq!((s.title.as_str(), s.side), ("Experience", true));

    let tech = add_section(&c, "Skills", "skills", false).unwrap();
    let id = add_skill(&c, tech, "CAD", Some(5), None).unwrap();
    let was = skills(&c, tech).unwrap()[0].clone();
    update_skill(&c, id, "AutoCAD", Some(5), None).unwrap();
    let now = Skill {
        rating: Some(8),
        ..was.clone()
    };
    edit_skill(&c, &was, &now).unwrap();
    let s = &skills(&c, tech).unwrap()[0];
    assert_eq!((s.name.as_str(), s.rating), ("AutoCAD", Some(8)));
}

#[test]
fn only_changed_fields_of_a_record_a_person_and_a_letter_are_written() {
    let c = db::open_in_memory().unwrap();
    let work = add_section(&c, "Work", "entries", false).unwrap();
    // the form shows months as words; an untouched one keeps the stored form
    let was = EntryInput {
        title: "Tutor".into(),
        starts: Some("Sep 2025".into()),
        links: vec![EntryLink {
            label: String::new(),
            url: "example.com".into(),
        }],
        ..EntryInput::default()
    };
    let id = add_entry(&c, work, &was).unwrap();
    let there = EntryInput {
        ends: Some("present".into()),
        ..was.clone()
    };
    update_entry(&c, id, &there).unwrap();
    let now = EntryInput {
        bullets: vec!["Taught maths.".into()],
        ..was.clone()
    };
    edit_entry(&c, id, &was, &now).unwrap();
    let saved = entry(&c, id).unwrap();
    assert_eq!(
        (
            saved.starts.as_deref(),
            saved.ends.as_deref(),
            saved.bullets.len()
        ),
        (Some("2025-09"), Some("present"), 1)
    );
    let links: String = c
        .query_row("SELECT links FROM cv_entries WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        links, "example.com",
        "an untouched link is stored as it was"
    );

    let was = PersonInput {
        name: "Dr K. Y. Wong".into(),
        ..PersonInput::default()
    };
    let wong = add_person(&c, &was).unwrap();
    let there = PersonInput {
        email: Some("wong@example.com".into()),
        ..was.clone()
    };
    update_person(&c, wong, &there).unwrap();
    let now = PersonInput {
        role: Some("Lecturer".into()),
        ..was.clone()
    };
    edit_person(&c, wong, &was, &now).unwrap();
    let p = person(&c, wong).unwrap();
    assert_eq!(
        (p.role.as_deref(), p.email.as_deref()),
        (Some("Lecturer"), Some("wong@example.com"))
    );

    let was = LetterInput {
        referee_id: wong,
        status: "asked".into(),
        ..LetterInput::default()
    };
    let id = add_letter(&c, &was).unwrap();
    let there = LetterInput {
        status: "received".into(),
        notes: Some("By post".into()),
        ..was.clone()
    };
    update_letter(&c, id, &there).unwrap();
    let now = LetterInput {
        purpose: Some("Scholarships".into()),
        ..was.clone()
    };
    edit_letter(&c, id, &was, &now).unwrap();
    let saved = letter(&c, id).unwrap();
    assert_eq!(
        (
            saved.status.as_str(),
            saved.notes.as_deref(),
            saved.purpose.as_deref()
        ),
        ("received", Some("By post"), Some("Scholarships"))
    );
}
