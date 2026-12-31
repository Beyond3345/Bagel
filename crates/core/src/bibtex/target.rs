//! Which `.bib` files a project's document loads, by Spectrum's rule, and the one write: an append.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// The `.bib` files the document of the project at `root` loads, by Spectrum's rule. The first is the
/// one an add goes to; when none is loaded it is the only one, and may not exist yet.
pub fn project_bibs(root: &Path) -> Vec<PathBuf> {
    let files = project_files(root);
    let read = |f: &str| std::fs::read(root.join(f)).ok();
    let main = main_document(root).filter(|m| root.join(m).is_file());
    let mut docs = Vec::new();
    if let Some(main) = &main {
        // only this one and what it brings in: an old draft beside it may load another file
        visit(main, folder_of(main), &read, &mut docs, &mut Vec::new());
    } else {
        for f in files.iter().filter(|f| Kind::of(f).is_some()) {
            if let Some(text) = read(f) {
                docs.push(Doc::new(f, folder_of(f), &String::from_utf8_lossy(&text)));
            }
        }
    }
    let has = |ext: &str| files.iter().any(|f| f.to_lowercase().ends_with(ext));
    let typst = main.as_deref().map_or_else(
        || has(".typ") && !has(".tex"),
        |m| Kind::of(m) == Some(Kind::Typst),
    );
    let picked = pick_bibs(&files, &docs, typst);
    picked.into_iter().map(|f| root.join(f)).collect()
}

/// Spectrum's own note of which document the project is.
fn main_document(root: &Path) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        main_file: Option<String>,
    }
    let text = std::fs::read_to_string(root.join(".spectrum/project.json")).ok()?;
    let main = serde_json::from_str::<Meta>(&text).ok()?.main_file?;
    let main = normal(&main);
    (!main.is_empty()).then_some(main)
}

/// Every file of the project as Spectrum lists them, '/'-separated: links to files too, no limit,
/// only its own folders left out.
fn project_files(root: &Path) -> Vec<String> {
    let (mut out, mut dirs) = (Vec::new(), vec![(root.to_path_buf(), String::new())]);
    while let Some((dir, at)) = dirs.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                out.push(format!("{at}{name}"));
            } else if !NOT_LISTED.contains(&name.as_ref()) && !name.starts_with("_minted-") {
                dirs.push((e.path(), format!("{at}{name}/")));
            }
        }
    }
    out
}

const NOT_LISTED: [&str; 6] = [
    ".git",
    ".spectrum",
    ".compile",
    ".snapshots",
    "node_modules",
    "target",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Latex,
    Typst,
    Markdown,
}

impl Kind {
    fn of(file: &str) -> Option<Self> {
        match file.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "tex" | "ltx" => Some(Self::Latex),
            "typ" => Some(Self::Typst),
            "md" | "markdown" => Some(Self::Markdown),
            _ => None,
        }
    }
}

/// A source file, and the `.bib` names in it.
pub(super) struct Doc {
    kind: Kind,
    /// The folder its names start from: LaTeX's is the main document's, else its own.
    folder: String,
    pub(super) named: Vec<String>,
}

impl Doc {
    pub(super) fn new(file: &str, main_folder: &str, text: &str) -> Self {
        let kind = Kind::of(file).unwrap_or(Kind::Latex);
        let (named, folder) = match kind {
            Kind::Latex => (
                arguments(
                    &without_comments(text),
                    &["\\bibliography", "\\addbibresource"],
                ),
                main_folder,
            ),
            Kind::Typst => (typst_bibs(&typst_code(text)), folder_of(file)),
            Kind::Markdown => (front_matter(text), folder_of(file)),
        };
        Self {
            kind,
            folder: folder.to_owned(),
            named,
        }
    }

    /// Which of the project's `.bib` files a name in this document means: the one at that path, else
    /// the only one so called, as a `BIBINPUTS` of the user's own might find it.
    fn find(&self, name: &str, bibs: &[&String]) -> Option<String> {
        let mut name = name.trim().replace('\\', "/");
        if !name.to_lowercase().ends_with(".bib") {
            name.push_str(".bib");
        }
        let from_root = normal(name.trim_start_matches('/'));
        let at = if name.starts_with('/') {
            from_root.clone()
        } else {
            normal(&format!("{}{name}", self.folder))
        };
        let has = |f: &String| bibs.contains(&f);
        if has(&at) {
            return Some(at);
        }
        if self.kind == Kind::Latex && has(&from_root) {
            return Some(from_root);
        }
        let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_lowercase();
        let mut same = bibs.iter().filter(|f| base(f) == base(&at));
        match (same.next(), same.next()) {
            (Some(one), None) => Some((*one).clone()),
            _ => None,
        }
    }
}

/// A document and the ones it brings in; false when it isn't there.
fn visit(
    file: &str,
    main_folder: &str,
    read: &impl Fn(&str) -> Option<Vec<u8>>,
    docs: &mut Vec<Doc>,
    seen: &mut Vec<String>,
) -> bool {
    if seen.iter().any(|s| s == file) {
        return true;
    }
    let Some(text) = read(file) else { return false };
    seen.push(file.to_owned());
    let text = String::from_utf8_lossy(&text);
    let doc = Doc::new(file, main_folder, &text);
    let own = folder_of(file);
    // where each could be, the likeliest first
    let next: Vec<Vec<String>> = match doc.kind {
        Kind::Latex => arguments(
            &without_comments(&text),
            &["\\input", "\\include", "\\subfile"],
        )
        .into_iter()
        .map(|name| {
            let folders = [main_folder, "", own];
            let at = folders.map(|f| normal(&format!("{f}{}", name.trim())));
            at.iter()
                .flat_map(|f| [format!("{f}.tex"), f.clone()])
                .collect()
        })
        .collect(),
        Kind::Typst => typst_parts(&typst_code(&text))
            .into_iter()
            .map(|name| {
                vec![match name.strip_prefix('/') {
                    Some(rest) => normal(rest),
                    None => normal(&format!("{own}{name}")),
                }]
            })
            .collect(),
        Kind::Markdown => Vec::new(),
    };
    docs.push(doc);
    for at in next {
        let mut sources = at.iter().filter(|f| Kind::of(f).is_some());
        sources.find(|f| visit(f, main_folder, read, docs, seen));
    }
    true
}

/// The `.bib` files the documents load; else `references.bib`; else the first one; else a new
/// `references.bib` (`refs.bib` in a Typst project). In the order `references.bib`, then
/// shallowest, then by name. `files` are '/'-separated paths inside the project.
pub(super) fn pick_bibs(files: &[String], docs: &[Doc], typst: bool) -> Vec<String> {
    let mut bibs: Vec<&String> = files
        .iter()
        .filter(|f| f.to_lowercase().ends_with(".bib"))
        .collect();
    bibs.sort_by(|a, b| {
        (*b == "references.bib")
            .cmp(&(*a == "references.bib"))
            .then(a.split('/').count().cmp(&b.split('/').count()))
            .then(a.cmp(b))
    });
    let loaded: Vec<String> = docs
        .iter()
        .flat_map(|d| d.named.iter().filter_map(|n| d.find(n, &bibs)))
        .collect();
    let first = bibs.first().map(|b| (*b).clone());
    bibs.retain(|b| loaded.contains(b));
    if bibs.is_empty() {
        let new = if typst { "refs.bib" } else { "references.bib" };
        return vec![first.unwrap_or_else(|| new.to_owned())];
    }
    bibs.into_iter().cloned().collect()
}

/// `chapters/` of `chapters/one.tex`; empty at the top.
fn folder_of(file: &str) -> &str {
    file.rfind('/').map_or("", |k| &file[..=k])
}

/// A path inside the project without `.` and `..`.
fn normal(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    out.join("/")
}

/// What stands between the braces after each of these commands, split at commas.
fn arguments(tex: &str, commands: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for cmd in commands {
        for (i, _) in tex.match_indices(cmd) {
            let mut r = &tex[i + cmd.len()..];
            if r.starts_with(|c: char| c.is_ascii_alphabetic()) {
                continue;
            }
            r = r.trim_start();
            if let Some(opts) = r.strip_prefix('[') {
                r = opts.split_once(']').map_or("", |(_, a)| a).trim_start();
            }
            if let Some((list, _)) = r.strip_prefix('{').and_then(|x| x.split_once('}')) {
                out.extend(list.split(',').map(str::to_owned));
            }
        }
    }
    out
}

/// The strings of each `bibliography("a.bib")` or `bibliography(("a.bib", "b.bib"))`, also one given
/// to a template as an argument.
fn typst_bibs(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, call) in code.match_indices("bibliography(") {
        let before = code[..i].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '\\')) {
            continue;
        }
        let r = code[i + call.len()..].trim_start();
        if let Some(list) = r.strip_prefix('(') {
            let list = list.split(')').next().unwrap_or("");
            out.extend(list.split('"').skip(1).step_by(2).map(str::to_owned));
        } else if let Some(one) = r.strip_prefix('"') {
            out.extend(one.split('"').next().map(str::to_owned));
        }
    }
    out
}

/// The files of `include "a.typ"` and `import "a.typ"`.
fn typst_parts(code: &str) -> Vec<String> {
    ["include", "import"]
        .iter()
        .flat_map(|word| code.match_indices(word))
        .filter_map(|(i, word)| {
            let inside = code[i + word.len()..].trim_start().strip_prefix('"')?;
            Some(inside.split('"').next()?.to_owned())
        })
        .collect()
}

/// Typst without its comments; a `//` inside a string or an address stays.
fn typst_code(s: &str) -> String {
    let (mut out, mut rest, mut quoted) = (String::new(), s, false);
    while let Some(c) = rest.chars().next() {
        if !quoted && rest.starts_with("/*") {
            rest = rest[2..].split_once("*/").map_or("", |(_, r)| r);
            continue;
        }
        if !quoted && rest.starts_with("//") && !out.ends_with(':') {
            rest = rest.find('\n').map_or("", |k| &rest[k..]);
            continue;
        }
        // ponytail: a lone `"` in prose ends at its line; a real reader if that matters
        quoted = (quoted != (c == '"')) && c != '\n';
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The `bibliography:` of a Markdown file's YAML front matter: one name or a list.
fn front_matter(source: &str) -> Vec<String> {
    let Some(body) = source
        .strip_prefix("---\n")
        .or_else(|| source.strip_prefix("---\r\n"))
    else {
        return Vec::new();
    };
    let lines: Vec<&str> = body
        .lines()
        .take_while(|l| *l != "---" && *l != "...")
        .collect();
    let Some(at) = lines.iter().position(|l| l.starts_with("bibliography:")) else {
        return Vec::new();
    };
    let unquote = |s: &str| s.trim().trim_matches(['"', '\'']).to_owned();
    let inline = lines[at]["bibliography:".len()..].trim();
    let names: Vec<String> = if inline.is_empty() {
        lines[at + 1..]
            .iter()
            .take_while(|l| l.trim_start().starts_with('-'))
            .map(|l| unquote(l.trim_start().trim_start_matches('-')))
            .collect()
    } else {
        inline
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split(',')
            .map(unquote)
            .collect()
    };
    names.into_iter().filter(|s| !s.is_empty()).collect()
}

/// TeX comments gone, escaped `\%` kept.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                out.extend(chars.next());
            }
            '%' => {
                while chars.peek().is_some_and(|n| *n != '\n' && *n != '\r') {
                    chars.next();
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// A `.bib` to read from: a missing one is empty, and one that isn't UTF-8 is read as UTF-16 when it says
/// so. Else only the bytes that aren't UTF-8 are read as Latin-1: one bad byte leaves the rest as it is.
pub fn read(file: &Path) -> Result<String> {
    read_noting(file).map(|(text, _)| text)
}

/// `read`, and whether some of it was a guess.
pub fn read_noting(file: &Path) -> Result<(String, bool)> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(e.into()),
    };
    let wide = |pair: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| pair(*c))
            .collect();
        String::from_utf16_lossy(&units)
    };
    Ok(match bytes.get(..2) {
        Some([0xff, 0xfe]) => (wide(u16::from_le_bytes), false),
        Some([0xfe, 0xff]) => (wide(u16::from_be_bytes), false),
        _ => {
            let text = bytes.utf8_chunks().flat_map(|c| {
                let odd = c.invalid().iter().map(|b| char::from(*b));
                c.valid().chars().chain(odd)
            });
            (text.collect(), std::str::from_utf8(&bytes).is_err())
        }
    })
}

/// Appends one entry as Spectrum does: every existing byte untouched, one blank line between entries, the
/// file's own line ending. Creates the file (and its folder) when it is new. Refused when the file isn't
/// UTF-8: the entry's bytes would be in another encoding than the rest.
pub fn append(file: &Path, entry: &str) -> Result<()> {
    let existing = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(Error::Rule(format!(
                "{} isn't saved as UTF-8 text, so Bagel won't add to it. Save it as UTF-8 in your editor, \
                 then add the reference again.",
                file.file_name().unwrap_or_default().to_string_lossy()
            )));
        }
        Err(e) => return Err(e.into()),
    };
    let eol = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let sep = if existing.trim().is_empty()
        || existing.ends_with("\n\n")
        || existing.ends_with("\r\n\r\n")
    {
        String::new()
    } else if existing.ends_with('\n') {
        eol.to_owned()
    } else {
        format!("{eol}{eol}")
    };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    f.write_all(
        format!(
            "{sep}{}{eol}",
            entry.trim().replace("\r\n", "\n").replace('\n', eol)
        )
        .as_bytes(),
    )?;
    Ok(())
}
