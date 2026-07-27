use std::path::PathBuf;

pub struct Config {
    pub tv_root: PathBuf,
    pub db_path: String,
    pub port: u16,
    pub tmdb_api_key: Option<String>,
}

impl Config {
    pub fn from_env() -> Self {
        Config {
            tv_root: PathBuf::from(
                std::env::var("BINGER_TV_ROOT").expect("BINGER_TV_ROOT must be set"),
            ),
            db_path: std::env::var("BINGER_DB_PATH").expect("BINGER_DB_PATH must be set"),
            port: std::env::var("BINGER_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(8097),
            tmdb_api_key: std::env::var("BINGER_TMDB_API_KEY").ok(),
        }
    }
}
