# Phase 0 report

Done on macOS (Apple Silicon), 8 December 2026. Nothing was checked on Windows or Linux; those checks are in `docs/windows-checklist.md`.

## What works

- **Workspace on Spectrum's pins.** Two crates, `bagel-core` (no GPUI) and `bagel`, on toolchain 1.99.0 with `gpui-kit =0.11.0`. There is one copy of `gpui-pre` (0.3.14) and no other GPUI package. Spectrum's lints and rustfmt settings are copied over. `cargo fmt`, `cargo clippy --all-targets -D warnings` and `cargo test` are all clean.
- **Themed empty window** (macOS, seen 22:25). `spectrum_theme::init` and `SpectrumTheme::apply(System, …)` give a dark window that follows the system. The title bar has the plan's layout: traffic lights, Home, a breadcrumb, a centred 340 px "Search or run a command ⌘K" field you can click, and the sidebar toggle.
  - Clicking Home registered and did not move the window.
  - The buttons are plain and bordered, never filled.
  - Title-bar controls opt out of the drag area: they block the mouse in GPUI's hit test, which is what Windows' caption test reads, and they prevent default on press.
- **Traditional Chinese.** 功課 and 期末考試 draw correctly in the system font and can be put into a `gpui-kit` text field.
- **Spectrum link.**
  - `bagel-core::spectrum` reads `registry.json`. It refuses any version but 1, and it found 35 projects.
  - The app opened one project in Spectrum through `open -b com.beyond3345.spectrum` while Spectrum was not running.
  - With Spectrum running, the handover writes `"<path>\n"` to `instance.sock`, or to the named pipe on Windows. This is written but was not clicked (see "Not tested").
- **SQLCipher** (`rusqlite 0.43.0`, `bundled-sqlcipher-vendored-openssl`). A test converts a file from plain to encrypted and back with `sqlcipher_export`: it checks the copy, then swaps the files.
  - Once encrypted, the file has no SQLite header and will not open without the key or with the wrong one.
  - Traditional Chinese text comes back unchanged.
  - The raw 32-byte key is used, and the SQLCipher 4 settings are set explicitly.
  - Everything built from the C sources on macOS without changes.
- **Rules in `core`, 12 tests against an in-memory database:**
  - The plan's schema, unchanged: the 16 tables plus one FTS5 trigram table. Migrations run by `user_version`, and foreign keys are on. The cases the plan says must be refused are refused: a duplicate course code in one term, a link with two owners, an attachment with no owner, deleting a term that still has courses, and deleting a referee who still has a letter.
  - Grade maths: banked marks, the "so far" average and the mark still needed. These reproduce the plan's 26.5, 75.7% and 82.3%, and unmarked work is "not yet" rather than 0.
  - The weight check, using the plan's message. Weight 0 is allowed.
  - Term and cumulative GPA, from the final grade where there is one, otherwise a projected grade, with a flag saying which.
  - Strict dates: `2026-99-99` is refused with "That date doesn't exist", `2026-1-5` is refused, and old `2026_12_05_T22:05` timestamps are fixed on import.
  - LaTeX escaping of all ten special characters.
  - Search: trigram for three characters or more, `LIKE` below that, so 功課 and 功 are both found.
- **Course icons.** The 109 icons in 11 groups were taken from the plan's script into `assets/icons/course/*.svg`: 24 × 24, stroke 1.8, `currentColor`, no fills. `index.json` lists the id, label, group and hue of each.
- **What it carries.**
  - Bagel today has 538 crates. On macOS there is no reqwest, tokio or hyper; GPUI brings only its own small `http-client` trait crate.
  - On Windows the tree has three versions of the `windows` crate: 0.62 (GPUI), 0.58 (gpui-base) and 0.56 (robius-authentication).

## Decided after this report (8 December 2026)

You chose to keep Bagel separate from Spectrum's crates, so both stop points below are settled that way:
- Bagel no longer depends on `spectrum-theme` or `spectrum-ui`; it has no Spectrum crate at all (535 crates).
- `crates/app/src/theme.rs` holds the Wenyuan palette (12 hues, light and dark, Colour or Simple). It passes the palette's colours to the component kit, follows the system's light or dark setting, and sets the UI font with PingFang HK / Microsoft JhengHei as Traditional Chinese fallbacks.
- A test checks every hue's text against its fill, the page and the panel. All 24 pairs meet the plan's 4.6:1.
- Seen in dark mode: roof-ink surfaces and the twelve hue chips, and 戶 drawn in its Traditional form. Light mode was not looked at.
- Not carried over from Spectrum: its 106 line icons and its command palette and notice widgets. Bagel needs its own line icons for the interface: the course icons are done, the interface icons are not.

## Stopped, as the build prompt says: your decision needed (now settled, see above)

1. **`spectrum-ui` brings more than Bagel should carry.**
   - It adds about 100 crates, almost all through `spectrum-core`: reqwest with rustls/aws-lc (a C build that needs CMake on Windows), tokio, rusqlite with plain bundled SQLite, rusty-leveldb, ed25519 (the updater), tar, zip and notify.
   - `spectrum-ui` uses only three things from `spectrum-core`: `UserNotice`, `set_notice_locale` and `folders::FOLDER_SYMBOLS`.
   - The plan asks for both "spectrum-ui as a shared dependency" and "no tokio or reqwest", and Spectrum as it stands can't give both.

   Options:
   - **A (recommended).** In Spectrum, move those three items into `spectrum-i18n` or a tiny new crate, so `spectrum-ui` stops depending on `spectrum-core`. This is a small change in Spectrum and Spectrum loses nothing.
   - **B.** Put `spectrum-core`'s network, updater and archive modules behind default features in Spectrum, and have Bagel turn them off.
   - **C.** Accept the weight. The code is linked but never called. This breaks the plan's no-network-crates rule.
   - **D.** Leave `spectrum-ui` out and build Bagel's controls on `gpui-kit` directly, as Phase 0 did. Bagel then needs its own line icons and palette.

2. **`spectrum-theme` cannot take the Wenyuan palette.**
   - `SpectrumTheme::new` always uses `Tokens::LIGHT` and `Tokens::DARK`. The colour table is private, and the step that passes colours to the kit is `pub(crate)`.
   - Spectrum's tokens also have only **seven** hues (red, orange, amber, green, teal, purple, magenta). The plan says Bagel keeps "Spectrum's twelve slot names", but Spectrum's only list of twelve is its workspace areas (Projects, Writing, …), not colours. That point in the plan is wrong.

   Options:
   - **A (recommended).** Add to Spectrum a constructor that takes a `Tokens` value (for example `SpectrumTheme::apply_tokens(&Tokens, &Tokens, style, cx)`) and a public twelve-hue table. Bagel then passes Wenyuan's values.
   - **B.** Bagel sets the kit's `Theme` and its own hue table itself, using only `spectrum-theme`'s fonts. This would fork the look, which the prompt forbids without your say.

   Until you choose, the Phase 0 window uses Spectrum's own colours.

## Failed

Nothing that was run failed.

## Not tested

- **Everything on Windows and Linux.** The Windows checks are in the checklist.
- **The macOS Touch ID prompt.** The button and code are there, but showing the prompt needs a click in the foreground and your finger.
- **Real input-method composition.** Text was put into the field through accessibility, which skips the IME. The known focus-loss bug can only be checked by typing.
- **Handing a folder to an already-running Spectrum through `instance.sock`.** The second click needed foreground control.
- **The Linux fingerprint prompt.** Linux deliberately uses the password only, as the plan says.

## What the plan should change before Phase 1

1. Settle the two stop points above (shared crates, palette slots). Correct "Spectrum's twelve slot names".
2. **"Do next" ranking.** The plan gives only the header "weight × gap to target ÷ days left" and never defines the gap. As written:
   - A course at or above its target has a gap of 0 or less, so a 40% exam due tomorrow ranks last.
   - Work due today divides by zero, and overdue work flips the sign.
   - Whole days rank 09:00 and 23:59 today the same.
   - A course with no target has no score.
   - Every assessment in a course gets the same gap, so nothing orders the work inside a course.

   Recommended:
   - Overdue work as its own group at the top.
   - Then pending work ranked by `weight ÷ max(hours left ÷ 24, 0.5)`.
   - The course's risk only as a boost of at least 1: `× (1 + max(0, needed − target) ÷ 100)`. Being ahead then never hides work.
3. **GPA scale.** The plan puts the scale in Settings but never gives one. The Python original has none either: it stores scores and never calculates with them.
   - `core` takes the scale as data: grade, lowest percentage and points.
   - It needs a default. Is it your university's scale, or empty until you fill it in? This is the plan's open "audience" question.
4. **CV match thresholds.** The plan uses 60% and 20% of the best score, while the Python original uses an absolute threshold of `max(1, min(3, keywords))`. The README's test case (0 most related, 2 semi-related) only holds under the Python rule. Confirm the plan's rule replaces it.
5. **Title bar height.** The plan's renders use 40 px and Spectrum uses 36 px. Pick one if the two apps should look alike.
6. **Colour style naming.** The plan calls it "Colour or Simple"; Spectrum's enum is `ColourStyle::{Spectrum, Simple}`. This is only a label, and only matters if the theme is shared.
7. **Fingerprint crate.** `robius-authentication` adds a third `windows` crate and its Linux support is incomplete. The alternative is a few lines over crates already in the build: LocalAuthentication through `objc2` on macOS, and `UserConsentVerifier` through `windows` 0.62 on Windows. Keep robius unless Windows build time matters.
8. **Phase 0 items that are yours:** asking the five teammates, agreeing credit and a licence, and CI on Windows. I did not set up CI because it would mean pushing.
