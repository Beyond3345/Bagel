use super::*;
use crate::library::{self, ItemInput};
use crate::links::{self, Owner};
use crate::{courses, db, files, settings, undo};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-repair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
    path.to_path_buf()
}

/// AA100 in the first of two terms, with files organised in `uni`.
fn organised(dir: &Path) -> (Connection, [i64; 2], i64) {
    let c = db::open_in_memory().unwrap();
    let terms =
        ["Term 1", "Term 2"].map(|t| courses::add_term(&c, "Year 1", t, None, None).unwrap());
    let input = courses::CourseInput {
        code: "AA100".into(),
        name: "Hydraulics".into(),
        credits: 3.0,
        ..Default::default()
    };
    let course = courses::add_course(&c, terms[0], &input).unwrap();
    std::fs::create_dir_all(dir.join("uni")).unwrap();
    files::turn_on(&c, &dir.join("uni"), &["Lectures".into()]).unwrap();
    (c, terms, course)
}

fn book(c: &Connection, file: &Path) -> i64 {
    let input = ItemInput {
        kind: "book".into(),
        title: "Hydraulics".into(),
        file: Some(file.into()),
        ..Default::default()
    };
    library::add_item(c, &input).unwrap()
}

#[test]
fn a_name_in_the_other_form_is_found() {
    let (nfd, nfc) = ("Re\u{301}sume\u{301}.pdf", "R\u{e9}sum\u{e9}.pdf");
    let list = |_: &Path| vec!["other.pdf".to_owned(), nfd.to_owned()];
    assert_eq!(respell(Path::new(nfc), list), Path::new(nfd));
    let both = |_: &Path| vec![nfd.to_owned(), nfc.to_owned()];
    assert_eq!(respell(Path::new(nfc), both), Path::new(nfc));
    assert_eq!(respell(Path::new("a/\u{e9}"), list), Path::new("a/\u{e9}"));
}

#[test]
fn what_was_linked_before_choosing_the_folder_is_relative_after() {
    let dir = temp("before");
    let c = db::open_in_memory().unwrap();
    let course = courses::add_project(&c, "project", "Robot", None, None).unwrap();
    let (a, b) = (file(&dir.join("uni/a.pdf")), file(&dir.join("uni/b.pdf")));
    let l = links::add_link(&c, Owner::Course(course), "file", &a, None).unwrap();
    let item = book(&c, &b);
    links::set_base(&c, &dir.join("uni"), false).unwrap();
    assert_eq!(links::in_base(&c).unwrap(), 2);
    // stored whole, and the folder moves: they go along
    c.execute("UPDATE links SET path = ?1", [a.to_str()])
        .unwrap();
    std::fs::rename(dir.join("uni"), dir.join("new")).unwrap();
    links::set_base(&c, &dir.join("new"), true).unwrap();
    assert!(!links::link(&c, l).unwrap().missing);
    assert!(!library::item(&c, item).unwrap().file_missing);
    assert_eq!(links::in_base(&c).unwrap(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_one_level_off_is_noticed() {
    let dir = temp("fit");
    let (c, ..) = organised(&dir);
    let fits = |p: &str| fit(&c, &dir.join(p)).unwrap();
    std::fs::create_dir_all(dir.join("far/empty")).unwrap();
    assert_eq!(fits("uni"), Fit::Yes);
    assert_eq!(fits(""), Fit::Instead(dir.join("uni")));
    assert_eq!(fits("uni/Y1T1"), Fit::Instead(dir.join("uni")));
    assert_eq!(fits("far/empty"), Fit::No);
    let new = db::open_in_memory().unwrap();
    assert_eq!(fit(&new, &dir.join("far")).unwrap(), Fit::Yes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_file_is_found_in_its_courses_folder_of_today() {
    let dir = temp("follow");
    let (c, terms, course) = organised(&dir);
    let uni = dir.join("uni");
    let f = file(&uni.join("Y1T1/AA100/Lectures/w1.pdf"));
    let whole = Owner::Course(course);
    let l = links::add_link(&c, whole, "file", &f, None).unwrap();
    let home = links::add_link(&c, whole, "folder", &uni.join("Y1T1/AA100"), None).unwrap();
    let item = book(&c, &f);
    library::add_use(&c, item, whole, None).unwrap();
    files::move_course(&c, course, terms[1]).unwrap();
    // as they arrive from a computer that hadn't seen the move
    c.execute_batch(
        "UPDATE links SET path = 'Y1T1/AA100/Lectures/w1.pdf' WHERE kind = 'file';
         UPDATE links SET path = 'Y1T1/AA100' WHERE kind = 'folder';
         UPDATE library_items SET file_path = 'Y1T1/AA100/Lectures/w1.pdf';",
    )
    .unwrap();
    assert_eq!(follow_courses(&c).unwrap(), 3);
    assert!(!links::link(&c, l).unwrap().missing && !links::link(&c, home).unwrap().missing);
    assert!(!library::item(&c, item).unwrap().file_missing);
    assert_eq!(follow_courses(&c).unwrap(), 0);

    // one that isn't in the new folder either is left as it is, and so is another course's folder
    c.execute(
        "UPDATE links SET path = 'Y1T1/AA100/Lectures/w2.pdf' WHERE id = ?1",
        [l],
    )
    .unwrap();
    assert_eq!(follow_courses(&c).unwrap(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_brings_a_link_back_to_the_folders_new_place() {
    let dir = temp("undo");
    let (c, terms, course) = organised(&dir);
    let f = file(&dir.join("uni/Y1T1/AA100/Lectures/w1.pdf"));
    let l = links::add_link(&c, Owner::Course(course), "file", &f, None).unwrap();
    let ((), undo) = crate::undo::record(&c, || links::remove_link(&c, l)).unwrap();
    files::move_course(&c, course, terms[1]).unwrap();
    undo.run(&c).unwrap();
    assert!(!links::link(&c, l).unwrap().missing);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_finds_the_file_when_another_course_has_the_old_folder() {
    let dir = temp("undo-taken");
    let (c, terms, course) = organised(&dir);
    let f = file(&dir.join("uni/Y1T1/AA100/Lectures/w1.pdf"));
    let l = links::add_link(&c, Owner::Course(course), "file", &f, None).unwrap();
    let ((), undo) = undo::record(&c, || links::remove_link(&c, l)).unwrap();
    files::move_course(&c, course, terms[1]).unwrap();
    let again = courses::input_of(&courses::course(&c, course).unwrap());
    let new = courses::add_course(&c, terms[0], &again).unwrap();
    files::ensure_course(&c, new).unwrap();
    // also from "Recently removed", where it is kept as text
    let kept = undo::keep(&c, "Link removed", &undo).unwrap().unwrap();
    undo::put_back(&c, kept).unwrap();
    let link = links::link(&c, l).unwrap();
    assert_eq!(link.path, dir.join("uni/Y1T2/AA100/Lectures/w1.pdf"));
    assert!(!link.missing);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_file_reached_another_way_is_already_there() {
    let dir = temp("inside");
    let (c, _, course) = organised(&dir);
    file(&dir.join("uni/Y1T1/AA100/Lectures/w1.pdf"));
    std::os::unix::fs::symlink(dir.join("uni/Y1T1/AA100"), dir.join("short")).unwrap();
    let there = dir.join("short/Lectures/w1.pdf");
    let home = files::course_dir(&c, course).unwrap().unwrap();
    assert!(inside(&home, &there) && !inside(&home.join("Labs"), &there));
    assert_eq!(
        files::place(&c, &there, course, "Lectures", true).unwrap(),
        there
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn with_sync_on_a_library_file_elsewhere_is_this_computers_own() {
    let dir = temp("own");
    let (c, ..) = organised(&dir);
    let (mine, here) = (
        file(&dir.join("desk/b.pdf")),
        file(&dir.join("laptop/b.pdf")),
    );
    let item = book(&c, &mine);
    crate::sync::turn_on(&c, &dir.join("uni"), "Laptop").unwrap();
    let shared = || -> String {
        c.query_row("SELECT file_path FROM library_items", [], |r| r.get(0))
            .unwrap()
    };
    let mut input = library::input_of(&library::item(&c, item).unwrap());
    input.file = Some(here.clone());
    library::update_item(&c, item, &input).unwrap();
    assert_eq!(library::item(&c, item).unwrap().file, Some(here.clone()));
    assert_eq!(shared(), mine.to_str().unwrap(), "the others keep theirs");
    // saved again for another reason, it stays; in the University folder it is everyone's
    input.title = "Hydraulics 2".into();
    library::update_item(&c, item, &input).unwrap();
    assert_eq!(library::item(&c, item).unwrap().file, Some(here));
    input.file = Some(file(&dir.join("uni/b.pdf")));
    library::update_item(&c, item, &input).unwrap();
    assert_eq!(shared(), "b.pdf");
    let own = format!("links.library.{item}");
    assert_eq!(settings::get(&c, &own).unwrap(), None);
    std::fs::remove_dir_all(dir).unwrap();
}
