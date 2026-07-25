use crate::db;
use crate::filename::parse_episode_filename;
use rusqlite::Connection;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct ScanReport {
    pub shows_scanned: usize,
    pub episodes_upserted: usize,
    pub episodes_removed: usize,
}

pub fn scan_tv_root(
    conn: &Connection,
    tv_root: &Path,
    probe_duration: impl Fn(&Path) -> Option<f64>,
) -> std::io::Result<ScanReport> {
    let mut report = ScanReport::default();

    let mut show_dirs: Vec<_> = std::fs::read_dir(tv_root)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .collect();
    show_dirs.sort_by_key(|e| e.file_name());

    for show_dir in show_dirs {
        let show_path = show_dir.path();
        let show_name = show_dir.file_name().to_string_lossy().to_string();
        let show_id = db::upsert_show(conn, &show_name, &show_path.to_string_lossy())
            .expect("failed to upsert show");
        report.shows_scanned += 1;

        let mut kept_file_paths = Vec::new();
        let mut episode_files: Vec<_> = std::fs::read_dir(&show_path)?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .collect();
        episode_files.sort_by_key(|e| e.file_name());

        for episode_file in episode_files {
            let file_name = episode_file.file_name().to_string_lossy().to_string();
            let Some(parsed) = parse_episode_filename(&file_name) else {
                continue;
            };
            let file_path = episode_file.path().to_string_lossy().to_string();
            let duration = probe_duration(&episode_file.path());
            db::upsert_episode(conn, show_id, &parsed, &file_path, duration)
                .expect("failed to upsert episode");
            kept_file_paths.push(file_path);
            report.episodes_upserted += 1;
        }

        report.episodes_removed += db::delete_episodes_not_in(conn, show_id, &kept_file_paths)
            .expect("failed to delete stale episodes");
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{list_episodes, list_shows};
    use std::fs;
    use tempfile::tempdir;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        conn
    }

    fn stub_prober(_: &Path) -> Option<f64> {
        Some(42.0)
    }

    #[test]
    fn scan_discovers_shows_and_episodes() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();
        fs::write(show_dir.join("S01E02 - Cat's in the Bag.m4v"), b"").unwrap();
        fs::write(show_dir.join("notes.txt"), b"").unwrap();

        let conn = conn();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.shows_scanned, 1);
        assert_eq!(report.episodes_upserted, 2);
        assert_eq!(report.episodes_removed, 0);

        let shows = list_shows(&conn).unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(shows[0].name, "Breaking Bad");

        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].duration_seconds, Some(42.0));
    }

    #[test]
    fn rescanning_is_idempotent() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        let shows = list_shows(&conn).unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 1);
    }

    #[test]
    fn removes_episodes_whose_files_disappeared() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        let ep2_path = show_dir.join("S01E02 - Cat's in the Bag.m4v");
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();
        fs::write(&ep2_path, b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        fs::remove_file(&ep2_path).unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.episodes_removed, 1);
        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].episode, 1);
    }

    #[test]
    fn picks_up_newly_added_episode_files() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        fs::write(show_dir.join("S01E02 - Cat's in the Bag.m4v"), b"").unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.episodes_upserted, 2);
        let shows = list_shows(&conn).unwrap();
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 2);
    }
}
