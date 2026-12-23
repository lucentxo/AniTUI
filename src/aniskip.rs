//! Intro, outro and recap times from the community AniSkip database.

use crate::media::{client, limited_body};
use anyhow::{Context, Result};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub label: &'static str,
    pub start: f64,
    pub end: f64,
    /// Set after one automatic skip, so seeking back plays the segment.
    pub skipped: bool,
}

/// `duration` limits the answer to submissions timed against a file of about this length.
pub fn segments(mal_id: u64, episode: u32, duration: f64) -> Result<Vec<Segment>> {
    let url = format!(
        "https://api.aniskip.com/v2/skip-times/{mal_id}/{episode}?types[]=op&types[]=ed&types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength={duration:.3}"
    );
    let response = client()?.get(url).send().context("AniSkip request failed")?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(vec![]);
    }
    Ok(parse(&serde_json::from_slice(&limited_body(response, 256 * 1024)?)?, duration))
}

/// Keeps the first submission per kind: a second, overlapping one would skip real content.
fn parse(data: &Value, duration: f64) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for item in data["results"].as_array().into_iter().flatten() {
        let label = match item["skipType"].as_str() {
            Some("op" | "mixed-op") => "intro",
            Some("ed" | "mixed-ed") => "outro",
            Some("recap") => "recap",
            _ => continue,
        };
        let interval = &item["interval"];
        let (Some(start), Some(end)) = (interval["startTime"].as_f64(), interval["endTime"].as_f64()) else {
            continue;
        };
        let end = end.min(duration);
        if start >= 0.0 && end > start && !segments.iter().any(|segment| segment.label == label) {
            segments.push(Segment { label, start, end, skipped: false });
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_one_valid_segment_per_kind_inside_the_episode() {
        let item = |kind: &str, start: f64, end: f64| {
            json!({"skipType": kind, "interval": {"startTime": start, "endTime": end}})
        };
        let data = json!({"results": [
            item("op", 90.0, 90.0), item("op", 3.0, 93.0), item("mixed-op", 58.0, 148.0),
            item("ed", 1380.0, 1475.0), item("preview", 1.0, 2.0),
        ]});
        assert_eq!(parse(&data, 1470.0), vec![
            Segment { label: "intro", start: 3.0, end: 93.0, skipped: false },
            Segment { label: "outro", start: 1380.0, end: 1470.0, skipped: false },
        ]);
        assert!(parse(&json!({"found": false}), 1470.0).is_empty());
    }
}
