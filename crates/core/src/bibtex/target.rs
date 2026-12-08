//! Which `.bib` an add goes to, by Spectrum's rule, and the one write: an append.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::Result;

/// The `.bib` an add to the project at `root` goes to, by Spectrum's rule (see [`pick_bib`]).
pub fn choose_bib(root: &Path) -> PathBuf {
    let files: Vec<String> = crate::links::walk(root)
        .into_iter()
        .filter_map(|(p, _)| {
            let rel = p.strip_prefix(root).ok()?;
            Some(
                rel.iter()
                    .map(|c| c.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
            )
        })
        .collect();
    let has = |ext: &str| files.iter().any(|f| f.to_lowercase().ends_with(ext));
    let sources: Vec<String> = files
        .iter()
        .filter(|f| {
            let f = f.to_lowercase();
            [".tex", ".typ", ".md", ".markdown"]
                .iter()
                .any(|e| f.ends_with(e))
        })
        .filter_map(|f| std::fs::read_to_string(root.join(f)).ok())
        .collect();
    root.join(pick_bib(&files, &sources, has(".typ") && !has(".tex")))
}

/// Spectrum's `pick_bib_target`: the `.bib` a source loads; else `references.bib`; else the first one;
/// else a new `references.bib` (`refs.bib` in a Typst project). Candidates in the order `references.bib`,
/// then shallowest, then by name. `files` are '/'-separated paths inside the project.
pub fn pick_bib(files: &[String], sources: &[String], typst: bool) -> String {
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
    bibs.iter()
        .find(|b| loads_bib(sources, b))
        .or_else(|| bibs.first())
        .map_or_else(
            || if typst { "refs.bib" } else { "references.bib" }.to_owned(),
            |b| (*b).clone(),
        )
}

fn base_name(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let name = p.rsplit('/').next().unwrap_or("").to_lowercase();
    name.strip_suffix(".bib").unwrap_or(&name).to_owned()
}

/// Whether a source loads `bib`: `\bibliography{...}` or `\addbibresource{...}`, Typst's
/// `#bibliography("...")`, or a Markdown front matter's `bibliography:`. Matched by file name.
pub fn loads_bib(sources: &[String], bib: &str) -> bool {
    let name = base_name(bib);
    sources.iter().any(|source| {
        let mut names = front_matter(source);
        let tex = without_comments(source);
        for cmd in ["\\bibliography", "\\addbibresource"] {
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
                    names.extend(list.split(',').map(str::to_owned));
                }
            }
        }
        let typst: String = source
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for (i, _) in typst.match_indices("#bibliography(") {
            let r = typst[i + 14..].trim_start();
            if let Some(list) = r.strip_prefix('(') {
                let list = list.split(')').next().unwrap_or("");
                names.extend(list.split('"').skip(1).step_by(2).map(str::to_owned));
            } else if let Some(one) = r.strip_prefix('"') {
                names.extend(one.split('"').next().map(str::to_owned));
            }
        }
        names.iter().any(|n| base_name(n) == name)
    })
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

/// Appends one entry as Spectrum does: every existing byte untouched, one blank line between entries, the
/// file's own line ending. Creates the file (and its folder) when it is new.
pub fn append(file: &Path, entry: &str) -> Result<()> {
    let existing = std::fs::read_to_string(file).unwrap_or_default();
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
