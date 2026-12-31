//! What Settings › Sync lists: removals with what went with them, and conflicts in words.

use rusqlite::params;

use super::tests::dump;
use super::tests_folder::{count, folder};
use super::tests_rows::{course, device, quiz, removed_id};
use super::*;
use crate::cv::{self, EntryInput, PersonInput};
use crate::{courses, db, library, links, search, settings, steps, timetable};

/// Everything each changed reaches the other, and both end the same.
fn both(a: &Connection, b: &Connection, ms: u64) {
    for i in 0..3 {
        let oa = flush(a, "aaaa", ms + i).unwrap();
        let ob = flush(b, "bbbb", ms + i).unwrap();
        apply(a, &ob, "aaaa").unwrap();
        apply(b, &oa, "bbbb").unwrap();
    }
    assert_eq!(dump(a), dump(b));
}

fn term(c: &Connection) -> i64 {
    courses::add_term(c, "Year 1", "T1", None, None).unwrap()
}

fn listed(c: &Connection) -> Vec<(String, String)> {
    let all = removed(c).unwrap().into_iter();
    all.map(|r| (r.name, r.what)).collect()
}

fn says(c: &Connection) -> Vec<String> {
    conflicts(c).unwrap().iter().map(Listed::says).collect()
}

#[test]
fn one_restore_brings_back_all_that_went_with_a_course() {
    let (a, b) = (device(), device());
    let t = term(&a);
    let (c, other) = (course(&a, t, "AA100"), course(&a, t, "BB200"));
    let early = quiz(&a, c);
    let work: Vec<i64> = (0..3).map(|_| quiz(&a, c)).collect();
    for q in &work {
        steps::add_step(&a, *q, "Read").unwrap();
        steps::add_step(&a, *q, "Write").unwrap();
    }
    both(&a, &b, 1_000);
    courses::remove_assessment(&a, early).unwrap();
    both(&a, &b, 2_000);
    courses::remove_course(&a, other, true).unwrap();
    both(&a, &b, 3_000);
    let before = dump(&b);
    courses::remove_course(&a, c, true).unwrap();
    both(&a, &b, 4_000);
    let line = |n: &str, w: &str| (n.to_owned(), w.to_owned());
    assert_eq!(
        listed(&b),
        [
            line("AA100 Hydraulics", "course, with 3 assessments and 6 steps"),
            line("BB200 Hydraulics", "course"),
            line("AA100 · Quiz 1", "assessment"),
        ]
    );
    restore(&b, removed(&b).unwrap()[0].id).unwrap();
    assert_eq!(dump(&b), before, "not the one removed before it");
    both(&a, &b, 5_000);
    assert_eq!(dump(&a), before);
    assert_eq!(listed(&b).len(), 2);
    assert_eq!(count(&b, "SELECT count(*) FROM steps"), 6);
}

fn weekly(n: u32) -> String {
    let events: Vec<String> = (8..8 + n)
        .map(|i| {
            format!(
                "BEGIN:VEVENT\r\nUID:{i}\r\nSUMMARY:AA100 Lecture\r\nDTSTART:20270111T{i:02}0000\r\n\
                 DTEND:20270111T{i:02}3000\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nEND:VEVENT\r\n"
            )
        })
        .collect();
    format!("BEGIN:VCALENDAR\r\n{}END:VCALENDAR\r\n", events.concat())
}

/// The emptied columns of what stays: classes, the lecturer of a course, a CV record.
#[test]
fn restore_brings_back_what_pointed_at_the_row() {
    let (a, b) = (device(), device());
    let year = term(&a);
    let (c, kept) = (course(&a, year, "AA100"), course(&a, year, "BB200"));
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 11).unwrap();
    timetable::import(&a, weekly(2), day).unwrap();
    let q = quiz(&a, kept);
    let person = PersonInput {
        name: "Dr Sample".into(),
        ..Default::default()
    };
    let person = cv::add_person(&a, &person).unwrap();
    a.execute(
        "UPDATE courses SET lecturer_id = ?2 WHERE id = ?1",
        [kept, person],
    )
    .unwrap();
    let section = cv::add_section(&a, "Projects", "entries", false).unwrap();
    let record = EntryInput {
        title: "Report".into(),
        ..Default::default()
    };
    let record = cv::add_entry(&a, section, &record).unwrap();
    a.execute(
        "UPDATE cv_entries SET assessment_id = ?2 WHERE id = ?1",
        [record, q],
    )
    .unwrap();
    both(&a, &b, 1_000);
    let before = dump(&a);
    courses::remove_course(&a, c, true).unwrap();
    courses::remove_assessment(&a, q).unwrap();
    cv::remove_person(&a, person).unwrap();
    both(&a, &b, 2_000);
    assert_ne!(dump(&b), before);
    for table in ["courses", "assessments", "people"] {
        restore(&b, removed_id(&b, table)).unwrap();
    }
    both(&a, &b, 3_000);
    assert_eq!(dump(&a), before);
}

#[test]
fn a_new_timetable_hides_no_other_removal() {
    let (a, b) = (device(), device());
    let t = term(&a);
    let gone = course(&a, t, "BB200");
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 11).unwrap();
    timetable::import(&a, weekly(10), day).unwrap();
    both(&a, &b, 1_000);
    courses::remove_course(&a, gone, true).unwrap();
    both(&a, &b, 2_000);
    timetable::import(&a, weekly(10), day).unwrap();
    both(&a, &b, 3_000);
    assert_eq!(listed(&b).len(), 1);
}

#[test]
fn every_removed_row_has_a_name() {
    let (a, b) = (device(), device());
    let t = term(&a);
    let q = quiz(&a, course(&a, t, "AA100"));
    a.execute_batch(
        "INSERT INTO people (id, name) VALUES (1, 'P1');
         INSERT INTO letters (id, referee_id, purpose, status) VALUES (5, 1, 'Exchange', 'received');
         INSERT INTO letters (id, referee_id, status) VALUES (6, 1, 'received');
         INSERT INTO applications (id, kind, title, status) VALUES (7, 'job', 'J', 'planning');
         INSERT INTO library_items (id, kind, title) VALUES (3, 'book', 'Handbook');",
    )
    .unwrap();
    a.execute(
        "INSERT INTO links (id, assessment_id, kind, path) VALUES (9, ?1, 'file', 'C:\\x\\brief.pdf')",
        [q],
    )
    .unwrap();
    library::add_use(&a, 3, links::Owner::Assessment(q), None).unwrap();
    cv::include_letter(&a, 7, 5, true).unwrap();
    settings::set(&a, "files.subfolders", Some("[\"Labs\"]")).unwrap();
    both(&a, &b, 1_000);
    cv::include_letter(&a, 7, 5, false).unwrap();
    settings::set(&a, "files.subfolders", None).unwrap();
    a.execute_batch("DELETE FROM letters; DELETE FROM links; DELETE FROM library_uses;")
        .unwrap();
    both(&a, &b, 2_000);
    let mut names: Vec<String> = listed(&b).into_iter().map(|r| r.0).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "AA100 · Quiz 1 · Handbook",
            "AA100 · Quiz 1 · brief.pdf",
            "P1",
            "P1 · Exchange"
        ]
    );
}

#[test]
fn a_conflict_says_what_it_is_about_and_stays_short() {
    let (a, b) = (device(), device());
    let t = term(&a);
    let q = quiz(&a, course(&a, t, "AA100"));
    a.execute("INSERT INTO cv_profile (id, name) VALUES (1, 'N')", [])
        .unwrap();
    both(&a, &b, 1_000);
    for (c, n, photo) in [(&a, 17, 300_000), (&b, 15, 300_001)] {
        courses::set_score(c, q, Some(f64::from(n))).unwrap();
        c.execute("UPDATE cv_profile SET photo = zeroblob(?1)", [photo])
            .unwrap();
    }
    both(&a, &b, 2_000);
    let mut all = says(&a);
    all.sort();
    assert_eq!(
        all,
        [
            "AA100 · Quiz 1 · mark: kept 15, replaced 17.",
            "N · photo: kept a picture or file, replaced a picture or file."
        ]
    );
    let kept = "SELECT max(length(kept)) FROM sync_conflicts";
    assert!(count(&a, kept) < 100);
    // one from before they were cut
    a.execute(
        "UPDATE sync_conflicts SET kept = '{\"b64\":\"' || hex(zeroblob(9000)) || '\"}'",
        [],
    )
    .unwrap();
    assert!(says(&a).iter().all(|s| s.len() < 200));
    assert_eq!(conflict_count(&a).unwrap(), 2);
}

#[test]
fn a_timetable_imported_twice_is_said_plainly() {
    let (a, b) = (device(), device());
    let day = chrono::NaiveDate::from_ymd_opt(2027, 1, 11).unwrap();
    timetable::import(&a, weekly(1), day).unwrap();
    both(&a, &b, 1_000);
    timetable::import(&a, weekly(2), day).unwrap();
    timetable::import(&b, weekly(3), day).unwrap();
    both(&a, &b, 2_000);
    let said = says(&a);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("The timetable was imported"));
}

/// A third computer that hears of two edits in the wrong order.
#[test]
fn only_the_computers_that_clashed_list_a_conflict() {
    let all = [device(), device(), device()];
    let [a, b, c] = &all;
    let id = course(a, term(a), "AA100");
    let first = flush(a, "aaaa", 1_000).unwrap();
    apply(b, &first, "bbbb").unwrap();
    apply(c, &first, "cccc").unwrap();
    let set = |x: &Connection, v: i64| {
        x.execute(
            "UPDATE courses SET target = ?1 WHERE id = ?2",
            params![v, id],
        )
        .unwrap();
    };
    set(b, 60);
    let two = flush(b, "bbbb", 2_000).unwrap();
    apply(a, &two, "aaaa").unwrap();
    set(a, 70); // a has seen b's edit
    let three = flush(a, "aaaa", 3_000).unwrap();
    apply(c, &three, "cccc").unwrap();
    apply(c, &two, "cccc").unwrap();
    assert_eq!(conflicts(c).unwrap(), []);
    // a real one: on both that made it, not on the third
    set(a, 80);
    set(b, 90);
    let (from_a, from_b) = (
        flush(a, "aaaa", 4_000).unwrap(),
        flush(b, "bbbb", 5_000).unwrap(),
    );
    apply(a, &from_b, "aaaa").unwrap();
    apply(b, &from_a, "bbbb").unwrap();
    apply(c, &from_b, "cccc").unwrap();
    apply(c, &from_a, "cccc").unwrap();
    let n = all.each_ref().map(|x| conflict_count(x).unwrap());
    assert_eq!(n, [1, 1, 0]);
}

#[test]
fn halves_of_one_change_from_two_computers() {
    let (a, b) = (device(), device());
    let day = |month, day| chrono::NaiveDate::from_ymd_opt(2027, month, day);
    let term = courses::add_term(&a, "Year 1", "T1", day(1, 11), day(3, 26)).unwrap();
    let taken = course(&a, term, "AA100");
    let (first, second) = (quiz(&a, taken), quiz(&a, taken));
    both(&a, &b, 1_000);
    // a mark here, "Mark submitted" there a moment later
    courses::set_score(&a, first, Some(87.0)).unwrap();
    let from_a = flush(&a, "aaaa", 2_000).unwrap();
    courses::set_status(&b, first, "submitted").unwrap();
    let from_b = flush(&b, "bbbb", 3_000).unwrap();
    apply(&a, &from_b, "aaaa").unwrap();
    apply(&b, &from_a, "bbbb").unwrap();
    both(&a, &b, 4_000);
    let x = courses::assessment(&a, first).unwrap();
    assert_eq!((x.status.as_str(), x.score), ("graded", Some(87.0)));
    clear_conflicts(&a).unwrap();

    // a mark here, a lower maximum there; the dates of the term
    courses::set_score(&a, second, Some(87.0)).unwrap();
    b.execute(
        "UPDATE assessments SET max_score = 50 WHERE id = ?1",
        [second],
    )
    .unwrap();
    a.execute("UPDATE terms SET starts = '2027-03-01'", [])
        .unwrap();
    b.execute("UPDATE terms SET ends = '2027-02-20'", [])
        .unwrap();
    both(&a, &b, 5_000);
    for x in [&a, &b] {
        let said = says(x);
        assert!(
            said.iter()
                .any(|s| s.contains("the mark 87 is above the maximum, 50")),
            "{said:?}"
        );
        let term = "Year 1 T1 starts on 2027-03-01 but ends on 2027-02-20";
        assert!(said.iter().any(|s| s.starts_with(term)), "{said:?}");
    }
    let n = conflict_count(&a).unwrap();
    // another edit of the mark that settles nothing says it again; one of the weight doesn't
    b.execute("UPDATE assessments SET weight = 5 WHERE id = ?1", [second])
        .unwrap();
    both(&a, &b, 6_000);
    assert_eq!(conflict_count(&a).unwrap(), n);
}

#[test]
fn a_new_name_is_searched_where_it_arrives() {
    let (a, b) = (device(), device());
    let c = course(&a, term(&a), "AA100");
    a.execute_batch(
        "INSERT INTO library_items (id, kind, title) VALUES (3, 'book', 'Handbook');
         INSERT INTO people (id, name) VALUES (1, 'Oldname');",
    )
    .unwrap();
    library::add_use(&a, 3, links::Owner::Course(c), None).unwrap();
    let l = cv::LetterInput {
        referee_id: 1,
        status: "received".into(),
        ..Default::default()
    };
    cv::add_letter(&a, &l).unwrap();
    both(&a, &b, 1_000);
    let hits = |x: &Connection, q: &str| search::search(x, q).unwrap().len();
    assert_eq!(hits(&b, "Reference letter"), 1);
    a.execute("UPDATE courses SET code = 'ZZ900'", []).unwrap();
    a.execute("UPDATE people SET name = 'Newname'", []).unwrap();
    both(&a, &b, 2_000);
    for (q, n) in [("ZZ900", 2), ("AA100", 0), ("Newname", 2), ("Oldname", 0)] {
        assert_eq!(hits(&b, q), n, "{q}");
    }
    a.execute("DELETE FROM library_uses", []).unwrap();
    both(&a, &b, 3_000);
    assert_eq!(hits(&b, "ZZ900"), 1, "the course alone");
}

/// The entry can't be written after the changes went in.
#[test]
fn changes_that_came_in_count_though_the_round_failed() {
    let dir = folder("lists-failed-round");
    let a = crate::db::open_in_memory().unwrap();
    course(&a, term(&a), "AA100");
    let code = turn_on(&a, &dir, "A").unwrap();
    add_device(&a).unwrap();
    let b = crate::db::open_in_memory().unwrap();
    join(&b, &dir, &code, "B").unwrap();
    a.execute("UPDATE courses SET target = 70", []).unwrap();
    run(&a).unwrap();
    let id = this_device(&b).unwrap().unwrap();
    let in_the_way = vault::root(&dir).join(format!("devices/{id}.tmp"));
    std::fs::create_dir_all(&in_the_way).unwrap();
    let before = read_so_far(&b).unwrap();
    assert!(run(&b).is_err());
    assert_eq!(
        count(&b, "SELECT count(*) FROM courses WHERE target = 70"),
        1
    );
    assert!(read_so_far(&b).unwrap() > before);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn the_other_value_can_be_taken() {
    let dir = folder("use-other");
    let a = db::open_in_memory().unwrap();
    let term = courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    let code = turn_on(&a, &dir, "Desk").unwrap();
    let id = courses::add_term(&a, "Year 1", "Term 2", None, None).unwrap();
    add_device(&a).unwrap();
    let b = db::open_in_memory().unwrap();
    join(&b, &dir, &code, "Laptop").unwrap();
    let name = |c: &Connection| -> String {
        c.query_row("SELECT name FROM terms WHERE id = ?1", [term], |r| r.get(0))
            .unwrap()
    };
    let set = |c: &Connection, name: &str| {
        c.execute("UPDATE terms SET name = ?2 WHERE id = ?1", (term, name))
            .unwrap();
    };
    set(&a, "Autumn");
    run(&a).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(3));
    set(&b, "Fall");
    run(&b).unwrap();
    run(&a).unwrap();
    assert_eq!(name(&a), "Fall");
    let list = conflicts(&b).unwrap();
    assert!(list.len() == 1 && list[0].usable && list[0].replaced == "Autumn");
    use_other(&b, list[0].id).unwrap();
    assert_eq!(
        (name(&b).as_str(), conflicts(&b).unwrap()),
        ("Autumn", vec![])
    );
    run(&b).unwrap();
    run(&a).unwrap();
    assert_eq!(name(&a), "Autumn");
    // one that no longer fits, or whose row is gone, says so
    for (lost, words) in [("\"Term 2\"", "doesn't fit"), ("\"x…\"", "whole")] {
        b.execute(
            "INSERT INTO sync_conflicts (id, tbl, row_id, col, kept, lost, at)
             VALUES (7, 'terms', ?1, 'name', '\"Autumn\"', ?2, '2027-01-01T10:00')",
            (term, lost),
        )
        .unwrap();
        let e = use_other(&b, 7).unwrap_err().to_string();
        assert!(e.contains(words), "{e}");
        clear_conflicts(&b).unwrap();
    }
    assert_ne!(id, term);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_round_with_nothing_new_writes_nothing() {
    let dir = folder("quiet-round");
    let a = db::open_in_memory().unwrap();
    turn_on(&a, &dir, "Desk").unwrap();
    run(&a).unwrap();
    let me = this_device(&a).unwrap().unwrap();
    let entry = vault::root(&dir).join(format!("devices/{me}.json"));
    let before = std::fs::read(&entry).unwrap();
    run(&a).unwrap();
    assert_eq!(std::fs::read(&entry).unwrap(), before);
    courses::add_term(&a, "Year 1", "Term 1", None, None).unwrap();
    run(&a).unwrap();
    assert_ne!(std::fs::read(&entry).unwrap(), before);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
