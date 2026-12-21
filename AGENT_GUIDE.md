# Rewrite guide (Rust + egui 0.32 + wgpu Vulkan)

We are rewriting the Go+Gio app in `/home/noan/Documents/aura-crossplatform/linux` to Rust + egui 0.32
in `/home/noan/Documents/aurora-rs`. Visual target: match the existing dark theme UI as
closely as possible (dark #121212 canvas, top aurora glow, 16dp grid, sidebar 258dp, player bar 108dp,
Vavin Condensed headings, PNG icons, rounded glass panels, accent #FF2E54 by default).

Project already has:
- `src/model.rs`: all data/config/subsonic/lyrics/route types. Read it first.
- `src/state.rs`: `App`, `UiState`, `BackendMsg`, `MenuTarget`, `DownloadJob`, `Mix`, `WrappedState`, `PlayRecord`.
- `src/theme.rs`: `Theme`, `draw_background`, colors, `glass_panel`, `fill_rrect`, `stroke_rrect`,
  `heading()`, `heading_family()`, `apply_style`, SIDEBAR_W, PLAYER_H.
- `src/images.rs`: `ImageCache::{cover, icon, embedded}` + `IconColor`.
- `src/widgets.rs`: `paint_cover`, `paint_icon`, `paint_icon_centered`, `icon_button`, `paint_text`,
  `paint_text_wrapped`, `draw_slider`, `draw_toggle_switch`, `accent_pill_button`, `secondary_button`,
  `in_rect`, `truncate_to_width`, `font`, `heading_font`, etc.
- `src/api.rs`, `src/config.rs`, `src/audio.rs` are owned by other agents.
- `src/app.rs`, `src/main.rs` are owned by the main agent.
- Go reference UI is in `/home/noan/Documents/aura-crossplatform/linux/ui/gioapp/` (theme.go, app.go,
  pages.go, player.go, nowplaying.go, menus.go, settings_page.go, downloads_page.go, made_page.go,
  wrapped_page.go, radar_page.go). Use it for visual measurements/colors/wording.

Rules:
- ONLY edit the files assigned to you. Do not edit Cargo.toml, model.rs, state.rs, theme.rs, widgets.rs,
  images.rs, api.rs, config.rs, audio.rs, app.rs, main.rs, or other agents' files.
- Do not run `cargo check/build` (other agents/main are editing concurrently). Write idiomatic Rust 2024
  for egui 0.32.3. Avoid egui 0.33+ APIs.
- Keep functions self-contained. Prefer absolute-rect painting via `ui.painter()` and
  `ui.allocate_rect(rect, egui::Sense::click())`, and use `widgets::in_rect` for child layouts.
- Egui 0.32 API notes: `painter.rect_filled(rect, egui::CornerRadius::same(u8), Color32)`,
  `painter.rect_stroke(rect, CornerRadius, Stroke, egui::StrokeKind::Inside)`,
  `ui.allocate_rect(rect, Sense::click())` returns `Response`, `ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| ...)`,
  `egui::Modal`/`Area` for overlays, `egui::ScrollArea::vertical().id_salt(...)`.
- For mutating App inside UI methods, `&mut App` is passed; borrow fields carefully (clone small values first).
