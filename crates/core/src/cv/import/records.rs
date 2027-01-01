//! The records of one section. A job's title, place and dates may stand on one line, or on lines of
//! their own in any order: a run of lines without a mark is read together.

use super::ImportedRecord;
use super::lines::{Line, Mark};
use crate::cv::months::{Span, dated};

/// More lines than these are no title with a place and a town.
const MOST: usize = 3;

/// A line of a section that is no heading of one.
pub(super) struct Item {
    pub line: Line,
    /// A heading below the sections' level: a record starts here.
    pub starts: bool,
}

/// A line without a mark, with the dates taken out.
struct Text {
    title: String,
    dates: Option<Span>,
    starts: bool,
}

impl Text {
    fn only_dates(&self) -> bool {
        self.dates.is_some() && self.title.is_empty()
    }

    /// A sentence, not a title or a place.
    fn prose(&self) -> bool {
        let words = self.title.split_whitespace().count();
        words > 10
            || words > 3 && self.title.ends_with('.')
            || self.title.chars().count() > 90
            || self.title.ends_with('。')
    }
}

enum Part {
    /// Lines without a mark, and whether bullets follow them.
    Run(Vec<Text>, bool),
    Bullet(Line),
}

/// `T | P`, `T⇥P` and `T    P` as `T, P`.
fn tidy(title: &str) -> String {
    let parts = title
        .split(['|', '\t'])
        .flat_map(|p| p.split("  "))
        .map(str::trim);
    parts
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn record(text: &str) -> ImportedRecord {
    let (title, dates) = match dated(text) {
        Some((title, dates)) if !title.is_empty() => (title, Some(dates)),
        _ => (text.to_owned(), None),
    };
    dated_record(&title, dates)
}

fn dated_record(title: &str, dates: Option<Span>) -> ImportedRecord {
    let (starts, ends) = dates.map_or((None, None), |(s, e)| (Some(s), e));
    ImportedRecord {
        title: tidy(title),
        starts,
        ends,
        ..ImportedRecord::default()
    }
}

/// A heading that had nothing under it, as a record.
pub(super) fn from_heading(title: &str) -> ImportedRecord {
    record(title)
}

fn parts(items: Vec<Item>) -> Vec<Part> {
    // Blank lines part the records, unless there is one after every line.
    let text = |i: &Item| i.line.mark == Mark::None && !i.starts;
    let blanks = items
        .windows(2)
        .any(|w| text(&w[0]) && text(&w[1]) && !w[1].line.after_blank);
    let mut out = Vec::new();
    let mut run: Vec<Text> = Vec::new();
    for Item { line, starts } in items {
        if !starts && line.mark != Mark::None {
            if !run.is_empty() {
                out.push(Part::Run(std::mem::take(&mut run), true));
            }
            out.push(Part::Bullet(line));
            continue;
        }
        if !run.is_empty() && (starts || blanks && line.after_blank) {
            out.push(Part::Run(std::mem::take(&mut run), false));
        }
        let (title, dates) = match dated(&line.text) {
            Some((title, dates)) => (title, Some(dates)),
            None => (line.text, None),
        };
        run.push(Text {
            title,
            dates,
            starts,
        });
    }
    if !run.is_empty() {
        out.push(Part::Run(run, false));
    }
    out
}

/// How a job is laid out: its number of lines, and which of them has the dates.
type Shape = (usize, usize);

/// The shape of a run that is one job for certain: one line with dates, and bullets under it.
fn shape(part: &Part) -> Option<Shape> {
    let Part::Run(run, true) = part else {
        return None;
    };
    let mut at = run.iter().enumerate().filter(|(_, t)| t.dates.is_some());
    let (at, _) = at.next().filter(|_| at.next().is_none())?;
    (run.len() > 1 && fits(run)).then_some((run.len(), at))
}

/// Whether the lines can be one record's title, place and dates.
fn fits(lines: &[Text]) -> bool {
    let texts = || lines.iter().filter(|t| !t.title.is_empty());
    (1..=MOST).contains(&texts().count()) && !texts().any(Text::prose)
}

/// Where a run of lines is cut into records; `None` when each line is one of its own.
fn cuts(run: &[Text], bullets: bool, dates_first: bool, shapes: &[Shape]) -> Option<Vec<usize>> {
    let with_dates = run.iter().filter(|t| t.dates.is_some()).count();
    if with_dates == 0 || run.len() < 2 {
        return None;
    }
    if with_dates == 1 && bullets && fits(run) {
        return Some(vec![0]);
    }
    let same = shapes.iter().find(|(len, at)| {
        run.len().is_multiple_of(*len)
            && run
                .iter()
                .enumerate()
                .all(|(i, t)| t.dates.is_some() == (i % len == *at))
    });
    if let Some((len, _)) = same {
        return Some((0..run.len()).step_by(*len).collect());
    }
    // Lines of dates alone each start a record, or each end one.
    if !run.iter().all(|t| t.dates.is_none() || t.only_dates()) {
        return None;
    }
    let mut cuts = vec![0];
    for (i, t) in run.iter().enumerate() {
        let at = if dates_first { i } else { i + 1 };
        if t.only_dates() && at > 0 && at < run.len() {
            cuts.push(at);
        }
    }
    Some(cuts)
}

/// The records being filled.
#[derive(Default)]
struct Filling {
    out: Vec<ImportedRecord>,
    /// The last record came from a bullet with this indent; deeper ones are its lines.
    from_bullet: Option<usize>,
    /// Dates read before their record's title.
    waiting: Option<Span>,
}

impl Filling {
    fn push(&mut self, mut record: ImportedRecord) {
        if let Some(dates) = self.waiting.take() {
            if record.starts.is_none() {
                (record.starts, record.ends) = (Some(dates.0), dates.1);
            } else {
                self.keep(dates);
            }
        }
        self.out.push(record);
        self.from_bullet = None;
    }

    /// Dates on a line of their own.
    fn dates(&mut self, dates: Span, first: bool) {
        if let Some(before) = self.waiting.take() {
            self.keep(before);
        }
        match self.out.last_mut() {
            Some(last) if !first && last.starts.is_none() => {
                (last.starts, last.ends) = (Some(dates.0), dates.1);
            }
            _ => self.waiting = Some(dates),
        }
    }

    /// Dates that are nobody's stay as a line of the record above: they are no record.
    fn keep(&mut self, (starts, ends): Span) {
        let text = ends.map_or_else(|| starts.clone(), |e| format!("{starts} – {e}"));
        match self.out.last_mut() {
            Some(last) => last.lines.push(text),
            None => self.out.push(dated_record(&text, None)),
        }
    }

    /// Lines that are one record.
    fn joined(&mut self, lines: Vec<Text>) {
        let mut titles: Vec<String> = Vec::new();
        let mut dates = None;
        for t in lines {
            dates = dates.or(t.dates);
            titles.push(tidy(&t.title));
        }
        titles.retain(|t| !t.is_empty());
        self.push(dated_record(&titles.join(", "), dates));
    }

    /// A record that starts with a heading: what is under it is its place, its dates or its text.
    fn headed(&mut self, lines: Vec<Text>) {
        let (short, long): (Vec<_>, Vec<_>) = lines
            .into_iter()
            .enumerate()
            .partition(|(i, t)| *i == 0 || t.dates.is_some() || *i < MOST && !t.prose());
        self.joined(short.into_iter().map(|(_, t)| t).collect());
        if let Some(last) = self.out.last_mut() {
            last.lines.extend(long.into_iter().map(|(_, t)| t.title));
        }
    }

    fn single(&mut self, t: Text, dates_first: bool) {
        match t.dates {
            Some(dates) if t.title.is_empty() => self.dates(dates, dates_first),
            dates => self.push(dated_record(&t.title, dates)),
        }
    }

    fn bullet(&mut self, line: Line, read: impl Fn(&str) -> ImportedRecord) {
        let own = self.from_bullet.is_some_and(|indent| line.indent <= indent);
        match self.out.last_mut() {
            Some(last) if !own => last.lines.push(line.text),
            // bullets with no titled record above them are records of their own
            _ => {
                self.push(read(&line.text));
                self.from_bullet = Some(line.indent);
            }
        }
    }
}

/// A section's lines as records.
pub(super) fn read(items: Vec<Item>) -> Vec<ImportedRecord> {
    let mut parts = parts(items);
    let mut shapes: Vec<Shape> = parts.iter().filter_map(shape).collect();
    // Where a job has all on one line, an undated line above another job is not its title.
    let one_line = parts
        .iter()
        .filter(|p| matches!(p, Part::Run(run, true) if matches!(run.as_slice(), [t] if t.dates.is_some() && !t.only_dates())))
        .count();
    let one_line = one_line > 0 && one_line >= shapes.len();
    if one_line {
        shapes.clear();
    }
    let dates_first = matches!(parts.first(), Some(Part::Run(run, _)) if run[0].only_dates());
    let mut filling = Filling::default();
    for part in parts.drain(..) {
        let (mut run, bullets) = match part {
            Part::Bullet(line) => {
                filling.bullet(line, record);
                continue;
            }
            Part::Run(run, bullets) => (run, bullets),
        };
        if run[0].starts && run.iter().filter(|t| t.dates.is_some()).count() <= 1 {
            filling.headed(run);
            continue;
        }
        let cuts = cuts(&run, bullets && !one_line, dates_first, &shapes).unwrap_or_default();
        let mut records: Vec<Vec<Text>> = Vec::new();
        for at in cuts.into_iter().rev() {
            records.push(run.split_off(at));
        }
        records.reverse();
        // without cuts, every line is still in the run
        for t in run {
            filling.single(t, dates_first);
        }
        for lines in records {
            if fits(&lines) && lines.iter().any(|t| t.dates.is_some()) {
                filling.joined(lines);
            } else {
                for t in lines {
                    filling.single(t, dates_first);
                }
            }
        }
    }
    if let Some(dates) = filling.waiting.take() {
        filling.keep(dates);
    }
    filling.out
}

/// "Python, Excel, Word" is three skills. A line with a note or a longer part is one.
fn several(line: &str) -> Vec<&str> {
    let parts: Vec<&str> = line.split([',', '、', '|', ';']).map(str::trim).collect();
    let short = |p: &&str| !p.is_empty() && p.split_whitespace().count() <= 3;
    if parts.len() > 2 && parts.iter().all(short) && !line.contains([':', '：', '(', '（']) {
        parts
    } else {
        vec![line]
    }
}

/// The lines under a skills heading: each is one skill, with its dates still in it.
pub(super) fn skills(items: Vec<Item>) -> Vec<ImportedRecord> {
    let plain = |text: &str| ImportedRecord {
        title: text.to_owned(),
        ..ImportedRecord::default()
    };
    let mut filling = Filling::default();
    for Item { line, starts } in items {
        if starts || line.mark == Mark::None {
            for skill in several(&line.text) {
                filling.push(plain(skill));
            }
        } else {
            filling.bullet(line, plain);
        }
    }
    filling.out
}
