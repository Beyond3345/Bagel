//! Escaping for the LaTeX data file an export writes. Typst gets JSON and needs none.

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chinese = |c: Option<char>| c.is_some_and(|c| c >= '\u{2e80}');
    for (i, c) in s.char_indices() {
        // Chinese text sets these marks in its own font and takes away the space after them; beside
        // Latin letters they are written as commands, which stay in the Latin font.
        let mark = match c {
            '‘' => r"\textquoteleft{}",
            '’' => r"\textquoteright{}",
            '“' => r"\textquotedblleft{}",
            '”' => r"\textquotedblright{}",
            '–' => r"\textendash{}",
            '—' => r"\textemdash{}",
            '…' => r"\textellipsis{}",
            '·' => r"\textperiodcentered{}",
            _ => "",
        };
        if !mark.is_empty() {
            let after = &s[i + c.len_utf8()..];
            let beside = chinese(s[..i].trim_end().chars().next_back())
                || chinese(after.trim_start().chars().next());
            if beside {
                out.push(c);
            } else {
                out.push_str(mark);
            }
            continue;
        }
        match c {
            // LaTeX reads a straight quotation mark as a closing one
            '"' => out.push_str(r"\textquotedbl{}"),
            // text copied from slides or a PDF can hold one, and LaTeX stops at it
            c if c.is_control() && c != '\n' => out.push(' '),
            '\\' => out.push_str(r"\textbackslash{}"),
            '~' => out.push_str(r"\textasciitilde{}"),
            '^' => out.push_str(r"\textasciicircum{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes_every_special_character() {
        assert_eq!(
            escape(r"R&D 50% $5 #1 a_b {x} ~ ^ \"),
            r"R\&D 50\% \$5 \#1 a\_b \{x\} \textasciitilde{} \textasciicircum{} \textbackslash{}"
        );
        assert_eq!(escape("陳大文 plain"), "陳大文 plain");
        assert_eq!(escape("a\u{b}b\u{0}c\u{7f}\nd"), "a b c \nd");
        assert_eq!(
            escape("the \"Best\""),
            r"the \textquotedbl{}Best\textquotedbl{}"
        );
        assert_eq!(
            escape("“real” – it’s…"),
            r"\textquotedblleft{}real\textquotedblright{} \textendash{} it\textquoteright{}s\textellipsis{}"
        );
        assert_eq!(escape("他說 “ 你好 ” 中·文"), "他說 “ 你好 ” 中·文");
    }
}
