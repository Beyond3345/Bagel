//! Bagel's own messages in a small file in the data folder, for a problem report. Paths, addresses
//! and quoted names are taken out before anything is written: the data may be encrypted, and a
//! report is public.

use std::fs::File;
use std::io::{self, Seek as _, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

const NAME: &str = "bagel.log";
/// The file starts over at this size.
const MOST: u64 = 1_000_000;

struct Cleaned {
    file: File,
    size: u64,
}

impl Write for Cleaned {
    /// `tracing` writes a whole message at once.
    fn write(&mut self, message: &[u8]) -> io::Result<usize> {
        let text = clean(&String::from_utf8_lossy(message));
        if self.size + text.len() as u64 > MOST {
            self.file.set_len(0)?;
            self.file.seek(SeekFrom::Start(0))?;
            self.size = 0;
        }
        self.file.write_all(text.as_bytes())?;
        self.size += text.len() as u64;
        Ok(message.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Messages go to the terminal and, when `dir` can be written, to the file there; a crash too.
pub fn start(dir: &Path) {
    let file = File::options()
        .create(true)
        .append(true)
        .open(dir.join(NAME));
    let file = file.and_then(|file| {
        let size = file.metadata()?.len();
        Ok(Mutex::new(Cleaned { file, size }))
    });
    let to_file = file.ok().map(|f| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(f)
    });
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("info"))
        .with(tracing_subscriber::fmt::layer())
        .with(to_file)
        .init();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("crashed: {info}");
        before(info);
    }));
}

/// The last `lines` messages.
pub fn last(dir: &Path, lines: usize) -> String {
    let text = std::fs::read(dir.join(NAME)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Where a path or an address begins in `s`, if at its start: `/Users`, `~/`, `C:\`, `https://`.
fn private(s: &str, before: Option<char>) -> Option<&'static str> {
    let b = s.as_bytes();
    let own = before.is_none_or(|c| !c.is_alphanumeric());
    if own && (s.starts_with("http://") || s.starts_with("https://")) {
        return Some("<address>");
    }
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b"\\/".contains(&b[2]);
    let rooted = b.len() > 1 && b[0] == b'/' && !b[1].is_ascii_whitespace();
    let path = drive || rooted || s.starts_with("~/") || s.starts_with("\\\\");
    (own && path).then_some("<path>")
}

/// `text` without paths, addresses and what stands in curly quotes. A path may have spaces, so it
/// goes on to a quotation mark, a closing bracket, `: ` or the end of the line.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let (mut rest, mut before) = (text, None);
    while let Some(c) = rest.chars().next() {
        let (what, end) = if c == '\u{201c}' {
            ("\u{201c}\u{2026}", rest.find(['\u{201d}', '\n']))
        } else if let Some(what) = private(rest, before) {
            let stop = rest.find(['"', '\'', '\u{201d}', ')', '\n']);
            let colon = rest.find(": ");
            (what, stop.into_iter().chain(colon).min())
        } else {
            out.push(c);
            (rest, before) = (&rest[c.len_utf8()..], Some(c));
            continue;
        };
        out += what;
        rest = &rest[end.unwrap_or(rest.len())..];
        before = None;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_private_is_written() {
        for (from, to) in [
            (
                "can't read /Users/me/One Drive/Y1T1/essay.pdf: gone\nnext",
                "can't read <path>: gone\nnext",
            ),
            (r#"at "C:\Users\me\a b.pdf" (2)"#, r#"at "<path>" (2)"#),
            ("asked https://moodle.example.edu/x?id=3", "asked <address>"),
            (
                "\u{201c}Soil 1\u{201d} is taken",
                "\u{201c}\u{2026}\u{201d} is taken",
            ),
            // times, versions and fractions stay
            (
                "10:42:07 bagel::sync 3/4 and/or",
                "10:42:07 bagel::sync 3/4 and/or",
            ),
            ("crates/app/src/ui.rs:12:5", "crates/app/src/ui.rs:12:5"),
        ] {
            assert_eq!(clean(from), to);
        }
    }

    #[test]
    fn the_file_starts_over() {
        let dir = std::env::temp_dir().join(format!("bagel-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = File::options()
            .create(true)
            .append(true)
            .open(dir.join(NAME));
        let mut log = Cleaned {
            file: file.unwrap(),
            size: MOST - 3,
        };
        log.write_all(b"one\n").unwrap();
        log.write_all(b"two\nthree\n").unwrap();
        assert_eq!(last(&dir, 2), "two\nthree");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
