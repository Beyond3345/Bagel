# Build Bagel

You are building Bagel: a native Rust and GPUI app for university students. It tracks courses and assessments by year and term, opens the Spectrum project folder each piece of work is written in, keeps a library of academic reference material, and records a CV (experience, reference letters, applications) that Spectrum typesets from a template. Spectrum is the owner's own LaTeX and Typst editor, and this app is its sibling.

You are working in the Bagel repository (`~/Documents/CodingProjects/Bagel`, private on GitHub as `Beyond3345/Bagel`). It holds only `docs/` so far. Build here.

## Read these before writing any code

1. **The plan.** `docs/app-plan.html` in this repository. It is already in this repository as `docs/app-plan.html`; it is the specification. It holds the scope, the SQL schema (already tested in SQLite), eleven UI renders, the course icon set and the roadmap. Each render is followed by a list of decisions. Those lists are requirements.
2. **Spectrum.** `~/Documents/CodingProjects/OpenPrism/spectrum/spectrum-native`. Read `Cargo.toml`, `CODING_STANDARD.md`, `DECISIONS.md` and `DEPENDENCY_AUDIT.md`, then the crates `spectrum-theme` and `spectrum-ui`, and the parts of `spectrum-app` and `spectrum-core` the plan names (`instance.rs`, `shell/os.rs`, `project.rs`, `template.rs`). Follow its coding standard in this repository.
3. **The Python original, uniToolkit**, the coursework this app is rebuilt from, for the behaviour to port: grade formulas, the CV categoriser and three-tier match, and the README's test cases. The code is in `~/Documents/CodingProjects/uniToolkit/unitoolkit` and the README is one folder up.
4. **The owner's CV templates**, which define what the CV area must record and what an export must write:
   - `~/OneDrive/大學/CV/cv.tex`
   - `~/OneDrive/大學/CoverLetter/cover_letter.tex`
   - `~/OneDrive/大學/CoverLetter/LetterCV.tex`

Everything outside this repository is read-only. Never edit Spectrum, its data folder, the Python project or the templates. The templates contain the owner's personal details: do not copy their content into this repository, its tests, its fixtures or its commit messages. Use invented sample data.

## Decisions already made

- Rust, edition 2024, the toolchain in Spectrum's `rust-toolchain.toml`. GPUI through the same exact pins as Spectrum (`gpui-kit`, and `gpui = { package = "gpui-pre" }`): take the versions from Spectrum's `Cargo.toml` and never add a second GPUI package. No webview.
- Two crates: `core` (data and rules, no GPUI) and `app`. No command-line interface.
- Bagel is separate from Spectrum's crates (owner decision, 8 December 2026, after Phase 0): no path dependency on `spectrum-theme`, `spectrum-ui` or any other Spectrum crate. Bagel builds its controls on `gpui-kit` directly and keeps its own theme in `crates/app/src/theme.rs`. Spectrum stays the reference for the coding standard, the GPUI pins and how its project list and single-instance handover work.
- Storage: one SQLite file through `rusqlite` with `bundled-sqlcipher-vendored-openssl`, the rusqlite version Spectrum uses. Foreign keys on, default journal mode, migrations by `PRAGMA user_version`, one FTS5 trigram table with a `LIKE` fallback for queries under three characters.
- The lock and encryption are separate and both off by default. Encryption requires the lock; the lock does not require encryption. The plan's "How the lock and encryption work" section is the design.
- No network calls in version 1 except the updater, which checks for and downloads a new version and comes with packaging in the release phase. No mail module.
- Linked folders and files are opened, never edited, moved or copied. Two exceptions: attachments on CV records, letters and applications are stored inside the database, and adding a reference to an assessment appends its BibTeX entry to the linked Spectrum project's `.bib`, leaving every existing byte as it was. Bagel never edits or deletes a `.bib` entry.
- The CV is recorded here and typeset in Spectrum. An export writes a data file beside a template and opens the folder in Spectrum. This app renders no pages.

## Interface rules

These are the owner's standing preferences. The renders already follow them.

- Calm pastel colour, used for orientation only, with a neutral "Simple" style in Settings. No filled or gradient buttons.
- Colour values are Bagel's own Wenyuan palette, in the plan's "Colour: the Wenyuan palette" section: twelve hues with a light and a dark text colour and a pastel fill each, plus the paper and roof-ink surfaces. The twelve slot names are Bagel's own (red, orange, amber, olive, green, emerald, teal, cyan, blue, purple, magenta, grey); store the slot name, never a colour. All colour values live in `theme.rs`.
- Thin-stroke line icons everywhere, beside their labels. The course icons are in the plan page's script: extract them to SVG files (24 by 24, 1.8 stroke, `currentColor`).
- The same title bar on every screen: Home at the top left, and a visible, clickable command-palette field.
- Low clutter: collapsible groups, resizable panels, Settings grouped and searchable.
- Errors in plain language with a fix, an Original toggle beside them, and a default in Settings.
- Native behaviour on macOS, Windows and Linux: title-bar buttons are non-drag regions, overlays swallow clicks, system fonts with the Traditional Chinese fonts the plan names.

## How to work

- Follow the roadmap in the plan one phase at a time. Do Phase 0 now and nothing after it.
- Phase 0 is a set of spikes, each settling one risk: a themed empty window on Spectrum's pins; Traditional Chinese typed into a text field; Spectrum's project list read and one folder opened in Spectrum; a SQLCipher build with one file converted from plain to encrypted and back; the system fingerprint prompt from a test button; what `spectrum-ui` brings with it, and what `spectrum-references` would bring for its BibTeX parser and duplicate rule (too heavy means a small parser in `core` with Spectrum's parser tests ported). Checks that need Windows go into a checklist file for the owner to run. Do not report them as passing.
- Rules live in `core` with a test each against an in-memory database: grade maths, strict date parsing, the weight check, the term and GPA sums, LaTeX escaping, the search fallback.
- Run what you build. After each interface step, launch the app, compare it with the matching render, and say what you saw. Say so when you could not check something.
- Keep it small: no abstraction with one implementation, no dependency for what a few lines do, nothing from the roadmap's "Later" list.
- Commit after each working step to this repository. Push only when the owner asks.
- When the plan turns out to be wrong or impossible on some point, stop and report what you found and what you recommend. Do not work around it quietly.
- When Phase 0 is done, stop and report: what works, what failed, what you could not test, and what the plan should change before Phase 1.
