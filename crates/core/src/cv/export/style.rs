//! A style folder of the user's own, copied into an export.

use std::path::{Path, PathBuf};

use super::{DATA_LATEX, DATA_TYPST, Export, Format, NOT_STYLE};
use crate::{Error, Result};

/// Folders inside folders, at most: more is a link that leads round in a circle.
const DEEPEST: usize = 8;

/// The files of a style folder, as paths inside it; `inside` is the part of it being read. Hidden
/// files (`.git`) are not part of a style. `out` is the export's own folder: it may be inside the
/// style's, and so may earlier exports; neither is part of the style.
fn style_files(style: &Path, inside: &Path, out: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let from = style.join(inside);
    let list = std::fs::read_dir(&from).map_err(|_| {
        Error::Rule(format!(
            "The style folder {} was not found. Choose the style again.",
            from.display()
        ))
    })?;
    let top = inside.as_os_str().is_empty();
    for item in list {
        let name = item?.file_name();
        let path = from.join(&name);
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        // a link to a folder is one too
        if !path.is_dir() {
            if !(top && NOT_STYLE.iter().any(|s| name.eq_ignore_ascii_case(s))) {
                files.push(inside.join(name));
            }
            continue;
        }
        let real = path.canonicalize()?;
        let export =
            real == out || path.join(DATA_LATEX).exists() || path.join(DATA_TYPST).exists();
        let circle = from.canonicalize()?.starts_with(&real);
        if !export && !circle && inside.components().count() < DEEPEST {
            style_files(style, &inside.join(name), out, files)?;
        }
    }
    Ok(())
}

/// Whether one of the style's files reads the data file; `\input{cv-data}` leaves out the ending.
fn reads_data(style: &Path, files: &[PathBuf], format: Format) -> bool {
    let (endings, data): (&[&str], &str) = match format {
        Format::Latex => (&["tex", "sty", "cls", "ltx", "def"], "cv-data"),
        Format::Typst => (&["typ"], DATA_TYPST),
    };
    files.iter().any(|f| {
        f.extension()
            .is_some_and(|e| endings.iter().any(|x| e.eq_ignore_ascii_case(x)))
            && std::fs::read(style.join(f))
                .is_ok_and(|b| String::from_utf8_lossy(&b).contains(data))
    })
}

/// Copies a style folder into the export's, keeping every file already there.
pub(super) fn copy_style(style: &Path, e: &Export) -> Result<()> {
    let mut files = Vec::new();
    // listed whole first: the copies may land in the folder being listed
    style_files(style, Path::new(""), &e.folder.canonicalize()?, &mut files)?;
    if !reads_data(style, &files, e.format) {
        return Err(Error::Rule(format!(
            "No file in {} reads {}, so the document would be that folder's sample and not your \
             CV. Choose Plain one-column, or a style that reads that file.",
            style.display(),
            e.format.data_file()
        )));
    }
    for file in files {
        let to = e.folder.join(&file);
        if to.exists() {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let from = style.join(&file);
        std::fs::copy(&from, to).map_err(|_| {
            Error::Rule(format!(
                "{} could not be copied. Check that it opens, or take it out of the style folder, \
                 then export again.",
                from.display()
            ))
        })?;
    }
    Ok(())
}
