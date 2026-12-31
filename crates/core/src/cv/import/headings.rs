//! Which lines of a CV are headings: marked ones (`#`, underlined), lines made of the words CV
//! headings use, and, when a CV has none of those, lines in capitals or bold.

use super::lines::{Line, Mark, rule};
use crate::cv::months::dated;

/// Words that make a heading: a short line of these (and of `BESIDE`) is one for certain.
const WORDS: [&str; 50] = [
    "about",
    "academic",
    "achievements",
    "activities",
    "additional",
    "affiliations",
    "awards",
    "career",
    "certificates",
    "certifications",
    "clubs",
    "competitions",
    "conferences",
    "contact",
    "courses",
    "education",
    "employment",
    "experience",
    "experiences",
    "extracurricular",
    "hobbies",
    "honors",
    "honours",
    "interests",
    "internships",
    "involvement",
    "leadership",
    "licences",
    "licenses",
    "memberships",
    "objective",
    "personal",
    "portfolio",
    "positions",
    "presentations",
    "prizes",
    "profile",
    "projects",
    "publications",
    "qualifications",
    "referees",
    "references",
    "scholarships",
    "societies",
    "summary",
    "training",
    "volunteering",
    "work",
    "skill",
    "skills",
];

/// Words that stand beside those in a heading and make none on their own.
const BESIDE: [&str; 39] = [
    "and",
    "of",
    "me",
    "other",
    "my",
    "the",
    "language",
    "languages",
    "technical",
    "professional",
    "relevant",
    "key",
    "core",
    "selected",
    "research",
    "teaching",
    "volunteer",
    "community",
    "service",
    "history",
    "background",
    "information",
    "details",
    "computer",
    "software",
    "soft",
    "hard",
    "design",
    "industry",
    "student",
    "curricular",
    "co",
    "it",
    "digital",
    "programming",
    "voluntary",
    "internship",
    "university",
    "extra",
];

const CHINESE: [&str; 66] = [
    "學歷",
    "学历",
    "教育",
    "教育背景",
    "教育程度",
    "學術背景",
    "学术背景",
    "經驗",
    "经验",
    "工作經驗",
    "工作经验",
    "工作經歷",
    "工作经历",
    "實習",
    "实习",
    "實習經驗",
    "实习经验",
    "實習經歷",
    "实习经历",
    "課外活動",
    "课外活动",
    "活動經驗",
    "活动经验",
    "獎項",
    "奖项",
    "獲獎",
    "获奖",
    "獲獎經歷",
    "获奖经历",
    "榮譽",
    "荣誉",
    "獎項及榮譽",
    "奖项及荣誉",
    "獎學金",
    "奖学金",
    "技能",
    "專業技能",
    "专业技能",
    "語言",
    "语言",
    "語言能力",
    "语言能力",
    "證書",
    "证书",
    "專業資格",
    "专业资格",
    "項目",
    "项目",
    "項目經驗",
    "项目经验",
    "項目經歷",
    "项目经历",
    "個人簡介",
    "个人简介",
    "自我介紹",
    "自我介绍",
    "個人資料",
    "个人资料",
    "義工服務",
    "义工服务",
    "志願服務",
    "志愿服务",
    "推薦人",
    "推荐人",
    "興趣",
    "兴趣",
];

fn words(line: &str) -> impl Iterator<Item = String> {
    line.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .into_iter()
}

/// A heading for skills or languages, whose lines become skills.
pub(super) fn is_skills(title: &str) -> bool {
    let named = |w: String| ["skill", "skills", "language", "languages"].contains(&w.as_str());
    words(title).any(named) || ["技能", "語言", "语言"].iter().any(|w| title.contains(w))
}

/// A heading without what frames it: "一、工作經驗：" is 工作經驗, "【Skills】" is Skills.
pub(super) fn title(line: &str) -> &str {
    let line = line.trim_matches(|c: char| c.is_whitespace() || ":：【】".contains(c));
    match line.split_once('、') {
        Some((n, rest)) if n.chars().all(|c| "一二三四五六七八九十".contains(c)) => {
            rest.trim()
        }
        _ => line,
    }
}

/// A short line made only of the words CV headings use: "Work Experience", "EDUCATION 學歷",
/// "一、工作經驗", "【Skills】".
pub(super) fn known(line: &str) -> bool {
    let line = title(line);
    let all: Vec<String> = words(line).collect();
    let sure = |w: &String| {
        WORDS.contains(&w.as_str())
            || CHINESE.contains(&w.as_str())
            || matches!(w.as_str(), "language" | "languages")
    };
    (1..=5).contains(&all.len())
        && all.iter().any(sure)
        && all.iter().all(|w| sure(w) || BESIDE.contains(&w.as_str()))
}

/// In capitals, without a number: "GPA 3.85/4.30" is a fact.
fn capitals(line: &str) -> bool {
    line.chars().any(char::is_uppercase)
        && !line.chars().any(|c| c.is_lowercase() || c.is_ascii_digit())
}

/// Whether any of its words is one that makes a heading.
fn has_word(line: &str) -> bool {
    is_skills(line) || words(line).any(|w| WORDS.contains(&w.as_str()))
}

/// Dates on a line with no mark: no skill has any.
fn is_dated(line: Option<&Line>) -> bool {
    line.is_some_and(|l| l.mark == Mark::None && dated(&l.text).is_some())
}

/// Under a skills heading, words such as these are more often a skill than the next heading.
fn also_a_skill(line: &str) -> bool {
    ["leadership", "training", "presentations"].contains(&line.trim().to_lowercase().as_str())
}

pub(super) enum Heading {
    Section,
    /// A heading below the sections' level: the title of a record.
    Record,
}

/// What the whole CV says about its headings.
pub(super) struct Headings {
    /// The level of `#` or of underlining that its sections have.
    level: Option<usize>,
    /// It has headings that are ones for certain, so a line in capitals (an employer: HKU, ABC
    /// LIMITED) or in bold (a job) is none unless a heading's word is in it.
    sure: bool,
}

/// The level of a marked heading: the number of `#`, or 1 for `===` and 2 for `---` under it.
fn level(lines: &[Line], i: usize) -> Option<usize> {
    let line = &lines[i];
    if let Mark::Heading(level) = line.mark {
        return Some(level);
    }
    let under = lines.get(i + 1)?;
    let underlined = line.mark == Mark::None
        && !rule(&line.text)
        && !under.after_blank
        && rule(&under.text)
        && !under.text.starts_with('*')
        // a job above a line across the page is a job
        && dated(&line.text).is_none();
    underlined.then(|| {
        if under.text.starts_with(['=', '═']) {
            1
        } else {
            2
        }
    })
}

fn is_known(line: &Line) -> bool {
    matches!(line.mark, Mark::None | Mark::Number | Mark::Heading(_)) && known(&line.text)
}

impl Headings {
    pub(super) fn of(lines: &[Line]) -> Self {
        let marked = || (0..lines.len()).filter_map(|i| Some((level(lines, i)?, &lines[i])));
        let with_word = marked().filter(|(_, l)| is_known(l)).map(|(n, _)| n).min();
        let mut levels: Vec<usize> = marked().map(|(n, _)| n).collect();
        levels.sort_unstable();
        let repeated = levels.windows(2).find(|w| w[0] == w[1]).map(|w| w[0]);
        Self {
            level: with_word.or(repeated).or(levels.first().copied()),
            sure: levels.len() > 1 || lines.iter().any(is_known),
        }
    }

    /// What line `i` is, if it is a heading; `skills` when the section it stands in is one.
    pub(super) fn at(&self, lines: &[Line], i: usize, skills: bool) -> Option<Heading> {
        let line = &lines[i];
        let next = lines.get(i + 1);
        if let Some(level) = level(lines, i) {
            let section = is_known(line)
                || self.level.is_none_or(|l| level <= l) && dated(&line.text).is_none();
            return Some(if section {
                Heading::Section
            } else {
                Heading::Record
            });
        }
        if is_known(line) {
            let skill = skills && also_a_skill(&line.text) && !is_dated(next);
            return (!skill).then_some(Heading::Section);
        }
        if line.mark != Mark::None || dated(&line.text).is_some() {
            return None;
        }
        let looks = if skills {
            // SQL, AUTOCAD
            capitals(&line.text) && (has_word(&line.text) || is_dated(next))
        } else if self.sure {
            capitals(&line.text) && has_word(&line.text)
        } else {
            capitals(&line.text) || line.bold && words(&line.text).count() <= 6
        };
        looks.then_some(Heading::Section)
    }
}
