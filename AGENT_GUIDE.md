# Aurora development guide

Aurora. Based on Aura. This is an unofficial Rust + egui 0.32 + wgpu (Vulkan) port of the
official Aura project: https://github.com/adrbn/aura

## Architecture

- `src/model.rs` — Subsonic/OpenSubsonic data/config/lyrics/route types.
- `src/state.rs` — `App`, `UiState`, `BackendMsg`, menus, downloads, mixes, Wrapped and history state.
- `src/theme.rs` — theme palette, fonts, background, panels, hover animation helpers.
- `src/images.rs` — cover/icon cache and texture loading.
- `src/widgets.rs` — shared buttons, sliders, covers, icons, text helpers.
- `src/api.rs` — Subsonic client, stream/download helpers and lyrics API.
- `src/config.rs` — config/secrets persistence.
- `src/audio.rs` — playback, seeking, crossfade, EQ and pitch.
- `src/app.rs`, `src/main.rs` — application wiring and welcome screen.
- `src/pages_library.rs` — Home, Songs, Albums, Artists, Favorites, Playlists, Search, Details, Made For You, Wrapped, Radar.
- `src/pages_special.rs` — Settings and Downloads.
- `src/chrome.rs` — Sidebar, player bar, queue/lyrics pane.
- `src/overlays.rs` — Now Playing, menus, modals, tuner.

UI conventions: dark `#121212` canvas, aurora glow background, 16dp grid, sidebar 258dp, player bar 108dp, Vavin Condensed headings, PNG icons, rounded glass panels, accent `#FF2E54` by default. Config/cache paths remain `~/.config/aura`, `~/.local/share/aura`, `~/.cache/aura` for compatibility with existing Aura setups.

App identity: **Aurora** in system integration, **Aurora. Based on Aura.** in the UI/README, with credit and a link to https://github.com/adrbn/aura.
