use crate::api::AppState;
use crate::db;
use crate::models::{Episode, Progress};
use crate::next_up::resolve_next_up;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct NextUpJson {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub display_season: i64,
    pub display_episode: i64,
    pub title: String,
    pub position_seconds: f64,
}

#[derive(Serialize)]
pub struct ShowSummary {
    pub id: i64,
    pub name: String,
    pub poster_path: Option<String>,
    pub next_up: Option<NextUpJson>,
}

#[derive(Serialize)]
pub struct EpisodeJson {
    pub id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub display_season: i64,
    pub display_episode: i64,
    pub title: String,
    pub overview: Option<String>,
    pub still_path: Option<String>,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
    pub watched: bool,
    pub position_seconds: f64,
}

#[derive(Serialize)]
pub struct SeasonJson {
    pub season_number: i64,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
}

#[derive(Serialize)]
pub struct ShowDetail {
    pub id: i64,
    pub name: String,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub seasons: Vec<SeasonJson>,
    pub episodes: Vec<EpisodeJson>,
}

fn progress_map(conn: &rusqlite::Connection, episodes: &[Episode]) -> HashMap<i64, Progress> {
    episodes
        .iter()
        .filter_map(|e| {
            db::get_progress(conn, e.id)
                .ok()
                .flatten()
                .map(|p| (e.id, p))
        })
        .collect()
}

pub async fn list_shows(State(state): State<AppState>) -> Json<Vec<ShowSummary>> {
    let conn = state.db.lock().unwrap();
    let shows = db::list_shows(&conn).unwrap();
    let summaries = shows
        .into_iter()
        .map(|show| {
            let episodes = db::list_episodes(&conn, show.id).unwrap();
            let progress = progress_map(&conn, &episodes);
            let next_up = resolve_next_up(&episodes, &progress).map(|n| {
                let title = episodes
                    .iter()
                    .find(|e| e.id == n.episode_id)
                    .map(|e| e.title.clone())
                    .unwrap();
                NextUpJson {
                    episode_id: n.episode_id,
                    season: n.season,
                    episode: n.episode,
                    part: n.part,
                    display_season: n.display_season,
                    display_episode: n.display_episode,
                    title,
                    position_seconds: n.position_seconds,
                }
            });
            ShowSummary {
                id: show.id,
                name: show.name,
                poster_path: show.poster_path,
                next_up,
            }
        })
        .collect();
    Json(summaries)
}

pub async fn get_show(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<ShowDetail>, StatusCode> {
    let conn = state.db.lock().unwrap();
    let show = db::get_show(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let episodes = db::list_episodes(&conn, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let seasons = db::list_seasons(&conn, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let progress = progress_map(&conn, &episodes);
    let episode_json = episodes
        .into_iter()
        .map(|e| {
            let p = progress.get(&e.id);
            EpisodeJson {
                id: e.id,
                season: e.season,
                episode: e.episode,
                part: e.part,
                display_season: e.display_season,
                display_episode: e.display_episode,
                title: e.title,
                overview: e.overview,
                still_path: e.still_path,
                duration_seconds: e.duration_seconds,
                excluded: e.excluded,
                watched: p.map(|p| p.watched).unwrap_or(false),
                position_seconds: p.map(|p| p.position_seconds).unwrap_or(0.0),
            }
        })
        .collect();
    let season_json = seasons
        .into_iter()
        .map(|s| SeasonJson {
            season_number: s.season_number,
            name: s.name,
            overview: s.overview,
            poster_path: s.poster_path,
        })
        .collect();
    Ok(Json(ShowDetail {
        id: show.id,
        name: show.name,
        overview: show.overview,
        poster_path: show.poster_path,
        seasons: season_json,
        episodes: episode_json,
    }))
}

pub async fn reset_progress(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let conn = state.db.lock().unwrap();
    db::get_show(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    db::reset_show_progress(&conn, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    fn state_with_one_show_two_episodes() -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            1,
            2,
            1,
            "Cat's in the Bag",
            "/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v",
            Some(2600.0),
        )
        .unwrap();
        AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        }
    }

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/shows", get(list_shows))
            .route("/api/shows/:id", get(get_show))
            .route("/api/shows/:id/reset", post(reset_progress))
            .with_state(state)
    }

    #[tokio::test]
    async fn list_shows_includes_next_up() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .uri("/api/shows")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json[0]["name"], "Breaking Bad");
        assert_eq!(json[0]["next_up"]["episode"], 1);
        assert_eq!(json[0]["next_up"]["title"], "Pilot");
        assert_eq!(json[0]["next_up"]["part"], 1);
    }

    #[tokio::test]
    async fn get_show_returns_all_episodes() {
        let state = state_with_one_show_two_episodes();
        let show_id = db::list_shows(&state.db.lock().unwrap()).unwrap()[0].id;
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["episodes"].as_array().unwrap().len(), 2);
        assert_eq!(json["episodes"][0]["title"], "Pilot");
        assert_eq!(json["episodes"][0]["watched"], false);
        assert_eq!(json["episodes"][0]["part"], 1);
    }

    #[tokio::test]
    async fn get_show_includes_show_and_season_and_episode_metadata() {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        db::upsert_show_metadata(
            &conn,
            show_id,
            Some("Walt breaks bad."),
            Some("/poster.jpg"),
        )
        .unwrap();
        db::upsert_season(
            &conn,
            show_id,
            1,
            Some("Season 1"),
            Some("The cook begins."),
            Some("/s1.jpg"),
        )
        .unwrap();
        let ep_id = db::upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        db::set_episode_metadata(&conn, ep_id, Some("It begins."), Some("/still1.jpg")).unwrap();

        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        };
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(json["overview"], "Walt breaks bad.");
        assert_eq!(json["poster_path"], "/poster.jpg");
        assert_eq!(json["seasons"][0]["season_number"], 1);
        assert_eq!(json["seasons"][0]["overview"], "The cook begins.");
        assert_eq!(json["seasons"][0]["poster_path"], "/s1.jpg");
        assert_eq!(json["episodes"][0]["overview"], "It begins.");
        assert_eq!(json["episodes"][0]["still_path"], "/still1.jpg");
    }

    #[tokio::test]
    async fn list_shows_summary_includes_the_poster_path() {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        db::upsert_show_metadata(&conn, show_id, None, Some("/poster.jpg")).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        };
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri("/api/shows")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json[0]["poster_path"], "/poster.jpg");
    }

    #[tokio::test]
    async fn get_show_returns_404_for_unknown_id() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .uri("/api/shows/999")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn reset_progress_resets_all_episodes_for_the_show() {
        let state = state_with_one_show_two_episodes();
        let db = state.db.clone();
        let show_id = db::list_shows(&db.lock().unwrap()).unwrap()[0].id;
        let episodes = db::list_episodes(&db.lock().unwrap(), show_id).unwrap();
        {
            let conn = db.lock().unwrap();
            db::upsert_progress(&conn, episodes[0].id, 2700.0, true).unwrap();
            db::upsert_progress(&conn, episodes[1].id, 400.0, false).unwrap();
        }
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/shows/{show_id}/reset"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        for episode in &episodes {
            let progress = db::get_progress(&conn, episode.id).unwrap().unwrap();
            assert!(!progress.watched);
            assert_eq!(progress.position_seconds, 0.0);
        }
    }

    #[tokio::test]
    async fn reset_progress_returns_404_for_unknown_show() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/shows/999/reset")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn get_show_reports_part_for_a_crossover_episode() {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "NCIS", "/tv/NCIS").unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            20,
            10,
            1,
            "Crossover",
            "/tv/NCIS/part1.m4v",
            None,
        )
        .unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            20,
            10,
            2,
            "Crossover",
            "/tv/NCIS/part2.m4v",
            None,
        )
        .unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        };
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        let episodes = json["episodes"].as_array().unwrap();
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0]["part"], 1);
        assert_eq!(episodes[1]["part"], 2);
    }

    #[tokio::test]
    async fn get_show_reports_display_season_and_episode_for_a_crossover_part() {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "NCIS LA", "/tv/NCIS LA").unwrap();
        db::upsert_episode_with_display(
            &conn,
            show_id,
            3,
            21,
            2,
            2,
            21,
            "Pa Make Loa (Touch of Death) (I)",
            "/tv/NCIS LA/part2.m4v",
            None,
        )
        .unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        };
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        let episode = &json["episodes"][0];
        assert_eq!(episode["season"], 3);
        assert_eq!(episode["episode"], 21);
        assert_eq!(episode["display_season"], 2);
        assert_eq!(episode["display_episode"], 21);
    }
}
