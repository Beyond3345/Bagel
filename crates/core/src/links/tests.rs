use std::time::{Duration, SystemTime};

use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::db;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-links-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(path: &Path, secs_ago: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "x").unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs_ago))
        .unwrap();
}

fn setup(c: &Connection) -> (i64, i64, i64) {
    let term = courses::add_term(c, "Year 2", "Semester 1", None, None).unwrap();
    let course = courses::add_course(
        c,
        term,
        &CourseInput {
            code: "CIVL2101".into(),
            name: "Structures".into(),
            credits: 3.0,
            ..CourseInput::default()
        },
    )
    .unwrap();
    let task = courses::add_assessment(
        c,
        course,
        &AssessmentInput {
            kind: "assignment".into(),
            title: "Truss report".into(),
            weight: 15.0,
            due: "2026-12-11".into(),
            max_score: None,
        },
    )
    .unwrap();
    (term, course, task)
}

#[test]
fn links_store_relative_to_the_base_and_relink() {
    let root = temp("base");
    let c = db::open_in_memory().unwrap();
    let (_, course, task) = setup(&c);
    let notes = root.join("Uni/notes");
    let report = root.join("Uni/truss-report");
    let brief = root.join("Uni/brief.pdf");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::create_dir_all(&report).unwrap();
    touch(&brief, 0);
    settings::set(&c, settings::BASE_FOLDER, Some(root.to_str().unwrap())).unwrap();

    add_link(&c, Owner::Course(course), "notes", &notes, None).unwrap();
    let r = add_link(&c, Owner::Assessment(task), "spectrum", &report, Some("p1")).unwrap();
    add_link(&c, Owner::Assessment(task), "file", &brief, None).unwrap();
    let stored: String = c
        .query_row("SELECT path FROM links WHERE id = ?1", [r], |x| x.get(0))
        .unwrap();
    assert_eq!(stored, "Uni/truss-report");
    assert!(add_link(&c, Owner::Assessment(task), "spectrum", &report, None).is_err());
    assert!(add_link(&c, Owner::Assessment(task), "file", &notes, None).is_err());
    assert!(add_link(&c, Owner::Assessment(task), "zip", &notes, None).is_err());

    let shown = assessment_links(&c, task).unwrap();
    assert_eq!(shown.len(), 3);
    assert_eq!(shown[0].path, report);
    assert_eq!(shown[2].from_course.as_deref(), Some("CIVL2101"));
    assert_eq!(shown[2].owner, Owner::Course(course));
    assert_eq!(links(&c, Owner::Course(course)).unwrap().len(), 1);

    // the base folder moves (a second computer): relative links follow, the folder is "not found" until then
    let moved = temp("moved");
    std::fs::rename(root.join("Uni"), moved.join("Uni")).unwrap();
    assert!(
        assessment_links(&c, task)
            .unwrap()
            .iter()
            .all(|l| l.missing)
    );
    settings::set(&c, settings::BASE_FOLDER, Some(moved.to_str().unwrap())).unwrap();
    assert!(
        assessment_links(&c, task)
            .unwrap()
            .iter()
            .all(|l| !l.missing)
    );

    let elsewhere = temp("elsewhere");
    relink(&c, r, &elsewhere).unwrap();
    assert_eq!(
        links(&c, Owner::Assessment(task)).unwrap()[0].path,
        elsewhere
    );
    assert!(relink(&c, r, &moved.join("gone")).is_err());

    // nicknames and tags: several links on one assessment, each with its own name
    set_label(
        &c,
        r,
        Some(" Truss model "),
        &[" cad".into(), String::new(), "final".into()],
    )
    .unwrap();
    let l = &links(&c, Owner::Assessment(task)).unwrap()[0];
    assert_eq!(l.label.as_deref(), Some("Truss model"));
    assert_eq!(l.tags, ["cad", "final"]);
    assert_eq!(&link(&c, r).unwrap(), l);
    assert_eq!(split_tags(Some("a, ,b")), ["a", "b"]);
    set_label(&c, r, Some("  "), &[]).unwrap();
    let l = &links(&c, Owner::Assessment(task)).unwrap()[0];
    assert!(l.label.is_none() && l.tags.is_empty());
    let hits = crate::search::search(&c, "brief").unwrap();
    assert!(hits.iter().any(|h| h.area == "link"));
    assert!(set_label(&c, 999, None, &[]).is_err());
    remove_link(&c, r).unwrap();
    assert!(remove_link(&c, r).is_err());
    for d in [root, moved, elsewhere] {
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[test]
fn freshness_and_continue_working() {
    let root = temp("fresh");
    let c = db::open_in_memory().unwrap();
    let (term, course, task) = setup(&c);
    let report = root.join("report");
    touch(&report.join("main.tex"), 2400);
    touch(&report.join("main.pdf"), 2280);
    touch(&report.join("figures/old.png"), 9000);
    touch(&report.join(".git/index"), 0);
    touch(&report.join("build/junk.aux"), 0);
    let notes = root.join("notes");
    touch(&notes.join("ch07.tex"), 60);

    let f = freshness(&report);
    assert_eq!(f.source.unwrap().path, report.join("main.tex"));
    assert_eq!(f.pdf.unwrap().path, report.join("main.pdf"));
    assert_eq!(
        f.newest.unwrap().path,
        report.join("main.pdf"),
        "hidden and build skipped"
    );
    assert_eq!(
        freshness(&notes.join("ch07.tex")).source.unwrap().path,
        notes.join("ch07.tex")
    );

    add_link(&c, Owner::Assessment(task), "spectrum", &report, None).unwrap();
    add_link(&c, Owner::Course(course), "notes", &notes, None).unwrap();
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    add_link(&c, Owner::Course(course), "folder", &empty, None).unwrap();
    let sheet = root.join("loads.xlsx");
    touch(&sheet, 600);
    add_link(&c, Owner::Assessment(task), "file", &sheet, None).unwrap();
    let order: Vec<PathBuf> = by_newest(term_links(&c, term).unwrap())
        .into_iter()
        .map(|(l, _)| l.path)
        .collect();
    assert_eq!(order, [notes, sheet, report, empty]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn paths_from_any_os_and_in_any_language() {
    assert!(is_absolute_anywhere("C:\\Users\\sample\\OneDrive"));
    assert!(is_absolute_anywhere("d:/notes"));
    assert!(is_absolute_anywhere("\\\\nas\\share"));
    assert!(is_absolute_anywhere("/Users/sample"));
    assert!(!is_absolute_anywhere("Y1T2/COMP1080ABC/講義"));
    let c = db::open_in_memory().unwrap();
    settings::set(
        &c,
        settings::BASE_FOLDER,
        Some("/Users/sample/OneDrive - 個人/大學"),
    )
    .unwrap();
    // A decomposed name (as macOS can report it) is stored composed.
    let decomposed = "/Users/sample/OneDrive - 個人/大學/Cafe\u{301}/講義";
    assert_eq!(
        store_path(&c, Path::new(decomposed)).unwrap(),
        "Caf\u{e9}/講義"
    );
    if cfg!(any(windows, target_os = "macos")) {
        let upper = "/USERS/sample/OneDrive - 個人/大學/Labs";
        assert_eq!(store_path(&c, Path::new(upper)).unwrap(), "Labs");
    }
    assert_eq!(
        resolve(&c, "C:\\Elsewhere\\file.pdf").unwrap(),
        PathBuf::from("C:\\Elsewhere\\file.pdf")
    );
    assert_eq!(
        resolve(&c, "Y1T2/講義").unwrap(),
        Path::new("/Users/sample/OneDrive - 個人/大學")
            .join("Y1T2")
            .join("講義")
    );
}

#[test]
fn relink_with_sync_on_stays_on_this_device() {
    let root = temp("local");
    let c = db::open_in_memory().unwrap();
    let (_, course, _) = setup(&c);
    let (old, new) = (root.join("old.pdf"), root.join("new.pdf"));
    touch(&old, 0);
    touch(&new, 0);
    let l = add_link(&c, Owner::Course(course), "file", &old, None).unwrap();
    let shared = root.join("sync");
    std::fs::create_dir_all(&shared).unwrap();
    crate::sync::turn_on(&c, &shared, "A").unwrap();
    std::fs::remove_file(&old).unwrap();
    relink(&c, l, &new).unwrap();
    let stored = || -> String {
        c.query_row("SELECT path FROM links WHERE id = ?1", [l], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(stored(), old.to_str().unwrap(), "the other computer's path");
    assert_eq!(link(&c, l).unwrap().path, new);
    assert_eq!(crate::search::search(&c, "new.pdf").unwrap().len(), 1);
    // its own path went away while the shared one is there again
    std::fs::remove_file(&new).unwrap();
    touch(&old, 0);
    assert_eq!(link(&c, l).unwrap().path, old);

    // inside the University folder the path works everywhere, so it is shared
    settings::set(&c, settings::BASE_FOLDER, root.to_str()).unwrap();
    touch(&root.join("uni.pdf"), 0);
    relink(&c, l, &root.join("uni.pdf")).unwrap();
    assert_eq!(stored(), "uni.pdf");
    // a place already linked here is refused
    let two = add_link(&c, Owner::Course(course), "file", &old, None).unwrap();
    assert!(relink(&c, two, &root.join("uni.pdf")).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_step_whose_commit_fails_leaves_nothing_open() {
    let root = temp("atomic");
    let path = root.join("bagel.db");
    let c = db::open(&path, None).unwrap();
    c.busy_timeout(Duration::ZERO).unwrap();
    let reader = db::open(&path, None).unwrap();
    let set = |key: &str| settings::set(&c, key, Some("1"));
    {
        let mut st = reader.prepare("SELECT name FROM sqlite_master").unwrap();
        let mut rows = st.query([]).unwrap();
        rows.next().unwrap(); // another program is in the middle of reading the file
        assert!(atomic(&c, || set("ui.step")).is_err());
    }
    assert!(c.is_autocommit());
    set("ui.later").unwrap();
    // inside a transaction, only the step is undone
    let tx = c.unchecked_transaction().unwrap();
    set("ui.before").unwrap();
    let failed: Result<()> = atomic(&c, || {
        set("ui.step")?;
        Err(Error::Rule("no".into()))
    });
    assert!(failed.is_err() && !c.is_autocommit());
    tx.commit().unwrap();
    let get = |key: &str| settings::get(&reader, key).unwrap();
    assert_eq!(get("ui.step"), None);
    assert!(get("ui.later").is_some() && get("ui.before").is_some());
    drop((c, reader));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_archived_project_is_off_continue_working() {
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
    let id = courses::add_project(&c, "project", "Robot", None, None).unwrap();
    add_link(&c, Owner::Course(id), "folder", &std::env::temp_dir(), None).unwrap();
    assert_eq!(term_links(&c, term).unwrap().len(), 1);
    courses::set_archived(&c, id, true).unwrap();
    assert_eq!(term_links(&c, term).unwrap().len(), 0);
}

#[test]
fn the_backup_and_cv_folders_follow_a_moved_university_folder() {
    let dir = std::env::temp_dir().join(format!("bagel-follow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (old, new) = (dir.join("old"), dir.join("new"));
    std::fs::create_dir_all(new.join("Bagel backups")).unwrap();
    let c = db::open_in_memory().unwrap();
    let set = |k, p: PathBuf| settings::set(&c, k, p.to_str()).unwrap();
    let get = |k| settings::get(&c, k).unwrap().unwrap();
    set(settings::BASE_FOLDER, old.clone());
    set(settings::BACKUP_FOLDER, old.join("Bagel backups"));
    set(settings::CV_FOLDER, old.join("CV"));
    set_base(&c, &new, true).unwrap();
    assert_eq!(
        get(settings::BACKUP_FOLDER),
        new.join("Bagel backups").to_str().unwrap()
    );
    assert!(
        get(settings::CV_FOLDER).contains("old"),
        "it isn't in the new one"
    );
    // another folder, not the same one moved: backups stay where they were chosen
    set_base(&c, &dir, false).unwrap();
    assert!(get(settings::BACKUP_FOLDER).contains("new"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_web_page_is_a_link_that_no_folder_change_touches() {
    let dir = temp("web");
    let c = db::open_in_memory().unwrap();
    let (_, course, quiz) = setup(&c);
    settings::set(&c, settings::BASE_FOLDER, dir.to_str()).unwrap();
    for bad in [
        "",
        "notes",
        "file:///etc/hosts",
        "mailto:a@example.edu",
        "https://a@example.edu",
    ] {
        assert!(web_address(bad).is_err(), "{bad}");
    }
    let owner = Owner::Assessment(quiz);
    let page = Path::new("www.example.edu/aa100/Quiz?id=1");
    let id = add_link(&c, owner, WEB, page, None).unwrap();
    assert!(add_link(&c, owner, WEB, page, None).is_err(), "twice");
    let url = "https://www.example.edu/aa100/Quiz?id=1";
    let as_it_was = || {
        let l = link(&c, id).unwrap();
        assert_eq!((l.kind.as_str(), l.path.to_str()), (WEB, Some(url)));
        assert!(!l.missing);
    };
    as_it_was();
    // what an older Bagel on another computer gets is a kind its table takes
    let kind: String = c
        .query_row("SELECT kind FROM links WHERE id = ?1", [id], |r| r.get(0))
        .unwrap();
    assert_eq!(kind, "file");

    // found by its address, never offered to hand in or as recent work, never pointed at a file
    let hits = crate::search::search(&c, "example.edu").unwrap();
    assert!(hits.iter().any(|h| h.row_id == id));
    assert_eq!(crate::handin::candidates(&c, quiz).unwrap().0.len(), 0);
    assert_eq!(by_newest(links(&c, owner).unwrap()).len(), 0);
    let file = dir.join("a.pdf");
    touch(&file, 0);
    assert!(relink(&c, id, &file).is_err());

    // the University folder changes, moved or not
    assert_eq!(in_base(&c).unwrap(), 0);
    let other = temp("web-other");
    set_base(&c, &other, false).unwrap();
    set_base(&c, &dir, true).unwrap();
    follow_courses(&c).unwrap();
    as_it_was();

    // a file link beside it still works, and removing the page asks nothing of the disk
    add_link(&c, owner, "file", &file, None).unwrap();
    add_link(&c, Owner::Course(course), WEB, page, None).unwrap();
    crate::files::remove_link(&c, id, true).unwrap();
    assert_eq!(links(&c, owner).unwrap().len(), 1);
    assert!(file.is_file());
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(other).unwrap();
}
