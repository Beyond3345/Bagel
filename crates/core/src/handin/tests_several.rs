//! Several files in one hand-in, and copies that are out while Bagel is closed.

use super::tests::{file, setup, temp};
use super::*;
use crate::{courses, undo};
use rusqlite::Connection;

fn bytes(files: &[std::path::PathBuf]) -> Vec<Vec<u8>> {
    files.iter().map(|f| std::fs::read(f).unwrap()).collect()
}

#[test]
fn several_files_go_in_and_are_kept_together() {
    let root = temp("several");
    let (c, _, [one, two, _]) = setup();
    let report = file(&root.join("report.pdf"), "report", 0);
    let code = file(&root.join("code.zip"), "code", 0);
    // the same contents under two names are still two files
    let same = file(&root.join("copy of code.zip"), "code", 0);
    let files = [report.clone(), code.clone(), same];
    let staged = stage(&root, one, &files).unwrap();
    record(&c, &root, one, &staged).unwrap();
    let h = get(&c, one).unwrap();
    assert_eq!(h.handed.as_ref().unwrap().0, "report.pdf");
    assert_eq!(h.files.len(), 3);
    assert_eq!(
        bytes(&kept(&root, one, &h)),
        [&b"report"[..], b"code", b"code"]
    );
    // also when it wasn't the first
    let code_again = check(&c, two, &code).unwrap();
    let before = "You already handed in this same file for Assignment 1.";
    let newer = "There is a newer file in the same folder: copy of code.zip.";
    assert_eq!(code_again.warnings, [before, newer]);
    let both = [code_again.clone(), check(&c, two, &files[2]).unwrap()];
    assert_eq!(both[0].warnings_among(&both), [before], "both go in");

    // the next hand-in fails at its second file: the record and its proof stay whole
    let v2 = file(&root.join("report v2.pdf"), "report 2", 0);
    let next = stage(&root, one, &[v2, code]).unwrap();
    std::fs::write(&next[1].path, "edited").unwrap();
    // (the first copy of that name and hash is kept already, so take that one away)
    let kept_code = kept(&root, one, &h)[1].clone();
    std::fs::remove_file(&kept_code).unwrap();
    assert!(record(&c, &root, one, &next).is_err());
    std::fs::write(&kept_code, "code").unwrap();
    assert_eq!(get(&c, one).unwrap(), h);
    assert_eq!(kept(&root, one, &h).len(), 3);

    let page = keep_receipt(&root, one, b"%PDF").unwrap();
    // a later one goes in, and Undo goes back to all three
    let only = file(&root.join("only.pdf"), "only", 0);
    let staged = stage(&root, one, &[only]).unwrap();
    let ((), back) = undo::record(&c, || record(&c, &root, one, &staged)).unwrap();
    assert_eq!(get(&c, one).unwrap().files.len(), 1);
    back.run(&c).unwrap();
    assert_eq!(get(&c, one).unwrap(), h);
    assert_eq!(kept(&root, one, &h).len(), 3);

    // a receipt outlives the copies, and the newest is the one shown
    for _ in 0..2 {
        let next = file(&root.join("next.pdf"), &format!("{page:?}"), 0);
        let staged = stage(&root, one, &[next]).unwrap();
        record(&c, &root, one, &staged).unwrap();
    }
    assert_eq!(receipt(&root, one).unwrap().0, page);
    let newer = page.with_file_name("receipt 2999-01-02 03.04.05.pdf");
    std::fs::write(&newer, "%PDF").unwrap();
    std::fs::write(page.with_file_name("receipt notes.pdf"), "x").unwrap();
    assert_eq!(
        receipt(&root, one),
        Some((newer, "2999-01-02T03:04".into()))
    );
    assert_eq!(receipt(&root, two), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_files_with_one_name_are_refused() {
    let root = temp("one-name");
    let a = file(&root.join("a/Main.py"), "a", 0);
    let b = file(&root.join("b/main.py"), "b", 0);
    let e = stage(&root, 7, &[a, b]).unwrap_err().to_string();
    assert!(
        e.contains("Two of the files are called main.py. Rename"),
        "{e}"
    );
    assert!(!root.join("hand-in").exists(), "nothing was copied");
    assert!(stage(&root, 7, &[]).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_older_bagels_record_wins_over_the_list_beside_it() {
    let (c, _, [one, ..]) = setup();
    c.execute(
        r#"UPDATE assessments SET handed_file = 'b.pdf', handed_at = '2026-10-01T10:00',
           handed_sha = 'bb', handed_files = '[["a.pdf","aa"],["c.py","cc"]]' WHERE id = ?1"#,
        [one],
    )
    .unwrap();
    let list = |c: &Connection| get(c, one).unwrap().files;
    assert_eq!(list(&c), [("b.pdf".to_owned(), "bb".to_owned())]);
    c.execute_batch("UPDATE assessments SET handed_file = 'a.pdf', handed_sha = 'aa'")
        .unwrap();
    assert_eq!(list(&c).len(), 2);
    c.execute_batch("UPDATE assessments SET handed_files = 'not a list'")
        .unwrap();
    assert_eq!(list(&c).len(), 1);
}

#[test]
fn names_from_another_computer_reach_no_other_file() {
    let root = temp("outside");
    let secret = file(&root.join("secret.txt"), "secret", 0);
    let sha = hash(&secret).unwrap();
    std::fs::create_dir_all(root.join("hand-in/kept/7")).unwrap();
    for (name, folder) in [
        ("../../../secret.txt", sha.as_str()),
        ("secret.txt", "../../.."),
        ("secret.txt", ".."),
        (secret.to_str().unwrap(), sha.as_str()),
        ("..", sha.as_str()),
        ("", ""),
    ] {
        let h = HandIn {
            files: vec![(name.into(), folder.into())],
            ..HandIn::default()
        };
        assert!(kept(&root, 7, &h).is_empty(), "{name} in {folder}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn copies_that_are_out_are_found_again() {
    let root = temp("out");
    let (c, _, [one, ..]) = setup();
    assert_eq!(out(&c, &root, one).unwrap(), None);
    let files = ["report.pdf", "code.zip"].map(|n| file(&root.join(n), n, 0));
    let staged = stage(&root, one, &files).unwrap();
    note_out(&c, one, &staged).unwrap();
    // nothing is recorded before the student says so
    assert_eq!(get(&c, one).unwrap(), HandIn::default());
    assert_eq!(courses::assessment(&c, one).unwrap().status, "pending");
    let found = out(&c, &root, one).unwrap().unwrap();
    assert_eq!(found.files, staged);

    // a copy edited since is never recorded as what the page got
    std::fs::write(&staged[1].path, "edited").unwrap();
    assert!(record(&c, &root, one, &found.files).is_err());
    assert_eq!(get(&c, one).unwrap(), HandIn::default());

    // never handed in: the copies go. Another device's note without copies says nothing
    drop_out(&c, &root, one).unwrap();
    assert!(!staged[0].path.exists());
    note_out(&c, one, &staged).unwrap();
    assert_eq!(out(&c, &root, one).unwrap(), None);
    forget_out(&c, one).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}
