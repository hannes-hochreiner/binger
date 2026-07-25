use std::path::Path;
use std::process::Command;

pub fn parse_ffprobe_duration(output: &str) -> Option<f64> {
    output.trim().parse::<f64>().ok()
}

pub fn probe_duration(path: &Path) -> Option<f64> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ffprobe_duration(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_duration() {
        assert_eq!(parse_ffprobe_duration("2700.123456\n"), Some(2700.123456));
    }

    #[test]
    fn parses_duration_without_trailing_newline() {
        assert_eq!(parse_ffprobe_duration("42.0"), Some(42.0));
    }

    #[test]
    fn returns_none_for_non_numeric_output() {
        assert_eq!(parse_ffprobe_duration("N/A\n"), None);
    }

    #[test]
    fn returns_none_for_empty_output() {
        assert_eq!(parse_ffprobe_duration(""), None);
    }

    #[test]
    fn probe_duration_returns_none_for_nonexistent_file() {
        assert_eq!(
            probe_duration(Path::new("/nonexistent/path/does/not/exist.m4v")),
            None
        );
    }
}
