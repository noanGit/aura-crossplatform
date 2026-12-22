<p align="center">
  <img src="assets/appicon/aurora_256.png" alt="Aurora app icon" width="120" height="120" />
</p>

<h1 align="center">Aurora</h1>

<p align="center">
  <strong>Unofficial Linux &amp; Windows port of Aura — your self-hosted music, on your desktop.</strong><br/>
  <sub>Lossless streaming from Navidrome / Subsonic, synced lyrics, Made For You mixes, Release Radar and offline downloads.</sub>
</p>

<p align="center">
  <a href="https://github.com/adrbn/aura"><img src="https://img.shields.io/badge/Aura-unofficial%20port-121212" alt="Unofficial port of Aura" /></a>
  <a href="https://github.com/noanGit/aura-crossplatform/releases/latest"><img src="https://img.shields.io/badge/status-beta-FFB020" alt="Beta" /></a>
  <a href="https://github.com/noanGit/aura-crossplatform/releases/latest"><img src="https://img.shields.io/badge/Platform-Linux%20%7C%20Windows-0078D4" alt="Platform: Linux and Windows" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.85%2B-000000?logo=rust&logoColor=white" alt="Rust 1.85+" /></a>
  <a href="https://github.com/emilk/egui"><img src="https://img.shields.io/badge/UI-egui%200.32-FF2E54" alt="egui 0.32" /></a>
  <a href="https://wgpu.rs/"><img src="https://img.shields.io/badge/Renderer-wgpu%2025-7B61FF" alt="wgpu 25" /></a>
  <a href="https://www.navidrome.org/"><img src="https://img.shields.io/badge/Server-Navidrome%20%2F%20Subsonic-1B9AAA" alt="Navidrome / Subsonic" /></a>
  <a href="https://github.com/noanGit/aura-crossplatform/releases/latest"><img src="https://img.shields.io/github/v/release/noanGit/aura-crossplatform?label=release&color=FF2E54" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue" alt="License: GPL-3.0" /></a>
</p>

<p align="center">
  <img src="docs/screenshots/banner.webp" alt="Aurora — unofficial Linux and Windows port of Aura" width="900" />
</p>

---

**Aurora** is an **UNOFFICIAL Linux and Windows port of [Aura](https://github.com/adrbn/aura)**, the macOS / Apple-platform music client for Navidrome and Subsonic. It is built in Rust with egui and wgpu, and is made under the conditions offered by the developer of the official Aura application, [adrbn](https://github.com/adrbn). Aurora is not endorsed or developed by the Aura project.

- **Official Aura repository:** https://github.com/adrbn/aura
- **Aurora source:** https://github.com/noanGit/aura-crossplatform
- **Downloads:** https://github.com/noanGit/aura-crossplatform/releases
- **Privacy policy:** [PRIVACY.md](PRIVACY.md)

> **Beta:** Aurora is currently in **beta**. The final look, interface, features and behaviour may differ in future releases.

<p align="center">
  <img src="docs/screenshots/home.webp" alt="Aurora Home with recently added albums and favorite artists" width="850" />
</p>

<p align="center">
  <img src="docs/screenshots/now-playing.webp" alt="Now Playing fullscreen view with synchronized lyrics" width="850" />
</p>

<p align="center">
  <img src="docs/screenshots/made-for-you.webp" alt="Made For You mixes built from listening history" width="850" />
</p>

<p align="center">
  <img src="docs/screenshots/search.webp" alt="Search results across artists, albums and songs" width="850" />
</p>

<p align="center">
  <img src="docs/screenshots/album.webp" alt="Album view with release metadata and track list" width="850" />
</p>

<p align="center"><sub>Screenshots use a local demo library with real-world album metadata and artwork. Album artwork and music belong to their respective owners.</sub></p>

---

## What it does

Aurora plays the music on your own server. Point it at **Navidrome**, or any server that speaks the **Subsonic / OpenSubsonic API**, and your library is on Linux and Windows: streamed in its original quality, with lyrics in time, mixes built from what you actually play, a Radar of new releases from your artists, and everything you download still there with no signal.

> **Aurora is a client, not a music service.** Point it at a Navidrome or Subsonic-compatible server you own or have access to. It plays your library; it doesn't host, provide or find music for you.

---

## Features

* **Aurora-style desktop UI** — dark canvas with an aurora glow background, Vavin Condensed headings, rounded cover art and glass panels, plus **Dark / Light / System** themes and accent colors. Linux gets a macOS-style custom title bar; Windows keeps the native title bar synced to the app theme.
* **Your server, everywhere** — connect to Navidrome or any Subsonic API 1.16.1 server, save multiple servers with friendly names, ping and switch between them, and browse only the music folders you choose.
* **Lossless, with a real equalizer** — stream in lossless/original quality, or 320, 192 or 128 kbps. Five peaking EQ bands from **60 Hz to 14 kHz**, 15 presets plus Custom, ReplayGain, and varispeed pitch tuning from **−6 to +6 semitones**.
* **Synchronized lyrics** — LRCLIB lyrics cached locally, a lyrics side pane, a fullscreen Now Playing overlay over a blurred cover backdrop, and a timing offset for Bluetooth / headphone lag.
* **Made For You** — time-of-day, mood (Chill, Focus, Feel Good, Energy), genre and New Discoveries mixes built from your listening and library. Choose genres to include or leave out, set 25 / 50 / 100 songs per mix, and regenerate mixes any time.
* **Wrapped** — your year and month in music from local listening history, with top songs, artists, albums and genres; optionally pinned to Home.
* **Release Radar** — new releases from artists you play most, backed by a cached store with live Deezer refresh. Tracks already on your server play in full; the rest play as 30-second previews. Hide releases and unfollow artists from Radar.
* **Queue & playback** — Play Next, Add to Queue, Start Radio and Instant Mix; shuffle; repeat off / all / one; gapless-style transitions or a 3 / 6 / 9 / 12-second crossfade; configurable play/pause fade; scrobbling to your server.
* **Downloads & offline mode** — resumable downloads, pause / resume / cancel / retry, per-item delete and Delete All. Pick **128 / 256 / 320 kbps MP3** or original lossless for downloads, and use Offline Mode to play downloaded songs only.
* **Search & library** — fast sidebar search with suggestions, results grouped by artists, albums and songs, and row play buttons; Home shelves for favorites, recently added, recently played, frequently played and random albums; Songs, Albums, Artists, Favorites, Playlists, Downloads and Settings pages.
* **Playlists, ratings & favorites** — star songs, albums and artists, rate songs from 1 to 5, create, rename and delete playlists, and add songs to playlists from any track menu.
* **Sharing & song info** — share songs, albums and artists to Spotify, Apple Music, YouTube Music, Deezer, Yandex Music or a universal link; copy song links; inspect codec, bitrate, path, IDs and current playback format in Track Info.
* **Linux integration** — custom macOS-style title bar with traffic-light window controls, drag, double-click maximize and resize edges; native **MPRIS2** (`org.mpris.MediaPlayer2.aurora`, works with `playerctl --player=aurora`); X11 and Wayland; Vulkan rendering; AppImage self-updates.
* **Windows integration** — single standalone `.exe` with no installer, Direct3D 12 rendering with Vulkan fallback, WASAPI audio via CPAL, native title bar theme sync, Discord Rich Presence over named pipes, and self-updates with SHA-256 verification.
* **Discord Rich Presence** — shows the current track, artist, playback state and album art (resolved through OpenSubsonic `getAlbumInfo2`, with Last.fm fallback). Disabled in Incognito Mode.
* **Extra settings** — Last.fm, Google Gemini and File Browser sign-in / key checks; cache size controls; Home title style, section order and stats toggle; Small / Medium / Large covers; window geometry and fullscreen persistence.

---

## Installation & Getting Started

### 1. Linux AppImage (recommended)

Download `aurora-linux.appimage` from the [Releases](https://github.com/noanGit/aura-crossplatform/releases/latest) page:

```sh
chmod +x aurora-linux.appimage
./aurora-linux.appimage
```

The AppImage is self-contained. When launched as an AppImage it can update itself from GitHub Releases.

### 2. Windows portable executable (recommended)

Download `aurora-windows-x86_64.exe` from [Releases](https://github.com/noanGit/aura-crossplatform/releases/latest), put it in any folder and run it. No installer, runtime or extra dependencies are required.

Release builds are currently unsigned, so Windows SmartScreen may show a warning. You can compare your download with the SHA-256 checksum listed on the release. Windows 11 Smart App Control may require a signed binary.

### First launch

1. Enter your server URL, username and password.
2. Aurora checks the connection, then loads Home, playlists and your library in the background.
3. Configure downloads, quality, equalizer, lyrics, Discord Rich Presence, appearance and music folders in **Settings**.

Local data uses `~/.config/aurora`, `~/.local/share/aurora` and `~/.cache/aurora` on Linux, and `%AppData%\aurora` / `%LocalAppData%\aurora` on Windows. Legacy `aura` folders are migrated automatically on first launch.

---

## Build from source

### Prerequisites

* Rust **1.85+** (edition 2024)
* A working audio output (PipeWire / PulseAudio / ALSA on Linux, WASAPI on Windows)
* A GPU supported by wgpu (Vulkan on Linux; Direct3D 12 or Vulkan on Windows)
* On Linux: the usual X11 / Wayland libraries and audio development packages for the Rust crates

### Build and run

```sh
git clone https://github.com/noanGit/aura-crossplatform.git
cd aura-crossplatform

cargo build --release
./target/release/aurora
```

### Cross-compile Windows from Linux

With `mingw-w64-gcc` and the Rust `x86_64-pc-windows-gnu` target:

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The executable is written to `target/x86_64-pc-windows-gnu/release/aurora.exe`.

---

## Architecture & Tech Stack

* **Language:** Rust 1.85+ (edition 2024)
* **UI:** egui 0.32 + eframe, custom Aurora dark/light themes, Vavin Condensed headings, embedded PNG icons and rounded cover cache
* **Rendering:** wgpu 25 — Vulkan on Linux; Direct3D 12 with Vulkan fallback on Windows; vsync present mode
* **Audio:** rodio + CPAL, MP3 / FLAC / WAV decoding, varispeed pitch, fades, crossfade and a 5-band peaking equalizer
* **Backend:** Subsonic / OpenSubsonic REST 1.16.1 with blocking `reqwest` + rustls, resumable HTTP Range downloads, local API/cover/audio caches
* **Metadata & extras:** LRCLIB lyrics, Deezer public catalogue for Radar and artwork, GitHub Releases API for self-updates
* **Integrations:** Discord Rich Presence (Unix socket on Linux, Win32 named pipes on Windows), native MPRIS2 on Linux via `zbus`, Windows helpers via `windows-sys`

<details>
<summary><b>Project layout</b></summary>

- `src/app.rs`, `src/main.rs` — app shell, startup, viewport/renderer setup, theme sync and welcome screen.
- `src/model.rs` — Subsonic/OpenSubsonic data types, config, lyrics, routes and legacy-path migration.
- `src/state.rs` — `App` / `UiState`, backend message types, dialogs and menus.
- `src/api.rs` — blocking Subsonic HTTP client, cover/stream downloads, LRCLIB lyrics and listening history.
- `src/audio.rs` — rodio audio engine, streaming cache, fades, pitch and 5-band peaking EQ.
- `src/discover.rs` — deterministic Made For You mix generator.
- `src/config.rs` — config/secrets persistence and atomic writes.
- `src/theme.rs`, `src/widgets.rs`, `src/images.rs` — themes, aurora/grid background, Vavin headings, embedded icons and rounded cover cache.
- `src/chrome.rs` — sidebar, search suggestions, player bar, queue and lyrics panes.
- `src/pages_library.rs` — Home, Songs, Albums, Artists, Favorites, Playlists, Search, Details, Made For You, Wrapped and Radar.
- `src/pages_special.rs` — Settings and Downloads pages.
- `src/overlays.rs` — fullscreen Now Playing, context menus, Share / Track Info / Add to Playlist modals, pitch tuner and update modal.
- `src/titlebar.rs` — Linux macOS-style custom title bar and resize handles.
- `src/discord.rs`, `src/mpris.rs` — Discord Rich Presence and Linux MPRIS2 integrations.
- `src/platform.rs` — cross-platform external URL/folder opening.
- `src/updater.rs` — self-updater for Windows `.exe` and Linux AppImage.
- `src/splash.rs` — startup splash screen.
- `assets/` — fonts, icons and the original Aurora app icon, embedded at compile time via `build.rs`.

</details>

---

## Disclaimer

* **Aurora is an UNOFFICIAL port** of the macOS / Apple-platform [Aura](https://github.com/adrbn/aura) application for Linux and Windows, made under the conditions offered by the developer of the official application. It is not the official Aura application and is not published by the Aura developer. Official Aura is maintained separately by [adrbn](https://github.com/adrbn).
* Aura, its name, design and original assets belong to [adrbn](https://github.com/adrbn). Aurora has its own name and icon. Please report bugs and support questions about Aura itself to the [official Aura repository](https://github.com/adrbn/aura).
* Aurora is a client, not a music service. You need a Navidrome or Subsonic-compatible server that you own or have access to; Aurora does not host, provide or find music.
* Aurora is not affiliated with or endorsed by Navidrome, Subsonic, Apple, Deezer, LRCLIB, Last.fm, Google, Discord or any other third-party service. All trademarks belong to their respective owners.
* Screenshots in this README use a local demo library with real album metadata and artwork. Album covers and music belong to their respective artists and labels.

---

## Contributors & Credits

* [adrbn](https://github.com/adrbn) — author and designer of the original [Aura](https://github.com/adrbn/aura). All credit for the original application, its design and its features belongs to adrbn.
* [noanGit](https://github.com/noanGit) — Aurora port and maintainer.
* Built with [Rust](https://www.rust-lang.org/), [egui / eframe](https://github.com/emilk/egui), [wgpu](https://wgpu.rs/), [rodio](https://github.com/RustAudio/rodio), [reqwest](https://github.com/seanmonstar/reqwest), [zbus](https://github.com/dbus2/zbus) and [windows-sys](https://github.com/microsoft/windows-rs).
* Fonts and embedded assets are documented in [`assets/`](assets/); Vavin Condensed is used for headings under the SIL Open Font License 1.1.

---

## License

Aurora is free software distributed under the [GNU General Public License v3.0](LICENSE). All modifications and derivative works must remain open-source under the same license. See [PRIVACY.md](PRIVACY.md) for how Aurora handles local data and network requests.
