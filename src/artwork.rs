use std::io::Read as _;
use std::path::{Path, PathBuf};

const IMAGE_BASE_URL: &str = "https://image.tmdb.org/t/p/";
/// One size for every image: large enough for a poster grid, fine for a
/// 16:9 episode still. TMDB serves any size for any image path.
const IMAGE_SIZE: &str = "w500";

/// Full TMDB CDN URL for a stored relative path like `/abc.jpg`.
fn image_url(tmdb_path: &str) -> String {
    format!("{IMAGE_BASE_URL}{IMAGE_SIZE}{tmdb_path}")
}

/// Local cache location for a stored relative path like `/abc.jpg`.
fn cache_location(cache_dir: &Path, tmdb_path: &str) -> PathBuf {
    cache_dir.join(tmdb_path.trim_start_matches('/'))
}

/// Downloads every `tmdb_path` in `paths` that isn't cached yet into
/// `cache_dir`, via `fetch` (`ureq` in production, a stub in tests).
/// Idempotent: already-present files and failed fetches are skipped.
/// Returns the number of files written.
pub fn cache_images(
    cache_dir: &Path,
    paths: &[String],
    fetch: impl Fn(&str) -> Option<Vec<u8>>,
) -> std::io::Result<usize> {
    std::fs::create_dir_all(cache_dir)?;
    let mut written = 0;
    for tmdb_path in paths {
        let dest = cache_location(cache_dir, tmdb_path);
        if dest.exists() {
            continue;
        }
        let Some(bytes) = fetch(&image_url(tmdb_path)) else {
            continue;
        };
        std::fs::write(&dest, bytes)?;
        written += 1;
    }
    Ok(written)
}

/// Production fetcher: GET the URL and return its body bytes, or `None` on
/// any error (network, non-2xx, oversized read).
pub fn fetch_bytes(url: &str) -> Option<Vec<u8>> {
    let response = ureq::get(url).call().ok()?;
    let mut buf = Vec::new();
    response.into_reader().read_to_end(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use tempfile::tempdir;

    #[test]
    fn image_url_uses_the_tmdb_cdn_and_a_fixed_size() {
        assert_eq!(
            image_url("/poster.jpg"),
            "https://image.tmdb.org/t/p/w500/poster.jpg"
        );
    }

    #[test]
    fn writes_missing_images_and_reports_the_count() {
        let dir = tempdir().unwrap();
        let paths = vec!["/a.jpg".to_string(), "/b.jpg".to_string()];

        let written = cache_images(dir.path(), &paths, |_| Some(b"img".to_vec())).unwrap();

        assert_eq!(written, 2);
        assert_eq!(std::fs::read(dir.path().join("a.jpg")).unwrap(), b"img");
        assert_eq!(std::fs::read(dir.path().join("b.jpg")).unwrap(), b"img");
    }

    #[test]
    fn skips_images_that_are_already_cached() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("a.jpg"), b"old").unwrap();
        let paths = vec!["/a.jpg".to_string(), "/b.jpg".to_string()];

        let calls = RefCell::new(Vec::new());
        let written = cache_images(dir.path(), &paths, |url| {
            calls.borrow_mut().push(url.to_string());
            Some(b"new".to_vec())
        })
        .unwrap();

        assert_eq!(written, 1, "only the missing image is fetched");
        assert_eq!(std::fs::read(dir.path().join("a.jpg")).unwrap(), b"old");
        assert_eq!(calls.borrow().len(), 1);
        assert!(calls.borrow()[0].ends_with("/b.jpg"));
    }

    #[test]
    fn a_failed_fetch_is_skipped_without_erroring() {
        let dir = tempdir().unwrap();
        let paths = vec!["/a.jpg".to_string()];

        let written = cache_images(dir.path(), &paths, |_| None).unwrap();

        assert_eq!(written, 0);
        assert!(!dir.path().join("a.jpg").exists());
    }
}
