//! What an export copies, takes away again and says about its style, and the folder it proposes.

use super::tests::{temp, today};
use super::*;
use crate::cv::photo::picture;
use crate::cv::{
    ApplicationInput, add_application, add_contact, add_section, add_skill, set_photo, set_profile,
};
use crate::db;
use image::ImageFormat::Jpeg;

fn named(headline: &str) -> Connection {
    let c = db::open_in_memory().unwrap();
    let me = Profile {
        name: "Chan Tai Man".into(),
        headline: Some(headline.into()),
        ..Profile::default()
    };
    set_profile(&c, &me).unwrap();
    c
}

fn job<'a>(folder: &'a Path, style: Option<&'a Path>) -> Export<'a> {
    Export {
        folder,
        format: Format::Latex,
        style,
        application: None,
        today: today(),
        print: Printing::default(),
    }
}

#[test]
fn a_photo_removed_and_chosen_again_is_the_new_one() {
    let c = named("");
    let dir = temp("photo-again");
    let (file, out) = (dir.join("me.jpg"), dir.join("out"));
    let choose = |shade| {
        std::fs::write(&file, picture(Jpeg, shade)).unwrap();
        set_photo(&c, Some(&file)).unwrap();
    };
    choose(1);
    export(&c, &job(&out, None)).unwrap();
    set_photo(&c, None).unwrap();
    export(&c, &job(&out, None)).unwrap();
    assert!(!out.join("photo.jpg").exists(), "Bagel's own copy goes too");
    choose(2);
    export(&c, &job(&out, None)).unwrap();
    assert_eq!(
        std::fs::read(out.join("photo.jpg")).unwrap(),
        picture(Jpeg, 2)
    );
    // yours stays
    std::fs::write(out.join("photo.jpg"), picture(Jpeg, 3)).unwrap();
    set_photo(&c, None).unwrap();
    export(&c, &job(&out, None)).unwrap();
    assert!(out.join("photo.jpg").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_style_must_read_the_data() {
    let c = named("");
    let dir = temp("sample-style");
    let style = dir.join("academic");
    std::fs::create_dir_all(style.join("parts")).unwrap();
    std::fs::write(
        style.join("main.tex"),
        "Dr Jane Citizen \\input{parts/head}",
    )
    .unwrap();
    std::fs::write(style.join("parts/head.sty"), "x").unwrap();
    let out = dir.join("out");
    let refused = export(&c, &job(&out, Some(&style)))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("cv-data.tex"), "{refused}");
    assert!(!out.exists());
    std::fs::write(style.join("parts/head.sty"), r"\input{cv-data}").unwrap();
    export(&c, &job(&out, Some(&style))).unwrap();
    // for Typst it needs the other file
    let other = dir.join("typst");
    let typst = Export {
        format: Format::Typst,
        ..job(&other, Some(&style))
    };
    assert!(export(&c, &typst).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn linked_folders_come_along_and_hidden_ones_do_not() {
    use std::os::unix::fs::symlink;
    let c = named("");
    let dir = temp("linked");
    let (style, shared) = (dir.join("style"), dir.join("shared"));
    std::fs::create_dir_all(style.join(".git")).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(style.join(".git/config"), "x").unwrap();
    std::fs::write(style.join("cv.tex"), r"\input{cv-data}").unwrap();
    std::fs::write(shared.join("logo.pdf"), "logo").unwrap();
    symlink(&shared, style.join("figures")).unwrap();
    symlink(&style, style.join("round")).unwrap();
    symlink(&style, shared.join("back")).unwrap();
    let out = dir.join("out");
    export(&c, &job(&out, Some(&style))).unwrap();
    assert!(out.join("figures/logo.pdf").is_file());
    assert!(!out.join(".git").exists() && !out.join("round").exists());

    symlink(dir.join("gone"), style.join("lost.png")).unwrap();
    let refused = export(&c, &job(&dir.join("two"), Some(&style)))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("lost.png"), "{refused}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_folder_in_use_gets_a_new_one_inside() {
    let c = named("");
    let dir = temp("in-use");
    assert_eq!(new_folder(&c, None, &dir).unwrap(), dir, "empty");
    std::fs::write(dir.join(".DS_Store"), "x").unwrap();
    assert_eq!(new_folder(&c, None, &dir).unwrap(), dir);
    std::fs::write(dir.join("cv.tex"), "an old CV").unwrap();
    let inside = new_folder(&c, None, &dir).unwrap();
    assert_eq!(inside, dir.join("full-cv"));
    export(&c, &job(&inside, None)).unwrap();
    assert_eq!(new_folder(&c, None, &inside).unwrap(), inside, "an export");
    // the student's own files by the names an export uses
    for (format, text) in [
        (Format::Typst, r#"{"basics": {}}"#),
        (Format::Latex, "% mine"),
    ] {
        let mine = dir.join(format.data_file().replace('.', "-"));
        let file = mine.join(format.data_file());
        std::fs::create_dir(&mine).unwrap();
        std::fs::write(&file, text).unwrap();
        assert_eq!(new_folder(&c, None, &mine).unwrap(), mine.join("full-cv"));
        let over = Export {
            format,
            ..job(&mine, None)
        };
        assert!(export(&c, &over).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        // its own it writes again
        let own = mine.join("full-cv");
        let job = Export {
            format,
            ..job(&own, None)
        };
        export(&c, &job).unwrap();
        export(&c, &job).unwrap();
        assert_eq!(new_folder(&c, None, &own).unwrap(), own);
    }
    let again = folder_beside(&c, None, &inside).unwrap();
    assert_eq!(again, dir.join("full-cv-2"));

    // the full CV's folder gets the letters with its first application
    let app = ApplicationInput {
        kind: "job".into(),
        title: "Job".into(),
        status: "planning".into(),
        ..ApplicationInput::default()
    };
    let app = add_application(&c, &app).unwrap();
    assert_eq!(new_folder(&c, Some(app), &dir).unwrap(), dir.join("job"));
    let letters = Export {
        application: Some(app),
        ..job(&inside, None)
    };
    export(&c, &letters).unwrap();
    for f in ["letter.tex", "letter-cv.tex", "letter-body.tex"] {
        assert!(inside.join(f).is_file(), "{f}");
    }
    std::fs::remove_file(inside.join("letter.tex")).unwrap();
    export(&c, &letters).unwrap();
    assert!(!inside.join("letter.tex").exists(), "not written again");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn letters_the_plain_latex_style_leaves_out() {
    let missing = |text: &str| {
        missing_letters(&document(&named(text), None, today(), Printing::default()).unwrap())
    };
    assert_eq!(missing("Łódź, 土木工程 – “it’s” 50 € ・かな"), "");
    assert_eq!(missing("김 Иван ✓ ✓"), "김Иван✓");
}

#[test]
fn addresses_in_links() {
    let c = named("");
    let phone = |label: &str| {
        let id = add_contact(&c, "phone", label, None).unwrap();
        let all = crate::cv::contacts(&c).unwrap();
        all.iter().find(|l| l.id == id).unwrap().href()
    };
    assert_eq!(phone("+44 (0)20 7946 0000"), "tel:+442079460000");
    assert_eq!(phone("+852 5555 0000 ext. 56"), "tel:+85255550000;ext=56");
    assert_eq!(phone("5555 0000 / 5555 1111"), "tel:55550000");
    assert_eq!(phone("Tel: (02) 5555-0000 x7"), "tel:0255550000;ext=7");
    assert!(add_contact(&c, "link", "My portfolio", None).is_err());
    assert!(add_contact(&c, "link", "My portfolio", Some("example.com")).is_ok());
    add_contact(&c, "link", "x.example/a?y={q}", None).unwrap();
    let tex = render::latex(
        &document(&c, None, today(), Printing::default()).unwrap(),
        None,
    );
    assert!(tex.contains(r"{https://x.example/a?y=\%7Bq\%7D}"));
}

/// Writes the exports that `BAGEL_LOOK` names, to be compiled and looked at.
#[test]
fn exports_to_look_at() {
    let Ok(dir) = std::env::var("BAGEL_LOOK") else {
        return;
    };
    let c = named("");
    let me = Profile {
        name: "Chan Tai Man".into(),
        name_alt: Some("陳大文".into()),
        headline: Some("Civil Engineering, Eastern University".into()),
        summary: Some(
            "Third-year “civil engineering” student — who’s worked on two bridge projects, won \
             the \"Best Paper\" prize and led a team of ten through a long year of site visits, \
             talks and competitions.\u{b}Next: a placement in design, 2026–2027… 他說 “ 你好 ”。"
                .into(),
        ),
        ..Profile::default()
    };
    set_profile(&c, &me).unwrap();
    for (kind, label) in [
        ("email", "chan.tai.man@example.com"),
        ("phone", "+852 5555 0000"),
        ("link", "github.example.com/chantaiman"),
        ("link", "portfolio.example.com/chan-tai-man"),
        ("link", "linkedin.example.com/in/chantaiman"),
    ] {
        add_contact(&c, kind, label, None).unwrap();
    }
    let skills = add_section(&c, "Skills", "skills", false).unwrap();
    add_skill(&c, skills, "Python", Some(7), Some("3 years")).unwrap();
    let app = ApplicationInput {
        kind: "job".into(),
        title: "Engineer’s assistant".into(),
        recipient: Some("The Office".into()),
        status: "planning".into(),
        ..ApplicationInput::default()
    };
    let app = add_application(&c, &app).unwrap();
    let file = std::env::temp_dir().join(format!("bagel-look-{}.jpg", std::process::id()));
    let mut portrait = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(300, 400, |x, y| {
        image::Rgb([
            u8::try_from(x / 2).unwrap_or(0),
            u8::try_from(y / 2).unwrap_or(0),
            120,
        ])
    })
    .write_to(&mut portrait, Jpeg)
    .unwrap();
    std::fs::write(&file, portrait.into_inner()).unwrap();
    for (photo, name) in [(true, "photo"), (false, "plain")] {
        set_photo(&c, photo.then_some(file.as_path())).unwrap();
        for format in [Format::Latex, Format::Typst] {
            let folder = Path::new(&dir).join(format!("{name}-{format:?}"));
            let job = Export {
                format,
                application: Some(app),
                ..job(&folder, None)
            };
            export(&c, &job).unwrap();
        }
    }
    std::fs::remove_file(file).unwrap();
}
