use super::*;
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
        terms: vec![PlanTerm {
            folder: "Y1T1".into(),
            year: "Year 1".into(),
            name: "Semester 1".into(),
            courses: vec![PlanCourse {
                folder: "ELEC 1010SEF".into(),
                code: "ELEC1010SEF".into(),
                name: "Electronics".into(),
                credits: 3.0,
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

fn temp(name: &str, folders: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-adopt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for f in folders {
        std::fs::create_dir_all(dir.join(f)).unwrap();
    }
    dir
}

/// Year 1 Term 1 in `folder`, with one course per folder name, its code read from the name.
fn plan(root: &Path, folder: &str, courses: &[&str], organise: bool) -> Plan {
    Plan {
        root: root.to_path_buf(),
        organise,
        subfolders: vec![],
        terms: vec![PlanTerm {
            folder: folder.into(),
            year: "Year 1".into(),
            name: "Term 1".into(),
            courses: courses
                .iter()
                .map(|c| PlanCourse {
                    folder: (*c).into(),
                    code: course_code(c).unwrap(),
                    name: "Course".into(),
                    credits: 3.0,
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
    let root = temp("again", &["Y1T1/ELEC1010/Labs"]);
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
fn importing_another_folder_says_what_stays_behind() {
    let root = temp("left", &["one", "two/Y1T1/ELEC1010", "sync"]);
    let c = db::open_in_memory().unwrap();
    turn_on(&c, &root.join("one"), &[]).unwrap();
    let file = root.join("one/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let input = crate::library::ItemInput {
        kind: "slides".into(),
        title: "Week 1".into(),
        file: Some(file),
        ..Default::default()
    };
    crate::library::add_item(&c, &input).unwrap();
    crate::sync::turn_on(&c, &root.join("sync"), "A").unwrap();
    let added = import(&c, &plan(&root.join("two"), "Y1T1", &["ELEC1010"], true)).unwrap();
    assert_eq!(added.problems, [links::left_behind(1).unwrap()]);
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
    courses::add_assessment(&c, course, &resit.assessment).unwrap();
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
