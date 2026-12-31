use super::*;
use crate::cv::people::*;
use crate::cv::{EntryInput, add_entry, add_section};
use crate::{db, search};

fn referee(c: &Connection, name: &str) -> i64 {
    add_person(
        c,
        &PersonInput {
            name: name.into(),
            ..PersonInput::default()
        },
    )
    .unwrap()
}

fn letter_from(c: &Connection, referee_id: i64, status: &str) -> i64 {
    add_letter(
        c,
        &LetterInput {
            referee_id,
            status: status.into(),
            ..LetterInput::default()
        },
    )
    .unwrap()
}

fn input(title: &str, due: Option<&str>, status: &str) -> ApplicationInput {
    ApplicationInput {
        kind: "scholarship".into(),
        title: title.into(),
        due: due.map(Into::into),
        status: status.into(),
        ..ApplicationInput::default()
    }
}

#[test]
fn people_and_letters() {
    let c = db::open_in_memory().unwrap();
    assert!(add_person(&c, &PersonInput::default()).is_err());
    let wong = add_person(
        &c,
        &PersonInput {
            name: "Dr K. Y. Wong".into(),
            role: Some("Lecturer, Structural Analysis".into()),
            email: Some("kywong@example.edu".into()),
            ..PersonInput::default()
        },
    )
    .unwrap();
    let lam = referee(&c, "Ms J. Lam");
    assert_eq!(people(&c).unwrap()[0].id, wong);
    update_person(
        &c,
        lam,
        &PersonInput {
            name: "Ms J. Lam".into(),
            organisation: Some("Example Consultants".into()),
            ..PersonInput::default()
        },
    )
    .unwrap();
    assert_eq!(search::search(&c, "Consultants").unwrap()[0].row_id, lam);

    let bad = |status: &str, asked_on: &str| LetterInput {
        referee_id: wong,
        status: status.into(),
        asked_on: Some(asked_on.into()),
        ..LetterInput::default()
    };
    assert!(add_letter(&c, &bad("sent", "2026-11-24")).is_err());
    assert!(add_letter(&c, &bad("asked", "2026-11-31")).is_err());
    assert!(
        add_letter(
            &c,
            &LetterInput {
                referee_id: 999,
                ..bad("asked", "")
            }
        )
        .is_err()
    );
    let received = add_letter(
        &c,
        &LetterInput {
            received_on: Some("2026-12-02".into()),
            ..bad("received", "2026-11-24")
        },
    )
    .unwrap();
    // A letter with no file and no dates is valid.
    let asked = letter_from(&c, lam, "to_ask");
    update_letter(
        &c,
        asked,
        &LetterInput {
            referee_id: lam,
            ..bad("asked", "2026-11-28")
        },
    )
    .unwrap();
    // Dates in words, with their year; received never before asked.
    let dates = |asked: &str, received: &str| LetterInput {
        received_on: Some(received.into()),
        ..bad("received", asked)
    };
    update_letter(&c, received, &dates("24 Nov 2026", "2 Dec 2026")).unwrap();
    let l = letter(&c, received).unwrap();
    assert_eq!(l.asked_on.as_deref(), Some("2026-11-24"));
    assert_eq!(l.received_on.as_deref(), Some("2026-12-02"));
    assert!(update_letter(&c, received, &dates("24 Nov", "")).is_err());
    assert!(update_letter(&c, received, &dates("2026-12-02", "2026-11-24")).is_err());
    let l = letter(&c, asked).unwrap();
    assert_eq!(
        (l.referee.as_str(), l.status.as_str()),
        ("Ms J. Lam", "asked")
    );
    assert_eq!(letter(&c, received).unwrap().referee, "Dr K. Y. Wong");
    assert_eq!(letters(&c).unwrap().len(), 2);

    assert!(remove_person(&c, wong).is_err(), "still a referee");
    remove_letter(&c, received).unwrap();
    remove_person(&c, wong).unwrap();
    assert!(person(&c, wong).is_err());
}

#[test]
fn applications_and_deadlines_for_today() {
    let c = db::open_in_memory().unwrap();
    assert!(add_application(&c, &input("X", Some("2027-02-30"), "planning")).is_err());
    let loan = ApplicationInput {
        kind: "loan".into(),
        ..input("X", None, "planning")
    };
    assert!(add_application(&c, &loan).is_err());
    assert!(add_application(&c, &input("X", None, "waiting")).is_err());
    assert!(add_application(&c, &input(" ", None, "planning")).is_err());

    let title = "Faculty of Engineering Scholarship 2027";
    let scholarship = add_application(&c, &input(title, Some("2027-01-15"), "drafting")).unwrap();
    add_application(
        &c,
        &input("Summer internship", Some("2026-12-20"), "submitted"),
    )
    .unwrap();
    let soon =
        add_application(&c, &input("Exchange", Some("2026-12-12 17:00"), "planning")).unwrap();
    add_application(&c, &input("Someday", None, "planning")).unwrap();
    let a = application(&c, scholarship).unwrap();
    assert_eq!(a.due.as_deref(), Some("2027-01-15T23:59"));
    assert_eq!(a.due_date(), chrono::NaiveDate::from_ymd_opt(2027, 1, 15));
    assert_eq!(a.subject_line(false), format!("Application for {title}"));
    assert_eq!(applications(&c).unwrap().last().unwrap().title, "Someday");

    // Today: still being prepared, due within the window.
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
    let ids = |days| {
        upcoming_deadlines(&c, today, days)
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(7), [soon]);
    assert_eq!(ids(60), [soon, scholarship]);
    let late = add_application(&c, &input("Missed", Some("2026-12-01"), "drafting")).unwrap();
    assert_eq!(ids(7), [late, soon], "past its deadline and not submitted");
    remove_application(&c, late).unwrap();

    let submitted = ApplicationInput {
        subject: Some("Re: scholarship".into()),
        ..input("Faculty scholarship", Some("2027-01-15"), "submitted")
    };
    update_application(&c, scholarship, &submitted).unwrap();
    assert_eq!(
        application(&c, scholarship).unwrap().subject_line(false),
        "Re: scholarship"
    );
    assert_eq!(ids(60), [soon], "submitted ones leave Today");
    assert_eq!(
        search::search(&c, "Faculty scholarship").unwrap()[0].area,
        "application"
    );
    remove_application(&c, scholarship).unwrap();
    assert!(application(&c, scholarship).is_err());
    assert!(update_application(&c, scholarship, &submitted).is_err());
}

#[test]
fn records_letters_and_folder_of_an_application() {
    let c = db::open_in_memory().unwrap();
    let app = add_application(&c, &input("Scholarship", None, "drafting")).unwrap();
    let wong = referee(&c, "Dr K. Y. Wong");
    let received = letter_from(&c, wong, "received");
    let asked = letter_from(&c, wong, "asked");
    let exp = add_section(&c, "Experience", "entries", false).unwrap();
    let president = add_entry(
        &c,
        exp,
        &EntryInput {
            title: "President".into(),
            ..EntryInput::default()
        },
    )
    .unwrap();

    include_entry(&c, app, president, true).unwrap();
    include_entry(&c, app, president, true).unwrap();
    include_letter(&c, app, received, true).unwrap();
    include_letter(&c, app, asked, true).unwrap();
    include_letter(&c, app, asked, false).unwrap();
    assert!(include_entry(&c, app, 999, true).is_err());
    assert_eq!(application_entries(&c, app).unwrap(), [president]);
    assert_eq!(application_letters(&c, app).unwrap()[0].id, received);
    assert_eq!(used_in(&c, president, false).unwrap()[0].id, app);
    assert_eq!(used_in(&c, received, true).unwrap().len(), 1);
    assert_eq!(used_in(&c, asked, true).unwrap().len(), 0);

    let copy = duplicate_application(&c, app).unwrap();
    let a = application(&c, copy).unwrap();
    assert_eq!(
        (a.title.as_str(), a.status.as_str()),
        ("Scholarship (copy)", "planning")
    );
    assert_eq!(application_entries(&c, copy).unwrap(), [president]);
    assert_eq!(application_letters(&c, copy).unwrap()[0].id, received);
    remove_application(&c, copy).unwrap();

    let dir = std::env::temp_dir().join(format!("bagel-cv-folder-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(application_folder(&c, app).unwrap(), None);
    assert!(set_application_folder(&c, app, &dir.join("missing")).is_err());
    set_application_folder(&c, app, &dir).unwrap();
    set_application_folder(&c, app, &dir).unwrap();
    assert_eq!(application_folder(&c, app).unwrap(), Some(dir.clone()));
    // An application's folder stays out of the course and assessment lists.
    assert!(crate::links::link(&c, 1).is_err());

    remove_application(&c, app).unwrap();
    assert_eq!(used_in(&c, president, false).unwrap().len(), 0);
    let links: i64 = c
        .query_row("SELECT count(*) FROM links", [], |r| r.get(0))
        .unwrap();
    assert_eq!(links, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_application_folder_stays_when_the_university_folder_changes() {
    let c = db::open_in_memory().unwrap();
    let dir = std::env::temp_dir().join(format!("bagel-cv-base-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["uni/Letter", "other", "sync"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    crate::links::set_base(&c, &dir.join("uni"), true).unwrap();
    let input = ApplicationInput {
        kind: "job".into(),
        title: "Site engineer".into(),
        status: "planning".into(),
        ..Default::default()
    };
    let app = add_application(&c, &input).unwrap();
    set_application_folder(&c, app, &dir.join("uni/Letter")).unwrap();
    crate::sync::turn_on(&c, &dir.join("sync"), "A").unwrap();
    crate::links::set_base(&c, &dir.join("other"), false).unwrap();
    assert_eq!(
        application_folder(&c, app).unwrap(),
        Some(dir.join("uni/Letter"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn exporting_again_keeps_the_same_folder_link() {
    let c = db::open_in_memory().unwrap();
    let id = add_application(&c, &input("Grant", None, "planning")).unwrap();
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let link = || -> (i64, i64) {
        let sql = "SELECT max(id), count(*) FROM links WHERE application_id = ?1";
        c.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    set_application_folder(&c, id, &dir).unwrap();
    let first = link();
    set_application_folder(&c, id, &dir).unwrap();
    assert_eq!(link(), first);
    let other = dir.join(format!("bagel-app-folder-{}", std::process::id()));
    std::fs::create_dir_all(&other).unwrap();
    set_application_folder(&c, id, &other).unwrap();
    assert_eq!(link(), first, "the same link, at its new place");
    assert_eq!(application_folder(&c, id).unwrap(), Some(other.clone()));
    std::fs::remove_dir_all(other).unwrap();
}

#[test]
fn a_letter_is_found_by_its_referees_new_name() {
    let c = db::open_in_memory().unwrap();
    let who = referee(&c, "Oldname");
    letter_from(&c, who, "to_ask");
    let new = PersonInput {
        name: "Newname".into(),
        ..PersonInput::default()
    };
    update_person(&c, who, &new).unwrap();
    let letters = |q: &str| -> i64 {
        let sql =
            "SELECT count(*) FROM search_index WHERE area = 'letter' AND search_index MATCH ?1";
        c.query_row(sql, [q], |r| r.get(0)).unwrap()
    };
    assert_eq!((letters("Newname"), letters("Oldname")), (1, 0));
}

#[test]
fn ticks_and_status_change_at_once() {
    let c = db::open_in_memory().unwrap();
    let app = add_application(&c, &input("Job", Some("2026-12-11 17:00"), "drafting")).unwrap();
    let section = add_section(&c, "Experience", "entries", false).unwrap();
    let [a, b, d] = ["One", "Two", "Three"].map(|title| {
        let e = EntryInput {
            title: title.into(),
            ..EntryInput::default()
        };
        add_entry(&c, section, &e).unwrap()
    });
    let ticked = || {
        let mut ids = application_entries(&c, app).unwrap();
        ids.sort_unstable();
        ids
    };
    let sorted = |mut ids: Vec<i64>| {
        ids.sort_unstable();
        ids
    };
    include_entries(&c, app, &[a, b]).unwrap();
    include_entries(&c, app, &[b, d]).unwrap();
    assert_eq!(ticked(), sorted(vec![b, d]));
    // one that is gone changes nothing
    assert!(include_entries(&c, app, &[a, -1]).is_err());
    assert_eq!(ticked(), sorted(vec![b, d]));

    let before = application(&c, app).unwrap();
    set_application_status(&c, app, "submitted").unwrap();
    let after = application(&c, app).unwrap();
    assert_eq!((&*after.status, &after.due), ("submitted", &before.due));
    assert!(set_application_status(&c, app, "sent").is_err());
}

#[test]
fn a_link_notes_and_words_left_out() {
    let c = db::open_in_memory().unwrap();
    let typed = |url: &str| ApplicationInput {
        url: Some(url.into()),
        notes: Some("Bring the portfolio".into()),
        ..input("Job", None, "planning")
    };
    let id = add_application(&c, &typed("careers.example.com/42")).unwrap();
    let words = ["team".to_owned(), "skills".to_owned()];
    set_left_out(&c, id, &words).unwrap();
    let a = application(&c, id).unwrap();
    assert_eq!(a.url.as_deref(), Some("https://careers.example.com/42"));
    assert_eq!(a.notes.as_deref(), Some("Bring the portfolio"));
    assert_eq!(a.left_out, words);
    for bad in ["javascript:alert(1)", "file:///etc/hosts", "see the email"] {
        assert!(add_application(&c, &typed(bad)).is_err(), "{bad}");
    }
}
