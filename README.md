# Aurora — Rust + egui (wgpu / Vulkan)

Rust + egui rewrite of the Go + Gio Aura Crossplatform client (Aurora, based on Aura) using Rust, egui 0.32 and
wgpu with the Vulkan backend. The UI is modelled after the existing Gio client (`../aura-crossplatform/linux`)
and reuses its embedded fonts/icons, config/secrets layout (`~/.config/aura`, `~/.local/share/aura`,
`~/.cache/aura`) and cover cache naming, so an existing server setup is picked up automatically.

## Build & run

```sh
cargo build --release
./target/release/aurora
```

Requirements: Rust 1.85+, Vulkan driver, a working audio output (CPAL/PipeWire/PulseAudio/ALSA for
rodio playback).

The renderer is forced to wgpu's Vulkan backend (`Backends::VULKAN`) with vsync present mode.

## Structure

- `src/model.rs` — Subsonic/OpenSubsonic data types, config, lyrics, routes.
- `src/state.rs` — `App`/`UiState`, backend message channel types.
- `src/api.rs` — blocking Subsonic HTTP client, cover/stream downloads, LRCLIB lyrics, play history.
- `src/audio.rs` — rodio audio engine (MP3/FLAC/WAV via symphonia) with streaming download cache,
  varispeed pitch and 5-band peaking equalizer.
- `src/discover.rs` — deterministic "Made For You" mix generator ported from Go.
- `src/config.rs` — Go-compatible config/secrets persistence and atomic writes.
- `src/theme.rs`, `src/widgets.rs`, `src/images.rs` — dark Aurora theme, aurora/grid background,
  Vavin Condensed headings, embedded PNG icons and rounded cover cache.
- `src/pages_library.rs` — Home, Songs, Albums, Artists, Favorites, Playlists, Search, Details,
  Made For You, Wrapped, Radar.
- `src/pages_special.rs` — Settings and Downloads pages.
- `src/chrome.rs` — Sidebar, search suggestions, player bar, queue/lyrics pane.
- `src/overlays.rs` — Fullscreen Now Playing (blurred-cover linear-light backdrop, synced lyrics),
  context menus, Share / Track Info / playlist modals and pitch tuner.

Additional parity work: existing Go downloads (`downloads.json`, `Artist - Title.ext`) are loaded and
playable offline with resumable HTTP Range transfers, Radar uses the cached Go store plus live Deezer
refresh, previews, hide/unfollow, local listening history drives Wrapped, and ReplayGain / Last.fm /
Gemini / File Browser sign-in checks are supported.

Desktop integration: native MPRIS2 (`org.mpris.MediaPlayer2.aurora`, works with `playerctl --player=aurora`),
Discord Rich Presence IPC (disabled with Incognito Mode), gapless crossfade, varispeed pitch, 5-band
peaking EQ, and window geometry/fullscreen persistence.
- `assets/` — copied fonts/icons/share/appicon from the Go client; embedded at compile time via `build.rs`.
