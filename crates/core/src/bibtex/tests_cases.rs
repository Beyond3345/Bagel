//! `bib-cases.json`: the table of cases for every program that writes to the same `.bib`.

use serde_json::Value;

use super::*;

#[test]
fn the_table_of_cases_holds() {
    let table: Value = serde_json::from_str(include_str!("bib-cases.json")).unwrap();
    let text = |v: &Value, of: &str| v[of].as_str().unwrap().to_owned();
    let one = |s: &str| identity(&parse(s)[0]);
    let mut bad = Vec::new();
    for p in table["pairs"].as_array().unwrap() {
        let (a, b) = (one(&text(p, "one")), one(&text(p, "other")));
        let want = p["same"].as_bool().unwrap();
        if same_work(&a, &b) != want || same_work(&b, &a) != want {
            bad.push(format!("{}: should be {want}", text(p, "why")));
        }
    }
    for r in table["reads"].as_array().unwrap() {
        let (field, value) = (text(r, "field"), text(r, "value"));
        let id = one(&format!("@article{{k, title={{T}}, {field}={{{value}}}}}"));
        let got = if field == "doi" {
            id.doi
        } else {
            id.first_author
        };
        if got != text(r, "reads_as") {
            bad.push(format!("{value}: {got}, not {}", r["reads_as"]));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
