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

/// TMDB leaves absent text as `""` and absent images as `null`; both mean
/// "nothing", so collapse them to `None`.
fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeriesDetails {
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub seasons: Vec<SeasonSummary>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeasonSummary {
    pub season_number: i64,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub poster_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SeasonDetails {
    pub overview: Option<String>,
    pub poster_path: Option<String>,
    pub episodes: Vec<EpisodeMeta>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeMeta {
    pub episode_number: i64,
    pub name: Option<String>,
    pub overview: Option<String>,
    pub still_path: Option<String>,
}

#[derive(Deserialize)]
struct SeriesDetailsResponse {
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    seasons: Vec<SeasonSummaryResponse>,
}

#[derive(Deserialize)]
struct SeasonSummaryResponse {
    season_number: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
}

#[derive(Deserialize)]
struct SeasonDetailsResponse {
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    episodes: Vec<EpisodeMetaResponse>,
}

#[derive(Deserialize)]
struct EpisodeMetaResponse {
    episode_number: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    still_path: Option<String>,
}

fn parse_search_response(body: &str) -> Option<i64> {
    let parsed: SearchResponse = serde_json::from_str(body).ok()?;
    parsed.results.into_iter().next().map(|r| r.id)
}

fn parse_series_details(body: &str) -> Option<SeriesDetails> {
    let parsed: SeriesDetailsResponse = serde_json::from_str(body).ok()?;
    Some(SeriesDetails {
        overview: non_empty(parsed.overview),
        poster_path: non_empty(parsed.poster_path),
        seasons: parsed
            .seasons
            .into_iter()
            .map(|s| SeasonSummary {
                season_number: s.season_number,
                name: non_empty(s.name),
                overview: non_empty(s.overview),
                poster_path: non_empty(s.poster_path),
            })
            .collect(),
    })
}

fn parse_season_details(body: &str) -> Option<SeasonDetails> {
    let parsed: SeasonDetailsResponse = serde_json::from_str(body).ok()?;
    Some(SeasonDetails {
        overview: non_empty(parsed.overview),
        poster_path: non_empty(parsed.poster_path),
        episodes: parsed
            .episodes
            .into_iter()
            .map(|e| EpisodeMeta {
                episode_number: e.episode_number,
                name: non_empty(e.name),
                overview: non_empty(e.overview),
                still_path: non_empty(e.still_path),
            })
            .collect(),
    })
}

impl TmdbClient {
    pub fn new(api_key: String) -> Self {
        Self {
            api_key,
            show_id_cache: Mutex::new(HashMap::new()),
        }
    }

    /// Resolves a show directory name to its TMDB series id (cached), then
    /// fetches the series-level description, poster, and the list of seasons
    /// (each with its own description and cover).
    pub fn series_details(&self, show_name: &str) -> Option<SeriesDetails> {
        let show_id = self.resolve_show_id(show_name)?;
        let body = ureq::get(&format!("{BASE_URL}/tv/{show_id}"))
            .query("api_key", &self.api_key)
            .call()
            .ok()?
            .into_string()
            .ok()?;
        parse_series_details(&body)
    }

    /// Fetches one season for an already-resolved series id: the season's
    /// description and cover, plus every episode's title, description, and
    /// still (thumbnail) in a single request.
    pub fn season_details(&self, show_name: &str, season: i64) -> Option<SeasonDetails> {
        let show_id = self.resolve_show_id(show_name)?;
        let body = ureq::get(&format!("{BASE_URL}/tv/{show_id}/season/{season}"))
            .query("api_key", &self.api_key)
            .call()
            .ok()?
            .into_string()
            .ok()?;
        parse_season_details(&body)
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
    fn parses_series_details_overview_poster_and_seasons() {
        let body = r#"{
            "id": 1622,
            "overview": "Supernatural follows two brothers.",
            "poster_path": "/show.jpg",
            "seasons": [
                {"season_number": 0, "name": "Specials", "overview": "", "poster_path": null},
                {"season_number": 1, "name": "Season 1", "overview": "The hunt begins.", "poster_path": "/s1.jpg"}
            ]
        }"#;
        let details = parse_series_details(body).unwrap();
        assert_eq!(
            details.overview.as_deref(),
            Some("Supernatural follows two brothers.")
        );
        assert_eq!(details.poster_path.as_deref(), Some("/show.jpg"));
        assert_eq!(details.seasons.len(), 2);
        assert_eq!(details.seasons[0].season_number, 0);
        assert_eq!(
            details.seasons[0].overview, None,
            "empty string becomes None"
        );
        assert_eq!(details.seasons[0].poster_path, None);
        assert_eq!(details.seasons[1].season_number, 1);
        assert_eq!(
            details.seasons[1].overview.as_deref(),
            Some("The hunt begins.")
        );
        assert_eq!(details.seasons[1].poster_path.as_deref(), Some("/s1.jpg"));
    }

    #[test]
    fn returns_none_for_malformed_series_details() {
        assert_eq!(parse_series_details("not json"), None);
    }

    #[test]
    fn parses_season_details_with_episode_overviews_and_stills() {
        let body = r#"{
            "_id": "abc",
            "season_number": 1,
            "overview": "Season one overview.",
            "poster_path": "/s1.jpg",
            "episodes": [
                {"episode_number": 1, "name": "Pilot", "overview": "It begins.", "still_path": "/e1.jpg"},
                {"episode_number": 2, "name": "Wendigo", "overview": "", "still_path": null}
            ]
        }"#;
        let details = parse_season_details(body).unwrap();
        assert_eq!(details.overview.as_deref(), Some("Season one overview."));
        assert_eq!(details.poster_path.as_deref(), Some("/s1.jpg"));
        assert_eq!(details.episodes.len(), 2);
        assert_eq!(details.episodes[0].episode_number, 1);
        assert_eq!(details.episodes[0].overview.as_deref(), Some("It begins."));
        assert_eq!(details.episodes[0].still_path.as_deref(), Some("/e1.jpg"));
        assert_eq!(details.episodes[1].overview, None);
        assert_eq!(details.episodes[1].still_path, None);
    }

    #[test]
    fn returns_none_for_malformed_season_details() {
        assert_eq!(parse_season_details("not json"), None);
    }
}
