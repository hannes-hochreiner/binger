use crate::models::Show;
use rusqlite::{params, Connection, OptionalExtension};

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            dir_path TEXT NOT NULL UNIQUE
        );",
    )
}

pub fn upsert_show(conn: &Connection, name: &str, dir_path: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO shows (name, dir_path) VALUES (?1, ?2)
         ON CONFLICT(dir_path) DO UPDATE SET name = excluded.name",
        params![name, dir_path],
    )?;
    conn.query_row(
        "SELECT id FROM shows WHERE dir_path = ?1",
        params![dir_path],
        |row| row.get(0),
    )
}

pub fn list_shows(conn: &Connection) -> rusqlite::Result<Vec<Show>> {
    let mut stmt = conn.prepare("SELECT id, name, dir_path FROM shows ORDER BY name")?;
    let rows = stmt.query_map([], |row| {
        Ok(Show {
            id: row.get(0)?,
            name: row.get(1)?,
            dir_path: row.get(2)?,
        })
    })?;
    rows.collect()
}

pub fn get_show(conn: &Connection, id: i64) -> rusqlite::Result<Option<Show>> {
    conn.query_row(
        "SELECT id, name, dir_path FROM shows WHERE id = ?1",
        params![id],
        |row| {
            Ok(Show {
                id: row.get(0)?,
                name: row.get(1)?,
                dir_path: row.get(2)?,
            })
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn upsert_show_is_idempotent_on_dir_path() {
        let conn = conn();
        let id1 = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let id2 = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        assert_eq!(id1, id2);
        assert_eq!(list_shows(&conn).unwrap().len(), 1);
    }

    #[test]
    fn upsert_show_updates_name_on_conflict() {
        let conn = conn();
        upsert_show(&conn, "Old Name", "/tv/show").unwrap();
        upsert_show(&conn, "New Name", "/tv/show").unwrap();
        assert_eq!(list_shows(&conn).unwrap()[0].name, "New Name");
    }

    #[test]
    fn get_show_returns_none_for_unknown_id() {
        let conn = conn();
        assert!(get_show(&conn, 999).unwrap().is_none());
    }

    #[test]
    fn get_show_returns_matching_show() {
        let conn = conn();
        let id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let show = get_show(&conn, id).unwrap().unwrap();
        assert_eq!(show.name, "Breaking Bad");
        assert_eq!(show.dir_path, "/tv/Breaking Bad");
    }
}
