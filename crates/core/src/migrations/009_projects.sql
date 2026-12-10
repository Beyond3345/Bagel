-- Projects, societies and competitions (owner request, 10 December 2026): a courses row with no
-- term, no credits and no grade. They run across terms; their deadlines are weight-0
-- assessments, and they keep links, Library material and a folder like a course.
CREATE TABLE courses_new (
  id          INTEGER PRIMARY KEY,
  term_id     INTEGER REFERENCES terms(id) ON DELETE RESTRICT,   -- NULL for a project
  kind        TEXT NOT NULL DEFAULT 'course'
              CHECK (kind IN ('course','project','society','competition')),
  code        TEXT NOT NULL,             -- a project's name
  name        TEXT NOT NULL,
  credits     INTEGER NOT NULL CHECK (credits >= 0),
  target      INTEGER CHECK (target BETWEEN 0 AND 100),
  grade       TEXT,
  lecturer_id INTEGER REFERENCES people(id) ON DELETE SET NULL,
  icon TEXT, hue TEXT, folder TEXT,
  CHECK ((kind = 'course') = (term_id IS NOT NULL)),
  UNIQUE (term_id, code)
);
INSERT INTO courses_new (id, term_id, code, name, credits, target, grade, lecturer_id, icon, hue, folder)
  SELECT id, term_id, code, name, credits, target, grade, lecturer_id, icon, hue, folder FROM courses;
DROP TABLE courses;
ALTER TABLE courses_new RENAME TO courses;
