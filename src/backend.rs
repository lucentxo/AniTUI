use anyhow::{bail, ensure, Context, Result};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub struct Show {
    pub id: String,
    pub title: String,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Episode {
    pub number: String,
}

#[derive(Clone, Debug)]
pub struct Stream {
    pub url: String,
    pub referer: String,
    pub origin: Option<String>,
    pub hls: bool,
    pub subtitles: Option<String>,
    pub audio: Option<String>,
    pub mal_id: Option<u64>,
}

const SCRIPT: &str = include_str!("../ani-cli");

fn invoke(arguments: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("sh")
        .args(["-c", SCRIPT, "ani-cli", "--backend"])
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .context("Could not start the bundled provider backend; sh and curl must be installed")?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim();
        if error.is_empty() {
            bail!("Provider backend exited with {}", output.status);
        }
        bail!("{error}");
    }
    Ok(output.stdout)
}

fn fields<'a>(bytes: &'a [u8], operation: &str) -> Result<Vec<&'a str>> {
    ensure!(bytes.last() == Some(&0), "Truncated provider response");
    let text = std::str::from_utf8(&bytes[..bytes.len() - 1])
        .context("Provider response is not UTF-8")?;
    let mut fields = text.split('\0');
    ensure!(fields.next() == Some("ANITUI1"), "Invalid provider protocol");
    ensure!(fields.next() == Some(operation), "Unexpected provider operation");
    Ok(fields.collect())
}

fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && !id.contains("..")
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')),
        "Invalid show ID"
    );
    Ok(())
}

fn validate_episode(episode: &str) -> Result<()> {
    let mut parts = episode.split('.');
    let valid_part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    ensure!(
        parts.next().is_some_and(valid_part)
            && parts.next().is_none_or(valid_part)
            && parts.next().is_none(),
        "Invalid episode number"
    );
    Ok(())
}

fn web_url(value: &str) -> Result<String> {
    let url = reqwest::Url::parse(value).context("Invalid stream URL from provider")?;
    ensure!(
        matches!(url.scheme(), "https" | "http")
            && url.host_str().is_some()
            && !value.chars().any(char::is_control),
        "Provider returned a non-HTTP stream URL"
    );
    Ok(value.to_owned())
}

pub fn search(query: &str) -> Result<Vec<Show>> {
    let query = query.trim();
    ensure!(!query.is_empty(), "Enter an anime title to search");
    ensure!(!query.contains('\0'), "Search contains an invalid NUL character");
    let output = invoke(&["search", query])?;
    let fields = fields(&output, "search")?;
    ensure!(fields.len() % 2 == 0, "Incomplete provider search result");
    fields.chunks_exact(2).map(|row| {
        validate_id(row[0])?;
        ensure!(!row[1].is_empty(), "Provider returned an empty title");
        let mut id_parts = row[0].split(':');
        let anilist_id = id_parts.next().and_then(|s| s.parse::<u64>().ok()).filter(|&n| n > 0);
        let _miruro_id = id_parts.next();
        let mal_id = id_parts.next().and_then(|s| s.parse::<u64>().ok()).filter(|&n| n > 0);
        Ok(Show {
            id: row[0].to_owned(),
            title: row[1].chars().map(|c| if c.is_control() { ' ' } else { c }).collect(),
            anilist_id,
            mal_id,
        })
    }).collect()
}

pub fn episodes(id: &str) -> Result<Vec<Episode>> {
    validate_id(id)?;
    let output = invoke(&["episodes", id])?;
    fields(&output, "episodes")?.into_iter().map(|number| {
        validate_episode(number)?;
        Ok(Episode { number: number.to_owned() })
    }).collect()
}

pub fn resolve(id: &str, episode: &str, dub: bool) -> Result<Stream> {
    validate_id(id)?;
    validate_episode(episode)?;
    let output = invoke(&["resolve", id, episode, if dub { "dub" } else { "sub" }])?;
    let values = fields(&output, "resolve")?;
    ensure!(values.len() == 5 || values.len() == 7, "Incomplete stream response from provider");
    let optional_url = |value: &str| -> Result<Option<String>> {
        if value.is_empty() { Ok(None) } else { web_url(value).map(Some) }
    };
    let mal_id = if values[4].is_empty() {
        None
    } else {
        let id = values[4].parse::<u64>().context("Invalid MyAnimeList ID from provider")?;
        ensure!(id > 0, "Invalid MyAnimeList ID from provider");
        Some(id)
    };
    let origin = match values.get(5).copied() {
        Some(val) => optional_url(val)?,
        None => None,
    };
    let hls = values.get(6).is_some_and(|val| *val == "1");
    Ok(Stream {
        url: web_url(values[0])?,
        referer: optional_url(values[1])?.unwrap_or_default(),
        origin,
        hls,
        subtitles: optional_url(values[2])?,
        audio: optional_url(values[3])?,
        mal_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_preserves_fields_and_rejects_truncation() {
        let response = b"ANITUI1\0resolve\0https://video.test/a.m3u8?x=1&y=2\0https://embed.test/\0\0https://video.test/audio.m3u8\042\0https://embed.test\01\0";
        let decoded = fields(response, "resolve").unwrap();
        assert_eq!(decoded.len(), 7);
        assert_eq!(decoded[2], "");
        assert_eq!(decoded[4], "42");
        assert_eq!(decoded[5], "https://embed.test");
        assert_eq!(decoded[6], "1");
        assert!(fields(&response[..response.len() - 1], "resolve").is_err());
        assert!(fields(response, "search").is_err());
        assert!(validate_id("show-123;touch /tmp/injected").is_err());
        assert!(validate_id("154587:frieren:52991").is_ok());
        assert!(validate_id("../bad").is_err());
        assert!(validate_episode("1.5").is_ok());
        assert!(validate_episode("1.*").is_err());
    }

    #[test]
    fn machine_mode_rejects_input_without_player_or_menu() {
        let output = Command::new("sh")
            .args(["-c", SCRIPT, "ani-cli", "--backend", "episodes", "../bad"])
            .env("ANI_CLI_PLAYER", "anitui-nonexistent-player")
            .env("ANI_CLI_MENU", "anitui-nonexistent-menu")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_eq!(String::from_utf8(output.stderr).unwrap().trim(), "Invalid show ID");
    }
}
