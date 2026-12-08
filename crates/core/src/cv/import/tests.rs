use super::*;
use crate::cv::{entries, sections};
use crate::db;

fn rec(title: &str, lines: &[&str]) -> ImportedRecord {
    ImportedRecord {
        title: title.into(),
        lines: lines.iter().map(|l| (*l).to_owned()).collect(),
    }
}

#[test]
fn markdown_and_plain_text() {
    let md = "Chan Tai Man\n\n# Experience\n\n## President, Civil Engineering Society\n\
              - Ran the bridge competition.\n* Booked six talks.\n\nTutor\n1. Taught maths.\n\n\
              Projects\n--------\n• Truss solver\n";
    // Every heading level becomes a section; bullets with no titled record above
    // them are records of their own.
    assert_eq!(
        parse_text(md),
        [
            Imported {
                title: "Imported".into(),
                records: vec![rec("Chan Tai Man", &[])],
            },
            Imported {
                title: "President, Civil Engineering Society".into(),
                records: vec![
                    rec("Ran the bridge competition.", &[]),
                    rec("Booked six talks.", &[]),
                    rec("Tutor", &["Taught maths."]),
                ],
            },
            Imported {
                title: "Projects".into(),
                records: vec![rec("Truss solver", &[])],
            },
        ]
    );

    let txt =
        "EDUCATION\nBEng Civil Engineering\n- Year 2\n\nLANGUAGES\n·Cantonese\n·English\n\n=====\n";
    let parsed = parse_text(txt);
    assert_eq!(parsed[0].title, "EDUCATION");
    assert_eq!(
        parsed[0].records,
        [rec("BEng Civil Engineering", &["Year 2"])]
    );
    assert_eq!(
        parsed[1].records,
        [rec("Cantonese", &[]), rec("English", &[])]
    );
    assert_eq!(
        parse_text("土木工程學會\n- 主席"),
        [Imported {
            title: "Imported".into(),
            records: vec![rec("土木工程學會", &["主席"])],
        }]
    );
}

#[test]
fn imported_sections_and_records_are_added() {
    let c = db::open_in_memory().unwrap();
    let exp = crate::cv::add_section(&c, "Experience", "entries", false).unwrap();
    crate::cv::add_section(&c, "Skills", "skills", true).unwrap();
    let parsed = parse_text(
        "# experience\nTutor\n- Taught maths.\n# Skills\nAutoCAD\n# Awards\nDean's list",
    );
    let report = add_imported(&c, &parsed).unwrap();
    assert_eq!(
        report,
        ImportReport {
            sections: 1,
            records: 3
        }
    );
    let tutor = &entries(&c, exp).unwrap()[0];
    assert_eq!((tutor.title.as_str(), tutor.bullets.len()), ("Tutor", 1));
    let titles: Vec<String> = sections(&c).unwrap().into_iter().map(|s| s.title).collect();
    assert_eq!(
        titles,
        ["Experience", "Skills", "Skills (imported)", "Awards"]
    );
}

/// A minimal zip: `[Content_Types].xml` stored, `word/document.xml` deflated.
fn docx(document: &str) -> Vec<u8> {
    let files: [(&str, u16, Vec<u8>); 2] = [
        ("[Content_Types].xml", 0, b"<Types/>".to_vec()),
        (
            "word/document.xml",
            8,
            miniz_oxide::deflate::compress_to_vec(document.as_bytes(), 6),
        ),
    ];
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, method, data) in &files {
        let offset = u32::try_from(out.len()).unwrap();
        let size = u32::try_from(data.len()).unwrap();
        let name_len = u16::try_from(name.len()).unwrap();
        out.extend(0x0403_4b50_u32.to_le_bytes());
        out.extend([20, 0, 0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0; 8]); // time, date, crc
        out.extend(size.to_le_bytes());
        out.extend(size.to_le_bytes()); // the reader uses only the compressed size
        out.extend(name_len.to_le_bytes());
        out.extend([0, 0]);
        out.extend(name.as_bytes());
        out.extend(data);
        central.extend(0x0201_4b50_u32.to_le_bytes());
        central.extend([20, 0, 20, 0, 0, 0]);
        central.extend(method.to_le_bytes());
        central.extend([0; 8]);
        central.extend(size.to_le_bytes());
        central.extend(size.to_le_bytes());
        central.extend(name_len.to_le_bytes());
        central.extend([0; 12]); // extra, comment, disk, attributes
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let at = u32::try_from(out.len()).unwrap();
    let len = u32::try_from(central.len()).unwrap();
    out.extend(central);
    out.extend(0x0605_4b50_u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend(2u16.to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[test]
fn word_documents() {
    let xml = r#"<?xml version="1.0"?><w:document><w:body>
      <w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Chan Tai Man</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Experience</w:t></w:r></w:p>
      <w:p><w:r><w:t xml:space="preserve">President, </w:t></w:r><w:r><w:t>R&amp;D Society</w:t></w:r></w:p>
      <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Ran the &lt;bridge&gt; contest &#x2013; 14 teams.</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>主持</w:t><w:tab/><w:t>會議</w:t></w:r></w:p>
      <w:p/><w:p><w:r><w:t></w:t></w:r></w:p>
    </w:body></w:document>"#;
    let dir = std::env::temp_dir().join(format!("bagel-import-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("CV.docx");
    std::fs::write(&file, docx(xml)).unwrap();
    let parsed = parse_file(&file).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].records, [rec("Chan Tai Man", &[])]);
    assert_eq!(parsed[1].title, "Experience");
    assert_eq!(
        parsed[1].records,
        [rec(
            "President, R&D Society",
            &["Ran the <bridge> contest – 14 teams.", "主持\t會議"]
        )]
    );

    std::fs::write(&file, b"not a zip").unwrap();
    assert!(parse_file(&file).is_err());
    let md = dir.join("cv.MD");
    std::fs::write(&md, "# Awards\nDean's list").unwrap();
    assert_eq!(parse_file(&md).unwrap()[0].title, "Awards");
    assert!(parse_file(&dir.join("cv.pdf")).is_err());
    assert!(parse_file(&dir.join("missing.txt")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
