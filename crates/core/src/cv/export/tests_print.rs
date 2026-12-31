//! What an export prints besides the records: Chinese wording, and referees.

use super::tests::{temp, today};
use super::*;
use crate::cv::{
    ApplicationInput, EntryInput, LetterInput, PersonInput, add_application, add_entry, add_letter,
    add_person, add_section, application, duplicate_application, include_entry, include_letter,
    set_printing, set_profile,
};
use crate::db;

#[test]
fn chinese_dates_and_referees() {
    let c = db::open_in_memory().unwrap();
    let me = Profile {
        name: "陳大文".into(),
        ..Profile::default()
    };
    set_profile(&c, &me).unwrap();
    let work = add_section(&c, "工作經驗", "entries", false).unwrap();
    let job = ApplicationInput {
        kind: "job".into(),
        title: "助理工程師".into(),
        status: "drafting".into(),
        ..ApplicationInput::default()
    };
    let app = add_application(&c, &job).unwrap();
    for (title, starts, ends) in [
        ("實習生", "2026-09", Some("present")),
        ("助教", "2025-09", Some("2026-01")),
        ("義工", "2024-12", None),
    ] {
        let e = EntryInput {
            title: title.into(),
            starts: Some(starts.into()),
            ends: ends.map(str::to_owned),
            ..EntryInput::default()
        };
        include_entry(&c, app, add_entry(&c, work, &e).unwrap(), true).unwrap();
    }
    let who = PersonInput {
        name: "Dr A. Example".into(),
        role: Some("Lecturer".into()),
        email: Some("a@example.com".into()),
        ..PersonInput::default()
    };
    let who = add_person(&c, &who).unwrap();
    for _ in 0..2 {
        let letter = LetterInput {
            referee_id: who,
            status: "asked".into(),
            ..LetterInput::default()
        };
        include_letter(&c, app, add_letter(&c, &letter).unwrap(), true).unwrap();
    }
    let print = Printing {
        chinese: true,
        referees: true,
    };
    set_printing(&c, app, print).unwrap();
    assert_eq!(application(&c, app).unwrap().print, print);
    let copy = duplicate_application(&c, app).unwrap();
    assert_eq!(application(&c, copy).unwrap().print, print, "copied too");

    let doc = document(&c, Some(app), today(), print).unwrap();
    assert_eq!(doc.counts().0, 3, "referees are not records");
    let tex = render::latex(&doc, None);
    let json = render::json(&doc, None);
    for text in ["2026年9月 – 至今", "2025年9月 – 2026年1月", "2024年12月"] {
        assert!(tex.contains(&format!("{{{text}}}")), "{text} in {tex}");
        assert!(json.contains(&format!("\"{text}\"")), "{text} in {json}");
    }
    assert!(tex.contains("2026年12月9日") && tex.contains("申請：助理工程師"));
    assert_eq!(tex.matches("Dr A. Example").count(), 1, "one person once");
    assert!(tex.contains(r"\cvsection{推薦人}") && json.contains("mailto:a@example.com"));

    let plain = document(&c, Some(app), today(), Printing::default()).unwrap();
    let tex = render::latex(&plain, None);
    assert!(!tex.contains("Example") && tex.contains(r"\daterange{Sep}{2026}{Present}"));

    let dir = temp("chinese");
    let e = Export {
        folder: &dir,
        format: Format::Typst,
        style: None,
        application: Some(app),
        today: today(),
        print,
    };
    export(&c, &e).unwrap();
    let body = std::fs::read_to_string(dir.join("letter-body.typ")).unwrap();
    assert!(body.starts_with("敬啟者：") && body.contains("\n// "));
    std::fs::remove_dir_all(dir).unwrap();
}
