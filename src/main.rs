mod backend;
mod kitty;
mod media;
mod player;
mod ui;

use anyhow::{bail, Context, Result};
use crossterm::{
    cursor::Show,
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, BeginSynchronizedUpdate, EndSynchronizedUpdate,
        EnterAlternateScreen, LeaveAlternateScreen,
    },
};
use image::DynamicImage;
use ratatui::{
    backend::CrosstermBackend,
    layout::{Position, Rect},
    widgets::ListState,
    Terminal,
};
use ratatui_image::{
    picker::{cap_parser::QueryStdioOptions, Picker, ProtocolType},
    protocol::StatefulProtocol,
};
use std::{
    collections::{HashMap, HashSet},
    io::{self, IsTerminal, Write},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tachyonfx::{fx, Effect, Interpolation};

#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Home,
    Results,
    Episodes,
    Playing,
}

#[derive(Clone, Copy)]
pub enum Retry {
    Search,
    Episodes,
    Metadata,
    Playback,
}

/// Scrolling waits this long on an episode before downloading its thumbnail.
const THUMB_DEBOUNCE: Duration = Duration::from_millis(150);
/// Thumbnails kept per show (~1–2 MB each with their kitty encoding).
const THUMB_CACHE_LIMIT: usize = 32;

enum Message {
    Search(u64, Result<Vec<backend::Show>>),
    Episodes(u64, Result<Vec<backend::Episode>>),
    EpisodeGuide(u64, Result<Vec<media::EpisodeSummary>>),
    EpisodeThumbnailImage(u64, u32, Result<media::Art>),
    Metadata(u64, Result<media::Metadata>),
    Cover(u64, Result<media::Art>),
    Launched(u64, Option<u64>),
    Playback(u64, Result<player::Playback>),
    LaunchError(u64, anyhow::Error),
    Input(io::Result<Event>),
}

#[derive(Clone, Copy, Default)]
pub struct UiHits {
    pub search_button: Rect,
    pub motion_pill: Rect,
    pub art_pill: Rect,
    pub retry_pill: Rect,
    pub dub_pill: Rect,
    pub results_area: Rect,
    pub episodes_area: Rect,
}

enum Control {
    Pause,
    Seek(f64),
    Stop,
}

pub struct App {
    pub screen: Screen,
    pub query: String,
    pub shows: Vec<backend::Show>,
    pub show_list: ListState,
    pub selected_show: Option<backend::Show>,
    pub episodes: Vec<backend::Episode>,
    pub episode_list: ListState,
    pub episode_summaries: HashMap<u32, media::EpisodeSummary>,
    pub episode_thumbs: HashMap<u32, StatefulProtocol>,
    thumb_inflight: HashSet<u32>,
    thumb_due: Option<Instant>,
    pub episode_guide_loading: bool,
    pub episode_guide_status: String,
    pub playing_episode: Option<usize>,
    pub metadata: Option<media::Metadata>,
    pub episode_metadata: Option<media::EpisodeMetadata>,
    pub episode_metadata_status: String,
    pub poster: Option<StatefulProtocol>,
    pub poster_art: Option<media::Art>,
    pub poster_key: u64,
    pub episode_thumb_art: HashMap<u32, media::Art>,
    pub kitty: kitty::DirectKitty,
    pub artwork_status: String,
    pub metadata_status: String,
    pub playback: Option<player::Playback>,
    controls: Option<Sender<Control>>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    pub search_id: u64,
    pub show_id: u64,
    pub metadata_id: u64,
    pub anilist_id: Option<u64>,
    pub mal_id: Option<u64>,
    pub playback_id: Arc<AtomicU64>,
    pub searching: bool,
    pub loading_episodes: bool,
    pub launching: bool,
    pub dub: bool,
    pub synopsis: bool,
    pub motion: bool,
    pub started: Instant,
    pub effect: Effect,
    pub error: Option<String>,
    pub retry: Option<Retry>,
    pub picker: Picker,
    pub hits: UiHits,
    native_protocol: ProtocolType,
    needs_clear: bool,
    /// Set when the event loop should end: `Ok` to quit, `Err` if terminal input failed.
    exit: Option<io::Result<()>>,
}

impl App {
    pub fn new(motion: bool, picker: Picker) -> Self {
        let (tx, rx) = mpsc::channel();
        let native_protocol = picker.protocol_type();
        Self {
            screen: Screen::Home,
            query: String::new(),
            shows: vec![],
            show_list: ListState::default(),
            selected_show: None,
            episodes: vec![],
            episode_list: ListState::default(),
            episode_summaries: HashMap::new(),
            episode_thumbs: HashMap::new(),
            episode_thumb_art: HashMap::new(),
            thumb_inflight: HashSet::new(),
            thumb_due: None,
            episode_guide_loading: false,
            episode_guide_status: String::new(),
            playing_episode: None,
            metadata: None,
            poster: None,
            poster_art: None,
            poster_key: 0,
            kitty: kitty::DirectKitty::default(),
            artwork_status: String::new(),
            metadata_status: String::new(),
            episode_metadata: None,
            episode_metadata_status: String::new(),
            playback: None,
            controls: None,
            tx,
            rx,
            search_id: 0,
            show_id: 0,
            metadata_id: 0,
            anilist_id: None,
            mal_id: None,
            playback_id: Arc::new(AtomicU64::new(0)),
            searching: false,
            loading_episodes: false,
            launching: false,
            dub: false,
            synopsis: true,
            motion,
            started: Instant::now(),
            effect: Self::entrance(Screen::Home),
            error: None,
            retry: None,
            picker,
            hits: UiHits::default(),
            native_protocol,
            needs_clear: false,
            exit: None,
        }
    }

    /// Kitty artwork is placed directly, except inside tmux, where ratatui-image's
    /// passthrough + unicode-placeholder rendering keeps images attached to the pane.
    pub fn direct_kitty(&self) -> bool {
        self.picker.protocol_type() == ProtocolType::Kitty && !self.picker.tmux_detected()
    }

    fn protocol_for(&self, image: &DynamicImage) -> Option<StatefulProtocol> {
        (!self.direct_kitty()).then(|| self.picker.new_resize_protocol(image.clone()))
    }

    fn toggle_artwork_protocol(&mut self) {
        let next = if self.picker.protocol_type() == ProtocolType::Halfblocks {
            if self.native_protocol != ProtocolType::Halfblocks {
                self.native_protocol
            } else {
                ProtocolType::Kitty
            }
        } else {
            ProtocolType::Halfblocks
        };
        self.picker.set_protocol_type(next);
        self.needs_clear = true;
        let _ = self.kitty.clear_all(&mut io::stdout());
        self.poster = self.poster_art.as_ref().and_then(|art| self.protocol_for(&art.image));
        self.episode_thumbs = self
            .episode_thumb_art
            .iter()
            .filter_map(|(&ep, art)| Some((ep, self.protocol_for(&art.image)?)))
            .collect();
    }

    /// How long the loop may sleep before the next frame is due.
    fn frame_interval(&self) -> Duration {
        let ms = if !self.motion {
            250
        } else if self.screen == Screen::Home || !self.effect.done() {
            33 // smooth gradient, border pulse, entrance effect
        } else {
            80 // only particles, spinner and equalizer remain; none step faster
        };
        let base = Duration::from_millis(ms);
        self.thumb_due
            .map_or(base, |due| base.min(due.saturating_duration_since(Instant::now())))
    }

    fn run_due_work(&mut self) {
        if self.thumb_due.is_some_and(|due| Instant::now() >= due) {
            self.thumb_due = None;
            self.ensure_selected_episode_preview();
        }
    }

    fn entrance(screen: Screen) -> Effect {
        match screen {
            Screen::Home => fx::coalesce((550, Interpolation::CubicOut)),
            Screen::Results => fx::slide_in(tachyonfx::Motion::LeftToRight, 12, 0, ui::BG, (350, Interpolation::QuadOut)),
            Screen::Episodes => fx::fade_from_fg(ui::MUTED, (400, Interpolation::QuadOut)),
            Screen::Playing => fx::coalesce((450, Interpolation::QuadOut)),
        }
    }

    fn transition(&mut self, screen: Screen) {
        self.screen = screen;
        self.effect = Self::entrance(screen);
        self.error = None;
        self.retry = None;
    }

    fn fail(&mut self, error: anyhow::Error, retry: Retry) {
        self.error = Some(format!("{error:#}"));
        self.retry = Some(retry);
    }

    fn invalidate_show(&mut self) {
        self.show_id += 1;
        self.metadata_id += 1;
        self.loading_episodes = false;
        self.anilist_id = None;
        self.mal_id = None;
        self.episode_summaries.clear();
        self.episode_thumbs.clear();
        self.episode_thumb_art.clear();
        self.thumb_inflight.clear();
        self.thumb_due = None;
        self.episode_guide_loading = false;
        self.episode_guide_status.clear();
    }

    fn search(&mut self) {
        let query = self.query.trim().to_owned();
        if query.is_empty() || self.searching {
            return;
        }
        self.stop_player();
        self.search_id += 1;
        self.invalidate_show();
        self.transition(Screen::Results);
        self.searching = true;
        self.shows.clear();
        self.show_list.select(None);
        let id = self.search_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Message::Search(id, backend::search(&query)));
        });
    }

    fn open_show(&mut self) {
        let Some(show) = self.show_list.selected().and_then(|i| self.shows.get(i)).cloned() else {
            return;
        };
        self.stop_player();
        self.invalidate_show();
        self.anilist_id = show.anilist_id;
        self.mal_id = show.mal_id;
        self.selected_show = Some(show);
        self.episodes.clear();
        self.episode_list.select(None);
        self.transition(Screen::Episodes);
        self.load_episodes();
        self.load_metadata();
        self.load_episode_extras();
    }

    fn load_episodes(&mut self) {
        let Some(show) = self.selected_show.clone() else {
            return;
        };
        if self.loading_episodes {
            return;
        }
        self.loading_episodes = true;
        self.error = None;
        let id = self.show_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Message::Episodes(id, backend::episodes(&show.id)));
        });
    }

    fn load_metadata(&mut self) {
        let Some(show) = self.selected_show.clone() else {
            return;
        };
        self.metadata_id += 1;
        self.metadata = None;
        self.poster = None;
        self.poster_art = None;
        self.metadata_status = "Looking up AniList…".into();
        self.artwork_status = "Loading artwork…".into();
        let id = self.metadata_id;
        let anilist_id = self.anilist_id;
        let mal_id = self.mal_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            match media::lookup(anilist_id, mal_id, &show.title) {
                Ok(metadata) => {
                    let url = metadata.cover_url.clone();
                    if tx.send(Message::Metadata(id, Ok(metadata))).is_err() {
                        return;
                    }
                    if let Some(url) = url {
                        let _ = tx.send(Message::Cover(id, media::cover(&url)));
                    }
                }
                Err(error) => {
                    let _ = tx.send(Message::Metadata(id, Err(error)));
                }
            }
        });
    }

    fn load_episode_extras(&mut self) {
        if self.anilist_id.is_none() && self.mal_id.is_none() {
            self.episode_guide_loading = false;
            self.episode_guide_status = "No episode guide ID available".into();
            return;
        }
        if self.episode_guide_loading {
            return;
        }
        self.episode_guide_loading = true;
        self.episode_guide_status = "Loading episode details…".into();
        let show_id = self.show_id;
        let anilist_id = self.anilist_id;
        let mal_id = self.mal_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Message::EpisodeGuide(show_id, media::episode_guide(anilist_id, mal_id)));
        });
    }

    fn ensure_selected_episode_preview(&mut self) {
        if self.screen != Screen::Episodes {
            return;
        }
        let Some(ep_num) = self
            .episode_list
            .selected()
            .and_then(|i| self.episodes.get(i))
            .and_then(|ep| ep.number.parse::<u32>().ok())
        else {
            return;
        };

        let url = self.episode_summaries.get(&ep_num).and_then(|s| s.thumbnail.clone());
        if let Some(url) = url {
            if !self.episode_thumb_art.contains_key(&ep_num) && !self.thumb_inflight.contains(&ep_num) {
                self.thumb_inflight.insert(ep_num);
                let show_id = self.show_id;
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let _ = tx.send(Message::EpisodeThumbnailImage(show_id, ep_num, media::cover(&url)));
                });
            }
        }
    }

    fn load_episode_metadata(&mut self) {
        let Some(episode) = self.playing_episode.and_then(|index| self.episodes.get(index)) else {
            return;
        };
        if let Ok(ep_num) = episode.number.parse::<u32>() {
            if let Some(summary) = self.episode_summaries.get(&ep_num) {
                self.episode_metadata = Some(media::EpisodeMetadata {
                    title: summary.title.clone(),
                    synopsis: summary.synopsis.clone().unwrap_or_default(),
                    aired: summary.aired.clone(),
                    score: summary.score,
                    runtime: summary.runtime,
                });
                self.episode_metadata_status.clear();
                return;
            }
        }
        if self.episode_guide_loading {
            self.episode_metadata_status = "Loading episode details…".into();
        } else if !self.episode_guide_status.is_empty() {
            self.episode_metadata_status = self.episode_guide_status.clone();
        } else {
            self.episode_metadata_status = "No episode synopsis available.".into();
        }
    }

    fn stop_player(&mut self) {
        self.playback_id.fetch_add(1, Ordering::SeqCst);
        if let Some(controls) = self.controls.take() {
            let _ = controls.send(Control::Stop);
        }
        self.playback = None;
        self.launching = false;
        self.episode_metadata = None;
        self.episode_metadata_status.clear();
    }

    fn launch(&mut self, index: usize) {
        let Some(show) = self.selected_show.clone() else {
            return;
        };
        let Some(episode) = self.episodes.get(index).cloned() else {
            return;
        };
        if self.launching {
            return;
        }
        self.stop_player();
        self.transition(Screen::Playing);
        self.playing_episode = Some(index);
        self.episode_list.select(Some(index));
        self.launching = true;
        self.load_episode_metadata();
        let id = self.playback_id.load(Ordering::SeqCst);
        let generation = self.playback_id.clone();
        let dub = self.dub;
        let tx = self.tx.clone();
        let (controls, commands) = mpsc::channel();
        self.controls = Some(controls);
        thread::spawn(move || {
            let result = (|| -> Result<()> {
                let stream = backend::resolve(&show.id, &episode.number, dub)?;
                if generation.load(Ordering::SeqCst) != id {
                    return Ok(());
                }
                let title = format!("{} — Episode {}", show.title, episode.number);
                let mut player = player::launch(&stream, &title)?;
                if generation.load(Ordering::SeqCst) != id {
                    return Ok(());
                }
                if tx.send(Message::Launched(id, stream.mal_id)).is_err() {
                    return Ok(());
                }
                loop {
                    if generation.load(Ordering::SeqCst) != id {
                        return Ok(());
                    }
                    match commands.recv_timeout(Duration::from_millis(120)) {
                        Ok(Control::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                        Ok(Control::Pause) => {
                            if let Err(error) = player.toggle_pause() {
                                let _ = tx.send(Message::Playback(id, Err(error)));
                            }
                        }
                        Ok(Control::Seek(seconds)) => {
                            if let Err(error) = player.seek(seconds) {
                                let _ = tx.send(Message::Playback(id, Err(error)));
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    let snapshot = player.snapshot();
                    if tx.send(Message::Playback(id, snapshot)).is_err() {
                        return Ok(());
                    }
                }
            })();
            if let Err(error) = result {
                let _ = tx.send(Message::LaunchError(id, error));
            }
        });
    }

    /// Handles every queued message without blocking.
    pub fn messages(&mut self) {
        while self.exit.is_none() {
            let Ok(message) = self.rx.try_recv() else { break };
            self.handle(message);
        }
    }

    /// Sleeps until a message (input, network, playback) arrives or `timeout` passes.
    fn wait(&mut self, timeout: Duration) {
        if let Ok(message) = self.rx.recv_timeout(timeout) {
            self.handle(message);
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Input(Ok(Event::Key(key))) => {
                if self.key(key) {
                    self.exit = Some(Ok(()));
                }
            }
            Message::Input(Ok(Event::Mouse(mouse))) => self.mouse(mouse),
            // Resize and other events only need the redraw that follows every message.
            Message::Input(Ok(_)) => {}
            Message::Input(Err(error)) => self.exit = Some(Err(error)),
            Message::Search(id, result) if id == self.search_id => {
                self.searching = false;
                match result {
                    Ok(shows) => {
                        self.shows = shows;
                        self.show_list.select((!self.shows.is_empty()).then_some(0));
                    }
                    Err(error) => self.fail(error, Retry::Search),
                }
            }
            Message::Episodes(id, result) if id == self.show_id => {
                self.loading_episodes = false;
                match result {
                    Ok(episodes) => {
                        self.episodes = episodes;
                        self.episode_list.select((!self.episodes.is_empty()).then_some(0));
                        self.ensure_selected_episode_preview();
                    }
                    Err(error) => self.fail(error, Retry::Episodes),
                }
            }
            Message::EpisodeGuide(id, result) if id == self.show_id => {
                self.episode_guide_loading = false;
                match result {
                    Ok(summaries) => {
                        self.episode_guide_status.clear();
                        for s in summaries {
                            self.episode_summaries
                                .entry(s.number)
                                .and_modify(|existing| {
                                    if existing.title.is_empty() || existing.title.starts_with("Episode ") {
                                        existing.title = s.title.clone();
                                    }
                                    if existing.synopsis.is_none() {
                                        existing.synopsis = s.synopsis.clone();
                                    }
                                    if existing.aired.is_none() {
                                        existing.aired = s.aired.clone();
                                    }
                                    if existing.score.is_none() {
                                        existing.score = s.score;
                                    }
                                    if existing.runtime.is_none() {
                                        existing.runtime = s.runtime;
                                    }
                                    if existing.thumbnail.is_none() {
                                        existing.thumbnail = s.thumbnail.clone();
                                    }
                                })
                                .or_insert(s);
                        }
                        self.ensure_selected_episode_preview();
                        if self.screen == Screen::Playing {
                            self.load_episode_metadata();
                        }
                    }
                    Err(err) => {
                        self.episode_guide_status = format!("{err:#}");
                        if self.screen == Screen::Playing && self.episode_metadata.is_none() {
                            self.load_episode_metadata();
                        }
                    }
                }
            }
            Message::EpisodeThumbnailImage(id, ep_num, result) if id == self.show_id => {
                self.thumb_inflight.remove(&ep_num);
                if let Ok(art) = result {
                    // ponytail: wholesale reset bounds memory; switch to LRU if re-downloads show up
                    if self.episode_thumb_art.len() >= THUMB_CACHE_LIMIT {
                        self.episode_thumb_art.clear();
                        self.episode_thumbs.clear();
                    }
                    if let Some(protocol) = self.protocol_for(&art.image) {
                        self.episode_thumbs.insert(ep_num, protocol);
                    }
                    self.episode_thumb_art.insert(ep_num, art);
                    // A reset may have dropped the selected episode's thumbnail.
                    self.ensure_selected_episode_preview();
                }
            }
            Message::Metadata(id, result) if id == self.metadata_id => match result {
                Ok(metadata) => {
                    self.metadata_status.clear();
                    if metadata.cover_url.is_none() {
                        self.artwork_status = "No artwork available".into();
                    }
                    for ep in &metadata.streaming_episodes {
                        self.episode_summaries
                            .entry(ep.number)
                            .and_modify(|existing| {
                                if existing.thumbnail.is_none() {
                                    existing.thumbnail = ep.thumbnail.clone();
                                }
                            })
                            .or_insert_with(|| media::EpisodeSummary {
                                number: ep.number,
                                title: ep.title.clone(),
                                synopsis: None,
                                aired: None,
                                score: None,
                                runtime: None,
                                thumbnail: ep.thumbnail.clone(),
                                filler: false,
                                recap: false,
                            });
                    }
                    self.metadata = Some(metadata);
                    self.ensure_selected_episode_preview();
                }
                Err(error) => {
                    self.metadata_status = format!("AniList unavailable: {error:#}");
                    self.artwork_status = "Artwork unavailable".into();
                    if self.error.is_none() {
                        self.retry = Some(Retry::Metadata);
                    }
                }
            },
            Message::Cover(id, result) if id == self.metadata_id => match result {
                Ok(art) => {
                    self.poster = self.protocol_for(&art.image);
                    self.poster_art = Some(art);
                    self.poster_key = id;
                    self.artwork_status.clear();
                }
                Err(error) => {
                    self.artwork_status = format!("Artwork unavailable: {error:#}");
                    if self.error.is_none() {
                        self.retry = Some(Retry::Metadata);
                    }
                }
            },
            Message::Launched(id, mal_id) if id == self.playback_id.load(Ordering::SeqCst) => {
                self.launching = false;
                if let Some(mal_id) = mal_id {
                    if self.mal_id != Some(mal_id) {
                        self.mal_id = Some(mal_id);
                        if self.metadata.is_none() {
                            self.load_metadata();
                        }
                        if self.episode_summaries.values().all(|s| s.synopsis.is_none()) {
                            self.load_episode_extras();
                        }
                    }
                }
                self.load_episode_metadata();
            }
            Message::Playback(id, result) if id == self.playback_id.load(Ordering::SeqCst) => match result {
                Ok(playback) => {
                    self.playback = Some(playback);
                }
                Err(error) => {
                    self.playback = None;
                    self.fail(error, Retry::Playback);
                }
            },
            Message::LaunchError(id, error) if id == self.playback_id.load(Ordering::SeqCst) => {
                self.launching = false;
                self.episode_metadata_status = "Episode details unavailable: playback did not start".into();
                self.fail(error, Retry::Playback);
            }
            _ => {}
        }
    }

    fn retry(&mut self) {
        let retry = self.retry.take();
        self.error = None;
        match retry {
            Some(Retry::Search) => self.search(),
            Some(Retry::Episodes) => self.load_episodes(),
            Some(Retry::Metadata) => self.load_metadata(),
            Some(Retry::Playback) => {
                if let Some(index) = self.playing_episode {
                    self.launch(index);
                }
            }
            None => {}
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'q')) {
            return true;
        }
        if key.code == KeyCode::F(2) {
            self.motion = !self.motion;
            self.effect = Self::entrance(self.screen);
            return false;
        }
        if key.code == KeyCode::F(3) {
            self.toggle_artwork_protocol();
            return false;
        }
        if self.screen == Screen::Home {
            match key.code {
                KeyCode::Enter => self.search(),
                KeyCode::Backspace => {
                    self.query.pop();
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.query.clear(),
                KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                    if self.query.len() < 256 && !c.is_control() {
                        self.query.push(c);
                    }
                }
                KeyCode::Esc => return true,
                _ => {}
            }
            return false;
        }
        match key.code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('r') => self.retry(),
            KeyCode::Char('s') => self.synopsis = !self.synopsis,
            KeyCode::Char('d') if self.screen == Screen::Episodes => self.dub = !self.dub,
            KeyCode::Char('/') => {
                self.stop_player();
                self.search_id += 1;
                self.invalidate_show();
                self.searching = false;
                self.transition(Screen::Home);
            }
            KeyCode::Esc | KeyCode::Backspace => match self.screen {
                Screen::Playing => {
                    self.stop_player();
                    self.transition(Screen::Episodes);
                }
                Screen::Episodes => {
                    self.invalidate_show();
                    self.transition(Screen::Results);
                }
                Screen::Results => {
                    self.search_id += 1;
                    self.searching = false;
                    self.transition(Screen::Home);
                }
                Screen::Home => {}
            },
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::PageDown => self.move_selection(10),
            KeyCode::PageUp => self.move_selection(-10),
            KeyCode::Enter => match self.screen {
                Screen::Results => self.open_show(),
                Screen::Episodes => {
                    if let Some(index) = self.episode_list.selected() {
                        self.launch(index);
                    }
                }
                _ => {}
            },
            KeyCode::Char(' ') if self.screen == Screen::Playing => self.control(Control::Pause),
            KeyCode::Left if self.screen == Screen::Playing => self.control(Control::Seek(-10.0)),
            KeyCode::Right if self.screen == Screen::Playing => self.control(Control::Seek(10.0)),
            KeyCode::Char('n') if self.screen == Screen::Playing => {
                if let Some(index) = self.playing_episode {
                    if index + 1 < self.episodes.len() {
                        self.launch(index + 1);
                    }
                }
            }
            KeyCode::Char('p') if self.screen == Screen::Playing => {
                if let Some(index) = self.playing_episode {
                    if index > 0 {
                        self.launch(index - 1);
                    }
                }
            }
            _ => {}
        }
        false
    }

    fn control(&self, command: Control) {
        if let Some(controls) = &self.controls {
            let _ = controls.send(command);
        }
    }

    pub fn mouse(&mut self, mouse: MouseEvent) {
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.hits.motion_pill.contains(pos) {
                    self.motion = !self.motion;
                    self.effect = Self::entrance(self.screen);
                    return;
                }
                if self.hits.art_pill.contains(pos) {
                    self.toggle_artwork_protocol();
                    return;
                }
                if self.retry.is_some() && self.hits.retry_pill.contains(pos) {
                    self.retry();
                    return;
                }
                if self.screen == Screen::Home && self.hits.search_button.contains(pos) {
                    self.search();
                    return;
                }
                if self.screen == Screen::Episodes && self.hits.dub_pill.contains(pos) {
                    self.dub = !self.dub;
                    return;
                }
                if self.screen == Screen::Results && self.hits.results_area.contains(pos) {
                    let row = (mouse.row - self.hits.results_area.y) as usize;
                    let idx = self.show_list.offset() + row;
                    if idx < self.shows.len() {
                        if self.show_list.selected() == Some(idx) {
                            self.open_show();
                        } else {
                            self.show_list.select(Some(idx));
                        }
                    }
                    return;
                }
                if self.screen == Screen::Episodes && self.hits.episodes_area.contains(pos) {
                    let row = (mouse.row - self.hits.episodes_area.y) as usize;
                    let idx = self.episode_list.offset() + row;
                    if idx < self.episodes.len() {
                        if self.episode_list.selected() == Some(idx) {
                            self.launch(idx);
                        } else {
                            self.episode_list.select(Some(idx));
                            self.ensure_selected_episode_preview();
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp => match self.screen {
                Screen::Results | Screen::Episodes => self.move_selection(-1),
                _ => {}
            },
            MouseEventKind::ScrollDown => match self.screen {
                Screen::Results | Screen::Episodes => self.move_selection(1),
                _ => {}
            },
            _ => {}
        }
    }

    pub fn move_selection(&mut self, delta: isize) {
        let (state, len) = match self.screen {
            Screen::Results => (&mut self.show_list, self.shows.len()),
            Screen::Episodes => (&mut self.episode_list, self.episodes.len()),
            _ => return,
        };
        if len > 0 {
            let index = state.selected().unwrap_or(0).saturating_add_signed(delta).min(len - 1);
            state.select(Some(index));
            if self.screen == Screen::Episodes {
                self.thumb_due = Some(Instant::now() + THUMB_DEBOUNCE);
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop_player();
    }
}

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}
fn restore_terminal() {
    // Delete all placements and free their image data.
    let _ = io::stdout().write_all(b"\x1b_Ga=d,d=A,q=2\x1b\\");
    let _ = io::stdout().flush();
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        EndSynchronizedUpdate,
        DisableMouseCapture,
        LeaveAlternateScreen,
        Show
    );
}

/// Asks the terminal which image protocol and cell size it supports.
fn query_picker() -> Picker {
    const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
    let started = Instant::now();
    let picker = match Picker::from_query_stdio_with_options(QueryStdioOptions {
        timeout: QUERY_TIMEOUT,
        ..Default::default()
    }) {
        Ok(p) if p.font_size().width > 0 && p.font_size().height > 0 => p,
        _ => Picker::halfblocks(),
    };
    if picker.tmux_detected() && started.elapsed() >= QUERY_TIMEOUT {
        // Inside tmux, ratatui-image sends its whole query, end marker included, through tmux
        // passthrough. An outer terminal that ignores passthrough (e.g. Tern) never answers, so
        // the query thread stays blocked on stdin and would swallow every keypress. tmux answers
        // this status report itself, giving that thread the end marker it waits for.
        let _ = io::stdout().write_all(b"\x1b[5n");
        let _ = io::stdout().flush();
        // ponytail: fixed grace period for tmux's local reply; ratatui-image exposes no join handle
        thread::sleep(Duration::from_millis(100));
    }
    picker
}

fn interactive(motion: bool) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!("AniTUI needs an interactive terminal. Use --help or --smoke QUERY for noninteractive use.");
    }
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));
    enable_raw_mode()?;
    let _guard = TerminalGuard;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    let picker = if std::env::var_os("ANITUI_HALFBLOCKS").is_some() {
        Picker::halfblocks()
    } else {
        query_picker()
    };
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;
    let mut app = App::new(motion, picker);
    // Input arrives on the same channel as network and playback results, so the loop
    // wakes immediately for either and handles every queued event before redrawing.
    let input = app.tx.clone();
    thread::spawn(move || loop {
        // Poll with a timeout rather than blocking in read(): read() holds crossterm's
        // event-reader lock, which ratatui's cursor query (terminal.clear) also needs.
        let event = match event::poll(Duration::from_millis(100)) {
            Ok(false) => continue,
            Ok(true) => event::read(),
            Err(error) => Err(error),
        };
        let failed = event.is_err();
        if input.send(Message::Input(event)).is_err() || failed {
            break;
        }
    });
    let mut last_frame = Instant::now();
    let mut last_size = terminal.size()?;
    loop {
        app.messages();
        if let Some(exit) = app.exit.take() {
            return exit.context("Terminal input failed");
        }
        app.run_due_work();
        // ratatui clears the screen on resize, and terminals may drop kitty image data on clear.
        let size = terminal.size()?;
        if size != last_size {
            let _ = app.kitty.clear_all(&mut io::stdout());
            last_size = size;
        }
        if app.needs_clear {
            let _ = app.kitty.clear_all(&mut io::stdout());
            terminal.clear()?;
            app.needs_clear = false;
        }
        let elapsed = last_frame.elapsed();
        last_frame = Instant::now();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, BeginSynchronizedUpdate);
        terminal.draw(|frame| ui::draw(frame, &mut app, elapsed))?;
        let App { kitty, poster_art, episode_thumb_art, picker, .. } = &mut app;
        let (poster_art, episode_thumb_art) = (&*poster_art, &*episode_thumb_art);
        let _ = kitty.flush(&mut stdout, picker.font_size(), |slot, key| match slot {
            kitty::Slot::Poster => poster_art.as_ref(),
            // Low 32 bits are the episode number; high bits only disambiguate shows.
            kitty::Slot::EpisodeThumb => episode_thumb_art.get(&(key as u32)),
        });
        let _ = execute!(stdout, EndSynchronizedUpdate);
        app.wait(app.frame_interval());
    }
}

fn smoke(query: &str) -> Result<()> {
    let shows = backend::search(query).context("Backend search failed")?;
    let show = shows.first().context("Search returned no shows")?;
    let episodes = backend::episodes(&show.id).context("Episode listing failed")?;
    let metadata = media::lookup(show.anilist_id, show.mal_id, &show.title).context("AniList metadata failed")?;
    let artwork = match metadata.cover_url.as_deref() {
        Some(url) => {
            let art = media::cover(url).context("Artwork download failed")?;
            Some(serde_json::json!({"width": art.image.width(), "height": art.image.height()}))
        }
        None => None,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "query": query, "results": shows.len(), "show": {"id": show.id, "title": show.title, "anilist_id": show.anilist_id, "mal_id": show.mal_id},
            "episodes": episodes.iter().map(|episode| &episode.number).collect::<Vec<_>>(),
            "metadata": {"title": metadata.title, "episodes": metadata.episodes, "cover_url": metadata.cover_url},
            "artwork": artwork, "playback_launched": false
        }))?
    );
    Ok(())
}

fn smoke_player(path: &str) -> Result<()> {
    let path = std::fs::canonicalize(path).context("Local smoke media does not exist")?;
    if !path.is_file() {
        bail!("--smoke-player requires a local media file");
    }
    let stream = backend::Stream {
        url: path.to_string_lossy().into_owned(),
        referer: String::new(),
        origin: None,
        hls: false,
        subtitles: None,
        audio: None,
        mal_id: None,
    };
    let mut player = player::launch(&stream, "AniTUI local playback check")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let initial = loop {
        let state = player.snapshot()?;
        if state.connected && state.duration > 0.0 {
            break state;
        }
        if Instant::now() >= deadline {
            bail!("IINA did not report actual playback telemetry within 20 seconds");
        }
        thread::sleep(Duration::from_millis(100));
    };
    player.toggle_pause()?;
    loop {
        let state = player.snapshot()?;
        if state.connected && state.paused != initial.paused {
            break;
        }
        if Instant::now() >= deadline {
            bail!("IINA did not acknowledge the pause toggle");
        }
        thread::sleep(Duration::from_millis(100));
    }
    player.seek(1.0)?;
    let state = loop {
        let state = player.snapshot()?;
        if state.connected && state.position > initial.position + 0.4 {
            break state;
        }
        if Instant::now() >= deadline {
            bail!("IINA did not report the requested seek");
        }
        thread::sleep(Duration::from_millis(100));
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "connected": state.connected, "position": state.position, "duration": state.duration,
            "paused": state.paused, "pause_toggle_verified": true, "seek_verified": true,
        }))?
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--help" | "-h") => {
            println!("AniTUI — an anime terminal companion for IINA\n\nUsage:\n  anitui [--no-motion]\n  anitui --smoke QUERY\n  anitui --resolve SHOW_ID EPISODE [--dub]\n  anitui --smoke-player LOCAL_MEDIA\n\n--smoke searches the real provider, lists episodes and fetches AniList artwork.\n--resolve resolves only the explicitly requested stream; never starts playback.\n--smoke-player launches only your supplied local file and checks actual IINA IPC.\n\nKeys: Enter select · arrows/j/k navigate · / search · Esc back · q quit\n      F2 motion · F3 artwork mode · d sub/dub (episodes) · s reveal synopsis · r retry\n      Space pause · left/right seek 10s · n/p next/previous episode\n      Ctrl-C exits everywhere; Esc exits from search.\n\nSet ANITUI_HALFBLOCKS=1 for portable Unicode artwork.\nNo API key required. Use only media you are authorized to access.");
            Ok(())
        }
        Some("--smoke") => smoke(&args.next().context("Usage: anitui --smoke QUERY")?),
        Some("--smoke-player") => smoke_player(&args.next().context("Usage: anitui --smoke-player LOCAL_MEDIA")?),
        Some("--resolve") => {
            let id = args.next().context("Usage: anitui --resolve SHOW_ID EPISODE [--dub]")?;
            let episode = args.next().context("An episode number is required")?;
            let dub = match args.next().as_deref() {
                None => false,
                Some("--dub") => true,
                Some(_) => bail!("Expected --dub"),
            };
            let stream = backend::resolve(&id, &episode, dub)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "url": stream.url, "referer": stream.referer, "origin": stream.origin,
                    "hls": stream.hls, "subtitles": stream.subtitles,
                    "audio": stream.audio, "mal_id": stream.mal_id, "playback_launched": false
                }))?
            );
            Ok(())
        }
        Some("--no-motion") => interactive(false),
        None => interactive(std::env::var_os("REDUCE_MOTION").is_none()),
        Some(flag) => bail!("Unknown argument {flag:?}. See anitui --help."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_search_cannot_replace_new_results() {
        let mut app = App::new(false, Picker::halfblocks());
        app.search_id = 2;
        app.tx
            .send(Message::Search(
                1,
                Ok(vec![backend::Show {
                    id: "old".into(),
                    title: "old".into(),
                    anilist_id: None,
                    mal_id: None,
                }]),
            ))
            .unwrap();
        app.messages();
        assert!(app.shows.is_empty());
        app.tx
            .send(Message::Search(
                2,
                Ok(vec![backend::Show {
                    id: "new".into(),
                    title: "new".into(),
                    anilist_id: Some(1),
                    mal_id: Some(2),
                }]),
            ))
            .unwrap();
        app.messages();
        assert_eq!(app.shows[0].id, "new");
        app.move_selection(-10);
        assert_eq!(app.show_list.selected(), Some(0));
    }

    #[test]
    fn metadata_generation_is_independent_of_episode_listing() {
        let mut app = App::new(false, Picker::halfblocks());
        app.show_id = 4;
        app.metadata_id = 8;
        app.loading_episodes = true;
        app.metadata_status = "Loading".into();
        app.artwork_status = "Loading".into();
        app.tx.send(Message::Metadata(7, Err(anyhow::anyhow!("stale lookup")))).unwrap();
        app.tx.send(Message::Cover(7, Err(anyhow::anyhow!("stale artwork")))).unwrap();
        app.messages();
        assert_eq!(app.metadata_status, "Loading");
        assert_eq!(app.artwork_status, "Loading");
        assert!(app.retry.is_none());
        assert!(app.loading_episodes);
        app.tx
            .send(Message::Metadata(
                8,
                Ok(media::Metadata {
                    title: "Authoritative title".into(),
                    native_title: None,
                    synopsis: String::new(),
                    cover_url: None,
                    episodes: Some(12),
                    format: Some("TV".into()),
                    status: Some("FINISHED".into()),
                    season_year: Some(2023),
                    score: Some(90),
                    genres: vec!["Fantasy".into()],
                    studio: Some("Madhouse".into()),
                    duration: Some(24),
                    streaming_episodes: vec![],
                }),
            ))
            .unwrap();
        app.tx
            .send(Message::Episodes(4, Ok(vec![backend::Episode { number: "1".into() }])))
            .unwrap();
        app.messages();
        assert_eq!(app.metadata.as_ref().unwrap().title, "Authoritative title");
        assert_eq!(app.artwork_status, "No artwork available");
        assert_eq!(app.episodes[0].number, "1");
        assert!(!app.loading_episodes);
        app.tx
            .send(Message::Metadata(
                7,
                Ok(media::Metadata {
                    title: "Stale title".into(),
                    native_title: None,
                    synopsis: String::new(),
                    cover_url: None,
                    episodes: None,
                    format: None,
                    status: None,
                    season_year: None,
                    score: None,
                    genres: vec![],
                    studio: None,
                    duration: None,
                    streaming_episodes: vec![],
                }),
            ))
            .unwrap();
        app.messages();
        assert_eq!(app.metadata.as_ref().unwrap().title, "Authoritative title");
    }

    #[test]
    fn leaving_show_releases_loading_and_rejects_old_results() {
        let mut app = App::new(false, Picker::halfblocks());
        app.screen = Screen::Episodes;
        app.show_id = 4;
        app.metadata_id = 8;
        app.loading_episodes = true;
        app.mal_id = Some(52991);
        app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.screen == Screen::Results);
        assert!(!app.loading_episodes);
        assert!(app.mal_id.is_none());
        assert_eq!(app.show_id, 5);
        assert_eq!(app.metadata_id, 9);
        app.loading_episodes = true;
        app.tx.send(Message::Episodes(4, Err(anyhow::anyhow!("old show")))).unwrap();
        app.tx.send(Message::Metadata(8, Err(anyhow::anyhow!("old metadata")))).unwrap();
        app.messages();
        assert!(app.loading_episodes);
        assert!(app.error.is_none());
        assert!(app.retry.is_none());
        app.tx
            .send(Message::Episodes(5, Ok(vec![backend::Episode { number: "2".into() }])))
            .unwrap();
        app.messages();
        assert!(!app.loading_episodes);
        assert_eq!(app.episodes[0].number, "2");
        app.loading_episodes = true;
        app.invalidate_show();
        assert!(!app.loading_episodes);
    }

    #[test]
    fn back_cancels_search_without_stranding_search_flag() {
        let mut app = App::new(false, Picker::halfblocks());
        app.screen = Screen::Results;
        app.search_id = 3;
        app.searching = true;
        app.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert!(app.screen == Screen::Home);
        assert!(!app.searching);
        app.tx.send(Message::Search(3, Err(anyhow::anyhow!("cancelled search")))).unwrap();
        app.messages();
        assert!(app.error.is_none());
        assert!(app.retry.is_none());
    }

    #[test]
    fn episode_guide_is_scoped_to_active_show_and_synopsis_defaults_on() {
        let mut app = App::new(false, Picker::halfblocks());
        assert!(app.synopsis);
        app.show_id = 4;
        app.tx
            .send(Message::EpisodeGuide(
                3,
                Ok(vec![media::EpisodeSummary {
                    number: 1,
                    title: "Stale episode".into(),
                    synopsis: Some("Old synopsis".into()),
                    aired: None,
                    score: None,
                    runtime: None,
                    thumbnail: None,
                    filler: false,
                    recap: false,
                }]),
            ))
            .unwrap();
        app.messages();
        assert!(app.episode_summaries.is_empty());

        app.tx
            .send(Message::EpisodeGuide(
                4,
                Ok(vec![media::EpisodeSummary {
                    number: 1,
                    title: "Current episode".into(),
                    synopsis: Some("Current synopsis".into()),
                    aired: Some("2026-01-01".into()),
                    score: Some(8.5),
                    runtime: Some(24),
                    thumbnail: None,
                    filler: false,
                    recap: false,
                }]),
            ))
            .unwrap();
        app.episodes.push(backend::Episode { number: "1".into() });
        app.playing_episode = Some(0);
        app.messages();
        app.load_episode_metadata();
        assert_eq!(app.episode_metadata.as_ref().unwrap().title, "Current episode");
        assert_eq!(app.episode_metadata.as_ref().unwrap().synopsis, "Current synopsis");
        app.stop_player();
        assert!(app.episode_metadata.is_none());
    }

    #[test]
    fn launch_retains_authoritative_mal_id_despite_existing_metadata() {
        let mut app = App::new(false, Picker::halfblocks());
        app.metadata = Some(media::Metadata {
            title: "Title match".into(),
            native_title: None,
            synopsis: String::new(),
            cover_url: None,
            episodes: None,
            format: None,
            status: None,
            season_year: None,
            score: None,
            genres: vec![],
            studio: None,
            duration: None,
            streaming_episodes: vec![],
        });
        app.launching = true;
        let id = app.playback_id.load(Ordering::SeqCst);
        app.tx.send(Message::Launched(id, Some(52991))).unwrap();
        app.messages();
        assert_eq!(app.mal_id, Some(52991));
        assert!(!app.launching);
        app.tx.send(Message::Launched(id, None)).unwrap();
        app.messages();
        assert_eq!(app.mal_id, Some(52991));
    }
}
