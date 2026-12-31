use super::*;

#[test]
fn new_ids_are_ordered_unique_and_json_safe() {
    let ids: Vec<i64> = (0..10_000).map(|_| new_id()).collect();
    assert!(ids.windows(2).all(|w| w[0] < w[1]));
    assert!(ids.iter().all(|&i| (1 << 32..1 << 53).contains(&i)));
}

#[test]
#[cfg(unix)]
fn a_drive_that_cannot_flush_is_no_error() {
    flush(Path::new("/dev/null")).unwrap();
    assert!(flush(Path::new("/dev/null/none")).is_err());
}

#[test]
fn schema_refuses_what_the_plan_says() {
    let c = open_in_memory().unwrap();
    c.execute_batch(
        "INSERT INTO terms (id, year, name) VALUES (1, 'Year 2', 'Term 1');
         INSERT INTO courses (id, term_id, code, name, credits) VALUES (1, 1, 'CIVL2101', 'Structures', 3);
         INSERT INTO people (id, name) VALUES (1, 'Dr Sample');
         INSERT INTO letters (referee_id, status) VALUES (1, 'asked');",
    )
    .unwrap();
    let refused = |sql: &str| assert!(c.execute_batch(sql).is_err(), "{sql}");
    refused(
        "INSERT INTO courses (term_id, code, name, credits) VALUES (1, 'CIVL2101', 'Again', 3)",
    );
    refused(
        "INSERT INTO links (course_id, assessment_id, kind, path) VALUES (1, 1, 'folder', '/x')",
    );
    refused("INSERT INTO attachments (name, bytes, added) VALUES ('a', x'00', '2026-12-08')");
    refused("DELETE FROM terms WHERE id = 1");
    refused("DELETE FROM people WHERE id = 1");
    refused("INSERT INTO study (scale) VALUES ('9.9')");
    refused("INSERT INTO study (id, scale) VALUES (2, 'wam')");
    c.execute_batch("INSERT INTO study (scale) VALUES ('wam')")
        .unwrap();
    let version: i64 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
}

#[test]
fn plain_to_encrypted_and_back() {
    let dir = std::env::temp_dir().join(format!("bagel-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bagel.db");
    let _ = std::fs::remove_file(&path);
    open(&path, None)
        .unwrap()
        .execute_batch(
            "INSERT INTO terms (id, year, name) VALUES (1, 'Year 1', '學期一');
             INSERT INTO courses (id, term_id, code, name, credits) VALUES (1, 1, 'AA100', 'Hydraulics', 3);
             INSERT INTO search_index (area, row_id, text) VALUES ('course', 1, 'AA100 Hydraulics');",
        )
        .unwrap();
    let key = Key::new([7u8; 32]);

    set_encryption(&path, None, Some(&key)).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(
        !bytes.starts_with(b"SQLite format 3"),
        "file is still plain"
    );
    assert!(open(&path, None).is_err(), "opened without the key");
    assert!(
        open(&path, Some(&Key::new([8u8; 32]))).is_err(),
        "opened with the wrong key"
    );
    let c = open(&path, Some(&key)).unwrap();
    let name: String = c
        .query_row("SELECT name FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "學期一");
    assert_eq!(crate::search::search(&c, "hydrau").unwrap().len(), 1);
    drop(c);

    set_encryption(&path, Some(&key), None).unwrap();
    assert!(
        std::fs::read(&path)
            .unwrap()
            .starts_with(b"SQLite format 3")
    );
    let count: i64 = open(&path, None)
        .unwrap()
        .query_row("SELECT count(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn projects_migration_keeps_courses_and_their_children() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    for sql in &MIGRATIONS[..8] {
        conn.execute_batch(sql).unwrap();
    }
    conn.execute_batch(
        "PRAGMA user_version = 8;
         INSERT INTO terms (id, year, name) VALUES (1, 'Year 1', 'Semester 1');
         INSERT INTO courses (id, term_id, code, name, credits, folder) VALUES (7, 1, 'ELEC1010', 'Circuits', 3, 'ELEC 1010');
         INSERT INTO assessments (id, course_id, kind, title, weight, due, status)
           VALUES (5, 7, 'quiz', 'Quiz 1', 10, '2026-10-01T23:59', 'pending');
         INSERT INTO links (course_id, kind, path) VALUES (7, 'folder', 'x');",
    )
    .unwrap();
    migrate(&conn).unwrap();
    let (kind, folder): (String, String) = conn
        .query_row("SELECT kind, folder FROM courses WHERE id = 7", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((kind.as_str(), folder.as_str()), ("course", "ELEC 1010"));
    let h = crate::handin::get(&conn, 5).unwrap();
    assert_eq!(
        h,
        crate::handin::HandIn::default(),
        "010 adds empty columns"
    );
    let on: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(on, 1, "foreign keys are back on");
    // the children still point at the rebuilt table, so RESTRICT still holds
    assert!(
        conn.execute("DELETE FROM courses WHERE id = 7", [])
            .is_err()
    );
    assert_eq!(user_version(&conn).unwrap(), MIGRATIONS.len());
}

/// What belongs to a row is found without reading the whole table, on every open: a migration that
/// rebuilds a table drops its indexes.
#[test]
fn rows_are_looked_up_by_their_owner() {
    let c = open_in_memory().unwrap();
    for (table, column) in [
        ("assessments", "course_id"),
        ("steps", "assessment_id"),
        ("links", "assessment_id"),
        ("library_uses", "item_id"),
        ("attachments", "letter_id"),
        ("cv_entries", "section_id"),
        ("classes", "course_id"),
        ("application_items", "application_id"),
    ] {
        let plan: String = c
            .query_row(
                &format!("EXPLAIN QUERY PLAN SELECT * FROM {table} WHERE {column} = 1"),
                [],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.starts_with("SEARCH"), "{plan}");
    }
}
