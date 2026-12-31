use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use super::*;
use crate::courses::{self, AssessmentInput, CourseInput};
use crate::links::Owner;
use crate::{db, links};

const NONE: [&str; 0] = [];

pub(super) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-handin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn file(path: &Path, text: &str, secs_ago: u64) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs_ago))
        .unwrap();
    path.to_path_buf()
}

fn alone(data: &Path, id: i64, file: &Path) -> Result<Staged> {
    Ok(stage(data, id, &[file.to_path_buf()])?.remove(0))
}

fn put(c: &Connection, data: &Path, id: i64, staged: &Staged) -> Result<()> {
    record(c, data, id, std::slice::from_ref(staged))
}

/// The only kept copy.
fn proof(data: &Path, id: i64, h: &HandIn) -> Option<PathBuf> {
    kept(data, id, h).pop()
}

fn course(c: &Connection, term: i64, code: &str) -> i64 {
    let input = CourseInput {
        code: code.into(),
        name: code.into(),
        credits: 3.0,
        ..CourseInput::default()
    };
    courses::add_course(c, term, &input).unwrap()
}

fn task(c: &Connection, course: i64, title: &str) -> i64 {
    let input = AssessmentInput {
        kind: "assignment".into(),
        title: title.into(),
        weight: 5.0,
        due: "2026-12-11".into(),
        max_score: None,
    };
    courses::add_assessment(c, course, &input).unwrap()
}

/// A database with CIVL2101ABC (Assignment 1, 2 and 12) and MATH2150ABC.
pub(super) fn setup() -> (Connection, i64, [i64; 3]) {
    let c = db::open_in_memory().unwrap();
    let term = courses::add_term(&c, "Year 2", "Semester 1", None, None).unwrap();
    let civl = course(&c, term, "CIVL2101ABC");
    course(&c, term, "MATH2150ABC");
    let ids = ["Assignment 1", "Assignment 2", "Assignment 12"].map(|t| task(&c, civl, t));
    (c, civl, ids)
}

#[test]
fn candidates_are_the_assessments_own_files_newest_first() {
    let root = temp("candidates");
    let (c, civl, [one, ..]) = setup();
    let old = file(&root.join("work/old.pdf"), "a", 90);
    let new = file(&root.join("work/deep/new.docx"), "b", 10);
    file(&root.join("work/~$new.docx"), "lock", 0);
    file(&root.join("work/main.tex"), "c", 0);
    let linked = file(&root.join("linked.pdf"), "d", 500);
    file(&root.join("notes/lecture.pdf"), "e", 0);
    links::add_link(&c, Owner::Course(civl), "notes", &root.join("notes"), None).unwrap();
    let own = Owner::Assessment(one);
    links::add_link(&c, own, "folder", &root.join("work"), None).unwrap();
    links::add_link(&c, own, "file", &linked, None).unwrap();
    assert_eq!(candidates(&c, one).unwrap().0, [linked.clone(), new, old]);
    std::fs::remove_file(&linked).unwrap();
    assert_eq!(
        candidates(&c, one).unwrap().0.len(),
        2,
        "missing is left out"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn code_is_offered_after_documents_and_apple_folders_whole() {
    let root = temp("types");
    let (c, _, [one, ..]) = setup();
    let work = root.join("work");
    let code = file(&work.join("solve.PY"), "print(1)", 0);
    let pdf = file(&work.join("report.pdf"), "a", 90);
    // a Pages document saved as a folder: its parts are never offered on their own
    file(&work.join("essay.pages/QuickLook/Preview.pdf"), "b", 50);
    file(&work.join("essay.pages/Index.zip"), "c", 40);
    let essay = work.join("essay.pages");
    links::add_link(&c, Owner::Assessment(one), "folder", &work, None).unwrap();
    assert_eq!(candidates(&c, one).unwrap().0, [essay.clone(), pdf, code]);
    for i in 0..5 {
        file(&work.join(format!("draft {i}.pdf")), "d", 100);
    }
    let (listed, more) = candidates(&c, one).unwrap();
    assert_eq!((listed.len(), more), (6, 2), "says how many it left out");
    let e = check(&c, one, &essay).unwrap_err().to_string();
    assert!(e.contains("In Pages, choose File › Export To › PDF"), "{e}");

    let slides = file(&root.join("talk.key"), "k", 0);
    let w = check(&c, one, &slides).unwrap().warnings;
    assert!(w.len() == 1 && w[0].contains("Only Keynote opens"), "{w:?}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_catches_the_wrong_file() {
    let root = temp("check");
    let (c, civl, [one, two, _]) = setup();
    let mut n = 0;
    // each in its own folder, so no file is "newer beside it"
    let mut warn = |id: i64, name: &str| {
        n += 1;
        let p = file(&root.join(n.to_string()).join(name), name, 0);
        check(&c, id, &p).unwrap().warnings
    };
    let other = ["The name matches Assignment 1, not Assignment 2."];
    assert_eq!(warn(two, "Assignment 1.pdf"), other);
    assert_eq!(warn(two, "CIVL2101_assignment_01_2026.pdf"), other);
    assert_eq!(
        warn(two, "assignment12.pdf"),
        ["The name matches Assignment 12, not Assignment 2."]
    );
    assert_eq!(warn(one, "Assignment 1 2026.pdf"), NONE);
    assert_eq!(warn(one, "essay final.pdf"), NONE);
    assert_eq!(
        warn(one, "math2150 assignment 1.pdf"),
        ["The name mentions MATH2150ABC, not CIVL2101ABC."]
    );
    task(&c, civl, "Assignment 1 code");
    assert_eq!(
        warn(one, "assignment1-code.zip"),
        ["The name matches Assignment 1 code, not Assignment 1."]
    );

    assert!(check(&c, one, &root.join("gone.pdf")).is_err());
    let e = check(&c, one, &root).unwrap_err().to_string();
    assert!(e.contains(".zip"), "a folder: {e}");
    let empty = file(&root.join("empty.pdf"), "", 0);
    let e = check(&c, one, &empty).unwrap_err().to_string();
    assert!(e.contains("empty"), "{e}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_warns_about_old_versions() {
    let root = temp("newer");
    let (c, _, [one, ..]) = setup();
    let pdf = file(&root.join("report.pdf"), "a", 60);
    file(&root.join("report.docx"), "b", 90);
    std::fs::create_dir(root.join("folder.pdf")).unwrap();
    assert_eq!(check(&c, one, &pdf).unwrap().warnings, NONE);
    file(&root.join("report.docx"), "b", 30);
    file(&root.join("report v2.pdf"), "c", 20);
    assert_eq!(
        check(&c, one, &pdf).unwrap().warnings,
        [
            "report.docx was edited after this PDF was made. Export the PDF again?",
            "There is a newer file in the same folder: report v2.pdf."
        ]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_keeps_one_file_and_survives_a_failed_copy() {
    let root = temp("stage");
    let data = root.join("data");
    let dir = data.join("hand-in/7");
    let a = file(&root.join("a.pdf"), "first", 0);
    alone(&data, 7, &a).unwrap();
    let b = file(&root.join("b.pdf"), "second", 0);
    let staged = alone(&data, 7, &b).unwrap();
    std::fs::write(&b, "edited later").unwrap();
    let only = || {
        std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>()
    };
    assert_eq!(only(), std::slice::from_ref(&staged.path));
    assert_eq!(std::fs::read(&staged.path).unwrap(), b"second");

    assert!(alone(&data, 7, &root.join("gone.pdf")).is_err());
    assert!(alone(&data, 7, &staged.path).is_err(), "Bagel's own copy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(alone(&data, 7, &a).is_err(), "unreadable");
    }
    assert_eq!(only(), [staged.path]);
    assert_eq!(std::fs::read_dir(data.join("hand-in")).unwrap().count(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn record_keeps_the_name_time_and_hash() {
    let root = temp("record");
    let (c, _, [one, two, _]) = setup();
    let report = file(&root.join("report.pdf"), "abc", 0);
    let staged = alone(&root, one, &report).unwrap();
    assert_eq!(get(&c, one).unwrap(), HandIn::default());
    put(&c, &root, one, &staged).unwrap();
    let h = get(&c, one).unwrap();
    assert_eq!(h.handed.as_ref().unwrap().0, "report.pdf");
    assert!(h.files[0].1.starts_with("ba7816bf"));
    assert_eq!(courses::assessment(&c, one).unwrap().status, "submitted");
    let first = proof(&root, one, &h).unwrap();
    assert_eq!(std::fs::read(&first).unwrap(), b"abc");
    assert!(!staged.path.exists(), "moved to the kept copies");
    assert!(alone(&root, one, &first).is_err(), "Bagel's own copy");
    assert_eq!(
        check(&c, two, &report).unwrap().warnings,
        ["You already handed in this same file for Assignment 1."]
    );
    assert_eq!(check(&c, one, &report).unwrap().warnings, NONE);

    // a new version is copied but not handed in: the proof of the first stays
    file(&report, "abcd", 0);
    let again = alone(&root, one, &report).unwrap();
    assert_eq!(proof(&root, one, &h), Some(first.clone()));
    // a copy that is no longer the staged file is not recorded as if it were
    std::fs::write(&again.path, "edited").unwrap();
    assert!(put(&c, &root, one, &again).is_err());
    assert_eq!(get(&c, one).unwrap(), h);
    assert_eq!(proof(&root, one, &h), Some(first.clone()));
    // the database refuses: the first is still kept, and the staged copy is there to try again
    let again = alone(&root, one, &report).unwrap();
    c.execute_batch("PRAGMA query_only = 1").unwrap();
    assert!(put(&c, &root, one, &again).is_err());
    c.execute_batch("PRAGMA query_only = 0").unwrap();
    assert_eq!(proof(&root, one, &h), Some(first.clone()));

    courses::set_score(&c, one, Some(80.0)).unwrap();
    put(&c, &root, one, &again).unwrap();
    let a = courses::assessment(&c, one).unwrap();
    assert_eq!((a.status.as_str(), a.score), ("graded", Some(80.0)));
    let second = proof(&root, one, &get(&c, one).unwrap()).unwrap();
    assert_eq!(std::fs::read(&second).unwrap(), b"abcd");
    assert!(first.exists(), "for Undo, until the next hand-in");
    file(&report, "abcde", 0);
    let third = alone(&root, one, &report).unwrap();
    put(&c, &root, one, &third).unwrap();
    assert!(!first.exists() && second.exists());

    let last = alone(&root, one, &report).unwrap();
    courses::remove_assessment(&c, one).unwrap();
    assert!(put(&c, &root, one, &last).is_err());
    assert!(second.exists(), "proof outlives its assessment");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn hand_in_links_are_https_with_a_real_host() {
    let ok = |s: &str| parse_url(s).unwrap();
    assert_eq!(
        ok(" moodle.example.edu/a?id=1 "),
        "https://moodle.example.edu/a?id=1"
    );
    assert_eq!(
        ok("HTTPS://Moodle.Example.edu:8443/A"),
        "https://moodle.example.edu:8443/A"
    );
    assert_eq!(
        ok("example.edu/login?next=https://example.edu/b"),
        "https://example.edu/login?next=https://example.edu/b"
    );
    assert_eq!(ok("https://example.edu/@me"), "https://example.edu/@me");
    assert_eq!(ok("http://localhost:8000/"), "http://localhost:8000/");
    for bad in [
        "",
        "moodle",
        "http://example.edu",
        "http://localhost.example.edu:80",
        "file:///etc/hosts",
        "ftp://example.edu",
        "javascript:alert(1)",
        "https://user:password@example.edu/",
        "https://example.edu@other.com/",
        "https://other.com\\@example.edu/",
        "https://.edu",
        "https://1.2",
        "https://example.edu:port/",
        "https://example.edu/a b",
        "me@example.edu",
    ] {
        assert!(parse_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_same_page_names_the_other_assessment() {
    let (c, _, [one, two, _]) = setup();
    let url = "https://moodle.example.edu/1";
    set_url(&c, one, url).unwrap();
    assert_eq!(get(&c, one).unwrap().url.as_deref(), Some(url));
    assert_eq!(same_page(&c, one, url).unwrap(), None);
    assert_eq!(
        same_page(&c, two, url).unwrap().as_deref(),
        Some("Assignment 1")
    );
}
