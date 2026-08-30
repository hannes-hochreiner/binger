use crate::db;
use crate::filename::parse_episode_filename;
use crate::tmdb::{SeasonDetails, SeriesDetails, TmdbClient};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Source of show/season/episode descriptions and artwork paths. Abstracted
/// so the scan can be tested without touching the network; production wires
/// in [`TmdbClient`].
pub trait MetadataProvider {
    fn series_details(&self, show_name: &str) -> Option<SeriesDetails>;
    fn season_details(&self, show_name: &str, season: i64) -> Option<SeasonDetails>;
}

impl MetadataProvider for TmdbClient {
    fn series_details(&self, show_name: &str) -> Option<SeriesDetails> {
        TmdbClient::series_details(self, show_name)
    }
    fn season_details(&self, show_name: &str, season: i64) -> Option<SeasonDetails> {
        TmdbClient::season_details(self, show_name, season)
    }
}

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
    /// TMDB-relative artwork paths (`/abc.jpg`) referenced by anything the
    /// scan wrote — poster covers and episode stills. The caller downloads
    /// any that aren't cached yet, *after* releasing the DB lock.
    pub image_paths: Vec<String>,
}

pub fn scan_tv_root(
    conn: &Connection,
    tv_root: &Path,
    probe_duration: impl Fn(&Path) -> Option<f64>,
    metadata: Option<&dyn MetadataProvider>,
) -> std::io::Result<ScanReport> {
    let mut report = ScanReport::default();
    let mut image_paths: HashSet<String> = HashSet::new();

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

        enrich_show(conn, show_id, &show_name, metadata, &mut image_paths);

        // One TMDB season fetch is shared by every episode file in that
        // season; `None` means "already tried and it didn't resolve".
        let mut season_cache: HashMap<(String, i64), Option<SeasonDetails>> = HashMap::new();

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
                    .expect("failed to look up existing episode title")
                    .filter(|t| !t.is_empty());

            // Fetch the season's details only when this slot still lacks a
            // title or a description — mirrors the existing title guard so
            // rescans don't re-hit TMDB.
            let needs_fetch = metadata.is_some()
                && (existing_title.is_none()
                    || db::episode_slot_needs_metadata(
                        conn,
                        show_id,
                        parsed.season,
                        parsed.episode,
                        parsed.part,
                    )
                    .expect("failed to check episode metadata state"));

            let episode_meta = if needs_fetch {
                let mp = metadata.expect("needs_fetch implies metadata is Some");
                season_cache
                    .entry((display_show_name.clone(), display_season))
                    .or_insert_with(|| mp.season_details(&display_show_name, display_season))
                    .as_ref()
                    .and_then(|sd| {
                        sd.episodes
                            .iter()
                            .find(|e| e.episode_number == display_episode)
                    })
            } else {
                None
            };

            let title = existing_title
                .or_else(|| episode_meta.and_then(|m| m.name.clone()))
                .unwrap_or_default();

            let episode_id = db::upsert_episode_with_display(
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

            if let Some(meta) = episode_meta {
                if let Some(still) = &meta.still_path {
                    image_paths.insert(still.clone());
                }
                db::set_episode_metadata(
                    conn,
                    episode_id,
                    meta.overview.as_deref(),
                    meta.still_path.as_deref(),
                )
                .expect("failed to store episode metadata");
            }

            kept_file_paths.push(file_path);
            report.episodes_upserted += 1;
        }

        report.episodes_removed += db::delete_episodes_not_in(conn, show_id, &kept_file_paths)
            .expect("failed to delete stale episodes");
    }

    report.image_paths = image_paths.into_iter().collect();
    Ok(report)
}

/// Fills in the show's own description/poster and its season list, once.
fn enrich_show(
    conn: &Connection,
    show_id: i64,
    show_name: &str,
    metadata: Option<&dyn MetadataProvider>,
    image_paths: &mut HashSet<String>,
) {
    let Some(mp) = metadata else { return };
    if !db::show_needs_metadata(conn, show_id).expect("failed to check show metadata state") {
        return;
    }
    let Some(details) = mp.series_details(show_name) else {
        return;
    };
    if let Some(poster) = &details.poster_path {
        image_paths.insert(poster.clone());
    }
    db::upsert_show_metadata(
        conn,
        show_id,
        details.overview.as_deref(),
        details.poster_path.as_deref(),
    )
    .expect("failed to store show metadata");
    for season in &details.seasons {
        if let Some(poster) = &season.poster_path {
            image_paths.insert(poster.clone());
        }
        db::upsert_season(
            conn,
            show_id,
            season.season_number,
            season.name.as_deref(),
            season.overview.as_deref(),
            season.poster_path.as_deref(),
        )
        .expect("failed to store season metadata");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{list_episodes, list_seasons, list_shows};
    use crate::tmdb::{EpisodeMeta, SeasonSummary};
    use std::cell::RefCell;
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

    /// In-memory [`MetadataProvider`] for scan tests: canned responses keyed
    /// by show name (series) and (show name, season) (season), plus a call
    /// log so tests can assert a rescan didn't re-hit it.
    #[derive(Default)]
    struct StubMetadata {
        series: HashMap<String, SeriesDetails>,
        seasons: HashMap<(String, i64), SeasonDetails>,
        calls: RefCell<Vec<String>>,
        panic_on_call: bool,
    }

    impl StubMetadata {
        fn with_season(show: &str, season: i64, episodes: Vec<EpisodeMeta>) -> Self {
            StubMetadata::default().season(show, season, episodes)
        }

        fn season(mut self, show: &str, season: i64, episodes: Vec<EpisodeMeta>) -> Self {
            self.series
                .entry(show.to_string())
                .or_insert_with(|| SeriesDetails {
                    overview: Some(format!("{show} overview")),
                    poster_path: Some(format!("/{show}-poster.jpg")),
                    seasons: Vec::new(),
                })
                .seasons
                .push(SeasonSummary {
                    season_number: season,
                    name: Some(format!("Season {season}")),
                    overview: Some(format!("{show} S{season} overview")),
                    poster_path: Some(format!("/{show}-s{season}.jpg")),
                });
            self.seasons.insert(
                (show.to_string(), season),
                SeasonDetails {
                    overview: Some(format!("{show} S{season} overview")),
                    poster_path: Some(format!("/{show}-s{season}.jpg")),
                    episodes,
                },
            );
            self
        }
    }

    impl MetadataProvider for StubMetadata {
        fn series_details(&self, show_name: &str) -> Option<SeriesDetails> {
            assert!(!self.panic_on_call, "series_details should not be called");
            self.calls.borrow_mut().push(format!("series:{show_name}"));
            self.series.get(show_name).cloned()
        }
        fn season_details(&self, show_name: &str, season: i64) -> Option<SeasonDetails> {
            assert!(!self.panic_on_call, "season_details should not be called");
            self.calls
                .borrow_mut()
                .push(format!("season:{show_name}:{season}"));
            self.seasons.get(&(show_name.to_string(), season)).cloned()
        }
    }

    fn ep(number: i64, name: &str) -> EpisodeMeta {
        EpisodeMeta {
            episode_number: number,
            name: Some(name.to_string()),
            overview: Some(format!("{name} synopsis")),
            still_path: Some(format!("/still-{number}.jpg")),
        }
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
        let report = scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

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
        scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();
        scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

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
        scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

        fs::remove_file(&ep2_path).unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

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
        scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

        fs::write(show_dir.join("Breaking Bad.S01.E02.m4v"), b"").unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

        assert_eq!(report.episodes_upserted, 2);
        let shows = list_shows(&conn).unwrap();
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 2);
    }

    #[test]
    fn fetches_title_and_description_and_still_for_a_newly_discovered_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        let meta = StubMetadata::with_season("Breaking Bad", 1, vec![ep(1, "Pilot")]);
        scan_tv_root(&conn, root.path(), stub_prober, Some(&meta)).unwrap();

        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes[0].title, "Pilot");
        assert_eq!(episodes[0].overview.as_deref(), Some("Pilot synopsis"));
        assert_eq!(episodes[0].still_path.as_deref(), Some("/still-1.jpg"));
    }

    #[test]
    fn scan_records_show_and_season_descriptions_and_covers() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        let meta = StubMetadata::with_season("Breaking Bad", 1, vec![ep(1, "Pilot")]);
        let report = scan_tv_root(&conn, root.path(), stub_prober, Some(&meta)).unwrap();

        let show = list_shows(&conn).unwrap().into_iter().next().unwrap();
        assert_eq!(show.overview.as_deref(), Some("Breaking Bad overview"));
        assert_eq!(
            show.poster_path.as_deref(),
            Some("/Breaking Bad-poster.jpg")
        );

        let seasons = list_seasons(&conn, show.id).unwrap();
        assert_eq!(seasons.len(), 1);
        assert_eq!(seasons[0].season_number, 1);
        assert_eq!(
            seasons[0].overview.as_deref(),
            Some("Breaking Bad S1 overview")
        );

        // Every referenced cover/still path is reported for caching.
        for path in [
            "/Breaking Bad-poster.jpg",
            "/Breaking Bad-s1.jpg",
            "/still-1.jpg",
        ] {
            assert!(
                report.image_paths.iter().any(|p| p == path),
                "expected {path} in {:?}",
                report.image_paths
            );
        }
    }

    #[test]
    fn does_not_refetch_metadata_for_an_already_enriched_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        let meta = StubMetadata::with_season("Breaking Bad", 1, vec![ep(1, "Pilot")]);
        scan_tv_root(&conn, root.path(), stub_prober, Some(&meta)).unwrap();

        let refuses = StubMetadata {
            panic_on_call: true,
            ..StubMetadata::default()
        };
        scan_tv_root(&conn, root.path(), stub_prober, Some(&refuses)).unwrap();

        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes[0].title, "Pilot");
        assert_eq!(episodes[0].overview.as_deref(), Some("Pilot synopsis"));
    }

    #[test]
    fn scan_without_a_metadata_provider_still_records_episodes_untitled() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].title, "");
        assert_eq!(episodes[0].overview, None);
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
        let meta = StubMetadata::with_season("NCIS LA", 3, vec![ep(21, "NCIS LA S3E21")]).season(
            "NCIS Hawai'i",
            2,
            vec![ep(21, "NCIS Hawai'i S2E21")],
        );
        scan_tv_root(&conn, root.path(), stub_prober, Some(&meta)).unwrap();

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
        let report = scan_tv_root(&conn, root.path(), stub_prober, None).unwrap();

        assert_eq!(report.episodes_upserted, 3);
        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 3);
        let mut parts: Vec<i64> = episodes.iter().map(|e| e.part).collect();
        parts.sort();
        assert_eq!(parts, vec![1, 2, 3]);
    }
}
