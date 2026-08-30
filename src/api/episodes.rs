use crate::api::AppState;
use crate::db;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct ExcludeBody {
    pub excluded: bool,
}

pub async fn set_excluded(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ExcludeBody>,
) -> StatusCode {
    let conn = state.db.lock().unwrap();
    match db::set_excluded(&conn, id, body.excluded) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[derive(Deserialize)]
pub struct WatchedBody {
    pub watched: bool,
}

pub async fn set_watched(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<WatchedBody>,
) -> StatusCode {
    let conn = state.db.lock().unwrap();
    match db::set_watched(&conn, id, body.watched) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[derive(Deserialize)]
pub struct ProgressBody {
    pub position_seconds: f64,
    #[serde(default)]
    pub ended: bool,
}

const WATCHED_THRESHOLD_SECONDS: f64 = 30.0;

pub async fn update_progress(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ProgressBody>,
) -> Result<StatusCode, StatusCode> {
    let conn = state.db.lock().unwrap();
    let episode = db::get_episode(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let watched = body.ended
        || episode
            .duration_seconds
            .map(|d| body.position_seconds >= d - WATCHED_THRESHOLD_SECONDS)
            .unwrap_or(false);
    db::upsert_progress(&conn, id, body.position_seconds, watched)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::Router;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    fn state_with_one_episode(duration_seconds: Option<f64>) -> (AppState, i64) {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = db::upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            duration_seconds,
        )
        .unwrap();
        (
            AppState {
                db: Arc::new(Mutex::new(conn)),
                tv_root: "/tv".into(),
                tmdb_client: None,
                image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
            },
            ep_id,
        )
    }

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/episodes/:id/exclude", post(set_excluded))
            .route("/api/episodes/:id/progress", post(update_progress))
            .with_state(state)
    }

    #[tokio::test]
    async fn set_excluded_persists_the_flag() {
        let (state, ep_id) = state_with_one_episode(None);
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/exclude"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"excluded": true}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(db::get_episode(&conn, ep_id).unwrap().unwrap().excluded);
    }

    #[tokio::test]
    async fn update_progress_marks_watched_near_the_end() {
        let (state, ep_id) = state_with_one_episode(Some(1800.0));
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/progress"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 1780.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        let progress = db::get_progress(&conn, ep_id).unwrap().unwrap();
        assert_eq!(progress.position_seconds, 1780.0);
        assert!(
            progress.watched,
            "1780s of a 1800s episode should count as watched"
        );
    }

    #[tokio::test]
    async fn update_progress_does_not_mark_watched_mid_episode() {
        let (state, ep_id) = state_with_one_episode(Some(1800.0));
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/progress"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 400.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(!db::get_progress(&conn, ep_id).unwrap().unwrap().watched);
    }

    #[tokio::test]
    async fn update_progress_marks_watched_when_ended_even_without_duration() {
        let (state, ep_id) = state_with_one_episode(None);
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/progress"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                r#"{"position_seconds": 5.0, "ended": true}"#,
            ))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(
            db::get_progress(&conn, ep_id).unwrap().unwrap().watched,
            "ended=true should mark watched even when duration_seconds is unknown"
        );
    }

    #[tokio::test]
    async fn update_progress_returns_404_for_unknown_episode() {
        let (state, _) = state_with_one_episode(None);
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/episodes/999/progress")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 10.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    fn watched_router(state: AppState) -> Router {
        Router::new()
            .route("/api/episodes/:id/watched", post(set_watched))
            .with_state(state)
    }

    #[tokio::test]
    async fn set_watched_persists_the_flag() {
        let (state, ep_id) = state_with_one_episode(None);
        let db = state.db.clone();
        let app = watched_router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/watched"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"watched": true}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(db::get_progress(&conn, ep_id).unwrap().unwrap().watched);
    }
}
