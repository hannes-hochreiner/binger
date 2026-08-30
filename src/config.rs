use std::path::{Path, PathBuf};

pub struct Config {
    pub tv_root: PathBuf,
    pub db_path: String,
    pub port: u16,
    pub tmdb_api_key: Option<String>,
    /// Where TMDB artwork (posters, stills) is cached on disk and served
    /// from. Defaults to an `images/` dir alongside the SQLite file so it
    /// lands under systemd's `StateDirectory`.
    pub image_cache_dir: PathBuf,
}

/// `images/` next to the database file, unless overridden.
fn default_image_cache_dir(db_path: &str) -> PathBuf {
    Path::new(db_path)
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("images")
}

impl Config {
    pub fn from_env() -> Self {
        let db_path = std::env::var("BINGER_DB_PATH").expect("BINGER_DB_PATH must be set");
        let image_cache_dir = std::env::var("BINGER_IMAGE_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| default_image_cache_dir(&db_path));
        Config {
            tv_root: PathBuf::from(
                std::env::var("BINGER_TV_ROOT").expect("BINGER_TV_ROOT must be set"),
            ),
            db_path,
            port: std::env::var("BINGER_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(8097),
            tmdb_api_key: std::env::var("BINGER_TMDB_API_KEY").ok(),
            image_cache_dir,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_cache_dir_defaults_to_images_beside_the_database() {
        assert_eq!(
            default_image_cache_dir("/var/lib/binger/binger.db"),
            PathBuf::from("/var/lib/binger/images")
        );
    }

    #[test]
    fn image_cache_dir_default_handles_a_bare_filename() {
        assert_eq!(
            default_image_cache_dir("binger.db"),
            PathBuf::from("images")
        );
    }
}
