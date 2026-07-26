use crate::api::AppState;
use crate::db;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

pub async fn stream_episode(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    request: axum::extract::Request,
) -> Result<Response, StatusCode> {
    let file_path = {
        let conn = state.db.lock().unwrap();
        db::get_episode(&conn, id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?
            .file_path
    };
    Ok(ServeFile::new(file_path)
        .oneshot(request)
        .await
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/media/episodes/:id", get(stream_episode))
            .with_state(state)
    }

    fn state_with_episode_file(file_path: Option<&str>) -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        if let Some(fp) = file_path {
            let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
            db::upsert_episode(
                &conn,
                show_id,
                &crate::filename::ParsedEpisode {
                    season: 1,
                    episode: 1,
                    title: "Pilot".to_string(),
                },
                fp,
                None,
            )
            .unwrap();
        }
        AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
        }
    }

    #[tokio::test]
    async fn missing_episode_returns_404() {
        let app = router(state_with_episode_file(None));
        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn range_request_returns_partial_content() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"0123456789").unwrap();
        let app = router(state_with_episode_file(Some(tmp.path().to_str().unwrap())));

        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .header("Range", "bytes=2-5")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"2345");
    }

    #[tokio::test]
    async fn no_range_header_returns_full_file() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"0123456789").unwrap();
        let app = router(state_with_episode_file(Some(tmp.path().to_str().unwrap())));

        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"0123456789");
    }
}
