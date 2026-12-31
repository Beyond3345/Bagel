//! The same thing done on two computers before they synced: it is there once afterwards, with what
//! was written on either.

use super::tests_folder::{count, folder};
use super::tests_rows::{course, device, quiz};
use super::*;
use crate::library::{self, ItemInput};
use crate::links::Owner;
use crate::{courses, cv, timetable};

const E: &str = "@book{h, title={Structural Analysis}, author={Hibbeler, R}, year={2017}}";

/// Two computers that have synced: a course with two quizzes.
fn pair() -> (Connection, Connection, [i64; 2]) {
    let (a, b) = (device(), device());
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let id = course(&a, term, "AA100");
    let works = [quiz(&a, id), quiz(&a, id)];
    apply(&b, &flush(&a, "aaaa", 1_000).unwrap(), "bbbb").unwrap();
    (a, b, works)
}

/// Each sends what it has, then reads the other's, until neither has more.
fn swap(a: &Connection, b: &Connection, ms: u64) {
    for i in 0..3 {
        let to_b = flush(a, "aaaa", ms + i * 10).unwrap();
        let to_a = flush(b, "bbbb", ms + i * 10 + 1).unwrap();
        apply(b, &to_b, "bbbb").unwrap();
        apply(a, &to_a, "aaaa").unwrap();
    }
}

fn notes(c: &Connection) -> Vec<Option<String>> {
    let all = library::items(c).unwrap();
    all.into_iter().map(|i| i.notes).collect()
}

#[test]
fn the_same_choice_on_both_is_there_once() {
    let (a, b, [work, _]) = pair();
    let input = ItemInput {
        kind: "book".into(),
        title: "Hydraulics".into(),
        ..Default::default()
    };
    let item = library::add_item(&a, &input).unwrap();
    a.execute_batch(
        "INSERT INTO cv_sections (id, title, kind) VALUES (1, 'S', 'entries');
         INSERT INTO cv_entries (id, section_id, title) VALUES (5, 1, 'Role'), (6, 1, 'Other');
         INSERT INTO applications (id, kind, title, status) VALUES (9, 'job', 'Site', 'planning');",
    )
    .unwrap();
    swap(&a, &b, 2_000);
    for c in [&a, &b] {
        library::add_use(c, item, Owner::Assessment(work), None).unwrap();
        cv::include_entry(c, 9, 5, true).unwrap();
        cv::include_entry(c, 9, 6, true).unwrap();
    }
    // the newer use came from the project's file
    b.execute(
        "UPDATE library_uses SET cite_key = 'h', bib_file = 'references.bib'",
        [],
    )
    .unwrap();
    swap(&a, &b, 3_000);
    for c in [&a, &b] {
        let sql = "SELECT count(*) FROM library_uses WHERE cite_key = 'h' AND bib_file IS NOT NULL";
        assert_eq!(count(c, sql), 1);
        assert_eq!(count(c, "SELECT count(*) FROM library_uses"), 1);
        assert_eq!(count(c, "SELECT count(*) FROM application_items"), 2);
    }
    assert_eq!(flush(&a, "aaaa", 9_000).unwrap(), []);
    assert_eq!(flush(&b, "bbbb", 9_000).unwrap(), []);
}

#[test]
fn a_reference_read_on_both_becomes_one_with_its_notes() {
    let dir = folder("twin");
    let bib = dir.join("references.bib");
    // on which copy the notes are, whether they have synced, and whether both fold at once
    for case in 0..8 {
        let (which, synced, both) = (case & 1, case & 2 > 0, case & 4 > 0);
        let (a, b, works) = pair();
        std::fs::write(&bib, E).unwrap();
        for c in [&a, &b] {
            for w in works {
                library::sync_project_bib(c, w, &bib).unwrap();
            }
        }
        swap(&a, &b, 2_000);
        let mut ids: Vec<i64> = library::items(&b).unwrap().iter().map(|i| i.id).collect();
        ids.sort_unstable();
        assert_eq!(ids.len(), 2);
        library::set_notes(&b, ids[which], "", "an hour of notes").unwrap();
        if synced {
            swap(&a, &b, 3_000);
        }
        for w in works {
            library::sync_project_bib(&a, w, &bib).unwrap();
            if both {
                library::sync_project_bib(&b, w, &bib).unwrap();
            }
        }
        swap(&a, &b, 4_000);
        for c in [&a, &b] {
            assert_eq!(notes(c), [Some("an hour of notes".into())], "case {case}");
            for w in works {
                let card = library::assessment_references(c, w).unwrap();
                assert_eq!(card.len(), 1, "case {case}");
                assert!(card[0].1.in_bib);
            }
        }
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// The file has the work under a second key too: the copy that goes may be the one that key found.
#[test]
fn a_copy_that_goes_is_not_looked_for_again() {
    let dir = folder("second-key");
    let bib = dir.join("references.bib");
    let doi = |key: &str| format!("@book{{{key}, title={{Frames}}, doi={{10.1000/xyz}}}}\n");
    for swapped in [false, true] {
        let (a, b, [work, _]) = pair();
        std::fs::write(&bib, doi("h")).unwrap();
        let (one, two) = if swapped { (&b, &a) } else { (&a, &b) };
        for c in [one, two] {
            library::sync_project_bib(c, work, &bib).unwrap();
        }
        swap(&a, &b, 2_000);
        std::fs::write(&bib, format!("{}{}", doi("k"), doi("h"))).unwrap();
        for c in [&a, &b] {
            library::sync_project_bib(c, work, &bib).unwrap();
        }
        swap(&a, &b, 3_000);
        assert_eq!(library::items(&a).unwrap().len(), 1);
        assert_eq!(library::items(&b).unwrap().len(), 1);
    }
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

#[test]
fn undo_of_unlink_lists_a_reference_once() {
    let dir = folder("unlink");
    let bib = dir.join("references.bib");
    let (a, _, [work, _]) = pair();
    std::fs::write(&bib, E).unwrap();
    library::sync_project_bib(&a, work, &bib).unwrap();
    let item = library::items(&a).unwrap()[0].id;
    let unlink = || library::remove_use(&a, item, Owner::Assessment(work));
    let ((), undo) = crate::undo::record(&a, unlink).unwrap();
    library::sync_project_bib(&a, work, &bib).unwrap();
    undo.run(&a).unwrap();
    let card = library::assessment_references(&a, work).unwrap();
    assert_eq!(card.len(), 1);
    assert!(card[0].1.in_bib);
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

fn ics(names: &[&str]) -> String {
    let one = |n: &&str| {
        format!(
            "BEGIN:VEVENT\nSUMMARY:{n}\nDTSTART:20270111T090000\nDTEND:20270111T100000\nEND:VEVENT\n"
        )
    };
    let all: String = names.iter().map(one).collect();
    format!("BEGIN:VCALENDAR\n{all}END:VCALENDAR\n")
}

fn day(c: &Connection) -> Vec<String> {
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 11).unwrap();
    let all = timetable::classes_on(c, day).unwrap();
    let mut names: Vec<String> = all.into_iter().map(|c| c.title).collect();
    names.sort();
    names
}

#[test]
fn a_timetable_imported_on_both_shows_once() {
    let today = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    let import = |c: &Connection, names: &[&str], add| {
        timetable::import_as(c, &ics(names), today, add).unwrap()
    };
    let (a, b, _) = pair();
    import(&a, &["AA100 old"], false);
    import(&b, &["AA100 new"], false);
    swap(&a, &b, 2_000);
    assert_eq!(day(&a), ["AA100 new"]);
    assert_eq!(day(&b), ["AA100 new"]);
    // a file added on each: both are there
    import(&a, &["Lab A", "AA100 new"], true);
    import(&b, &["Lab B"], true);
    assert_eq!(day(&a), ["AA100 new", "Lab A"], "not a second time");
    swap(&a, &b, 3_000);
    for c in [&a, &b] {
        assert_eq!(day(c), ["AA100 new", "Lab A", "Lab B"]);
        assert_eq!(timetable::count(c).unwrap(), 3);
    }
    // an older Bagel replaces them, without saying which import is the current one
    b.execute("DELETE FROM classes", []).unwrap();
    b.execute(
        "INSERT INTO classes (id, title, starts, ends)
           VALUES (?1, 'From beta 3', '2027-01-11T09:00', '2027-01-11T10:00')",
        [crate::db::new_id()],
    )
    .unwrap();
    swap(&a, &b, 4_000);
    assert_eq!(day(&a), ["From beta 3"]);
    import(&a, &["Lab C"], true);
    assert_eq!(day(&a), ["From beta 3", "Lab C"]);
    import(&a, &["AA100"], false);
    swap(&a, &b, 5_000);
    assert_eq!(day(&b), ["AA100"]);
}
