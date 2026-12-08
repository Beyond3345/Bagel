-- Steps on an assessment: a plain checklist (render 4). Not in the plan's schema; added in Phase 1.
CREATE TABLE steps (
  id            INTEGER PRIMARY KEY,
  assessment_id INTEGER NOT NULL REFERENCES assessments(id) ON DELETE CASCADE,
  text          TEXT NOT NULL,
  done          INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0, 1)),
  position      INTEGER NOT NULL
);
