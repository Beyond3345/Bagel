//! Course icons: the catalogue in `assets/icons/course/index.json`, and suggestions from a course
//! name by keyword stems ("structur" suggests the truss), the Python categoriser's technique.

use serde::Deserialize;

/// The twelve colours, as a course stores them.
pub const HUES: [&str; 12] = [
    "red", "orange", "amber", "olive", "green", "emerald", "teal", "cyan", "blue", "purple",
    "magenta", "grey",
];

#[derive(Clone, Debug, Deserialize)]
pub struct Icon {
    pub id: String,
    pub label: String,
    pub group: String,
    pub hue: String,
}

/// Extra words people put in course names that the labels don't contain.
const SYNONYMS: &[(&str, &str)] = &[
    ("circuit", "resistor"),
    ("electr", "resistor"),
    ("program", "code"),
    ("comput", "code"),
    ("math", "sigma"),
    ("calcul", "integral"),
    ("differential", "integral"),
    ("algebra", "matrix"),
    ("probab", "bell"),
    ("english", "speech"),
    ("writing", "speech"),
    ("communic", "speech"),
    ("geotech", "soil"),
    ("fluid", "hydraulics"),
    ("water", "hydraulics"),
    ("struct", "truss"),
    ("material", "bricks"),
    ("transport", "road"),
    ("security", "shield"),
    ("network", "network"),
    ("data", "db"),
    ("machine learning", "neural"),
    ("intellig", "neural"),
    ("account", "calc"),
    ("econom", "curves"),
    ("international", "globe"),
    ("financ", "chart"),
    ("manag", "org"),
    ("biolog", "microscope"),
    ("chemi", "flask"),
    ("physic", "atom"),
    ("statist", "bell"),
    ("law", "pillars"),
    ("constitution", "pillars"),
    ("nurs", "cross"),
    ("music", "note"),
    ("histor", "hourglass"),
    ("design", "palette"),
    ("project", "flag"),
];

/// The same for Chinese course names, simplified and traditional. Of two words as long, the first here wins:
/// 结构力学 is about structures.
const CHINESE: &[(&str, &str)] = &[
    ("结构", "truss"),
    ("結構", "truss"),
    ("力学", "beam"),
    ("力學", "beam"),
    ("钢", "ibeam"),
    ("鋼", "ibeam"),
    ("混凝土", "rc"),
    ("土力学", "soil"),
    ("土力學", "soil"),
    ("岩土", "soil"),
    ("水力学", "hydraulics"),
    ("水力學", "hydraulics"),
    ("流体力", "hydraulics"),
    ("流體力", "hydraulics"),
    ("测量", "survey"),
    ("測量", "survey"),
    ("交通", "road"),
    ("运输", "road"),
    ("運輸", "road"),
    ("桥", "bridge"),
    ("橋", "bridge"),
    ("施工", "crane"),
    ("建造", "crane"),
    ("材料", "bricks"),
    ("制图", "compass"),
    ("製圖", "compass"),
    ("电路", "resistor"),
    ("電路", "resistor"),
    ("控制", "control"),
    ("信号", "signal"),
    ("信號", "signal"),
    ("訊號", "signal"),
    ("微积分", "integral"),
    ("微積分", "integral"),
    ("线性代数", "matrix"),
    ("線性代數", "matrix"),
    ("数学", "sigma"),
    ("數學", "sigma"),
    ("统计", "bell"),
    ("統計", "bell"),
    ("概率", "bell"),
    ("物理", "atom"),
    ("化学", "flask"),
    ("化學", "flask"),
    ("生物", "microscope"),
    ("编程", "code"),
    ("編程", "code"),
    ("程序设计", "code"),
    ("程式", "code"),
    ("计算机", "code"),
    ("計算機", "code"),
    ("電腦", "code"),
    ("数据结构", "tree"),
    ("數據結構", "tree"),
    ("資料結構", "tree"),
    ("算法", "flow"),
    ("演算法", "flow"),
    ("数据库", "db"),
    ("數據庫", "db"),
    ("資料庫", "db"),
    ("操作系统", "window"),
    ("作業系統", "window"),
    ("网络", "network"),
    ("網絡", "network"),
    ("網路", "network"),
    ("人工智能", "neural"),
    ("人工智慧", "neural"),
    ("机器学习", "neural"),
    ("機器學習", "neural"),
    ("软件", "branch"),
    ("軟件", "branch"),
    ("軟體", "branch"),
    ("热力学", "flame"),
    ("熱力學", "flame"),
    ("机械", "gear"),
    ("機械", "gear"),
    ("机器人", "robot"),
    ("機器人", "robot"),
    ("会计", "calc"),
    ("會計", "calc"),
    ("金融", "chart"),
    ("财务", "chart"),
    ("財務", "chart"),
    ("经济", "curves"),
    ("經濟", "curves"),
    ("市场", "megaphone"),
    ("市場", "megaphone"),
    ("管理", "org"),
    ("心理", "psi"),
    ("环境", "leaf"),
    ("環境", "leaf"),
    ("法律", "pillars"),
    ("法学", "pillars"),
    ("法學", "pillars"),
    ("历史", "hourglass"),
    ("歷史", "hourglass"),
    ("英语", "speech"),
    ("英語", "speech"),
    ("英文", "speech"),
    ("写作", "speech"),
    ("寫作", "speech"),
    ("中文", "bubbles"),
    ("日语", "bubbles"),
    ("日語", "bubbles"),
    ("文学", "book"),
    ("文學", "book"),
    ("教育", "gradcap"),
    ("社会", "people"),
    ("社會", "people"),
    ("设计", "palette"),
    ("設計", "palette"),
    ("艺术", "palette"),
    ("藝術", "palette"),
    ("建筑", "house"),
    ("建築", "house"),
    ("音乐", "note"),
    ("音樂", "note"),
    ("地理", "map"),
    ("体育", "dumbbell"),
    ("體育", "dumbbell"),
    ("毕业", "flag"),
    ("畢業", "flag"),
    ("实习", "briefcase"),
    ("實習", "briefcase"),
];

/// The icons a Chinese name asks for: longer words first, and a word inside one already used doesn't
/// count again.
fn chinese(name: &str) -> Vec<&'static str> {
    let mut words: Vec<_> = CHINESE.iter().filter(|(w, _)| name.contains(w)).collect();
    words.sort_by_key(|(w, _)| std::cmp::Reverse(w.chars().count()));
    let mut left = name.to_owned();
    let mut out: Vec<&str> = Vec::new();
    for (word, icon) in words {
        if left.contains(word) {
            left = left.replace(word, " ");
            if !out.contains(icon) {
                out.push(icon);
            }
        }
    }
    out
}

pub fn index() -> Vec<Icon> {
    serde_json::from_str(include_str!("../../../assets/icons/course/index.json"))
        .unwrap_or_default()
}

/// Two forms of one word: a plural, or at least six letters in common ("structural",
/// "structures"). Fewer isn't enough: "constitutional" is no construction.
fn akin(a: &str, b: &str) -> bool {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    same >= 6 || a.trim_end_matches('s') == b.trim_end_matches('s')
}

/// Icon ids for a course name, best first. Empty when nothing matches.
pub fn suggest(name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let words: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !["and", "the", "for", "with", "introduction"].contains(w))
        .collect();
    let mut scored: Vec<(usize, usize, String)> = Vec::new();
    for (pos, icon) in index().into_iter().enumerate() {
        let label = icon.label.to_lowercase();
        let keys: Vec<&str> = label.split(' ').filter(|w| w.len() >= 3).collect();
        // earlier words weigh more: "Soil Mechanics" is about soil first
        let hits: usize = words
            .iter()
            .enumerate()
            .filter(|(_, w)| **w == icon.id || keys.iter().any(|k| akin(k, w)))
            .map(|(i, _)| 2 * (words.len() - i))
            .sum();
        // a listed word says more than any one word of the label, less than two
        let listed = SYNONYMS
            .iter()
            .filter(|(word, id)| *id == icon.id && name.contains(word))
            .count();
        let hits = hits.max(listed * (2 * words.len() + 1));
        if hits > 0 {
            scored.push((hits, pos, icon.id));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<String> = chinese(&name).into_iter().map(str::to_owned).collect();
    for (_, _, id) in scored {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// An icon by the name the picker shows (`Structural analysis`) or its id, whatever the case.
pub fn named(name: &str) -> Option<Icon> {
    let name = name.trim();
    index()
        .into_iter()
        .find(|i| i.label.eq_ignore_ascii_case(name) || i.id.eq_ignore_ascii_case(name))
}

pub fn hue_of(id: &str) -> Option<String> {
    index().into_iter().find(|i| i.id == id).map(|i| i.hue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions() {
        assert_eq!(index().len(), 109);
        assert_eq!(suggest("Structural Analysis")[0], "truss");
        assert_eq!(suggest("Soil Mechanics")[0], "soil");
        assert_eq!(suggest("Engineering Mathematics")[0], "sigma");
        assert!(suggest("Introduction to Programming").contains(&"code".to_owned()));
        assert_eq!(suggest("zzz"), Vec::<String>::new());
        for (name, icon) in [
            ("Microeconomics", "curves"),
            ("Constitutional Law", "pillars"),
            ("Capstone Project", "flag"),
            ("Differential Equations", "integral"),
            ("International Relations", "globe"),
            ("Computer Graphics", "cube"),
            ("Data Structures", "tree"),
            ("Power Electronics", "scr"),
            ("Fluid Mechanics", "hydraulics"),
            ("Computer Networks", "network"),
            ("Statistics", "bell"),
            ("结构力学", "truss"),
            ("土力學", "soil"),
            ("流体力学", "hydraulics"),
            ("材料力学", "beam"),
            ("数据结构与算法", "tree"),
            ("高等数学", "sigma"),
            ("大學英文寫作", "speech"),
        ] {
            assert_eq!(suggest(name)[0], icon, "{name}");
        }
        let ids: Vec<String> = index().into_iter().map(|i| i.id).collect();
        for (word, icon) in SYNONYMS.iter().chain(CHINESE) {
            assert!(ids.iter().any(|i| i == icon), "{word} names no icon");
        }
        assert_eq!(hue_of("truss").as_deref(), Some("teal"));
    }
}
