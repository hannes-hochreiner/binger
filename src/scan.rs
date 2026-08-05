use crate::db;
use crate::filename::parse_episode_filename;
use rusqlite::Connection;
use std::path::Path;

/// Determines the show name/season/episode used for the TMDB lookup and for
/// display, by resolving `path` to its real target (a no-op for an ordinary
/// file) and parsing that resolved filename. Cross-show crossover parts are
/// symlinks into another show's directory (e.g. `NCIS LA.S03.E21.part2.m4v`
/// -> `../NCIS Hawai'i/NCIS Hawai'i.S02.E21.part2.m4v`), so this yields the
/// target's real season/episode/show rather than the link's local slot.
/// Falls back to the link's own parsed values if resolution or parsing
/// fails.
fn resolve_display_identity(
    path: &Path,
    fallback_show: &str,
    fallback_season: i64,
    fallback_episode: i64,
) -> (String, i64, i64) {
    let fallback = || (fallback_show.to_string(), fallback_season, fallback_episode);
    let Ok(canonical) = std::fs::canonicalize(path) else {
        return fallback();
    };
    let parsed = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(parse_episode_filename);
    let show_name = canonical
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    match (parsed, show_name) {
        (Some(p), Some(name)) => (name.to_string(), p.season, p.episode),
        _ => fallback(),
    }
}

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
    fetch_title: impl Fn(&str, i64, i64) -> Option<String>,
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
            let (display_show_name, display_season, display_episode) = resolve_display_identity(
                &episode_file.path(),
                &show_name,
                parsed.season,
                parsed.episode,
            );
            let existing_title =
                db::get_episode_title(conn, show_id, display_season, display_episode)
                    .expect("failed to look up existing episode title");
            let title = match existing_title {
                Some(title) if !title.is_empty() => title,
                _ => fetch_title(&display_show_name, display_season, display_episode)
                    .unwrap_or_default(),
            };
            db::upsert_episode_with_display(
                conn,
                show_id,
                parsed.season,
                parsed.episode,
                parsed.part,
                display_season,
                display_episode,
                &title,
                &file_path,
                duration,
            )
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

    fn stub_no_title(_: &str, _: i64, _: i64) -> Option<String> {
        None
    }

    #[test]
    fn scan_discovers_shows_and_episodes() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E02.m4v"), b"").unwrap();
        fs::write(show_dir.join("notes.txt"), b"").unwrap();

        let conn = conn();
        let report = scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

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
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();
        scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        let shows = list_shows(&conn).unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 1);
    }

    #[test]
    fn removes_episodes_whose_files_disappeared() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        let ep2_path = show_dir.join("Breaking Bad.S01.E02.m4v");
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();
        fs::write(&ep2_path, b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        fs::remove_file(&ep2_path).unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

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
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        fs::write(show_dir.join("Breaking Bad.S01.E02.m4v"), b"").unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        assert_eq!(report.episodes_upserted, 2);
        let shows = list_shows(&conn).unwrap();
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 2);
    }

    #[test]
    fn fetches_title_for_newly_discovered_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        let fetch_title = |show_name: &str, season: i64, episode: i64| {
            Some(format!("{show_name} S{season}E{episode}"))
        };
        scan_tv_root(&conn, root.path(), stub_prober, fetch_title).unwrap();

        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes[0].title, "Breaking Bad S1E1");
    }

    #[test]
    fn does_not_refetch_title_for_already_titled_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober, |_, _, _| {
            Some("Pilot".to_string())
        })
        .unwrap();

        let fetch_title_panics = |_: &str, _: i64, _: i64| -> Option<String> {
            panic!("fetch_title should not be called for an already-titled episode")
        };
        scan_tv_root(&conn, root.path(), stub_prober, fetch_title_panics).unwrap();

        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes[0].title, "Pilot");
    }

    #[cfg(unix)]
    #[test]
    fn resolves_title_and_display_identity_from_a_symlinked_crossover_part() {
        let root = tempdir().unwrap();

        let hawaii_dir = root.path().join("NCIS Hawai'i");
        fs::create_dir(&hawaii_dir).unwrap();
        let target = hawaii_dir.join("NCIS Hawai'i.S02.E21.part2.m4v");
        fs::write(&target, b"").unwrap();

        let la_dir = root.path().join("NCIS LA");
        fs::create_dir(&la_dir).unwrap();
        fs::write(la_dir.join("NCIS LA.S03.E21.part1.m4v"), b"").unwrap();
        std::os::unix::fs::symlink(&target, la_dir.join("NCIS LA.S03.E21.part2.m4v")).unwrap();

        let conn = conn();
        let fetch_title = |show_name: &str, season: i64, episode: i64| {
            Some(format!("{show_name} S{season}E{episode}"))
        };
        scan_tv_root(&conn, root.path(), stub_prober, fetch_title).unwrap();

        let shows = list_shows(&conn).unwrap();
        let la_show = shows.iter().find(|s| s.name == "NCIS LA").unwrap();
        let episodes = list_episodes(&conn, la_show.id).unwrap();

        let part1 = episodes.iter().find(|e| e.part == 1).unwrap();
        assert_eq!(part1.season, 3);
        assert_eq!(part1.episode, 21);
        assert_eq!(part1.display_season, 3);
        assert_eq!(part1.display_episode, 21);
        assert_eq!(part1.title, "NCIS LA S3E21");

        let part2 = episodes.iter().find(|e| e.part == 2).unwrap();
        assert_eq!(
            part2.season, 3,
            "sort/group slot stays the local show's numbering"
        );
        assert_eq!(part2.episode, 21);
        assert_eq!(
            part2.display_season, 2,
            "displayed season comes from the symlink target, not the link"
        );
        assert_eq!(part2.display_episode, 21);
        assert_eq!(part2.title, "NCIS Hawai'i S2E21");
    }

    #[test]
    fn scans_every_part_of_a_crossover_episode_as_a_distinct_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("NCIS");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part1.m4v"), b"").unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part2.m4v"), b"").unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part3.m4v"), b"").unwrap();

        let conn = conn();
        let report = scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        assert_eq!(report.episodes_upserted, 3);
        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 3);
        let mut parts: Vec<i64> = episodes.iter().map(|e| e.part).collect();
        parts.sort();
        assert_eq!(parts, vec![1, 2, 3]);
    }
}
