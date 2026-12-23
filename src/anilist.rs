//! AniList login and list progress.

use crate::media::client;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::io::Read;

/// Asks the user to approve Nyaaminal, then shows a token to copy. The client ID is public, not
/// a secret; its AniList app must keep the redirect URL `https://anilist.co/api/v2/oauth/pin`.
pub const LOGIN_URL: &str = "https://anilist.co/api/v2/oauth/authorize?client_id=61171&response_type=token";

fn graphql(token: &str, query: &str, variables: Value) -> Result<Value> {
    let response = client()?
        .post("https://graphql.anilist.co")
        .bearer_auth(token)
        .json(&json!({"query": query, "variables": variables}))
        .send()
        .context("AniList request failed")?;
    let status = response.status();
    // Not limited_body: AniList explains failures in the body of its 4xx answers.
    let mut body = Vec::new();
    response.take(1024 * 1024).read_to_end(&mut body)?;
    let mut data: Value = serde_json::from_slice(&body).with_context(|| format!("AniList answered {status}"))?;
    if let Some(message) = data["errors"][0]["message"].as_str() {
        if message.eq_ignore_ascii_case("invalid token") {
            bail!("AniList rejected the login token; press F7 to log in again");
        }
        bail!("AniList: {message}");
    }
    ensure!(status.is_success(), "AniList answered {status}");
    Ok(data["data"].take())
}

/// The account name the token belongs to.
pub fn viewer(token: &str) -> Result<String> {
    let data = graphql(token, "query { Viewer { name } }", json!({}))?;
    Ok(data["Viewer"]["name"].as_str().context("AniList returned no account")?.to_owned())
}

struct Entry {
    media_id: u64,
    total: Option<u32>,
    progress: u32,
    status: String,
}

fn entry(token: &str, anilist_id: Option<u64>, mal_id: Option<u64>) -> Result<Entry> {
    let (key, id) = match (anilist_id, mal_id) {
        (Some(id), _) => ("id", id),
        (None, Some(id)) => ("idMal", id),
        (None, None) => bail!("This show has no AniList ID"),
    };
    let query = format!(
        "query($id:Int!) {{ Media({key}:$id,type:ANIME) {{ id episodes mediaListEntry {{ progress status }} }} }}"
    );
    let data = graphql(token, &query, json!({"id": id}))?;
    let media = &data["Media"];
    let number = |value: &Value| value.as_u64().and_then(|n| u32::try_from(n).ok());
    Ok(Entry {
        media_id: media["id"].as_u64().context("AniList does not know this show")?,
        total: number(&media["episodes"]),
        progress: number(&media["mediaListEntry"]["progress"]).unwrap_or(0),
        status: media["mediaListEntry"]["status"].as_str().unwrap_or("").to_owned(),
    })
}

/// Episodes already watched according to the user's list.
pub fn progress(token: &str, anilist_id: Option<u64>, mal_id: Option<u64>) -> Result<u32> {
    let entry = entry(token, anilist_id, mal_id)?;
    // A rewatch counts from its own progress; a finished show has every episode watched.
    Ok(if entry.status == "COMPLETED" { entry.total.unwrap_or(entry.progress) } else { entry.progress })
}

/// Records `episode` as watched and returns the list's progress afterwards.
pub fn watched(token: &str, anilist_id: Option<u64>, mal_id: Option<u64>, episode: u32) -> Result<u32> {
    let entry = entry(token, anilist_id, mal_id)?;
    if let Some(total) = entry.total.filter(|&total| episode > total) {
        bail!("AniList lists only {total} episodes for this show");
    }
    let Some(status) = new_status(&entry, episode) else {
        return Ok(entry.progress);
    };
    let data = graphql(
        token,
        "mutation($id:Int!,$progress:Int!,$status:MediaListStatus!) { SaveMediaListEntry(mediaId:$id,progress:$progress,status:$status) { progress } }",
        json!({"id": entry.media_id, "progress": episode, "status": status}),
    )?;
    ensure!(
        data["SaveMediaListEntry"]["progress"].as_u64() == Some(u64::from(episode)),
        "AniList did not confirm the update"
    );
    Ok(episode)
}

/// `None` leaves the entry alone: progress never goes backwards and finished shows stay finished.
fn new_status(entry: &Entry, episode: u32) -> Option<&'static str> {
    if entry.status == "COMPLETED" || episode <= entry.progress {
        return None;
    }
    Some(match entry.status.as_str() {
        // ponytail: a finished rewatch stays REPEATING; completing it also means bumping the repeat count
        "REPEATING" => "REPEATING",
        _ if entry.total == Some(episode) => "COMPLETED",
        _ => "CURRENT",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_only_moves_forward_and_the_last_episode_completes() {
        let status = |status: &str, progress, total, episode| {
            new_status(&Entry { media_id: 1, total, progress, status: status.into() }, episode)
        };
        assert_eq!(status("", 0, Some(12), 1), Some("CURRENT"));
        assert_eq!(status("PLANNING", 0, None, 1), Some("CURRENT"));
        assert_eq!(status("CURRENT", 11, Some(12), 12), Some("COMPLETED"));
        assert_eq!(status("CURRENT", 5, Some(12), 5), None);
        assert_eq!(status("CURRENT", 5, Some(12), 2), None);
        assert_eq!(status("COMPLETED", 12, Some(12), 3), None);
        assert_eq!(status("REPEATING", 11, Some(12), 12), Some("REPEATING"));
    }
}
