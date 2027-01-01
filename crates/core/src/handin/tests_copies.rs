//! The copy a hand-in page gets, the kept one, and which files are offered or can be linked.

use super::tests::{file, setup, temp};
use super::*;
use crate::courses;
use crate::files;
use crate::links::{self, Owner};

#[test]
fn the_record_says_when_it_is_of_an_earlier_time() {
    let root = temp("before");
    let (c, _, [one, ..]) = setup();
    let status = |s: &str| courses::set_status(&c, one, s).unwrap();
    let before = || get(&c, one).unwrap().before;
    status("submitted");
    assert!(!before(), "nothing was handed in through Bagel");
    status("pending");

    let report = file(&root.join("report.pdf"), "abc", 0);
    let staged = stage(&root, one, std::slice::from_ref(&report)).unwrap();
    let ((), undo) = crate::undo::record(&c, || record(&c, &root, one, &staged)).unwrap();
    assert!(!before());
    // after Undo the copy is out again, and marking again records it
    undo.run(&c).unwrap();
    assert_eq!(get(&c, one).unwrap().handed, None);
    put_back_out(&c, &root, one, &staged).unwrap();
    let again = out(&c, &root, one).unwrap().unwrap();
    assert_eq!(again.files, staged);
    // not over a newer copy made since
    drop_out(&c, &root, one).unwrap();
    file(&report, "abcd", 0);
    let newer = stage(&root, one, std::slice::from_ref(&report)).unwrap();
    note_out(&c, one, &newer).unwrap();
    put_back_out(&c, &root, one, &staged).unwrap();
    assert_eq!(std::fs::read(&newer[0].path).unwrap(), b"abcd");
    drop_out(&c, &root, one).unwrap();
    put_back_out(&c, &root, one, &staged).unwrap();
    record(&c, &root, one, &again.files).unwrap();
    assert_eq!(kept(&root, one, &get(&c, one).unwrap()).len(), 1);

    // submitted again, not with a file from Bagel
    status("pending");
    status("submitted");
    assert!(before());
    courses::set_score(&c, one, Some(70.0)).unwrap();
    assert!(before());
    let staged = stage(&root, one, &[report]).unwrap();
    record(&c, &root, one, &staged).unwrap();
    assert!(!before());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_copy_knows_that_its_original_changed() {
    let root = temp("outdated");
    let report = file(&root.join("report.pdf"), "abc", 60);
    let staged = stage(&root, 1, std::slice::from_ref(&report))
        .unwrap()
        .remove(0);
    assert!(!staged.outdated());
    file(&report, "abd", 0);
    assert!(staged.outdated());
    std::fs::remove_file(&report).unwrap();
    assert!(!staged.outdated(), "gone isn't changed");
    drop_out(&crate::db::open_in_memory().unwrap(), &root, 1).unwrap();
    assert!(!staged.path.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn locked_and_read_only_files_can_be_handed_in_again() {
    let root = temp("locked");
    let (c, _, [one, ..]) = setup();
    let report = file(&root.join("report.pdf"), "abc", 0);
    let mut may = std::fs::metadata(&report).unwrap().permissions();
    may.set_readonly(true);
    std::fs::set_permissions(&report, may).unwrap();
    let lock = |how: &str, p: &Path| {
        if cfg!(target_os = "macos") {
            let mut chflags = std::process::Command::new("/usr/bin/chflags");
            chflags.arg(how).arg(p).status().unwrap();
        }
    };
    lock("uchg", &report);
    let report = [report];
    let staged = stage(&root, one, &report).unwrap();
    // as an older Bagel left it
    lock("uchg", &staged[0].path);
    let staged = stage(&root, one, &report).unwrap();
    record(&c, &root, one, &staged).unwrap();
    let copy = kept(&root, one, &get(&c, one).unwrap()).remove(0);
    assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
    // the first goes with the third
    for text in ["second", "third"] {
        let next = file(&root.join("next.pdf"), text, 0);
        record(&c, &root, one, &stage(&root, one, &[next]).unwrap()).unwrap();
    }
    assert!(!copy.exists());
    lock("nouchg", &report[0]);
    super::copies::clear(&root).unwrap();
}

#[test]
fn built_pdfs_are_offered_and_system_files_are_nobodys_work() {
    let root = temp("built");
    let (c, _, [one, ..]) = setup();
    file(&root.join("main.tex"), "x", 90);
    let pdf = file(&root.join("build/main.pdf"), "x", 60);
    file(&root.join("build/gen.py"), "x", 50);
    file(&root.join("node_modules/a/manual.pdf"), "x", 40);
    for name in [".DS_Store", "~$notes.docx", "desktop.ini", "Thumbs.db"] {
        file(&root.join(name), "x", 0);
    }
    links::add_link(&c, Owner::Assessment(one), "folder", &root, None).unwrap();
    assert_eq!(candidates(&c, one).unwrap().0, std::slice::from_ref(&pdf));
    let fresh = links::freshness(&root);
    assert_eq!(fresh.pdf.unwrap().path, pdf);
    assert_eq!(fresh.newest.unwrap().path, root.join("main.tex"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_document_that_is_a_folder_is_not_moved() {
    let root = temp("package").canonicalize().unwrap();
    let (c, civl, _) = setup();
    file(&root.join("Thesis.scriv/Files/1.rtf"), "x", 0);
    std::fs::create_dir_all(root.join("uni")).unwrap();
    files::turn_on(&c, &root.join("uni"), &files::ENGLISH.map(String::from)).unwrap();
    let doc = root.join("Thesis.scriv");
    let err = files::place(&c, &doc, civl, "Labs", false).unwrap_err();
    assert!(err.to_string().contains("really a folder"), "{err}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_shorter_name_keeps_its_ending() {
    let long = "結構分析第三週講義附錄與補充資料以及上課筆記完整版最終修訂";
    assert_eq!(files::name_problem(&format!("{long}.pdf")), None);
    let short = files::name_problem(&format!("{long}{long}.pdf")).unwrap();
    assert_eq!(Path::new(&short).extension().unwrap(), "pdf");
    assert!(short.len() <= 143, "{short}");
    assert_eq!(files::name_problem("Lab?.pdf"), Some("Lab-.pdf".into()));
}
