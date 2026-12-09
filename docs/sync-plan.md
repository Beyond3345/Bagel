# Sync plan: two PCs now, phones and tablets later

Status: planned (9 December 2026), not built. Researched with a Fable subagent; claims about this
repo were checked against the code. The owner's decisions are in section 11.

## Recommendation

Sync with **per-device, write-once, end-to-end encrypted change files in a folder the user
picks**, merged field by field (the newest edit wins, ordered by a hybrid logical clock, HLC).

- Phase A needs no server, no account, no network code and **no new dependency**.
- It works with any folder a desktop client already syncs: OneDrive, Synology Drive, Dropbox,
  iCloud Drive, Google Drive, Syncthing or an SMB share.
- Mobile apps later read and write the same files over WebDAV (Synology, Nextcloud) or the
  OneDrive API, because a phone app can't use those vendors' folders directly.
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

**Folder layout** (`<chosen folder>/Bagel Sync/`)

```
bagel-sync.json                 plain: {format:1, vault_id, check}  (check = an empty message sealed with the key)
log/<device>/<seq:08>.ops       one sealed batch per flush, never changed after writing
snap/<hlc>-<device>.snap        sealed: every live field + deletions + {device: seq} covered
blobs/<aa>/<keyed-hash>.blob    sealed attachment bytes
```

- Write to `*.tmp`, then rename.
- A device writes and deletes only names containing its own id, so vendor conflict copies can't
  arise.
- Readers ignore `.tmp`, unknown names (`-DESKTOP-…`, ` (1)`) and files that fail to decrypt;
  those are retried next round.
- For each peer, keep the highest gap-free sequence number applied; stop at a gap.

**Record format** (JSON lines inside the sealed file; header
`{"v":1,"schema":7,"device":"a1b2c3d4","seq":42}`)

```
{"h":"<ms:012x>-<ctr:04x>-<device>","t":"assessments","id":812345,"set":{"score":78.5},"was":{"score":"<prev hlc>"}}
{"h":…,"t":"steps","id":…,"del":1}
{"h":…,"t":"classes","all":[…rows…]}
{"h":…,"t":"attachments","id":…,"set":{"name":"cv.pdf","bytes":{"blob":"<hash>","size":123456}}}
```

**Merge rules**
- **Per field:** the higher HLC wins. The local clock never falls behind a stamp it has seen, so
  a wrong system clock only decides truly simultaneous edits. Warn when a peer's stamp is more
  than 10 minutes ahead.
- **Row or parent not there yet:** the change waits in `sync_pending` and is retried each round
  (covers late files and attachments not yet downloaded).
- **Deletes:** a deletion always wins and is kept. Applying it removes children first. Each
  removed row is saved in "Changed by sync" with **Restore** for 30 days.
- **Clashing names** (`terms(year, name)`, `courses(term_id, code)`, `cv_sections.title`): the
  larger id gets a suffix, "Semester 1 (2)", and is listed for the user to merge.
- **One-row tables** (`study`, `cv_profile`, `grade_bands`): fixed keys, so plain per-field
  newest-wins.
- **`classes`:** synced as one unit; the newest import wins whole.
- **`search_index`:** never synced; touched rows are re-indexed after applying.

**Ids**
- Keep `INTEGER` keys. New rows get a random id in [2^32, 2^53) from `db::new_id()`, passed
  explicitly at the INSERT sites (about 20).
- No UUID crate and no rewrite of every `i64` id to a string; foreign keys travel unchanged.
- Existing small ids stay: they belong to one line of history, because a joining device replaces
  its data (see decision 1).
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
- In the change files they're a reference to `blobs/…`, named `sha256(key ‖ bytes)`.
- Unreferenced blobs older than 30 days are deleted during compaction.

**Snapshots and compaction**
- A snapshot holds every live field with its stamp, so there is one merge path.
- A device writes one when its log passes 200 files.
- Each device deletes its own log files once a snapshot covers them and they're over 30 days old.
- A new or long-offline device loads the newest snapshot, then the logs after it.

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

## 4. What syncs and what stays on each device

- **Syncs:** every data table, and settings not listed below.
- **Stays on the device:** `ui.*`, `backup.*`, `links.base_folder`, `sync.*`,
  `bagel-lock.json`, the password, Touch ID and database encryption.
- **Links under the base folder** are already stored relative (`links::store_path`), so each
  device resolves them against its own base folder with no change.
- **Absolute links** sync as written. Other devices show "Not on this computer"; Relink there
  writes to a local `link_local_paths(link_id, path)`, so two devices don't overwrite each other.
- **Fix first:** `links::resolve` uses `Path::is_absolute`, which reads `C:\…` as relative on a
  Mac. Detect `X:\`, `\\` and `/` on every OS.
- `library_items.file_path` follows the same rules.

## 5. Conflicts and status

- **Settled without asking:** different fields of one row, different rows, identical values.
- **Shown:** the same field changed on both devices before either saw the other's change. Each
  change carries `was`; it's a conflict when `winner.was < loser.h` and the values differ.
- **Display:** Settings › Sync › "Changed on both computers": "CIVL2101 Lab 3 score: kept 78
  (Laptop, 21:04); the other was 87 (Desk PC, 20:50). [Use 87]". "Use" is an ordinary edit.
- **Status bar:** "Synced 2 min ago" · "Syncing…" · "Waiting for OneDrive (3 changes not
  sent)" · "1 change to check" · "Sync folder not found" · "Update Bagel to keep syncing".

## 6. Core sketch

Each file under 500 lines; plain functions over `&Path`. A storage trait arrives only with WebDAV,
the second backend.

- `sync.rs`
  - `turn_on(conn, folder) -> SyncCode`
  - `join(conn, folder, code)`: backs up with `backup::backup`, then replaces local data
  - `run(conn) -> Report { sent, received, conflicts, waiting }`
  - `status(conn)`, `turn_off(conn)`
- `sync/hlc.rs`: `Hlc::next(last, now_ms)`, `Hlc::observe`
- `sync/capture.rs`: `install_triggers`, `flush(conn) -> Vec<Op>`
- `sync/apply.rs`: `apply(conn, ops) -> Vec<Conflict>`
- `sync/vault.rs`: `seal` / `open`, `write_batch`, `read_new`, `snapshot`, `compact`

**Migration 007**
- `sync_fields(tbl, id, col, hlc, was)`, with `col = '-'` marking a deletion
- `sync_dirty`, `sync_peers(device, seq, name)`, `sync_pending(op)`, `sync_conflicts`,
  `link_local_paths`
- Rebuild `library_uses` and `application_items` with an `id`

**Dependencies**
- Phase A: none (`getrandom`, `chacha20poly1305`, `sha2`, `serde_json`, `chrono` are already
  used).
- Phase B: none (`ureq` is already used by the updater).
- Phase C: none, but the OneDrive refresh token needs a home on Windows (decision 6).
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
- A wrong sync code is refused.

## 7. Interface

- **Settings › Sync, off:** "Keep Bagel the same on your other devices", with **Set up sync**
  and **Join from another device**.
- **Set up:** choose a folder, then show the sync code once (copy, print). Hint: "Mark this
  folder 'Always keep on this device'".
- **Join:** choose the same folder, enter the code, then "This replaces the data on this
  computer. A backup is made first."
- **On:** the folder, last sync, devices with when each was last seen, Sync now, Show sync code
  (behind the lock), Changed by sync, Turn off.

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

1. Fix cross-OS absolute-path detection in `links.rs`.
2. `db::new_id()` and explicit ids at the INSERT sites.
3. Migration 007.
4. `hlc.rs` with tests.
5. `capture.rs`: triggers and flush.
6. `apply.rs` with the two-database tests (no files yet).
7. `vault.rs`: sealing, layout, cursors, courier tests.
8. Attachments as blobs.
9. Snapshot, compaction, join.
10. The schema-version gate.
11. Settings › Sync and the status bar.
12. The conflict list and Restore.
13. A manual run on two real PCs over OneDrive, checked at 860×520 and 1600×1000.
14. Later, with the mobile apps: the OneDrive API first (brings the storage trait), then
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

## 11. Decisions

Decided by the owner (9 December 2026):

1. **Sync all the time.** Bagel syncs at launch and keeps syncing while open (5 seconds after
   the last edit, every 60 seconds, and on quit), so conflicts should be rare.
2. **Joining replaces.** A second device that already has data replaces it with the synced data,
   after a backup. No merge of two separate histories, so no id renumbering.
3. **A generated sync code**, not a passphrase. No Argon2id step.
4. **Phones and tablets use an API first, not a synced folder:** the OneDrive API (Phase C)
   comes before WebDAV for mobile. Not being built yet; noted for when the apps start.

Still open (defaults used until decided):

5. Theme and colour style: stay per device (default).
6. The OneDrive refresh token on Windows: sealed inside the database, so no `keyring` dependency
   (default; decide in Phase C).
7. 30 days for Restore and for keeping old log files (default).
8. A locked Bagel doesn't sync; it catches up after unlocking (default, and required when the
   database is encrypted).

## 12. Out of scope

- Real-time collaboration or sharing with other people.
- Merging text within one field.
- Syncing linked working files or Spectrum projects (links stay pointers).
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
