//! Two works stay two references, and one work written two ways stays one. Invented data only.

use std::path::Path;

use super::tests::{setup, temp};
use super::*;
use crate::db;

fn put(c: &Connection, work: i64, file: &Path, text: &str) {
    std::thread::sleep(std::time::Duration::from_millis(5));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
    sync_project_bib(c, work, file).unwrap();
}

fn art(key: &str, author: &str, title: &str, more: &str) -> String {
    format!("@article{{{key}, author={{{author}}}, title={{{title}}}, year={{2020}}{more}}}\n")
}

/// How many items a paste of `b` after `a` leaves.
fn pasted(a: &str, b: &str) -> usize {
    let c = db::open_in_memory().unwrap();
    paste_bibtex(&c, a).unwrap();
    paste_bibtex(&c, b).unwrap();
    items(&c).unwrap().len()
}

/// Key, still in the file, and notes of each reference on the card.
fn card(c: &Connection, work: i64) -> Vec<(String, bool, String)> {
    let all = assessment_references(c, work).unwrap().into_iter();
    all.map(|(i, u)| {
        (
            u.cite_key.unwrap_or_default(),
            u.in_bib,
            i.notes.unwrap_or_default(),
        )
    })
    .collect()
}

#[test]
fn chapters_and_parts_are_references_of_their_own() {
    let three = "@inbook{h3, author={Hibbeler, R}, title={Structural Analysis}, chapter={3}, pages={95--140}, year={2017}}\n";
    let five = "@inbook{h5, author={Hibbeler, R}, title={Structural Analysis}, chapter={5}, pages={181--200}, year={2017}}\n";
    assert_eq!(pasted(three, five), 2);
    assert_eq!(
        pasted(
            three,
            &three.replace("95--140", "pp. 95-140").replace("h3", "x")
        ),
        1
    );
    let part = |n| {
        format!(
            "@standard{{s{n}, title={{Structural design actions}}, number={{AS/NZS 1170.{n}}}, year={{2011}}}}\n"
        )
    };
    assert_eq!(pasted(&part(1), &part(2)), 2);

    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let bib = temp("works-chapters").join("references.bib");
    put(&c, truss, &bib, three);
    set_notes(&c, items(&c).unwrap()[0].id, "", "on chapter 3").unwrap();
    // the new one stands first in the file
    put(&c, truss, &bib, &format!("{five}{three}"));
    let want = [
        ("h3".into(), true, "on chapter 3".into()),
        ("h5".into(), true, String::new()),
    ];
    assert_eq!(card(&c, truss), want);
}

#[test]
fn two_entries_of_one_file_are_never_one_item() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let bib = temp("works-editorial").join("references.bib");
    let one = "@article{e1, title={Editorial}, journal={Soils}, year={2020}}\n";
    let two = "@article{e2, title={Editorial}, journal={Bridges}, year={2020}}\n";
    put(&c, truss, &bib, one);
    set_notes(&c, items(&c).unwrap()[0].id, "", "soils").unwrap();
    put(&c, truss, &bib, &format!("{two}{one}"));
    let want = [
        ("e1".into(), true, "soils".into()),
        ("e2".into(), true, String::new()),
    ];
    assert_eq!(card(&c, truss), want);
    // read again after a change elsewhere in the file, they stay as they are
    put(&c, truss, &bib, &format!("{two}{one}% a note\n"));
    assert_eq!(card(&c, truss), want);
}

#[test]
fn authors_are_told_apart() {
    let dois = [("", ""), (", doi={10.1000/a.1}", ", doi={10.1000/b.2}")];
    for (a, b) in [
        ("王, 小明", "王, 小红"),
        ("李 明", "王 明"),
        ("李明", "李明华"),
        ("王国安", "王安国"),
        ("John Smith Jr.", "Bob Jones Jr."),
        ("Smith, Jane", "Smith, Karl"),
        ("Wang, Xiaoming", "Wang, Lei"),
    ] {
        for (x, y) in dois {
            let n = pasted(&art("a", a, "Editorial", x), &art("b", b, "Editorial", y));
            assert_eq!(n, 2, "{a} / {b} {x}");
        }
    }
    for (a, b) in [
        ("李明", "李, 明"),
        ("李, 明", "李 明"),
        ("明 李", "李明"),
        ("李明", "李明、王芳"),
        ("李明 等", "李明 and 王芳"),
        ("李, 明", "Li, Ming"),
        ("Smith, John", "John Smith Jr."),
        ("Smith, Jr., John", "Smith Jr., John"),
        ("Smith, J.", "Smith, Jane"),
    ] {
        let n = pasted(&art("a", a, "Shear", ""), &art("b", b, "Shear", ""));
        assert_eq!(n, 1, "{a} / {b}");
    }
}

#[test]
fn a_doi_is_read_to_its_end_and_no_further() {
    let with = |key, title, doi: &str| art(key, "Lee, A", title, &format!(", doi={{{doi}}}"));
    for (a, b) in [
        ("10.1000/xyz.1", "10.1000/xyz.1。"),
        ("10.1000/xyz.1", "10.1000/xyz.1，见正文"),
        ("10.1101/2020.01.01.123456v1", "10.1101/2020.01.01.123456v2"),
        ("10.1000/a%5Fb", "10.1000/a_b"),
        ("10.1016/s0(98)1", "https://doi.org/10.1016/S0(98)1."),
    ] {
        assert_eq!(
            pasted(&with("a", "Shear", a), &with("b", "Bond", b)),
            1,
            "{a} / {b}"
        );
    }
    let wiley = |n, x| format!("10.1002/(SICI)1097-4571(1998)49:6<{n}::AID-ASI{x}>3.0.CO;2-O");
    let two = (
        with("a", "Shear", &wiley(693, 4)),
        with("b", "Bond", &wiley(701, 5)),
    );
    assert_eq!(pasted(&two.0, &two.1), 2);
}

#[test]
fn an_item_typed_by_hand_gets_its_entry() {
    let c = db::open_in_memory().unwrap();
    let (_, truss, ..) = setup(&c);
    let typed = |title: &str, by: &str, year| ItemInput {
        kind: "book".into(),
        title: title.into(),
        creators: Some(by.into()),
        year,
        notes: Some("mine".into()),
        ..ItemInput::default()
    };
    let shear = add_item(&c, &typed("Shear", "Jane Smith, Karl Jones", Some(2020))).unwrap();
    let bond = add_item(&c, &typed("Bond", "Lee, A", Some(2020))).unwrap();
    let undated = add_item(&c, &typed("Creep", "Lee, A", None)).unwrap();
    let p = paste_bibtex(&c, &art("s", "Smith, Jane and Jones, Karl", "Shear", "")).unwrap();
    assert_eq!((p.filled, p.added.len()), (vec![shear], 0));
    let it = item(&c, shear).unwrap();
    assert!(it.bibtex.is_some() && it.notes.as_deref() == Some("mine"));

    let bib = temp("works-typed").join("references.bib");
    let (b, d) = (
        art("b", "Lee, Ann", "Bond", ""),
        art("d", "Lee, Ann", "Creep", ""),
    );
    put(&c, truss, &bib, &format!("{b}{d}"));
    let used = assessment_references(&c, truss).unwrap();
    assert!(used.iter().any(|(i, _)| i.id == bond));
    assert!(
        used.iter().all(|(i, _)| i.id != undated),
        "no year: can't be told"
    );
}
