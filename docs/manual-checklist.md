# Manual checks for the owner

Checks that need a person, a second computer or another operating system. Tick each one and note what you saw.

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
- [ ] With the idle lock at 5 min, put the Mac to sleep for over 6 min and wake it: Bagel is locked at once. Asleep for 1 min: it isn't. Repeat the long sleep with the hand-in window open: Bagel is locked and that window is closed.

## Phase 5 (ship)
- [x] Final logo in (`assets/logo/bagel.svg`, mark in `bagel-mark.svg`); after changing it, `sh assets/logo/make-icons.sh` and commit the icon files.
- [ ] Developer ID: `security find-identity -v -p codesigning`, then `BAGEL_SIGN_IDENTITY="Developer ID Application: …" cargo xtask package-mac`; `spctl -a -vv dist/mac/app/Bagel.app` says "accepted".
- [ ] Notarisation: `xcrun notarytool store-credentials bagel-notary --apple-id … --team-id …` (app-specific password), then run package-mac with `BAGEL_NOTARY_PROFILE=bagel-notary` too; `xcrun stapler validate dist/Bagel-<v>.dmg` passes; the DMG opens on a second Mac without a Gatekeeper warning.
- [ ] Windows: install Rust and Inno Setup 6, `cargo xtask package-win`; install `dist\Bagel-<v>-setup.exe` without admin rights, open Bagel from Start, uninstall from Settings > Apps.
- [ ] Windows signing: with a code-signing certificate in the store, `set BAGEL_WIN_SIGN_SHA1=<thumbprint>` before package-win; `signtool verify /pa dist\Bagel-<v>-setup.exe` passes.
- [ ] Linux (x86_64, Debian or Ubuntu with `dpkg-deb`): `cargo xtask package-linux`; `sudo apt install ./dist/bagel_<v>_amd64.deb` installs, Bagel opens from the app menu with its icon; `ldd /usr/bin/bagel` shows nothing missing (else add it to Depends). The .tar.gz runs on a second distro.
- [ ] Release key (once, your decision): `cargo xtask update-key new` prints the seed once and writes `assets/update-key.pub`. Put the seed in the Keychain and in the `BAGEL_UPDATE_KEY` Actions secret (`gh secret set BAGEL_UPDATE_KEY -R Beyond3345/Bagel`), commit the .pub, never the seed.
- [ ] Release: `cargo xtask make-manifest --version <v> --out dist/latest.json --mac … --win … --linux …`, then `BAGEL_UPDATE_KEY=… cargo xtask sign-manifest dist/latest.json`; upload the assets, latest.json and latest.json.sig to the `v<v>` release.
- [ ] Updater end to end: build 0.1.0 with the key, publish a signed 0.1.1 release, open 0.1.0: the status bar says "Bagel 0.1.1 is available"; Download fills in, the installer opens, and Settings › About agrees. Then a corrupted asset on a test release is refused.
## Terms and timetable
- [ ] Import your university's real .ics timetable (Courses › Import timetable): classes land on the right days and times and are linked to the right courses; anything left out is counted.
- [ ] If your timetable is in another time zone from your computer, check the class times (the reader takes the file's times as local).

- [ ] Hand Bagel to a few classmates and watch one install it without help (the plan's "done when").

## Organised University folder
- [ ] First run › Your files › Organised › Choose folder: pick a folder inside OneDrive whose path has Chinese characters (e.g. `OneDrive - 個人/大學`); Start makes `Y1T1/<course>/Lectures…`.
- [ ] Course › Notes and folders › Add file: pick a PDF, choose a subfolder, Copy in (original stays) and Move in (original gone); the file is linked and opens.
- [ ] Change a course code, then "Rename folder to …" moves the folder with its files.
- [ ] On Windows: the same University folder synced by OneDrive opens with every folder name intact (AUX101 fine; a course called AUX gets AUX_).
- [ ] Remove a course whose folder has files: the folder is in the Trash (macOS) / Recycle Bin (Windows) and can be put back; a file linked from outside the University folder is untouched.
- [ ] On a OneDrive folder set to "online only", Move to Trash still works (OneDrive may ask to delete the cloud copy too).

## Sync
- [ ] Two computers, one OneDrive folder with a Chinese path: Turn on on the first, Add a device, Join on the second with the code. The second's old data is in its Backups folder.
- [ ] Edit the same course's target on both while one is offline; after both sync, the later edit is on both and the other is under Conflicts.
- [ ] Delete an assessment on one computer; on the other it shows under "Changed by sync" and Restore brings it back on both.
- [ ] Quit right after an edit: the change reaches the other computer (sync on quit).
- [ ] With "Files On-Demand" on, the `.bagelSync` folder keeps working when files are online-only.
- [ ] A Windows computer joins the Mac's folder.
- [ ] Remove device on a computer that is no longer used; its old batches are then deleted.

## 1.0.0-beta.1 on Windows
- [ ] The setup runs without admin rights and without a console window; Bagel's icon shows in Start, the taskbar and the window corner.
- [ ] Run the setup again while Bagel is open: it asks to close Bagel, then replaces it. Opening the installer twice shows only one setup.
- [ ] Bagel opens on a PC without the Visual C++ redistributable installed (a fresh Windows Sandbox).

## Projects and folder import
- [ ] Import your real University folder on a copy of your data (Settings › Backup first): every course folder is adopted, nothing is renamed, and Lectures/Tutorials list the right files.
- [ ] Sync two computers after adding a project: it appears on the other with its deadlines (both need this Bagel; an older one waits with "Update Bagel").

## Release key
- [x] The Keychain entry "Bagel update signing key" holds the real seed (fixed 10 December 2026; a local `sign-manifest` matched `assets/update-key.pub`). Local builds can sign `latest.json`.

## Design principles
- [ ] At 860×520 the deadline calendar opens above its button when there is no room below, and clicking the button again closes it.
- [ ] The course and assessment Edit panels open full width with a short reveal.
- [ ] Mark done on a deadline pops its icon once; with System Settings › Accessibility › Display › Reduce motion on, nothing moves.
- [ ] ⌘, opens Settings.

## Hand in
- [ ] On a real Moodle, Canvas and Blackboard: sign in inside the hand-in window, press the page's file button, and see only the chosen file attached.
- [ ] A university sign-in through Microsoft and through Google, including two-step sign-in. If it refuses, Use my own browser works.
- [ ] A real upload: the page's own receipt names the right file, and downloading it back gives the same file. Then Mark submitted, and Show the copy opens that file.
- [ ] Drag another file onto the page and paste one copied in Finder: both are refused and the window says why.
- [ ] Use my own browser: the browser opens the page and the folder shown holds only the one file.
- [ ] Lock Bagel while the hand-in window is open: it closes, and Bagel unlocks to the same panel.
- [ ] With the idle lock at 5 min, leave the hand-in window open for over 6 min: Bagel doesn't lock. Close it and leave Bagel alone: it locks about 5 min later.
- [ ] On Windows and Linux: Open hand-in page uses the system browser and shows the folder.
