use anyhow::{bail, Context, Result};
use image::{DynamicImage, ImageReader, Limits};
use reqwest::blocking::{Client, Response};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct StreamingEpisode {
    pub number: u32,
    pub title: String,
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Metadata {
    pub title: String,
    pub native_title: Option<String>,
    pub synopsis: String,
    pub cover_url: Option<String>,
    pub episodes: Option<u32>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub season_year: Option<u32>,
    pub score: Option<u32>,
    pub genres: Vec<String>,
    pub studio: Option<String>,
    pub duration: Option<u32>,
    pub streaming_episodes: Vec<StreamingEpisode>,
}

#[derive(Clone, Debug)]
pub struct EpisodeSummary {
    pub number: u32,
    pub title: String,
    pub aired: Option<String>,
    pub score: Option<f64>,
    pub filler: bool,
    pub recap: bool,
}

#[derive(Clone, Debug)]
pub struct EpisodeMetadata {
    pub title: String,
    pub synopsis: String,
    pub aired: Option<String>,
    pub score: Option<f64>,
}

static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

fn client() -> Result<&'static Client> {
    if let Some(c) = HTTP_CLIENT.get() {
        return Ok(c);
    }
    let built = Client::builder()
        .user_agent("AniTUI/0.2 (AniList and Jikan metadata)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .pool_max_idle_per_host(6)
        .https_only(true)
        .build()?;
    let _ = HTTP_CLIENT.set(built);
    Ok(HTTP_CLIENT.get().expect("client initialized"))
}

fn limited_body(response: Response, limit: usize) -> Result<Vec<u8>> {
    let response = response.error_for_status()?;
    if response.content_length().is_some_and(|size| size > limit as u64) {
        bail!("Media response exceeds the size limit");
    }
    let mut bytes = Vec::new();
    response.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        bail!("Media response exceeds the size limit");
    }
    Ok(bytes)
}

pub fn lookup(anilist_id: Option<u64>, mal_id: Option<u64>, title: &str) -> Result<Metadata> {
    const FIELDS: &str = "title { english romaji native } synonyms description(asHtml:false) coverImage { large } episodes format status seasonYear averageScore genres duration studios(isMain:true) { nodes { name } } streamingEpisodes { title thumbnail }";
    let (query, variables, direct) = if let Some(id) = anilist_id {
        if id > i32::MAX as u64 {
            bail!("Invalid AniList identifier");
        }
        (
            format!("query($id:Int!) {{ Media(id:$id,type:ANIME) {{ {FIELDS} }} }}"),
            json!({"id": id}),
            true,
        )
    } else if let Some(id) = mal_id {
        if id > i32::MAX as u64 {
            bail!("Invalid MyAnimeList identifier");
        }
        (
            format!("query($id:Int!) {{ Media(idMal:$id,type:ANIME) {{ {FIELDS} }} }}"),
            json!({"id": id}),
            true,
        )
    } else {
        (
            format!("query($title:String!) {{ Page(perPage:10) {{ media(search:$title,type:ANIME) {{ {FIELDS} }} }} }}"),
            json!({"title": title}),
            false,
        )
    };
    let response = client()?
        .post("https://graphql.anilist.co")
        .json(&json!({"query": query, "variables": variables}))
        .send()
        .context("AniList request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 1024 * 1024)?)?;
    if data["errors"].as_array().is_some_and(|errors| !errors.is_empty()) {
        bail!("AniList could not retrieve metadata for this title");
    }
    let entry = if direct {
        &data["data"]["Media"]
    } else {
        let wanted = normalized_title(title);
        let candidates = data["data"]["Page"]["media"]
            .as_array()
            .context("AniList returned no matches")?;
        candidates
            .iter()
            .find(|entry| {
                ["english", "romaji", "native"]
                    .iter()
                    .filter_map(|key| entry["title"][key].as_str())
                    .chain(entry["synonyms"].as_array().into_iter().flatten().filter_map(Value::as_str))
                    .any(|candidate| !wanted.is_empty() && normalized_title(candidate) == wanted)
            })
            .or_else(|| candidates.first())
            .context("No confident AniList title match")?
    };
    if !entry.is_object() {
        bail!("AniList has no metadata for this show");
    }
    let name = ["english", "romaji", "native"]
        .iter()
        .filter_map(|key| entry["title"][key].as_str())
        .find(|name| !name.trim().is_empty())
        .context("AniList returned no title")?;
    let native_title = entry["title"]["romaji"]
        .as_str()
        .or_else(|| entry["title"]["native"].as_str())
        .map(|s| plain_text(s, 200))
        .filter(|s| !s.is_empty() && s != name);
    let genres = entry["genres"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|g| plain_text(g, 40))
                .filter(|g| !g.is_empty())
                .take(5)
                .collect()
        })
        .unwrap_or_default();
    let studio = entry["studios"]["nodes"]
        .as_array()
        .and_then(|nodes| nodes.first())
        .and_then(|node| node["name"].as_str())
        .map(|s| plain_text(s, 80))
        .filter(|s| !s.is_empty());
    let streaming_episodes = entry["streamingEpisodes"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .enumerate()
                .filter_map(|(idx, item)| parse_streaming_episode(item, idx as u32 + 1))
                .collect()
        })
        .unwrap_or_default();
    Ok(Metadata {
        title: plain_text(name, 300),
        native_title,
        synopsis: plain_text(entry["description"].as_str().unwrap_or(""), 12_000),
        cover_url: entry["coverImage"]["large"].as_str().map(str::to_owned),
        episodes: entry["episodes"].as_u64().and_then(|count| u32::try_from(count).ok()),
        format: entry["format"].as_str().map(|s| plain_text(s, 24)).filter(|s| !s.is_empty()),
        status: entry["status"].as_str().map(|s| plain_text(s, 32)).filter(|s| !s.is_empty()),
        season_year: entry["seasonYear"].as_u64().and_then(|y| u32::try_from(y).ok()),
        score: entry["averageScore"].as_u64().and_then(|s| u32::try_from(s).ok()),
        genres,
        studio,
        duration: entry["duration"].as_u64().and_then(|d| u32::try_from(d).ok()),
        streaming_episodes,
    })
}

fn parse_streaming_episode(item: &Value, fallback_num: u32) -> Option<StreamingEpisode> {
    let raw = item["title"].as_str()?;
    let clean = plain_text(raw, 200);
    if clean.is_empty() {
        return None;
    }
    let (number, title) = if let Some(rest) = clean.strip_prefix("Episode ") {
        let mut parts = rest.splitn(2, " - ");
        let num = parts
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(fallback_num);
        let title = parts
            .next()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(clean.as_str())
            .to_owned();
        (num, title)
    } else {
        (fallback_num, clean)
    };
    let thumbnail = item["thumbnail"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    Some(StreamingEpisode {
        number,
        title,
        thumbnail,
    })
}

pub fn episodes_batch(mal_id: u64) -> Result<Vec<EpisodeSummary>> {
    if mal_id == 0 || mal_id > i32::MAX as u64 {
        bail!("Invalid MyAnimeList identifier");
    }
    let response = client()?
        .get(format!("https://api.jikan.moe/v4/anime/{mal_id}/episodes?page=1"))
        .send()
        .context("Jikan episode list request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 2 * 1024 * 1024)?)?;
    let items = data["data"]
        .as_array()
        .context("Jikan returned no episode list")?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let number = item["mal_id"].as_u64().and_then(|n| u32::try_from(n).ok())?;
            let title = item["title"]
                .as_str()
                .map(|t| plain_text(t, 200))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| format!("Episode {number}"));
            let aired = item["aired"]
                .as_str()
                .map(|d| plain_text(d.split('T').next().unwrap_or(d), 40))
                .filter(|d| !d.is_empty());
            let score = item["score"].as_f64().filter(|s| s.is_finite() && *s > 0.0);
            Some(EpisodeSummary {
                number,
                title,
                aired,
                score,
                filler: item["filler"].as_bool().unwrap_or(false),
                recap: item["recap"].as_bool().unwrap_or(false),
            })
        })
        .collect())
}

pub fn episode_thumbnails(mal_id: u64) -> Result<HashMap<u32, String>> {
    if mal_id == 0 || mal_id > i32::MAX as u64 {
        bail!("Invalid MyAnimeList identifier");
    }
    let response = client()?
        .get(format!("https://api.jikan.moe/v4/anime/{mal_id}/videos/episodes"))
        .send()
        .context("Jikan episode thumbnails request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 2 * 1024 * 1024)?)?;
    let mut map = HashMap::new();
    if let Some(items) = data["data"].as_array() {
        for item in items {
            let Some(num) = item["mal_id"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            if let Some(url) = item["images"]["jpg"]["image_url"].as_str() {
                if url.starts_with("https://") {
                    map.insert(num, url.to_owned());
                }
            }
        }
    }
    Ok(map)
}

pub fn episode(mal_id: u64, number: &str) -> Result<EpisodeMetadata> {
    let number = number
        .parse::<u32>()
        .ok()
        .filter(|number| *number > 0)
        .context("Episode metadata unavailable for noninteger specials or unnumbered episodes")?;
    if mal_id == 0 || mal_id > i32::MAX as u64 {
        bail!("Invalid MyAnimeList identifier");
    }
    let response = client()?
        .get(format!("https://api.jikan.moe/v4/anime/{mal_id}/episodes/{number}"))
        .send()
        .context("Jikan episode request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 1024 * 1024)?)?;
    episode_metadata(&data["data"], number)
}

fn episode_metadata(entry: &Value, number: u32) -> Result<EpisodeMetadata> {
    if entry["mal_id"].as_u64() != Some(u64::from(number)) {
        bail!("Jikan has no matching metadata for this episode");
    }
    Ok(EpisodeMetadata {
        title: plain_text(entry["title"].as_str().unwrap_or(""), 300),
        synopsis: plain_text(entry["synopsis"].as_str().unwrap_or(""), 12_000),
        aired: entry["aired"]
            .as_str()
            .map(|date| plain_text(date.split('T').next().unwrap_or(date), 40))
            .filter(|date| !date.is_empty()),
        score: entry["score"].as_f64().filter(|s| s.is_finite() && *s > 0.0),
    })
}

fn normalized_title(title: &str) -> String {
    title
        .trim()
        .trim_end_matches(" (Dub)")
        .trim_end_matches(" (Sub)")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn plain_text(input: &str, limit: usize) -> String {
    let mut without_tags = String::with_capacity(input.len());
    let mut tag = false;
    for c in input.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                without_tags.push(' ');
            }
            _ if !tag => without_tags.push(c),
            _ => {}
        }
    }
    let decoded = html_escape::decode_html_entities(&without_tags);
    let mut chars = decoded.chars().peekable();
    let mut safe = String::new();
    let mut count = 0;
    while let Some(c) = chars.next() {
        if c == '\u{1b}' || c == '\u{9b}' || c == '\u{9d}' {
            let kind = if c == '\u{1b}' {
                chars.next()
            } else if c == '\u{9b}' {
                Some('[')
            } else {
                Some(']')
            };
            match kind {
                Some('[') => {
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | '^' | '_') => {
                    while let Some(next) = chars.next() {
                        if next == '\u{7}' || next == '\u{9c}' {
                            break;
                        }
                        if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if c.is_control() && !c.is_whitespace()
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            continue;
        }
        if c.is_whitespace() {
            if safe.is_empty() || safe.ends_with(' ') {
                continue;
            }
            safe.push(' ');
        } else {
            safe.push(c);
        }
        count += 1;
        if count >= limit {
            break;
        }
    }
    safe.trim().to_owned()
}

pub fn cover(url: &str) -> Result<DynamicImage> {
    let bytes = limited_body(
        client()?.get(url).send().context("Artwork download failed")?,
        8 * 1024 * 1024,
    )?;
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().context("Artwork could not be decoded safely")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_text_cannot_inject_terminal_commands() {
        assert_eq!(
            plain_text("<b>A &amp; B</b>\u{1b}[31m red\u{1b}[0m\u{1b}]52;c;secret\u{7}\u{202e}!", 100),
            "A & B red!"
        );
        assert_eq!(normalized_title("Steins;Gate (Dub)"), normalized_title("STEINS GATE"));
        assert_ne!(normalized_title("Naruto"), normalized_title("Naruto Shippuden"));
    }

    #[test]
    fn episode_metadata_matches_number_and_sanitizes_fields() {
        let entry = json!({
            "mal_id": 3, "title": "<b>Arrival</b>\u{1b}[31m",
            "synopsis": "A &amp; B", "aired": "2020-04-12T00:00:00+00:00", "score": 4.5
        });
        let metadata = episode_metadata(&entry, 3).unwrap();
        assert_eq!(metadata.title, "Arrival");
        assert_eq!(metadata.synopsis, "A & B");
        assert_eq!(metadata.aired.as_deref(), Some("2020-04-12"));
        assert_eq!(metadata.score, Some(4.5));
        assert!(episode_metadata(&entry, 4).is_err());
        assert!(episode_metadata(&Value::Null, 3).is_err());
        assert!(episode(1, "12.5").unwrap_err().to_string().contains("noninteger specials"));
    }
}
