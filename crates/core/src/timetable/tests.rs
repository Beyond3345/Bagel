use super::*;

const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:CIVL 2101 Lecture\\, Structures\r\nLOCATION:Room\r\n  4.12\r\nDTSTART;TZID=\"(UTC+08:00) Somewhere\":20270301T090000\r\nDTEND;TZID=\"(UTC+08:00) Somewhere\":20270301T105000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=4\r\nEXDATE;TZID=\"(UTC+08:00) Somewhere\":20270303T090000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:Reading week\r\nDTSTART;VALUE=DATE:20270315\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nSUMMARY:MATH1001 Tutorial\r\nDTSTART:20270302T140000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn counts(i: Imported) -> (usize, usize) {
    (i.classes, i.skipped)
}

fn at(m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2027, m, d)
        .unwrap()
        .and_hms_opt(h, min, 0)
        .unwrap()
}

#[test]
fn parses_weekly_classes_with_exceptions() {
    let (c, skipped) = parse(ICS, NaiveDate::from_ymd_opt(2027, 12, 31).unwrap());
    assert_eq!(skipped, 1, "the all-day event");
    let starts: Vec<_> = c.iter().map(|c| c.starts).collect();
    // COUNT=4 is Mon 1, Wed 3 (excepted), Mon 8, Wed 10; the tutorial is Tue 2.
    assert_eq!(
        starts,
        [
            at(3, 1, 9, 0),
            at(3, 2, 14, 0),
            at(3, 8, 9, 0),
            at(3, 10, 9, 0)
        ]
    );
    assert_eq!(c[0].title, "CIVL 2101 Lecture, Structures");
    assert_eq!(c[0].location.as_deref(), Some("Room 4.12"));
    assert_eq!(c[0].ends, at(3, 1, 10, 50));
    assert_eq!(c[1].ends, at(3, 2, 15, 0), "no DTEND: one hour");
}

#[test]
fn import_links_courses_and_replaces() {
    let conn = crate::db::open_in_memory().unwrap();
    let term = crate::courses::add_term(&conn, "Year 1", "Term 1", None, None).unwrap();
    let input = crate::courses::CourseInput {
        code: "CIVL2101".into(),
        name: "Structures".into(),
        credits: 3.0,
        ..Default::default()
    };
    let civl = crate::courses::add_course(&conn, term, &input).unwrap();
    let today = NaiveDate::from_ymd_opt(2027, 2, 20).unwrap();
    assert_eq!(counts(import(&conn, ICS, today).unwrap()), (4, 1));
    let monday = classes_on(&conn, NaiveDate::from_ymd_opt(2027, 3, 1).unwrap()).unwrap();
    assert_eq!(monday[0].course_id, Some(civl));
    let tuesday = classes_on(&conn, NaiveDate::from_ymd_opt(2027, 3, 2).unwrap()).unwrap();
    assert_eq!(tuesday[0].course_id, None);
    let next = |d| next_classes(&conn, NaiveDate::from_ymd_opt(2027, 3, d).unwrap()).unwrap();
    assert_eq!((next(1), next(31)), (tuesday, vec![]));
    assert_eq!(
        import(&conn, ICS, today).unwrap().classes,
        4,
        "replaced, not doubled"
    );
    assert!(import(&conn, "BEGIN:VCALENDAR\nEND:VCALENDAR", today).is_err());
}

/// One event of `lines` in a calendar, read with local time 11 hours ahead of UTC.
fn starts(events: &[&str]) -> Vec<NaiveDateTime> {
    let text = format!(
        "BEGIN:VCALENDAR\n{}END:VCALENDAR\n",
        events
            .iter()
            .map(|e| format!("BEGIN:VEVENT\nSUMMARY:Class\n{e}\nEND:VEVENT\n"))
            .collect::<Vec<_>>()
            .concat()
    );
    let (classes, _) = ics::parse_at(&text, NaiveDate::from_ymd_opt(2027, 12, 31).unwrap(), |t| {
        t + chrono::Duration::hours(11)
    });
    classes.into_iter().map(|c| c.starts).collect()
}

#[test]
fn a_utc_class_lands_on_its_local_day() {
    // Monday 1 March 10:30 in Sydney is Sunday 23:30 UTC
    let weekly = "DTSTART:20270228T233000Z\nDTEND:20270301T003000Z\nRRULE:FREQ=WEEKLY;BYDAY=SU;UNTIL=20270314T233000Z";
    assert_eq!(
        starts(&[weekly]),
        [at(3, 1, 10, 30), at(3, 8, 10, 30), at(3, 15, 10, 30)]
    );
    // a holiday given as a bare date, in local time
    assert_eq!(
        starts(&[&format!("{weekly}\nEXDATE;VALUE=DATE:20270308")]),
        [at(3, 1, 10, 30), at(3, 15, 10, 30)]
    );
    // classes on two days in a row: the holiday takes only its own day's
    let two = "DTSTART:20270307T233000Z\nRRULE:FREQ=WEEKLY;BYDAY=SU,MO;COUNT=4\nEXDATE;VALUE=DATE:20270315";
    assert_eq!(
        starts(&[two]),
        [at(3, 8, 10, 30), at(3, 9, 10, 30), at(3, 16, 10, 30)]
    );
}

#[test]
fn moved_cancelled_and_extra_meetings() {
    let weekly = "UID:a\nDTSTART:20270301T090000\nDURATION:PT1H50M\nRRULE:FREQ=WEEKLY;COUNT=4";
    let moved = "UID:a\nRECURRENCE-ID:20270308T090000\nDTSTART:20270309T140000";
    let off = "UID:a\nRECURRENCE-ID:20270315T090000\nSTATUS:CANCELLED\nDTSTART:20270315T090000";
    let other = "UID:b\nDTSTART:20270308T090000\nRDATE:20270310T090000,20270311T090000";
    assert_eq!(
        starts(&[moved, weekly, off]),
        [at(3, 1, 9, 0), at(3, 9, 14, 0), at(3, 22, 9, 0)]
    );
    assert_eq!(
        starts(&[moved, other]),
        [
            at(3, 8, 9, 0),
            at(3, 9, 14, 0),
            at(3, 10, 9, 0),
            at(3, 11, 9, 0)
        ],
        "another series is left alone"
    );
}

#[test]
fn a_moved_meeting_without_a_title_keeps_the_series_one() {
    let text = "BEGIN:VEVENT\nUID:a\nSUMMARY:MATH1001\nLOCATION:Hall\nDTSTART:20270301T090000\nRRULE:FREQ=WEEKLY;COUNT=1\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20270301T090000\nDTSTART:20270302T090000\nEND:VEVENT\n";
    let (c, skipped) = parse(text, NaiveDate::from_ymd_opt(2027, 12, 31).unwrap());
    assert_eq!((c.len(), skipped), (1, 0));
    assert_eq!(
        (c[0].title.as_str(), c[0].starts),
        ("MATH1001", at(3, 2, 9, 0))
    );
    assert_eq!(c[0].location.as_deref(), Some("Hall"));
}

#[test]
fn a_reminder_is_not_the_class() {
    let text = "BEGIN:VEVENT\nSUMMARY:MATH1001 Lecture\nDTSTART:20270302T140000\nDURATION:PT1H50M\nBEGIN:VALARM\nSUMMARY:Alarm notification\nDURATION:PT5M\nEND:VALARM\nLOCATION:Hall\nEND:VEVENT\n";
    let (c, _) = parse(text, NaiveDate::from_ymd_opt(2027, 12, 31).unwrap());
    assert_eq!(c[0].title, "MATH1001 Lecture");
    assert_eq!(c[0].location.as_deref(), Some("Hall"));
    assert_eq!(c[0].ends, at(3, 2, 15, 50));
}

#[test]
fn a_class_goes_to_the_course_it_names() {
    assert!(owner::names_code("civl 2101 Lecture", "CIVL2101").is_some());
    assert!(owner::names_code("2027_CIVL2101-L01", "CIVL2101").is_some());
    assert!(owner::names_code("CIVL2101結構", "CIVL2101").is_some());
    assert!(owner::names_code("MATH1013 Lecture", "MATH101").is_none());
    assert!(owner::names_code("XMATH101", "MATH101").is_none());

    let conn = crate::db::open_in_memory().unwrap();
    let day = |m, d| NaiveDate::from_ymd_opt(2027, m, d);
    let old = courses::add_term(&conn, "Year 1", "Term 1", day(1, 1), day(5, 30)).unwrap();
    let new = courses::add_term(&conn, "Year 1", "Term 2", day(6, 1), day(9, 30)).unwrap();
    let add = |term, code: &str| {
        let input = courses::CourseInput {
            code: code.into(),
            name: "N".into(),
            credits: 3.0,
            ..Default::default()
        };
        courses::add_course(&conn, term, &input).unwrap()
    };
    let first = add(old, "MATH101");
    let again = add(new, "MATH101");
    let ics = "BEGIN:VEVENT\nSUMMARY:MATH101\nDTSTART:20270302T140000\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:MATH101\nDTSTART:20270702T140000\nEND:VEVENT\n";
    import(&conn, ics, day(2, 1).unwrap()).unwrap();
    let on = |m| classes_on(&conn, day(m, 2).unwrap()).unwrap()[0].course_id;
    assert_eq!((on(3), on(7)), (Some(first), Some(again)));
}

#[test]
fn classes_after_the_last_term_are_kept() {
    let conn = crate::db::open_in_memory().unwrap();
    let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);
    crate::courses::add_term(&conn, "Year 1", "Term 1", d(2026, 9, 1), d(2026, 12, 30)).unwrap();
    // next term isn't in Bagel yet
    let today = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
    assert_eq!(counts(import(&conn, ICS, today).unwrap()), (4, 1));
}
