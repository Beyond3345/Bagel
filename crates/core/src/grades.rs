//! Grade maths: where a course stands, the weight check, and term and cumulative GPA.

use crate::{Error, Result};

mod finals;
pub use finals::*;

/// One assessment as the maths sees it. `score` is `None` until marked ("not yet", never 0).
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub weight: f64,
    pub score: Option<f64>,
    pub max_score: f64,
    /// Adds to the marks, and is no part of the 100%.
    pub bonus: bool,
}

#[derive(Debug, PartialEq)]
pub struct Standing {
    /// Average of marked work, in percent. `None` while nothing is marked.
    pub so_far: Option<f64>,
    /// Marks secured out of 100: the sum of score / max × weight, bonus included.
    pub banked: f64,
    /// Weight not yet marked, in percent.
    pub remaining: f64,
    /// Percent needed on the remaining weight to reach the target. `None` without a target or
    /// with nothing left to mark.
    pub needed: Option<f64>,
}

/// What a target asks of the work still to be marked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need {
    /// The marks already secured reach it.
    Reached,
    Percent(f64),
    /// Full marks on the rest would not reach it.
    OutOfReach,
}

impl Standing {
    pub fn need(&self) -> Option<Need> {
        self.needed.map(Need::of)
    }
}

impl Need {
    fn of(percent: f64) -> Self {
        if percent <= EDGE {
            Self::Reached
        } else if percent > 100.0 + EDGE {
            Self::OutOfReach
        } else {
            Self::Percent(percent)
        }
    }
}

/// What each grade asks of the work still to be marked, from the highest down to the first one
/// already reached. A failing grade, worth no points, is nothing to aim for. Empty with nothing left
/// to mark, or without a scale.
pub fn each_grade<'a>(s: &Standing, scale: &'a [Band]) -> Vec<(&'a Band, Need)> {
    let mut out = Vec::new();
    if s.remaining <= 0.0 {
        return out;
    }
    for b in scale.iter().filter(|b| b.points > 0.0) {
        let need = Need::of((b.from - s.banked) / s.remaining * 100.0);
        out.push((b, need));
        if need == Need::Reached {
            break;
        }
    }
    out
}

/// Sums of marks land a hair off (89.999…9 for 90): closer than this counts as on the edge.
const EDGE: f64 = 1e-9;

/// Equal parts are rounded as the outline prints them, so a course's weights may add up to
/// 99.9 (3 × 33.3) or 100.1 (7 × 14.3): that close to 100% is all of it.
const ROUNDED: f64 = 0.2 + EDGE;

/// Two decimals, as weights and credits are kept: sums of them drift (0.1 + 0.2).
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The sum of weights or credits, without the drift of adding decimals.
pub fn total(values: impl IntoIterator<Item = f64>) -> f64 {
    round2(values.into_iter().fold(0.0, |sum, v| sum + v))
}

/// A number as typed, with a point or a comma (`7.5`, `7,5`), to two decimals.
pub fn parse_decimal(s: &str) -> Option<f64> {
    parse_number(s).map(round2)
}

pub fn parse_number(s: &str) -> Option<f64> {
    let v: f64 = s.trim().replace(',', ".").parse().ok()?;
    v.is_finite().then_some(v)
}

pub fn standing(marks: &[Mark], target: Option<u32>) -> Standing {
    let (mut earned, mut marked, mut bonus) = (0.0, 0.0, 0.0);
    for m in marks {
        if let Some(score) = m.score {
            let got = score / m.max_score * m.weight;
            if m.bonus {
                bonus += got;
            } else {
                earned += got;
                marked += m.weight;
            }
        }
    }
    let banked = earned + bonus;
    // a bonus is points of the whole course, not of the part marked so far
    let average = || {
        let average = earned / marked * 100.0;
        if bonus > 0.0 {
            (average + bonus).min(100.0)
        } else {
            average
        }
    };
    let left = round2(100.0 - marked);
    let remaining = if left > ROUNDED { left } else { 0.0 };
    Standing {
        so_far: (marked > 0.0).then(average),
        banked,
        remaining,
        needed: target
            .filter(|_| remaining > 0.0)
            .map(|t| (f64::from(t) - banked) / remaining * 100.0),
    }
}

/// Refuses a weight that would take a course past 100%. Weight 0 is allowed.
pub fn check_weight(existing: &[f64], new: f64) -> Result<()> {
    let have = total(existing.iter().copied());
    let total = round2(have + new);
    if !(0.0..=100.0).contains(&new) || total > 100.0 + ROUNDED {
        return Err(Error::Rule(format!(
            "The weights would add up to {total}%. This course already has {have}% entered. \
             Lower another assessment first, or enter 0 if this assessment does not count \
             toward the grade."
        )));
    }
    Ok(())
}

/// A weight as typed: `15`, `15%`, `12.5 %` or `12,5`.
pub fn parse_weight(input: &str) -> Result<f64> {
    let s = input.trim();
    parse_decimal(s.strip_suffix(['%', '\u{ff05}']).unwrap_or(s))
        .filter(|w| (0.0..=100.0).contains(w))
        .ok_or_else(|| {
            Error::Rule(
                "Enter the weight as a percentage from 0 to 100, for example 15 or 12.5. Use 0 for work that does not count."
                    .into(),
            )
        })
}

/// A score as typed, out of `max`: `17`, `17,5`, `8/10` or `85%`. A fraction or a percentage of
/// another total is turned into marks out of `max`.
pub fn parse_score(input: &str, max: f64) -> Result<f64> {
    let s = input.trim();
    let share = if let Some(p) = s.strip_suffix(['%', '％']) {
        Some(parse_number(p).map(|p| p / 100.0))
    } else {
        s.split_once('/').map(|(got, of)| {
            let of = parse_number(of).filter(|of| *of > 0.0)?;
            parse_number(got).map(|got| got / of)
        })
    };
    let score = match share {
        None => parse_number(s),
        // rounded, but never past full marks
        Some(share) => share
            .filter(|v| (0.0..=1.0).contains(v))
            .map(|v| round2(v * max).min(max)),
    };
    score.filter(|v| (0.0..=max).contains(v)).ok_or_else(|| {
        Error::Rule(format!(
            "Enter the score as a number from 0 to {max}, or like 8/10 or 85%."
        ))
    })
}

/// A course's credits as typed: `3`, `7.5` or `7,5`.
pub fn parse_credits(input: &str) -> Result<f64> {
    parse_decimal(input).filter(|c| *c > 0.0).ok_or_else(|| {
        Error::Rule("Credits must be a number above 0, for example 3 or 7.5.".into())
    })
}

/// One band of a GPA scale, kept in Settings › Courses and grades.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub grade: String,
    /// Lowest percentage that earns this grade, for projecting a grade before the final one.
    pub from: f64,
    pub points: f64,
}

impl Band {
    /// The lowest whole percentage inside this band: 84.4 is reached at 85.
    fn target(&self) -> u32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=100
        let pct = (self.from - EDGE).ceil().clamp(0.0, 100.0) as u32;
        pct
    }
}

/// The band a percentage falls in; `scale` is ordered from the highest band down. A mark below
/// every band earns the lowest: "F from 40" must not leave a 30% out of the average.
fn band_at(scale: &[Band], percent: f64) -> Option<&Band> {
    scale
        .iter()
        .find(|b| percent + EDGE >= b.from)
        .or(scale.last())
}

/// Why bands, highest first, can't be right: a lower mark with more points, or marks without a grade.
pub fn wrong_order(bands: &[Band]) -> Option<String> {
    let falls = bands
        .array_windows()
        .find(|[high, low]| high.from > low.from && high.points < low.points);
    if let Some([high, low]) = falls {
        return Some(format!(
            "{} from {}% has more points than {} from {}%",
            low.grade, low.from, high.grade, high.from
        ));
    }
    let last = bands.last().filter(|b| b.from > 0.0)?;
    Some(format!(
        "the lowest grade, {}, starts at {}% and not at 0%",
        last.grade, last.from
    ))
}

/// A course in a GPA sum: its credits and either its final grade or a projected percentage.
pub struct GpaCourse<'a> {
    pub credits: f64,
    pub final_grade: Option<&'a str>,
    pub projected: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct Gpa {
    pub value: f64,
    /// True when any course used a projected grade; the label then says "projected".
    pub projected: bool,
}

/// Results on the way to an average: points (or marks) times credits, and the credits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sum {
    points: f64,
    credits: f64,
    projected: bool,
}

impl Sum {
    /// The courses that have a final or projected result; the others count for nothing.
    pub(crate) fn of(courses: &[GpaCourse], scale: Scale, bands: &[Band]) -> Self {
        let mut sum = Self::default();
        for c in courses {
            sum.projected |= c.final_grade.is_none() && c.projected.is_some();
            if let Some(worth) = c.worth(scale, bands) {
                sum.add(worth, c.credits);
            }
        }
        sum
    }

    pub(crate) fn add(&mut self, worth: f64, credits: f64) {
        self.points += worth * credits;
        self.credits += credits;
    }

    pub(crate) fn average(self) -> Option<Gpa> {
        (self.credits > 0.0).then(|| Gpa {
            value: self.points / self.credits,
            projected: self.projected,
        })
    }
}

impl GpaCourse<'_> {
    /// Its final result's points (the mark on WAM), else the projected ones. A final grade that
    /// isn't in the scale (one from an earlier grading system) has none.
    pub(crate) fn worth(&self, scale: Scale, bands: &[Band]) -> Option<f64> {
        let wam = scale == Scale::Wam;
        match (self.final_grade, self.projected) {
            (Some(g), _) => finals::worth(g, if wam { &[] } else { bands }),
            (None, Some(p)) if wam => Some(p),
            (None, Some(p)) => band_at(bands, p).map(|b| b.points),
            (None, None) => None,
        }
    }
}

/// Credit-weighted GPA over the courses that have a final or projected grade.
/// `scale` is ordered from the highest band down.
pub fn gpa(courses: &[GpaCourse], scale: &[Band]) -> Option<Gpa> {
    Sum::of(courses, Scale::Four, scale).average()
}

/// The grading systems Bagel knows. The points scales start from common bands the user edits to
/// match their university; WAM averages the marks themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// A = 4.0 (most of North America).
    Four,
    /// A+ = 4.3 (Hong Kong and others).
    FourThree,
    /// HD = 7 (Australia's 7-point GPA).
    Seven,
    /// Weighted average mark: the credit-weighted mean of percentage marks.
    Wam,
}

impl Scale {
    pub const ALL: [Self; 4] = [Self::Four, Self::FourThree, Self::Seven, Self::Wam];

    /// The value stored in the database.
    pub fn key(self) -> &'static str {
        match self {
            Self::Four => "4.0",
            Self::FourThree => "4.3",
            Self::Seven => "7",
            Self::Wam => "wam",
        }
    }

    /// The name shown.
    pub fn name(self) -> &'static str {
        match self {
            Self::Four => "4.0",
            Self::FourThree => "4.3",
            Self::Seven => "7-point",
            Self::Wam => "WAM",
        }
    }

    /// What its average is called.
    pub fn word(self) -> &'static str {
        if self == Self::Wam { "WAM" } else { "GPA" }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Starting bands, highest first. Empty for WAM, which has none.
    pub fn preset_bands(self) -> Vec<Band> {
        let rows: &[(&str, f64, f64)] = match self {
            Self::Four => &[
                ("A", 93.0, 4.0),
                ("A-", 90.0, 3.7),
                ("B+", 87.0, 3.3),
                ("B", 83.0, 3.0),
                ("B-", 80.0, 2.7),
                ("C+", 77.0, 2.3),
                ("C", 73.0, 2.0),
                ("C-", 70.0, 1.7),
                ("D+", 67.0, 1.3),
                ("D", 63.0, 1.0),
                ("D-", 60.0, 0.7),
                ("F", 0.0, 0.0),
            ],
            Self::FourThree => &[
                ("A+", 90.0, 4.3),
                ("A", 85.0, 4.0),
                ("A-", 80.0, 3.7),
                ("B+", 75.0, 3.3),
                ("B", 70.0, 3.0),
                ("B-", 65.0, 2.7),
                ("C+", 60.0, 2.3),
                ("C", 55.0, 2.0),
                ("C-", 50.0, 1.7),
                ("D+", 45.0, 1.3),
                ("D", 40.0, 1.0),
                ("F", 0.0, 0.0),
            ],
            Self::Seven => &[
                ("HD", 85.0, 7.0),
                ("D", 75.0, 6.0),
                ("C", 65.0, 5.0),
                ("P", 50.0, 4.0),
                ("F", 0.0, 0.0),
            ],
            Self::Wam => &[],
        };
        rows.iter()
            .map(|&(g, from, points)| Band {
                grade: g.into(),
                from,
                points,
            })
            .collect()
    }
}

/// Weighted average mark over courses with a final mark (`final_grade` holds the number, e.g.
/// "78") or else a projected percentage. A final grade that isn't a mark (a letter from an earlier
/// grading system) leaves its course out, as `gpa` does.
pub fn wam(courses: &[GpaCourse]) -> Option<Gpa> {
    Sum::of(courses, Scale::Wam, &[]).average()
}

/// Points as a handbook prints them, to two decimals: "4.0", "3.67".
pub fn points(v: f64) -> String {
    let s = format!("{v:.2}");
    s.strip_suffix('0').unwrap_or(&s).to_owned()
}

/// Reads a course target entered as a percentage (`80`, `80.5%`), a target GPA (`4.0`, `3,7`),
/// or a grade letter (`A`, `B+`) into the stored percentage (`0..=100`). Part of a percent
/// counts as the next whole one.
pub fn parse_target(input: &str, bands: &[Band]) -> Result<Option<u32>> {
    let s = input.trim();
    if s.is_empty() {
        return Ok(None);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked: 0..=100
    let whole = |v: f64| {
        (0.0..=100.0)
            .contains(&v)
            .then(|| (v - EDGE).ceil().max(0.0) as u32)
    };
    if let Some(pct) = s.strip_suffix('%') {
        return parse_number(pct).and_then(whole).map(Some).ok_or_else(|| {
            Error::Rule("The target is a percentage from 0 to 100, or leave it empty.".into())
        });
    }
    if let Some(b) = bands.iter().find(|b| b.grade.eq_ignore_ascii_case(s)) {
        return Ok(Some(b.target()));
    }
    let number = parse_number(s).filter(|v| *v >= 0.0);
    if !bands.is_empty()
        && let Some(v) = number
    {
        let max_pts = bands.iter().map(|b| b.points).fold(0.0_f64, f64::max);
        // "4.5" is a GPA, if too high a one; no scale here reaches "75.5"
        let decimal = s.contains(['.', ',']) && v <= 10.0;
        if decimal || (v > 0.0 && v <= max_pts) {
            // a handbook's 3.67 is often written 3.7, as `parse_final` allows too
            let band = bands.iter().rev().find(|b| b.points + 0.05 > v);
            return band.map(|b| Some(b.target())).ok_or_else(|| {
                let max = points(max_pts);
                Error::Rule(format!(
                    "Target GPA {s} is above this scale's highest grade ({max}). Enter a GPA up to {max} or add % for a percentage."
                ))
            });
        }
    }
    number.and_then(whole).map(Some).ok_or_else(|| {
        Error::Rule(if bands.is_empty() {
            "The target is a percentage from 0 to 100, or leave it empty.".into()
        } else {
            "Enter a target percentage (e.g. 80), a target GPA (e.g. 4.0), or a grade (e.g. A), or leave it empty.".into()
        })
    })
}

/// Formats a stored target percentage alongside its matching grade and GPA when a scale is active.
pub fn target_label(target: u32, bands: &[Band]) -> String {
    if let Some(b) = band_at(bands, f64::from(target)) {
        format!("{target}% ({} · {})", b.grade, points(b.points))
    } else {
        format!("{target}%")
    }
}

#[cfg(test)]
mod tests;
