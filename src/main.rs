mod anilist;
mod aniskip;
mod config;
mod discord;
mod kitty;
mod media;
mod miruro;
mod player;
mod theme;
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
    FontSize,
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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
    /// Record this episode as watched on AniList.
    Track(u32),
}

/// Share of an episode after which it counts as watched.
const WATCHED_RATIO: f64 = 0.85;

/// Scrolling waits this long on an episode before downloading its thumbnail.
const THUMB_DEBOUNCE: Duration = Duration::from_millis(150);
/// Thumbnails kept per show (~1–2 MB each with their kitty encoding).
const THUMB_CACHE_LIMIT: usize = 32;

enum Message {
    Search(u64, Result<Vec<miruro::Show>>),
    Episodes(u64, Result<Vec<miruro::Episode>>),
    EpisodeGuide(u64, Result<Vec<media::EpisodeSummary>>),
    EpisodeThumbnailImage(u64, u32, Result<media::Art>),
    Metadata(u64, Result<media::Metadata>),
    Cover(u64, Result<media::Art>),
    Launched(u64),
    Playback(u64, Result<player::Playback>),
    LaunchError(u64, anyhow::Error),
    Skips(u64, Result<Vec<aniskip::Segment>>),
    /// The AniList progress of a show when it is opened.
    Progress(u64, Result<u32>),
    /// Show, episode, and the AniList progress after recording it.
    Tracked(u64, u32, Result<u32>),
    /// A checked AniList token and the account name it belongs to.
    LoggedIn(Result<(String, String)>),
    Input(io::Result<Event>),
}

#[derive(Default)]
pub struct UiHits {
    pub search_button: Rect,
    /// Footer items and the key each one stands for.
    pub pills: Vec<(Rect, KeyCode)>,
    pub dub_pill: Rect,
    pub results_area: Rect,
    pub episodes_area: Rect,
}

enum Control {
    Pause,
    Seek(f64),
    SeekTo(f64),
    Stop,
}

pub struct App {
    pub screen: Screen,
    pub query: String,
    pub shows: Vec<miruro::Show>,
    pub show_list: ListState,
    pub selected_show: Option<miruro::Show>,
    pub episodes: Vec<miruro::Episode>,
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
    player_thread: Option<thread::JoinHandle<()>>,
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
    pub theme: &'static theme::Theme,
    /// Name of the video player in use.
    pub player: &'static str,
    /// Episodes watched according to AniList; 0 when not logged in.
    pub watched: u32,
    /// Latest AniList result or problem.
    pub notice: String,
    /// Token typed so far while the AniList panel is open.
    pub login: Option<String>,
    pub login_status: String,
    pub auto_skip: bool,
    skips: Vec<aniskip::Segment>,
    /// Whether skip times were requested, and the episode recorded, for this playback.
    skips_requested: bool,
    tracked: bool,
    pub discord: Option<Sender<Option<discord::Activity>>>,
    /// Paused state and start time (Unix seconds) last sent to Discord.
    presence: Option<(bool, i64)>,
    config: config::Config,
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
            player_thread: None,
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
            effect: Self::entrance(&theme::THEMES[0], Screen::Home),
            error: None,
            retry: None,
            picker,
            theme: &theme::THEMES[0],
            player: player::name(),
            watched: 0,
            notice: String::new(),
            login: None,
            login_status: String::new(),
            auto_skip: false,
            skips: vec![],
            skips_requested: false,
            tracked: false,
            discord: None,
            presence: None,
            config: config::Config::default(),
            hits: UiHits::default(),
            native_protocol,
            needs_clear: false,
            exit: None,
        }
    }

    fn apply_config(&mut self, config: config::Config) {
        if let Some(theme) = config.text("theme").and_then(theme::by_name) {
            self.theme = theme;
            self.effect = Self::entrance(theme, self.screen);
        }
        self.auto_skip = config.flag("auto_skip");
        if config.flag("discord") {
            self.discord = Some(discord::spawn());
        }
        self.config = config;
    }

    fn save(&mut self, key: &str, value: impl Into<serde_json::Value>) {
        if let Err(error) = self.config.set(key, value.into()) {
            self.error = Some(format!("{error:#}"));
        }
    }

    fn toggle_motion(&mut self) {
        self.motion = !self.motion;
        self.effect = Self::entrance(self.theme, self.screen);
    }

    fn cycle_theme(&mut self, back: bool) {
        self.theme = theme::cycle(self.theme, back);
        self.save("theme", self.theme.name);
    }

    fn toggle_discord(&mut self) {
        self.presence = None;
        if self.discord.take().is_none() {
            self.discord = Some(discord::spawn());
        }
        self.save("discord", self.discord.is_some());
    }

    fn toggle_auto_skip(&mut self) {
        self.auto_skip = !self.auto_skip;
        self.save("auto_skip", self.auto_skip);
    }

    /// The logged-in AniList account.
    pub fn anilist_user(&self) -> Option<&str> {
        self.config.text("anilist_token")?;
        Some(self.config.text("anilist_user").unwrap_or("on"))
    }

    fn toggle_login(&mut self) {
        self.login_status.clear();
        if self.login.take().is_some() {
            return;
        }
        self.login = Some(String::new());
        if self.anilist_user().is_none() {
            open_url(anilist::LOGIN_URL);
        }
    }

    /// Keys typed into the AniList panel; a paste arrives as one key per character.
    fn login_key(&mut self, key: KeyEvent) {
        let logged_in = self.anilist_user().is_some();
        let Some(token) = &mut self.login else { return };
        match key.code {
            KeyCode::Esc => self.login = None,
            KeyCode::Enter if logged_in => {
                self.save("anilist_token", serde_json::Value::Null);
                self.save("anilist_user", serde_json::Value::Null);
                self.watched = 0;
                self.login = None;
            }
            KeyCode::Enter => {
                let token = token.trim().to_owned();
                if token.is_empty() {
                    return;
                }
                self.login_status = "Checking the token…".into();
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let _ = tx.send(Message::LoggedIn(anilist::viewer(&token).map(|user| (token, user))));
                });
            }
            KeyCode::Backspace => {
                token.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => token.clear(),
            KeyCode::Char(c) if !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                // AniList tokens are about 1 KB.
                if token.len() < 8192 {
                    token.push(c);
                }
            }
            _ => {}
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

    fn entrance(theme: &theme::Theme, screen: Screen) -> Effect {
        match screen {
            Screen::Home => fx::coalesce((550, Interpolation::CubicOut)),
            Screen::Results => fx::slide_in(tachyonfx::Motion::LeftToRight, 12, 0, theme.bg, (350, Interpolation::QuadOut)),
            Screen::Episodes => fx::fade_from_fg(theme.muted, (400, Interpolation::QuadOut)),
            Screen::Playing => fx::coalesce((450, Interpolation::QuadOut)),
        }
    }

    fn transition(&mut self, screen: Screen) {
        self.screen = screen;
        self.effect = Self::entrance(self.theme, screen);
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
        self.watched = 0;
        self.notice.clear();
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
            let _ = tx.send(Message::Search(id, miruro::search(&query)));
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
        self.load_progress();
    }

    fn load_progress(&self) {
        let Some(token) = self.config.text("anilist_token").map(str::to_owned) else {
            return;
        };
        let (id, anilist_id, mal_id) = (self.show_id, self.anilist_id, self.mal_id);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Message::Progress(id, anilist::progress(&token, anilist_id, mal_id)));
        });
    }

    fn track(&self, episode: u32) {
        let Some(token) = self.config.text("anilist_token").map(str::to_owned) else {
            return;
        };
        let (id, anilist_id, mal_id) = (self.show_id, self.anilist_id, self.mal_id);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = anilist::watched(&token, anilist_id, mal_id, episode);
            let _ = tx.send(Message::Tracked(id, episode, result));
        });
    }

    /// Moves a fresh episode list to the first unwatched episode.
    fn select_next_episode(&mut self) {
        if self.screen != Screen::Episodes || self.watched == 0 || self.episode_list.selected() != Some(0) {
            return;
        }
        let watched = f64::from(self.watched);
        let next = self.episodes.iter().position(|ep| ep.number.parse::<f64>().is_ok_and(|n| n > watched));
        if let Some(index) = next {
            self.episode_list.select(Some(index));
            self.ensure_selected_episode_preview();
        }
    }

    /// Number of the playing episode; `None` for specials such as 12.5.
    fn playing_number(&self) -> Option<u32> {
        let number = self.episodes.get(self.playing_episode?)?.number.parse().ok()?;
        (number > 0).then_some(number)
    }

    /// The skippable segment under the playback position.
    pub fn current_skip(&self) -> Option<&aniskip::Segment> {
        let playback = self.playback.as_ref().filter(|playback| playback.connected && !playback.ended)?;
        // The last second is left out so an exact landing never offers the same skip again.
        self.skips
            .iter()
            .find(|segment| playback.position >= segment.start && playback.position < segment.end - 1.0)
    }

    /// Runs everything driven by the player's position: skipping, tracking and presence.
    fn playback_advanced(&mut self) {
        let Some(playback) = &self.playback else { return };
        if playback.ended {
            self.clear_presence();
            return;
        }
        if !playback.connected || playback.duration <= 0.0 {
            return;
        }
        let (position, duration, paused) = (playback.position, playback.duration, playback.paused);
        if !self.skips_requested {
            self.skips_requested = true;
            if let (Some(mal_id), Some(episode)) = (self.mal_id, self.playing_number()) {
                let id = self.playback_id.load(Ordering::SeqCst);
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let _ = tx.send(Message::Skips(id, aniskip::segments(mal_id, episode, duration)));
                });
            }
        }
        if !self.tracked && position >= duration * WATCHED_RATIO {
            self.tracked = true;
            if let Some(episode) = self.playing_number() {
                self.track(episode);
            }
        }
        if self.auto_skip {
            if let Some((start, end)) = self.current_skip().filter(|s| !s.skipped).map(|s| (s.start, s.end)) {
                for segment in self.skips.iter_mut().filter(|segment| segment.start == start) {
                    segment.skipped = true;
                }
                self.control(Control::SeekTo(end));
            }
        }
        self.update_presence(position, duration, paused);
    }

    fn update_presence(&mut self, position: f64, duration: f64, paused: bool) {
        let Some(discord) = &self.discord else { return };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let start = now - position;
        // Resend only after a pause, resume or seek; Discord advances the time itself.
        let unchanged = self.presence.is_some_and(|(was_paused, was_start)| {
            was_paused == paused && (paused || (was_start - start as i64).abs() <= 2)
        });
        if unchanged {
            return;
        }
        let episode = self.playing_episode.and_then(|index| self.episodes.get(index));
        let activity = discord::Activity {
            title: self
                .metadata
                .as_ref()
                .map(|metadata| metadata.title.clone())
                .or_else(|| self.selected_show.as_ref().map(|show| show.title.clone()))
                .unwrap_or_default(),
            state: format!(
                "Episode {}{}",
                episode.map_or("", |episode| episode.number.as_str()),
                if paused { " · paused" } else { "" }
            ),
            cover: self.metadata.as_ref().and_then(|metadata| metadata.cover_url.clone()),
            span: (!paused).then_some(((start * 1000.0) as i64, ((start + duration) * 1000.0) as i64)),
        };
        let _ = discord.send(Some(activity));
        self.presence = Some((paused, start as i64));
    }

    fn clear_presence(&mut self) {
        if self.presence.take().is_some() {
            if let Some(discord) = &self.discord {
                let _ = discord.send(None);
            }
        }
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
            let _ = tx.send(Message::Episodes(id, miruro::episodes(&show.id)));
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
        self.clear_presence();
        self.skips.clear();
        self.skips_requested = false;
        self.tracked = false;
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
        self.player = player::name();
        self.notice.clear();
        self.load_episode_metadata();
        let id = self.playback_id.load(Ordering::SeqCst);
        let generation = self.playback_id.clone();
        let dub = self.dub;
        let tx = self.tx.clone();
        let (controls, commands) = mpsc::channel();
        self.controls = Some(controls);
        self.player_thread = Some(thread::spawn(move || {
            let result = (|| -> Result<()> {
                let stream = miruro::resolve(&show.id, &episode.number, dub)?;
                if generation.load(Ordering::SeqCst) != id {
                    return Ok(());
                }
                let title = format!("{} — Episode {}", show.title, episode.number);
                let mut player = player::launch(&stream, &title)?;
                if generation.load(Ordering::SeqCst) != id {
                    return Ok(());
                }
                if tx.send(Message::Launched(id)).is_err() {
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
                        Ok(Control::SeekTo(position)) => {
                            if let Err(error) = player.seek_to(position) {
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
        }));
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
                        self.select_next_episode();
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
            Message::Launched(id) if id == self.playback_id.load(Ordering::SeqCst) => {
                self.launching = false;
                self.load_episode_metadata();
            }
            Message::Playback(id, result) if id == self.playback_id.load(Ordering::SeqCst) => match result {
                Ok(playback) => {
                    self.playback = Some(playback);
                    self.playback_advanced();
                }
                Err(error) => {
                    self.playback = None;
                    self.fail(error, Retry::Playback);
                }
            },
            Message::Skips(id, result) if id == self.playback_id.load(Ordering::SeqCst) => match result {
                Ok(skips) => self.skips = skips,
                Err(error) => self.notice = format!("Skip times unavailable: {error:#}"),
            },
            Message::Progress(id, result) if id == self.show_id => match result {
                Ok(watched) => {
                    self.watched = watched;
                    self.select_next_episode();
                }
                Err(error) => self.notice = format!("AniList progress unavailable: {error:#}"),
            },
            Message::Tracked(id, episode, result) if id == self.show_id => match result {
                Ok(watched) => {
                    self.watched = watched;
                    self.notice = format!("✓ AniList: {watched} watched");
                }
                Err(error) => {
                    self.notice = format!("Episode {episode} not saved (r retries): {error:#}");
                    if self.error.is_none() {
                        self.retry = Some(Retry::Track(episode));
                    }
                }
            },
            Message::LoggedIn(result) if self.login.is_some() => match result {
                Ok((token, user)) => {
                    self.save("anilist_token", token);
                    self.save("anilist_user", user);
                    self.login = None;
                    if matches!(self.screen, Screen::Episodes | Screen::Playing) {
                        self.load_progress();
                    }
                }
                Err(error) => {
                    self.login = Some(String::new());
                    self.login_status = format!("{error:#}");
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
            Some(Retry::Track(episode)) => self.track(episode),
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
        match key.code {
            KeyCode::F(2) => {
                self.toggle_motion();
                return false;
            }
            KeyCode::F(3) => {
                self.toggle_artwork_protocol();
                return false;
            }
            KeyCode::F(4) => {
                self.cycle_theme(key.modifiers.contains(KeyModifiers::SHIFT));
                return false;
            }
            KeyCode::F(5) => {
                self.toggle_discord();
                return false;
            }
            KeyCode::F(6) => {
                self.toggle_auto_skip();
                return false;
            }
            KeyCode::F(7) => {
                self.toggle_login();
                return false;
            }
            _ => {}
        }
        if self.login.is_some() {
            self.login_key(key);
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
                Screen::Playing => {
                    if let Some(end) = self.current_skip().map(|segment| segment.end) {
                        self.control(Control::SeekTo(end));
                    }
                }
                Screen::Home => {}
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
                match self.hits.pills.iter().find(|(area, _)| area.contains(pos)).map(|&(_, key)| key) {
                    Some(KeyCode::Char('r')) => return self.retry(),
                    Some(key) => {
                        self.key(KeyEvent::new(key, KeyModifiers::NONE));
                        return;
                    }
                    None => {}
                }
                if self.login.is_some() {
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
        // Exiting ends the player thread, so let it close the player and remove its socket first.
        // Bounded, because it may still be waiting for the network.
        let deadline = Instant::now() + Duration::from_secs(1);
        while self.player_thread.as_ref().is_some_and(|thread| !thread.is_finished()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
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

/// Cell size in pixels from the terminal's current window size. The startup query can be
/// stale, e.g. a tab opened in the background answers before it is laid out.
fn cell_size(fallback: FontSize) -> FontSize {
    match crossterm::terminal::window_size() {
        Ok(size) if size.width > 0 && size.height > 0 && size.columns > 0 && size.rows > 0 => {
            FontSize::new(size.width / size.columns, size.height / size.rows)
        }
        _ => fallback,
    }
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
        bail!("Nyaaminal needs an interactive terminal. Use --help or --smoke QUERY for noninteractive use.");
    }
    let config = config::Config::load()?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));
    enable_raw_mode()?;
    let _guard = TerminalGuard;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    // ANITUI_HALFBLOCKS is the pre-rename spelling, still honored for existing setups.
    let halfblocks = std::env::var_os("NYAAMINAL_HALFBLOCKS").or_else(|| std::env::var_os("ANITUI_HALFBLOCKS"));
    let picker = if halfblocks.is_some() {
        Picker::halfblocks()
    } else {
        query_picker()
    };
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    terminal.clear()?;
    let mut app = App::new(motion, picker);
    app.apply_config(config);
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
        let _ = kitty.flush(&mut stdout, cell_size(picker.font_size()), |slot, key| match slot {
            kitty::Slot::Poster => poster_art.as_ref(),
            // Low 32 bits are the episode number; high bits only disambiguate shows.
            kitty::Slot::EpisodeThumb => episode_thumb_art.get(&(key as u32)),
        });
        let _ = execute!(stdout, EndSynchronizedUpdate);
        app.wait(app.frame_interval());
    }
}

fn smoke(query: &str) -> Result<()> {
    let shows = miruro::search(query).context("Miruro search failed")?;
    let show = shows.first().context("Search returned no shows")?;
    let episodes = miruro::episodes(&show.id).context("Episode listing failed")?;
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
    let stream = miruro::Stream {
        url: path.to_string_lossy().into_owned(),
        referer: String::new(),
        origin: None,
        hls: false,
        subtitles: None,
        audio: None,
    };
    let mut player = player::launch(&stream, "Nyaaminal local playback check")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let initial = loop {
        let state = player.snapshot()?;
        if state.connected && state.duration > 0.0 {
            break state;
        }
        if Instant::now() >= deadline {
            bail!("{} did not report actual playback telemetry within 20 seconds", player.name);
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
            bail!("{} did not acknowledge the pause toggle", player.name);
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
            bail!("{} did not report the requested seek", player.name);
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

/// Opens the browser if there is one; the AniList panel shows the address as well.
fn open_url(url: &'static str) {
    use std::process::{Command, Stdio};
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    thread::spawn(move || {
        let _ = Command::new(opener)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--help" | "-h") => {
            println!("Nyaaminal — an anime terminal companion for IINA and mpv\n\nUsage:\n  nyaaminal [--no-motion]\n  nyaaminal --smoke QUERY\n  nyaaminal --resolve SHOW_ID EPISODE [--dub]\n  nyaaminal --smoke-player LOCAL_MEDIA\n\n--smoke searches the real provider, lists episodes and fetches AniList artwork.\n--resolve resolves only the explicitly requested stream; never starts playback.\n--smoke-player launches only your supplied local file and checks actual player IPC.\n\nKeys: Enter select · arrows/j/k navigate · / search · Esc back · q quit\n      F2 motion · F3 artwork mode · F4/Shift-F4 theme · F5 Discord presence\n      F6 auto-skip · F7 AniList login\n      d sub/dub (episodes) · s reveal synopsis · r retry\n      Space pause · left/right seek 10s · n/p next/previous episode\n      Enter skip intro/outro/recap\n      Ctrl-C exits everywhere; Esc exits from search.\n\nSet NYAAMINAL_HALFBLOCKS=1 for portable Unicode artwork.\nSet NYAAMINAL_PLAYER=mpv or iina to choose the player.\nNo API key required. Use only media you are authorized to access.");
            Ok(())
        }
        Some("--smoke") => smoke(&args.next().context("Usage: nyaaminal --smoke QUERY")?),
        Some("--smoke-player") => smoke_player(&args.next().context("Usage: nyaaminal --smoke-player LOCAL_MEDIA")?),
        Some("--resolve") => {
            let id = args.next().context("Usage: nyaaminal --resolve SHOW_ID EPISODE [--dub]")?;
            let episode = args.next().context("An episode number is required")?;
            let dub = match args.next().as_deref() {
                None => false,
                Some("--dub") => true,
                Some(_) => bail!("Expected --dub"),
            };
            let stream = miruro::resolve(&id, &episode, dub)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "url": stream.url, "referer": stream.referer, "origin": stream.origin,
                    "hls": stream.hls, "subtitles": stream.subtitles,
                    "audio": stream.audio, "playback_launched": false
                }))?
            );
            Ok(())
        }
        Some("--no-motion") => interactive(false),
        None => interactive(std::env::var_os("REDUCE_MOTION").is_none()),
        Some(flag) => bail!("Unknown argument {flag:?}. See nyaaminal --help."),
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
                Ok(vec![miruro::Show {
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
                Ok(vec![miruro::Show {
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
            .send(Message::Episodes(4, Ok(vec![miruro::Episode { number: "1".into() }])))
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
            .send(Message::Episodes(5, Ok(vec![miruro::Episode { number: "2".into() }])))
            .unwrap();
        app.messages();
        assert!(!app.loading_episodes);
        assert_eq!(app.episodes[0].number, "2");
        app.loading_episodes = true;
        app.invalidate_show();
        assert!(!app.loading_episodes);
    }

    #[test]
    fn playback_position_drives_skips_and_next_episode_selection() {
        let mut app = App::new(false, Picker::halfblocks());
        let (controls, commands) = mpsc::channel();
        app.controls = Some(controls);
        app.screen = Screen::Playing;
        app.skips = vec![aniskip::Segment { label: "intro", start: 3.0, end: 93.0, skipped: false }];
        let play = |app: &mut App, position: f64| {
            let playback = player::Playback { position, duration: 1000.0, connected: true, ..Default::default() };
            app.handle(Message::Playback(0, Ok(playback)));
            match commands.try_recv() {
                Ok(Control::SeekTo(end)) => Some(end),
                _ => None,
            }
        };
        assert_eq!(play(&mut app, 10.0), None, "auto-skip is off");
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(play(&mut app, 93.0), Some(93.0), "Enter skips by hand");
        assert!(app.current_skip().is_none());
        app.auto_skip = true;
        assert_eq!(play(&mut app, 10.0), Some(93.0));
        assert_eq!(play(&mut app, 10.0), None, "seeking back plays the intro");
        assert!(!app.tracked);
        play(&mut app, 850.0);
        assert!(app.tracked);

        app.screen = Screen::Episodes;
        app.episodes = ["1", "2", "2.5", "3"].map(|n| miruro::Episode { number: n.into() }).into();
        app.episode_list.select(Some(0));
        app.handle(Message::Progress(0, Ok(2)));
        assert_eq!(app.episode_list.selected(), Some(2));
        app.handle(Message::Tracked(0, 3, Err(anyhow::anyhow!("offline"))));
        assert!(matches!(app.retry, Some(Retry::Track(3))));
    }

    #[test]
    fn anilist_panel_captures_typing_and_logs_in_and_out() {
        let mut app = App::new(false, Picker::halfblocks());
        let press = |app: &mut App, code| assert!(!app.key(KeyEvent::new(code, KeyModifiers::NONE)));
        app.screen = Screen::Results;
        app.login = Some(String::new());
        press(&mut app, KeyCode::Char('q'));
        assert_eq!(app.login.as_deref(), Some("q"), "q types into the panel instead of quitting");
        app.handle(Message::LoggedIn(Err(anyhow::anyhow!("rejected"))));
        assert_eq!((app.login.as_deref(), app.login_status.as_str()), (Some(""), "rejected"));
        app.handle(Message::LoggedIn(Ok(("token".into(), "mochi".into()))));
        assert!(app.login.is_none());
        assert_eq!(app.anilist_user(), Some("mochi"));
        press(&mut app, KeyCode::F(7));
        press(&mut app, KeyCode::Enter);
        assert!(app.login.is_none() && app.anilist_user().is_none());
        app.handle(Message::LoggedIn(Ok(("late".into(), "mochi".into()))));
        assert!(app.anilist_user().is_none(), "a cancelled login stays cancelled");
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
        app.episodes.push(miruro::Episode { number: "1".into() });
        app.playing_episode = Some(0);
        app.messages();
        app.load_episode_metadata();
        assert_eq!(app.episode_metadata.as_ref().unwrap().title, "Current episode");
        assert_eq!(app.episode_metadata.as_ref().unwrap().synopsis, "Current synopsis");
        app.stop_player();
        assert!(app.episode_metadata.is_none());
    }
}
