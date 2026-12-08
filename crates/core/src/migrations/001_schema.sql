CREATE TABLE terms (
  id     INTEGER PRIMARY KEY,
  year   TEXT NOT NULL,                  -- 'Year 2'
  name   TEXT NOT NULL,                  -- 'Semester 1', 'Trimester 2', 'Summer'
  starts TEXT, ends TEXT,                -- current: contains today, else the latest started
  UNIQUE (year, name)
);
CREATE TABLE study (                     -- how this university counts; one row, set on first run
  id         INTEGER PRIMARY KEY CHECK (id = 1),
  calendar   TEXT NOT NULL CHECK (calendar IN ('semester','trimester')),
  year_start INTEGER NOT NULL CHECK (year_start IN (2, 9)),   -- Term 1 in February or September
  scale      TEXT NOT NULL CHECK (scale IN ('4.0','4.3','7','wam'))
);
CREATE TABLE grade_bands (               -- the points scale's bands, edited to the handbook; none for WAM
  grade        TEXT PRIMARY KEY,         -- 'A+'
  from_percent REAL NOT NULL CHECK (from_percent BETWEEN 0 AND 100),
  points       REAL NOT NULL CHECK (points >= 0)
);
CREATE TABLE people (                    -- lecturers and referees
  id INTEGER PRIMARY KEY, name TEXT NOT NULL,
  role TEXT, organisation TEXT, email TEXT, notes TEXT
);
CREATE TABLE courses (
  id          INTEGER PRIMARY KEY,
  term_id     INTEGER NOT NULL REFERENCES terms(id) ON DELETE RESTRICT,
  code        TEXT NOT NULL,             -- 'CIVL2101'
  name        TEXT NOT NULL,
  credits     INTEGER NOT NULL CHECK (credits > 0),
  target      INTEGER CHECK (target BETWEEN 0 AND 100),
  grade       TEXT,                      -- final grade, entered when the term is over
  lecturer_id INTEGER REFERENCES people(id) ON DELETE SET NULL,
  icon TEXT, hue TEXT,
  UNIQUE (term_id, code)                 -- a retake in a later term is a separate course
);
CREATE TABLE assessments (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  course_id INTEGER NOT NULL REFERENCES courses(id) ON DELETE RESTRICT,
  kind      TEXT NOT NULL CHECK (kind IN
            ('assignment','quiz','test','exam','lab','project','presentation')),
  title     TEXT NOT NULL,
  weight    INTEGER NOT NULL CHECK (weight BETWEEN 0 AND 100),
  due       TEXT NOT NULL,               -- '2026-12-11T23:59'
  score     REAL,                        -- NULL until marked
  max_score REAL NOT NULL DEFAULT 100,
  status    TEXT NOT NULL CHECK (status IN ('pending','submitted','graded'))
);
CREATE TABLE library_items (
  id INTEGER PRIMARY KEY, kind TEXT NOT NULL, title TEXT NOT NULL,
  creators TEXT, year INTEGER, url TEXT, file_path TEXT, notes TEXT,
  bibtex   TEXT,                         -- the entry as written; NULL for material that is not cited
  keywords TEXT                          -- yours, plus the entry's own keywords field
);
CREATE TABLE library_uses (              -- which work uses which reference; none = unlinked
  item_id       INTEGER NOT NULL REFERENCES library_items(id) ON DELETE CASCADE,
  course_id     INTEGER REFERENCES courses(id)     ON DELETE CASCADE,
  assessment_id INTEGER REFERENCES assessments(id) ON DELETE CASCADE,
  cite_key TEXT,                         -- the key in that project, which may differ between projects
  bib_file TEXT,                         -- 'references.bib' when the use came from a Spectrum project
  in_bib   INTEGER NOT NULL DEFAULT 1    -- 0 once the entry has gone from that file
);
CREATE TABLE cv_profile (                -- the letterhead of every export; one row
  id INTEGER PRIMARY KEY CHECK (id = 1),
  name TEXT NOT NULL, name_alt TEXT,     -- name_alt: the name in a second script
  headline TEXT, summary TEXT, photo BLOB
);
CREATE TABLE cv_contacts (
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,                    -- 'email', 'phone', 'link': the style picks the icon
  label TEXT NOT NULL, url TEXT, sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE cv_sections (               -- 'Education', 'Experience', 'Technical skills'
  id INTEGER PRIMARY KEY, title TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL CHECK (kind IN ('entries','skills')),
  side INTEGER NOT NULL DEFAULT 0,       -- 1 = the narrow column of a two-column style
  sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE cv_entries (                -- one role, project, award or course of study
  id INTEGER PRIMARY KEY,
  section_id INTEGER NOT NULL REFERENCES cv_sections(id) ON DELETE RESTRICT,
  parent_id  INTEGER REFERENCES cv_entries(id) ON DELETE CASCADE,  -- an earlier role at the same place
  title   TEXT NOT NULL,                 -- 'Engineering Intern'
  place   TEXT,                          -- 'Example Consultants, Hong Kong SAR'
  starts  TEXT, ends TEXT,               -- '2026-06'; ends may be 'present'
  bullets TEXT,                          -- what you did, one line each
  links   TEXT,                          -- 'GitHub https://...', one per line, shown in place of dates
  assessment_id INTEGER REFERENCES assessments(id) ON DELETE SET NULL
);
CREATE TABLE cv_skills (                 -- skills and languages
  id INTEGER PRIMARY KEY,
  section_id INTEGER NOT NULL REFERENCES cv_sections(id) ON DELETE RESTRICT,
  name   TEXT NOT NULL,
  rating INTEGER CHECK (rating BETWEEN 0 AND 10),  -- 'Python 8/10'; empty for a language
  note   TEXT,                           -- 'Mother tongue, IELTS 8.5'
  sort   INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE letters (                   -- reference letters
  id INTEGER PRIMARY KEY,
  referee_id INTEGER NOT NULL REFERENCES people(id) ON DELETE RESTRICT,
  purpose TEXT, asked_on TEXT, received_on TEXT, notes TEXT,
  status TEXT NOT NULL CHECK (status IN ('to_ask','asked','received'))
);
CREATE TABLE applications (              -- jobs, internships, scholarships
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('job','internship','scholarship','programme','other')),
  title TEXT NOT NULL, organisation TEXT, due TEXT,
  description TEXT,                      -- the advert, pasted in; used for matching
  recipient TEXT,                        -- the address block of the cover letter
  status TEXT NOT NULL CHECK (status IN
         ('planning','drafting','submitted','successful','unsuccessful'))
);
CREATE TABLE application_items (         -- what one application uses
  application_id INTEGER NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  entry_id  INTEGER REFERENCES cv_entries(id) ON DELETE CASCADE,
  letter_id INTEGER REFERENCES letters(id)    ON DELETE CASCADE,
  CHECK ((entry_id IS NULL) <> (letter_id IS NULL))
);
CREATE TABLE attachments (               -- files kept inside the database
  id INTEGER PRIMARY KEY,
  entry_id       INTEGER REFERENCES cv_entries(id)   ON DELETE CASCADE,
  letter_id      INTEGER REFERENCES letters(id)      ON DELETE CASCADE,
  application_id INTEGER REFERENCES applications(id) ON DELETE CASCADE,
  name TEXT NOT NULL, bytes BLOB NOT NULL, added TEXT NOT NULL,
  CHECK ((entry_id IS NOT NULL) + (letter_id IS NOT NULL) + (application_id IS NOT NULL) = 1)
);
CREATE TABLE links (                     -- working files: linked, never copied
  id             INTEGER PRIMARY KEY,
  course_id      INTEGER REFERENCES courses(id)      ON DELETE CASCADE,
  assessment_id  INTEGER REFERENCES assessments(id)  ON DELETE CASCADE,
  application_id INTEGER REFERENCES applications(id) ON DELETE CASCADE,
  kind           TEXT NOT NULL CHECK (kind IN ('spectrum','notes','file','folder')),
  path           TEXT NOT NULL,
  spectrum_id    TEXT,                   -- Spectrum's registry id, when it has one
  CHECK ((course_id IS NOT NULL) + (assessment_id IS NOT NULL) + (application_id IS NOT NULL) = 1)
);

-- One full-text table for every searchable record (plan: "One FTS5 table with the trigram tokenizer").
CREATE VIRTUAL TABLE search_index USING fts5(
  area UNINDEXED, row_id UNINDEXED, text, tokenize = 'trigram'
);
