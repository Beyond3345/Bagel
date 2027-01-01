# Manual checks for the owner

Checks that need a person, a second computer, a real website or another operating system. They are
in order of what a mistake would cost: stop and report if anything in parts 1 to 4 goes wrong.
Tick each one and note what you saw.

Beta 4 was released for Mac on 1 January 2027 with the checks below still open. Since beta 3 the
code has changed a lot (`docs/build-log.md`, "Audit fixes and improvements"), and
its screens, the lock, encryption, a restore and the folder import have been looked at in the
running app, on macOS with made-up data. Automatic tests cover the rules behind most of the rest.

**Try it without risk.** Use made-up data in a folder of its own, at the smallest size and a large one:

```bash
BAGEL_DATA_DIR=~/bagel-test BAGEL_SIZE=860x520 cargo run -p bagel
BAGEL_DATA_DIR=~/bagel-test BAGEL_SIZE=1600x1000 cargo run -p bagel
```

## 1. Before you use it with your real data

- [ ] Quit Bagel and copy its whole data folder somewhere safe by hand.
- [ ] Open a **copy** of your beta 3 data with the new Bagel: courses, grades, links, Library and CV are all there. A `Bagel-before-update-….db` is in the backup folder and is offered under Restore.
- [ ] Settings › Backup › Back up now, then restore that backup. The sheet shows its date, version, terms and courses; the data is back without a restart; the message names the copy it kept.
- [ ] Restore an encrypted backup: with the lock off, with the same lock, and with another lock. A wrong password gives a clear message. Afterwards, lock Bagel and unlock with the password the sheet named.
- [ ] Choose a damaged file, and a file that isn't a backup: a plain message, and nothing changes.
- [ ] Turn the lock on: the recovery key appears over the window, Escape doesn't close it, and Save to file says where it went. Quitting before it is saved asks first.
- [ ] Unlock with the recovery key, then set a new password by typing the key as the current one.
- [ ] Turn encryption on, then off, without a restart. After turning it on, the copies that are still readable are listed. `sqlite3` can't read the encrypted `bagel.db`.
- [ ] In a test folder, damage `bagel.db`, then `bagel-lock.json`: the error screen gives the reason, not the lock screen. Try again, Restore a backup and Show data folder work.
- [ ] With no recent backup, open Bagel and wait a few seconds: a `Bagel-auto-….db` appears. With the backup folder on an ejected drive, the status bar and Settings › Backup say why it failed.

## 2. Nothing you type is lost

- [ ] Library notes: type a line and at once click Home, press ⌘, , lock, quit with ⌘Q, and quit from the Dock (one at a time). The line is there each time, also with Chinese input.
- [ ] Course, project, term, assessment and Library forms, and Paste a table: the first field has the keyboard, Enter saves, Escape closes. After a change, Escape, another page and ⌘Q each ask first, and Cancel keeps the text.
- [ ] The same question for a typed score, a new step, an open sheet (pasted BibTeX, a link's name), Run setup again and Import a folder.
- [ ] CV forms save by themselves: change a title and click Today ("Saved what you typed."), attach a file halfway, or quit. With a wrong date Bagel stays and says why, also on ⌘Q and the close button.
- [ ] Leave a Library form half filled, visit other pages and come back: the text is still there. ⌘Q asks about it.
- [ ] **Undo.** Remove an assessment, course, project, CV record, link, Library item and step, and use Mark submitted and Mark done. Each offers Undo for about ten seconds, also with ⌘Z outside a text field. Undo brings back everything that went with it, and files from the Trash.
- [ ] Known gap, to see what it looks like: with a course form changed, quit from the Dock. The change is lost without a question. The same goes for logging out, and for quitting while locked.

## 3. Two computers

Use test data first, in a folder your real sync drive carries. Update every computer before syncing.

- [ ] Turn sync on, Add a device, keep editing on the first for a few minutes, then join on the second. All edits arrive, and the second's old data is in its Backups folder.
- [ ] Edit the same field on both while one is offline: the later edit is on both, and the other is under Conflicts. The conflict count in the status bar opens Settings › Sync.
- [ ] Move a course to another term on one computer and remove the emptied term. On the other, the course is in its new term and the old term is gone.
- [ ] Delete a course on one; on the other, restore it and then its assessments from "Changed by sync". Both show them, and search finds the course.
- [ ] Rename or unmount the sync folder and make a change: the status bar says sync failed and that changes are kept. Put it back: the change arrives.
- [ ] Quit right after an edit, with ⌘Q and from the Dock: the change reaches the other computer.
- [ ] With a form half filled, let a change arrive: the text stays and the status bar offers Reload. In Settings › Sync, the sync code and any open question stay too.
- [ ] Remove the second computer: it says sync stopped and offers Join again, which works after Add a device on the first.
- [ ] Restore a backup with sync on: sync is off afterwards and the message says how to join again. Follow it, also for keeping the restored data as the shared copy.
- [ ] Turn sync on where a `.bagelSync` already is: Bagel asks "Start a new sync folder?" and the old folder is renamed, not deleted.
- [ ] One computer still on beta 3: it shows "Update Bagel to keep syncing", and receives everything once it is updated.
- [ ] Change the grading system, and one band, on one computer: the other gets exactly the same bands.
- [ ] Relink a file outside the University folder on one computer: the other computer's link still opens its own file.
- [ ] If you have three computers: the move and removal above, with the third offline until the end. If the course is gone, Restore on the third brings it back (a known gap, see the build log).
- [ ] On the drive itself: a Chinese path, OneDrive's Files On-Demand with online-only files, and a Windows computer joining a Mac's folder.
- [ ] One clock 20 minutes ahead: the other computer says the clocks differ and names it.

## 4. Files and the Trash

Use a copy of your University folder.

- [ ] Import the folder: every course folder is adopted, nothing is renamed, and Lectures and Tutorials list the right files. Going back a step and choosing another folder starts the questions again.
- [ ] Prepare a folder with an agent and `docs/agent-folder-guide.md`, then import it: the Terms step shows its dates and asks about the grading system, the Courses step lists icon, colour, course guide and lectures, and a mistake in either file is named before Import.
- [ ] Change a course code, then "Rename folder to …": its files still open. Move a course to another term: its folder and links go along.
- [ ] Edit a term and give its folder another name, such as `大一下`: the folder has it in Finder, and the files of its courses still open.
- [ ] Remove a linked file in a course folder: Bagel offers Cancel, Unlink only and Move to Trash. A file that is linked twice, or that the Library uses, only offers Unlink.
- [ ] Remove a course with files: its folder is in the Trash, and a linked file elsewhere is untouched. If a project links into the folder, it stays and Bagel says so.
- [ ] Add file on a course: Copy in keeps the original, Move in doesn't, and both open.
- [ ] Rename the University folder in Finder, then add a course: Bagel says the folder is missing and doesn't make a new one.
- [ ] Settings › Files › Choose folder: "It moved" and "It's a different folder" both leave the links working.
- [ ] A `bagel-course.txt` with a new row: Read bagel-course.txt lists it, Cancel adds nothing, and Add these adds it once. A file that can't be read is listed.
- [ ] A course with a large or online-only linked folder opens at once, and typing stays smooth.
- [ ] On a OneDrive folder set to online only, Move to Trash works.

## 5. Handing in for real

- [ ] On a real Moodle, Canvas and Blackboard: sign in inside the hand-in window (also through Microsoft and Google, with two-step sign-in), press the page's file button, and see only the chosen files attached. If the sign-in refuses, Use my own browser works.
- [ ] After a real upload, the page's receipt names the right file and downloading it gives the same file. Then Mark submitted, and Show the copy opens that file.
- [ ] Two files: a page that takes several gets both at once; a page with one place at a time makes Bagel ask which, with the next one chosen. Back in Bagel, each file the page got has a tick.
- [ ] Open the page, quit Bagel, start it and open the assessment: "Check that the page shows …" is there with the date, and Mark submitted keeps the files.
- [ ] In the hand-in window, ⌘[ and ⌘] go back and forward, ⌘+, ⌘− and ⌘0 change the size, and ⌘S (or Keep this page in the panel) keeps the page: the PDF shows the whole receipt, and "Show the receipt of …" opens it.
- [ ] Link a web page to an assessment and to a course's Lectures tab: both open in the browser, from the row and from ⌘K.
- [ ] Drag another file onto the page and paste one copied in Finder: both are refused, and the window says why.
- [ ] Choose the file, then press ⌘W before the page changes: Bagel asks. After the next page has loaded it closes without asking. ⌘Q asks while the window is open.
- [ ] Hand in again on a submitted assessment: the kept copies are replaced when you mark it submitted. Undo brings the earlier ones back.
- [ ] Give the page the file, then press Open hand-in page for another assessment before the page changes: Bagel says that a file may still be uploading, and the window stays.
- [ ] Export the file again while its hand-in window is open: the panel says that the page has the older version. The window's title says when the copy was made.
- [ ] Mark an assessment not submitted, then submitted again without the hand-in window: the line says "Last handed in through Bagel". "I didn't hand it in" removes the copy from `hand-in`, and Show the copy opens a file that can't be saved over.
- [ ] Link a Scrivener project through Choose files: it links as a folder.
- [ ] Lock Bagel with the window open: it closes, and unlocking leads back to the same panel. With the idle lock at 5 min, an open window keeps Bagel unlocked.
- [ ] A page's own question box takes ⌘V, Return and Escape. Settings › Security › Forget sign-ins makes the next page ask you to sign in.
- [ ] A Pages, Keynote or Numbers file: the message says how to export a PDF.

## 6. Grades, dates and timetable

- [ ] Weights and credits of 12.5 and 7,5 show and add up right on Courses, on the course page and in the forms.
- [ ] Final grade Pass, Fail and Withdrawn, on a GPA scale and on WAM: the tile, the header and the average say what you expect.
- [ ] Choose another grading system with final grades entered: the affected courses are listed before it changes, and the averages name what they leave out.
- [ ] Set a final grade and clear it: work you had submitted stays submitted, and the rest is pending again.
- [ ] Try scores on several unmarked rows (17, 8/10, 85%, one too high): the tiles and the "for each grade" panel change, clicking the box doesn't open the assessment, and nothing is saved.
- [ ] Add an assessment with "11 Dec" and 17:00: both are kept. In a past term, "5 Oct" means that term's October, and the year shows.
- [ ] Paste a real outline: the wrong rows are all listed and nothing is added until they are right. Then every cell that wasn't used is named.
- [ ] Import your real `.ics` timetable: classes, moved classes and holidays are on the right days and linked to the right courses. Times in another time zone are read as local, so check them.
- [ ] Archive a project and bring it back; remove an empty term; change an assessment's kind.
- [ ] Leave Today open past midnight, and once through sleep: the date and the lists move on.

## 7. Library and references

- [ ] With a Spectrum project linked, add a reference from the Library: it is added at the end of the `.bib`, and nothing else in the file changes. Delete it in Spectrum and Sync now: the row turns amber.
- [ ] Rename the `.bib`, or switch the project to another one: each reference is listed once and keeps its notes.
- [ ] Let the document load two `.bib` files: the card lists what is in either, each work once, and an add goes into the first. An old draft beside the main document that loads another file changes nothing.
- [ ] Leave the assessment open, add a source in Spectrum, come back: it is listed at once.
- [ ] Take a `}` out of an entry: the card names the entry and its line, and doesn't call it removed.
- [ ] Move the project in Spectrum: its link follows. Unlink the project: its references stay and can be edited and deleted.
- [ ] Reuse a citation key for another work: both references are kept.
- [ ] Make the `.bib` unreadable: the page says so and still lists the saved references. Make it readable and Sync now: the message goes.
- [ ] Two items for one book: "Same as another item…" puts the likeliest first, says what moves, and leaves one item with both notes. Undo brings both back.
- [ ] Drop three PDFs and a folder on the Library list: the list shades, then shows the files with titles, and says that folders are left out. Add, then Undo: they go, the files stay. Choose several files in Add: the same list, with the form's kind and course.
- [ ] Choose a kind above the list, search as well, and choose it again: the list narrows and comes back. In References, sort four ways, copy a key and Copy all shown, at 860×520 too.
- [ ] A reference with only a DOI has Open link. Add one whose key the project uses for another work: "Add as …-2" adds it.
- [ ] Relink an item whose file is missing, and delete an item: the question about its file is right.
- [ ] Rename and move steps; long ones wrap. Paste a list of several lines into "Add a step": as many steps, and Undo takes them away.

## 8. CV

- [ ] Enter your real CV, export it to a Spectrum folder with your own style and compile, in LaTeX and in Typst: the page matches today's. Check brackets, skill notes, links and the photo.
- [ ] One real application from start to finish: advert pasted (a Chinese one too), records ticked, letters attached, exported, compiled. An application with the same title gets its own folder.
- [ ] Export one application with another's folder as the style: the letter is blank and the photo is yours.
- [ ] Choose a phone photo taken upright and export in LaTeX and Typst: it stands upright, the text keeps beside it, and the exported photo.jpg has no place or device in its info.
- [ ] Export into a folder with other files in it: the sheet shows a new folder inside. With a ✓ or Korean in the CV, the plain LaTeX style says it can't print it.
- [ ] Import a real Word CV and one with Chinese headings: check the preview. Importing it again, the records you have can't be ticked, and one you changed starts unticked as "differs from your CV".
- [ ] Open an attached file: it is read-only, and the `opened` folder in Bagel's data folder is empty after Lock now and after quitting.
- [ ] Remove a record with an earlier role and a file: the question names both. Afterwards no other record is selected.
- [ ] Add and change a letter's referee; move a record to another section; duplicate an application.

## 9. Window, keyboard and small windows

- [ ] At 860×520 and 1600×1000, look at every page and open every form and sheet: nothing is cut off, and long names and questions wrap. Look hardest at the reference sheet with six items, the restore sheet, the import's Courses step, the Due column with a year, the CV with a long list, and Settings.
- [ ] The status bar at 860×520 with Reload, a sync warning, Undo and an update at once. By estimate this may be too wide.
- [ ] Many courses and projects at 860×520: the sidebar scrolls, and Settings and Lock now stay in sight.
- [ ] Tab through Today, a course, an assessment, the CV and Settings: a ring shows on each control, Return and Space press it, and Tab stays inside an open sheet. A mouse click shows no ring.
- [ ] VoiceOver reads the names of buttons, rows and icon-only buttons.
- [ ] Menu bar: Edit works in a text field; ⌘M, ⌘H, ⌘W and ⌘, do what they say. The red button quits.
- [ ] Palette: "quiz comp" finds a quiz by course code; Add assessment, Back up now, Sync now and Lock now work; ⌘K works right after unlocking.
- [ ] Start Bagel a second time on the same data: it says that Bagel is already open and stops. Force-quit the first one, and the next start works.
- [ ] Press ⌘Q while "Encrypting your data…" shows: it asks first.
- [ ] Lock: a wrong password says so and you can type again at once. The refused text is selected, so the next try replaces it; the same in the restore sheet. Touch ID asks at launch, not straight after Lock now, and cancelling is no error.
- [ ] Idle lock at 5 min: typing Chinese or scrolling keeps Bagel open; leaving it, or 6 minutes of sleep, locks it. Unlocking returns to the same page.
- [ ] Choose Dark with a light system and the lock on: the lock screen is dark. Small grey text is easy to read in both themes.
- [ ] Move the window and reopen Bagel: same place. Unplug that display: it opens in the middle.
- [ ] Input methods: type 功課 and 期末考試. The candidates show beside the caret, and leaving the page mid-word doesn't leave half a word.
- [ ] Mark done and Undo pop their icon once and panels open with a short reveal. With Reduce motion on, nothing moves.
- [ ] Spectrum running: "Open in Spectrum" brings that project forward, and no second Spectrum starts.

## 10. First run and setup

- [ ] First run on an empty data folder: type a term name, then switch Semesters, Trimesters and My own. What you typed stays.
- [ ] "I already use Bagel": both choices lead to the right place, and "Back to setup" returns.
- [ ] Run setup again: swap two term names and add a term. Each keeps its courses, and no term is doubled.
- [ ] Hand Bagel to a few classmates and watch one install it without help.

## 11. Windows and Linux

Nothing since beta 1 has been run there. The Windows code was type-checked from a Mac on 26 December
2026, not linked; the Linux code since then hasn't been compiled.

- [ ] Windows: `cargo build` and `cargo test --workspace` pass (needs the MSVC build tools and Strawberry Perl). Linux: the same.
- [ ] Restore a backup and turn encryption on, once on each.
- [ ] Remove a course folder and Undo: it comes back from the Recycle Bin or the Trash.
- [ ] Type in a form and close the window: Bagel asks. On Linux do this with the title bar's X on GNOME with Wayland, and try Ctrl+Q.
- [ ] Windows: dragging the title bar moves the window, its buttons and fields don't, and Cangjie or Quick input works.
- [ ] Windows: a University folder synced by OneDrive has every name intact (a course called AUX gets AUX_).
- [ ] Open a folder in Spectrum, running and not running: Bagel doesn't wait. Without Spectrum it says so.
- [ ] Open hand-in page uses the system browser and shows the folder.
- [ ] Lock now with a CV file open in its app: the copy goes once it is closed and Bagel is opened again.
- [ ] Windows: the setup runs without admin rights or a console window, asks to close an open Bagel, and works on a PC without the Visual C++ redistributable (Windows Sandbox).
- [ ] Linux: the .deb installs, Bagel is in the app menu with its icon, `ldd /usr/bin/bagel` shows nothing missing, and the .tar.gz runs on a second distribution.

## 12. Release

- [ ] First raise the version in `Cargo.toml` and rewrite `docs/release-notes.md`, whose first line names it: the first job stops the release when tag, version and notes don't agree. Raise the version again right after the release.
- [ ] Before the tag, on the Mac: `cargo xtask check-win` compiles everything for Windows (needs `cargo-xwin`; about three minutes, no Actions minutes). It doesn't replace running Bagel there.
- [ ] Before the tag: `cargo audit` finds no known security fault in the software Bagel is built from (`cargo install cargo-audit` once).
- [ ] Next version tag (it uses GitHub Actions minutes): all three jobs pass, and the draft has the installers, `latest.json` and `latest.json.sig`.
- [ ] After publishing a beta, offer it to the betas: `gh release upload beta-channel latest.json latest.json.sig --clobber` with the two files of that release. Once, before the first time: `gh release create beta-channel --prerelease --title "Beta updates" --notes "Files Bagel's betas read to find the next one."`. It must stay marked as a pre-release.
- [ ] Updater, from an older version to a newer signed one, a beta too: the status bar offers it, What's new shows the notes, Download can be cancelled, and the installer opens. A changed installer is refused.
- [ ] Cut the network during a download: after about 30 seconds the status bar says so, with Try again. Starting offline shows nothing in the status bar.
- [ ] Developer ID: `BAGEL_SIGN_IDENTITY="Developer ID Application: …" cargo xtask package-mac`; `spctl -a -vv dist/mac/app/Bagel.app` says "accepted".
- [ ] Notarisation: `xcrun notarytool store-credentials bagel-notary --apple-id … --team-id …`, then package-mac with `BAGEL_NOTARY_PROFILE=bagel-notary` too; `xcrun stapler validate dist/Bagel-<v>.dmg` passes, and the DMG opens on a second Mac without a warning.
- [ ] Windows signing: `set BAGEL_WIN_SIGN_SHA1=<thumbprint>` before package-win; `signtool verify /pa dist\Bagel-<v>-setup.exe` passes.
- [ ] By hand instead of the workflow: `cargo xtask make-manifest --version <v> --out dist/latest.json --mac … --win … --linux …`, then `BAGEL_UPDATE_KEY=… cargo xtask sign-manifest dist/latest.json`, and upload both with the installers.
- [x] The final logo is in. After changing it: `sh assets/logo/make-icons.sh`, and commit the icon files.
- [x] The Keychain entry "Bagel update signing key" holds the real seed (10 December 2026).
