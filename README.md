# AniTUI

An animated Rust terminal interface for the `ani-cli` resolver, with an
ASCII gradient home page, drifting background particles, anime search, show and
episode previews with cover artwork and episode thumbnails, and a live IINA
Now Playing companion screen. This fork retains `ani-cli`'s GPL-3.0 license and
upstream attribution.

## Showcase

| Home | Search Results |
| :---: | :---: |
| ![AniTUI Home](.assets/preview-home.png) | ![AniTUI Search Results](.assets/preview-results.png) |

| Episodes & Preview | Now Playing (IINA) |
| :---: | :---: |
| ![AniTUI Episodes and Preview](.assets/preview-episodes.png) | ![AniTUI Now Playing](.assets/preview-playing.png) |

## Install on macOS

AniTUI plays through [IINA](https://iina.io/), installed in `/Applications` or
`~/Applications`. `sh` and `curl` ship with macOS.

### Homebrew (recommended)

```sh
brew install --cask iina
brew install lucentxo/anitui/anitui
anitui
```

Update with `brew upgrade anitui`. The binary is universal (Apple Silicon and
Intel). It is not notarized by Apple, which does not matter for Homebrew
installs: macOS only blocks unsigned programs that were downloaded through a
browser.

### Manual download

Download `anitui-macos-universal.tar.gz` from the
[latest release](https://github.com/lucentxo/AniTUI/releases/latest), then:

```sh
tar xzf anitui-macos-universal.tar.gz
xattr -d com.apple.quarantine anitui  # allow the unnotarized binary to run
sudo mkdir -p /usr/local/bin && sudo mv anitui /usr/local/bin/
```

### From source

Requires Rust/Cargo.

```sh
cargo install --git https://github.com/lucentxo/AniTUI
```

Or from a clone: `cargo run --release`.

The provider script is embedded in the executable; it does not require a separate
`ani-cli` installation or `fzf`. Provider changes or Cloudflare blocking may require
an upstream resolver update or `curl-impersonate`.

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

Use `anitui --no-motion` or set `REDUCE_MOTION=1` to disable animation.
Ghostty, Kitty, and iTerm2 support real artwork through terminal graphics.
Other terminals fall back to colored Unicode half-blocks; force that mode with
`ANITUI_HALFBLOCKS=1`.

Inside tmux, artwork is forwarded to the outer terminal (AniTUI turns on tmux's
`allow-passthrough` for its pane). This needs an outer terminal that honors tmux
passthrough, such as Kitty, Ghostty or iTerm2; elsewhere AniTUI falls back to
half-blocks after a short startup check.

### Metadata and playback

Public [AniList](https://anilist.co/) metadata, cover artwork, and episode
titles/thumbnails require no API key, paired with [AniZip](https://api.ani.zip/)
(and [Kitsu](https://kitsu.io/) fallback) for episode synopses, air dates,
ratings, and runtimes. Metadata failures never prevent stream playback.
Synopses are shown by default; press `s` to toggle spoiler mode.

AniTUI launches its own IINA process with a private local mpv IPC socket.
Progress, duration, and pause state come from IINA, not elapsed-time estimates.
Leaving playback or quitting AniTUI stops only the IINA process it launched;
unrelated IINA windows are not controlled.

### Checks

```sh
cargo test
anitui --smoke frieren
anitui --resolve SHOW_ID EPISODE
anitui --smoke-player /absolute/path/to/local-media.mp4
```

### Releasing

Bump `version` in `Cargo.toml`, commit, then push a matching tag:

```sh
git tag v0.1.1 && git push origin v0.1.1
```

The release workflow builds the universal binary and publishes it with its
SHA-256. Point the formula in
[lucentxo/homebrew-anitui](https://github.com/lucentxo/homebrew-anitui) at the
new version and checksum.

The inherited `ani-cli -U` self-updater is disabled because it would overwrite
fork changes with upstream code.
