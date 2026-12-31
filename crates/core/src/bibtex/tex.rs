//! TeX as people read it, and titles as they are compared.

use unicode_normalization::UnicodeNormalization as _;

use super::squash;
use crate::links::nfc;

/// The combining mark an accent command puts on the letter after it.
fn accent(name: &str) -> Option<char> {
    Some(match name {
        "`" => '\u{300}',
        "'" => '\u{301}',
        "^" => '\u{302}',
        "~" => '\u{303}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "." => '\u{307}',
        "\"" => '\u{308}',
        "r" => '\u{30a}',
        "H" => '\u{30b}',
        "v" => '\u{30c}',
        "d" => '\u{323}',
        "c" => '\u{327}',
        "k" => '\u{328}',
        "b" => '\u{331}',
        _ => return None,
    })
}

/// Commands that stand for a character: letters, Greek, and the signs titles use.
const SYMBOLS: &[(&str, &str)] = &[
    ("ss", "ß"),
    ("o", "ø"),
    ("O", "Ø"),
    ("ae", "æ"),
    ("AE", "Æ"),
    ("oe", "œ"),
    ("OE", "Œ"),
    ("aa", "å"),
    ("AA", "Å"),
    ("l", "ł"),
    ("L", "Ł"),
    ("i", "ı"),
    ("j", "ȷ"),
    ("dh", "ð"),
    ("DH", "Ð"),
    ("dj", "đ"),
    ("DJ", "Đ"),
    ("th", "þ"),
    ("TH", "Þ"),
    ("alpha", "α"),
    ("beta", "β"),
    ("gamma", "γ"),
    ("delta", "δ"),
    ("epsilon", "ε"),
    ("varepsilon", "ε"),
    ("zeta", "ζ"),
    ("eta", "η"),
    ("theta", "θ"),
    ("vartheta", "ϑ"),
    ("iota", "ι"),
    ("kappa", "κ"),
    ("lambda", "λ"),
    ("mu", "μ"),
    ("nu", "ν"),
    ("xi", "ξ"),
    ("pi", "π"),
    ("rho", "ρ"),
    ("sigma", "σ"),
    ("tau", "τ"),
    ("upsilon", "υ"),
    ("phi", "φ"),
    ("varphi", "φ"),
    ("chi", "χ"),
    ("psi", "ψ"),
    ("omega", "ω"),
    ("Gamma", "Γ"),
    ("Delta", "Δ"),
    ("Theta", "Θ"),
    ("Lambda", "Λ"),
    ("Xi", "Ξ"),
    ("Pi", "Π"),
    ("Sigma", "Σ"),
    ("Upsilon", "Υ"),
    ("Phi", "Φ"),
    ("Psi", "Ψ"),
    ("Omega", "Ω"),
    ("times", "×"),
    ("cdot", "·"),
    ("pm", "±"),
    ("le", "≤"),
    ("leq", "≤"),
    ("ge", "≥"),
    ("geq", "≥"),
    ("approx", "≈"),
    ("sim", "∼"),
    ("infty", "∞"),
    ("to", "→"),
    ("rightarrow", "→"),
    ("degree", "°"),
    ("textdegree", "°"),
    ("textendash", "–"),
    ("textemdash", "—"),
    ("textquoteleft", "‘"),
    ("textquoteright", "’"),
    ("textquotedblleft", "“"),
    ("textquotedblright", "”"),
    ("textquotesingle", "'"),
    ("textasciitilde", "~"),
    ("ldots", "…"),
    ("dots", "…"),
    ("textregistered", "®"),
    ("texttrademark", "™"),
    ("LaTeX", "LaTeX"),
    ("TeX", "TeX"),
    ("BibTeX", "BibTeX"),
];

/// One character of text, with the accents waiting for it (innermost last in `marks`).
fn put(out: &mut String, marks: &mut Vec<char>, c: char) {
    if !c.is_alphabetic() {
        marks.clear();
    }
    out.push(match c {
        'ı' if !marks.is_empty() => 'i',
        'ȷ' if !marks.is_empty() => 'j',
        _ => c,
    });
    out.extend(marks.drain(..).rev());
}

/// TeX as plain text in NFC: braces and `$` gone, `\&` as `&`, accents on their letters
/// (`G{\"o}del` → `Gödel`), Greek and a few signs as characters, `--` and TeX quotes as what they
/// print, a link's address left out, other commands dropped with their argument's text kept.
// ponytail: covers what bibliography titles and names use; Spectrum ports pylatexenc for the rest
pub fn latex_to_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut marks: Vec<char> = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '$' => {}
            // an accent on nothing: `\'{}`
            '}' => marks.clear(),
            '~' => put(&mut out, &mut marks, ' '),
            '-' if chars.next_if_eq(&'-').is_some() => {
                let long = chars.next_if_eq(&'-').is_some();
                put(&mut out, &mut marks, if long { '—' } else { '–' });
            }
            '`' if chars.next_if_eq(&'`').is_some() => put(&mut out, &mut marks, '“'),
            '\'' if chars.next_if_eq(&'\'').is_some() => put(&mut out, &mut marks, '”'),
            c if c.is_whitespace() && !marks.is_empty() => {}
            '\\' => match chars.next() {
                Some(n) if n.is_ascii_alphabetic() => {
                    let mut name = String::from(n);
                    while let Some(n) = chars.next_if(char::is_ascii_alphabetic) {
                        name.push(n);
                    }
                    while chars.next_if_eq(&' ').is_some() {}
                    if name == "href" && chars.peek() == Some(&'{') {
                        let mut deep = 0;
                        for c in chars.by_ref() {
                            deep += i32::from(c == '{') - i32::from(c == '}');
                            if deep == 0 {
                                break;
                            }
                        }
                        continue;
                    }
                    if let Some(m) = accent(&name) {
                        marks.push(m);
                    } else if let Some((_, text)) = SYMBOLS.iter().find(|(n, _)| *n == name) {
                        for c in text.chars() {
                            put(&mut out, &mut marks, c);
                        }
                    }
                }
                // a hyphenation point, an italic correction, a negative space, math delimiters
                Some('-' | '/' | '!' | '(' | ')' | '[' | ']') | None => {}
                // a line break and thin spaces
                Some('\\' | ',' | ';' | ':') => put(&mut out, &mut marks, ' '),
                Some(n) => match accent(n.encode_utf8(&mut [0; 4])) {
                    Some(m) => marks.push(m),
                    None => put(&mut out, &mut marks, n),
                },
            },
            _ => put(&mut out, &mut marks, c),
        }
    }
    nfc(&squash(&out))
}

/// A web address without its TeX: `\url{https://example.org/a\_b}` → `https://example.org/a_b`.
pub fn plain_url(s: &str) -> String {
    let mut s = s.to_owned();
    for tilde in [
        "\\~{}",
        "{\\textasciitilde}",
        "\\textasciitilde{}",
        "\\textasciitilde",
    ] {
        s = s.replace(tilde, "~");
    }
    if let Some((_, inside)) = s.split_once("\\url{").or_else(|| s.split_once("\\href{")) {
        s = inside.split('}').next().unwrap_or("").to_owned();
    }
    for c in ["_", "%", "&", "#", "~", "$"] {
        s = s.replace(&format!("\\{c}"), c);
    }
    s.trim().to_owned()
}

/// Latin letters Unicode doesn't take apart into a plain letter and an accent.
const FOLD: &[(char, &str)] = &[
    ('đ', "d"),
    ('ð', "d"),
    ('ħ', "h"),
    ('ı', "i"),
    ('ȷ', "j"),
    ('ŀ', "l"),
    ('ł', "l"),
    ('ŉ', "n"),
    ('ø', "o"),
    ('ŧ', "t"),
    ('ß', "ss"),
    ('æ', "ae"),
    ('œ', "oe"),
    ('þ', "th"),
];

/// A title as titles are compared: TeX read, lower case, accents on Latin letters folded however they
/// were typed, only letters and digits, one space between words.
pub fn normalise_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in nfc(&latex_to_text(s).to_lowercase()).chars() {
        // a mark with no composed letter belongs to the letter before it
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        if !c.is_alphanumeric() {
            gap = true;
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        if let Some((_, to)) = FOLD.iter().find(|(from, _)| *from == c) {
            out.push_str(to);
        } else {
            let plain = std::iter::once(c).nfd().next();
            out.push(plain.filter(char::is_ascii_alphabetic).unwrap_or(c));
        }
    }
    out
}
