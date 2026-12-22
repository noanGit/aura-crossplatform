# Aurora. Based on Aura.

**Aurora. Based on Aura.**

Aurora is an unofficial cross-platform Rust + egui port of [Aura](https://github.com/adrbn/aura) by [adrbn](https://github.com/adrbn), made so Aura can be used beyond Apple devices. It has its own name and icon and is not the official Aura application.

- Official Aura project: https://github.com/adrbn/aura
- Aurora source: https://github.com/noanGit/aura-crossplatform
- Downloads: https://github.com/noanGit/aura-crossplatform/releases

Aurora is not affiliated with or endorsed by the Aura project. Please report bugs and support questions about Aura itself to the [official repository](https://github.com/adrbn/aura).

Aurora is free software distributed under the GNU General Public License v3.0; see [LICENSE](LICENSE).

## Downloads

Prebuilt binaries are published on the [Releases page](https://github.com/noanGit/aura-crossplatform/releases):

- Linux x86_64: `aurora-linux.appimage`
- Windows x64: `aurora-windows-x86_64.exe` (standalone executable, no installer required)

## Build & run

```sh
cargo build --release
./target/release/aurora
```

For a Windows cross-build from Linux with `mingw-w64-gcc` and the `x86_64-pc-windows-gnu` Rust target:

```sh
cargo build --release --target x86_64-pc-windows-gnu
```

Requirements: Rust 1.85+, a working audio output (CPAL/WASAPI on Windows, PipeWire/PulseAudio/ALSA on Linux) and a GPU supported by wgpu.

On Linux the renderer uses wgpu's Vulkan backend; on Windows it prefers Direct3D 12 with Vulkan as a fallback.

## Structure

- `src/model.rs` — Subsonic/OpenSubsonic data types, config, lyrics, routes.
- `src/state.rs` — `App`/`UiState`, backend message channel types.
- `src/api.rs` — blocking Subsonic HTTP client, cover/stream downloads, LRCLIB lyrics, play history.
- `src/audio.rs` — rodio audio engine (MP3/FLAC/WAV via symphonia) with streaming download cache, varispeed pitch and 5-band peaking equalizer.
- `src/discover.rs` — deterministic "Made For You" mix generator.
- `src/config.rs` — config/secrets persistence and atomic writes.
- `src/theme.rs`, `src/widgets.rs`, `src/images.rs` — dark Aurora theme, aurora/grid background, Vavin Condensed headings, embedded icons and rounded cover cache.
- `src/platform.rs` — cross-platform external URL/folder opening (xdg-open on Linux, explorer/rundll32 on Windows).
- `src/pages_library.rs` — Home, Songs, Albums, Artists, Favorites, Playlists, Search, Details, Made For You, Wrapped, Radar.
- `src/pages_special.rs` — Settings and Downloads pages.
- `src/chrome.rs` — Sidebar, search suggestions, player bar, queue/lyrics pane.
- `src/overlays.rs` — Fullscreen Now Playing (blurred-cover linear-light backdrop, synced lyrics), context menus, Share / Track Info / playlist modals and pitch tuner.
- `assets/` — fonts, icons and the original Aurora app icon, embedded at compile time via `build.rs`.

Features: resumable downloads (`downloads.json`, `Artist - Title.ext`), configurable download quality (lossy MP3 transcode at 128/256/320 kbps or original lossless), Radar with cached store and live Deezer refresh, previews and hide/unfollow, local listening history for Wrapped, ReplayGain, Last.fm, Gemini and File Browser sign-in checks, native MPRIS2 on Linux (`org.mpris.MediaPlayer2.aurora`, works with `playerctl --player=aurora`), Discord Rich Presence IPC (Unix socket on Linux, named pipe on Windows; disabled with Incognito Mode), self-updater (Windows `.exe`, Linux `.AppImage`), gapless crossfade, varispeed pitch, 5-band peaking EQ, and window geometry/fullscreen persistence.
