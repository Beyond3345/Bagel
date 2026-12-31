//! A random student: entries added, corrected, broken and moved between `.bib` files, items edited
//! and deleted, two computers. After each step the card must say what the files say, and nothing
//! that was typed may be lost. A failure prints the shortest list of steps that still fails.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::tests::{setup, temp};
use super::*;
use crate::{db, sync};

type Outcome = std::result::Result<(), String>;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// `next % n`, for picking.
fn of(r: u64, n: usize) -> usize {
    usize::try_from(r >> 16 & 0xffff).unwrap() % n
}

const TITLES: [&str; 6] = [
    "Structural analysis of trusses",
    "Soil mechanics in practice",
    "Hydraulics for engineers",
    "Concrete technology handbook",
    "Bridge aerodynamics",
    "钢筋混凝土结构设计原理",
];
const WHO: [&str; 6] = [
    "Hill, R", "Crane, F", "Chad, A", "Nev, A", "Sim, E", "王, 伟",
];

/// An entry as the student wrote it. Which work it is stands in `annote`, which Bagel ignores.
#[derive(Clone, Debug)]
struct Entry {
    work: usize,
    key: String,
    /// A typing mistake in the title, another year, a DOI, more fields.
    bits: u64,
    broken: bool,
}

impl Entry {
    fn title(&self) -> String {
        if self.bits & 1 > 0 {
            TITLES[self.work].replacen('e', "ee", 1)
        } else {
            TITLES[self.work].into()
        }
    }

    fn text(&self) -> String {
        let w = self.work;
        let year = 2000 + w + usize::from(self.bits & 2 > 0);
        let mut s = format!(
            "@book{{{}, title={{{}}}, author={{{}}}, year={{{year}}}, annote={{W{w}}}",
            self.key,
            self.title(),
            WHO[w]
        );
        if self.bits & 4 > 0 {
            write!(s, ", doi={{10.1000/w{w}}}").unwrap();
        }
        if self.bits & 8 > 0 {
            s += ", publisher={Example Press}, keywords={bibword}";
        }
        s + if self.broken { "\n\n" } else { "}\n\n" }
    }
}

fn work_of(entry: Option<&str>) -> Option<usize> {
    let e = bibtex::parse(entry?).into_iter().next()?;
    e.get("annote").strip_prefix('W')?.parse().ok()
}

type Step = [u64; 3];

struct World {
    dbs: Vec<Connection>,
    works: [i64; 2],
    dir: PathBuf,
    /// Each project's files and what is in them. The document loads both.
    files: [[Vec<Entry>; 2]; 2],
    clock: u64,
    notes: Vec<String>,
    log: Vec<String>,
}

const IDS: [&str; 2] = ["aaaa", "bbbb"];

impl World {
    fn new(computers: usize, tag: &str) -> Self {
        let dbs: Vec<_> = (0..computers)
            .map(|_| db::open_in_memory().unwrap())
            .collect();
        for c in &dbs {
            sync::install(c).unwrap();
        }
        let (_, a, _, b) = setup(&dbs[0]);
        let mut w = Self {
            dbs,
            works: [a, b],
            dir: temp(&format!("model-{tag}")),
            files: Default::default(),
            clock: 1_700_000_000,
            notes: Vec::new(),
            log: Vec::new(),
        };
        for p in 0..2 {
            std::fs::create_dir_all(w.dir.join(format!("p{p}"))).unwrap();
            w.save(p, 0);
            w.save(p, 1);
        }
        w.exchange();
        w
    }

    fn path(&self, p: usize, f: usize) -> PathBuf {
        let name = ["references.bib", "thesis.bib"][f];
        self.dir.join(format!("p{p}")).join(name)
    }

    fn save(&mut self, p: usize, f: usize) {
        // a broken entry takes the next one with it: last
        self.files[p][f].sort_by_key(|e| e.broken);
        let text: String = self.files[p][f].iter().map(Entry::text).collect();
        self.write(p, f, &text);
    }

    fn write(&mut self, p: usize, f: usize, text: &str) {
        self.clock += 10;
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(self.clock);
        std::fs::write(self.path(p, f), text).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(self.path(p, f))
            .unwrap();
        file.set_modified(at).unwrap();
    }

    fn exchange(&mut self) {
        if self.dbs.len() < 2 {
            return;
        }
        for _ in 0..2 {
            self.clock += 1;
            // as in a round: each notes its own changes before it reads the other's
            let ops: Vec<_> = (0..2)
                .map(|c| sync::flush(&self.dbs[c], IDS[c], self.clock * 1_000).unwrap())
                .collect();
            for c in 0..2 {
                sync::apply(&self.dbs[c], &ops[1 - c], IDS[c]).unwrap();
            }
        }
    }

    /// Opens the assessment on a computer and compares its card with the files.
    fn open(&mut self, c: usize, p: usize, again: bool) -> Outcome {
        let work = self.works[p];
        if again {
            forget_bib_reads(&self.dbs[c], work).unwrap();
        }
        let bibs = [self.path(p, 0), self.path(p, 1)];
        let read = sync_project_bibs(&self.dbs[c], work, &bibs).map_err(|e| e.to_string())?;
        self.log.push(format!("  open c{c} p{p}: {read:?}"));
        if read.changed || self.dbs.len() == 1 {
            self.card_is_the_files(c, p)?;
        }
        Ok(())
    }

    fn card_is_the_files(&self, c: usize, p: usize) -> Outcome {
        let refs = assessment_references(&self.dbs[c], self.works[p]).unwrap();
        let entries = || self.files[p].iter().flatten();
        let mut want: Vec<usize> = entries().filter(|e| !e.broken).map(|e| e.work).collect();
        want.sort_unstable();
        want.dedup();
        let mut got = Vec::new();
        for (it, u) in refs.iter().filter(|(_, u)| u.in_bib) {
            let Some(w) = work_of(u.entry.as_deref().or(it.bibtex.as_deref())) else {
                return Err(format!("card: {:?} has no entry", it.title));
            };
            // a broken entry's stays as it was
            if !want.contains(&w) && entries().any(|e| e.broken) {
                continue;
            }
            got.push(w);
            if !entries().any(|e| e.work == w && (e.broken || e.title() == it.title)) {
                return Err(format!("title: the card says {:?}", it.title));
            }
        }
        got.sort_unstable();
        // written with another title or year in each file it may be two works, and both are listed
        got.dedup_by(|a, b| {
            let mut written = entries().filter(|e| e.work == *a).map(|e| e.bits & 3);
            let first = written.next();
            a == b && written.any(|x| Some(x) != first)
        });
        if got != want {
            return Err(format!("card: the files have {want:?}, the card {got:?}"));
        }
        Ok(())
    }

    /// What holds at any time.
    fn check(&self, c: usize) -> Outcome {
        let all = items(&self.dbs[c]).unwrap();
        for i in &all {
            if let (Some(n), Some(w)) = (&i.notes, work_of(i.bibtex.as_deref()))
                && !n.contains(&format!("note W{w} "))
            {
                return Err(format!("notes: {n:?} on W{w}"));
            }
            let hits = matching(&self.dbs[c], &i.title).unwrap();
            if !hits.is_some_and(|h| h.contains(&i.id)) {
                return Err(format!("search: {:?} not found", i.title));
            }
        }
        let has = |i: &Item, n: &str| i.notes.as_ref().is_some_and(|x| x.contains(n));
        let lost = |n: &&String| self.dbs.len() == 1 && !all.iter().any(|i| has(i, n));
        match self.notes.iter().find(lost) {
            Some(n) => Err(format!("notes: {n:?} is lost")),
            None => Ok(()),
        }
    }

    #[allow(clippy::many_single_char_names)] // computer, project, file: as the log says them
    fn step(&mut self, [op, a, b]: Step) -> Outcome {
        let (c, p, f) = (of(a >> 16, self.dbs.len()), of(b, 2), of(b >> 16, 2));
        let n = self.files[p][f].len();
        let own = |c: &Connection| -> Vec<Item> {
            let mut all = items(c).unwrap();
            all.retain(|i| i.bibtex.is_some());
            all
        };
        match op % 16 {
            0..=2 => {
                let e = Entry {
                    work: of(a, 6),
                    key: format!("k{}", of(a, 6)),
                    bits: b & 15,
                    broken: false,
                };
                if self.files[p][f].iter().any(|x| x.work == e.work) {
                    return Ok(());
                }
                self.log.push(format!("add p{p} f{f} {}", e.text().trim()));
                self.files[p][f].push(e);
                self.save(p, f);
            }
            3 | 4 if n > 0 => {
                let e = &mut self.files[p][f][of(a, n)];
                e.bits ^= 1 << (b & 3);
                self.log.push(format!("edit p{p} f{f} {}", e.text().trim()));
                self.save(p, f);
            }
            5 if n > 0 => {
                let e = self.files[p][f].remove(of(a, n));
                self.log.push(format!("delete p{p} f{f} {}", e.key));
                self.save(p, f);
            }
            6 if n > 0 => {
                let e = &mut self.files[p][f][of(a, n)];
                e.key = format!("n{}{}", e.work, b & 1);
                self.log.push(format!("new key p{p} f{f} {}", e.key));
                self.save(p, f);
            }
            7 if n > 0 && self.files[p][f].iter().filter(|e| e.broken).count() == 0 => {
                self.files[p][f][of(a, n)].broken = true;
                self.log.push(format!("break p{p} f{f}"));
                self.save(p, f);
            }
            8 => {
                self.files[p]
                    .iter_mut()
                    .flatten()
                    .for_each(|e| e.broken = false);
                self.log.push(format!("mend p{p}"));
                self.save(p, 0);
                self.save(p, 1);
            }
            9..=11 => self.open(c, p, op % 16 == 11)?,
            12 => {
                let all = own(&self.dbs[c]);
                if all.is_empty() || self.files[p].iter().flatten().any(|e| e.broken) {
                    return Ok(());
                }
                let it = &all[of(a, all.len())];
                self.open(c, p, false)?;
                self.add_from_library(c, p, it.id)?;
            }
            13 | 14 => {
                let all = own(&self.dbs[c]);
                let Some(it) = (!all.is_empty()).then(|| &all[of(a, all.len())]) else {
                    return Ok(());
                };
                let w = work_of(it.bibtex.as_deref()).unwrap();
                let was = it.notes.clone().unwrap_or_default();
                let new = format!("note W{w} {}", self.log.len());
                set_notes(&self.dbs[c], it.id, &was, &new).unwrap();
                self.notes.retain(|x| *x != was);
                self.log.push(format!("c{c} {new}"));
                self.notes.push(new);
            }
            15 => {
                self.log.push("exchange".into());
                self.exchange();
            }
            _ => {}
        }
        (0..self.dbs.len()).try_for_each(|c| self.check(c))
    }

    fn add_from_library(&mut self, c: usize, p: usize, id: i64) -> Outcome {
        let path = self.path(p, 0);
        let before = std::fs::read_to_string(&path).unwrap();
        let r = add_reference_to_project(&self.dbs[c], id, self.works[p], &path);
        let after = std::fs::read_to_string(&path).unwrap();
        self.log.push(format!("add from Library c{c} p{p}: {r:?}"));
        if !after.starts_with(&before) {
            return Err("append: the file was changed".into());
        }
        if after != before {
            let e = bibtex::parse(&after).pop().unwrap();
            let work = work_of(Some(&e.raw)).unwrap();
            let bit = |on: bool, bit: u64| if on { bit } else { 0 };
            self.files[p][0].push(Entry {
                work,
                bits: bit(e.get("title") != TITLES[work], 1)
                    | bit(e.get("year") != (2000 + work).to_string(), 2)
                    | bit(!e.get("doi").is_empty(), 4)
                    | bit(!e.get("publisher").is_empty(), 8),
                key: e.key,
                broken: false,
            });
            self.write(p, 0, &after);
        }
        self.open(c, p, false)
    }

    /// Everything mended and read everywhere: the computers agree, and reading again writes nothing.
    fn end(&mut self) -> Outcome {
        for p in 0..2_u64 {
            self.step([8, 0, p << 16])?;
        }
        for _ in 0..3 {
            for c in 0..self.dbs.len() {
                self.open(c, 0, true)?;
                self.open(c, 1, true)?;
                self.exchange();
            }
        }
        let dump = |c: &Connection| -> Vec<String> {
            let sql = "SELECT id || title || coalesce(notes, '') || coalesce(bibtex, '') FROM library_items
                       UNION ALL SELECT id || item_id || cite_key || bib_file || in_bib FROM library_uses ORDER BY 1";
            let mut st = c.prepare(sql).unwrap();
            let all = st.query_map([], |r| r.get(0)).unwrap();
            all.map(|r| r.unwrap()).collect()
        };
        let last = self.dbs.len() - 1;
        let (x, y) = (dump(&self.dbs[0]), dump(&self.dbs[last]));
        if x != y {
            return Err(format!("differ:\n{}\n--\n{}", x.join("\n"), y.join("\n")));
        }
        for c in 0..=last {
            self.card_is_the_files(c, 0)?;
            self.card_is_the_files(c, 1)?;
            sync::flush(&self.dbs[c], IDS[c], self.clock * 1_000 + 500).unwrap();
            self.open(c, 0, true)?;
            self.open(c, 1, true)?;
            let sql = "SELECT count(*) FROM sync_dirty";
            let n: i64 = self.dbs[c].query_row(sql, [], |r| r.get(0)).unwrap();
            if n > 0 {
                return Err(format!("writes: reading again sends {n} changes"));
            }
        }
        Ok(())
    }
}

fn run(computers: usize, steps: &[Step], tag: &str) -> std::result::Result<(), (String, String)> {
    let mut w = World::new(computers, tag);
    let r = steps.iter().try_for_each(|s| w.step(*s));
    let r = r.and_then(|()| w.end());
    let _ = std::fs::remove_dir_all(&w.dir);
    r.map_err(|e| (e, w.log.join("\n")))
}

fn explore(computers: usize) {
    let seeds = std::env::var("BAGEL_SEEDS").ok();
    let seeds = seeds.and_then(|s| s.parse().ok()).unwrap_or(50_u64);
    let tag = format!("{computers}");
    let class = |e: &str| e.split(':').next().unwrap_or_default().to_owned();
    for seed in 1..=seeds {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut steps: Vec<Step> = (0..30)
            .map(|_| [r.next() >> 20 & 0xff, r.next(), r.next()])
            .collect();
        let Err((e, _)) = run(computers, &steps, &tag) else {
            continue;
        };
        let mut i = 0;
        while i < steps.len() {
            let mut fewer = steps.clone();
            fewer.remove(i);
            if run(computers, &fewer, &tag).is_err_and(|(x, _)| class(&x) == class(&e)) {
                steps = fewer;
            } else {
                i += 1;
            }
        }
        let (e, log) = run(computers, &steps, &tag).unwrap_err();
        panic!("seed {seed}: {e}\n{log}");
    }
}

#[test]
fn a_random_student_on_one_computer() {
    explore(1);
}

#[test]
fn a_random_student_on_two_computers() {
    explore(2);
}
