use super::*;
use crate::courses::{self, CourseInput};
use crate::{db, links};

#[test]
fn names_safe_on_every_os_and_sync_drive() {
    let cases = [
        ("AUX", "AUX_"),
        ("aux", "aux_"),
        ("com1.txt", "com1_.txt"),
        ("LPT9", "LPT9_"),
        ("COM¹", "COM¹_"),
        ("Communication", "Communication"),
        ("Lab 1: Beams?", "Lab 1- Beams-"),
        (" notes. ", "notes"),
        ("~$draft", "draft"),
        (".hidden", "hidden"),
        ("@eaDir", "eaDir"),
        ("_vti_x", "-vti-x"),
        ("A_VTI_b", "A-vti-b"),
        ("desktop.ini", "desktop.ini_"),
        ("Thumbs.db", "Thumbs.db_"),
        ("#recycle", "#recycle_"),
        (".lock", "lock_"),
        ("講義：第一週", "講義：第一週"),
        ("C# & 100%", "C# & 100%"),
        ("...", "Folder"),
        ("", "Folder"),
    ];
    for (raw, want) in cases {
        assert_eq!(folder_name(raw), want, "{raw:?}");
    }
    let long = "結構分析".repeat(10); // 40 characters, 120 bytes
    let cut = folder_name(&long);
    assert!(cut.len() <= 80 && cut.chars().all(|c| "結構分析".contains(c)));
    assert_eq!(folder_name("Cafe\u{301}"), "Caf\u{e9}", "one Unicode form");
    assert_eq!(name_problem("Lab?"), Some("Lab-".into()));
    assert_eq!(name_problem("講義"), None);
}

#[test]
fn organised_folders_are_made_named_and_renamed() {
    let c = db::open_in_memory().unwrap();
    let dir = std::env::temp_dir()
        .join(format!("bagel-files-{}", std::process::id()))
        .join("大學");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2027, m, day);
    let t1 = courses::add_term(&c, "Year 1", "Term 1", d(2, 1), d(5, 30)).unwrap();
    let t2 = courses::add_term(&c, "Year 1", "Term 2", d(6, 1), d(9, 30)).unwrap();
    let input = |code: &str| CourseInput {
        code: code.into(),
        name: "Course".into(),
        credits: 3,
        ..Default::default()
    };
    let comp = courses::add_course(&c, t2, &input("COMP1080ABC")).unwrap();
    courses::add_course(&c, t1, &input("AUX101")).unwrap();
    assert_eq!(course_dir(&c, comp).unwrap(), None, "not organising yet");

    let subs = CHINESE.map(String::from).to_vec();
    turn_on(&c, &dir, &subs).unwrap();
    assert!(dir.join("Y1T1").join("AUX101").join("講義").is_dir());
    let comp_dir = dir.join("Y1T2").join("COMP1080ABC");
    assert!(comp_dir.join("實驗").is_dir());
    assert_eq!(term_folder(&c, t1).unwrap(), "Y1T1");

    // a file copied in keeps its name; a second copy gets (2); moving leaves no original
    let src = dir.join("lecture 1.pdf");
    std::fs::write(&src, b"slides").unwrap();
    let a = place(&c, &src, comp, "講義", false).unwrap();
    let b = place(&c, &src, comp, "講義", true).unwrap();
    assert_eq!(a, comp_dir.join("講義").join("lecture 1.pdf"));
    assert_eq!(b, comp_dir.join("講義").join("lecture 1 (2).pdf"));
    assert!(!src.exists());
    assert_eq!(
        place(&c, &a, comp, "講義", true).unwrap(),
        a,
        "already there"
    );

    // rename the folder too: files move with it; a taken name is refused
    let new = rename_folder(&c, Folder::Course(comp), "Programming: 1").unwrap();
    assert_eq!(new, "Programming- 1");
    assert!(
        dir.join("Y1T2")
            .join("Programming- 1")
            .join("講義")
            .join("lecture 1.pdf")
            .is_file()
    );
    assert!(rename_folder(&c, Folder::Term(t2), "y1t1").is_err());
    rename_folder(&c, Folder::Term(t2), "大一下").unwrap();
    assert_eq!(
        course_dir(&c, comp).unwrap(),
        Some(dir.join("大一下").join("Programming- 1"))
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn deleting_clears_only_inside_course_folders() {
    let c = db::open_in_memory().unwrap();
    let dir = std::env::temp_dir().join(format!("bagel-clean-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let uni = dir.join("大學");
    std::fs::create_dir_all(&uni).unwrap();
    let t = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
    let input = CourseInput {
        code: "COMP1080ABC".into(),
        name: "Course".into(),
        credits: 3,
        ..Default::default()
    };
    let comp = courses::add_course(&c, t, &input).unwrap();
    turn_on(&c, &uni, &ENGLISH.map(String::from)).unwrap();
    let inside = uni
        .join("Y1T1")
        .join("COMP1080ABC")
        .join("Lectures")
        .join("w1.pdf");
    let outside = dir.join("w1.pdf");
    for f in [&inside, &outside] {
        std::fs::write(f, b"x").unwrap();
    }
    assert!(in_course_folder(&c, &inside).unwrap());
    assert!(
        !in_course_folder(&c, &outside).unwrap(),
        "never outside the organised folder"
    );
    assert!(
        !in_course_folder(&c, &uni.join("Y1T1").join("notes.pdf")).unwrap(),
        "term level isn't a course"
    );

    // an outside file is only unlinked
    let l = links::add_link(&c, links::Owner::Course(comp), "file", &outside, None).unwrap();
    assert!(!link_takes_file(&c, &links::link(&c, l).unwrap()));
    remove_link(&c, l, true).unwrap();
    assert!(outside.is_file());
    let l = links::add_link(&c, links::Owner::Course(comp), "file", &inside, None).unwrap();
    assert!(link_takes_file(&c, &links::link(&c, l).unwrap()));

    // a term folder with a file left in it is kept; .DS_Store doesn't count
    assert!(has_files(&uni.join("Y1T1")));
    std::fs::remove_file(&inside).unwrap();
    std::fs::write(uni.join("Y1T1").join(".DS_Store"), b"").unwrap();
    assert!(!has_files(&uni.join("Y1T1")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)] // one folder, imported end to end
fn import_an_existing_university_folder() {
    use super::adopt::{self, Plan, PlanCourse, PlanProject, PlanTerm};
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

    let scan = adopt::scan(&root);
    assert_eq!(scan.others, ["Robocon", "粵語"]);
    assert_eq!(scan.terms.len(), 2);
    let y1 = &scan.terms[0];
    assert_eq!((y1.year, y1.term), (1, 1));
    let codes: Vec<_> = y1.inside.iter().map(|f| f.code.as_deref()).collect();
    assert_eq!(codes, [Some("ELEC1010SEF"), None, Some("LCE007F")]);
    assert_eq!(adopt::course_code("ENGL"), None);
    assert_eq!(adopt::course_code("GEN1025").as_deref(), Some("GEN1025"));
    assert_eq!(adopt::term_name("y2 t1"), Some((2, 1)));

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
                credits: 3,
            }],
        }],
        projects: vec![PlanProject {
            kind: "competition".into(),
            name: "Kickstart".into(),
            folders: vec!["Y1T1/Kickstart".into()],
        }],
    };
    let added = adopt::import(&c, &plan).unwrap();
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

    let again = adopt::import(&c, &plan).unwrap();
    assert_eq!(
        (again.terms, again.courses, again.projects, again.matched),
        (0, 0, 0, 2)
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A University folder with one organised course, COMP1080 in Y1T1.
fn organised(name: &str) -> (PathBuf, Connection, i64, i64) {
    let dir = std::env::temp_dir().join(format!("bagel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("uni")).unwrap();
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 1", "Term 1", None, None).unwrap();
    let course = add(&c, term, "COMP1080");
    turn_on(&c, &dir.join("uni"), &ENGLISH.map(String::from)).unwrap();
    (dir, c, term, course)
}

fn add(c: &Connection, term: i64, code: &str) -> i64 {
    let input = CourseInput {
        code: code.into(),
        name: "Course".into(),
        credits: 3,
        ..Default::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

fn quiz(c: &Connection, course: i64) -> i64 {
    let input = courses::AssessmentInput {
        kind: "quiz".into(),
        title: "Quiz 1".into(),
        weight: 10,
        due: "2027-03-01".into(),
        max_score: None,
    };
    courses::add_assessment(c, course, &input).unwrap()
}

fn library_file(c: &Connection, file: &Path) -> i64 {
    let input = crate::library::ItemInput {
        kind: "slides".into(),
        title: "Week 1".into(),
        file: Some(file.to_path_buf()),
        ..Default::default()
    };
    crate::library::add_item(c, &input).unwrap()
}

#[test]
fn renaming_a_folder_takes_its_links_along() {
    use links::Owner::Course;
    let (dir, c, term, course) = organised("rename");
    let home = course_dir(&c, course).unwrap().unwrap();
    let file = home.join("Lectures/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    // "COMP1080 old" starts with the same letters but is another folder
    let near = home.with_file_name("COMP1080 old");
    std::fs::create_dir_all(&near).unwrap();
    links::add_link(&c, Course(course), "file", &file, None).unwrap();
    links::add_link(&c, Course(course), "folder", &home, None).unwrap();
    links::add_link(&c, Course(course), "folder", &near, None).unwrap();
    let item = library_file(&c, &file);
    let ok = |c: &Connection| {
        links::links(c, Course(course))
            .unwrap()
            .iter()
            .all(|l| !l.missing)
            && !crate::library::item(c, item).unwrap().file_missing
    };

    rename_folder(&c, Folder::Course(course), "COMP2080").unwrap();
    assert!(ok(&c), "{:?}", links::links(&c, Course(course)).unwrap());
    rename_folder(&c, Folder::Term(term), "First").unwrap();
    assert!(ok(&c));
    rename_folder(&c, Folder::Term(term), "FIRST").unwrap();
    assert!(ok(&c), "a change of case only");

    // the database refuses: the folder goes back and nothing changed
    c.execute_batch(
        "CREATE TEMP TRIGGER no BEFORE UPDATE ON main.library_items BEGIN SELECT RAISE(ABORT, 'no'); END;",
    )
    .unwrap();
    assert!(rename_folder(&c, Folder::Course(course), "COMP3080").is_err());
    c.execute_batch("DROP TRIGGER no").unwrap();
    assert_eq!(course_folder(&c, course).unwrap().1, "COMP2080");
    assert!(ok(&c));

    // renamed by hand first: Bagel takes the folder that is there
    std::fs::rename(
        dir.join("uni/FIRST/COMP2080"),
        dir.join("uni/FIRST/COMP4080"),
    )
    .unwrap();
    rename_folder(&c, Folder::Course(course), "COMP4080").unwrap();
    assert!(ok(&c));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_something_else_uses_is_only_unlinked() {
    let (dir, c, _, course) = organised("shared-file");
    let task = quiz(&c, course);
    let home = course_dir(&c, course).unwrap().unwrap();
    let link = |owner, kind: &str, p: &Path| links::add_link(&c, owner, kind, p, None).unwrap();
    let takes = |id| link_takes_file(&c, &links::link(&c, id).unwrap());
    let file = home.join("Labs/w1.pdf");
    std::fs::write(&file, b"x").unwrap();

    let a = link(links::Owner::Course(course), "file", &file);
    let b = link(links::Owner::Assessment(task), "file", &file);
    assert!(!takes(a) && !takes(b), "each other's");
    remove_link(&c, b, true).unwrap();
    assert!(file.is_file() && takes(a));
    let folder = link(links::Owner::Assessment(task), "folder", &home.join("Labs"));
    assert!(!takes(a), "it is in a linked folder");
    remove_link(&c, folder, true).unwrap();
    let item = library_file(&c, &file);
    assert!(!takes(a), "the Library has it");
    remove_item(&c, item).unwrap();
    assert!(file.is_file(), "the course still links it");

    // the Trash refuses: the link stays, and the user is told
    std::fs::write(home.join("Labs/no-trash"), b"").unwrap();
    let e = remove_link(&c, a, true).unwrap_err().to_string();
    assert!(e.contains("Nothing was removed"), "{e}");
    assert!(takes(a), "still linked");
    std::fs::remove_file(home.join("Labs/no-trash")).unwrap();
    remove_link(&c, a, true).unwrap();
    assert!(!file.exists());

    std::fs::write(&file, b"x").unwrap();
    let a = link(links::Owner::Course(course), "file", &file);
    remove_link(&c, a, false).unwrap();
    assert!(file.is_file(), "Unlink only");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_something_else_uses_stays() {
    let (dir, c, term, course) = organised("shared-folder");
    // the same course added on two computers: two rows, one folder
    let twin = add(&c, term, "COMP1080 (2)");
    c.execute(
        "UPDATE courses SET folder = 'COMP1080' WHERE id = ?1",
        [twin],
    )
    .unwrap();
    let home = course_dir(&c, course).unwrap().unwrap();
    assert!(remove_course(&c, twin, true).unwrap().is_some());
    assert!(home.is_dir());

    // a project links into it
    let project = courses::add_project(&c, "project", "Robot", None, None).unwrap();
    let labs = home.join("Labs");
    let l = links::add_link(&c, links::Owner::Course(project), "folder", &labs, None).unwrap();
    let other = add(&c, term, "MATH1000");
    ensure_course(&c, other).unwrap();
    quiz(&c, other);
    assert!(remove_course(&c, other, false).is_err(), "has a quiz");
    let math = course_dir(&c, other).unwrap().unwrap();
    assert!(math.is_dir(), "refused, so its folder stays");
    std::fs::write(math.with_file_name("no-trash"), b"").unwrap();
    assert!(remove_course(&c, other, true).is_err());
    assert!(courses::course(&c, other).is_ok(), "the Trash refused");
    std::fs::remove_file(math.with_file_name("no-trash")).unwrap();
    assert_eq!(remove_course(&c, other, true).unwrap(), None);
    assert!(!math.exists());

    links::remove_link(&c, l).unwrap();
    assert_eq!(remove_course(&c, course, true).unwrap(), None);
    assert!(!home.exists());
    remove_term(&c, term).unwrap();
    assert!(!dir.join("uni/Y1T1").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn another_university_folder_keeps_old_links() {
    use links::Owner::Course;
    let (dir, c, _, course) = organised("base");
    let file = course_dir(&c, course).unwrap().unwrap().join("Labs/a.pdf");
    std::fs::write(&file, b"x").unwrap();
    let l = links::add_link(&c, Course(course), "file", &file, None).unwrap();
    let item = library_file(&c, &file);
    let at = |c: &Connection| links::link(c, l).unwrap().path;
    assert_eq!(links::in_base(&c).unwrap(), 2);

    // a different folder: turning it on keeps what was linked in the old one
    let two = dir.join("two");
    std::fs::create_dir_all(&two).unwrap();
    turn_on(&c, &two, &[]).unwrap();
    assert_eq!(at(&c), file);
    assert_eq!(
        crate::library::item(&c, item).unwrap().file,
        Some(file.clone())
    );
    // back: a link stored whole is left alone, and still works
    turn_on(&c, &dir.join("uni"), &[]).unwrap();
    assert_eq!(at(&c), file);

    // the old folder is gone, so it was moved: links follow
    links::relink(&c, l, &file).unwrap();
    std::fs::rename(dir.join("uni"), dir.join("moved")).unwrap();
    turn_on(&c, &dir.join("moved"), &[]).unwrap();
    assert_eq!(at(&c), dir.join("moved/Y1T1/COMP1080/Labs/a.pdf"));
    assert!(!links::link(&c, l).unwrap().missing);

    // with sync on, the stored path is every computer's: it stays, and this device gets its own
    let shared = dir.join("sync");
    std::fs::create_dir_all(&shared).unwrap();
    crate::sync::turn_on(&c, &shared, "A").unwrap();
    let left = links::set_base(&c, &two, false).unwrap();
    assert_eq!(left, 0, "the Library file is stored whole already");
    assert!(!links::link(&c, l).unwrap().missing);
    let stored: String = c
        .query_row("SELECT path FROM links WHERE id = ?1", [l], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, "Y1T1/COMP1080/Labs/a.pdf");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_deleted_parent_takes_its_search_rows() {
    let (dir, c, _, course) = organised("orphans");
    let f = dir.join("essay-unique.pdf");
    std::fs::write(&f, b"x").unwrap();
    links::add_link(
        &c,
        links::Owner::Assessment(quiz(&c, course)),
        "file",
        &f,
        None,
    )
    .unwrap();
    assert_eq!(crate::search::search(&c, "essay-unique").unwrap().len(), 1);
    remove_course(&c, course, true).unwrap();
    assert_eq!(crate::search::search(&c, "essay-unique").unwrap(), vec![]);
    let _ = std::fs::remove_dir_all(&dir);
}
