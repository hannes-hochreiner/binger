use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEpisode {
    pub season: i64,
    pub episode: i64,
    pub part: i64,
}

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^(?:.*\.)?[Ss](\d{2})\.[Ee](\d{2})(?:\.part(\d+))?\.m4v$").unwrap()
    })
}

pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode> {
    let caps = pattern().captures(filename)?;
    let part = match caps.get(3) {
        Some(m) => m.as_str().parse().ok()?,
        None => 1,
    };
    Some(ParsedEpisode {
        season: caps[1].parse().ok()?,
        episode: caps[2].parse().ok()?,
        part,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dot_separated_filename_with_show_name_prefix() {
        let parsed = parse_episode_filename("NCIS.S20.E08.m4v").unwrap();
        assert_eq!(
            parsed,
            ParsedEpisode {
                season: 20,
                episode: 8,
                part: 1,
            }
        );
    }

    #[test]
    fn parses_show_name_with_spaces_and_apostrophe() {
        let parsed = parse_episode_filename("NCIS Hawai'i.S02.E10.m4v").unwrap();
        assert_eq!(parsed.season, 2);
        assert_eq!(parsed.episode, 10);
    }

    #[test]
    fn parses_lowercase_markers() {
        let parsed = parse_episode_filename("ncis.s20.e08.m4v").unwrap();
        assert_eq!(parsed.season, 20);
        assert_eq!(parsed.episode, 8);
    }

    #[test]
    fn parses_filename_with_part_suffix() {
        let parsed = parse_episode_filename("NCIS.S20.E10.part1.m4v").unwrap();
        assert_eq!(parsed.season, 20);
        assert_eq!(parsed.episode, 10);
        assert_eq!(parsed.part, 1);
    }

    #[test]
    fn parses_higher_part_numbers() {
        let parsed = parse_episode_filename("NCIS.S20.E10.part2.m4v").unwrap();
        assert_eq!(parsed.part, 2);
        let parsed = parse_episode_filename("NCIS.S20.E10.part3.m4v").unwrap();
        assert_eq!(parsed.part, 3);
    }

    #[test]
    fn defaults_part_to_one_when_no_part_suffix() {
        let parsed = parse_episode_filename("NCIS.S20.E08.m4v").unwrap();
        assert_eq!(parsed.part, 1);
    }

    #[test]
    fn rejects_single_digit_season_or_episode() {
        assert!(parse_episode_filename("NCIS.S2.E8.m4v").is_none());
    }

    #[test]
    fn rejects_non_m4v_extension() {
        assert!(parse_episode_filename("NCIS.S20.E08.mp4").is_none());
    }

    #[test]
    fn rejects_files_without_season_episode_marker() {
        assert!(parse_episode_filename("readme.m4v").is_none());
    }
}
