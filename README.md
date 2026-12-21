# Aurora. Based on Aura.

**Aurora. Based on Aura.**

Aurora is an unofficial cross-platform Rust + egui port of [Aura](https://github.com/adrbn/aura) by [adrbn](https://github.com/adrbn), made so Aura can be used beyond Apple devices. It has its own name and icon and is not the official Aura application.

- Official Aura project: https://github.com/adrbn/aura
- Aurora source: https://github.com/noanGit/aura-crossplatform/tree/aurora

Aurora is not affiliated with or endorsed by the Aura project. Please report bugs and support questions about Aura itself to the [official repository](https://github.com/adrbn/aura).

## Build & run

```sh
cargo build --release
./target/release/aurora
```

Requirements: Rust 1.85+, Vulkan driver, a working audio output (CPAL/PipeWire/PulseAudio/ALSA for rodio playback).

The renderer is forced to wgpu's Vulkan backend (`Backends::VULKAN`) with vsync present mode.

## Structure

- `src/model.rs` — Subsonic/OpenSubsonic data types, config, lyrics, routes.
- `src/state.rs` — `App`/`UiState`, backend message channel types.
- `src/api.rs` — blocking Subsonic HTTP client, cover/stream downloads, LRCLIB lyrics, play history.
- `src/audio.rs` — rodio audio engine (MP3/FLAC/WAV via symphonia) with streaming download cache, varispeed pitch and 5-band peaking equalizer.
- `src/discover.rs` — deterministic "Made For You" mix generator.
- `src/config.rs` — config/secrets persistence and atomic writes.
- `src/theme.rs`, `src/widgets.rs`, `src/images.rs` — dark Aurora theme, aurora/grid background, Vavin Condensed headings, embedded icons and rounded cover cache.
- `src/pages_library.rs` — Home, Songs, Albums, Artists, Favorites, Playlists, Search, Details, Made For You, Wrapped, Radar.
- `src/pages_special.rs` — Settings and Downloads pages.
- `src/chrome.rs` — Sidebar, search suggestions, player bar, queue/lyrics pane.
- `src/overlays.rs` — Fullscreen Now Playing (blurred-cover linear-light backdrop, synced lyrics), context menus, Share / Track Info / playlist modals and pitch tuner.
- `assets/` — fonts, icons and the original Aurora app icon, embedded at compile time via `build.rs`.

Features: resumable downloads (`downloads.json`, `Artist - Title.ext`), Radar with cached store and live Deezer refresh, previews and hide/unfollow, local listening history for Wrapped, ReplayGain, Last.fm, Gemini and File Browser sign-in checks, native MPRIS2 (`org.mpris.MediaPlayer2.aurora`, works with `playerctl --player=aurora`), Discord Rich Presence IPC (disabled with Incognito Mode), gapless crossfade, varispeed pitch, 5-band peaking EQ, and window geometry/fullscreen persistence.
