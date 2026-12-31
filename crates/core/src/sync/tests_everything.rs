//! One of everything, and every kind of change to it: the data and the search text end the same on
//! both computers, and Undo leaves them as they were. Invented data only.

use std::collections::BTreeSet;
use std::path::Path;

use super::tests::dump;
use super::tests_folder::{count, folder};
use super::tests_rows::{course, device, quiz};
use super::*;
use crate::courses::{self, CourseInput};
use crate::cv::{self, ApplicationInput, EntryInput, LetterInput, PersonInput};
use crate::library::{self, ItemInput};
use crate::links::{self, Owner};
use crate::{files, steps, timetable, undo};

fn index(c: &Connection) -> BTreeSet<String> {
    let mut st = c
        .prepare("SELECT area || ' ' || row_id || ': ' || text FROM search_index")
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect::<BTreeSet<String>>()
}

fn both(a: &Connection, b: &Connection, ms: u64) {
    for i in 0..3 {
        let (oa, ob) = (
            flush(a, "aaaa", ms + i).unwrap(),
            flush(b, "bbbb", ms + i).unwrap(),
        );
        apply(a, &ob, "aaaa").unwrap();
        apply(b, &oa, "bbbb").unwrap();
    }
    assert_eq!(dump(a), dump(b));
}

fn differ(a: &Connection, b: &Connection) -> Vec<String> {
    let (x, y) = (index(a), index(b));
    x.difference(&y)
        .map(|s| format!("here  {s}"))
        .chain(y.difference(&x).map(|s| format!("there {s}")))
        .collect()
}

fn person(name: &str) -> PersonInput {
    PersonInput {
        name: name.into(),
        ..Default::default()
    }
}

fn letter(referee: i64) -> LetterInput {
    LetterInput {
        referee_id: referee,
        purpose: Some("exchange".into()),
        asked_on: None,
        received_on: None,
        notes: None,
        status: "to_ask".into(),
    }
}

fn job(title: &str) -> ApplicationInput {
    ApplicationInput {
        kind: "job".into(),
        notes: None,
        url: None,
        title: title.into(),
        organisation: Some("Harbour".into()),
        due: None,
        description: None,
        recipient: None,
        subject: None,
        status: "planning".into(),
    }
}

fn input(code: &str, name: &str) -> CourseInput {
    CourseInput {
        code: code.into(),
        name: name.into(),
        credits: 3.0,
        ..Default::default()
    }
}

/// One of everything.
struct All {
    term: i64,
    term2: i64,
    course: i64,
    quiz: i64,
    item: i64,
    person: i64,
    letter: i64,
    app: i64,
    entry: i64,
    section: i64,
    project: i64,
    link: i64,
}

fn fill(a: &Connection, dir: &Path) -> All {
    let term = courses::add_term(a, "Year 1", "T1", None, None).unwrap();
    let term2 = courses::add_term(a, "Year 1", "T2", None, None).unwrap();
    let c = course(a, term, "AA100");
    let q = quiz(a, c);
    steps::add_step(a, q, "read").unwrap();
    let project = courses::add_project(a, "society", "Robocon", None, None).unwrap();
    let f = dir.join("w1.pdf");
    std::fs::write(&f, b"x").unwrap();
    let link = links::add_link(a, Owner::Course(c), "file", &f, Some("Week one")).unwrap();
    let page = Path::new("https://www.example.edu/aa100");
    links::add_link(a, Owner::Course(c), links::WEB, page, None).unwrap();
    let item = library::add_item(
        a,
        &ItemInput {
            kind: "book".into(),
            title: "Beams".into(),
            ..Default::default()
        },
    )
    .unwrap();
    library::add_use(a, item, Owner::Course(c), None).unwrap();
    library::add_use(a, item, Owner::Assessment(q), None).unwrap();
    let person_ = cv::add_person(a, &person("Dr Wong")).unwrap();
    let letter_ = cv::add_letter(a, &letter(person_)).unwrap();
    let section = cv::add_section(a, "Work", "entries", false).unwrap();
    let entry = cv::add_entry(
        a,
        section,
        &EntryInput {
            title: "Intern".into(),
            place: Some("Dock".into()),
            ..Default::default()
        },
    )
    .unwrap();
    cv::add_role(
        a,
        entry,
        &EntryInput {
            title: "Trainee".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let app = cv::add_application(a, &job("Engineer")).unwrap();
    cv::include_entry(a, app, entry, true).unwrap();
    cv::include_letter(a, app, letter_, true).unwrap();
    let out = dir.join("export");
    std::fs::create_dir_all(&out).unwrap();
    cv::set_application_folder(a, app, &out).unwrap();
    All {
        term,
        term2,
        course: c,
        quiz: q,
        item,
        person: person_,
        letter: letter_,
        app,
        entry,
        section,
        project,
        link,
    }
}

/// Every action here, then the search text here and on a computer that gets it by sync.
#[test]
fn every_change_ends_the_same_on_both_computers() {
    let dir = folder("seams-search");
    let (a, b) = (device(), device());
    let x = fill(&a, &dir);
    both(&a, &b, 1_000);
    assert_eq!(differ(&a, &b), [""; 0], "after filling");
    let mut ms = 2_000;
    let mut step = |what: &str, f: &dyn Fn(&Connection)| {
        f(&a);
        ms += 1_000;
        both(&a, &b, ms);
        assert_eq!(differ(&a, &b), [""; 0], "{what}");
    };
    step("label link", &|c| {
        links::set_label(c, x.link, Some("Week two"), &["notes".into()]).unwrap();
    });
    step("move course", &|c| {
        files::move_course(c, x.course, x.term2).unwrap();
    });
    step("rename project", &|c| {
        courses::update_course(c, x.project, &input("society", "Robotics")).unwrap();
    });
    step("archive", &|c| {
        courses::set_archived(c, x.project, true).unwrap();
    });
    step("best of a group", &|c| {
        let best = courses::Counts::Best {
            name: "Quizzes".into(),
            keep: 1,
            with: vec![],
        };
        let a = courses::assessment(c, x.quiz).unwrap();
        let same = courses::AssessmentInput {
            kind: a.kind,
            title: a.title,
            weight: a.weight,
            due: a.due.replace('T', " "),
            max_score: Some(a.max_score),
        };
        courses::save_assessment(c, x.quiz, &same, &best).unwrap();
    });
    step("notes", &|c| {
        library::set_notes(c, x.item, "", "a note on shear").unwrap();
    });
    step("remove use", &|c| {
        library::remove_use(c, x.item, Owner::Course(x.course)).unwrap();
    });
    step("save to CV", &|c| {
        cv::save_assessment(c, x.quiz, x.section).ok();
    });
    step("remove assessment", &|c| {
        courses::remove_assessment(c, x.quiz).unwrap();
    });
    step("remove course", &|c| {
        files::remove_course(c, x.course, true).unwrap();
    });
    step("remove entry", &|c| {
        cv::remove_entry(c, x.entry).unwrap();
    });
    step("remove letter", &|c| {
        cv::remove_letter(c, x.letter).unwrap();
    });
    step("remove app", &|c| {
        cv::remove_application(c, x.app).unwrap();
    });
    step("remove person", &|c| {
        cv::remove_person(c, x.person).unwrap();
    });
    step("remove term", &|c| {
        files::remove_term(c, x.term).unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every removal here, undone: data and search text as before.
#[test]
fn undo_leaves_everything_as_it_was() {
    let dir = folder("seams-undo");
    let a = device();
    let x = fill(&a, &dir);
    let check = |what: &str, f: &dyn Fn(&Connection) -> crate::Result<()>| {
        let was = (
            dump(&a),
            index(&a),
            count(&a, "SELECT count(*) FROM link_local_paths"),
        );
        let ((), u) = undo::record(&a, || f(&a)).unwrap();
        let note = u.run(&a);
        let now = (
            dump(&a),
            index(&a),
            count(&a, "SELECT count(*) FROM link_local_paths"),
        );
        assert_eq!(note.unwrap(), None, "{what}");
        let words: Vec<_> = was.1.symmetric_difference(&now.1).collect();
        assert_eq!(words, Vec::<&String>::new(), "{what}: search");
        assert_eq!((was.0, was.2), (now.0, now.2), "{what}");
    };
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 11).unwrap();
    timetable::import(&a, "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nSUMMARY:AA100 Lecture\r\nDTSTART:20270111T090000\r\nDTEND:20270111T100000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", day).unwrap();
    // that the user decided is noted for good (`courses::set_status`), so it is there from the start
    courses::set_status(&a, x.quiz, "pending").unwrap();
    check("submitted", &|c| {
        courses::set_status(c, x.quiz, "submitted")
    });
    check("remove use", &|c| {
        library::remove_use(c, x.item, Owner::Course(x.course))
    });
    check("remove item", &|c| files::remove_item(c, x.item));
    check("remove link", &|c| files::remove_link(c, x.link, false));
    check("remove assessment", &|c| {
        courses::remove_assessment(c, x.quiz)
    });
    check("remove course", &|c| {
        files::remove_course(c, x.course, true).map(drop)
    });
    check("remove project", &|c| {
        files::remove_course(c, x.project, true).map(drop)
    });
    check("remove entry", &|c| cv::remove_entry(c, x.entry));
    check("remove letter", &|c| cv::remove_letter(c, x.letter));
    check("remove application", &|c| cv::remove_application(c, x.app));
    std::fs::remove_dir_all(&dir).unwrap();
}
