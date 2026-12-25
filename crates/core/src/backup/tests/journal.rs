//! Data left with a journal by a crash: the unfinished change is undone, never kept.

use super::*;

#[test]
fn a_journal_of_the_old_data_is_not_replayed_onto_the_restored() {
    let (dir, db_path) = data("journal");
    let file = back_up(&db_path, None, &dir.join("b"));
    let journal = suffixed(&db_path, "-journal");
    fs::write(&journal, b"left by a crash").unwrap();
    let kept = restore(&file, &db_path, None).unwrap().kept.unwrap();
    assert!(!journal.exists() && suffixed(&kept, "-journal").exists());
    fs::remove_dir_all(&dir).unwrap();
}

/// What a crash in the middle of a large change leaves in `dir`: the database with part of the
/// change written to it, and the journal that undoes it.
fn crash(dir: &Path, db_path: &Path, key: Option<&Key>) {
    let conn = db::open(db_path, key).unwrap();
    conn.execute_batch(
        "PRAGMA cache_size = 5; BEGIN;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
         INSERT INTO terms (year, name) SELECT 'Year 9', 'Half ' || i || hex(zeroblob(50)) FROM n;",
    )
    .unwrap();
    let journal = suffixed(db_path, JOURNALS[0]);
    let (a, b) = (dir.join("a"), dir.join("b"));
    fs::copy(db_path, &a).unwrap();
    fs::copy(&journal, &b).unwrap();
    drop(conn);
    fs::rename(a, db_path).unwrap();
    fs::rename(b, &journal).unwrap();
    assert!(fs::metadata(&journal).unwrap().len() > 1000);
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn data_kept_with_its_journal_can_be_checked_and_restored() {
    for password in [None, Some("pw")] {
        let (dir, db_path) = data(if password.is_some() { "hot-enc" } else { "hot" });
        let file = back_up(&db_path, None, &dir.join("backups"));
        add_term(&db_path, None, "Term 2");
        let key = password.map(|p| encrypt(&dir, p));
        let key = key.as_ref();
        crash(&dir, &db_path, key);
        let kept = restore(&file, &db_path, None).unwrap().kept.unwrap();
        assert_eq!(terms(&db_path, None), 1);

        let before = names(&dir);
        let bytes = fs::read(&kept).unwrap();
        assert_eq!(check(&kept, &dir, key).unwrap().terms, 2);
        assert_eq!(names(&dir), before, "the check left something");
        assert_eq!(fs::read(&kept).unwrap(), bytes, "the check changed it");
        assert!(suffixed(&kept, JOURNALS[0]).exists());

        restore(&kept, &db_path, key).unwrap();
        assert_eq!(terms(&db_path, key), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_crash_around_the_swap_leaves_the_journal_with_its_own_data() {
    let (dir, db_path) = data("hot-swap");
    let file = back_up(&db_path, None, &dir.join("backups"));
    add_term(&db_path, None, "Term 2");
    crash(&dir, &db_path, None);
    let journal = suffixed(&db_path, JOURNALS[0]);
    let incoming = db::sibling(&db_path, INCOMING);
    fs::copy(&file, &incoming).unwrap();
    fs::rename(&journal, parked(&journal)).unwrap();

    // before the swap: the old data gets it back
    recover(&dir).unwrap();
    assert!(journal.exists() && !parked(&journal).exists() && !incoming.exists());
    let old = fs::read(&journal).unwrap();
    assert_eq!(terms(&db_path, None), 2);

    // after the swap: it is of no use
    fs::write(parked(&journal), &old).unwrap();
    fs::copy(&file, &db_path).unwrap();
    recover(&dir).unwrap();
    assert!(!journal.exists() && !parked(&journal).exists());
    assert_eq!(terms(&db_path, None), 1);
    fs::remove_dir_all(&dir).unwrap();
}
