use anyhow::{bail, Context, Result};
use image::{imageops::FilterType, DynamicImage, ImageReader, Limits};
use reqwest::blocking::{Client, Response};
use serde_json::{json, Value};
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
    pub synopsis: Option<String>,
    pub aired: Option<String>,
    pub score: Option<f64>,
    pub runtime: Option<u32>,
    pub thumbnail: Option<String>,
    pub filler: bool,
    pub recap: bool,
}

#[derive(Clone, Debug)]
pub struct EpisodeMetadata {
    pub title: String,
    pub synopsis: String,
    pub aired: Option<String>,
    pub score: Option<f64>,
    pub runtime: Option<u32>,
}

/// Decoded artwork plus its kitty-ready encoding, both prepared off the UI thread.
pub struct Art {
    pub image: DynamicImage,
    pub png_base64: String,
}

/// Artwork is never shown larger than a ~30-cell column, so 720 px is ample even on Retina.
const ART_MAX_PX: u32 = 720;
/// 20 episodes per page; 100 pages covers the longest-running shows.
const KITSU_MAX_PAGES: usize = 100;

static HTTP_CLIENT: OnceLock<Client> = OnceLock::new();

pub(crate) fn client() -> Result<&'static Client> {
    if let Some(c) = HTTP_CLIENT.get() {
        return Ok(c);
    }
    let built = Client::builder()
        .user_agent(concat!("Nyaaminal/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .pool_max_idle_per_host(6)
        .https_only(true)
        .build()?;
    let _ = HTTP_CLIENT.set(built);
    Ok(HTTP_CLIENT.get().expect("client initialized"))
}

pub(crate) fn limited_body(response: Response, limit: usize) -> Result<Vec<u8>> {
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

pub fn episode_guide(anilist_id: Option<u64>, mal_id: Option<u64>) -> Result<Vec<EpisodeSummary>> {
    if let Ok(list) = anizip_episodes(anilist_id, mal_id) {
        if !list.is_empty() {
            return Ok(list);
        }
    }
    if let Some(id) = anilist_id {
        if let Ok(list) = kitsu_episodes(id) {
            if !list.is_empty() {
                return Ok(list);
            }
        }
    }
    bail!("Episode details unavailable")
}

fn anizip_episodes(anilist_id: Option<u64>, mal_id: Option<u64>) -> Result<Vec<EpisodeSummary>> {
    let url = if let Some(id) = anilist_id.filter(|&id| id > 0) {
        format!("https://api.ani.zip/mappings?anilist_id={id}")
    } else if let Some(id) = mal_id.filter(|&id| id > 0) {
        format!("https://api.ani.zip/mappings?mal_id={id}")
    } else {
        bail!("No AniList or MyAnimeList ID for AniZip lookup");
    };
    let response = client()?.get(&url).send().context("AniZip request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 4 * 1024 * 1024)?)?;
    parse_anizip_payload(&data)
}

fn parse_anizip_payload(data: &Value) -> Result<Vec<EpisodeSummary>> {
    let episodes_obj = data["episodes"]
        .as_object()
        .context("AniZip returned no episodes map")?;
    let mut list = Vec::new();
    for (key, item) in episodes_obj {
        let Ok(number) = key.parse::<u32>() else {
            continue;
        };
        if number == 0 {
            continue;
        }
        let raw_title = item["title"]["en"]
            .as_str()
            .or_else(|| item["title"]["x-jat"].as_str())
            .or_else(|| item["title"]["ja"].as_str())
            .unwrap_or("");
        let title = plain_text(&raw_title.replace('`', "'"), 200);
        let title = if title.is_empty() {
            format!("Episode {number}")
        } else {
            title
        };
        let raw_syn = item["overview"]
            .as_str()
            .or_else(|| item["summary"].as_str())
            .unwrap_or("");
        let synopsis = Some(plain_text(&raw_syn.replace('`', "'"), 12_000))
            .filter(|s| !s.is_empty());
        let aired = item["airDate"]
            .as_str()
            .or_else(|| item["airdate"].as_str())
            .map(|d| plain_text(d.split('T').next().unwrap_or(d), 40))
            .filter(|d| !d.is_empty());
        let score = item["rating"]
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| item["rating"].as_f64())
            .filter(|s| s.is_finite() && *s > 0.0);
        let runtime = item["runtime"]
            .as_u64()
            .or_else(|| item["length"].as_u64())
            .and_then(|r| u32::try_from(r).ok())
            .filter(|&r| r > 0);
        let thumbnail = item["image"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .map(str::to_owned);
        list.push(EpisodeSummary {
            number,
            title,
            synopsis,
            aired,
            score,
            runtime,
            thumbnail,
            filler: false,
            recap: false,
        });
    }
    list.sort_by_key(|ep| ep.number);
    Ok(list)
}

fn kitsu_episodes(anilist_id: u64) -> Result<Vec<EpisodeSummary>> {
    let map_url = format!(
        "https://kitsu.io/api/edge/mappings?filter[externalSite]=anilist/anime&filter[externalId]={anilist_id}&include=item"
    );
    let response = client()?.get(&map_url).send().context("Kitsu mapping request failed")?;
    let data: Value = serde_json::from_slice(&limited_body(response, 1024 * 1024)?)?;
    let kitsu_id = data["data"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|item| item["relationships"]["item"]["data"]["id"].as_str())
        .context("Kitsu has no mapping for this show")?;

    let mut ep_url = format!(
        "https://kitsu.io/api/edge/anime/{kitsu_id}/episodes?page[limit]=20&sort=number"
    );
    let mut list = Vec::new();
    for _ in 0..KITSU_MAX_PAGES {
        let ep_resp = client()?.get(&ep_url).send().context("Kitsu episodes request failed")?;
        let ep_data: Value = serde_json::from_slice(&limited_body(ep_resp, 2 * 1024 * 1024)?)?;
        let items = ep_data["data"].as_array().context("Kitsu returned no episodes")?;
        list.extend(items.iter().filter_map(parse_kitsu_episode));
        match ep_data["links"]["next"].as_str() {
            Some(next) => ep_url = next.to_owned(),
            None => break,
        }
    }
    Ok(list)
}

fn parse_kitsu_episode(item: &Value) -> Option<EpisodeSummary> {
    let attr = &item["attributes"];
    let number = attr["number"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)?;
    let title = attr["canonicalTitle"]
        .as_str()
        .or_else(|| attr["titles"]["en_us"].as_str())
        .or_else(|| attr["titles"]["en"].as_str())
        .map(|t| plain_text(t, 200))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| format!("Episode {number}"));
    let synopsis = attr["synopsis"]
        .as_str()
        .or_else(|| attr["description"].as_str())
        .map(|s| plain_text(s, 12_000))
        .filter(|s| !s.is_empty());
    let aired = attr["airdate"]
        .as_str()
        .map(|d| plain_text(d, 40))
        .filter(|d| !d.is_empty());
    let runtime = attr["length"]
        .as_u64()
        .and_then(|r| u32::try_from(r).ok())
        .filter(|&r| r > 0);
    let thumbnail = attr["thumbnail"]["original"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    Some(EpisodeSummary {
        number,
        title,
        synopsis,
        aired,
        score: None,
        runtime,
        thumbnail,
        filler: false,
        recap: false,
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

pub(crate) fn plain_text(input: &str, limit: usize) -> String {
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

pub fn cover(url: &str) -> Result<Art> {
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
    let image = reader.decode().context("Artwork could not be decoded safely")?;
    let image = if image.width() > ART_MAX_PX || image.height() > ART_MAX_PX {
        image.resize(ART_MAX_PX, ART_MAX_PX, FilterType::Triangle)
    } else {
        image
    };
    let png_base64 = crate::kitty::png_base64(&image).context("Artwork could not be encoded")?;
    Ok(Art { image, png_base64 })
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
    fn anizip_payload_parses_and_sanitizes_episodes() {
        let payload = json!({
            "episodes": {
                "1": {
                    "title": { "en": "The Journey`s End" },
                    "overview": "<b>Arrival</b>\u{1b}[31m &amp; Departure",
                    "airDate": "2023-09-29T00:00:00Z",
                    "rating": "8.13",
                    "runtime": 26,
                    "image": "https://artworks.thetvdb.com/ep1.jpg"
                },
                "S1": { "title": { "en": "Special" } }
            }
        });
        let episodes = parse_anizip_payload(&payload).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].number, 1);
        assert_eq!(episodes[0].title, "The Journey's End");
        assert_eq!(episodes[0].synopsis.as_deref(), Some("Arrival & Departure"));
        assert_eq!(episodes[0].aired.as_deref(), Some("2023-09-29"));
        assert_eq!(episodes[0].score, Some(8.13));
        assert_eq!(episodes[0].runtime, Some(26));
        assert_eq!(episodes[0].thumbnail.as_deref(), Some("https://artworks.thetvdb.com/ep1.jpg"));
    }
}
