-- Batches of changes stamped and numbered here but not yet written to the sync folder. A batch
-- leaves only once its file is written, so a full or missing drive, or a crash, loses nothing.
CREATE TABLE sync_outbox (seq INTEGER PRIMARY KEY, batch BLOB NOT NULL);
-- When changes from a peer last arrived here, and since when its next file has been missing
-- (both Unix milliseconds).
ALTER TABLE sync_peers ADD COLUMN got INTEGER;
ALTER TABLE sync_peers ADD COLUMN stuck INTEGER;
-- Earlier versions sent a setting or grade band that was removed and added again as a removal
-- only. Such a row is here but marked deleted: send it again whole, so the others get it back.
INSERT OR IGNORE INTO sync_dirty
  SELECT 'grade_bands', grade, '*' FROM grade_bands
  WHERE EXISTS (SELECT 1 FROM sync_fields WHERE tbl = 'grade_bands' AND id = grade AND col = '-');
INSERT OR IGNORE INTO sync_dirty
  SELECT 'settings', key, '*' FROM settings
  WHERE EXISTS (SELECT 1 FROM sync_fields WHERE tbl = 'settings' AND id = key AND col = '-');
