//! Discord Rich Presence over the desktop client's local IPC socket.

use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

/// Public application ID of a Discord app named "Nyaaminal"; Discord shows that name.
const CLIENT_ID: &str = "1585082931305775107";
/// How often to look for Discord while it is not running.
const RETRY: Duration = Duration::from_secs(15);
/// Discord accepts five updates per 20 seconds.
const SPACING: Duration = Duration::from_secs(4);

pub struct Activity {
    pub title: String,
    pub state: String,
    pub cover: Option<String>,
    /// Unix milliseconds of the episode's start and end; `None` while paused.
    pub span: Option<(i64, i64)>,
}

/// Starts the presence thread. Send `None` to clear; dropping the sender clears and ends it.
pub fn spawn() -> Sender<Option<Activity>> {
    let (tx, rx) = mpsc::channel::<Option<Activity>>();
    thread::spawn(move || {
        let mut socket: Option<UnixStream> = None;
        let mut current = None;
        let mut pending = false;
        loop {
            match rx.recv_timeout(RETRY) {
                Ok(activity) => {
                    current = rx.try_iter().last().unwrap_or(activity);
                    pending = true;
                }
                Err(RecvTimeoutError::Timeout) if pending => {}
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let Some(activity) = &current else {
                // Discord clears the presence when its connection closes.
                socket = None;
                pending = false;
                continue;
            };
            if socket.is_none() {
                socket = connect().ok();
            }
            if let Some(connection) = &mut socket {
                match update(connection, activity) {
                    Ok(()) => pending = false,
                    Err(_) => socket = None,
                }
                thread::sleep(SPACING);
            }
        }
    });
    tx
}

fn connect() -> Result<UnixStream> {
    let runtime = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .find_map(std::env::var_os)
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    // Flatpak and Snap keep the socket in their own subdirectory.
    let mut socket = ["", "app/com.discordapp.Discord", "snap.discord"]
        .iter()
        .flat_map(|directory| (0..10).map(move |index| format!("{directory}/discord-ipc-{index}")))
        .find_map(|name| UnixStream::connect(runtime.join(name.trim_start_matches('/'))).ok())
        .context("Discord is not running")?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.set_write_timeout(Some(Duration::from_secs(3)))?;
    exchange(&mut socket, 0, &json!({"v": 1, "client_id": CLIENT_ID}))?;
    Ok(socket)
}

fn update(socket: &mut UnixStream, activity: &Activity) -> Result<()> {
    let mut body = json!({
        "type": 3, // Watching
        "details": field(&activity.title),
        "state": field(&activity.state),
    });
    if let Some((start, end)) = activity.span {
        body["timestamps"] = json!({"start": start, "end": end});
    }
    if let Some(cover) = &activity.cover {
        body["assets"] = json!({"large_image": cover, "large_text": field(&activity.title)});
    }
    exchange(
        socket,
        1,
        &json!({"cmd": "SET_ACTIVITY", "nonce": "1", "args": {"pid": std::process::id(), "activity": body}}),
    )
}

/// Discord rejects text outside 2..=128 characters, such as the title "K".
fn field(text: &str) -> String {
    let mut text: String = text.chars().take(120).collect();
    if text.chars().count() < 2 {
        text.push('\u{200b}');
    }
    text
}

/// Sends one frame (little-endian opcode and length, then JSON) and checks its answer.
fn exchange(socket: &mut UnixStream, opcode: u32, body: &Value) -> Result<()> {
    let body = serde_json::to_vec(body)?;
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&opcode.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    socket.write_all(&frame)?;

    let mut header = [0u8; 8];
    socket.read_exact(&mut header)?;
    let [a, b, c, d, e, f, g, h] = header;
    let length = u32::from_le_bytes([e, f, g, h]) as usize;
    ensure!(length <= 64 * 1024, "Discord answer is too large");
    let mut answer = vec![0u8; length];
    socket.read_exact(&mut answer)?;
    let answer: Value = serde_json::from_slice(&answer)?;
    if u32::from_le_bytes([a, b, c, d]) != 1 || answer["evt"] == "ERROR" {
        bail!("Discord rejected the presence: {answer}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_a_framed_activity_and_reports_rejection() {
        let (mut ours, mut discord) = UnixStream::pair().unwrap();
        let server = thread::spawn(move || {
            let mut seen = Vec::new();
            for reply in [r#"{"evt":null}"#, r#"{"evt":"ERROR"}"#] {
                let mut header = [0u8; 8];
                discord.read_exact(&mut header).unwrap();
                let mut body = vec![0u8; u32::from_le_bytes(header[4..].try_into().unwrap()) as usize];
                discord.read_exact(&mut body).unwrap();
                seen.push((header[0], serde_json::from_slice::<Value>(&body).unwrap()));
                discord.write_all(&1u32.to_le_bytes()).unwrap();
                discord.write_all(&(reply.len() as u32).to_le_bytes()).unwrap();
                discord.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        let mut activity = Activity {
            title: "K".into(),
            state: "Episode 1".into(),
            cover: None,
            span: Some((1_000, 2_000)),
        };
        update(&mut ours, &activity).unwrap();
        activity.span = None;
        assert!(update(&mut ours, &activity).is_err());
        let seen = server.join().unwrap();
        let playing = &seen[0].1["args"]["activity"];
        assert_eq!(seen[0].0, 1);
        assert_eq!(playing["timestamps"], json!({"start": 1000, "end": 2000}));
        assert_eq!(playing["details"].as_str().unwrap().chars().count(), 2);
        assert!(seen[1].1["args"]["activity"].get("timestamps").is_none());
    }
}
