# Manual checks for the owner

None of these has been run. Tick each one and note what you saw.

## Build (Windows, x86_64-pc-windows-msvc)

- [ ] `cargo build` in this repo succeeds. SQLCipher's vendored OpenSSL needs Perl on Windows (Strawberry Perl), plus the MSVC build tools.
- [ ] `cargo test -p bagel-core` passes. This includes the plain → encrypted → plain test.
- [ ] Note the time for a clean build. robius-authentication pulls in a third copy of the `windows` crate (0.56, alongside 0.58 and 0.62).

## Window and title bar (Windows)

- [ ] `cargo run` opens one window with the title bar: Home, "Today", the palette field and the sidebar toggle.
- [ ] Dragging the empty part of the title bar moves the window.
- [ ] Clicking Home, the palette field and the sidebar toggle does **not** move the window, and the status line shows the click.
- [ ] Double-clicking the empty bar maximises the window. The window buttons work.

## Traditional Chinese input

- [ ] Windows, Microsoft Cangjie or Quick, or Cantonese IME: type 功課 and 期末考試 into the field. The candidates appear beside the caret.
- [ ] Windows: start a composition, then click Home before committing it. The composition must be cancelled, not left half-typed (the known kit bug).
- [ ] macOS: the same two checks with a real input method. Only text pasted in through accessibility was checked here, which does not exercise composition.

## Spectrum link

- [ ] macOS, Spectrum **running**: click "Open a project in Spectrum". The running copy brings that project forward and no second Spectrum starts. This is the `instance.sock` handover, which was not clicked here.
- [ ] Windows, Spectrum not running and then running: the same button. It uses the `spectrum` command and then the named pipe.

## Fingerprint prompt

- [ ] macOS: run `target/debug/Bagel.app` (see below) and click "Test Touch ID". The system prompt appears. Accept it, then cancel it on a second try, and check the status line both times.
- [ ] Windows: "Test Windows Hello" shows the Hello prompt, with the same two outcomes.

To make the test bundle on macOS after `cargo build`, run this one-liner:

```bash
mkdir -p target/debug/Bagel.app/Contents/MacOS && cp crates/app/macos/Info.plist target/debug/Bagel.app/Contents/ && cp target/debug/bagel target/debug/Bagel.app/Contents/MacOS/bagel && codesign -s - --force target/debug/Bagel.app && open target/debug/Bagel.app
```

## Phase 2
- [ ] Link sheet: Choose file with several files selected links each under its own name; choosing one asks for a nickname and tags, Return saves.
- [ ] Rename a link (pen icon), then search its new nickname in the palette (Cmd-K) and open it from there.
- [ ] "Open in Spectrum" on a linked project opens it in Spectrum; Open on a Word/Excel file opens its app; the folder icon reveals it in Finder.
- [ ] With a Spectrum project linked to an assessment, add a reference from the Library: the entry appears at the end of the project's .bib and nothing else in the file changes. Delete it in Spectrum, Sync now: the row turns amber.

## Phase 3 (CV)

- [ ] Enter your real CV, export it to a Spectrum folder with your own style, and compile: the page matches today's cv.tex.
- [ ] One real application start to finish: advert pasted, records ticked, letters attached, exported, compiled in Spectrum.
- [ ] Import a .docx CV and check the preview before adding it.
- [ ] Click through records, letters, people and an application (adding, editing and removing). The test driver can't type into fields.

## Phase 4 (safety core)
- [ ] Turn on "Unlock with Touch ID": macOS may ask to allow Bagel into the login keychain; the fingerprint prompt appears at the next launch and unlocks.
- [ ] Time the unlock with the full Argon2id cost (64 MiB, 3 passes) in a release build; note it here.
- [ ] Back up to a folder, then restore that backup on a second Mac: once with encryption off, once with it on (the password then is the one in use when the backup was made).
- [ ] Turn encryption on, quit, copy bagel.db elsewhere and open it with sqlite3: it must not read.
- [ ] Lock screen: with the lock on, Bagel opens on "Bagel is locked" with nothing behind it; the right password opens Today, a wrong one says "That password didn't work…"; "Forgot it? Use the recovery key" unlocks with the recovery key. (Computer use cannot type into password fields.)
- [ ] With an idle time set, leave Bagel untouched that long: it locks; unlocking returns to the same screen.
