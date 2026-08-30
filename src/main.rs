mod api;
mod artwork;
mod config;
mod db;
mod ffprobe;
mod filename;
mod models;
mod next_up;
mod scan;
mod tmdb;

use api::{episodes, media, scan as scan_api, shows, AppState};
use axum::{
    routing::{get, post},
    Router,
};
use config::Config;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use tower_http::services::{ServeDir, ServeFile};

/// Build the application router.
///
/// Unknown non-API paths fall through to `static/index.html` so that
/// client-side deep links such as `/shows/3/episodes/12` load the app instead
/// of returning a 404.
fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/shows", get(shows::list_shows))
        .route("/api/shows/:id", get(shows::get_show))
        .route("/api/shows/:id/reset", post(shows::reset_progress))
        .route("/api/scan", post(scan_api::trigger_scan))
        .route("/api/episodes/:id/exclude", post(episodes::set_excluded))
        .route("/api/episodes/:id/watched", post(episodes::set_watched))
        .route(
            "/api/episodes/:id/progress",
            post(episodes::update_progress),
        )
        .route("/media/episodes/:id", get(media::stream_episode))
        .nest_service("/artwork", ServeDir::new(state.image_cache_dir.clone()))
        .fallback_service(ServeDir::new("static").fallback(ServeFile::new("static/index.html")))
        .with_state(state)
}

#[tokio::main]
async fn main() {
    let config = Config::from_env();

    let conn = Connection::open(&config.db_path).expect("failed to open database");
    db::migrate(&conn).expect("failed to run migrations");

    std::fs::create_dir_all(&config.image_cache_dir).expect("failed to create image cache dir");

    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        tv_root: config.tv_root.clone(),
        tmdb_client: config
            .tmdb_api_key
            .clone()
            .map(|key| Arc::new(tmdb::TmdbClient::new(key))),
        image_cache_dir: config.image_cache_dir.clone(),
    };

    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port))
        .await
        .expect("failed to bind port");
    println!("binger listening on port {}", config.port);
    axum::serve(listener, app).await.expect("server error");
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use tower::ServiceExt;

    fn test_state() -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
            image_cache_dir: std::path::PathBuf::from("/tmp/binger-test-artwork"),
        }
    }

    async fn get(app: Router, uri: &str) -> (axum::http::StatusCode, String) {
        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn deep_link_serves_index_html() {
        let (status, body) = get(build_router(test_state()), "/shows/1/episodes/12").await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert!(body.contains("<title>binger</title>"), "body was: {body}");
    }

    #[tokio::test]
    async fn api_routes_still_return_json() {
        let (status, body) = get(build_router(test_state()), "/api/shows").await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert!(body.starts_with('['), "body was: {body}");
        assert!(body.contains("Breaking Bad"));
    }
}
