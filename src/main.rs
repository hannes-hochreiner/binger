mod api;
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
use tower_http::services::ServeDir;

#[tokio::main]
async fn main() {
    let config = Config::from_env();

    let conn = Connection::open(&config.db_path).expect("failed to open database");
    db::migrate(&conn).expect("failed to run migrations");

    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        tv_root: config.tv_root.clone(),
        tmdb_client: config
            .tmdb_api_key
            .clone()
            .map(|key| Arc::new(tmdb::TmdbClient::new(key))),
    };

    let app = Router::new()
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
        .fallback_service(ServeDir::new("static"))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port))
        .await
        .expect("failed to bind port");
    println!("binger listening on port {}", config.port);
    axum::serve(listener, app).await.expect("server error");
}
