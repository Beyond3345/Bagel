use super::setup_file::add_dates;
use super::*;
use crate::dates::Year;
use crate::db;
use crate::files::{course_dir, subfolders, turn_on};

#[test]
#[allow(clippy::too_many_lines)] // one folder, imported end to end
fn import_an_existing_university_folder() {
    let root = std::env::temp_dir().join(format!("bagel-adopt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in [
        "Y1T1/ELEC 1010SEF/Lectures",
        "Y1T1/ELEC 1010SEF/Tutorial Notes",
        "Y1T1/LC E007F",
        "Y1T1/Kickstart",
        "Y2T1/COMP1080SEF",
        "Robocon",
        "粵語",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("Y1T1/Exam List.pdf"), b"x").unwrap();
    std::fs::create_dir_all(root.join("Y1T1/ELEC 1010SEF/Labs")).unwrap();
    std::fs::write(root.join("Y1T1/ELEC 1010SEF/Labs/report.tex"), b"x").unwrap();
    std::fs::write(
        root.join("Y1T1/ELEC 1010SEF/bagel-course.txt"),
        "# written by an agent\nname: Electronics\ncredits: 3\ntarget: 80%\ngrade: b+\n\n\
         | Assessment | Weight | Due | Score |\n\
         | Quiz 1 | 10% | 2025-10-01 | 8/10 |\n\
         | Lab report | 30% | 2025-11-05 | 52.5/60 | Labs/report.tex; Labs |\n\
         | Final exam | 60% | 2025-12-15 | |\n\
         | Bonus quiz | 5% | 2025-12-01 | |\n\
         | Total | 100% | | |\n",
    )
    .unwrap();

    let scan = scan(&root);
    assert_eq!(scan.others, ["Robocon", "粵語"]);
    assert_eq!(scan.terms.len(), 2);
    let y1 = &scan.terms[0];
    assert_eq!((y1.year, y1.term), (1, 1));
    let codes: Vec<_> = y1.inside.iter().map(|f| f.code.as_deref()).collect();
    assert_eq!(codes, [Some("ELEC1010SEF"), None, Some("LCE007F")]);
    assert_eq!(course_code("ENGL"), None);
    assert_eq!(course_code("GEN1025").as_deref(), Some("GEN1025"));
    assert_eq!(term_name("y2 t1"), Some((2, 1)));

    let c = db::open_in_memory().unwrap();
    for b in crate::grades::Scale::FourThree.preset_bands() {
        c.execute(
            "INSERT INTO grade_bands (grade, from_percent, points) VALUES (?1, ?2, ?3)",
            crate::rusqlite::params![b.grade, b.from, b.points],
        )
        .unwrap();
    }
    let plan = Plan {
        root: root.clone(),
        organise: true,
        subfolders: vec!["Lectures".into(), "Tutorials".into()],
        grading: None,
        terms: vec![PlanTerm {
            folder: "Y1T1".into(),
            year: "Year 1".into(),
            name: "Semester 1".into(),
            dates: TermDates::default(),
            term: Which::Find,
            courses: vec![PlanCourse {
                folder: "ELEC 1010SEF".into(),
                code: "ELEC1010SEF".into(),
                name: "Electronics".into(),
                credits: 3.0,
                file: None,
            }],
        }],
        projects: vec![PlanProject {
            kind: "competition".into(),
            name: "Kickstart".into(),
            folders: vec!["Y1T1/Kickstart".into()],
        }],
    };
    let added = import(&c, &plan).unwrap();
    assert_eq!((added.terms, added.courses, added.projects), (1, 1, 1));
    let term = courses::terms(&c).unwrap()[0].id;
    let course = courses::courses(&c, term).unwrap()[0].id;
    assert_eq!(
        course_dir(&c, course).unwrap().unwrap(),
        root.join("Y1T1/ELEC 1010SEF"),
        "the course uses the folder that was there, not a new ELEC1010SEF"
    );
    assert!(!root.join("Y1T1/ELEC1010SEF").exists());
    assert!(
        root.join("Y1T1/ELEC 1010SEF/Tutorials").is_dir(),
        "missing subfolders are made"
    );
    let tagged = links::links(&c, links::Owner::Course(course)).unwrap();
    assert_eq!(
        tagged.len(),
        1,
        "Tutorial Notes is linked; Lectures is already the subfolder"
    );
    assert_eq!(tagged[0].tags, [links::TUTORIALS]);
    assert_eq!(added.assessments, 3);
    assert_eq!(
        added.problems.len(),
        1,
        "the 5% bonus takes it over 100%: {:?}",
        added.problems
    );
    let marked = courses::assessments(&c, course).unwrap();
    let lab = marked.iter().find(|a| a.title == "Lab report").unwrap();
    assert_eq!(
        (lab.score, lab.max_score, lab.status.as_str()),
        (Some(52.5), 60.0, "graded")
    );
    let lab_links = crate::links::links(&c, crate::links::Owner::Assessment(lab.id))
        .unwrap()
        .into_iter()
        .map(|l| l.kind)
        .collect::<Vec<_>>();
    assert_eq!(lab_links, vec!["file", "folder"]);
    let exam = marked.iter().find(|a| a.title == "Final exam").unwrap();
    assert_eq!(
        exam.status, "submitted",
        "a final grade closes unmarked work"
    );
    let row = courses::course(&c, course).unwrap();
    assert_eq!((row.target, row.grade.as_deref()), (Some(80), Some("B+")));
    let kickstart = courses::projects(&c).unwrap()[0].id;
    assert_eq!(
        links::links(&c, links::Owner::Course(kickstart))
            .unwrap()
            .len(),
        1
    );

    let again = import(&c, &plan).unwrap();
    assert_eq!(
        (again.terms, again.courses, again.projects, again.matched),
        (0, 0, 0, 2)
    );
    let _ = std::fs::remove_dir_all(&root);
}

pub(super) fn temp(name: &str, folders: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-adopt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for f in folders {
        std::fs::create_dir_all(dir.join(f)).unwrap();
    }
    dir
}

/// Year 1 Term 1 in `folder`, with one course per folder name, its code read from the name.
pub(super) fn plan(root: &Path, folder: &str, courses: &[&str], organise: bool) -> Plan {
    Plan {
        root: root.to_path_buf(),
        organise,
        subfolders: vec![],
        grading: None,
        terms: vec![PlanTerm {
            folder: folder.into(),
            year: "Year 1".into(),
            name: "Term 1".into(),
            dates: TermDates::default(),
            term: Which::Find,
            courses: courses
                .iter()
                .map(|c| PlanCourse {
                    folder: (*c).into(),
                    code: course_code(c).unwrap(),
                    name: "Course".into(),
                    credits: 3.0,
                    file: None,
                })
                .collect(),
        }],
        projects: vec![],
    }
}

#[test]
fn course_file_rows_and_encodings() {
    let f = parse_course_file(
        "| Assessment | Weight | Due |\n|:---|---|---:|\n| Lab 1 | 10% | 2027-10-01 | | Lab 1; a.pdf |\n",
        Year::nearest(),
    );
    assert!(f.problems.is_empty(), "{:?}", f.problems);
    assert_eq!(f.rows[0].files, ["Lab 1", "a.pdf"]);
    assert_eq!(course_code("MATH10560").as_deref(), Some("MATH10560"));
    assert_eq!(course_code("Notes 12"), None);

    let dir = temp("bytes", &[""]);
    let read = |bytes: &[u8]| {
        std::fs::write(dir.join(COURSE_FILE), bytes).unwrap();
        read_course_file(&dir, Year::nearest()).unwrap()
    };
    assert!(
        read_course_file(&dir, Year::nearest()).is_none(),
        "no file is no problem"
    );
    let name = Some("結構".to_owned());
    let utf16: Vec<u8> = "\u{feff}name: 結構"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(read("\u{feff}name: 結構".as_bytes()).name, name);
    assert_eq!(read(&utf16).name, name);
    let bad = read(b"name: \xb5\xb2\xba\xe3");
    assert!(bad.unreadable.is_some() && bad.problems.len() == 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_folder_that_is_there_is_used() {
    let root = temp("real", &["Y1-T1/ENGG 1010"]);
    std::fs::write(root.join("Y1-T1/ENGG 1010/w1.pdf"), b"x").unwrap();
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
    turn_on(&c, &root, &["Labs".into()]).unwrap(); // Bagel makes its own, empty Y1T1
    import(&c, &plan(&root, "Y1-T1", &["ENGG 1010"], true)).unwrap();
    let course = courses::courses(&c, term).unwrap()[0].id;
    let home = root.join("Y1-T1/ENGG 1010");
    assert_eq!(course_dir(&c, course).unwrap(), Some(home.clone()));
    assert!(!home.join("Labs").exists(), "no subfolders were asked for");
    assert_eq!(subfolders(&c).unwrap(), ["Labs"], "the setting stays");

    // the user renames the term's folder in Finder: links inside follow the next import
    let file = links::add_link(
        &c,
        Owner::Course(course),
        "file",
        &home.join("w1.pdf"),
        None,
    );
    std::fs::rename(root.join("Y1-T1"), root.join("y1 t1 new")).unwrap();
    import(&c, &plan(&root, "y1 t1 new", &["ENGG 1010"], true)).unwrap();
    assert!(!links::link(&c, file.unwrap()).unwrap().missing);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_spellings_of_one_code_are_one_course() {
    let root = temp("twice", &["Y1T1/ELEC1010", "Y1T1/elec 1010"]);
    let c = db::open_in_memory().unwrap();
    let added = import(&c, &plan(&root, "Y1T1", &["ELEC1010", "elec 1010"], true)).unwrap();
    assert_eq!(
        (added.courses, added.matched, added.problems.len()),
        (1, 0, 1)
    );
    let term = courses::terms(&c).unwrap()[0].id;
    let course = courses::courses(&c, term).unwrap()[0].id;
    let l = links::links(&c, Owner::Course(course)).unwrap();
    assert_eq!(l[0].path, root.join("Y1T1/elec 1010"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reading_a_course_file_again_only_adds() {
    let root = temp("readagain", &["Y1T1/ELEC1010/Labs"]);
    let c = db::open_in_memory().unwrap();
    let write = |text: &str| std::fs::write(root.join("Y1T1/ELEC1010/bagel-course.txt"), text);
    write("target: 80\n| Quiz 1 | 10% | 2027-10-01 | 8/10 |\n| Quiz 2 | 10% | 2027-11-01 | | Labs |\n")
        .unwrap();
    let p = plan(&root, "Y1T1", &["ELEC1010"], true);
    assert_eq!(import(&c, &p).unwrap().assessments, 2);
    let stored: String = c
        .query_row(
            "SELECT path FROM links WHERE assessment_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "Y1T1/ELEC1010/Labs", "works on another computer");

    write("target: 60\n| quiz 1 | 20% | 2027-10-09 | 1/10 |\n| Quiz 2 | 10% | 2027-11-01 | 15/20 | Labs |\n| Exam | 50% | 2027-12-01 | |\n")
        .unwrap();
    let term = courses::terms(&c).unwrap()[0].id;
    let course = courses::courses(&c, term).unwrap()[0].id;
    let added = reread(&c, course).unwrap();
    assert_eq!((added.assessments, added.marks), (1, 1));
    assert!(added.problems.is_empty(), "{:?}", added.problems);
    let list = courses::assessments(&c, course).unwrap();
    let marks: Vec<_> = list
        .iter()
        .map(|a| (a.weight, a.score, a.max_score))
        .collect();
    assert_eq!(
        marks,
        [
            (10.0, Some(8.0), 10.0),
            (10.0, Some(15.0), 20.0),
            (50.0, None, 100.0)
        ]
    );
    assert_eq!(courses::course(&c, course).unwrap().target, Some(80));
    let more = import(&c, &p).unwrap();
    assert_eq!((more.assessments, more.marks), (0, 0));
    std::fs::remove_file(root.join("Y1T1/ELEC1010/bagel-course.txt")).unwrap();
    assert!(reread(&c, course).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn importing_another_folder_keeps_library_files() {
    let root = temp("left", &["one", "two/Y1T1/ELEC1010", "sync"]);
    let c = db::open_in_memory().unwrap();
    turn_on(&c, &root.join("one"), &[]).unwrap();
    let file = root.join("one/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let input = crate::library::ItemInput {
        kind: "slides".into(),
        title: "Week 1".into(),
        file: Some(file.clone()),
        ..Default::default()
    };
    let id = crate::library::add_item(&c, &input).unwrap();
    crate::sync::turn_on(&c, &root.join("sync"), "A").unwrap();
    let added = import(&c, &plan(&root.join("two"), "Y1T1", &["ELEC1010"], true)).unwrap();
    assert_eq!(added.problems.len(), 0);
    let item = crate::library::item(&c, id).unwrap();
    assert_eq!((item.file, item.file_missing), (Some(file), false));
    std::fs::remove_dir_all(root).unwrap();
}

/// ENGG1010 in Y1T1 of `uni`, with Labs/w1.pdf linked to it: the course and the link.
fn linked_course(c: &Connection, uni: &Path) -> (i64, i64) {
    std::fs::create_dir_all(uni).unwrap();
    let term = courses::add_term(c, "Year 1", "Term 1", None, None).unwrap();
    let input = CourseInput {
        code: "ENGG1010".into(),
        name: "Course".into(),
        credits: 3.0,
        ..CourseInput::default()
    };
    let course = courses::add_course(c, term, &input).unwrap();
    turn_on(c, uni, &["Labs".into()]).unwrap();
    let file = uni.join("Y1T1/ENGG1010/Labs/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let link = links::add_link(c, Owner::Course(course), "file", &file, None).unwrap();
    (course, link)
}

#[test]
fn a_different_folder_leaves_the_shared_paths_alone() {
    let root = temp("other-root", &["two/Y1-T1/ENGG 1010/Labs", "sync"]);
    // the same file is there too, as in a copy of the old folder
    std::fs::write(root.join("two/Y1-T1/ENGG 1010/Labs/w1.pdf"), b"x").unwrap();
    let c = db::open_in_memory().unwrap();
    let (_, link) = linked_course(&c, &root.join("uni"));
    crate::sync::turn_on(&c, &root.join("sync"), "A").unwrap();
    import(&c, &plan(&root.join("two"), "Y1-T1", &["ENGG 1010"], true)).unwrap();
    let stored: String = c
        .query_row("SELECT path FROM links WHERE id = ?1", [link], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, "Y1T1/ENGG1010/Labs/w1.pdf", "every computer's path");
    let l = links::link(&c, link).unwrap();
    assert!(!l.missing && l.path == root.join("uni/Y1T1/ENGG1010/Labs/w1.pdf"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn links_follow_although_the_old_folder_was_made_again() {
    let root = temp("remade", &[]);
    let c = db::open_in_memory().unwrap();
    let (course, link) = linked_course(&c, &root);
    let empty = root.join("Y1T1/ENGG1010/Lectures");
    std::fs::create_dir_all(&empty).unwrap();
    let kept = links::add_link(&c, Owner::Course(course), "folder", &empty, None).unwrap();
    // the term and the course both renamed by hand, then Bagel makes its own again
    std::fs::rename(root.join("Y1T1"), root.join("Y1-T1")).unwrap();
    std::fs::rename(root.join("Y1-T1/ENGG1010"), root.join("Y1-T1/ENGG 1010")).unwrap();
    std::fs::remove_dir(root.join("Y1-T1/ENGG 1010/Lectures")).unwrap();
    crate::files::ensure_all(&c).unwrap();
    std::fs::create_dir_all(&empty).unwrap();
    import(&c, &plan(&root, "Y1-T1", &["ENGG 1010"], true)).unwrap();
    let l = links::link(&c, link).unwrap();
    assert_eq!(l.path, root.join("Y1-T1/ENGG 1010/Labs/w1.pdf"));
    assert!(!l.missing);
    let k = links::link(&c, kept).unwrap();
    assert!(!k.missing && k.path == empty, "only the old folder has it");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_term_that_keeps_its_folder_keeps_its_courses_folders() {
    let root = temp("two-terms", &["Y1-T1/ENGG 1010"]);
    let c = db::open_in_memory().unwrap();
    let (course, link) = linked_course(&c, &root);
    import(&c, &plan(&root, "Y1-T1", &["ENGG 1010"], true)).unwrap();
    assert_eq!(
        course_dir(&c, course).unwrap(),
        Some(root.join("Y1T1/ENGG1010")),
        "Y1T1 has files, so the course stays in it"
    );
    assert!(!links::link(&c, link).unwrap().missing);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_graded_course_keeps_its_pending_work() {
    let root = temp("graded", &[]);
    let c = db::open_in_memory().unwrap();
    let (course, _) = linked_course(&c, &root);
    courses::set_final_grade(&c, course, Some("78")).unwrap();
    let resit = parse_course_file("| Resit | 10% | 2027-10-01 |", Year::nearest())
        .rows
        .remove(0);
    let resit = courses::add_assessment(&c, course, &resit.assessment).unwrap();
    courses::set_status(&c, resit, "pending").unwrap();
    std::fs::write(
        root.join("Y1T1/ENGG1010/bagel-course.txt"),
        "| New | 10% | 2027-11-01 | |\n",
    )
    .unwrap();
    reread(&c, course).unwrap();
    let status: Vec<_> = courses::assessments(&c, course)
        .unwrap()
        .into_iter()
        .map(|a| (a.title, a.status))
        .collect();
    assert_eq!(
        status,
        [
            ("Resit".to_owned(), "pending".to_owned()),
            ("New".to_owned(), "submitted".to_owned())
        ]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn everything_a_course_file_adds_is_listed_first() {
    let root = temp("look", &[]);
    let c = db::open_in_memory().unwrap();
    let (course, _) = linked_course(&c, &root);
    let row = "| Quiz 1 | 10% | 2027-10-01 | |";
    let known = parse_course_file(row, Year::nearest())
        .rows
        .remove(0)
        .assessment;
    let quiz = courses::add_assessment(&c, course, &known).unwrap();
    std::fs::write(
        root.join("Y1T1/ENGG1010/bagel-course.txt"),
        format!("target: 80%\ngrade: 78\n{row} Labs |\n"),
    )
    .unwrap();
    let (dir, file) = file_of(&c, course).unwrap();
    let seen = look(&c, course, &dir, &file).unwrap();
    assert_eq!(
        seen.news,
        [
            "target 80%",
            "Labs for Quiz 1",
            "final grade 78 (marks unfinished assessments as handed in)"
        ]
    );
    let now = courses::course(&c, course).unwrap();
    assert_eq!((now.target, now.grade), (None, None), "only looked");
    assert_eq!(courses::assessment(&c, quiz).unwrap().status, "pending");
    assert_eq!(links::links(&c, Owner::Assessment(quiz)).unwrap(), []);
    assert!(c.is_autocommit());

    let added = reread(&c, course).unwrap();
    assert_eq!(added, seen);
    assert_eq!(
        added.from_files(),
        "1 linked file, 1 target and 1 final grade"
    );
    let again = look(&c, course, &dir, &file).unwrap();
    assert!(again.news.is_empty() && again.from_files().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

/// `text` as the course file of a new course in a folder of its own.
fn with_course_file(name: &str, text: &str) -> (Connection, PathBuf, i64, Added) {
    let root = temp(name, &["Y1T1/COMP1080/Slides", "Y1T1/COMP1080/Lectures"]);
    let dir = root.join("Y1T1/COMP1080");
    std::fs::write(dir.join("Outline.pdf"), b"x").unwrap();
    std::fs::write(root.join("Y1T1/private.txt"), b"x").unwrap();
    std::fs::write(dir.join(COURSE_FILE), text).unwrap();
    let c = db::open_in_memory().unwrap();
    let added = import(&c, &plan(&root, "Y1T1", &["COMP1080"], false)).unwrap();
    let id = c
        .query_row("SELECT id FROM courses", [], |r| r.get(0))
        .unwrap();
    (c, root, id, added)
}

#[test]
fn a_course_file_sets_the_look_and_the_places() {
    let (c, root, id, added) = with_course_file(
        "look-places",
        "icon: digital SYSTEMS\ncolour: Emerald\nguide: Outline.pdf\nlectures: Slides; Lectures\n",
    );
    assert!(added.problems.is_empty(), "{:?}", added.problems);
    assert_eq!((added.looks, added.files), (1, 3));
    let course = courses::course(&c, id).unwrap();
    let icon = crate::icons::named("Digital systems").unwrap().id;
    assert_eq!(
        (course.icon, course.hue),
        (Some(icon), Some("emerald".into()))
    );
    let tags = |c: &Connection| -> Vec<(String, Vec<String>)> {
        let mut v: Vec<_> = (links::links(c, Owner::Course(id)).unwrap().into_iter())
            .map(|l| {
                (
                    l.path.file_name().unwrap().to_str().unwrap().to_owned(),
                    l.tags,
                )
            })
            .collect();
        v.sort();
        v
    };
    let one = |t: &str| vec![t.to_owned()];
    let want = [
        ("COMP1080".to_owned(), vec![]),
        ("Lectures".to_owned(), one(links::LECTURES)),
        ("Outline.pdf".to_owned(), one(links::GUIDE)),
        ("Slides".to_owned(), one(links::LECTURES)),
    ];
    assert_eq!(tags(&c), want);
    // read again: nothing new, and the user's own choice stays
    c.execute("UPDATE courses SET hue = 'red'", []).unwrap();
    let again = import(&c, &plan(&root, "Y1T1", &["COMP1080"], false)).unwrap();
    assert_eq!((again.looks, again.files, again.news.len()), (0, 0, 0));
    assert_eq!(courses::course(&c, id).unwrap().hue.as_deref(), Some("red"));
    assert_eq!(tags(&c), want);
}

#[test]
fn an_icon_alone_brings_its_colour_and_wrong_ones_are_named() {
    let (c, _, id, _) = with_course_file("iconalone", "icon: Calculus\n");
    assert_eq!(
        courses::course(&c, id).unwrap().hue.as_deref(),
        Some("blue")
    );
    let (c, _, id, added) = with_course_file("wronglook", "icon: Dragons\ncolour: pink\n");
    let course = courses::course(&c, id).unwrap();
    // no colour of its own: the first free one
    assert_eq!((course.icon, course.hue.as_deref()), (None, Some("blue")));
    assert_eq!(added.problems.len(), 2, "{:?}", added.problems);
}

/// Remove can move a linked file inside the University folder to the Trash, so a course file must not
/// reach outside its own course (audit FIL-1).
#[test]
fn a_course_file_cannot_reach_outside_its_course() {
    for path in [
        "../private.txt",
        "Slides/../../private.txt",
        "/etc/hosts",
        "C:\\x.txt",
    ] {
        let text = format!("guide: {path}\n| A1 | 10% | 2025-10-01 | | {path} |\n");
        let (c, _, id, added) = with_course_file("outside", &text);
        assert_eq!(added.files, 0, "{path}");
        assert_eq!(added.problems.len(), 2, "{path}: {:?}", added.problems);
        assert_eq!(courses::assessments(&c, id).unwrap().len(), 1);
    }
}

pub(super) fn day(s: &str) -> chrono::NaiveDate {
    s.parse().unwrap()
}

#[test]
fn a_setup_file_gives_terms_their_dates_and_the_grading() {
    let root = temp("setup", &["Y1T1/COMP1080", "Y1T2/COMP2000"]);
    std::fs::write(
        root.join(SETUP_FILE),
        "# made up\nband: A 86 4\ngrading: 4.3\n\n\
         | Folder | Year | Name | Starts | Ends | Exams from | Exams to |\n|---|---|---|---|---|---|---|\n\
         | y1 t1 | Year 1 | Autumn | 2025-09-01 | 2025-12-20 | 2025-12-09 | 2025-12-20 |\n\
         | Y1T2 | | | 2026-01-12 | 2026-05-10 | 2026-05-04 | 2026-05-20 |\n",
    )
    .unwrap();
    std::fs::write(
        root.join("Y1T1/COMP1080").join(COURSE_FILE),
        "grade: B+\ntarget: A\n| Quiz | 10% | 5 Oct |\n",
    )
    .unwrap();
    let found = scan(&root);
    let setup = found.setup.unwrap();
    // the second term's exams end after it: named before the import, and only they are left out
    assert_eq!(setup.problems.len(), 1, "{:?}", setup.problems);
    assert_eq!(
        setup.term(&found.terms[0]).unwrap().name.as_deref(),
        Some("Autumn")
    );
    let c = db::open_in_memory().unwrap();
    let mut p = plan(&root, "Y1T1", &["COMP1080"], false);
    p.terms
        .extend(plan(&root, "Y1T2", &["COMP2000"], false).terms);
    p.terms[1].name = "Term 2".into();
    for (t, found) in p.terms.iter_mut().zip(&found.terms) {
        t.dates = setup.term(found).unwrap().dates;
    }
    p.grading = setup.grading;
    let added = import(&c, &p).unwrap();
    assert_eq!((added.dated, added.grading, added.grades), (2, true, 1));
    assert!(added.problems.is_empty(), "{:?}", added.problems);
    let terms = courses::terms(&c).unwrap();
    assert_eq!(terms[0].starts, Some(day("2025-09-01")));
    assert_eq!(terms[0].exams, Some((day("2025-12-09"), day("2025-12-20"))));
    assert_eq!(
        (terms[1].ends, terms[1].exams),
        (Some(day("2026-05-10")), None)
    );
    let course = &courses::courses(&c, terms[0].id).unwrap()[0];
    assert_eq!(
        (course.target, course.grade.as_deref()),
        (Some(86), Some("B+"))
    );
    let quiz = &courses::assessments(&c, course.id).unwrap()[0];
    assert!(quiz.due.starts_with("2025-10-05"), "{}", quiz.due);
    // the user's own dates and bands stay
    c.execute(
        "UPDATE terms SET starts = '2025-09-08' WHERE id = ?1",
        [terms[0].id],
    )
    .unwrap();
    let seen = &preview(&c, &p).unwrap().1[0];
    assert_eq!(seen.dates.starts, Some(day("2025-09-08")));
    assert!(seen.problems[0].contains("keeps the dates"), "{seen:?}");
    let again = import(&c, &p).unwrap();
    assert_eq!((again.dated, again.grading), (0, false));
    assert_eq!(
        courses::terms(&c).unwrap()[0].starts,
        Some(day("2025-09-08"))
    );
    assert!(again.problems.iter().any(|p| p.contains("keeps the dates")));
}

#[test]
fn impossible_term_dates_are_named_before_the_import() {
    let row = |s: &str| parse_setup_file(&format!("| Y1T1 | | | {s} |"));
    let f = row("2024-09-02 | 2024-01-20 | | ");
    assert_eq!(
        (f.problems.len(), f.terms[0].dates),
        (1, TermDates::default())
    );
    let f = row("2025-09-01 | 2025-12-20 | 2025-12-20 | 2025-12-09");
    assert_eq!((f.problems.len(), f.terms[0].dates.exams), (1, None));
    assert!(f.terms[0].dates.ends.is_some());
}

#[test]
fn a_term_name_bagel_refuses_names_its_folder() {
    let root = temp("oddterm", &["Y1T1/COMP1080"]);
    let mut p = plan(&root, "Y1T1", &["COMP1080"], false);
    p.terms[0].name = "Term 99999".into();
    let e = import(&db::open_in_memory().unwrap(), &p).unwrap_err();
    assert!(e.to_string().starts_with("Y1T1: "), "{e}");
}

#[test]
fn a_folder_is_linked_once_however_it_is_written() {
    // on a disk that tells cases apart, `lectures` is another name for the one folder too
    for line in ["lectures: lectures", "lectures: ./Lectures/"] {
        let (c, _, id, added) = with_course_file("spelling", line);
        assert!(added.problems.is_empty(), "{:?}", added.problems);
        let paths: Vec<_> = (links::links(&c, Owner::Course(id)).unwrap().into_iter())
            .filter(|l| l.tags == [links::LECTURES])
            .map(|l| l.path.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(paths, ["Lectures"], "{line}");
    }
    // a link an earlier version stored with a slash at its end
    let (c, root, ..) = with_course_file("slash", "| A1 | 10% | 2025-10-01 | | Slides/ |");
    c.execute(
        "UPDATE links SET path = path || '/' WHERE assessment_id IS NOT NULL",
        [],
    )
    .unwrap();
    let again = import(&c, &plan(&root, "Y1T1", &["COMP1080"], false)).unwrap();
    assert_eq!((again.files, again.problems.len()), (0, 0));
}

#[test]
fn places_keep_what_the_folder_name_and_the_user_say() {
    let text = "notes: Lectures; Outline.pdf\nguide: Outline.pdf\nlectures: Slides\n";
    let (c, root, id, _) = with_course_file("twoplaces", text);
    let tags = |name: &str| {
        let all = links::links(&c, Owner::Course(id)).unwrap();
        let l = all.into_iter().find(|l| l.path.ends_with(name)).unwrap();
        (l.id, l.tags)
    };
    assert_eq!(tags("Lectures").1, [links::LECTURES, links::NOTES]);
    assert_eq!(tags("Outline.pdf").1.len(), 2);
    // moved by the user: importing again leaves it there
    links::set_label(&c, tags("Slides").0, None, &[links::TUTORIALS.to_owned()]).unwrap();
    let again = import(&c, &plan(&root, "Y1T1", &["COMP1080"], false)).unwrap();
    assert!(again.news.is_empty(), "{:?}", again.news);
    assert_eq!(tags("Slides").1, [links::TUTORIALS]);
}

#[test]
fn looking_at_a_course_uses_the_grading_the_import_will() {
    let (c, root, id, _) = with_course_file("lookgrading", "name: X\n");
    let g = |t: &str| parse_setup_file(t).grading.unwrap();
    let seven = g("grading: 7-point");
    crate::study::use_grading(&c, seven.scale, &seven.bands).unwrap();
    let file = parse_course_file("target: A-\ngrade: B+\n", Year::nearest());
    let dir = root.join("Y1T1/COMP1080");
    let before = look(&c, id, &dir, &file).unwrap();
    assert_eq!(before.news.len(), 0, "{:?}", before.news);
    let mut p = plan(&root, "Y1T1", &["COMP1080"], true);
    p.grading = Some(g("grading: 4.3"));
    p.terms[0].courses[0].file = Some(Ok("target: A-\ngrade: B+\n".into()));
    let news = &preview(&c, &p).unwrap().1[0].courses[0].news;
    assert_eq!(news.len(), 2, "{news:?}");
    assert_eq!(crate::study::scale(&c).unwrap(), Some(seven.scale));
}

#[test]
fn a_setup_file_names_what_it_cannot_read() {
    let f = parse_setup_file(
        "grading: 5.0\nband: A+ 90 4.3\nterms: 2\n| Kickstart | | |\n\
         | Y1T1 | Year 1 | Autumn | 1 Sep | 2025-12-20 | 2025-12-09 | |\n| Y1T1 | | | |\n",
    );
    assert!(f.grading.is_none());
    assert_eq!(f.problems.len(), 6, "{:?}", f.problems);
    assert_eq!(f.terms.len(), 1);
    let d = f.terms[0].dates;
    assert_eq!((d.starts, d.ends), (None, Some(day("2025-12-20"))));
    // a system without bands of its own leaves the ones edited in Bagel
    let g = |t: &str| parse_setup_file(t).grading.unwrap();
    let c = db::open_in_memory().unwrap();
    crate::study::use_grading(
        &c,
        crate::grades::Scale::Seven,
        &g("grading: 7-point").bands,
    )
    .unwrap();
    crate::study::set_band(&c, "HD", 80.0, 7.0).unwrap();
    assert!(!grading_differs(&c, &g("grading: 7-point")).unwrap());
    assert!(grading_differs(&c, &g("grading: 7-point\nband: HD 85 7")).unwrap());
    assert!(grading_differs(&c, &g("grading: WAM")).unwrap());
}

/// docs/agent-folder-guide.md is all a preparing agent reads. When this fails, update the guide
/// (its last section says where), not the test.
#[test]
fn the_agent_guide_matches_bagel() {
    let guide = include_str!("../../../../../docs/agent-folder-guide.md").replace("\r\n", "\n");
    let has = |what: &str| assert!(guide.contains(what), "the agent guide lacks: {what}");
    has(&format!("Bagel {} ", env!("CARGO_PKG_VERSION")));
    let block = |which: &str| {
        let after = guide.split(&format!("tests: {which} -->\n```\n")).nth(1);
        after.unwrap().split("```").next().unwrap().to_owned()
    };
    let setup = parse_setup_file(&block("setup example"));
    assert!(setup.problems.is_empty(), "{:?}", setup.problems);
    assert!(setup.grading.is_some_and(|g| g.own_bands));
    assert!(setup.terms.iter().all(|t| t.dates.exams.is_some()));
    // and Bagel takes its dates
    let c = db::open_in_memory().unwrap();
    for t in &setup.terms {
        let (year, name) = (t.year.clone().unwrap(), t.name.clone().unwrap());
        let id = courses::add_term(&c, &year, &name, None, None).unwrap();
        let mut added = Added::default();
        add_dates(&c, id, "", t.dates, &mut added).unwrap();
        assert!(added.problems.is_empty(), "{:?}", added.problems);
    }
    let f = parse_course_file(&block("example"), Year::nearest());
    assert!(f.problems.is_empty(), "{:?}", f.problems);
    assert!(f.name.is_some() && f.credits.is_some() && f.target.is_some() && f.grade.is_some());
    assert!(f.icon.is_some() && f.hue.is_some() && f.places.len() == 4);
    let mut cv = crate::cv::parse_text(&block("cv example"));
    let top = crate::cv::take_top(&mut cv);
    assert_eq!((top.name.is_some(), top.contacts.len()), (true, 2));
    let read: Vec<_> = (cv.iter())
        .map(|s| (s.title.as_str(), s.records.len()))
        .collect();
    assert_eq!(
        read,
        [
            ("Education", 1),
            ("Experience", 1),
            ("Awards", 1),
            ("Technical skills", 2),
            ("Languages", 2),
        ]
    );
    let job = &cv[1].records[0];
    assert_eq!(job.title, "Engineering Intern, Example Consultants");
    assert_eq!(job.ends.as_deref(), Some("2026-08"));
    assert_eq!(job.lines.len(), 2);
    let a = crate::cv::parse_applications(&block("applications example"));
    let seen = crate::cv::preview_applications(&c, &a).unwrap();
    assert!(a.problems.is_empty() && seen.len() == 2);
    // the example's three files and two CV records aren't here; every line itself reads
    assert_eq!(seen[0].problems.len(), 5, "{:?}", seen[0].problems);
    assert!(seen[1].problems.is_empty(), "{:?}", seen[1].problems);
    for word in (crate::cv::APPLICATION_KINDS.iter()).chain(&crate::cv::APPLICATION_STATUSES) {
        has(&format!("`{word}`"));
    }
    for hue in crate::icons::HUES {
        has(&format!("`{hue}`"));
    }
    let rows: Vec<_> = f.rows.iter().map(ToString::to_string).collect();
    assert_eq!(
        rows,
        [
            "Quiz 1 (10%, 2025-10-01, 8/10)",
            "Lab report 1 (15%, 2025-10-20 17:00, 52.5/60)",
            "Midterm test (25%, 2025-11-03)",
            "Final exam (50%, 2025-12-15 09:30)",
        ]
    );
    assert_eq!(f.rows[1].files, ["Labs/Lab 1", "Labs/Lab 1/report.tex"]);
    for kind in courses::KINDS {
        has(&format!("| {kind} |"));
    }
    for icon in crate::icons::index() {
        let row = guide
            .lines()
            .find(|l| l.starts_with(&format!("| {} | {} |", icon.group, icon.hue)));
        let named = row.is_some_and(|l| l.contains(&icon.label));
        assert!(named, "the agent guide lacks the icon {}", icon.label);
    }
    for scale in crate::grades::Scale::ALL {
        let bands: Vec<_> = (scale.preset_bands().iter())
            .map(|b| format!("{} {} {:.1}", b.grade, b.from, b.points))
            .collect();
        has(&bands.join(", "));
    }
}
