use chrono::NaiveDate;

use super::*;
use crate::cv::photo::picture;
use crate::cv::{
    ApplicationInput, EntryInput, EntryLink, add_application, add_contact, add_entry, add_role,
    add_section, add_skill, include_entry, set_photo, set_profile,
};
use crate::db;
use image::ImageFormat::Png;

pub(super) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 9).unwrap()
}

/// The plan's sample CV; returns (president, intern).
fn sample(c: &Connection) -> (i64, i64) {
    set_profile(
        c,
        &Profile {
            name: "Chan Tai Man".into(),
            name_alt: Some("陳大文".into()),
            headline: Some("Civil Engineering".into()),
            ..Profile::default()
        },
    )
    .unwrap();
    add_contact(c, "email", "taiman@example.com", None).unwrap();
    let exp = add_section(c, "Experience", "entries", false).unwrap();
    let tech = add_section(c, "Technical skills", "skills", true).unwrap();
    let langs = add_section(c, "Languages", "skills", true).unwrap();
    add_section(c, "Empty", "entries", false).unwrap();
    let president = add_entry(
        c,
        exp,
        &EntryInput {
            title: "President".into(),
            place: Some("Civil Engineering Society, Hong Kong SAR".into()),
            starts: Some("2026-09".into()),
            ends: Some("present".into()),
            bullets: vec!["Ran the annual bridge-building competition for 14 teams.".into()],
            ..EntryInput::default()
        },
    )
    .unwrap();
    add_role(
        c,
        president,
        &EntryInput {
            title: "Events officer".into(),
            starts: Some("2025-09".into()),
            ends: Some("2026-08".into()),
            bullets: vec!["Booked venues and speakers for six talks.".into()],
            ..EntryInput::default()
        },
    )
    .unwrap();
    let intern = add_entry(
        c,
        exp,
        &EntryInput {
            title: "Site intern".into(),
            starts: Some("2026-06".into()),
            ..EntryInput::default()
        },
    )
    .unwrap();
    add_skill(c, tech, "AutoCAD", Some(8), None).unwrap();
    add_skill(c, langs, "Cantonese", None, Some("Mother tongue")).unwrap();
    (president, intern)
}

#[test]
fn latex_data_file_follows_the_contract() {
    let c = db::open_in_memory().unwrap();
    assert!(
        document(&c, None, today(), Printing::default()).is_err(),
        "no profile yet"
    );
    sample(&c);
    let doc = document(&c, None, today(), Printing::default()).unwrap();
    assert_eq!(doc.counts(), (2, 1, 1));
    assert_eq!(doc.sections.len(), 3, "the empty section is left out");
    let tex = render::latex(&doc, None);
    let expected = r"% cv-data.tex: written by Bagel on every export. Edit the template, not this file.
\newcommand{\cvname}{Chan Tai Man}
\newcommand{\cvnamealt}{陳大文}
\newcommand{\cvheadline}{Civil Engineering}
\newcommand{\cvsummary}{}
\newcommand{\cvcontacts}{%
  \contact{email}{taiman@example.com}{mailto:taiman@example.com}}
\newcommand{\cvmain}{%
  \cvsection{Experience}
  \entry{President}{\daterange{Sep}{2026}{Present}}{Civil Engineering Society, Hong Kong SAR}
  \begin{itemize}
    \item Ran the annual bridge-building competition for 14 teams.
    \role{Events officer}{\daterange{Sep}{2025}{\monthyear{Aug}{2026}}}
    \item Booked venues and speakers for six talks.
  \end{itemize}
  \entry{Site intern}{\monthyear{Jun}{2026}}{}}
\newcommand{\cvside}{%
  \cvsection{Technical skills}
  \skill{AutoCAD}{8}
  \cvsection{Languages}
  \cvlanguage{Cantonese}{Mother tongue}}
\newcommand{\letterrecipient}{}
\newcommand{\letterdate}{}
\newcommand{\lettersubject}{}
";
    assert_eq!(tex, expected);
}

#[test]
fn latex_escapes_special_characters_and_passes_chinese() {
    let c = db::open_in_memory().unwrap();
    set_profile(
        &c,
        &Profile {
            name: "Chan Tai Man".into(),
            headline: Some(r"R&D 100% #1 $5 a_b {x} ~ ^ \ 土木工程".into()),
            ..Profile::default()
        },
    )
    .unwrap();
    add_contact(
        &c,
        "link",
        "example.com/a_b",
        Some("https://example.com/a_b?x=1%20#top"),
    )
    .unwrap();
    let s = add_section(&c, "項目 & Projects", "entries", false).unwrap();
    add_entry(
        &c,
        s,
        &EntryInput {
            title: "橋樑設計比賽 50% off".into(),
            links: vec![EntryLink {
                label: "Code_base".into(),
                url: "https://example.com/#x".into(),
            }],
            bullets: vec!["Cost $1,000 & saved 10%".into()],
            ..EntryInput::default()
        },
    )
    .unwrap();
    let tex = render::latex(
        &document(&c, None, today(), Printing::default()).unwrap(),
        None,
    );
    assert!(tex.contains(
        r"\newcommand{\cvheadline}{R\&D 100\% \#1 \$5 a\_b \{x\} \textasciitilde{} \textasciicircum{} \textbackslash{} 土木工程}"
    ));
    assert!(
        tex.contains(r"\contact{link}{example.com/a\_b}{https://example.com/a_b?x=1\%20\#top}")
    );
    assert!(tex.contains(r"\cvsection{項目 \& Projects}"));
    assert!(
        tex.contains(
            r"\entry{橋樑設計比賽 50\% off}{\href{https://example.com/\#x}{Code\_base}}{}"
        )
    );
    assert!(tex.contains(r"\item Cost \$1,000 \& saved 10\%"));
    // Nothing unescaped is left in the content lines (a `%` after `{` ends a line on purpose).
    for line in tex.lines().filter(|l| !l.starts_with('%')) {
        let bare = line
            .strip_suffix("{%")
            .unwrap_or(line)
            .replace(r"\%", "")
            .replace(r"\#", "")
            .replace(r"\&", "");
        assert!(
            !bare.contains('%') && !bare.contains('#') && !bare.contains('&'),
            "{line}"
        );
    }
}

#[test]
fn first_export_copies_the_style_later_ones_rewrite_only_the_data() {
    let c = db::open_in_memory().unwrap();
    let (president, _) = sample(&c);
    let dir = temp("first");
    let photo_file = dir.join("me.png");
    std::fs::write(&photo_file, picture(Png, 1)).unwrap();
    set_photo(&c, Some(&photo_file)).unwrap();
    let folder = dir.join("scholarship-2027");
    let job = Export {
        folder: &folder,
        format: Format::Latex,
        style: None,
        application: None,
        today: today(),
        print: Printing::default(),
    };

    let data = export(&c, &job).unwrap();
    assert_eq!(data, folder.join("cv-data.tex"));
    for f in ["style.tex", "cv.tex", "photo.png"] {
        assert!(folder.join(f).is_file(), "{f}");
    }
    // the letters can't be built without an application's text
    assert!(!folder.join("letter.tex").exists() && !folder.join("letter-cv.tex").exists());
    assert!(
        std::fs::read_to_string(&data)
            .unwrap()
            .contains(r"\newcommand{\cvphoto}{photo.png}")
    );
    assert!(
        !folder.join("letter-body.tex").exists(),
        "no application, no letter"
    );

    // You edit the style in Spectrum, and the photo changes in Bagel.
    std::fs::write(folder.join("cv.tex"), "% mine").unwrap();
    std::fs::write(&photo_file, picture(Png, 2)).unwrap();
    set_photo(&c, Some(&photo_file)).unwrap();
    crate::cv::update_entry(
        &c,
        president,
        &EntryInput {
            title: "Chair".into(),
            starts: Some("2026-09".into()),
            ..EntryInput::default()
        },
    )
    .unwrap();
    export(&c, &job).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("cv.tex")).unwrap(),
        "% mine"
    );
    // The photo there was still Bagel's own copy, so it follows the profile. Once you replace it,
    // it is yours and stays.
    let photo = || std::fs::read(folder.join("photo.png")).unwrap();
    assert_eq!(photo(), picture(Png, 2));
    std::fs::write(folder.join("photo.png"), picture(Png, 3)).unwrap();
    std::fs::write(&photo_file, picture(Png, 4)).unwrap();
    set_photo(&c, Some(&photo_file)).unwrap();
    export(&c, &job).unwrap();
    assert_eq!(photo(), picture(Png, 3));
    assert!(
        std::fs::read_to_string(&data)
            .unwrap()
            .contains(r"\entry{Chair}")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_spectrum_style_folder_is_copied_without_overwriting() {
    let c = db::open_in_memory().unwrap();
    sample(&c);
    let dir = temp("style");
    let style = dir.join("two-column");
    std::fs::create_dir_all(style.join("figures")).unwrap();
    std::fs::write(style.join("cv.tex"), r"\input{cv-data}").unwrap();
    std::fs::write(style.join("figures/art.pdf"), "art").unwrap();
    let folder = dir.join("out");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("cv.tex"), "already here").unwrap();
    export(
        &c,
        &Export {
            folder: &folder,
            format: Format::Latex,
            style: Some(&style),
            application: None,
            today: today(),
            print: Printing::default(),
        },
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("cv.tex")).unwrap(),
        "already here"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("figures/art.pdf")).unwrap(),
        "art"
    );
    assert!(
        !folder.join("style.tex").exists(),
        "the built-in style is not mixed in"
    );
    let missing = dir.join("gone");
    let again = dir.join("out2");
    assert!(
        export(
            &c,
            &Export {
                folder: &again,
                format: Format::Latex,
                style: Some(&missing),
                application: None,
                today: today(),
                print: Printing::default(),
            }
        )
        .is_err()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_application_typst_export_with_its_cover_letter() {
    let c = db::open_in_memory().unwrap();
    let (president, _) = sample(&c);
    let app = add_application(
        &c,
        &ApplicationInput {
            kind: "scholarship".into(),
            title: "Faculty of Engineering Scholarship 2027".into(),
            recipient: Some("Scholarships Office\n\nFaculty of Engineering\n".into()),
            status: "drafting".into(),
            ..ApplicationInput::default()
        },
    )
    .unwrap();
    include_entry(&c, app, president, true).unwrap();
    let dir = temp("typst");
    let job = Export {
        folder: &dir,
        format: Format::Typst,
        style: None,
        application: Some(app),
        today: today(),
        print: Printing::default(),
    };
    let data = export(&c, &job).unwrap();
    for f in [
        "style.typ",
        "cv.typ",
        "letter.typ",
        "letter-cv.typ",
        "letter-body.typ",
        "cv.json",
    ] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&data).unwrap()).unwrap();
    assert_eq!(v["name_alt"], "陳大文");
    assert_eq!(v["contacts"][0]["url"], "mailto:taiman@example.com");
    let main = v["main"].as_array().unwrap();
    assert_eq!(main.len(), 1);
    let entries = main[0]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "only the ticked record");
    assert_eq!(entries[0]["dates"], "Sep 2026 – Present");
    assert_eq!(entries[0]["roles"][0]["dates"], "Sep 2025 – Aug 2026");
    assert_eq!(v["side"][0]["skills"][0]["rating"], 8);
    assert_eq!(v["side"][1]["skills"][0]["note"], "Mother tongue");
    assert_eq!(v["letter"]["date"], "9 December 2026");
    assert_eq!(v["letter"]["recipient"][1], "Faculty of Engineering");
    assert_eq!(
        v["letter"]["subject"],
        "Application for Faculty of Engineering Scholarship 2027"
    );
    assert_eq!(
        crate::cv::application_folder(&c, app).unwrap(),
        Some(dir.clone())
    );

    // The body is yours after the first export.
    std::fs::write(dir.join("letter-body.typ"), "Dear Professor Lee,").unwrap();
    export(&c, &job).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("letter-body.typ")).unwrap(),
        "Dear Professor Lee,"
    );

    // A LaTeX export for the same application fills the letter macros.
    let tex_dir = dir.join("tex");
    export(
        &c,
        &Export {
            folder: &tex_dir,
            format: Format::Latex,
            ..job
        },
    )
    .unwrap();
    let tex = std::fs::read_to_string(tex_dir.join("cv-data.tex")).unwrap();
    assert!(
        tex.contains(r"\newcommand{\letterrecipient}{Scholarships Office\\Faculty of Engineering}")
    );
    assert!(tex.contains(r"\newcommand{\letterdate}{9 December 2026}"));
    assert!(tex_dir.join("letter-body.tex").is_file());
    std::fs::remove_dir_all(dir).unwrap();
}
