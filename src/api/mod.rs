pub mod episodes;
pub mod media;
pub mod scan;
pub mod shows;

use crate::tmdb::TmdbClient;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub tv_root: PathBuf,
    pub tmdb_client: Option<Arc<TmdbClient>>,
    pub image_cache_dir: PathBuf,
}
