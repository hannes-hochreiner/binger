use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Mutex;

const BASE_URL: &str = "https://api.themoviedb.org/3";

pub struct TmdbClient {
    api_key: String,
    show_id_cache: Mutex<HashMap<String, Option<i64>>>,
}

#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    id: i64,
}

#[derive(Deserialize)]
struct EpisodeResponse {
    name: String,
}

fn parse_search_response(body: &str) -> Option<i64> {
    let parsed: SearchResponse = serde_json::from_str(body).ok()?;
    parsed.results.into_iter().next().map(|r| r.id)
}

fn parse_episode_response(body: &str) -> Option<String> {
    let parsed: EpisodeResponse = serde_json::from_str(body).ok()?;
    Some(parsed.name)
}

impl TmdbClient {
    pub fn new(api_key: String) -> Self {
        Self {
            api_key,
            show_id_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Looks up the episode title for a show directory name, season, and episode number.
    /// Resolves the show to a TMDB show id via a fuzzy name search (top result wins),
    /// caching the resolution so repeated lookups for the same show don't re-search.
    pub fn episode_title(&self, show_name: &str, season: i64, episode: i64) -> Option<String> {
        let show_id = self.resolve_show_id(show_name)?;
        self.fetch_episode_title(show_id, season, episode)
    }

    fn resolve_show_id(&self, show_name: &str) -> Option<i64> {
        if let Some(cached) = self.show_id_cache.lock().unwrap().get(show_name) {
            return *cached;
        }
        let id = self.search_show_id(show_name);
        self.show_id_cache
            .lock()
            .unwrap()
            .insert(show_name.to_string(), id);
        id
    }

    fn search_show_id(&self, show_name: &str) -> Option<i64> {
        let body = ureq::get(&format!("{BASE_URL}/search/tv"))
            .query("api_key", &self.api_key)
            .query("query", show_name)
            .call()
            .ok()?
            .into_string()
            .ok()?;
        parse_search_response(&body)
    }

    fn fetch_episode_title(&self, show_id: i64, season: i64, episode: i64) -> Option<String> {
        let body = ureq::get(&format!(
            "{BASE_URL}/tv/{show_id}/season/{season}/episode/{episode}"
        ))
        .query("api_key", &self.api_key)
        .call()
        .ok()?
        .into_string()
        .ok()?;
        parse_episode_response(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_first_search_result_id() {
        let body = r#"{"page":1,"results":[{"id":1622,"name":"Super Show"},{"id":999,"name":"Other"}],"total_results":2,"total_pages":1}"#;
        assert_eq!(parse_search_response(body), Some(1622));
    }

    #[test]
    fn returns_none_for_empty_search_results() {
        let body = r#"{"page":1,"results":[],"total_results":0,"total_pages":1}"#;
        assert_eq!(parse_search_response(body), None);
    }

    #[test]
    fn returns_none_for_malformed_search_response() {
        assert_eq!(parse_search_response("not json"), None);
    }

    #[test]
    fn parses_episode_title_from_response() {
        let body = r#"{"id":1,"name":"Pilot","season_number":1,"episode_number":1}"#;
        assert_eq!(parse_episode_response(body), Some("Pilot".to_string()));
    }

    #[test]
    fn returns_none_for_malformed_episode_response() {
        assert_eq!(parse_episode_response("not json"), None);
    }
}
