//! Everything at random, on three computers that each have their own copy of the sync folder: the
//! sync drive brings files late and in any order.

use std::path::{Path, PathBuf};

use super::tests::dump;
use super::tests_folder::{count, folder};
use super::tests_rows::{bands_of, quiz};
use super::*;
use crate::courses::{self, CourseInput, TermInput};
use crate::{db, grades, study};

/// The files under `dir`, by their path in it.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = PathBuf::from(e.file_name());
        if e.path().is_dir() {
            out.extend(files(&e.path()).into_iter().map(|f| name.join(f)));
        } else {
            out.push(name);
        }
    }
    out.sort();
    out
}

/// The three computers, their copies of the sync folder, and who has had which device id.
struct Desks {
    all: [Connection; 3],
    dirs: [PathBuf; 3],
    ids: Vec<(String, usize)>,
}

impl Desks {
    /// Brings every copy up to date with the computer that writes a file, for the files `now`
    /// picks.
    fn deliver(&mut self, mut now: impl FnMut() -> bool) {
        for (i, c) in self.all.iter().enumerate() {
            self.ids.extend(this_device(c).unwrap().map(|id| (id, i)));
        }
        let mut names: Vec<PathBuf> = self.dirs.iter().flat_map(|d| files(d)).collect();
        names.sort();
        names.dedup();
        for name in names {
            let text = name.to_str().unwrap();
            let shared = text.ends_with(".removed") || text.ends_with("bagel-sync.json");
            let owner = if shared {
                (0..3).find(|i| self.dirs[*i].join(&name).exists())
            } else {
                let by = self.ids.iter().find(|(id, _)| text.contains(id.as_str()));
                by.map(|b| b.1)
            };
            let Some(owner) = owner else { continue };
            let data = std::fs::read(self.dirs[owner].join(&name)).ok();
            for to in (0..3).filter(|i| *i != owner) {
                let to = self.dirs[to].join(&name);
                if std::fs::read(&to).ok() == data || !now() {
                    continue;
                }
                match &data {
                    Some(data) => {
                        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                        std::fs::write(&to, data).unwrap();
                    }
                    None => std::fs::remove_file(&to).unwrap(),
                }
            }
        }
    }
}

/// One change at random, made the way the app makes it.
fn edit(c: &Connection, what: usize, mut pick: impl FnMut(u64) -> usize) {
    let which = i64::try_from(pick(1000)).unwrap();
    let one = |table: &str| -> Option<i64> {
        let sql = format!(
            "SELECT id FROM {table} ORDER BY id LIMIT 1 OFFSET ?1 % (SELECT count(*) FROM {table})"
        );
        c.query_row(&sql, [which], |r| r.get(0)).ok()
    };
    // a refusal (a name taken, a parent in use) is a normal answer here
    match what {
        0 => {
            let _ = courses::add_term(c, "Year 1", &format!("T{}", pick(4)), None, None);
        }
        1 | 2 => {
            let input = CourseInput {
                code: format!("AA{}", pick(4)),
                name: "Sample".into(),
                credits: 3.0,
                ..Default::default()
            };
            let _ = one("terms").map(|t| courses::add_course(c, t, &input));
        }
        3 | 4 => {
            if let Some(id) = one("courses") {
                quiz(c, id);
            }
        }
        5 => {
            let _ = one("courses").map(|id| courses::remove_course(c, id, true));
        }
        6 => {
            let _ = one("terms").map(|id| courses::remove_term(c, id));
        }
        7 => {
            let to = i64::try_from(pick(100)).unwrap();
            let _ = c.execute("UPDATE courses SET target = ?1, credits = 4", [to]);
        }
        8 => {
            if let Some((id, ..)) = removed(c).unwrap().first() {
                let _ = restore(c, *id);
            }
        }
        9 => {
            let _ = one("assessments").map(|id| courses::remove_assessment(c, id));
        }
        10 => {
            let scales = [grades::Scale::Four, grades::Scale::FourThree];
            study::set_scale(c, scales[pick(2)]).unwrap();
        }
        // names taken from the same few, "(2)" included, so clashes meet renames
        11 => {
            let name = ["T0", "T0 (2)", "T1", "T1 (2)"][pick(4)];
            let id = one("terms");
            let _ = c.execute("UPDATE terms SET name = ?1 WHERE id = ?2", (name, id));
        }
        12 => {
            let code = ["AA0", "AA0 (2)", "AA1", "AA1 (2)"][pick(4)];
            let id = one("courses");
            let _ = c.execute("UPDATE courses SET code = ?1 WHERE id = ?2", (code, id));
        }
        13 => {
            let title = ["S0", "S0 (2)", "S1", "S1 (2)"][pick(4)];
            let _ = match one("cv_sections").filter(|_| pick(2) == 0) {
                Some(id) => crate::cv::update_section(c, id, title, false),
                None => crate::cv::add_section(c, title, "entries", false).map(drop),
            };
        }
        14 => {
            let person = one("people").filter(|_| pick(2) == 0).unwrap_or_else(|| {
                let id = db::new_id();
                let sql = "INSERT INTO people (id, name) VALUES (?1, 'Dr Sample')";
                c.execute(sql, [id]).unwrap();
                id
            });
            let sql = "UPDATE courses SET lecturer_id = ?1 WHERE id = ?2";
            c.execute(sql, (person, one("courses"))).unwrap();
        }
        15 => {
            let _ = c.execute("DELETE FROM people WHERE id = ?1", [one("people")]);
        }
        16 => {
            if let (Some(id), Some(t)) = (one("courses"), one("terms")) {
                let _ = crate::files::move_course(c, id, t);
            }
        }
        17 => {
            if let (Some(id), Some(s)) = (one("cv_entries"), one("cv_sections")) {
                let _ = crate::cv::move_entry(c, id, s);
            }
        }
        18 => {
            let _ = one("cv_sections").map(|id| crate::cv::remove_section(c, id));
        }
        19 => {
            let sql = "INSERT INTO cv_entries (id, section_id, title) VALUES (?1, ?2, 'Role')";
            let _ = one("cv_sections").map(|s| c.execute(sql, [db::new_id(), s]));
        }
        _ => {}
    }
}

/// Three computers doing everything in every order. Once they stop, a few rounds must leave them
/// the same.
#[test]
fn any_order_of_edits_and_rounds_ends_the_same() {
    for seed in 1..=3 {
        any_order(seed, false);
        any_order(seed, true);
    }
}

/// `leaves`: one is removed halfway and joins again later.
fn any_order(seed: u64, leaves: bool) {
    let dir = folder(&format!("any-{seed}-{leaves}"));
    let dirs = ["0", "1", "2"].map(|n| dir.join(n));
    for d in &dirs {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut pick = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        usize::try_from(x % n).unwrap()
    };
    let mut desks = Desks {
        all: [(); 3].map(|()| db::open_in_memory().unwrap()),
        dirs,
        ids: Vec::new(),
    };
    let term = TermInput {
        year: "Year 1".into(),
        name: "Term 1".into(),
        ..Default::default()
    };
    study::first_run(&desks.all[0], grades::Scale::FourThree, &[term]).unwrap();
    let code = turn_on(&desks.all[0], &desks.dirs[0], "0").unwrap();
    add_device(&desks.all[0]).unwrap();
    desks.deliver(|| true);
    join(&desks.all[1], &desks.dirs[1], &code, "1").unwrap();
    let mut n = 2;
    for step in 0..150 {
        if step == 60 {
            add_device(&desks.all[1]).unwrap();
        }
        if step == 90 {
            desks.deliver(|| true);
            join(&desks.all[2], &desks.dirs[2], &code, "2").unwrap();
            n = 3;
        }
        if leaves && step == 100 {
            desks.deliver(|| true);
            let id = this_device(&desks.all[0]).unwrap().unwrap();
            remove_device(&desks.all[1], &id).unwrap();
        }
        let c = &desks.all[pick(n)];
        match pick(24) {
            what @ 0..20 => edit(c, what, &mut pick),
            20 | 21 => desks.deliver(|| pick(3) > 0),
            _ => {
                let r = run(c);
                assert!(r.is_ok() || stopped(c).unwrap().is_some(), "{r:?}");
            }
        }
    }
    if leaves {
        desks.deliver(|| true);
        assert!(run(&desks.all[0]).is_err());
        add_device(&desks.all[1]).unwrap();
        desks.deliver(|| true);
        join(&desks.all[0], &desks.dirs[0], &code, "0").unwrap();
    }
    for _ in 0..8 {
        for i in 0..3 {
            desks.deliver(|| true);
            let r = run(&desks.all[i]).unwrap();
            assert!(r.lost.is_empty() && r.late.is_empty(), "{r:?}");
        }
    }
    assert_eq!(dump(&desks.all[0]), dump(&desks.all[1]), "seed {seed}");
    assert_eq!(dump(&desks.all[0]), dump(&desks.all[2]), "seed {seed}");
    let scale = study::scale(&desks.all[0]).unwrap().unwrap();
    assert_eq!(
        bands_of(&desks.all[0]),
        format!("{:?}", scale.preset_bands())
    );
    for c in &desks.all {
        assert_eq!(count(c, "SELECT count(*) FROM sync_pending"), 0);
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
