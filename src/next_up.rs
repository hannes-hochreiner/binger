use crate::models::{Episode, Progress};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct NextUp {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub display_season: i64,
    pub display_episode: i64,
    pub position_seconds: f64,
}

pub fn resolve_next_up(episodes: &[Episode], progress: &HashMap<i64, Progress>) -> Option<NextUp> {
    episodes
        .iter()
        .filter(|e| !e.excluded)
        .filter(|e| !progress.get(&e.id).map(|p| p.watched).unwrap_or(false))
        .min_by_key(|e| (e.season, e.episode, e.part))
        .map(|e| NextUp {
            episode_id: e.id,
            season: e.season,
            episode: e.episode,
            part: e.part,
            display_season: e.display_season,
            display_episode: e.display_episode,
            position_seconds: progress
                .get(&e.id)
                .map(|p| p.position_seconds)
                .unwrap_or(0.0),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(id: i64, season: i64, episode: i64, part: i64, excluded: bool) -> Episode {
        Episode {
            id,
            show_id: 1,
            season,
            episode,
            part,
            display_season: season,
            display_episode: episode,
            title: format!("S{season}E{episode}"),
            file_path: format!("/tv/S{season}E{episode}.m4v"),
            duration_seconds: Some(1800.0),
            excluded,
            overview: None,
            still_path: None,
        }
    }

    #[test]
    fn returns_first_episode_when_nothing_watched() {
        let episodes = vec![episode(1, 1, 1, 1, false), episode(2, 1, 2, 1, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 1);
        assert_eq!(next.position_seconds, 0.0);
    }

    #[test]
    fn skips_watched_episodes() {
        let episodes = vec![episode(1, 1, 1, 1, false), episode(2, 1, 2, 1, false)];
        let mut progress = HashMap::new();
        progress.insert(
            1,
            Progress {
                episode_id: 1,
                position_seconds: 1800.0,
                watched: true,
            },
        );

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
    }

    #[test]
    fn skips_excluded_episodes_even_if_unwatched() {
        let episodes = vec![episode(1, 1, 1, 1, true), episode(2, 1, 2, 1, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
    }

    #[test]
    fn returns_none_when_all_watched_or_excluded() {
        let episodes = vec![episode(1, 1, 1, 1, true), episode(2, 1, 2, 1, false)];
        let mut progress = HashMap::new();
        progress.insert(
            2,
            Progress {
                episode_id: 2,
                position_seconds: 1800.0,
                watched: true,
            },
        );

        assert!(resolve_next_up(&episodes, &progress).is_none());
    }

    #[test]
    fn carries_display_season_and_episode_through_from_the_episode() {
        let mut ep = episode(1, 3, 21, 1, false);
        ep.display_season = 2;
        ep.display_episode = 21;
        let progress = HashMap::new();

        let next = resolve_next_up(&[ep], &progress).unwrap();
        assert_eq!(next.display_season, 2);
        assert_eq!(next.display_episode, 21);
    }

    #[test]
    fn reports_saved_position_for_partially_watched_next_episode() {
        let episodes = vec![episode(1, 1, 1, 1, false)];
        let mut progress = HashMap::new();
        progress.insert(
            1,
            Progress {
                episode_id: 1,
                position_seconds: 754.0,
                watched: false,
            },
        );

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.position_seconds, 754.0);
    }

    #[test]
    fn orders_by_season_then_episode_not_insertion_order() {
        let episodes = vec![episode(1, 2, 1, 1, false), episode(2, 1, 5, 1, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(
            next.episode_id, 2,
            "season 1 episode 5 should come before season 2 episode 1"
        );
    }

    #[test]
    fn orders_parts_within_the_same_episode_by_part_number() {
        let episodes = vec![
            episode(1, 20, 10, 2, false),
            episode(2, 20, 10, 1, false),
            episode(3, 20, 10, 3, false),
        ];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(
            next.episode_id, 2,
            "part 1 must be selected before part 2 or 3"
        );
        assert_eq!(next.part, 1);
    }

    #[test]
    fn advances_to_the_next_part_once_the_earlier_part_is_watched() {
        let episodes = vec![episode(1, 20, 10, 1, false), episode(2, 20, 10, 2, false)];
        let mut progress = HashMap::new();
        progress.insert(
            1,
            Progress {
                episode_id: 1,
                position_seconds: 1800.0,
                watched: true,
            },
        );

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
        assert_eq!(next.part, 2);
    }
}
