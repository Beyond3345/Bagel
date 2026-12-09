-- Custom terms (owner request, 9 December 2026): any number of terms with the user's own dates,
-- so the calendar and the month Term 1 starts are no longer stored. Each term can carry an exam
-- period, and a timetable imported from an .ics file fills `classes`.
CREATE TABLE study_new (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  scale TEXT NOT NULL CHECK (scale IN ('4.0','4.3','7','wam'))
);
INSERT INTO study_new (id, scale) SELECT id, scale FROM study;
DROP TABLE study;
ALTER TABLE study_new RENAME TO study;
ALTER TABLE terms ADD COLUMN exam_starts TEXT;
ALTER TABLE terms ADD COLUMN exam_ends TEXT;
CREATE TABLE classes (                   -- one row per class meeting, local time
  id        INTEGER PRIMARY KEY,
  course_id INTEGER REFERENCES courses(id) ON DELETE SET NULL,
  title     TEXT NOT NULL,
  location  TEXT,
  starts    TEXT NOT NULL,               -- 'YYYY-MM-DDTHH:MM'
  ends      TEXT NOT NULL
);
CREATE INDEX classes_starts ON classes(starts);
