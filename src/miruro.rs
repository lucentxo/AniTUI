//! Miruro provider: search, episode lists and stream resolution.
//!
//! Miruro is a SvelteKit site whose data ships inside the page as JavaScript
//! literals (devalue format), parsed by [`js`]. Source selection follows
//! ani-cli's Miruro scraper (GPL-3.0, <https://github.com/pystardust/ani-cli>).

use crate::media::{client, limited_body, plain_text};
use anyhow::{bail, ensure, Context, Result};
use reqwest::{header, Url};
use serde_json::Value;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const BASE: &str = "https://miruro.cx";
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const TIMEOUT: Duration = Duration::from_secs(10);
const PAGE_LIMIT: usize = 8 * 1024 * 1024;
/// curl builds that mimic browser TLS fingerprints; used only when Cloudflare challenges a request.
const IMPERSONATORS: &[&str] = &["curl_firefox135", "curl_chrome136", "curl_chrome116", "curl_ff117"];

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
}

pub fn search(query: &str) -> Result<Vec<Show>> {
    let query = query.trim();
    ensure!(!query.is_empty(), "Enter an anime title to search");
    parse_search(&fetch(&page_url(&["search"], Some(query)), &[])?)
}

pub fn episodes(id: &str) -> Result<Vec<Episode>> {
    validate_id(id)?;
    let episodes = parse_episodes(&fetch(&watch_url(id, "1"), &[])?)?;
    ensure!(!episodes.is_empty(), "Episodes not released yet!");
    Ok(episodes)
}

pub fn resolve(id: &str, episode: &str, dub: bool) -> Result<Stream> {
    validate_id(id)?;
    validate_episode(episode)?;
    let page = fetch(&watch_url(id, episode), &[])?;
    let tracks = episode_tracks(&page, episode)?;
    let kinds: &[&str] = if dub { &["dub"] } else { &["ssub", "sub"] };
    for kind in kinds {
        let links = expand(track_sources(&tracks, kind));
        if let Some(link) = best(links) {
            return link.into_stream();
        }
    }
    bail!("No playable {} source found for this episode", if dub { "dub" } else { "sub" })
}

// HTTP

fn page_url(path: &[&str], search: Option<&str>) -> Url {
    let mut url = Url::parse(BASE).expect("valid base URL");
    url.path_segments_mut().expect("base URL has a path").extend(path);
    if let Some(query) = search {
        url.query_pairs_mut().append_pair("q", query);
    }
    url
}

fn watch_url(id: &str, episode: &str) -> Url {
    let mut url = page_url(&["watch", id, "x"], None);
    url.query_pairs_mut().append_pair("ep", episode);
    url
}

fn fetch(url: &Url, headers: &[(&str, &str)]) -> Result<String> {
    let mut request = client()?.get(url.clone()).header(header::USER_AGENT, AGENT).timeout(TIMEOUT);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let host = url.host_str().unwrap_or("provider");
    let response = request.send().with_context(|| format!("Connection error: could not reach {host}"))?;
    let body = String::from_utf8_lossy(&limited_body(response, PAGE_LIMIT)?).into_owned();
    if !cloudflare_challenge(&body) {
        return Ok(body);
    }
    for program in IMPERSONATORS {
        let output = Command::new(program)
            .args(["-sL", "--max-time", "10", "--max-filesize", "8388608", "-A", AGENT])
            .args(headers.iter().flat_map(|(name, value)| ["-H".to_owned(), format!("{name}: {value}")]))
            .arg(url.as_str())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Some(output) = output.ok().filter(|output| output.status.success()) {
            let body = String::from_utf8_lossy(&output.stdout).into_owned();
            if !cloudflare_challenge(&body) {
                return Ok(body);
            }
        }
    }
    bail!("Blocked by Cloudflare. Installing curl-impersonate may help.")
}

fn cloudflare_challenge(body: &str) -> bool {
    body.to_ascii_lowercase().contains("<title>just a moment")
}

// Page data

/// The SvelteKit `resolve(..)` payload whose script contains `marker`.
fn resolved_payload(page: &str, marker: &str) -> Result<Value> {
    let script = page
        .split("<script>")
        .find(|script| script.contains(".resolve(") && script.contains(marker))
        .with_context(|| format!("Miruro page has no {marker} data; the site layout may have changed"))?;
    let start = script.find("() => ").context("Unexpected Miruro page layout")? + "() => ".len();
    js::parse(&script[start..])
}

fn parse_search(page: &str) -> Result<Vec<Show>> {
    let start = page.find("data: [").context("Miruro search page has no data; the site layout may have changed")?;
    let data = js::parse(&page[start + "data: ".len()..])?;
    let items = data
        .as_array()
        .and_then(|nodes| nodes.iter().find_map(|node| node["data"]["items"].as_array()))
        .context("Miruro search page has no results list")?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_str().filter(|id| validate_id(id).is_ok())?;
            let title = ["english", "romaji", "native"]
                .iter()
                .filter_map(|key| item["title"][key].as_str())
                .map(|title| plain_text(title, 300))
                .find(|title| !title.is_empty())?;
            Some(Show {
                id: id.to_owned(),
                title,
                anilist_id: first_id(&item["external_ids"]["anilist"]),
                mal_id: first_id(&item["external_ids"]["mal"]),
            })
        })
        .collect())
}

fn first_id(ids: &Value) -> Option<u64> {
    let id = ids.get(0)?;
    id.as_u64().or_else(|| id.as_str()?.parse().ok()).filter(|&id| id > 0)
}

fn parse_episodes(page: &str) -> Result<Vec<Episode>> {
    let payload = resolved_payload(page, "episodes:[")?;
    let list = payload.get(0).unwrap_or(&payload)["episodes"]
        .as_array()
        .context("Miruro returned no episode list")?;
    let mut numbers: Vec<f64> = list
        .iter()
        .filter_map(|episode| episode["number"].as_f64())
        .filter(|number| number.is_finite() && *number >= 0.0)
        .collect();
    numbers.sort_by(f64::total_cmp);
    numbers.dedup();
    Ok(numbers
        .into_iter()
        .map(|number| Episode {
            number: if number.fract() == 0.0 { format!("{}", number as u64) } else { number.to_string() },
        })
        .collect())
}

/// The `tracks` list (sub, ssub, dub) for the requested episode.
fn episode_tracks(page: &str, episode: &str) -> Result<Vec<Value>> {
    let payload = resolved_payload(page, "tracks:[")?;
    let wanted: f64 = episode.parse().context("Invalid episode number")?;
    let entry = payload
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["episodeNumber"].as_f64() == Some(wanted))
        .with_context(|| format!("Miruro has no sources for episode {episode}"))?;
    Ok(entry["tracks"].as_array().cloned().unwrap_or_default())
}

/// A stream as listed on the page, before its HLS playlist is read.
#[derive(Debug)]
struct Source {
    url: String,
    hls: bool,
    quality: u32,
    referer: Option<String>,
    origin: Option<String>,
    subtitles: Option<String>,
}

fn track_sources(tracks: &[Value], kind: &str) -> Vec<Source> {
    let Some(track) = tracks.iter().find(|track| track["track"].as_str() == Some(kind)) else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for provider in track["providers"].as_array().into_iter().flatten() {
        let subtitles = english_subtitle(&provider["subtitles"]);
        for server in provider["servers"].as_array().into_iter().flatten() {
            let header = |name: &str| server["headers"][name].as_str().filter(|value| !value.is_empty()).map(str::to_owned);
            let referer = header("Referer");
            let origin = header("Origin").or_else(|| {
                let url = Url::parse(referer.as_deref()?).ok()?;
                matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
            });
            for stream in server["streams"].as_array().into_iter().flatten() {
                let Some(url) = stream["url"].as_str().filter(|url| !url.is_empty()) else {
                    continue;
                };
                sources.push(Source {
                    url: url.to_owned(),
                    hls: stream["format"].as_str().is_some_and(|format| format.contains("hls")),
                    quality: stream["quality"].as_str().map_or(0, height),
                    referer: referer.clone(),
                    origin: origin.clone(),
                    subtitles: subtitles.clone(),
                });
            }
        }
    }
    sources
}

/// The English subtitle file: the last one marked default, else the first.
fn english_subtitle(subtitles: &Value) -> Option<String> {
    let english = |subtitle: &&Value| {
        let language = subtitle["language"].as_str().unwrap_or("");
        language == "en"
            || language == "eng"
            || language.starts_with("en-")
            || language.eq_ignore_ascii_case("english")
            || subtitle["label"].as_str().is_some_and(|label| label.starts_with("English") || label.starts_with("english"))
    };
    let candidates: Vec<&Value> = subtitles.as_array()?.iter().filter(english).collect();
    let chosen = candidates
        .iter()
        .rev()
        .find(|subtitle| subtitle["default"].as_bool() == Some(true))
        .or(candidates.first())?;
    chosen["file"].as_str().filter(|file| !file.is_empty()).map(str::to_owned)
}

/// Leading digits of a quality label such as "1080p"; 0 when there are none.
fn height(label: &str) -> u32 {
    let digits: String = label.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// A playable variant with everything IINA needs.
#[derive(Debug)]
struct Link {
    quality: u32,
    url: String,
    hls: bool,
    referer: Option<String>,
    origin: Option<String>,
    audio: Option<String>,
    subtitles: Option<String>,
}

impl Link {
    fn into_stream(self) -> Result<Stream> {
        let optional = |value: Option<String>| value.filter(|value| web_url(value).is_ok());
        Ok(Stream {
            url: web_url(&self.url)?,
            referer: optional(self.referer).unwrap_or_default(),
            origin: optional(self.origin),
            hls: self.hls,
            subtitles: optional(self.subtitles),
            audio: optional(self.audio),
        })
    }
}

/// Reads every HLS master playlist (in parallel) and expands it into its variants.
fn expand(sources: Vec<Source>) -> Vec<Link> {
    thread::scope(|scope| {
        let handles: Vec<_> = sources
            .into_iter()
            .map(|source| {
                scope.spawn(move || {
                    if !source.hls {
                        return vec![Link {
                            quality: source.quality,
                            url: source.url,
                            hls: false,
                            referer: source.referer,
                            origin: source.origin,
                            audio: None,
                            subtitles: source.subtitles,
                        }];
                    }
                    let Ok(url) = Url::parse(&source.url) else { return Vec::new() };
                    let headers: Vec<(&str, &str)> = [("Origin", &source.origin), ("Referer", &source.referer)]
                        .into_iter()
                        .filter_map(|(name, value)| Some((name, value.as_deref()?)))
                        .collect();
                    let Some(master) = fetch(&url, &headers).ok().and_then(|text| parse_master(&text, &url)) else {
                        return Vec::new();
                    };
                    master
                        .variants
                        .into_iter()
                        .map(|(quality, url)| Link {
                            quality,
                            url,
                            hls: true,
                            referer: source.referer.clone(),
                            origin: source.origin.clone(),
                            audio: master.audio.clone(),
                            subtitles: source.subtitles.clone(),
                        })
                        .collect()
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    })
}

/// Highest quality; among equal quality, prefer a link that carries subtitles.
fn best(mut links: Vec<Link>) -> Option<Link> {
    links.sort_by_key(|link| std::cmp::Reverse(link.quality)); // stable: page order breaks ties
    let top = links.first()?.quality;
    let with_subtitles = links.iter().position(|link| link.quality == top && link.subtitles.is_some());
    Some(links.swap_remove(with_subtitles.unwrap_or(0)))
}

struct Master {
    /// (height, absolute URL); a playlist without variants plays as itself.
    variants: Vec<(u32, String)>,
    audio: Option<String>,
}

fn parse_master(text: &str, base: &Url) -> Option<Master> {
    if !text.contains("#EXTM3U") {
        return None;
    }
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let absolute = |uri: &str| base.join(uri).ok().map(String::from);
    let audio_tracks = || lines.iter().filter(|line| line.starts_with("#EXT-X-MEDIA:") && line.contains("TYPE=AUDIO"));
    let audio = audio_tracks()
        .find(|line| line.contains("DEFAULT=YES"))
        .or_else(|| audio_tracks().next())
        .and_then(|line| attribute(line, "URI"))
        .and_then(absolute);
    let mut variants: Vec<(u32, String)> = lines
        .windows(2)
        .filter(|pair| pair[0].starts_with("#EXT-X-STREAM-INF:") && !pair[1].is_empty() && !pair[1].starts_with('#'))
        .filter_map(|pair| {
            let quality = attribute(pair[0], "RESOLUTION")
                .and_then(|resolution| resolution.split_once('x'))
                .map_or(0, |(_, height)| height.parse().unwrap_or(0));
            Some((quality, absolute(pair[1])?))
        })
        .collect();
    if variants.is_empty() {
        variants.push((0, base.to_string()));
    }
    Some(Master { variants, audio })
}

/// An HLS tag attribute value, unquoted.
fn attribute<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (index, _) = line
        .match_indices(name)
        .find(|(index, _)| line[..*index].ends_with([':', ',']) && line[index + name.len()..].starts_with('='))?;
    let value = &line[index + name.len() + 1..];
    match value.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => value.split(',').next(),
    }
}

// Validation: IDs and episode numbers end up in URLs; stream URLs end up in IINA arguments.

fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "Invalid show ID"
    );
    Ok(())
}

fn validate_episode(episode: &str) -> Result<()> {
    let mut parts = episode.split('.');
    let valid_part = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    ensure!(
        parts.next().is_some_and(valid_part) && parts.next().is_none_or(valid_part) && parts.next().is_none(),
        "Invalid episode number"
    );
    Ok(())
}

fn web_url(value: &str) -> Result<String> {
    let url = Url::parse(value).context("Invalid stream URL from provider")?;
    ensure!(
        matches!(url.scheme(), "https" | "http") && url.host_str().is_some() && !value.chars().any(char::is_control),
        "Provider returned a non-HTTP stream URL"
    );
    Ok(value.to_owned())
}

/// Parser for the subset of JavaScript SvelteKit (devalue) emits: object and array
/// literals, strings, numbers, `true`/`false`/`null`/`void 0`, `Array(n)`, and
/// `(function(a,b){a[0]=…;b.key=…;return …}(args))` wrappers that hoist shared values.
mod js {
    use anyhow::{bail, Context, Result};
    use serde_json::{Map, Number, Value};
    use std::collections::HashMap;

    #[derive(Clone, Debug)]
    enum Js {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Js>),
        Obj(Vec<(String, Js)>),
        /// A variable bound by an enclosing wrapper function.
        Ref(String),
    }

    enum Target {
        Whole,
        Index(usize),
        Key(String),
    }

    /// Parses the value at the start of `src`; anything after it is ignored.
    pub fn parse(src: &str) -> Result<Value> {
        let mut parser = Parser { src, pos: 0 };
        let value = parser.value().with_context(|| format!("Unreadable Miruro page data near byte {}", parser.pos))?;
        Ok(to_json(&value))
    }

    struct Parser<'a> {
        src: &'a str,
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn rest(&self) -> &'a str {
            &self.src[self.pos..]
        }

        fn peek(&mut self) -> Option<char> {
            let trimmed = self.rest().trim_start();
            self.pos = self.src.len() - trimmed.len();
            trimmed.chars().next()
        }

        fn eat(&mut self, c: char) -> bool {
            let found = self.peek() == Some(c);
            if found {
                self.pos += c.len_utf8();
            }
            found
        }

        fn expect(&mut self, c: char) -> Result<()> {
            if !self.eat(c) {
                bail!("expected `{c}`");
            }
            Ok(())
        }

        fn ident(&mut self) -> Option<String> {
            self.peek().filter(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '$'))?;
            let len = self.rest().find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))).unwrap_or(self.rest().len());
            let ident = self.rest()[..len].to_owned();
            self.pos += len;
            Some(ident)
        }

        fn value(&mut self) -> Result<Js> {
            match self.peek().context("unexpected end of data")? {
                '{' => self.object(),
                '[' => self.array(),
                quote @ ('"' | '\'') => self.string(quote).map(Js::Str),
                '(' => self.wrapper(),
                c if c == '-' || c == '.' || c.is_ascii_digit() => self.number().map(Js::Num),
                _ => {
                    let word = self.ident().context("unexpected character")?;
                    Ok(match word.as_str() {
                        "true" => Js::Bool(true),
                        "false" => Js::Bool(false),
                        "null" | "undefined" => Js::Null,
                        "void" => {
                            self.value()?;
                            Js::Null
                        }
                        "Array" => {
                            self.expect('(')?;
                            let len = if self.eat(')') { 0.0 } else { let n = self.number()?; self.expect(')')?; n };
                            Js::Arr(vec![Js::Null; len as usize])
                        }
                        "new" | "function" => bail!("unsupported `{word}` expression"),
                        _ => Js::Ref(word),
                    })
                }
            }
        }

        fn object(&mut self) -> Result<Js> {
            self.expect('{')?;
            let mut fields = Vec::new();
            while !self.eat('}') {
                let key = match self.peek() {
                    Some(quote @ ('"' | '\'')) => self.string(quote)?,
                    Some(c) if c.is_ascii_digit() => self.number()?.to_string(),
                    _ => self.ident().context("expected an object key")?,
                };
                self.expect(':')?;
                fields.push((key, self.value()?));
                if !self.eat(',') {
                    self.expect('}')?;
                    break;
                }
            }
            Ok(Js::Obj(fields))
        }

        fn array(&mut self) -> Result<Js> {
            self.expect('[')?;
            let mut items = Vec::new();
            while !self.eat(']') {
                items.push(self.value()?);
                if !self.eat(',') {
                    self.expect(']')?;
                    break;
                }
            }
            Ok(Js::Arr(items))
        }

        fn number(&mut self) -> Result<f64> {
            self.peek();
            let len = self
                .rest()
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')))
                .unwrap_or(self.rest().len());
            let number = self.rest()[..len].parse().context("invalid number")?;
            self.pos += len;
            Ok(number)
        }

        fn string(&mut self, quote: char) -> Result<String> {
            self.pos += 1;
            let mut out = String::new();
            let mut chars = self.rest().char_indices();
            while let Some((index, c)) = chars.next() {
                match c {
                    _ if c == quote => {
                        self.pos += index + 1;
                        return Ok(out);
                    }
                    '\\' => {
                        let (_, escaped) = chars.next().context("unterminated string")?;
                        match escaped {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            'b' => out.push('\u{8}'),
                            'f' => out.push('\u{c}'),
                            'v' => out.push('\u{b}'),
                            '0' => out.push('\0'),
                            'x' | 'u' => {
                                let digits = if escaped == 'x' { 2 } else { 4 };
                                let hex: String = chars.by_ref().take(digits).map(|(_, c)| c).collect();
                                let unit = u32::from_str_radix(&hex, 16).context("invalid escape")?;
                                out.push(char::from_u32(unit).unwrap_or_else(|| self.surrogate(unit, &mut chars)));
                            }
                            other => out.push(other),
                        }
                    }
                    _ => out.push(c),
                }
            }
            bail!("unterminated string")
        }

        /// Combines a UTF-16 surrogate pair (`\uD83D\uDE00`); lone surrogates become U+FFFD.
        fn surrogate(&self, high: u32, chars: &mut std::str::CharIndices<'_>) -> char {
            let mut lookahead = chars.clone();
            let low = (lookahead.next().map(|(_, c)| c) == Some('\\') && lookahead.next().map(|(_, c)| c) == Some('u'))
                .then(|| u32::from_str_radix(&lookahead.by_ref().take(4).map(|(_, c)| c).collect::<String>(), 16).ok())
                .flatten()
                .filter(|low| (0xDC00..0xE000).contains(low) && (0xD800..0xDC00).contains(&high));
            match low {
                Some(low) => {
                    *chars = lookahead;
                    char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)).unwrap_or('\u{FFFD}')
                }
                None => '\u{FFFD}',
            }
        }

        /// `(function(a,b){a[0]=…;b.k=…;return V}(x,y))`, also accepting `(function(){…})(…)`.
        fn wrapper(&mut self) -> Result<Js> {
            self.expect('(')?;
            if self.ident().as_deref() != Some("function") {
                bail!("unsupported parenthesized expression");
            }
            self.expect('(')?;
            let mut params = Vec::new();
            while !self.eat(')') {
                params.push(self.ident().context("expected a parameter name")?);
                self.eat(',');
            }
            self.expect('{')?;
            let mut statements = Vec::new();
            let result = loop {
                let name = self.ident().context("expected a statement")?;
                if name == "return" {
                    break self.value()?;
                }
                let target = if self.eat('[') {
                    let index = self.number()? as usize;
                    self.expect(']')?;
                    Target::Index(index)
                } else if self.eat('.') {
                    Target::Key(self.ident().context("expected a property name")?)
                } else {
                    Target::Whole
                };
                self.expect('=')?;
                statements.push((name, target, self.value()?));
                self.eat(';');
            };
            self.eat(';');
            self.expect('}')?;
            let closed_early = self.eat(')');
            self.expect('(')?;
            let mut args = Vec::new();
            while !self.eat(')') {
                args.push(self.value()?);
                self.eat(',');
            }
            if !closed_early {
                self.expect(')')?;
            }

            let mut scope: HashMap<String, Js> = params.into_iter().zip(args.into_iter().chain(std::iter::repeat(Js::Null))).collect();
            for (name, target, value) in statements {
                let slot = scope.entry(name).or_insert(Js::Null);
                match target {
                    Target::Whole => *slot = value,
                    Target::Index(index) => {
                        if !matches!(slot, Js::Arr(_)) {
                            *slot = Js::Arr(Vec::new());
                        }
                        if let Js::Arr(items) = slot {
                            if items.len() <= index {
                                items.resize(index + 1, Js::Null);
                            }
                            items[index] = value;
                        }
                    }
                    Target::Key(key) => {
                        if !matches!(slot, Js::Obj(_)) {
                            *slot = Js::Obj(Vec::new());
                        }
                        if let Js::Obj(fields) = slot {
                            fields.retain(|(existing, _)| *existing != key);
                            fields.push((key, value));
                        }
                    }
                }
            }
            Ok(bind(&result, &scope, 0))
        }
    }

    /// Substitutes this wrapper's variables; unknown names stay for an outer wrapper.
    fn bind(value: &Js, scope: &HashMap<String, Js>, depth: usize) -> Js {
        match value {
            Js::Ref(name) => match scope.get(name) {
                // Depth bounds self-referencing data instead of recursing forever.
                Some(bound) if depth < 32 => bind(bound, scope, depth + 1),
                Some(_) => Js::Null,
                None => value.clone(),
            },
            Js::Arr(items) => Js::Arr(items.iter().map(|item| bind(item, scope, depth)).collect()),
            Js::Obj(fields) => Js::Obj(fields.iter().map(|(key, item)| (key.clone(), bind(item, scope, depth))).collect()),
            other => other.clone(),
        }
    }

    fn to_json(value: &Js) -> Value {
        match value {
            Js::Null | Js::Ref(_) => Value::Null,
            Js::Bool(b) => Value::Bool(*b),
            Js::Num(n) => Number::from_f64(*n).map_or(Value::Null, Value::Number),
            Js::Str(s) => Value::String(s.clone()),
            Js::Arr(items) => Value::Array(items.iter().map(to_json).collect()),
            Js::Obj(fields) => Value::Object(fields.iter().map(|(k, v)| (k.clone(), to_json(v))).collect::<Map<_, _>>()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn hoisted_values_and_arguments_are_bound() {
            let src = r#"(function(a,b,c){a[1]={x:"\u00e9\uD83D\uDE00"};b.k=c;return [{list:a,obj:b,gone:void 0,n:-1.5e1,f:.5}]}(Array(2),{},"arg")) trailing"#;
            assert_eq!(
                parse(src).unwrap(),
                json!([{"list": [null, {"x": "é😀"}], "obj": {"k": "arg"}, "gone": null, "n": -15.0, "f": 0.5}])
            );
        }

        #[test]
        fn unsupported_syntax_is_an_error_not_a_guess() {
            assert!(parse("{a:new Date(0)}").is_err());
            assert!(parse("[1,2").is_err());
            assert!(parse(r#"{"k":"unterminated}"#).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = include_str!("fixtures/miruro_search.html");
    const WATCH: &str = include_str!("fixtures/miruro_watch.html");
    const MASTER: &str = include_str!("fixtures/master.m3u8");

    #[test]
    fn search_page_yields_shows_with_ids() {
        let shows = parse_search(SEARCH).unwrap();
        let frieren = &shows[0];
        assert_eq!(frieren.id, "wHWR9m4VQ8GLW4GP9_ZTblQXn9f0phB8");
        assert_eq!(frieren.title, "Frieren: Beyond Journey’s End");
        assert_eq!((frieren.anilist_id, frieren.mal_id), (Some(154587), Some(52991)));
        assert!(shows.len() > 10 && shows.iter().all(|show| !show.title.is_empty()));
    }

    #[test]
    fn watch_page_yields_sorted_episode_numbers() {
        let numbers: Vec<String> = parse_episodes(WATCH).unwrap().into_iter().map(|e| e.number).collect();
        assert_eq!(numbers.len(), 28);
        assert_eq!((numbers[0].as_str(), numbers[27].as_str()), ("1", "28"));
    }

    #[test]
    fn sources_follow_track_order_and_pick_english_subtitles() {
        let tracks = episode_tracks(WATCH, "1").unwrap();
        assert!(episode_tracks(WATCH, "2").is_err(), "a page for episode 1 must not serve episode 2");
        let ssub = track_sources(&tracks, "ssub");
        assert!(!ssub.is_empty() && ssub.iter().all(|source| source.hls));
        assert!(ssub.iter().any(|source| source.subtitles.as_deref().is_some_and(|s| s.ends_with(".jpeg"))));
        assert_eq!(ssub[0].origin.as_deref(), Some("https://ultracloud.cc"));
        assert!(!track_sources(&tracks, "dub").is_empty());
        assert!(track_sources(&tracks, "raw").is_empty());
    }

    #[test]
    fn master_playlist_gives_absolute_variants_and_default_audio() {
        let base = Url::parse("https://drift-72.fernecho.top/m/master.m3u8?token=1").unwrap();
        let master = parse_master(MASTER, &base).unwrap();
        assert_eq!(master.variants.iter().map(|(height, _)| *height).collect::<Vec<_>>(), [1080, 480]);
        assert!(master.variants.iter().all(|(_, url)| url.starts_with("https://")));
        assert!(master.audio.as_deref().is_some_and(|url| url.starts_with("https://drift-72.fernecho.top/m/")));
        let relative = parse_master("#EXTM3U\n#EXT-X-STREAM-INF:RESOLUTION=640x360\nlow/index.m3u8\n", &base).unwrap();
        assert_eq!(relative.variants, [(360, "https://drift-72.fernecho.top/m/low/index.m3u8".to_owned())]);
        assert!(parse_master("<html>", &base).is_none());
    }

    #[test]
    fn best_link_prefers_quality_then_subtitles() {
        let link = |quality, subtitles: Option<&str>| Link {
            quality,
            url: format!("https://v.test/{quality}"),
            hls: true,
            referer: None,
            origin: None,
            audio: None,
            subtitles: subtitles.map(str::to_owned),
        };
        let chosen = best(vec![link(480, Some("s")), link(1080, None), link(1080, Some("https://s.test/en.vtt"))]).unwrap();
        assert_eq!((chosen.quality, chosen.subtitles.as_deref()), (1080, Some("https://s.test/en.vtt")));
        assert_eq!(best(vec![link(720, None), link(1080, None)]).unwrap().quality, 1080);
        assert!(best(Vec::new()).is_none());
    }

    #[test]
    fn untrusted_ids_and_urls_are_rejected() {
        assert!(validate_id("wHWR9m4VQ8GLW4GP9_ZTblQXn9f0phB8").is_ok());
        for bad in ["", "../bad", "a/b", "a b", "a?ep=2"] {
            assert!(validate_id(bad).is_err(), "{bad}");
        }
        assert!(validate_episode("1.5").is_ok() && validate_episode("1.*").is_err());
        assert!(web_url("file:///etc/passwd").is_err() && web_url("https://v.test/a\nb").is_err());
    }
}
