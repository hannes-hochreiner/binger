use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEpisode {
    pub season: i64,
    pub episode: i64,
    pub title: String,
}

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[Ss](\d{2})[Ee](\d{2})\s*-\s*(.+)\.m4v$").unwrap())
}

pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode> {
    let caps = pattern().captures(filename)?;
    Some(ParsedEpisode {
        season: caps[1].parse().ok()?,
        episode: caps[2].parse().ok()?,
        title: caps[3].to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_filename() {
        let parsed = parse_episode_filename("S01E02 - Pilot.m4v").unwrap();
        assert_eq!(
            parsed,
            ParsedEpisode {
                season: 1,
                episode: 2,
                title: "Pilot".to_string()
            }
        );
    }

    #[test]
    fn parses_lowercase_prefix() {
        let parsed = parse_episode_filename("s01e02 - Pilot.m4v").unwrap();
        assert_eq!(parsed.season, 1);
        assert_eq!(parsed.episode, 2);
    }

    #[test]
    fn title_can_contain_dashes() {
        let parsed = parse_episode_filename("S02E10 - Face - Off.m4v").unwrap();
        assert_eq!(parsed.title, "Face - Off");
    }

    #[test]
    fn rejects_single_digit_season_or_episode() {
        assert!(parse_episode_filename("S1E2 - Pilot.m4v").is_none());
    }

    #[test]
    fn rejects_non_m4v_extension() {
        assert!(parse_episode_filename("S01E02 - Pilot.mp4").is_none());
    }

    #[test]
    fn rejects_files_without_season_episode_marker() {
        assert!(parse_episode_filename("readme.m4v").is_none());
    }
}
