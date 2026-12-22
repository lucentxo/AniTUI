# Nyaaminal ฅ(^ω^ฅ)

Nyaaminal is a Rust TUI anime client featuring a native episode scraper, 
direct Kitty graphics artwork with half-block fallback, 
AniList/AniZip metadata (Kitsu fallback), and real-time IINA 
playback telemetry.

Licensed under GPL-3.0-or-later.

## REQUIRES IINA (https://iina.io/)
mpv and VLC fallback coming soon.

## Showcase

| Home | Search Results |
| :---: | :---: |
| ![Nyaaminal Home](.assets/preview-home.png) | ![Nyaaminal Search Results](.assets/preview-results.png) |

| Episodes & Preview | Now Playing (IINA) |
| :---: | :---: |
| ![Nyaaminal Episodes and Preview](.assets/preview-episodes.png) | ![Nyaaminal Now Playing](.assets/preview-playing.png) |

## Install on macOS

Nyaaminal plays through [IINA](https://iina.io/), installed in `/Applications` or
`~/Applications`.

### Homebrew (recommended)

```sh
brew install --cask iina
brew install lucentxo/nyaaminal/nyaaminal
nyaaminal
```

Update with `brew upgrade nyaaminal`. The binary is universal (Apple Silicon and
Intel).

### Manual download

Download `nyaaminal-macos-universal.tar.gz` from the
[latest release](https://github.com/lucentxo/Nyaaminal/releases/latest), then:

```sh
tar xzf nyaaminal-macos-universal.tar.gz
xattr -d com.apple.quarantine nyaaminal  # allow the unnotarized binary to run
sudo mkdir -p /usr/local/bin && sudo mv nyaaminal /usr/local/bin/
```

It is not notarized by Apple, which does not matter for Homebrew
installs: macOS only blocks unsigned programs that were downloaded through a
browser.

### From source

Requires Rust/Cargo.

```sh
cargo install --git https://github.com/lucentxo/Nyaaminal
```

Or from a clone: `cargo run --release`.

### Controls

| Screen | Keys |
| --- | --- |
| Search | Type a title, `Enter` or click **Search** to search, `Ctrl-U` to clear |
| Results / Episodes | Arrows, `j`/`k`, scroll, or click to select; `Enter` or click again to open |
| Episodes | `d` or click **SUB/DUB** switches audio track |
| Now Playing | `Space` pauses, `Left`/`Right` seeks 10 seconds, `n`/`p` changes episode |
| Details | `s` toggles spoiler mode (synopses shown by default), `r` retries failed requests |
| Navigation | `Esc` goes back, `/` returns to search, `q` quits outside search |
| Anywhere | `Ctrl-C` quits, `F2` / click toggles motion, `F3` / click cycles artwork protocol |

Use `nyaaminal --no-motion` or set `REDUCE_MOTION=1` to disable animation.
Ghostty, Kitty, and iTerm2 support real artwork through terminal graphics.
Other terminals fall back to colored Unicode half-blocks; force that mode with
`NYAAMINAL_HALFBLOCKS=1`.

Inside tmux, artwork is forwarded to the outer terminal (Nyaaminal turns on tmux's
`allow-passthrough` for its pane). This needs an outer terminal that honors tmux
passthrough, such as Kitty, Ghostty or iTerm2; elsewhere Nyaaminal falls back to
half-blocks after a short startup check.

### Streams, metadata and playback

Search results, episode lists and streams come from [Miruro](https://miruro.cx/).
If Cloudflare blocks those requests, Nyaaminal retries them through
[curl-impersonate](https://github.com/lexiforest/curl-impersonate) when it is
installed.

Public [AniList](https://anilist.co/) metadata, cover artwork, and episode
titles/thumbnails require no API key, paired with [AniZip](https://api.ani.zip/)
(and [Kitsu](https://kitsu.io/) fallback) for episode synopses, air dates,
ratings, and runtimes. Metadata failures never prevent stream playback.
Synopses are shown by default; press `s` to toggle spoiler mode.

Nyaaminal launches its own IINA process with a private local mpv IPC socket.
Progress, duration, and pause state come from IINA, not elapsed-time estimates.
Leaving playback or quitting Nyaaminal stops only the IINA process it launched;
unrelated IINA windows are not controlled.

### Checks

```sh
cargo test
nyaaminal --smoke frieren
nyaaminal --resolve SHOW_ID EPISODE
nyaaminal --smoke-player /absolute/path/to/local-media.mp4
```

## Coming soon

- AniList tracking
- Themes
- mpv and VLC fallback
- Linux and Android support (full)
- Windows and iOS support (very beta)
- Discord Rich Presence
- Skip intro, outro, filler and recaps (optional auto-skip)
- GUI?
