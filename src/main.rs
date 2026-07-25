mod api;
mod db;
mod ffprobe;
mod filename;
mod models;
mod next_up;
mod scan;

use axum::{routing::get, Router};

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("BINGER_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8097);

    let app = Router::new().route("/healthz", get(|| async { "ok" }));

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .expect("failed to bind port");
    println!("binger listening on port {port}");
    axum::serve(listener, app).await.expect("server error");
}
