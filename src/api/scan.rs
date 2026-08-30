use crate::api::AppState;
use crate::artwork::{cache_images, fetch_bytes};
use crate::ffprobe::probe_duration;
use crate::scan::{scan_tv_root, MetadataProvider};
use axum::{extract::State, http::StatusCode, Json};
use serde::Serialize;

#[derive(Serialize)]
pub struct ScanReportJson {
    pub shows_scanned: usize,
    pub episodes_upserted: usize,
    pub episodes_removed: usize,
    pub images_cached: usize,
}

pub async fn trigger_scan(
    State(state): State<AppState>,
) -> Result<Json<ScanReportJson>, StatusCode> {
    let report = {
        let conn = state.db.lock().unwrap();
        let metadata = state
            .tmdb_client
            .as_deref()
            .map(|c| c as &dyn MetadataProvider);
        scan_tv_root(&conn, &state.tv_root, probe_duration, metadata)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        // DB lock released here, before the (potentially slow) image downloads.
    };

    let images_cached = cache_images(&state.image_cache_dir, &report.image_paths, fetch_bytes)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(ScanReportJson {
        shows_scanned: report.shows_scanned,
        episodes_upserted: report.episodes_upserted,
        episodes_removed: report.episodes_removed,
        images_cached,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::fs;
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn trigger_scan_returns_counts_for_discovered_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("Breaking Bad.S01.E01.m4v"), b"").unwrap();

        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: root.path().to_path_buf(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        };
        let app = Router::new()
            .route("/api/scan", post(trigger_scan))
            .with_state(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/scan")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["shows_scanned"], 1);
        assert_eq!(json["episodes_upserted"], 1);
    }
}
