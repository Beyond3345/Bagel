//! Reading an .ics file into class meetings.

use chrono::{
    Datelike, Days, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday,
};

use super::Class;
use crate::files::adopt::decode;

/// A time as the file writes it, before it is this computer's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    at: NaiveDateTime,
    utc: bool,
    /// A bare date: it stands for the whole day.
    day: bool,
}

#[derive(Default)]
struct Event {
    uid: Option<String>,
    title: String,
    location: Option<String>,
    starts: Option<Stamp>,
    ends: Option<Stamp>,
    length: Option<Duration>,
    rule: Option<String>,
    /// More meetings than the rule gives, and the ones it gives that don't happen.
    also: Vec<Stamp>,
    except: Vec<Stamp>,
    /// This event replaces one meeting of the series with its UID.
    replaces: Option<Stamp>,
    cancelled: bool,
    /// The description and categories, which may name the course.
    about: String,
    /// A higher number replaces the same event with a lower one.
    sequence: u32,
}

/// An .ics file as text. Long lines are folded by bytes, which may cut a character in two, so
/// they are joined first; a stray byte of another encoding costs its own character only.
pub(super) fn text(file: &[u8]) -> String {
    if file.starts_with(&[0xFF, 0xFE]) || file.starts_with(&[0xFE, 0xFF]) {
        return decode(file).unwrap_or_default();
    }
    let mut joined = Vec::with_capacity(file.len());
    let mut rest = file;
    while let Some((&first, after)) = rest.split_first() {
        let end = match rest {
            [b'\r', b'\n', ..] => 2,
            [b'\r' | b'\n', ..] => 1,
            _ => 0,
        };
        if end > 0 && matches!(rest.get(end), Some(b' ' | b'\t')) {
            rest = &rest[end + 1..];
        } else {
            joined.push(first);
            rest = after;
        }
    }
    String::from_utf8_lossy(&joined).into_owned()
}

/// The class meetings in `text` in this computer's time, weekly repeats written out up to
/// `horizon`, and how many events were left out. A meeting that was moved shows at its new time.
// ponytail: no VTIMEZONE maths (a TZID time is taken as the computer's local time), and only
// weekly and plain daily repeats (others keep their first meeting)
pub fn parse(text: &str, horizon: NaiveDate) -> (Vec<Class>, usize) {
    parse_at(text, horizon, local)
}

fn local(utc: NaiveDateTime) -> NaiveDateTime {
    Utc.from_utc_datetime(&utc)
        .with_timezone(&Local)
        .naive_local()
}

/// An event that marks a moment rather than a meeting, as a learning site's calendar has them.
pub(super) struct Moment {
    pub uid: Option<String>,
    pub title: String,
    pub about: String,
    /// A bare date is the end of that day.
    pub at: NaiveDateTime,
}

/// The deadlines in `text`: events of one day or without a length. The others are classes.
pub(super) fn moments(text: &str) -> Vec<Moment> {
    let here = |s: Stamp| if s.utc { local(s.at) } else { s.at };
    let end_of_day = Duration::days(1) - Duration::minutes(1);
    (newest(events(text)).into_iter())
        .filter(|e| !e.cancelled && e.replaces.is_none() && e.rule.is_none())
        .filter_map(|e| {
            let starts = e.starts?;
            let length = if starts.day {
                // the end of a day event is the day after it
                e.ends.map(|end| end.at - starts.at - Duration::days(1))
            } else {
                e.ends.map(|end| here(end) - here(starts)).or(e.length)
            };
            let one = length.is_none_or(|l| l <= Duration::zero());
            (one && !e.title.trim().is_empty()).then(|| Moment {
                at: here(starts)
                    + if starts.day {
                        end_of_day
                    } else {
                        Duration::zero()
                    },
                uid: e.uid,
                title: e.title,
                about: e.about,
            })
        })
        .collect()
}

/// Without the older ones of an event sent again after a change.
fn newest(mut events: Vec<Event>) -> Vec<Event> {
    let sent: Vec<_> = (events.iter())
        .map(|e| (e.uid.clone(), e.replaces, e.sequence))
        .collect();
    events.retain(|e| {
        let newer = |(uid, replaces, sequence): &(Option<String>, Option<Stamp>, u32)| {
            *uid == e.uid && *replaces == e.replaces && *sequence > e.sequence
        };
        e.uid.is_none() || !sent.iter().any(newer)
    });
    events
}

/// `parse`, with UTC times turned into local ones by `local`.
pub(super) fn parse_at(
    text: &str,
    horizon: NaiveDate,
    local: impl Fn(NaiveDateTime) -> NaiveDateTime,
) -> (Vec<Class>, usize) {
    let here = |s: Stamp| if s.utc { local(s.at) } else { s.at };
    let mut events = newest(events(text));
    for i in 0..events.len() {
        // a moved meeting may leave out what hasn't changed
        if events[i].replaces.is_some() && events[i].title.is_empty() {
            let series = events
                .iter()
                .find(|s| s.replaces.is_none() && s.uid.is_some() && s.uid == events[i].uid);
            if let Some((title, place)) = series.map(|s| (s.title.clone(), s.location.clone())) {
                events[i].title = title;
                events[i].location = events[i].location.take().or(place);
            }
        }
    }
    // a moved or cancelled meeting is an exception to its series, wherever it stands in the file
    let replaced: Vec<(String, Stamp)> = events
        .iter()
        .filter_map(|e| Some((e.uid.clone()?, e.replaces?)))
        .collect();
    for e in events.iter_mut().filter(|e| e.replaces.is_none()) {
        let mine = replaced.iter().filter(|(u, _)| e.uid.as_ref() == Some(u));
        e.except.extend(mine.map(|(_, s)| *s));
    }
    let (mut out, mut skipped) = (Vec::new(), 0);
    for e in &events {
        let left_out = e.cancelled && e.replaces.is_some();
        if !left_out && !meetings(e, horizon, &here, &mut out) {
            skipped += 1;
        }
    }
    out.sort_by_key(|c| c.starts);
    (out, skipped)
}

fn events(text: &str) -> Vec<Event> {
    let text = crate::import::line_ends(text);
    let mut lines: Vec<String> = Vec::new();
    for line in text.trim_start_matches('\u{feff}').split('\n') {
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(line.to_string()),
        }
    }
    let mut out = Vec::new();
    let mut event: Option<Event> = None;
    // blocks inside the event, such as a reminder (VALARM) with a title and times of its own
    let mut inside = 0;
    for line in &lines {
        let (head, value) = split(line);
        let name = head
            .split(';')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let vevent = value.trim().eq_ignore_ascii_case("VEVENT");
        let Some(e) = event.as_mut() else {
            if name == "BEGIN" && vevent {
                event = Some(Event::default());
            }
            continue;
        };
        let utc = head.split(';').any(is_utc);
        let stamp = |s: &str| {
            let s = stamp(s)?;
            Some(Stamp {
                utc: s.utc || (utc && !s.day),
                ..s
            })
        };
        let stamps = || value.split(',').filter_map(stamp);
        match name.as_str() {
            "END" if vevent => {
                inside = 0;
                // some programs say it only here
                let title = e.title.to_lowercase();
                e.cancelled |= ["canceled:", "cancelled:"]
                    .iter()
                    .any(|w| title.starts_with(w));
                out.extend(event.take());
            }
            "BEGIN" => inside += 1,
            "END" => inside -= 1,
            _ if inside > 0 => {}
            "UID" => e.uid = Some(value.trim().to_owned()),
            "SUMMARY" => e.title = unescape(value),
            "LOCATION" => e.location = Some(unescape(value)).filter(|s| !s.is_empty()),
            "DTSTART" => e.starts = stamp(value),
            "DTEND" => e.ends = stamp(value),
            "DURATION" => e.length = duration(value),
            "RRULE" => e.rule = Some(value.trim().to_ascii_uppercase()),
            "RDATE" => e.also.extend(stamps()),
            "EXDATE" => e.except.extend(stamps()),
            "RECURRENCE-ID" => e.replaces = stamp(value),
            "DESCRIPTION" | "CATEGORIES" => {
                e.about.push('\n');
                e.about.push_str(&unescape(value));
            }
            "SEQUENCE" => e.sequence = value.trim().parse().unwrap_or(0),
            "STATUS" => e.cancelled = value.trim().eq_ignore_ascii_case("CANCELLED"),
            _ => {}
        }
    }
    out
}

/// Adds the meetings of one event to `out`; false when it was left out, or only its first
/// meeting could be read.
fn meetings(
    e: &Event,
    horizon: NaiveDate,
    here: &impl Fn(Stamp) -> NaiveDateTime,
    out: &mut Vec<Class>,
) -> bool {
    // an all-day event is not a class
    let Some(first) = e
        .starts
        .filter(|s| !s.day && !e.cancelled && !e.title.trim().is_empty())
        // it ends when it starts: a deadline
        .filter(|s| e.ends.is_none_or(|end| here(end) != here(*s)))
    else {
        return false;
    };
    let length = e
        .ends
        .map(|end| here(end) - here(first))
        .or(e.length)
        .filter(|l| *l > Duration::zero())
        .unwrap_or(Duration::hours(1));
    let excepted = |at: Stamp| {
        e.except.iter().any(|x| {
            if x.day {
                // the day as the user sees it; the file's own (UTC) day may be the next class
                x.at.date() == here(at).date()
            } else {
                here(*x) == here(at)
            }
        })
    };
    let (mut starts, whole) = match e.rule.as_deref() {
        Some(rule) => repeats(rule, first, horizon, here),
        None => (vec![first], true),
    };
    starts.extend(e.also.iter().map(|s| {
        if s.day {
            Stamp {
                at: s.at.date().and_time(first.at.time()),
                ..first
            }
        } else {
            *s
        }
    }));
    let mut times: Vec<NaiveDateTime> = starts
        .into_iter()
        .filter(|s| !excepted(*s))
        .map(here)
        .collect();
    times.sort_unstable();
    times.dedup();
    out.extend(times.into_iter().map(|starts| Class {
        course_id: None,
        title: e.title.trim().to_string(),
        location: e.location.clone(),
        about: e.about.clone(),
        starts,
        ends: starts + length,
    }));
    whole
}

/// The meetings a rule gives, and whether it could be followed. Days are counted in the file's
/// own time (BYDAY=SU at 23:30 UTC is a Monday in Sydney), and only then made local.
fn repeats(
    rule: &str,
    first: Stamp,
    horizon: NaiveDate,
    here: &impl Fn(Stamp) -> NaiveDateTime,
) -> (Vec<Stamp>, bool) {
    let part = |key: &str| {
        rule.split(';')
            .find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
    };
    // every day is every week on all its days
    let once = part("INTERVAL").is_none_or(|n| n == "1");
    let daily = part("FREQ") == Some("DAILY") && once;
    if part("FREQ") != Some("WEEKLY") && !daily {
        return (vec![first], false);
    }
    let every = part("INTERVAL")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let until = part("UNTIL").and_then(stamp).map(|u| {
        if u.day {
            u.at.date().and_time(NaiveTime::MIN) + Duration::days(1) - Duration::seconds(1)
        } else {
            here(u)
        }
    });
    let count = part("COUNT").and_then(|n| n.parse::<usize>().ok());
    let start = first.at;
    // a rule with an end of its own is followed to it, for a year at most: "until 9999" is no end
    let horizon = if until.is_some() || count.is_some() {
        horizon.max(start.date() + Days::new(366))
    } else {
        horizon
    };
    let mut days: Vec<Weekday> =
        part("BYDAY").map_or_default(|d| d.split(',').filter_map(weekday).collect());
    if days.is_empty() && daily {
        days.extend((0..7).filter_map(|d| Weekday::try_from(d).ok()));
    } else if days.is_empty() {
        days.push(start.weekday());
    }
    // which weeks a class every two weeks is in depends on the day the week starts
    let week_start = part("WKST").and_then(weekday).unwrap_or(Weekday::Mon);
    let into_week = |day: Weekday| u64::from(day.days_since(week_start));
    days.sort_by_key(|day| into_week(*day));
    let first_week = start.date() - Days::new(into_week(start.weekday()));
    let mut out = Vec::new();
    for week in (0..520u64).step_by(every) {
        for day in &days {
            let date = first_week + Days::new(week * 7 + into_week(*day));
            let at = Stamp {
                at: date.and_time(start.time()),
                ..first
            };
            if at.at < start {
                continue;
            }
            let local = here(at);
            if local.date() > horizon
                || until.is_some_and(|u| local > u)
                || count.is_some_and(|n| out.len() >= n)
            {
                return (out, true);
            }
            out.push(at);
        }
    }
    (out, true)
}

/// `NAME;PARAMS` and the value, split at the first colon outside double quotes (Outlook writes
/// `TZID="(UTC+08:00) Beijing"`).
fn split(line: &str) -> (&str, &str) {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return (&line[..i], &line[i + 1..]),
            _ => {}
        }
    }
    (line, "")
}

/// `TZID=Etc/UTC`: such a time is written without the `Z`.
fn is_utc(param: &str) -> bool {
    let param = param.to_ascii_uppercase().replace('"', "");
    (param.strip_prefix("TZID="))
        .is_some_and(|zone| matches!(zone, "UTC" | "GMT" | "ETC/UTC" | "ETC/GMT"))
}

/// `MO`, `TU`... (an ordinal like `2MO` keeps only the day).
fn weekday(w: &str) -> Option<Weekday> {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let i = DAYS.iter().position(|d| w.ends_with(d))?;
    Weekday::try_from(u8::try_from(i).ok()?).ok()
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// `20270301T090000` (with `Z` for UTC), the start of a period (`…/PT1H`), or a bare date.
fn stamp(s: &str) -> Option<Stamp> {
    let s = s.split('/').next()?.trim();
    let utc = s.ends_with('Z');
    let t = s.trim_end_matches('Z');
    let time = ["%Y%m%dT%H%M%S", "%Y%m%dT%H%M"]
        .iter()
        .find_map(|form| NaiveDateTime::parse_from_str(t, form).ok());
    if let Some(at) = time {
        return Some(Stamp {
            at,
            utc,
            day: false,
        });
    }
    let at = NaiveDate::parse_from_str(t, "%Y%m%d").ok()?;
    Some(Stamp {
        at: at.and_time(NaiveTime::MIN),
        utc: false,
        day: true,
    })
}

/// `PT1H50M`, `P1D`, `P1W`.
fn duration(s: &str) -> Option<Duration> {
    let mut total = Duration::zero();
    let (mut n, mut clock) = (String::new(), false);
    for c in s.trim().strip_prefix('P')?.chars() {
        let unit = match c {
            '0'..='9' => {
                n.push(c);
                continue;
            }
            'T' => {
                clock = true;
                continue;
            }
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' if clock => 60,
            'S' => 1,
            _ => return None,
        };
        let secs = n.parse::<i64>().ok()?.checked_mul(unit)?;
        total = total.checked_add(&Duration::try_seconds(secs)?)?;
        n.clear();
    }
    // no class or deadline lasts longer; a date far beyond it can't be written
    (total <= Duration::days(366)).then_some(total)
}
