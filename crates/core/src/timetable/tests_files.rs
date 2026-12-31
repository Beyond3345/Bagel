//! What timetable programs write that isn't the plain case, and which course a class goes to.

use super::*;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn event(lines: &str) -> String {
    format!("BEGIN:VEVENT\n{lines}\nEND:VEVENT\n")
}

fn base() -> (Connection, i64) {
    let c = crate::db::open_in_memory().unwrap();
    let (starts, ends) = (day(2027, 1, 11), day(2027, 5, 28));
    let term = courses::add_term(&c, "Year 1", "Term 1", Some(starts), Some(ends)).unwrap();
    (c, term)
}

fn input(code: &str) -> courses::CourseInput {
    courses::CourseInput {
        code: code.into(),
        name: "Sample".into(),
        credits: 3.0,
        ..Default::default()
    }
}

fn add(c: &Connection, term: i64, code: &str) -> i64 {
    courses::add_course(c, term, &input(code)).unwrap()
}

/// Imports one class on 2 March 2027 and gives its course.
fn owner_of(c: &Connection, lines: &str) -> Option<i64> {
    let file = event(&format!("DTSTART:20270302T140000\n{lines}"));
    import(c, file, day(2027, 2, 1)).unwrap();
    linked(c)
}

fn linked(c: &Connection) -> Option<i64> {
    classes_on(c, day(2027, 3, 2)).unwrap()[0].course_id
}

fn days(lines: &str, horizon: NaiveDate) -> Vec<NaiveDate> {
    let (classes, _) = parse(&event(&format!("SUMMARY:AA100\n{lines}")), horizon);
    classes.iter().map(|c| c.starts.date()).collect()
}

#[test]
fn a_class_finds_its_course_wherever_the_file_names_it() {
    let (c, term) = base();
    let civl = add(&c, term, "CIVL2101");
    let math = add(&c, term, "MATH1013");
    let art = add(&c, term, "ART");
    for (lines, want) in [
        (
            "SUMMARY:Lecture\nDESCRIPTION:CIVL2101 Structures",
            Some(civl),
        ),
        ("SUMMARY:Lecture\nCATEGORIES:Class,CIVL2101", Some(civl)),
        ("SUMMARY:Lecture\nLOCATION:Hall 3 (CIVL 2101)", Some(civl)),
        ("SUMMARY:Lecture\nDESCRIPTION:State of the art", None),
        ("SUMMARY:Art workshop", Some(art)),
        // the one named first, not the one added last
        ("SUMMARY:CIVL2101 Lecture (with MATH1013)", Some(civl)),
        ("SUMMARY:MATH1013 Lecture (with CIVL2101)", Some(math)),
        ("SUMMARY:CIVL-2101 Lecture", Some(civl)),
        ("SUMMARY:CIVL2101A Lecture", Some(civl)),
        ("SUMMARY:CIVL2101LEC01", Some(civl)),
        ("SUMMARY:CIVL21015", None),
    ] {
        assert_eq!(owner_of(&c, lines), want, "{lines}");
    }
    // a section's letters could be either course's
    add(&c, term, "CIVL2101A");
    let math101 = add(&c, term, "MATH101");
    assert_ne!(owner_of(&c, "SUMMARY:CIVL2101A"), Some(civl));
    assert_eq!(owner_of(&c, "SUMMARY:MATH101-3"), Some(math101));
    assert_eq!(owner_of(&c, "SUMMARY:MATH1013"), Some(math));

    let file = [
        event("SUMMARY:Lecture\nDTSTART:20270302T140000"),
        event("SUMMARY:CIVL2101\nDTSTART:20270303T140000"),
    ]
    .concat();
    let did = import(&c, file, day(2027, 2, 1)).unwrap();
    assert_eq!((did.classes, did.without_course), (2, 1));
}

#[test]
fn a_course_wins_over_a_project() {
    let (c, term) = base();
    let course = add(&c, term, "AA100");
    let project = courses::add_project(&c, "project", "Lecture notes", None, None).unwrap();
    assert_eq!(
        owner_of(&c, "SUMMARY:AA100 Lecture notes review"),
        Some(course)
    );
    assert_eq!(owner_of(&c, "SUMMARY:Lecture notes"), Some(project));
    courses::set_archived(&c, project, true).unwrap();
    assert_eq!(owner_of(&c, "SUMMARY:Lecture notes"), None);
}

#[test]
fn classes_find_a_course_that_comes_later() {
    let (c, term) = base();
    assert_eq!(owner_of(&c, "SUMMARY:AA100 Lecture"), None);
    let id = add(&c, term, "AA10");
    assert_eq!(linked(&c), None);
    courses::update_course(&c, id, &input("AA100")).unwrap();
    assert_eq!(linked(&c), Some(id));

    // what only the description said is never cleared or changed
    assert_eq!(
        owner_of(&c, "SUMMARY:Lecture\nDESCRIPTION:AA100\nLOCATION:BB200"),
        Some(id)
    );
    add(&c, term, "BB200");
    assert_eq!(linked(&c), Some(id));

    // the attempt moved to the class's own term gets it
    let later = courses::add_term(
        &c,
        "Year 2",
        "Term 1",
        Some(day(2028, 1, 10)),
        Some(day(2028, 5, 26)),
    )
    .unwrap();
    let again = add(&c, later, "CC300");
    assert_eq!(owner_of(&c, "SUMMARY:CC300"), Some(again));
    let first = add(&c, term, "CC300");
    assert_eq!(linked(&c), Some(first));
}

#[test]
fn a_time_in_utc_without_the_z_is_utc() {
    for zone in ["UTC", "\"Etc/UTC\"", "GMT", "Etc/GMT"] {
        let file = event(&format!("SUMMARY:A\nDTSTART;TZID={zone}:20270302T013000"));
        let (classes, _) =
            ics::parse_at(&file, day(2027, 12, 31), |t| t + chrono::Duration::hours(8));
        assert_eq!(classes[0].starts.to_string(), "2027-03-02 09:30:00");
    }
}

#[test]
fn a_rule_with_an_end_is_followed_to_it() {
    let soon = day(2027, 3, 1);
    let weekly = "DTSTART:20270111T090000\nRRULE:FREQ=WEEKLY";
    let until = days(&format!("{weekly};UNTIL=20271130T235900"), soon);
    assert_eq!(until.last(), Some(&day(2027, 11, 29)));
    let count = days(&format!("{weekly};COUNT=30"), soon);
    assert_eq!(count.len(), 30);
    // a year at most, and no further than before without an end
    let never = days(&format!("{weekly};UNTIL=99991231T235900"), soon);
    assert_eq!(never.last(), Some(&day(2028, 1, 10)));
    assert_eq!(days(weekly, soon).last(), Some(&soon));
}

#[test]
fn deadlines_and_cancelled_meetings_are_left_out() {
    let file = [
        event("SUMMARY:Essay due\nDTSTART:20270302T235900\nDTEND:20270302T235900"),
        event("SUMMARY:Canceled: AA100\nDTSTART:20270303T090000"),
        event("SUMMARY:AA100\nDTSTART:20270304T090000"),
    ]
    .concat();
    let (classes, skipped) = parse(&file, day(2027, 12, 31));
    assert_eq!((classes.len(), skipped), (1, 2));
    assert_eq!(classes[0].title, "AA100");
}

#[test]
fn rarer_forms_are_read() {
    let newest = [
        event("UID:a\nSEQUENCE:0\nSUMMARY:Old\nDTSTART:20270302T0900"),
        event("UID:a\nSEQUENCE:2\nSUMMARY:New\nDTSTART:20270302T1000"),
    ]
    .concat();
    // old Mac line ends too
    let (classes, _) = parse(&newest.replace('\n', "\r"), day(2027, 12, 31));
    assert_eq!(classes.len(), 1);
    assert_eq!(classes[0].title, "New");

    // RFC 5545's own example, moved to 2027: every two weeks from a Tuesday
    let rule = "DTSTART:20270803T090000\nRRULE:FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=";
    let on = |week: &str| -> Vec<NaiveDate> {
        let dates = days(&format!("{rule}{week}"), day(2027, 12, 31));
        dates.into_iter().collect()
    };
    let august = |days: [u32; 4]| days.map(|d| day(2027, 8, d));
    assert_eq!(on("SU"), august([3, 15, 17, 29]));
    assert_eq!(on("MO"), august([3, 8, 17, 22]));
}

#[test]
fn an_odd_character_does_not_refuse_the_file() {
    let (c, term) = base();
    let id = add(&c, term, "AA100");
    // folded inside a character, and one byte of another encoding
    let mut file = b"BEGIN:VEVENT\r\nSUMMARY:AA100 ".to_vec();
    let han = "\u{7d50}".as_bytes();
    file.extend(&han[..1]);
    file.extend(b"\r\n ");
    file.extend(&han[1..]);
    file.extend(b"\r\nLOCATION:Caf\xe9\r\nDTSTART:20270302T140000\r\nEND:VEVENT\r\n");
    import(&c, &file, day(2027, 2, 1)).unwrap();
    let class = &classes_on(&c, day(2027, 3, 2)).unwrap()[0];
    assert_eq!(class.title, "AA100 \u{7d50}");
    assert_eq!(class.location.as_deref(), Some("Caf\u{fffd}"));
    assert_eq!(class.course_id, Some(id));

    let text = event("SUMMARY:AA100 \u{7d50}\nDTSTART:20270302T140000");
    let mut wide = vec![0xFF, 0xFE];
    wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(import(&c, &wide, day(2027, 2, 1)).unwrap().classes, 1);
}
