//! Links to Spectrum projects: following one that Spectrum moved, and what goes with the last one.

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{LOCAL, Link, Owner, atomic, place, point_at, reindex, same_place, store_path};
use crate::spectrum::Project;
use crate::{Result, library};

impl Link {
    /// Whether it is a Spectrum project, there or not.
    pub fn is_project(&self) -> bool {
        self.kind == "spectrum" || self.spectrum_id.is_some()
    }
}

/// A link's id, kind, path, project and this device's own path.
type Row = (i64, String, String, Option<String>, Option<String>);

/// Points each link to a Spectrum project at where Spectrum's list has that project now. One linked
/// without its number (Choose folder, an application) learns it from the folder, but only where the
/// list agrees: a copy of a project's folder has the number too and stays what it is. Returns how
/// many moved.
pub fn follow_projects(conn: &Connection, listed: &[Project]) -> Result<usize> {
    if listed.is_empty() {
        return Ok(0);
    }
    let mut st = conn.prepare(&format!(
        "SELECT l.id, l.kind, l.path, l.spectrum_id, {LOCAL} FROM links l
          WHERE l.kind = 'spectrum' OR l.spectrum_id IS NOT NULL"
    ))?;
    let rows: Vec<Row> = st
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut moved = 0;
    for (id, kind, stored, project, local) in &rows {
        let now = place(conn, kind, stored, local.as_deref())?;
        if let Some(p) = listed.iter().find(|p| p.path == now) {
            if project.is_none() {
                conn.execute(
                    "UPDATE links SET spectrum_id = ?2 WHERE id = ?1",
                    params![id, p.id],
                )?;
            }
            continue;
        }
        let Some(p) = listed.iter().find(|p| Some(&p.id) == project.as_ref()) else {
            continue;
        };
        if !p.path.is_dir() || same_place(&p.path, &now) {
            continue;
        }
        let new = store_path(conn, &p.path)?;
        // linked there already: this one keeps its place rather than being listed twice
        let twice: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM links a JOIN links b ON b.id <> a.id
                AND b.course_id IS a.course_id AND b.assessment_id IS a.assessment_id
                AND b.application_id IS a.application_id WHERE a.id = ?1 AND b.path = ?2)",
            params![id, new],
            |r| r.get(0),
        )?;
        if twice {
            continue;
        }
        atomic(conn, || {
            point_at(conn, *id, &new)?;
            reindex(conn, *id)
        })?;
        moved += 1;
    }
    Ok(moved)
}

/// The assessment a link belongs to, when the link is its project.
pub(super) fn assessment_of_project(conn: &Connection, link: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT assessment_id FROM links WHERE id = ?1 AND assessment_id IS NOT NULL
                AND (kind = 'spectrum' OR spectrum_id IS NOT NULL)",
            [link],
            |r| r.get(0),
        )
        .optional()?)
}

/// After a link has gone: an assessment without any project keeps its references in Bagel.
pub(super) fn without_project(conn: &Connection, assessment: i64) -> Result<()> {
    let left = super::links(conn, Owner::Assessment(assessment))?;
    if !left.iter().any(Link::is_project) {
        library::leave_project(conn, assessment)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, links};

    #[test]
    fn a_link_goes_where_spectrum_says_its_project_is() {
        let c = db::open_in_memory().unwrap();
        c.execute_batch(
            "INSERT INTO courses (id, kind, code, name, credits) VALUES (1, 'project', 'P', 'Project', 0)",
        )
        .unwrap();
        let owner = Owner::Course(1);
        let dir = std::env::temp_dir().join(format!("bagel-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["old", "new", "copy"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let list = |at: &str| {
            [Project {
                id: "p1".into(),
                path: dir.join(at),
                name: "Report".into(),
                archived: false,
            }]
        };
        let id = links::add_link(&c, owner, "spectrum", &dir.join("old"), None).unwrap();
        let copy = links::add_link(&c, owner, "spectrum", &dir.join("copy"), None).unwrap();
        let at = |id| links::link(&c, id).unwrap();
        // chosen as a folder: it learns which project it is, then follows it
        assert_eq!(follow_projects(&c, &list("old")).unwrap(), 0);
        assert_eq!(at(id).spectrum_id.as_deref(), Some("p1"));
        assert_eq!(follow_projects(&c, &list("not there")).unwrap(), 0);
        assert_eq!(follow_projects(&c, &list("new")).unwrap(), 1);
        assert_eq!(at(id).path, dir.join("new"));
        assert_eq!(at(copy).path, dir.join("copy"));
        // pointed elsewhere by hand it stays there
        links::relink(&c, id, &dir.join("old")).unwrap();
        assert_eq!(follow_projects(&c, &list("new")).unwrap(), 0);
        assert_eq!(at(id).path, dir.join("old"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
