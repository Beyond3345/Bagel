# Files and sync plan: an organised University folder, and Bagel on two PCs now, phones later

Status: steps 1–15 of section 9 built (9 December 2026) and repaired after an audit (26 December 2026;
see `docs/build-log.md`). Step 16, two real computers over a real drive, is still to do: so far sync has only
run between databases in tests and two data folders on one Mac. Step 17 (phones) not started. Researched with a Fable subagent; claims about this
repo were checked against the code. The owner's decisions are in section 11; revised the same day
with the organised folder (section 4), deletion once every device has read a file, and paths in
other languages (section 4b).

## Recommendation

Two independent parts, both chosen at first run and changeable later:

1. **An organised University folder** (section 4). Course files live as plain files in a folder
   the user picks inside OneDrive, Synology Drive or any synced drive: `University/Y1T2/
   COMP1080ABC/Lectures`... OneDrive or the NAS syncs them itself, and they open on any computer
   or phone without Bagel. Not encrypted, by design: they must stay readable by other apps.
2. **Encrypted sync of Bagel's own data** (sections 3, 5–7): grades, assessments, the CV and
   everything else in `bagel.db`. The database stays on each device, encrypted if the user turns
   that on. Devices exchange small, encrypted, write-once change files, merged field by field
   (the newest edit wins, ordered by a hybrid logical clock, HLC).

- The change files need a place every device can reach, because there is no Bagel server. With
  the organised folder they sit in `University/.bagelSync/`, so a new device finds both
  with one folder choice. They are tiny, and deleted once every device has read them, so little
  but each device's weekly copy stays there.
- Phase A needs no server, no account and no network code; one new dependency
  (`unicode-normalization`, section 4b).
- It works with any folder a desktop client already syncs: OneDrive, Synology Drive, Dropbox,
  iCloud Drive, Google Drive, Syncthing or an SMB share.
- Mobile apps later reach the same files through the OneDrive API first, WebDAV later, because a
  phone app can't use those vendors' folders directly.
- `bagel.db` itself never goes into the cloud folder.

## 1. Backends

| Backend | Win / mac / Linux | iOS / Android | Sign-in | Cost | Conflicts and offline | Verdict |
|---|---|---|---|---|---|---|
| Any synced folder | Yes (Linux: Syncthing, rclone, Synology Drive) | iOS: the folder picker allows only iCloud Drive and On My iPhone; third-party providers are greyed out (Apple DTS). Android: SAF gives `content://` URIs, not paths | None (the vendor's client) | Free | The vendor keeps both copies on a conflict (OneDrive appends the PC name); on-demand placeholders download when read | **Phase A** |
| WebDAV (Synology WebDAV Server, Nextcloud) | Yes | Yes, plain HTTPS | URL, user, app password | Free on your own NAS | A write-once upload can't conflict | **Phase B; after the OneDrive API for mobile** |
| OneDrive Graph API | Yes | Yes | OAuth public client (device code works for personal accounts); `Files.ReadWrite.AppFolder` limits Bagel to `Apps/Bagel` | Free; needs a free Entra app registration | Honour 429 `Retry-After` | **Phase C; first for mobile** |
| Synology SMB share | LAN or VPN only | Poor | NAS login | Free | Real file locks, but offline away from home | Works through Phase A |
| Syncthing | Yes | Android yes; iOS only through third-party apps | Device pairing | Free | `.sync-conflict` copies; peer to peer | Works through Phase A |
| iCloud CloudKit | Apple only | iOS only | Apple ID | Free | — | Rejected |
| Dropbox / Google Drive APIs | Yes | Yes | OAuth plus app review (Google restricted scopes) | Free | — | Not now; the folder route covers desktops |
| S3-compatible storage | Yes | Yes | Keys, SigV4 | Paid or self-hosted | — | Not now |
| A Bagel sync server | Yes | Yes | Custom | Hosting | — | Rejected: data would pass through a service the user didn't choose |

Not verified: the exact name of Synology Drive's conflict copies, whether QuickConnect relays
WebDAV (assume DDNS, port 5006 or a VPN), and Graph `delta` on the app folder. The design doesn't
depend on any of them.

## 2. Why not sync the database file

- A file copied in the middle of a write mixes old and new pages ([SQLite: how to corrupt](https://sqlite.org/howtocorrupt.html) §1.2).
- A journal separated from its database breaks recovery (§1.3–1.4).
- Sync clients upload files that are only partly written.
- Two PCs editing produce `bagel-DESKTOP-X.db`, and one side's work is silently lost.
- With encryption on, every small edit re-uploads large changed pages.

The database stays in the app data folder; only files that are never changed after writing go
to the cloud.

## 3. Sync model

**Options rejected**
- **Whole-snapshot, newest wins:** two PCs edited offline lose one session.
- **cr-sqlite:** last release v0.16.3 (January 2024); it's a loadable extension and awkward with
  the bundled SQLCipher.
- **Automerge / Loro:** active, but they're document CRDTs; using them would duplicate the
  relational model for what are plain form fields.
- **SQLite session changesets:** tied to column positions and schema version, with no timestamps.
- **A central server:** privacy and hosting.

**Folder layout** (`University/.bagelSync/` with the organised folder; otherwise
`<chosen folder>/.bagelSync/`). A dot folder, hidden on macOS and Linux, as Spectrum's own
folders are (owner's decision). It's a fixed name, so the cleaning rules in 4d, which drop a
leading `.` from names Bagel makes out of what the user types, don't apply to it.

```
bagel-sync.json                 plain: {format:1, vault_id, check}  (check = an empty message sealed with the key)
devices/<device>.json           sealed: name, joined, last seen, and how far it has read each peer {device: seq}
log/<device>/<seq:08>.ops       one sealed batch per flush, never changed after writing
snap/<hlc>-<device>.snap        sealed: the full data for a joining device + {device: seq} covered
safe/<hlc>-<device>.snap        sealed: the full data once a week, for when every computer is lost
```

- Write to `*.tmp`, then rename.
- A device writes only names containing its own id (Remove device, below, is the one exception), so
  vendor conflict copies can't arise. It deletes only its own too, except what a device that left
  can't: its log, once every registered device has read it, and copies nobody can join from.
- **How much is written:** each round, every 60 seconds and after a change, writes this device's
  `devices/` entry again (a few hundred bytes). A batch is written only when
  something changed, holds only the changed fields (a score edit is a few hundred bytes), and
  keeps just the last value of a field edited several times before the batch is written.
- Readers ignore `.tmp`, unknown names (`-DESKTOP-…`, ` (1)`) and files that fail to decrypt;
  those are retried next round.
- For each peer, keep the highest gap-free sequence number applied; stop at a gap.

**Record format** (JSON lines inside the sealed file; header
`{"v":1,"schema":7,"device":"a1b2c3d4","seq":42}`)

```
{"h":"<ms:012x>-<ctr:04x>-<device>","t":"assessments","id":812345,"set":{"score":78.5},"was":{"score":"<prev hlc>"}}
{"h":…,"t":"steps","id":…,"del":1}
{"h":…,"t":"attachments","id":…,"set":{"name":"cv.pdf","bytes":{"b64":"<the file>"}}}
```

**Merge rules**
- **Per field:** the higher HLC wins. The local clock never falls behind a stamp it has seen, so
  a wrong system clock only decides truly simultaneous edits. Warn when a peer's stamp is more
  than 10 minutes ahead. A field changed on two devices is listed under Conflicts on those two.
- **Fields that go together:** an assessment with a mark becomes graded when its status came from
  another device. A mark above the maximum, or a term that ends before it starts, is listed under
  Conflicts for the user to settle.
- **Row or parent not there yet:** the change waits in `sync_pending` and is retried each round
  (covers late files). Settings › Sync says so when that has lasted a day.
- **Deletes:** a deletion beats every edit and is kept. Applying it removes children first; a
  row that only mentions the deleted one (a course and its lecturer) stays. Each removed row is
  saved in "Changed by sync" with **Restore** for 30 days. What went with it (removed at the same
  time) is counted in its line, and Restore brings all of it back, with the rows that mentioned it
  pointing at it again. Classes aren't kept: each import replaces them.
- **Moved, then the old parent removed:** a device sends its removals after its other changes, and
  a round reads every peer's files before applying them in stamp order, so what was moved out
  (a course out of a term) stays. A row moved into a parent that another device removed stays
  where it was, and goes out as brought back.
- **Brought back** (Restore, or a setting or grade band removed and added again): the row keeps
  its id. Its change carries `"at":{"+":"<hlc>"}`, a second stamp next to the deletion's; the
  later of the two decides on every device. Later changes of that row and of what is added under
  it carry the stamp too, and an edit without it (made before the row came back) is dropped on every device
  and listed under Conflicts when it differs from what came back.
- **Clashing names** (`terms(year, name)`, `courses(term_id, code)`, `cv_sections.title`): the
  larger id gets a suffix, "Semester 1 (2)", and is listed for the user to merge. The new name,
  and any row that went because its parent did, also goes out as a change, so devices that saw
  things in another order end up the same.
- **One-row tables** (`study`, `cv_profile`): fixed keys, so plain per-field newest-wins.
- **`grade_bands`** go with their scale: a new scale sends all its bands, and a removal of every
  band it doesn't have, under one stamp. Of two scales chosen at once, one wins with its bands.
  An edit of one band is per field.
- **`classes`:** rows like any other. Each import notes the range of ids it gave out in a synced
  setting (`timetable.import`, and `timetable.added.<id>` for a file added to it); only classes in
  a noted range show, so of two timetables imported at once the newest wins whole. With none of
  them there (an older Bagel imported), all show.
- **The same choice on two computers** (a reference on an assessment, a record or letter for an
  application, an entry of one `.bib` read into two items): the row with the smaller id stays on
  every computer, and gets what the other had.
- **`search_index`:** never synced; touched rows are re-indexed after applying.

**Ids**
- Keep `INTEGER` keys. New rows get a random id in [2^32, 2^53) from `db::new_id()`, passed
  explicitly at the INSERT sites (about 20).
- No UUID crate and no rewrite of every `i64` id to a string; foreign keys travel unchanged.
- Existing small ids stay: they belong to one line of history, because a joining device replaces
  its data (see decision 2).
- `library_uses` and `application_items` get a real `id INTEGER PRIMARY KEY`: they rely on hidden
  rowids today, which change on VACUUM and when encryption is turned on or off.

**Recording changes**
- TEMP triggers generated from `PRAGMA table_info` when the database opens, so they always match
  the schema.
- They write `(table, id, column, time)` into `sync_dirty`, and are switched off while a peer's
  batch is applied.
- No write function in `courses.rs` and the other modules changes.

**Attachments**
- `attachments.bytes` and `cv_profile.photo` stay in the local database.
- They travel inside the batches and copies (base64).

**Deleting files once every device has read them** (owner's decision, replacing the 30-day rule)
- Every linked device is registered in `devices/`, so the full set of readers is known.
- Each device rewrites its own `devices/<device>.json` after applying, with how far it has read
  each peer.
- An author deletes its log file *N* as soon as every registered device has read past *N*. The
  folder is then usually close to empty, but for the weekly copies below.
- Nothing is deleted while a device may still be joining (a snapshot under 7 days old that no
  registered device came from) or while a device's entry can't be read (for up to 30 days).
- Each device's entry says how far it has deleted its log (`gone`) and which snapshot it joined
  from (`from`). A reader that is behind `gone` can't catch up: Bagel says so and asks to join
  again. A batch missing for more than a day is said too, but not in the first hour after Bagel
  was closed or the computer asleep.
- Joining again first sends what is waiting. A device that was stopped can't: the question before
  joining says those changes stay only in the backup.
- Changes are numbered into `sync_outbox` first and leave it once their file is written, so a
  failed write or a crash sends the same batch again.
- A device that left keeps its log only until every registered device has read it, and for a day.
- **A device that never comes back** would hold files forever. Settings › Sync lists devices with
  when each was last seen, flags one not seen for 60 days, and offers **Remove device**, which
  deletes its `devices/` entry and leaves `devices/<device>.removed`, which tells it to stop.
  Never automatic. A removed device that returns must join again.
- Separate from this, rows removed by sync stay in the local "Changed by sync" list with Restore
  for 30 days; that list lives in each device's database, not in the shared folder. Each round, and
  each automatic backup, removes what is older.

**Adding a device: a fresh snapshot** (owner's decision)
- **Add a device** on an existing device writes a fresh snapshot of everything and
  shows the sync code.
- The new device loads it at once, records how far the snapshot covers each peer, then reads only
  later logs. It is up to date in one step, with no replay.
- A snapshot can be joined from once, within 7 days. After that any device deletes it, except the
  newest whole one: it may be all that is left once every computer is lost.
- No periodic compaction is needed, because logs no longer pile up.

**A copy for the worst case** (owner, 31 December 2026, changing the two rules above)
- Once a week each device writes everything, sealed, to `safe/` and deletes its copy from the week
  before. Nobody joins from it.
- After every computer is lost, first run with the sync folder and the sync code offers the newest
  whole copy there, with its date. Sync stays off until it is turned on again.
- A device that leaves takes its copy with it, unless that is the newest one.
- Sync is not a backup, and Settings › Sync says so. When joining is refused because the copy was
  used or is too old, Bagel offers to load that copy with sync off, for someone with no computer
  left to join. This computer's data is backed up first.

**Starting over**
- Turning sync on where a `.bagelSync` already is (after a restore, say) offers to start a new
  one. The old folder is renamed `.bagelSync-old-<time>` beside it, never deleted, and the new one
  has a new sync code. Computers on the old one stop with a message, keep their changes and join
  again.
- Restoring a backup turns sync off here, and this computer joins again under a new id.

**Encryption**
- A random 32-byte sync key; every file sealed with XChaCha20-Poly1305 (already a dependency;
  `lock.rs`'s `seal` / `open_sealed` become `pub(crate)`), with the file's relative name as
  associated data.
- The user sees the key once as a **sync code**, in the same format as the recovery key. There's
  no passphrase, so the folder holds nothing to guess at.
- The cloud provider sees only encrypted data, file sizes and timing.

**Schema versions**
- Each file carries the writer's `user_version`.
- An older app skips newer files, shows "Update Bagel on this computer to keep syncing", and
  keeps writing its own.
- New rule: migrations on synced tables only add, or ship a function that maps old changes.

## 4. The organised University folder

**Layout** (names are examples; every name can be in any language, section 4b)

```
University/                          chosen by the user, anywhere in a synced drive
  Y1T2/                              one per term: its folder name, editable, default "Y<year>T<term>"
    COMP1080ABC/                     one per course: its code
      Lectures/  Tutorials/          the subfolder set, editable in Settings
      Assignments/  Labs/
  Y1T3/ ...
  .bagelSync/                        encrypted sync files, only when sync is on
```

**How it works**
- The University folder is the existing base folder (`links.base_folder`), stored per device.
  Links inside it are already stored relative, so they work on any computer that points Bagel at
  its own copy of the folder.
- `terms.folder` and `courses.folder` (new columns) hold each folder's name and sync with the
  data. The subfolder set is a synced setting.
- Bagel creates a term's and a course's folders when they are added (create if missing, never
  overwrite). Deleting in Bagel keeps the folder tidy (owner, 9 Dec): removing a course moves its
  folder to the Trash / Recycle Bin, an emptied term's folder goes too, and removing a link or
  Library item whose file sits inside a course folder can move that file to the Trash. Bagel asks
  ("Unlink only" or "Move to Trash"), and only unlinks a file something else uses. Nothing outside the course folders is ever touched, and it's always
  the Trash, never a permanent delete.
- **Renames:** folder names stay fixed once created. Renaming a course or term offers "Rename the
  folder too", which renames only when the folder exists and the new name is free.
- **Files:** a course page gets Open folder, and "Add file" saves into the right subfolder.
  Library items for a course can be put in `Lectures` or `Tutorials`. A file elsewhere on disk is
  linked where it is; Bagel offers "Move into COMP1080ABC/Lectures" and moves it only when the
  user clicks.
- **Privacy:** these files are plain. Grades, assessments and the CV are never written there. If
  the user wants the files protected too, that has to come from the storage (OneDrive Personal
  Vault, a Synology encrypted shared folder).
- **Without sync:** another computer or phone still sees every course file through OneDrive or
  the NAS; Bagel's own data needs sync or a backup restore.

**First run**
- After the terms and grades: "Where do your university files go?"
  - **Let Bagel organise a folder:** choose or create e.g. `OneDrive/University`, and choose the
    subfolder names (English, Traditional Chinese, or typed).
  - **I'll link my own files:** today's behaviour.
- First run also has **"Already using Bagel on another computer?"**: choose the University folder
  on this computer (Bagel finds `.bagelSync` inside it), enter the sync code, and Bagel loads
  the snapshot and skips setup. The organised folder is handed over with the data: the same term
  and course folder names, resolved under this computer's path.

## 4b. Paths in other languages (e.g. Traditional Chinese, Taiwan)

- **Unicode throughout:** Rust paths, SQLite (UTF-8) and the JSON change files carry any script.
  Names like `大學/大一下/程式設計/講義` are ordinary.
- **One form of each name:** macOS can hand back decomposed (NFD) forms where Windows uses
  composed (NFC), so the same folder could look like two. Relative paths and folder names are
  stored and compared in NFC. Most Traditional Chinese characters look the same either way (only
  the rare compatibility ideographs change), but accented, Japanese and Korean names do not.
  This needs `unicode-normalization` (Unicode tables, not a few lines): the one new dependency.
- **Names valid on every OS and every sync drive:** see section 4d.
- **Case:** Windows and macOS ignore case in paths, so the base-folder check in
  `links::store_path` (today a case-sensitive `strip_prefix`) compares case-insensitively there.
- **Length:** Windows still has a 260-character path limit unless long paths are enabled.
  Chinese characters count one each; Bagel keeps folder names short and warns when a full path
  passes 240.
- **Never lossy:** `store_path` uses `to_string_lossy`. A path that isn't valid Unicode (possible
  on Windows) is refused with a message rather than stored altered.
- **Localised drive names:** OneDrive's root on a Traditional Chinese Windows can be
  `OneDrive - 個人`, and Documents may appear as 文件. Bagel never guesses these; the user picks
  the folder.
- **Default subfolder names:** English (Lectures, Tutorials, Assignments, Labs) or Traditional
  Chinese (講義, 習題課, 作業, 實驗), editable. The default term folder `Y1T2` can be renamed,
  e.g. `大一下`. Bagel orders terms by date, never by folder name.
- **Tests:** a Chinese University path round-trips (create, link, store relative, resolve under
  another device's `OneDrive - 個人/大學`); NFD and NFC forms match; cleaning keeps full-width
  punctuation; reserved names are avoided.
- **Manual check:** a Traditional Chinese Windows with OneDrive, naming folders through the IME.

## 4d. Names Windows and sync drives refuse

Every folder or file name Bagel makes from what the user types (term, course, subfolder) goes
through one function, `files::folder_name`, with the same rules on every OS, so a folder
made on a Mac never breaks Windows, OneDrive, Dropbox or Synology Drive.

| Rule | Why | What Bagel does |
|---|---|---|
| `" * : < > ? / \ \|` and control characters | Invalid on Windows and OneDrive; `/` and `\` on Dropbox | Replace with `-` |
| Leading or trailing spaces, trailing `.` | Windows drops them; OneDrive refuses leading and trailing spaces | Trim |
| `CON` `PRN` `AUX` `NUL` `COM0`–`COM9` `LPT0`–`LPT9` (and `COM¹²³` `LPT¹²³`), any case, with or without an extension (`aux.txt`, `Aux.md`) | Reserved device names on Windows; refused by OneDrive | Add `_` to the base name: `AUX_`, `aux_.txt` |
| `_vti_` anywhere | Refused by OneDrive and SharePoint | Replace with `-vti-` |
| `.lock`, `desktop.ini`, `thumbs.db`, `.ds_store`, `icon\r`, `.dropbox`, `.dropbox.attr` | Refused or ignored by OneDrive and Dropbox | Add `_` |
| Starting with `~$`, `.~`, `~`, `.` or `@` | `~$` refused by OneDrive and ignored by Dropbox; `.~` ignored by Dropbox; `~` refused by older SharePoint; `.` hidden or skipped by some clients; `@eaDir`, `@tmp` are Synology system folders | Drop the leading characters |
| `#recycle` | Synology's recycle bin | Add `_` |
| Two names in one folder that differ only in case (`Labs`, `labs`) | Windows and macOS treat them as one | Treat as the same name |
| An empty result | All of the above removed | Fall back to `Folder` |

Kept, because they're valid everywhere: full-width punctuation (`：` `？` `／`), `#`, `%`, `&`,
`'`, brackets, and every script, including Traditional Chinese.

**Length**
- Names are capped at 80 bytes of UTF-8 (about 26 Chinese characters), because a Synology
  *encrypted* shared folder reportedly allows only 143 bytes per name, and long names push paths
  over limits.
- Bagel warns when a full path passes 240 characters (Windows' 260-character limit without long
  paths) and refuses past 400 (OneDrive's total path limit).

**Files Bagel doesn't name:** a user's own file moved into a course folder keeps its name. If
the name breaks a rule above, Bagel says OneDrive or another drive may not sync it and offers
"Rename" with the cleaned name; it never renames silently.

**Tests:** a table of names and their cleaned form (`AUX` → `AUX_`, `com1.txt` → `com1_.txt`,
`Lab 1: Beams?` → `Lab 1- Beams-`, ` notes. ` → `notes`, `~$draft` → `draft`, `.hidden` →
`hidden`, `@eaDir` → `eaDir`, `_vti_x` → `-vti-x`, `desktop.ini` → `desktop.ini_`, `講義：第一週`
unchanged, a 40-character Chinese name cut at 80 bytes without splitting a character), and
case-only clashes.

**Sources:** [OneDrive and SharePoint restrictions](https://support.microsoft.com/en-us/office/64883a5d-228e-48f5-b3d2-eb39e07630fa),
[OneDrive renaming invalid characters](https://support.microsoft.com/en-gb/office/onedrive-can-rename-files-with-invalid-characters-99333564-c2ed-4e78-8936-7c773e958881),
[University of Maine: names OneDrive refuses](https://tdx.maine.edu/TDClient/2624/Portal/KB/Article/134558/File-names-that-are-not-allowed-for-OneDrive-files),
[Dropbox file names](https://help.dropbox.com/organize/file-names?fallback=true),
[Dropbox ignored files (forum)](https://www.dropboxforum.com/discussions/101000014/uploading-ignored-files/302858),
[Synology: files not syncing](https://www.synology.com/en-global/knowledgebase/DSM/tutorial/Collaboration/Why_are_files_not_synced_between_Synology_Drive_and_Drive_desktop_application),
[Synology Drive spec](https://www.synology.com/en-global/dsm/7.4/software_spec/synology_drive).
Not confirmed by the vendors themselves: OneDrive's full reserved-name list (a university page),
Dropbox's ignored names (a forum quote of an older help page), Synology's 143-byte limit for
encrypted folders, and how each client treats names starting with `.`. The rules above avoid all
of them anyway.

## 4c. What syncs and what stays on each device

- **Syncs:** every data table, term and course folder names, the subfolder set, and settings not
  listed below.
- **Stays on the device:** settings starting with `ui.`, `backup.`, `links.` (such as the University
  folder's path here), `sync.`, `bib_read.` or `update.`, and `files.organise`
  (`capture::local_setting`); also `bagel-lock.json`, the password, Touch ID and database encryption.
- **Links under the University folder** are stored relative, so each device resolves them under
  its own path.
- **Absolute links** sync as written. Other devices show "Not on this computer"; Relink there
  writes to a local `link_local_paths(link_id, path)`, so two devices don't overwrite each other.
- **Fix first:** `links::resolve` uses `Path::is_absolute`, which reads `C:\…` as relative on a
  Mac. Detect `X:\`, `\\` and `/` on every OS.
- `library_items.file_path` follows the same rules; its local path is the setting
  `links.library.<id>`. An application's Spectrum folder is a link too.
- **A course renamed or moved on one computer while a file was linked on another:** after each
  round and after Undo, a relative path that is missing is looked for at the same place in the
  folder its course has today (`links::follow_courses`).
- **A course folder that isn't there:** the course page offers the folders no course has, any
  other folder in the University folder, and last a new one. While sync is on, a course whose
  linked files haven't arrived isn't renamed or moved.

## 5. Conflicts and status

- **Settled without asking:** different fields of one row, different rows, identical values.
- **Shown:** the same field changed on both devices before either saw the other's change. Each
  change carries `was`; it's a conflict when `winner.was < loser.h` and the values differ.
- **Display:** Settings › Sync › "Changed on both computers": "CIVL2101 · Lab 3 · mark: kept
  78, replaced 87." The user types the other value again if that is the right one.
- **Status bar:** "Synced 2 min ago" · "Syncing…" · "Waiting for OneDrive (3 changes not
  sent)" · "1 change to check" · "Sync folder not found" · "Update Bagel to keep syncing".

## 6. Core sketch

Each file under 500 lines; plain functions over `&Path`. A storage trait arrives only with WebDAV,
the second backend.

- `sync.rs`
  - `turn_on(conn, folder) -> SyncCode`
  - `add_device(conn) -> SyncCode`: writes the fresh snapshot
  - `join(conn, folder, code)`: backs up with `backup::backup`, then replaces local data from the
    snapshot
  - `remove_device(conn, device)`
  - `run(conn) -> Report { sent, received, conflicts, waiting }`
  - `status(conn)`, `turn_off(conn)`
- `sync/hlc.rs`: `Hlc::next(last, now_ms)`, `Hlc::observe`
- `sync/capture.rs`: `install_triggers`, `flush(conn) -> Vec<Op>`
- `sync/apply.rs`: `apply(conn, ops) -> Vec<Conflict>`
- `sync/vault.rs`: `seal` / `open`, `write_batch`, `read_new`, `snapshot`, `prune` (deletes
  what every device has read)
- `files.rs` (the organised folder, no sync needed): `folder_name(raw) -> String` (clean and
  NFC), `ensure(conn, term_or_course)`, `rename_too(...)`, `place(conn, file, course, sub)`

**Migration 007 (organised folder):** `terms.folder`, `courses.folder`.

**Migration 008 (sync)**
- `sync_fields(tbl, id, col, hlc, was)`, with `col = '-'` marking a deletion
- `sync_dirty`, `sync_peers(device, seq, name)`, `sync_pending(op)`, `sync_conflicts`,
  `link_local_paths`
- Rebuild `library_uses` and `application_items` with an `id`

**Migration 011 (audit fixes):** `sync_outbox` and what the rules in section 3 need. An older Bagel
skips files written after it and says "Update Bagel".

**Dependencies**
- Organised folder: `unicode-normalization` (section 4b).
- Phase A sync: none (`getrandom`, `chacha20poly1305`, `sha2`, `serde_json`, `chrono` are
  already used).
- Phase B: none (`ureq` is already used by the updater).
- Phase C: none, but the OneDrive refresh token needs a home on Windows (decision 14).
- A QR-code crate only once a mobile app exists.

**When it runs:** at launch, 5 seconds after the last write, every 60 seconds on a background
thread (reading on-demand placeholders can block), and on quit. No file-watcher crate.

**Tests** (`sync/tests.rs`: two in-memory databases, two temp folders, and a "courier" that
copies files between them)
- Different fields of one row edited on both devices: both kept.
- Same field edited on both: newest wins, plus one conflict row.
- A delete on one device against a child added on the other: both converge, and the child can be
  restored.
- A clashing name gets the suffix.
- The courier delivers late, out of order, twice, cut short, as `x-DESKTOP-1.ops`, and with a
  sequence gap: both databases end identical (compare dumps).
- Clock skew of ±1 day.
- An older schema skips a newer file.
- An attachment arriving after its change.
- Starting from a snapshot equals replaying the logs.
- A log file is deleted only after every registered device has read it; a removed device stops
  blocking deletion.
- A joining device is up to date from the snapshot alone.
- A wrong sync code is refused.

## 7. Interface

- **Settings › Files:** the University folder, Organise on or off, the subfolder names, Open
  folder.
- **Settings › Sync, off:** "Keep Bagel the same on your other devices", with **Set up sync**
  and **Join from another device**.
- **Set up:** uses the University folder (or asks for a folder when files aren't organised), then
  shows the sync code once (copy, print). Hint: "Mark this folder 'Always keep on this device'".
- **Add a device:** writes the snapshot and shows the code.
- **Join** (also on first run): choose the University folder on this computer, enter the code,
  then "This replaces the data on this computer. A backup is made first." When the sync folder is
  in the University folder, that is set too; else Settings › Sync asks for it.
- **Choose folder** (while on): the sync folder is somewhere else now. Only the same one is taken.
- **On:** the folder, last sync, devices with when each was last seen (Remove device on each),
  Sync now, Show sync code (behind the lock), Changed by sync, Turn off.

## 8. Mobile path

- **GPUI on mobile:** only the community `gpui-mobile` 0.1.0 exists and it's early. Plan on the
  Rust core through **UniFFI** with a SwiftUI or Compose app, and look at GPUI again later.
- **The core needs:**
  - the data folder passed in (`app_dir` has no mobile case);
  - `sync::run` callable from a background task;
  - the storage functions behind the storage trait (it arrives with the OneDrive API);
  - no desktop paths in synced fields (covered by the link rules);
  - a check that the bundled SQLCipher with vendored OpenSSL cross-compiles for iOS and Android.
- **Backends:** the OneDrive API first (owner's decision), WebDAV later; the iCloud Drive folder
  works on iOS only.

## 9. Build order (each a commit)

Organised folder first: it is smaller and useful on one computer.

1. `links.rs`: cross-OS absolute-path detection, case-insensitive base-folder match on Windows
   and macOS, NFC, refuse non-Unicode paths.
2. Migration 007 and `files.rs` (names cleaned by the rules in 4d, ensure, rename too), with
   the Chinese-path and blocked-name tests.
3. First run's files question, Settings › Files, Open folder and Add file on the course page,
   Move into course folder.
4. Library items placed in course subfolders.

Then sync:

5. `db::new_id()` and explicit ids at the INSERT sites.
6. Migration 008.
7. `hlc.rs` with tests.
8. `capture.rs`: triggers and flush.
9. `apply.rs` with the two-database tests (no files yet).
10. `vault.rs`: sealing, layout, cursors, `devices/`, deletion once all have read, courier tests.
11. Attachments as blobs.
12. Add a device (snapshot), join, remove device; first run's "Already using Bagel".
13. The schema-version gate.
14. Settings › Sync and the status bar.
15. The conflict list and Restore.
16. A manual run on two real PCs over OneDrive, one with a Traditional Chinese folder path,
    checked at 860×520 and 1600×1000.
17. Later, with the mobile apps: the OneDrive API first (brings the storage trait), then
    WebDAV for the Synology NAS, then UniFFI.

## 10. Risks

- Random-id collision is about 5 in 10^9 at 10,000 rows; the insert would fail loudly rather than
  mix data.
- Deletion records and `sync_fields` grow forever; fine at this size, add expiry if it ever
  matters.
- If the sync code is lost and every device is gone, the cloud files can't be read; local data is
  unaffected.
- A device whose clock is far ahead wins simultaneous edits.
- "Delete wins" can surprise; the Restore list covers it.
- One device moves a course, a second then removes the empty term, and the drive brings the second's
  file to a third device a round before the first's: the third still has the course in that term
  and removes it, on every device. Restore there (the term, then the course and what was in it) brings it back.
- A device left registered but unused blocks deletion; the 60-day flag and Remove device cover
  it.
- Organised-folder files are only as private as the drive they're in.
- Two PCs creating the same course folder at the same moment can produce a vendor duplicate
  (`COMP1080ABC-DESKTOP`); rare, because folders are made only when a course is added.

## 11. Decisions

Decided by the owner (9 December 2026):

1. **Sync all the time.** Bagel syncs at launch and keeps syncing while open (5 seconds after
   the last edit, every 60 seconds, and on quit), so conflicts should be rare.
2. **Joining replaces.** A second device that already has data replaces it with the synced data,
   after a backup. No merge of two separate histories, so no id renumbering.
3. **A generated sync code**, not a passphrase. No Argon2id step.
4. **Phones and tablets use an API first, not a synced folder:** the OneDrive API (Phase C)
   comes before WebDAV for mobile. Not being built yet; noted for when the apps start.

5. **Organised folder and sync are separate.** Course files are plain files in the University
   folder; Bagel's data stays in its encrypted database and syncs through encrypted change files.
   (The owner asked for no Bagel folder; `.bagelSync` holds only those change files,
   because without a server they need a shared place, and a sealed copy from each device a week.)
6. **Change files are deleted once every linked device has read them**, not after 30 days.
7. **A new device gets a fresh, complete snapshot** from an existing device, so it is up to date
   at once.
8. **The organised folder is handed over:** the new device asks where the University folder is on
   that computer and uses the same folder names.
9. **Paths in any language**, including Traditional Chinese (Taiwan).
10. **The sync folder is `.bagelSync`**, a dot folder like Spectrum's. Check on Windows with
    OneDrive that it syncs (Windows shows dot folders; it doesn't hide them).
11. **References always stay in Bagel.** Bagel never edits or deletes anything in a `.bib`; it
    only appends. When an entry disappears from a `.bib`, Bagel keeps the reference and marks that
    use as no longer in the file. A reference leaves Bagel only when the user deletes it in Bagel.
    (Already how `library::bib` works, with tests.) Sync carries these marks like any other field;
    a `.bib` change on one computer never deletes a reference on another.
    Bagel follows every `.bib` the project's document loads (owner, 31 December 2026; before, one).
    Each use keeps the entry as its own project has it, so two projects may cite one work
    differently. A real change in a file goes into the Library item; another project's entry only
    fills what the item lacks; an entry that didn't change leaves what was typed in Bagel. When a
    change to references comes in through sync, each computer looks at its files again, but only
    adds what is missing, so two versions of one project never answer each other.
12. **Deleting in Bagel clears the organised folder**, into the Trash, only inside course
    folders (section 4). On another device, sync applies the delete to Bagel's data; the folder
    change reaches it through the sync drive itself.

Still open (defaults used until decided):

13. Theme and colour style: stay per device (default).
14. The OneDrive refresh token on Windows: sealed inside the database, so no `keyring` dependency
    (default; decide in Phase C).
15. Restore for rows removed by sync: 30 days (default).
16. A locked Bagel doesn't sync; it catches up after unlocking (default, and required when the
    database is encrypted).
17. A device not seen for 60 days is flagged for removal (default).
18. Default subfolder names: Lectures, Tutorials, Assignments, Labs, or 講義, 習題課, 作業, 實驗
    (default, editable); and whether each assessment gets its own folder under Assignments (default
    no).

## 12. Out of scope

- Real-time collaboration or sharing with other people.
- Merging text within one field.
- Syncing course files through Bagel: OneDrive or the NAS does that. Linked working files and
  Spectrum projects stay pointers.
- A Bagel-run server.
- A file-watcher.
- CloudKit, Dropbox, Google Drive and S3 APIs.
- Syncing the password between devices.
- Expiring deletion records.

## Sources

- [SQLite: How to corrupt a database file](https://sqlite.org/howtocorrupt.html)
- [Microsoft device-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-device-code)
- [OneDrive app folder](https://learn.microsoft.com/en-us/graph/onedrive-sharepoint-appfolder)
- [Graph throttling limits](https://learn.microsoft.com/en-us/graph/throttling-limits)
- [OneDrive duplicate files](https://support.microsoft.com/en-us/onedrive/duplicate-files-in-onedrive)
- [Apple: providing access to directories](https://developer.apple.com/documentation/uikit/providing-access-to-directories)
  and [DTS thread on third-party provider folders](https://developer.apple.com/forums/thread/691738)
- [Android Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files)
- [Synology WebDAV Server](https://www.synology.com/dsm/7.2/software_spec/webdav)
- [cr-sqlite](https://github.com/vlcn-io/cr-sqlite), [Loro](https://github.com/loro-dev/loro),
  [Automerge](https://github.com/automerge/automerge), [UniFFI](https://github.com/mozilla/uniffi-rs)
- [gpui-mobile](https://docs.rs/crate/gpui-mobile/0.1.0)
- [rusqlite features](https://github.com/rusqlite/rusqlite/blob/master/Cargo.toml)
