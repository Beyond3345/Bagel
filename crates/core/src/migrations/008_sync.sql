-- Sync (docs/sync-plan.md section 3). The two tables that relied on hidden rowids get a real id,
-- since rowids change on VACUUM and when encryption is turned on or off.
CREATE TABLE library_uses_new (
  id            INTEGER PRIMARY KEY,
  item_id       INTEGER NOT NULL REFERENCES library_items(id) ON DELETE CASCADE,
  course_id     INTEGER REFERENCES courses(id)     ON DELETE CASCADE,
  assessment_id INTEGER REFERENCES assessments(id) ON DELETE CASCADE,
  cite_key TEXT,
  bib_file TEXT,
  in_bib   INTEGER NOT NULL DEFAULT 1
);
INSERT INTO library_uses_new (item_id, course_id, assessment_id, cite_key, bib_file, in_bib)
  SELECT item_id, course_id, assessment_id, cite_key, bib_file, in_bib FROM library_uses;
DROP TABLE library_uses;
ALTER TABLE library_uses_new RENAME TO library_uses;

CREATE TABLE application_items_new (
  id             INTEGER PRIMARY KEY,
  application_id INTEGER NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  entry_id  INTEGER REFERENCES cv_entries(id) ON DELETE CASCADE,
  letter_id INTEGER REFERENCES letters(id)    ON DELETE CASCADE,
  CHECK ((entry_id IS NULL) <> (letter_id IS NULL))
);
INSERT INTO application_items_new (application_id, entry_id, letter_id)
  SELECT application_id, entry_id, letter_id FROM application_items;
DROP TABLE application_items;
ALTER TABLE application_items_new RENAME TO application_items;

-- The newest stamp of each synced field; col '-' marks a deleted row (it stays deleted).
CREATE TABLE sync_fields (tbl TEXT NOT NULL, id INTEGER NOT NULL, col TEXT NOT NULL, hlc TEXT NOT NULL,
  PRIMARY KEY (tbl, id, col)) WITHOUT ROWID;
-- Fields changed here and not yet written to the sync folder (filled by TEMP triggers).
CREATE TABLE sync_dirty (tbl TEXT NOT NULL, id INTEGER NOT NULL, col TEXT NOT NULL,
  PRIMARY KEY (tbl, id, col)) WITHOUT ROWID;
-- How far this device has applied each peer's log.
CREATE TABLE sync_peers (device TEXT PRIMARY KEY, seq INTEGER NOT NULL DEFAULT 0, name TEXT);
-- Changes whose row or parent hasn't arrived yet; retried every round.
CREATE TABLE sync_pending (id INTEGER PRIMARY KEY, op TEXT NOT NULL);
-- The same field changed on two devices: what was kept and what was replaced.
CREATE TABLE sync_conflicts (id INTEGER PRIMARY KEY, tbl TEXT NOT NULL, row_id INTEGER NOT NULL,
  col TEXT NOT NULL, kept TEXT, lost TEXT, at TEXT NOT NULL);
-- Rows another device deleted, kept 30 days for Restore.
CREATE TABLE sync_removed (id INTEGER PRIMARY KEY, tbl TEXT NOT NULL, row_id INTEGER NOT NULL,
  data TEXT NOT NULL, at TEXT NOT NULL);
-- Relink of an absolute link on this device only (another computer's path stays as it was).
CREATE TABLE link_local_paths (link_id INTEGER PRIMARY KEY REFERENCES links(id) ON DELETE CASCADE,
  path TEXT NOT NULL);
