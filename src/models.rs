#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub id: i64,
    pub name: String,
    pub dir_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub id: i64,
    pub show_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub display_season: i64,
    pub display_episode: i64,
    pub title: String,
    pub file_path: String,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub episode_id: i64,
    pub position_seconds: f64,
    pub watched: bool,
}
