//! Files stay safe when something is moved, copied or removed.

use super::*;

#[test]
fn a_name_with_a_letter_that_grows_in_lower_case() {
    assert_eq!(folder_name("\u{130}\u{15f}.docx"), "\u{130}\u{15f}.docx");
    assert_eq!(
        folder_name("\u{130}\u{130}\u{130}.\u{e9}"),
        "\u{130}\u{130}\u{130}.\u{e9}"
    );
    assert_eq!(folder_name("Con.txt"), "Con_.txt");
}

#[test]
fn a_path_that_leaves_the_course_folder_is_not_in_it() {
    let (dir, c, _, course) = organised("safe-dots");
    let home = dir.join("uni");
    let dir = course_dir(&c, course).unwrap().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let diary = home.join("diary.docx");
    std::fs::write(&diary, b"mine").unwrap();
    // as an older version stored it
    let up = links::store_path(&c, &dir).unwrap() + "/../../diary.docx";
    c.execute(
        "INSERT INTO links (course_id, kind, path) VALUES (?1, 'file', ?2)",
        rusqlite::params![course, up],
    )
    .unwrap();
    let l = links::link(&c, c.last_insert_rowid()).unwrap();
    assert_eq!(l.path, diary);
    assert!(!uses(&c).unwrap().takes(&l));
}

#[cfg(unix)]
#[test]
fn one_file_reached_by_two_paths_counts_as_one() {
    let (dir, c, term, course) = organised("safe-two-paths");
    let home = dir.join("uni");
    let other = add(&c, term, "PHYS1010");
    let alias = dir.join("alias");
    std::os::unix::fs::symlink(&home, &alias).unwrap();
    let dir = ensure_course(&c, course).unwrap().unwrap();
    std::fs::create_dir_all(dir.join("Labs")).unwrap();
    let file = dir.join("Labs/w1.pdf");
    std::fs::write(&file, b"x").unwrap();
    let by_alias = alias.join(file.strip_prefix(&home).unwrap());

    assert_eq!(
        links::store_path(&c, &by_alias).unwrap(),
        links::store_path(&c, &file).unwrap()
    );
    // already there: nothing moves, and the path is the one that was given
    assert_eq!(
        place(&c, &by_alias, course, "Labs", true).unwrap(),
        by_alias
    );
    assert!(file.is_file() && !dir.join("Labs/w1 (2).pdf").exists());

    // a link stored by the other path, as older versions did, still uses the file
    let text = by_alias.to_str().unwrap();
    c.execute(
        "INSERT INTO links (course_id, kind, path) VALUES (?1, 'file', ?2)",
        rusqlite::params![other, text],
    )
    .unwrap();
    assert!(
        remove_course(&c, course, true)
            .unwrap()
            .unwrap()
            .contains("something else")
    );
    assert!(file.is_file());
    std::fs::remove_file(&alias).unwrap();
}

#[cfg(unix)]
#[test]
fn a_copy_that_fails_leaves_nothing_behind() {
    use std::os::unix::fs::PermissionsExt as _;
    let (home, c, _, course) = organised("safe-copy");
    let file = home.join("locked.pdf");
    std::fs::write(&file, b"x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let e = place(&c, &file, course, "Labs", false)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("locked.pdf") && e.contains("isn't allowed"),
        "{e}"
    );
    let labs = course_dir(&c, course).unwrap().unwrap().join("Labs");
    assert_eq!(std::fs::read_dir(&labs).unwrap().count(), 0);
}

#[test]
fn a_folder_bagel_leaves_behind_is_named() {
    let (dir, c, term, course) = organised("safe-left");
    let home = dir.join("uni");
    ensure_course(&c, course).unwrap();
    let away = dir.join("away");
    std::fs::rename(&home, &away).unwrap();
    let note = remove_course(&c, course, true).unwrap().unwrap();
    assert!(note.contains("can't be reached"), "{note}");
    std::fs::rename(&away, &home).unwrap();

    // another course took over the folder: this one's file isn't in it
    let old = add(&c, term, "ELEC1010");
    let dir = ensure_course(&c, old).unwrap().unwrap();
    let file = dir.join("notes.md");
    std::fs::write(&file, b"x").unwrap();
    links::add_link(&c, links::Owner::Course(old), "file", &file, None).unwrap();
    std::fs::rename(&file, dir.join("theirs.md")).unwrap();
    let note = remove_course(&c, old, true).unwrap().unwrap();
    assert!(note.contains("another course's"), "{note}");
    assert!(dir.join("theirs.md").is_file());
}

#[test]
fn an_empty_term_folder_with_a_linked_folder_stays() {
    let (_, c, term, course) = organised("safe-term");
    let dir = ensure_course(&c, course).unwrap().unwrap();
    let mine = dir.parent().unwrap().join("Project");
    std::fs::create_dir_all(&mine).unwrap();
    remove_course(&c, course, true).unwrap();
    let project = courses::add_project(&c, "project", "Robot", None, None).unwrap();
    links::add_link(&c, links::Owner::Course(project), "folder", &mine, None).unwrap();
    remove_term(&c, term).unwrap();
    assert!(mine.is_dir());
}
