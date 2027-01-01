//! What the import shows is what it does, and it knows what Bagel already has. Invented data only.

use super::tests::{day, plan, temp};
use super::*;
use crate::courses::AssessmentInput;
use crate::dates::Year;
use crate::files::{Folder, course_dir, rename_folder, subfolders, turn_on};
use crate::grades::Scale;
use crate::{db, study};

fn write(root: &Path, file: &str, text: &str) {
    std::fs::write(root.join(file), text).unwrap();
}

fn read(text: &str) -> CourseFile {
    parse_course_file(text, Year::nearest())
}

fn terms(c: &Connection) -> Vec<String> {
    let all = courses::terms(c).unwrap().into_iter();
    all.map(|t| t.name).collect()
}

fn codes(c: &Connection) -> Vec<String> {
    let mut st = c.prepare("SELECT code FROM courses ORDER BY id").unwrap();
    let all = st.query_map([], |r| r.get(0)).unwrap();
    all.map(rusqlite::Result::unwrap).collect()
}

fn found(folder: &str) -> FoundTerm {
    let (year, term) = term_name(folder).unwrap();
    FoundTerm {
        folder: folder.into(),
        year,
        term,
        inside: vec![],
        names: None,
    }
}

#[test]
fn the_preview_names_every_refusal_and_changes_nothing() {
    let root = temp("look-seen", &["Y1T1/COMP1080"]);
    write(
        &root,
        "Y1T1/COMP1080/bagel-course.txt",
        "target: A+\ngrade: HD\n| Quiz | 60% | 5 Oct | 8/10 |\n| Exam | 60% | 2025-12-10 | 70/100 |\n",
    );
    let c = db::open_in_memory().unwrap();
    study::use_grading(&c, Scale::Four, &Scale::Four.preset_bands()).unwrap();
    let old = (day("2024-09-02"), day("2024-12-20"));
    courses::add_term(&c, "Year 1", "Semester 1", Some(old.0), Some(old.1)).unwrap();
    let mut p = plan(&root, "Y1T1", &["COMP1080"], true);
    // one date is known here, the other comes from the file
    (p.terms[0].dates.starts, p.terms[0].dates.ends) =
        (Some(day("2025-09-01")), Some(day("2025-12-20")));
    for (name, due, known) in [
        ("Autumn", "2025-10-05", false),
        ("semester 1", "2024-10-05", true),
    ] {
        p.terms[0].name = name.into();
        let (shown, seen) = preview(&c, &p).unwrap();
        assert_eq!((terms(&c).len(), codes(&c).len()), (1, 0), "nothing kept");
        assert_eq!(seen[0].known, known);
        let course = &seen[0].courses[0];
        assert_eq!(course.problems.len(), 3, "{:?}", course.problems);
        assert!(
            course.news.iter().any(|n| n.contains(due)),
            "{:?}",
            course.news
        );
        assert_eq!(shown.courses, 1);
    }
    assert!(!root.join("Y1T1/COMP1080/Lectures").exists());
    // an empty code is refused with the folder's name
    p.terms[0].courses[0].code = " ".into();
    let e = preview(&c, &p).unwrap_err().to_string();
    assert!(e.starts_with("COMP1080: "), "{e}");
    // and the import does what was shown
    p.terms[0].courses[0].code = "COMP1080".into();
    let shown = preview(&c, &p).unwrap().0;
    assert_eq!(import(&c, &p).unwrap(), shown);
}

#[test]
fn a_course_with_another_code_is_known_by_its_folder() {
    for organise in [true, false] {
        let root = temp(&format!("recode{organise}"), &["Y1T1/COMP1080", "Y1T2"]);
        let c = db::open_in_memory().unwrap();
        let p = plan(&root, "Y1T1", &["COMP1080"], organise);
        import(&c, &p).unwrap();
        c.execute("UPDATE courses SET code = 'COMP1081'", [])
            .unwrap();
        let known = preview(&c, &p).unwrap().1[0].courses[0].known.clone();
        assert_eq!(
            known.map(|k| (k.code, k.by_folder)),
            Some(("COMP1081".into(), true))
        );
        assert_eq!(import(&c, &p).unwrap().courses, 0);
        if organise {
            continue;
        }
        // moved to another term, its folder still where it was
        let id: i64 = c
            .query_row("SELECT id FROM courses", [], |r| r.get(0))
            .unwrap();
        let t2 = courses::add_term(&c, "Year 1", "Term 2", None, None).unwrap();
        crate::files::move_course(&c, id, t2).unwrap();
        assert_eq!(import(&c, &p).unwrap().courses, 0);
        assert_eq!(codes(&c), ["COMP1081"]);
    }
}

#[test]
fn a_found_term_is_the_one_bagel_has_at_that_place() {
    let root = temp("places", &["Y1T1", "Y1T2", "Y1T3"]);
    let c = db::open_in_memory().unwrap();
    for n in ["Semester 2", "Semester 1"] {
        courses::add_term(&c, "Year 1", n, None, None).unwrap();
    }
    let known = |c: &Connection, root: &Path, f: &str, named| {
        known_term(c, root, &found(f), named)
            .unwrap()
            .map(|t| t.name)
    };
    assert_eq!(
        known(&c, &root, "Y1T1", false).as_deref(),
        Some("Semester 1")
    );
    assert_eq!(
        known(&c, &root, "Y1T2", false).as_deref(),
        Some("Semester 2")
    );
    assert_eq!(known(&c, &root, "Y1T3", false), None);
    assert_eq!(
        known(&c, &root, "Y1T1", true),
        None,
        "the setup file names it"
    );
    // the user says it is a term of its own
    let mut p = plan(&root, "Y1T1", &[], false);
    p.terms[0].term = Which::Named;
    p.terms[0].name = "Exchange".into();
    import(&c, &p).unwrap();
    assert_eq!(terms(&c).len(), 3);
}

#[test]
fn another_degrees_folder_is_not_mixed_with_this_one() {
    let mine = temp("degree-now", &["Y1T1/COMP5000"]);
    let c = db::open_in_memory().unwrap();
    let mut p = plan(&mine, "Y1T1", &["COMP5000"], true);
    p.terms[0].year = "Master 1".into();
    import(&c, &p).unwrap();
    let folder_of = |c: &Connection, year: &str| -> Option<String> {
        c.query_row("SELECT folder FROM terms WHERE year = ?1", [year], |r| {
            r.get(0)
        })
        .unwrap()
    };
    for organise in [false, true] {
        let old = temp(&format!("degree-old{organise}"), &["Y1T1/HIST1001"]);
        let mut p = plan(&old, "Y1T1", &["HIST1001"], organise);
        p.terms[0].year = format!("Bachelor {organise}");
        assert_eq!(root_is(&c, &old).unwrap(), Root::Other);
        assert!(
            known_term(&c, &old, &found("Y1T1"), false)
                .unwrap()
                .is_none()
        );
        let added = import(&c, &p).unwrap();
        assert_eq!((added.terms, added.courses), (1, 1));
        let (now, then) = (folder_of(&c, "Master 1"), folder_of(&c, &p.terms[0].year));
        assert_ne!(now, then, "one folder name for two terms");
        // nothing of this degree is made in the other's term folder
        assert_eq!(dirs(&old.join("Y1T1")), ["HIST1001"]);
        assert_eq!(import(&c, &p).unwrap().courses, 0, "known again");
    }
}

#[test]
fn a_folder_that_is_only_linked_gives_no_names() {
    let (uni, other) = (
        temp("link-uni", &["x"]),
        temp("link-other", &["Y3T1/ELEC3010/Lectures"]),
    );
    let c = db::open_in_memory().unwrap();
    turn_on(&c, &uni, &subfolders(&c).unwrap()).unwrap();
    import(&c, &plan(&other, "Y3T1", &["ELEC3010"], false)).unwrap();
    assert_eq!(crate::files::root(&c).unwrap(), Some(uni.clone()));
    let id: i64 = c
        .query_row("SELECT id FROM courses", [], |r| r.get(0))
        .unwrap();
    assert!(course_dir(&c, id).unwrap().unwrap().starts_with(&uni));
    assert_eq!(links::links(&c, Owner::Course(id)).unwrap().len(), 2);
}

#[test]
fn term_folder_names() {
    for (name, is) in [
        ("Y1T1", Some((1, 1))),
        ("y2 - t3", Some((2, 3))),
        ("Y1T1 2025-26", Some((1, 1))),
        ("Y1T1 (2)", Some((1, 1))),
        ("Y1T123", None),
        ("Y1T1 backup", None),
        ("YT1", None),
        ("CTF", None),
    ] {
        assert_eq!(term_name(name), is, "{name}");
    }
    let s = parse_setup_file("| Y1T1 | Year 1 | Autumn | | | | |\n| Y1T1 (2) | a | b | | | | |\n");
    assert_eq!((s.terms.len(), s.problems.len()), (1, 1));
    assert!(s.term(&found("Y1T1 2025-26")).is_some() && s.term(&found("Y1T1 (2)")).is_none());
}

#[test]
fn a_terms_own_number_names_its_folder() {
    let c = db::open_in_memory().unwrap();
    for (year, name, folder) in [
        ("Year 1", "Semester 2", "Y1T2"),
        ("Year 1", "Semester 1", "Y1T1"),
        ("Year 1", "Summer", "Y1T3"),
        ("大二", "第二學期", "Y2T2"),
        ("三年級", "上學期", "Y3T1"),
        ("Year 4", "Fall 2027", "Y4T1"),
    ] {
        let id = courses::add_term(&c, year, name, None, None).unwrap();
        assert_eq!(
            crate::files::term_folder(&c, id).unwrap(),
            folder,
            "{year} {name}"
        );
    }
}

#[test]
fn marks_and_dates_are_read_or_named() {
    let f = read(
        "name：結構分析\n| Quiz | 10,5% | 2027-03-01 | 7,5/10 |\n| Lab | 10% | 2027-03-02 | 11/10 | |\n\
         | 7/10 | Quiz 3 | 10% | 2027-04-01 |\n| Trip | 10% | 2027-03-20 | | 2027-03-01 |\n\
         | Test | 10% | 2027-05-20 | | ./2027-03-01; Labs; Midterm 25% |\n| Talk | 10% | 2027-05-20 | | Labs; Midterm 25% |\n",
    );
    assert_eq!(f.name.as_deref(), Some("結構分析"));
    let rows: Vec<_> = f.rows.iter().map(ToString::to_string).collect();
    assert_eq!(
        rows,
        [
            "Quiz (10.5%, 2027-03-01, 7.5/10)",
            "Lab (10%, 2027-03-02)",
            "Quiz 3 (10%, 2027-04-01, 7/10)",
            "Trip (10%, 2027-03-20)",
            "Test (10%, 2027-05-20)",
            "Talk (10%, 2027-05-20)",
        ]
    );
    assert_eq!(f.rows[4].files, ["./2027-03-01", "Labs", "Midterm 25%"]);
    assert_eq!(f.rows[5].files, ["Labs", "Midterm 25%"]);
    assert_eq!(f.problems.len(), 2, "{:?}", f.problems);
    assert!(f.problems[0].contains("11/10") && f.problems[1].contains("2027-03-01"));
}

#[test]
fn a_mark_goes_to_the_assessment_of_that_day_and_name() {
    let root = temp("sameday", &["Y1T1/COMP1080"]);
    let c = db::open_in_memory().unwrap();
    import(&c, &plan(&root, "Y1T1", &["COMP1080"], true)).unwrap();
    let id: i64 = c
        .query_row("SELECT id FROM courses", [], |r| r.get(0))
        .unwrap();
    for (title, due) in [
        ("Quiz", "2025-10-01"),
        ("Quiz", "2025-11-01"),
        ("Résumé", "2025-11-02"),
    ] {
        let a = AssessmentInput {
            kind: "quiz".into(),
            title: title.into(),
            weight: 10.0,
            due: due.into(),
            max_score: None,
        };
        courses::add_assessment(&c, id, &a).unwrap();
    }
    write(
        &root,
        "Y1T1/COMP1080/bagel-course.txt",
        "| Quiz | 10% | 2025-11-01 | 9/10 |\n| Re\u{301}sume\u{301} | 10% | 2025-11-02 | |\n",
    );
    reread(&c, id).unwrap();
    let marked: Vec<_> = (courses::assessments(&c, id).unwrap().into_iter())
        .map(|a| (a.due[..10].to_owned(), a.score))
        .collect();
    assert_eq!(
        marked,
        [
            ("2025-10-01".to_owned(), None),
            ("2025-11-01".to_owned(), Some(9.0)),
            ("2025-11-02".to_owned(), None)
        ]
    );
}

#[test]
fn bands_that_cannot_be_right_are_not_used() {
    let usual = Scale::FourThree.preset_bands();
    for bad in [
        "band: A+ 5 4.3",
        "band: F 10 0",
        "band: A 86 4.0\nband: a 84 4.0",
    ] {
        let f = parse_setup_file(&format!("grading: 4.3\n{bad}\n"));
        assert_eq!(f.problems.len(), 1, "{bad}: {:?}", f.problems);
        let g = f.grading.unwrap();
        assert!(!g.own_bands || bad.contains("84"), "{bad}");
        assert!(bad.contains("84") || g.bands.len() == usual.len());
    }
    // two grades from one mark are allowed, and stand in one order on every computer
    let g = parse_setup_file("grading: 4.3\nband: A+ 85 4.3\n");
    assert!(g.problems.is_empty(), "{:?}", g.problems);
    let bands = g.grading.unwrap().bands;
    let first = |bands: &[crate::grades::Band]| {
        let c = db::open_in_memory().unwrap();
        study::use_grading(&c, Scale::FourThree, bands).unwrap();
        study::bands(&c).unwrap()[0].grade.clone()
    };
    let turned: Vec<_> = bands.iter().rev().cloned().collect();
    assert_eq!((first(&bands), first(&turned)), ("A+".into(), "A+".into()));
}

#[test]
fn a_renamed_folder_is_followed() {
    let root = temp("follow", &["Y1T1/COMP1080"]);
    let c = db::open_in_memory().unwrap();
    let p = plan(&root, "Y1T1", &["COMP1080"], true);
    import(&c, &p).unwrap();
    let id: i64 = c
        .query_row("SELECT id FROM courses", [], |r| r.get(0))
        .unwrap();
    rename_folder(&c, Folder::Course(id), "Programming").unwrap();
    let mut p = plan(&root, "Y1T1", &["COMP1080"], true);
    p.terms[0].courses[0].folder = "Programming".into();
    p.terms[0].courses[0].code = "PROG".into();
    assert_eq!(import(&c, &p).unwrap().courses, 0);
}

#[test]
fn a_folder_is_worth_reading_before_bagel_makes_its_own() {
    let empty = temp("worth-empty", &["Photos", "Y1T1"]);
    assert!(!worth_reading(&empty));
    write(&empty, SETUP_FILE, "");
    assert!(worth_reading(&empty));
    assert!(worth_reading(&temp("worth", &["Y1T1/COMP1080"])));
}

#[test]
fn organising_again_leaves_course_folders_as_they_are() {
    let root = temp("again", &["Y1T1/ELEC 1010SEF/Slides"]);
    let c = db::open_in_memory().unwrap();
    let mut p = plan(&root, "Y1T1", &["ELEC 1010SEF"], true);
    p.subfolders.clear();
    import(&c, &p).unwrap();
    turn_on(&c, &root, &subfolders(&c).unwrap()).unwrap();
    assert_eq!(dirs(&root.join("Y1T1/ELEC 1010SEF")), ["Slides"]);
    // choosing the subfolders is another matter
    crate::files::fill_all(&c).unwrap();
    assert_eq!(dirs(&root.join("Y1T1/ELEC 1010SEF")).len(), 5);
}

#[test]
fn folders_in_peoples_own_words_are_imported_where_they_are() {
    let root = temp(
        "own-words",
        &[
            "Year 1/Semester 1/COMP1080/Lectures",
            "Year 1/Semester 2/MATH 1013",
            "Year 1/Clubs",
            "Year 2 Sem 1/ELEC2010",
            "PHYS1001",
            "Photos",
        ],
    );
    write(
        &root,
        SETUP_FILE,
        "| Y1T2 | Year 1 | Spring | 2026-01-12 | 2026-05-20 | | |\n",
    );
    let s = scan(&root);
    let seen: Vec<_> = (s.terms.iter())
        .map(|t| (t.folder.as_str(), t.year, t.term, t.inside.len()))
        .collect();
    assert_eq!(
        seen,
        [
            ("Year 1/Semester 1", 1, 1, 1),
            ("Year 1/Semester 2", 1, 2, 1),
            ("Year 2 Sem 1", 2, 1, 1),
            ("", 1, 1, 1),
        ]
    );
    assert_eq!(s.others, ["Photos", "Year 1/Clubs"]);
    let setup = s.setup.unwrap();
    assert!(setup.term(&s.terms[1]).is_some() && setup.term(&s.terms[3]).is_none());
    for organise in [false, true] {
        let c = db::open_in_memory().unwrap();
        let mut p = plan(&root, "Year 1/Semester 1", &["COMP1080"], organise);
        let mut top = plan(&root, "", &["PHYS1001"], organise).terms.remove(0);
        top.name = "Semester 2".into();
        p.terms.push(top);
        assert_eq!(import(&c, &p).unwrap().courses, 2);
        let mut linked = Vec::new();
        for id in crate::files::ids(&c, "SELECT id FROM links").unwrap() {
            linked.push(links::link(&c, id).unwrap().path);
        }
        for f in [
            "Year 1/Semester 1/COMP1080",
            "Year 1/Semester 1/COMP1080/Lectures",
            "PHYS1001",
        ] {
            assert!(linked.contains(&root.join(f)), "{f} in {linked:?}");
        }
        // the folder Bagel makes when it organises is another one
        assert_eq!(root.join("Y1T1/COMP1080").is_dir(), organise);
        assert!(root.join("Year 1/Semester 1/COMP1080").is_dir());
        assert_eq!(import(&c, &p).unwrap().courses, 0, "known when read again");
    }
}

#[test]
fn a_folder_with_code_and_name_gives_both() {
    let both = |f: &str| super::code_and_name(f);
    let steel = Some(("CIVL3110".to_owned(), "Steel Structures".to_owned()));
    assert_eq!(both("CIVL3110 Steel Structures"), steel);
    assert_eq!(both("civl 3110 - Steel Structures"), steel);
    assert_eq!(both("CIVL3110_Steel Structures"), steel);
    for none in ["CIVL3110", "ELEC 1010", "Notes", "Hydrology and Water"] {
        assert_eq!(both(none), None, "{none}");
    }
}
