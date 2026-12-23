# Nyaaminal ฅ(^ω^ฅ)

Nyaaminal is a Rust TUI anime client featuring a native episode scraper, 
direct Kitty graphics artwork with half-block fallback, 
AniList/AniZip metadata (Kitsu fallback), AniList tracking, intro and outro
skipping, and real-time playback telemetry from IINA or mpv.

Licensed under GPL-3.0-or-later.

## Requires a video player
[IINA](https://iina.io/) or [mpv](https://mpv.io/) on macOS, mpv on Linux.

## Showcase

| Home | Search Results |
| :---: | :---: |
| ![Nyaaminal Home](.assets/preview-home.png) | ![Nyaaminal Search Results](.assets/preview-results.png) |

| Episodes & Preview | Now Playing (IINA) |
| :---: | :---: |
| ![Nyaaminal Episodes and Preview](.assets/preview-episodes.png) | ![Nyaaminal Now Playing](.assets/preview-playing.png) |

## Install on macOS

Nyaaminal plays through [IINA](https://iina.io/), installed in `/Applications` or
`~/Applications`. Without IINA it uses mpv.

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

## Install on Linux

Install mpv from your distribution, then download
`nyaaminal-linux-x86_64.tar.gz` or `nyaaminal-linux-aarch64.tar.gz` from the
[latest release](https://github.com/lucentxo/Nyaaminal/releases/latest):

```sh
tar xzf nyaaminal-linux-x86_64.tar.gz
sudo mv nyaaminal /usr/local/bin/
```

The binary is static and runs on any distribution. Flatpak and Snap builds of
mpv are not supported, because their sandbox hides the control socket.

## From source

Requires Rust/Cargo.

```sh
cargo install --git https://github.com/lucentxo/Nyaaminal
```

Or from a clone: `cargo run --release`.

## Usage

### Controls

| Screen | Keys |
| --- | --- |
| Search | Type a title, `Enter` or click **Search** to search, `Ctrl-U` to clear |
| Results / Episodes | Arrows, `j`/`k`, scroll, or click to select; `Enter` or click again to open |
| Episodes | `d` or click **SUB/DUB** switches audio track |
| Now Playing | `Space` pauses, `Left`/`Right` seeks 10 seconds, `n`/`p` changes episode |
| Now Playing | `Enter` skips the current intro, outro or recap |
| Details | `s` toggles spoiler mode (synopses shown by default), `r` retries failed requests |
| Navigation | `Esc` goes back, `/` returns to search, `q` quits outside search |
| Anywhere | `Ctrl-C` quits, `F2` / click toggles motion, `F3` / click cycles artwork protocol, `F4` / click cycles themes (`Shift-F4` goes back), `F5` / click toggles Discord presence, `F6` / click toggles auto-skip (off by default), `F7` / click opens AniList login |

Use `nyaaminal --no-motion` or set `REDUCE_MOTION=1` to disable animation.
Ghostty, Kitty, and iTerm2 support real artwork through terminal graphics.
Other terminals fall back to colored Unicode half-blocks; force that mode with
`NYAAMINAL_HALFBLOCKS=1`.

Inside tmux, artwork is forwarded to the outer terminal (Nyaaminal turns on tmux's
`allow-passthrough` for its pane). This needs an outer terminal that honors tmux
passthrough, such as Kitty, Ghostty or iTerm2; elsewhere Nyaaminal falls back to
half-blocks after a short startup check.

### Settings

Theme, auto-skip and Discord presence are remembered in
`~/.config/nyaaminal/config.json` (or under `$XDG_CONFIG_HOME`).

Dark themes: `nyaa`, `catppuccin`, `gruvbox`, `nord`, `rose-pine`, `dracula`,
`everforest`, `kanagawa`, `solarized`, `monokai`, `synthwave`, `matrix` and
`mono`. Light themes: `latte`, `sakura` and `paper`.

`NYAAMINAL_PLAYER=mpv` or `NYAAMINAL_PLAYER=iina` chooses the player.

### AniList tracking

`F7` opens AniList in your browser; approve access, paste the token into
Nyaaminal and press `Enter`. After that, an episode is saved to your list once
you pass 85% of it, watched episodes are marked `✓`, and opening a show selects
the first episode you have not seen. Progress never moves backwards, and shows
you already completed are left alone. To log out, press `F7`, then `Enter`.

### Discord presence

Off until you press `F5`. While an episode plays, Discord then shows its title,
number, cover and remaining time. Needs the Discord desktop app.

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

Intro, outro and recap times come from the community
[AniSkip](https://aniskip.com/) database; not every episode has them.

Nyaaminal launches its own player process with a private local mpv IPC socket.
Progress, duration, and pause state come from the player, not elapsed-time
estimates. Leaving playback or quitting Nyaaminal stops only the process it
launched; other player windows are not controlled.

### Checks

```sh
cargo test
nyaaminal --smoke frieren
nyaaminal --resolve SHOW_ID EPISODE
nyaaminal --smoke-player /absolute/path/to/local-media.mp4
```

## Coming soon

- VLC fallback
- Android support (full)
- Windows and iOS support (very beta)
- Skip filler episodes
- GUI?
