use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[derive(Clone, Debug, Default)]
pub struct Playback {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub connected: bool,
    pub ended: bool,
}

pub struct Player {
    socket: Option<UnixStream>,
    directory: TempDir,
    child: Option<Child>,
    incoming: Vec<u8>,
    outgoing: VecDeque<Vec<u8>>,
    sent: usize,
    state: Playback,
    position_seen: bool,
    pause_seen: bool,
    request_id: u64,
}

pub fn launch(stream: &crate::miruro::Stream, title: &str) -> Result<Player> {
    let executable = iina_executable()?;
    let directory = tempfile::Builder::new().prefix("nyaaminal-").tempdir_in("/tmp")?;
    let socket_path = directory.path().join("mpv.sock");
    let mut command = Command::new(executable);
    command
        .arg("--no-stdin")
        .arg(format!("--mpv-input-ipc-server={}", socket_path.display()))
        .arg(format!("--mpv-force-media-title={title}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !stream.referer.is_empty() {
        command.arg(format!("--mpv-referrer={}", stream.referer));
    }
    if let Some(origin) = &stream.origin {
        command.arg(format!("--mpv-http-header-fields=Origin: {origin}"));
    }
    if stream.hls && stream.subtitles.is_none() {
        command.arg("--mpv-demuxer-lavf-format=hls");
    }
    if let Some(subtitles) = &stream.subtitles {
        command.arg(format!("--mpv-sub-files={}", escape_list_value(subtitles)));
    }
    if let Some(audio) = &stream.audio {
        command.arg(format!("--mpv-audio-files={}", escape_list_value(audio)));
    }
    command.arg(&stream.url);
    let child = command.spawn().context("Could not launch IINA")?;
    let mut player = Player {
        socket: None,
        directory,
        child: Some(child),
        incoming: Vec::new(),
        outgoing: VecDeque::new(),
        sent: 0,
        state: Playback::default(),
        position_seen: false,
        pause_seen: false,
        request_id: 100,
    };
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        match UnixStream::connect(&socket_path) {
            Ok(socket) => {
                socket.set_nonblocking(true)?;
                player.socket = Some(socket);
                break;
            }
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {}
            Err(error) => return Err(error).context("Could not connect to IINA telemetry"),
        }
        if let Some(status) = player.child.as_mut().context("Missing IINA process")?.try_wait()? {
            bail!("IINA exited before opening telemetry ({status})");
        }
        if Instant::now() >= deadline {
            bail!("IINA did not open its private telemetry socket within 12 seconds");
        }
        thread::sleep(Duration::from_millis(50));
    }
    for (id, property) in [(1, "time-pos"), (2, "duration"), (3, "pause"), (4, "eof-reached")] {
        player.queue(json!({"command":["observe_property",id,property],"request_id":id}))?;
    }
    player.flush()?;
    Ok(player)
}

fn iina_executable() -> Result<PathBuf> {
    let mut candidates = vec![PathBuf::from("/Applications/IINA.app/Contents/MacOS/IINA")];
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join("Applications/IINA.app/Contents/MacOS/IINA"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            if let Ok(cli) = directory.join("iina").canonicalize() {
                if let Some(bundle) = cli.parent() {
                    candidates.push(bundle.join("IINA"));
                }
            }
            if let Ok(cli) = directory.join("iina-cli").canonicalize() {
                if let Some(bundle) = cli.parent() {
                    candidates.push(bundle.join("IINA"));
                }
            }
        }
    }
    candidates.into_iter().find(|path| path.is_file())
        .context("IINA was not found; install IINA in /Applications or ~/Applications")
}

fn escape_list_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace(':', "\\:").replace(',', "\\,")
}

impl Player {
    pub fn snapshot(&mut self) -> Result<Playback> {
        if let Some(child) = self.child.as_mut() {
            if child.try_wait()?.is_some() {
                self.state.ended = true;
                self.disconnect();
            }
        }
        self.flush()?;
        let mut buffer = [0u8; 8192];
        for _ in 0..32 {
            let Some(socket) = self.socket.as_mut() else { break; };
            match socket.read(&mut buffer) {
                Ok(0) => { self.disconnect(); break; }
                Ok(count) => {
                    self.incoming.extend_from_slice(&buffer[..count]);
                    if self.incoming.len() > 1024 * 1024 {
                        self.disconnect();
                        bail!("IINA telemetry exceeded the message size limit");
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => { self.disconnect(); return Err(error).context("IINA telemetry disconnected"); }
            }
        }
        let mut consumed = 0;
        let mut command_error = None;
        while let Some(end) = self.incoming[consumed..].iter().position(|byte| *byte == b'\n') {
            let end = consumed + end;
            let message: Value = serde_json::from_slice(&self.incoming[consumed..end])
                .context("IINA sent invalid telemetry JSON")?;
            consumed = end + 1;
            if let Some(error) = message["error"].as_str().filter(|error| *error != "success") {
                command_error = Some(error.to_owned());
            }
            apply_event(&mut self.state, &mut self.position_seen, &mut self.pause_seen, &message);
        }
        self.incoming.drain(..consumed);
        self.state.connected = self.socket.is_some() && self.position_seen && self.pause_seen;
        if let Some(error) = command_error {
            bail!("IINA command failed: {error}");
        }
        Ok(self.state.clone())
    }

    pub fn toggle_pause(&mut self) -> Result<()> {
        self.control(json!(["cycle", "pause"]))
    }

    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        if !seconds.is_finite() {
            bail!("Seek offset must be finite");
        }
        // Keyframe seeks: exact seeks on network HLS must decode forward from the prior keyframe.
        self.control(json!(["seek", seconds, "relative"]))
    }

    fn control(&mut self, command: Value) -> Result<()> {
        if self.socket.is_none() {
            bail!("IINA telemetry is not connected");
        }
        self.request_id += 1;
        self.queue(json!({"command": command, "request_id": self.request_id}))?;
        self.flush()
    }

    fn queue(&mut self, command: Value) -> Result<()> {
        if self.outgoing.len() >= 32 {
            bail!("IINA is not accepting control commands");
        }
        let mut bytes = serde_json::to_vec(&command)?;
        bytes.push(b'\n');
        self.outgoing.push_back(bytes);
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        let Some(socket) = self.socket.as_mut() else { return Ok(()); };
        for _ in 0..32 {
            let Some(command) = self.outgoing.front() else { break; };
            match socket.write(&command[self.sent..]) {
                Ok(0) => { self.disconnect(); bail!("IINA closed its control socket"); }
                Ok(count) => {
                    self.sent += count;
                    if self.sent == command.len() {
                        self.outgoing.pop_front();
                        self.sent = 0;
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => { self.disconnect(); return Err(error).context("IINA command could not be sent"); }
            }
        }
        Ok(())
    }

    fn disconnect(&mut self) {
        self.socket = None;
        self.state.connected = false;
        self.outgoing.clear();
        self.sent = 0;
    }
}

fn apply_event(state: &mut Playback, position_seen: &mut bool, pause_seen: &mut bool, message: &Value) {
    match message["event"].as_str() {
        Some("property-change") => match message["name"].as_str() {
            Some("time-pos") => {
                if let Some(position) = message["data"].as_f64().filter(|n| n.is_finite() && *n >= 0.0) {
                    state.position = position;
                    *position_seen = true;
                } else {
                    *position_seen = false;
                }
            }
            Some("duration") => {
                state.duration = message["data"].as_f64().filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(0.0);
            }
            Some("pause") => {
                if let Some(paused) = message["data"].as_bool() {
                    state.paused = paused;
                    *pause_seen = true;
                } else {
                    *pause_seen = false;
                }
            }
            Some("eof-reached") => {
                if let Some(ended) = message["data"].as_bool() { state.ended = ended; }
            }
            _ => {}
        },
        Some("start-file") => {
            state.ended = false;
            state.duration = 0.0;
            *position_seen = false;
        }
        Some("end-file" | "shutdown") => state.ended = true,
        _ => {}
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.socket.take();
        let _ = std::fs::remove_file(self.directory.path().join("mpv.sock"));
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_state_comes_only_from_mpv_events() {
        let mut state = Playback::default();
        let (mut position_seen, mut pause_seen) = (false, false);
        apply_event(&mut state, &mut position_seen, &mut pause_seen,
            &json!({"event":"property-change","name":"time-pos","data":42.25}));
        assert_eq!(state.position, 42.25);
        assert!(position_seen);
        assert!(!pause_seen);
        apply_event(&mut state, &mut position_seen, &mut pause_seen,
            &json!({"event":"property-change","name":"pause","data":true}));
        assert!(state.paused && pause_seen);
        apply_event(&mut state, &mut position_seen, &mut pause_seen,
            &json!({"event":"property-change","name":"time-pos"}));
        assert!(!position_seen);
        apply_event(&mut state, &mut position_seen, &mut pause_seen,
            &json!({"event":"end-file","reason":"eof"}));
        assert!(state.ended);
        assert_eq!(escape_list_value("https://host:443/a,b\\c"), "https\\://host\\:443/a\\,b\\\\c");
    }
}
