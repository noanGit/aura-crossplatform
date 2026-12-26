//! Persistent window chrome: sidebar, top bar, player bar and the right-hand
//! queue / lyrics pane. The layout and palette mirror the Go + Gio reference
//! implementation (ui/gioapp/app.go, player.go, menus.go).

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Id, Margin, Mesh, Pos2, Rect,
    Response, RichText, ScrollArea, Sense, Shape, Stroke, Ui, Vec2,
};

use crate::i18n;
use crate::images::{IconColor, ImageCache};
use crate::model::*;
use crate::state::{App, MenuTarget, NoteLevel};
use crate::theme::{self, Theme};
use crate::widgets;

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

/// Create a clipped child UI with a stable id so scroll state and widgets
/// inside it survive unrelated changes elsewhere in the window.
fn stable_scope<R>(
    ui: &mut Ui,
    rect: Rect,
    salt: &'static str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.scope_builder(
        egui::UiBuilder::new().id_salt(salt).max_rect(rect),
        |ui| {
            ui.set_clip_rect(rect);
            add(ui)
        },
    )
    .inner
}

/// Anchored text position matching `egui::Painter::text` alignment semantics.
fn text_anchor(rect: Rect, align: Align2) -> Pos2 {
    let ax = match align.x() { Align::Min => 0.0, Align::Center => 0.5, Align::Max => 1.0 };
    let ay = match align.y() { Align::Min => 0.0, Align::Center => 0.5, Align::Max => 1.0 };
    Pos2::new(rect.left() + rect.width() * ax, rect.top() + rect.height() * ay)
}

/// Paint a single line of text clipped to `rect`. Unlike `widgets::paint_text`
/// this handles every `Align2` combination consistently (notably right and
/// centre vertical alignment).
fn paint_text(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font_id: FontId,
    color: Color32,
    align: Align2,
    truncate: bool,
) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let shown: Cow<'_, str> = if truncate {
        widgets::truncate_to_width_cow(ui, text, font_id.clone(), rect.width())
    } else {
        Cow::Borrowed(text)
    };
    let clip = ui.clip_rect().intersect(rect);
    if clip.width() <= 0.5 || clip.height() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(text_anchor(rect, align), align, shown.as_ref(), font_id, color);
}

/// Single-line text placed with the Go `drawTextRow` metrics: the 1.35em
/// line box is centred in `rect` and clipped to it. The small +0.45 offset
/// compensates for egui's galley top padding relative to Gio's label layout.
fn paint_text_row(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font_id: FontId,
    size: f32,
    color: Color32,
    align_x: Align,
    _weight: f32,
) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let shown: Cow<'_, str> = widgets::truncate_to_width_cow(ui, text, font_id.clone(), rect.width());
    if shown.is_empty() {
        return;
    }
    let y = rect.top() + (rect.height() - size * 1.35) / 2.0 + 0.45;
    let x = match align_x {
        Align::Min => rect.left(),
        Align::Center => rect.center().x,
        Align::Max => rect.right(),
    };
    let clip = ui.clip_rect().intersect(rect);
    if clip.width() <= 0.5 || clip.height() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    let align = Align2([align_x, Align::Min]);
    painter.text(Pos2::new(x, y), align, shown.as_ref(), font_id, color);
}

/// Word-wrapped text centred horizontally inside `rect` and anchored at its
/// top edge (Gio's `widget.Label` with `Alignment: text.Middle`).
fn paint_text_centered_wrapped(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font_id: FontId,
    color: Color32,
) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let clip = ui.clip_rect().intersect(rect);
    if clip.width() <= 0.5 || clip.height() <= 0.5 {
        return;
    }
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font_id, color, rect.width());
    job.halign = Align::Center;
    let galley = ui.fonts(|f| f.layout_job(job));
    // With halign=Center the galley is laid out around x = 0.
    ui.painter()
        .with_clip_rect(clip)
        .galley(Pos2::new(rect.center().x, rect.top()), galley, color);
}

fn vertical_gradient(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(Shape::mesh(mesh));
}

/// Flat square icon button: rounded hover wash, centred tinted PNG icon.
fn icon_button_custom(
    ui: &mut Ui,
    images: &mut ImageCache,
    rect: Rect,
    icon: &str,
    icon_size: f32,
    tint: Color32,
    hover_bg: Option<Color32>,
    radius: f32,
) -> Response {
    let resp = ui.allocate_rect(rect, Sense::click());
    let resp = if hover_bg.is_some() {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if let Some(b) = hover_bg {
        let t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
        if t > 0.001 {
            let bg = if resp.is_pointer_button_down_on() {
                theme::with_alpha(b, b.a().saturating_add(0x0C))
            } else { b };
            let a = (bg.a() as f32 * t).round() as u8;
            theme::fill_rrect(ui.painter(), rect, radius, Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), a));
        }
    }
    widgets::paint_icon_centered(
        ui,
        images,
        rect,
        icon,
        icon_size,
        IconColor::Custom(tint),
    );
    resp
}

fn paint_heart_filled(painter: &egui::Painter, rect: Rect, color: Color32) {
    // Approximates the Go cubic heart path (ink spans ~0.86 of the 16px box).
    let w = rect.width();
    let h = rect.height();
    let c = rect.center();
    let r = w * 0.235;
    painter.circle_filled(Pos2::new(c.x - w * 0.21, c.y - h * 0.13), r, color);
    painter.circle_filled(Pos2::new(c.x + w * 0.21, c.y - h * 0.13), r, color);
    let pts = vec![
        Pos2::new(c.x - w * 0.43, c.y - h * 0.03),
        Pos2::new(c.x + w * 0.43, c.y - h * 0.03),
        Pos2::new(c.x, c.y + h * 0.43),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn paint_chevron_up_down(painter: &egui::Painter, rect: Rect, color: Color32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let w = (rect.width() / 2.0).max(3.0);
    let h = (rect.height() / 6.0).max(2.0);
    let stroke = Stroke::new(1.5, color);
    let up = [
        Pos2::new(cx - w, cy - 1.0),
        Pos2::new(cx, cy - 1.0 - h),
        Pos2::new(cx + w, cy - 1.0),
    ];
    let down = [
        Pos2::new(cx - w, cy + 1.0),
        Pos2::new(cx, cy + 1.0 + h),
        Pos2::new(cx + w, cy + 1.0),
    ];
    painter.line_segment([up[0], up[1]], stroke);
    painter.line_segment([up[1], up[2]], stroke);
    painter.line_segment([down[0], down[1]], stroke);
    painter.line_segment([down[1], down[2]], stroke);
}

fn pointer_pos_or(ui: &Ui, fallback: Pos2) -> Pos2 {
    ui.input(|i| i.pointer.interact_pos()).unwrap_or(fallback)
}

fn open_track_menu(app: &mut App, song: Song, pos: Pos2) {
    app.ui.menu = Some(MenuTarget::Track(song));
    app.ui.menu_pos = pos;
    app.ui.suggest_hidden = true;
    app.ui.suggestions.clear();
}

fn open_song_album_or_artist(app: &mut App, song: &Song) {
    app.open_song_album(song);
}

// ---------------------------------------------------------------------------
// Suggestions
// ---------------------------------------------------------------------------

fn suggestion_score(text: &str, needle: &str) -> i32 {
    let lower = text.trim().to_lowercase();
    if lower.is_empty() {
        return 0;
    }
    if lower == needle {
        return 100;
    }
    if lower.starts_with(needle) {
        return 85;
    }
    for field in lower.split_whitespace() {
        if field.starts_with(needle) {
            return 70;
        }
    }
    if lower.contains(needle) {
        return 45;
    }
    0
}

fn build_suggestions(app: &App, query: &str, limit: usize) -> Vec<String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    // (score, char_len, lowercase, display text)
    let mut cands: Vec<(i32, usize, String, String)> = Vec::new();
    let mut add = |text: &str| {
        let score = suggestion_score(text, &needle);
        if score > 0 {
            let lower = text.trim().to_lowercase();
            cands.push((score, text.chars().count(), lower, text.to_string()));
        }
    };
    for a in &app.library_artists {
        add(&a.name);
    }
    for a in &app.library_albums {
        add(&a.name);
    }
    for s in &app.library_songs {
        add(&s.title);
    }
    cands.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (_, _, lower, text) in cands {
        if lower.is_empty() || seen.iter().any(|s| s == &lower) {
            continue;
        }
        seen.push(lower);
        out.push(text);
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn suggestion_kind(app: &App, text: &str) -> &'static str {
    let key = text.trim().to_lowercase();
    if app
        .library_artists
        .iter()
        .any(|a| a.name.trim().to_lowercase() == key)
    {
        i18n::t("Artist")
    } else if app
        .library_albums
        .iter()
        .any(|a| a.name.trim().to_lowercase() == key)
    {
        i18n::t("Album")
    } else if app
        .library_songs
        .iter()
        .any(|s| s.title.trim().to_lowercase() == key)
    {
        i18n::t("Song")
    } else {
        ""
    }
}

fn apply_suggestion(app: &mut App, text: &str) {
    let key = text.trim().to_lowercase();
    if let Some(a) = app
        .library_artists
        .iter()
        .find(|a| a.name.trim().to_lowercase() == key)
        .cloned()
    {
        if !a.id.is_empty() {
            app.open_artist_by_id(&a.id);
        } else {
            app.open_artist(a);
        }
        return;
    }
    if let Some(al) = app
        .library_albums
        .iter()
        .find(|a| a.name.trim().to_lowercase() == key)
        .cloned()
    {
        if !al.id.is_empty() {
            app.open_album(al);
        }
        return;
    }
    if let Some(s) = app
        .library_songs
        .iter()
        .find(|s| s.title.trim().to_lowercase() == key)
        .cloned()
    {
        app.play_list(&[s], 0, false);
    }
}

// ---------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------

const NAV_ITEMS: [(&str, &str, Option<Route>, bool); 11] = [
    ("Home", "home", Some(Route::Home), false),
    ("Made For You", "sparkle", Some(Route::Made), false),
    ("Radar", "radar", Some(Route::Radar), false),
    ("Wrapped", "grid", Some(Route::Wrapped), false),
    ("Library", "", None, true),
    ("Songs", "note", Some(Route::Songs), false),
    ("Playlists", "playlist", Some(Route::Playlists), false),
    ("Albums", "disc", Some(Route::Albums), false),
    ("Artists", "person", Some(Route::Artists), false),
    ("Favorites", "heart", Some(Route::Favorites), false),
    ("Downloads", "download", Some(Route::Downloads), false),
];

fn nav_total_height() -> f32 {
    let mut h = 2.0_f32;
    for (_, _, route, section) in NAV_ITEMS.iter() {
        if *section || route.is_none() {
            h += 30.0 + 7.0;
        } else {
            h += 38.0 + 2.0;
        }
    }
    h + 8.0
}

pub fn draw_sidebar(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    stable_scope(ui, rect, "aura_sidebar", |ui| {
        draw_sidebar_inner(app, ui, rect);
    });
}

fn draw_sidebar_inner(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let theme = app.theme();
    let overlay = app.ui.narrow;
    let w = rect.width();
    let h = rect.height();

    // Background / panel edge.
    {
        let painter = ui.painter().with_clip_rect(ui.clip_rect().union(rect));
        if overlay {
            theme::shadow_rrect(&painter, rect, 0.0, 12.0, 170);
            painter.rect_filled(rect, 0.0, theme.base);
            vertical_gradient(&painter, rect, theme.glass_top, theme.glass_bot);
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.right() - 1.0, rect.top()),
                    Pos2::new(rect.right(), rect.bottom()),
                ),
                0.0,
                theme::surface_alpha(&theme, 0x18),
            );
        } else {
            painter.rect_filled(rect, 0.0, theme::surface_alpha(&theme, 0x16));
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(rect.right() - 1.0, rect.top()),
                    Pos2::new(rect.right(), rect.bottom()),
                ),
                0.0,
                theme::surface_alpha(&theme, 0x14),
            );
        }
    }

    // Stylised Aurora wordmark at the top. In compact/narrow windows pull it
    // up so it does not sit behind a large empty top margin; regular windows
    // keep the reference spacing.
    let compact_header = overlay || h < 620.0;
    let header_top = rect.top() + if compact_header { 24.0 } else { 94.0 };
    let brand_top = header_top - 3.0;
    let brand_x = rect.left() + 14.0;
    let main_font = widgets::heading_font(40.0);
    let d1 = widgets::text_size(ui, crate::model::APP_BRAND, main_font.clone());
    paint_text(
        ui,
        Rect::from_min_size(Pos2::new(brand_x, brand_top), d1),
        crate::model::APP_BRAND,
        main_font,
        theme.text,
        Align2::LEFT_TOP,
        false,
    );

    // Region geometry used for outside-click handling.
    let btn_size = 26.0_f32;
    let collapse_x = rect.right() - 12.0 - btn_size;
    let forward_x = collapse_x - (btn_size + 2.0);
    let back_x = collapse_x - 2.0 * (btn_size + 2.0);
    let icon_y = header_top + 10.0;

    let search_x = rect.left() + 14.0;
    // Keep the search capsule close under the single-line Aurora wordmark.
    let search_y = brand_top + d1.y;
    let search_w = (w - 28.0).max(40.0);
    let search_h = 38.0_f32;
    let search_rect = Rect::from_min_size(Pos2::new(search_x, search_y), Vec2::new(search_w, search_h));
    let search_id = Id::new("aura_sidebar_search_edit");

    const SUGGEST_ROW_H: f32 = 34.0;
    let drop_rect_now = if !app.ui.suggestions.is_empty() && !app.ui.suggest_hidden {
        Some(Rect::from_min_size(
            Pos2::new(search_x, search_y + search_h + 4.0),
            Vec2::new(
                search_w,
                10.0 + app.ui.suggestions.len() as f32 * SUGGEST_ROW_H,
            ),
        ))
    } else {
        None
    };

    // Clicking outside the search capsule leaves search; clicking outside the
    // dropdown dismisses the inline suggestions.
    if ui.input(|i| i.pointer.primary_pressed()) {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            if !search_rect.contains(pos) {
                if ui.memory(|m| m.has_focus(search_id)) {
                    ui.memory_mut(|m| m.surrender_focus(search_id));
                }
                if let Some(dr) = drop_rect_now {
                    if !dr.contains(pos) {
                        app.ui.suggest_hidden = true;
                        app.ui.suggestions.clear();
                    }
                }
            }
        }
    }

    // History arrows + sidebar collapse, fixed positions on the right.
    {
        let can_back = app.history_idx > 0;
        let can_forward = app.history_idx + 1 < app.history.len();
        let hover = Some(theme::hover_alpha(&theme, 0x14));
        let back_tint = if can_back { theme.text_dim } else { theme.faint };
        let fwd_tint = if can_forward { theme.text_dim } else { theme.faint };
        let back_rect = Rect::from_min_size(Pos2::new(back_x, icon_y), Vec2::splat(btn_size));
        let fwd_rect = Rect::from_min_size(Pos2::new(forward_x, icon_y), Vec2::splat(btn_size));
        let col_rect = Rect::from_min_size(Pos2::new(collapse_x, icon_y), Vec2::splat(btn_size));
        let back_resp = icon_button_custom(
            ui,
            &mut app.images,
            back_rect,
            "chevron-left",
            15.0,
            back_tint,
            if can_back { hover } else { None },
            7.0,
        );
        if back_resp.clicked() && can_back {
            app.go_history(-1);
        }
        let fwd_resp = icon_button_custom(
            ui,
            &mut app.images,
            fwd_rect,
            "chevron-right",
            15.0,
            fwd_tint,
            if can_forward { hover } else { None },
            7.0,
        );
        if fwd_resp.clicked() && can_forward {
            app.go_history(1);
        }
        let col_resp = icon_button_custom(
            ui,
            &mut app.images,
            col_rect,
            "sidebar",
            15.0,
            theme.text_dim,
            hover,
            7.0,
        );
        if col_resp.clicked() {
            app.ui.sidebar_open = false;
        }
    }

    // Search capsule.
    if app.ui.search_edit_requested {
        ui.memory_mut(|m| m.request_focus(search_id));
        app.ui.search_edit_requested = false;
        app.ui.suggest_hidden = false;
    }
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
        ui.memory_mut(|m| m.request_focus(search_id));
        app.ui.suggest_hidden = false;
    }
    let focused = ui.memory(|m| m.has_focus(search_id));
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if !app.ui.suggestions.is_empty() {
            app.ui.suggest_hidden = true;
            app.ui.suggestions.clear();
        }
        if focused {
            ui.memory_mut(|m| m.surrender_focus(search_id));
        }
    }
    {
        let painter = ui.painter().with_clip_rect(rect);
        theme::fill_rrect(
            &painter,
            search_rect,
            search_h / 2.0,
            theme::surface_alpha(&theme, if focused { 0x24 } else { 0x14 }),
        );
        if focused {
            theme::stroke_rrect(
                &painter,
                search_rect.shrink(0.5),
                search_h / 2.0,
                2.0,
                theme::with_alpha(theme.accent, 0xD8),
            );
        } else {
            theme::stroke_rrect(
                &painter,
                search_rect.shrink(0.5),
                search_h / 2.0,
                1.0,
                theme::surface_alpha(&theme, 0x12),
            );
        }
    }
    let icon_tint = if focused { theme.accent } else { theme.text_dim };
    widgets::paint_icon_centered(
        ui,
        &mut app.images,
        Rect::from_min_size(
            Pos2::new(search_rect.left() + 13.0, search_rect.center().y - 7.5),
            Vec2::splat(15.0),
        ),
        "search",
        15.0,
        IconColor::Custom(icon_tint),
    );

    let text_x = search_rect.left() + 36.0;
    let text_w = (search_w - 36.0 - 42.0).max(20.0);
    let text_rect = Rect::from_min_size(
        Pos2::new(text_x, search_rect.top() + 4.0),
        Vec2::new(text_w, search_h - 8.0),
    );
    // Clicking anywhere in the capsule focuses the search editor (Go wraps
    // the whole capsule in focusWrap).
    let search_hit = ui
        .interact(
            search_rect,
            Id::new("aura_sidebar_search_hit"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::Text);
    if search_hit.clicked() {
        ui.memory_mut(|m| m.request_focus(search_id));
    }
    let te = egui::TextEdit::singleline(&mut app.ui.search_query)
        .id(search_id)
        .frame(false)
        .font(widgets::font(15.0))
        .text_color(theme.text)
        .hint_text(
            RichText::new(i18n::t("Search"))
                .font(widgets::font(15.0))
                .color(theme.text_dim),
        )
        .desired_width(text_w)
        .min_size(Vec2::new(text_w, 30.0))
        .margin(Margin::ZERO)
        .vertical_align(Align::Center);
    let resp = ui.put(text_rect, te);
    if app.ui.search_query.is_empty() {
        paint_text_row(
            ui,
            Rect::from_min_max(
                Pos2::new(search_rect.right() - 58.0, search_rect.top()),
                Pos2::new(search_rect.right() - 12.0, search_rect.bottom()),
            ),
            "Ctrl F",
            widgets::font(11.0),
            11.0,
            theme.muted,
            Align::Max,
            0.0,
        );
    }

    let changed = resp.changed();
    let enter_key = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut submitted = false;
    if enter_key && (resp.lost_focus() || resp.has_focus() || focused) {
        submitted = true;
    }
    if changed && !submitted {
        app.ui.suggest_hidden = false;
        app.ui.last_suggest_query.clear();
        app.ui.suggestions.clear();
    }
    if submitted {
        let q = app.ui.search_query.clone();
        app.ui.suggest_hidden = true;
        app.ui.suggestions.clear();
        app.ui.last_suggest_query.clear();
        app.start_search(&q);
        ui.memory_mut(|m| m.request_focus(search_id));
    }

    // Recompute inline suggestions from the in-memory library.
    if app.ui.suggest_hidden {
        app.ui.suggestions.clear();
    } else {
        let q = app.ui.search_query.trim();
        if q.is_empty() {
            app.ui.suggestions.clear();
            app.ui.last_suggest_query.clear();
        } else {
            let lib_sig = (
                app.library_artists.len(),
                app.library_albums.len(),
                app.library_songs.len(),
            );
            let sig_id = Id::new("aura_suggest_library_sig");
            let last_sig = ui.data(|d| d.get_temp::<(usize, usize, usize)>(sig_id));
            if q != app.ui.last_suggest_query || last_sig != Some(lib_sig) {
                let q = q.to_string();
                app.ui.suggestions = build_suggestions(app, &q, 5);
                app.ui.last_suggest_query = q;
                ui.data_mut(|d| d.insert_temp(sig_id, lib_sig));
            }
        }
    }

    // Navigation list.
    let nav_y = search_y + search_h + 12.0;
    let server_row_h = 46.0_f32;
    let nav_h = (rect.bottom() - nav_y - server_row_h - 4.0).max(60.0);
    let nav_area = Rect::from_min_max(
        Pos2::new(rect.left(), nav_y),
        Pos2::new(rect.right(), nav_y + nav_h),
    );
    // Remember the most recent root section so detail / search / settings
    // routes can keep their ancestor highlighted even if the shell resets
    // `section_route` to the current route's own section.
    let last_root_id = Id::new("aura_last_root_section");
    let mut last_root = ui
        .data(|d| d.get_temp::<String>(last_root_id))
        .unwrap_or_default();
    if !matches!(
        &app.route,
        Route::Detail(..) | Route::Search | Route::Settings
    ) {
        let sec = app.route.section();
        if last_root != sec {
            last_root = sec.to_string();
            ui.data_mut(|d| d.insert_temp(last_root_id, last_root.clone()));
        }
    }
    let ancestor_section: String = if matches!(&app.route, Route::Search | Route::Settings)
        && (app.section_route == "search" || app.section_route == "settings")
        && !last_root.is_empty()
    {
        last_root
    } else {
        app.section_route.clone()
    };
    let total_nav_h = nav_total_height();
    let nav_scroll_id = Id::new("aura_sidebar_nav_scroll_offset");
    let nav_scroll_off = ui
        .data(|d| d.get_temp::<f32>(nav_scroll_id))
        .unwrap_or(0.0);
    let mut nav_scroll_new = nav_scroll_off;
    widgets::in_rect(ui, nav_area, |ui| {
        let nav_out = ScrollArea::vertical()
            .id_salt("aura_sidebar_nav_scroll")
            .auto_shrink([false, false])
            .vertical_scroll_offset(nav_scroll_off)
            .show_viewport(ui, |ui, _viewport| {
                let origin = ui.max_rect().min;
                ui.set_height(total_nav_h);
                let mut y = 2.0_f32;
                for (label, icon, route, section) in NAV_ITEMS.iter() {
                    if *section || route.is_none() {
                        paint_text(
                            ui,
                            Rect::from_min_size(
                                Pos2::new(nav_area.left() + 20.0, origin.y + y + 9.0),
                                Vec2::new((nav_area.width() - 28.0).max(10.0), 18.0),
                            ),
                            i18n::t(label),
                            widgets::font(15.0),
                            theme.muted,
                            Align2::LEFT_TOP,
                            false,
                        );
                        y += 30.0 + 7.0;
                        continue;
                    }
                    let Some(route) = route else { continue };
                    let row_rect = Rect::from_min_max(
                        Pos2::new(nav_area.left() + 12.0, origin.y + y),
                        Pos2::new(nav_area.right() - 12.0, origin.y + y + 38.0),
                    );
                    let active_root = &app.route == route;
                    let selected_ancestor = !active_root
                        && matches!(
                            &app.route,
                            Route::Detail(..) | Route::Search | Route::Settings
                        )
                        && ancestor_section == route.section();
                    let resp = ui
                        .allocate_rect(row_rect, Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if active_root {
                        theme::fill_rrect(
                            ui.painter(),
                            row_rect.expand(2.0),
                            12.0,
                            theme::with_alpha(theme.accent, 0x28),
                        );
                        theme::fill_rrect(ui.painter(), row_rect, 10.0, theme.accent);
                    } else if selected_ancestor {
                        theme::fill_rrect(
                            ui.painter(),
                            row_rect,
                            10.0,
                            theme::surface_alpha(&theme, 0x26),
                        );
                    } else {
                        let t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
                        if t > 0.001 {
                            theme::fill_rrect(
                                ui.painter(),
                                row_rect,
                                10.0,
                                theme::hover_alpha(&theme, (0x14 as f32 * t).round() as u8),
                            );
                        }
                    }
                    let icon_tint = if active_root { theme.accent_fg } else { theme.accent };
                    let text_color = if active_root { theme.accent_fg } else { theme.text };
                    widgets::paint_icon_centered(
                        ui,
                        &mut app.images,
                        Rect::from_min_size(
                            Pos2::new(row_rect.left() + 12.0, row_rect.center().y - 9.0),
                            Vec2::splat(18.0),
                        ),
                        icon,
                        18.0,
                        IconColor::Custom(icon_tint),
                    );
                    paint_text_row(
                        ui,
                        Rect::from_min_max(
                            Pos2::new(row_rect.left() + 42.0, row_rect.top()),
                            Pos2::new(row_rect.right() - 8.0, row_rect.bottom()),
                        ),
                        i18n::t(label),
                        widgets::font(16.0),
                        16.0,
                        text_color,
                        Align::Min,
                        0.0,
                    );
                    if resp.clicked() {
                        app.select_route((*route).clone());
                        if app.ui.narrow {
                            app.ui.sidebar_open = false;
                        }
                    }
                    y += 38.0 + 2.0;
                }
            });
        nav_scroll_new = nav_out.state.offset.y;
    });
    ui.data_mut(|d| d.insert_temp(nav_scroll_id, nav_scroll_new));

    // Footer: server pill + settings gear.
    let sy = rect.bottom() - server_row_h;
    let gear_size = 26.0_f32;
    let gear_rect = Rect::from_min_size(
        Pos2::new(
            rect.right() - 12.0 - gear_size,
            sy + (server_row_h - gear_size) / 2.0,
        ),
        Vec2::splat(gear_size),
    );
    let pill_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, sy + 2.0),
        Pos2::new(gear_rect.left() - 4.0, rect.bottom() - 2.0),
    );
    let normal_name = {
        let n = app.server_display_name();
        if n.trim().is_empty() { i18n::t("No server").to_string() } else { n }
    };
    // Footer notifications stay visible for 10 seconds after they are shown,
    // then fall back to the server name.
    const NOTIFICATION_TTL: f64 = 10.0;
    let now = ui.input(|i| i.time);
    if app.ui.last_note_rev != app.ui.note_rev || app.note != app.ui.last_note_seen {
        app.ui.last_note_rev = app.ui.note_rev;
        app.ui.last_note_seen = app.note.clone();
        app.ui.note_shown_at = now;
    }
    let has_note = !app.note.is_empty();
    let pill_hovered = ui.rect_contains_pointer(pill_rect);
    if pill_hovered && has_note {
        app.ui.note_shown_at = now;
    }
    let note_remaining = if has_note {
        NOTIFICATION_TTL - (now - app.ui.note_shown_at)
    } else {
        0.0
    };
    let note_visible = note_remaining > 0.0;

    let active_downloads = app
        .downloads
        .iter()
        .filter(|j| matches!(j.status.as_str(), "waiting" | "downloading"))
        .count();
    if active_downloads > app.ui.last_active_downloads {
        app.ui.download_note_shown_at = now;
    }
    if pill_hovered && active_downloads > 0 {
        app.ui.download_note_shown_at = now;
    }
    app.ui.last_active_downloads = active_downloads;
    let download_remaining = if active_downloads > 0 {
        NOTIFICATION_TTL - (now - app.ui.download_note_shown_at)
    } else {
        0.0
    };
    let download_visible = download_remaining > 0.0;

    let (note, remaining, note_level) = if download_visible {
        (
            i18n::tf("Downloading {} songs...", &[&active_downloads.to_string()]),
            Some(download_remaining),
            NoteLevel::Info,
        )
    } else if note_visible {
        (app.note.clone(), Some(note_remaining), app.note_level)
    } else {
        (String::new(), None, NoteLevel::Info)
    };
    if let Some(rem) = remaining {
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(rem.clamp(0.01, NOTIFICATION_TTL)));
    }
    let is_status = !note.is_empty();
    let is_error = is_status && note_level == NoteLevel::Error;
    let footer_label = if is_status { note } else { normal_name };

    let pill_resp = ui
        .allocate_rect(pill_rect, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    {
        let t = theme::animate_hover(ui.ctx(), pill_resp.id, pill_resp.hovered() || pill_resp.is_pointer_button_down_on());
        if t > 0.001 {
            theme::fill_rrect(ui.painter(), pill_rect, 8.0, theme::hover_alpha(&theme, (0x14 as f32 * t).round() as u8));
        }
    }
    let orange = Color32::from_rgb(0xFF, 0x9F, 0x0A);
    let green = Color32::from_rgb(0x32, 0xD7, 0x4B);
    let red = Color32::from_rgb(0xFF, 0x45, 0x3A);
    let dot_color = if is_error || !app.connected {
        red
    } else if is_status && note_level == NoteLevel::Info {
        orange
    } else {
        green
    };
    let dot_rect = Rect::from_min_size(
        Pos2::new(pill_rect.left() + 10.0, pill_rect.center().y - 4.0),
        Vec2::splat(8.0),
    );
    theme::fill_rrect(ui.painter(), dot_rect, 4.0, dot_color);
    paint_text_row(
        ui,
        Rect::from_min_max(
            Pos2::new(pill_rect.left() + 26.0, pill_rect.top()),
            Pos2::new(pill_rect.right() - 24.0, pill_rect.bottom()),
        ),
        &footer_label,
        widgets::font(14.0),
        14.0,
        if is_status { theme.text_dim } else { theme.text },
        Align::Min,
        0.0,
    );
    paint_chevron_up_down(
        ui.painter(),
        Rect::from_min_max(
            Pos2::new(pill_rect.right() - 22.0, pill_rect.center().y - 6.0),
            Pos2::new(pill_rect.right() - 10.0, pill_rect.center().y + 6.0),
        ),
        theme.muted,
    );
    if is_status {
        let full_text = footer_label.clone();
        const ABOVE_POINTER: &[egui::RectAlign] = &[];
        let mut tooltip = egui::Tooltip::for_enabled(&pill_resp)
            .at_pointer()
            .gap(8.0);
        tooltip.popup = tooltip
            .popup
            .align(egui::RectAlign::TOP)
            .align_alternatives(ABOVE_POINTER);
        tooltip.show(|ui| {
            ui.set_max_width(420.0);
            ui.add(
                egui::Label::new(egui::RichText::new(full_text).size(13.0))
                    .wrap()
                    .selectable(true),
            );
        });
    }
    if pill_resp.clicked() {
        app.ui.suggest_hidden = true;
        app.ui.suggestions.clear();
        if matches!(&app.ui.menu, Some(MenuTarget::ServerList)) {
            app.ui.menu = None;
        } else {
            app.ui.menu = Some(MenuTarget::ServerList);
        }
        app.ui.menu_pos = pointer_pos_or(ui, pill_rect.center());
    }

    let gear_resp = icon_button_custom(
        ui,
        &mut app.images,
        gear_rect,
        "gear",
        16.0,
        theme.text_dim,
        Some(theme::hover_alpha(&theme, 0x14)),
        7.0,
    );
    if gear_resp.clicked() {
        if matches!(&app.ui.menu, Some(MenuTarget::ServerList)) {
            app.ui.menu = None;
        }
        app.open_settings();
    }

    // Inline suggestion dropdown, painted last so it sits above the nav list.
    let suggestions = app.ui.suggestions.clone();
    if !suggestions.is_empty() && !app.ui.suggest_hidden {
        let row_h = SUGGEST_ROW_H;
        let drop_h = 10.0 + suggestions.len() as f32 * row_h;
        let drop_rect = Rect::from_min_size(
            Pos2::new(search_x, search_y + search_h + 4.0),
            Vec2::new(search_w, drop_h),
        );
        {
            let painter = ui.painter().with_clip_rect(rect);
            theme::dialog_panel(&painter, drop_rect, 12.0, &theme);
        }
        let mut clicked_suggestion: Option<String> = None;
        for (i, sug) in suggestions.iter().enumerate() {
            let row_rect = Rect::from_min_max(
                Pos2::new(drop_rect.left() + 5.0, drop_rect.top() + 5.0 + i as f32 * row_h),
                Pos2::new(drop_rect.right() - 5.0, drop_rect.top() + 5.0 + (i as f32 + 1.0) * row_h),
            );
            let resp = ui
                .allocate_rect(row_rect, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
            if ht > 0.001 {
                theme::fill_rrect(ui.painter(), row_rect, 7.0, theme::hover_alpha(&theme, (0x0C as f32 * ht).round() as u8));
            }
            let kind = suggestion_kind(app, sug);
            let kind_w = (widgets::text_size(ui, kind, widgets::font(11.0)).x + 6.0).max(52.0);
            paint_text_row(
                ui,
                Rect::from_min_max(
                    Pos2::new(row_rect.left() + 8.0, row_rect.top()),
                    Pos2::new(row_rect.right() - 9.0 - kind_w, row_rect.bottom()),
                ),
                sug,
                widgets::font(13.0),
                13.0,
                theme.text,
                Align::Min,
                0.0,
            );
            paint_text_row(
                ui,
                Rect::from_min_max(
                    Pos2::new(row_rect.right() - 9.0 - kind_w, row_rect.top()),
                    Pos2::new(row_rect.right() - 9.0, row_rect.bottom()),
                ),
                kind,
                widgets::font(11.0),
                11.0,
                theme.muted,
                Align::Max,
                0.0,
            );
            if resp.clicked() {
                clicked_suggestion = Some(sug.clone());
            }
        }
        if let Some(sug) = clicked_suggestion {
            app.ui.suggest_hidden = true;
            app.ui.suggestions.clear();
            app.ui.search_query.clear();
            app.ui.last_suggest_query.clear();
            if ui.memory(|m| m.has_focus(search_id)) {
                ui.memory_mut(|m| m.surrender_focus(search_id));
            }
            apply_suggestion(app, &sug);
        }
    }
}

// ---------------------------------------------------------------------------
// Top bar (narrow / collapsed-sidebar mode)
// ---------------------------------------------------------------------------

pub fn draw_topbar(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let theme = app.theme();
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
        app.ui.sidebar_open = true;
        app.ui.search_edit_requested = true;
    }
    stable_scope(ui, rect, "aura_topbar", |ui| {
        let painter = ui.painter().with_clip_rect(rect);
        if theme.dark {
            vertical_gradient(
                &painter,
                rect,
                Color32::from_rgba_unmultiplied(0x18, 0x17, 0x1D, 0xCC),
                Color32::from_rgba_unmultiplied(0x12, 0x11, 0x17, 0xCC),
            );
        } else {
            vertical_gradient(
                &painter,
                rect,
                Color32::from_rgba_unmultiplied(0xF7, 0xF7, 0xFA, 0xE8),
                Color32::from_rgba_unmultiplied(0xEC, 0xEC, 0xF0, 0xE8),
            );
        }
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), rect.bottom() - 1.0),
                Pos2::new(rect.right(), rect.bottom()),
            ),
            0.0,
            theme::surface_alpha(&theme, 0x12),
        );

        let btn = 34.0_f32;
        let menu_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 8.0, rect.center().y - btn / 2.0),
            Vec2::splat(btn),
        );
        let menu_resp = icon_button_custom(
            ui,
            &mut app.images,
            menu_rect,
            "menu",
            18.0,
            theme.text,
            Some(theme::hover_alpha(&theme, 0x12)),
            8.0,
        );
        if menu_resp.clicked() {
            app.ui.sidebar_open = !app.ui.sidebar_open;
        }

        let title = i18n::t(app.route.title());
        let title_rect = Rect::from_min_max(
            Pos2::new(rect.left() + 50.0, rect.top()),
            Pos2::new((rect.right() - 220.0).max(rect.left() + 60.0), rect.bottom()),
        );
        paint_text_row(
            ui,
            title_rect,
            title,
            widgets::bold_font(14.0),
            14.0,
            theme.text,
            Align::Min,
            0.0,
        );

        if !app.note.is_empty() {
            let note_rect = Rect::from_min_max(
                Pos2::new(rect.right() - 260.0, rect.top()),
                Pos2::new(rect.right() - 16.0, rect.bottom()),
            );
            paint_text_row(
                ui,
                note_rect,
                &app.note,
                widgets::font(12.0),
                12.0,
                theme.muted,
                Align::Max,
                0.0,
            );
        }
    });
}

// ---------------------------------------------------------------------------
// Player bar
// ---------------------------------------------------------------------------

fn artist_line(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    refs: &[ArtistRef],
    size: f32,
    base: Color32,
    hover: Color32,
) -> bool {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    let font = widgets::font(size);
    let mut clicked = false;
    let mut x = rect.left();
    let aw = rect.width();

    if refs.is_empty() {
        paint_text_row(
            ui,
            rect,
            i18n::t("Unknown artist"),
            font,
            size,
            base,
            Align::Min,
            0.0,
        );
        return false;
    }

    for (i, r) in refs.iter().enumerate() {
        if r.name.is_empty() {
            continue;
        }
        if i > 0 {
            let sep_w = widgets::text_size(ui, "; ", font.clone()).x;
            if x + sep_w > rect.right() {
                break;
            }
            paint_text_row(
                ui,
                Rect::from_min_max(
                    Pos2::new(x, rect.top()),
                    Pos2::new(x + sep_w + 2.0, rect.bottom()),
                ),
                "; ",
                font.clone(),
                size,
                base,
                Align::Min,
                0.0,
            );
            x += sep_w;
        }
        if x >= rect.right() {
            break;
        }
        let mut name_w = widgets::text_size(ui, &r.name, font.clone()).x;
        let mut truncated = false;
        if x + name_w > rect.right() {
            name_w = rect.right() - x;
            truncated = true;
        }
        if name_w <= 2.0 {
            break;
        }
        let seg = Rect::from_min_max(
            Pos2::new(x, rect.top()),
            Pos2::new(x + name_w, rect.bottom()),
        );
        if !r.id.is_empty() {
            let resp = ui
                .allocate_rect(seg, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
            let col = theme::lerp_color(base, hover, ht);
            paint_text_row(
                ui,
                seg,
                &r.name,
                font.clone(),
                size,
                col,
                Align::Min,
                0.0,
            );
            if resp.clicked() {
                clicked = true;
                app.open_artist_by_id(&r.id);
            }
        } else {
            paint_text_row(
                ui,
                seg,
                &r.name,
                font.clone(),
                size,
                base,
                Align::Min,
                0.0,
            );
        }
        x += name_w;
        if truncated {
            break;
        }
    }
    clicked
}

fn wheel_steps(ui: &Ui) -> f32 {
    ui.input(|i| {
        let mut steps = 0.0f32;
        for event in &i.raw.events {
            if let egui::Event::MouseWheel { unit, delta, .. } = event {
                steps += match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * 3.0,
                    egui::MouseWheelUnit::Point => delta.y / 48.0,
                };
            }
        }
        steps
    })
}

struct PlayerBarInfo {
    has_song: bool,
    title: String,
    artist: String,
    artist_display: String,
    cover_title: String,
    cover_key: String,
    cover_id: String,
    refs: Vec<ArtistRef>,
    starred: bool,
}

fn player_bar_info(ctx: &egui::Context, app: &App) -> Arc<PlayerBarInfo> {
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    sig_mix(&mut sig, 7);
    sig_str(&mut sig, i18n::lang());
    sig_mix(&mut sig, app.library_rev as u64);
    sig_mix(&mut sig, app.library_artists.len() as u64);
    if let Some(s) = app.current_song.as_ref() {
        sig_mix(&mut sig, 1);
        sig_str(&mut sig, &s.id);
        sig_str(&mut sig, &s.title);
        sig_str(&mut sig, &s.artist);
        sig_str(&mut sig, &s.artist_id);
        sig_str(&mut sig, &s.album);
        sig_str(&mut sig, &s.album_id);
        sig_str(&mut sig, &s.cover_art);
        sig_mix(&mut sig, (s.artists.len() as u64) << 1 | if app.is_song_starred(s) { 1 } else { 0 });
        for a in &s.artists {
            sig_str(&mut sig, &a.id);
            sig_str(&mut sig, &a.name);
        }
    }
    let cache_id = Id::new("aura_player_bar_info_cache");
    if let Some((cached_sig, info)) = ctx.data(|d| d.get_temp::<(u64, Arc<PlayerBarInfo>)>(cache_id)) {
        if cached_sig == sig {
            return info;
        }
    }
    let info = match app.current_song.as_ref() {
        Some(s) => {
            let title = if s.title.is_empty() {
                i18n::t("Unknown title").to_string()
            } else {
                s.title.clone()
            };
            let refs = app.song_artist_refs(s);
            let display = if !refs.is_empty() && refs.iter().any(|r| !r.name.is_empty()) {
                let mut out = String::new();
                for r in refs.iter().filter(|r| !r.name.is_empty()) {
                    if !out.is_empty() { out.push_str("; "); }
                    out.push_str(&r.name);
                }
                out
            } else if !s.artist.is_empty() {
                s.artist.clone()
            } else {
                i18n::t("Unknown artist").to_string()
            };
            let artist = if display.is_empty() {
                i18n::t("Unknown artist").to_string()
            } else {
                display.clone()
            };
            let cover_title = if s.album.is_empty() { title.clone() } else { s.album.clone() };
            let cover_key = if s.album_id.is_empty() { s.id.clone() } else { s.album_id.clone() };
            PlayerBarInfo {
                has_song: true,
                title,
                artist,
                artist_display: display,
                cover_title,
                cover_key,
                cover_id: s.cover_id(),
                refs,
                starred: app.is_song_starred(s),
            }
        }
        None => PlayerBarInfo {
            has_song: false,
            title: i18n::t("Nothing playing").to_string(),
            artist: i18n::t("Pick a track to start listening").to_string(),
            artist_display: String::new(),
            cover_title: APP_NAME.to_string(),
            cover_key: APP_NAME.to_string(),
            cover_id: String::new(),
            refs: Vec::new(),
            starred: false,
        },
    };
    let info = Arc::new(info);
    ctx.data_mut(|d| d.insert_temp(cache_id, (sig, info.clone())));
    info
}

pub fn draw_player_bar(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    // The player bar follows the active appearance: dark #111 in dark mode,
    // #E5E5E5 in light mode, with matching foreground colours.
    let theme = app.theme();
    let bar_bg = if theme.dark {
        Color32::from_rgba_unmultiplied(0x11, 0x11, 0x11, 0xFA)
    } else {
        Color32::from_rgb(0xE5, 0xE5, 0xE5)
    };
    let w = rect.width();
    let h = rect.height();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    stable_scope(ui, rect, "aura_player_bar", |ui| {
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, bar_bg);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), rect.top()),
                Pos2::new(rect.right(), rect.top() + 1.0),
            ),
            0.0,
            theme::surface_alpha(&theme, 0x18),
        );

        let compact = w < 940.0;
        let pad = 22.0_f32;
        let center_pad = 16.0_f32;
        let volume_w = 122.0_f32;
        let right_btn = 30.0_f32;
        let right_gap = 6.0_f32;
        let right_icons_w = 4.0 * right_btn + 3.0 * right_gap;
        let right_with_volume_w = right_icons_w + 12.0 + volume_w;
        // At the minimum window size the player bar switches to a compact
        // layout: hide the cover and the right-hand utility buttons instead of
        // hiding the track info and volume control. Keep title/artist/favorite,
        // transport + scrubber and the volume slider. In the regular layout
        // reserve enough room for both the utility icons and the volume slider
        // so resizing never makes the volume control disappear.
        let (left_w, right_w) = if compact {
            ((w * 0.26).clamp(190.0, 230.0), volume_w)
        } else {
            let flank = if w >= 1180.0 { 336.0_f32 } else { 220.0_f32 };
            (flank, flank.max(right_with_volume_w))
        };
        let show_cover = !compact;
        let show_text = true;
        let show_right_icons = !compact;
        let show_volume = true;
        // The title/artist block sits 3px below the bar centre so it
        // optically matches the cover art.
        let text_center_y = rect.center().y + 3.0;

        // --- Left: artwork, title / artist, favourite ---
        let mut cover_size = 72.0_f32;
        if cover_size > h - 16.0 {
            cover_size = 44.0_f32.max(h - 16.0);
        }
        let info_w = left_w;
        let info_left = rect.left() + pad;
        let info = player_bar_info(ui.ctx(), app);
        let title = &info.title;
        let artist = &info.artist;
        let artist_display = &info.artist_display;
        let cover_title = &info.cover_title;
        let cover_key = &info.cover_key;
        let cover_id = &info.cover_id;

        let cover_x = info_left;
        let cy = rect.top() + (h - cover_size) / 2.0;
        let cover_rect = Rect::from_min_size(Pos2::new(cover_x, cy), Vec2::splat(cover_size));
        if show_cover {
            theme::fill_rrect(
                ui.painter(),
                Rect::from_min_size(
                    Pos2::new(cover_rect.left() + 2.0, cover_rect.top() + 3.0),
                    Vec2::splat(cover_size),
                ),
                10.0,
                Color32::from_black_alpha(0x50),
            );

            // Interaction for the cover is registered before painting the cover.
            let mut cover_clicked = false;
            let mut cover_menu: Option<Pos2> = None;
            if info.has_song {
                let resp = ui
                    .allocate_rect(cover_rect, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if resp.secondary_clicked() {
                    cover_menu = Some(pointer_pos_or(ui, cover_rect.center()));
                } else if resp.clicked() {
                    cover_clicked = true;
                }
            }
            let cover_hover = if ui.rect_contains_pointer(cover_rect) { 1.0 } else { 0.0 };
            widgets::paint_cover(
                ui,
                &mut app.images,
                cover_rect,
                &cover_title,
                &cover_key,
                &cover_id,
                9.0,
                cover_hover,
            );
            if cover_clicked {
                app.toggle_now_playing();
            }
            if let Some(pos) = cover_menu {
                if let Some(song) = app.current_song.clone() {
                    open_track_menu(app, song, pos);
                }
            }
        }
        let content_x = if show_cover {
            cover_rect.right() + 14.0
        } else {
            info_left
        };

        if info.has_song {
            // Title / artist block.
            if show_text {
                let tx = content_x;
                let heart_size = 26.0_f32;
                let heart_gap = 10.0_f32;
                let mut max_text_w = info_w - (tx - info_left) - heart_gap - heart_size - 2.0;
                if max_text_w > 200.0 {
                    max_text_w = 200.0;
                }
                if max_text_w < 0.0 {
                    max_text_w = 0.0;
                }
                let title_font = widgets::bold_font(15.0);
                let artist_font = widgets::font(13.0);
                let title_w = widgets::text_size(ui, &title, title_font.clone())
                    .x
                    .min(max_text_w);
                let artist_w = widgets::text_size(ui, &artist_display, artist_font.clone())
                    .x
                    .min(max_text_w);
                let mut text_w = title_w.max(artist_w);
                if text_w < 24.0 {
                    text_w = 24.0_f32.min(max_text_w);
                }

                let title_rect = Rect::from_min_max(
                    Pos2::new(tx, text_center_y - 18.0),
                    Pos2::new(tx + title_w, text_center_y - 1.0),
                );
                let title_resp = ui
                    .allocate_rect(title_rect, Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if title_resp.secondary_clicked() {
                    if let Some(song) = app.current_song.clone() {
                        open_track_menu(app, song, pointer_pos_or(ui, title_rect.center()));
                    }
                } else if title_resp.clicked() {
                    if let Some(song) = app.current_song.clone() {
                        open_song_album_or_artist(app, &song);
                    }
                }
                let ht = theme::animate_hover(ui.ctx(), title_resp.id, title_resp.hovered() || title_resp.is_pointer_button_down_on());
                let title_col = theme::lerp_color(theme.text, theme.accent, ht);
                paint_text_row(
                    ui,
                    title_rect,
                    &title,
                    title_font,
                    15.0,
                    title_col,
                    Align::Min,
                    0.0,
                );

                let artist_rect = Rect::from_min_max(
                    Pos2::new(tx, text_center_y),
                    Pos2::new(tx + text_w, text_center_y + 18.0),
                );
                let _ = artist_line(
                    app,
                    ui,
                    artist_rect,
                    &info.refs,
                    13.0,
                    theme.text_dim,
                    theme.accent,
                );

                // Favourite heart.
                let mut hx = tx + text_w + heart_gap;
                if hx + heart_size > info_left + info_w {
                    hx = info_left + info_w - heart_size;
                }
                if hx >= tx && hx + heart_size <= info_left + info_w {
                    let heart_rect = Rect::from_min_size(
                        Pos2::new(hx, rect.center().y - heart_size / 2.0),
                        Vec2::splat(heart_size),
                    );
                    let starred = info.starred;
                    let tint = if starred { theme.accent } else { theme.text_dim };
                    let h_resp = ui
                        .allocate_rect(heart_rect, Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let ht = theme::animate_hover(ui.ctx(), h_resp.id, h_resp.hovered() || h_resp.is_pointer_button_down_on());
                    if ht > 0.001 {
                        theme::fill_rrect(
                            ui.painter(),
                            heart_rect,
                            heart_size / 2.0,
                            theme::hover_alpha(&theme, (0x14 as f32 * ht).round() as u8),
                        );
                    }
                    if starred {
                        let hr = Rect::from_center_size(heart_rect.center(), Vec2::splat(16.0));
                        paint_heart_filled(ui.painter(), hr, tint);
                    } else {
                        widgets::paint_icon_centered(
                            ui,
                            &mut app.images,
                            heart_rect,
                            "heart",
                            16.0,
                            IconColor::Custom(tint),
                        );
                    }
                    if h_resp.clicked() {
                        if let Some(song) = app.current_song.clone() {
                            if !song.id.is_empty() {
                                app.toggle_favorite(&song);
                            }
                        }
                    }
                }
            }
        } else if show_text {
            let tx = content_x;
            let mut max_w = info_w - (tx - info_left) - 10.0 - 26.0 - 2.0;
            if max_w > 200.0 {
                max_w = 200.0;
            }
            let max_w = max_w.max(0.0);
            let title_rect = Rect::from_min_max(
                Pos2::new(tx, text_center_y - 18.0),
                Pos2::new(tx + max_w, text_center_y - 1.0),
            );
            paint_text_row(
                ui,
                title_rect,
                &title,
                widgets::bold_font(15.0),
                15.0,
                theme.text,
                Align::Min,
                0.0,
            );
            let artist_rect = Rect::from_min_max(
                Pos2::new(tx, text_center_y),
                Pos2::new(tx + max_w, text_center_y + 18.0),
            );
            paint_text_row(
                ui,
                artist_rect,
                &artist,
                widgets::font(13.0),
                13.0,
                theme.text_dim,
                Align::Min,
                0.0,
            );
        }

        // --- Centre: transport + scrubber ---
        let mut center_x = rect.left() + pad + left_w + center_pad;
        let mut center_w = w - 2.0 * pad - left_w - right_w - 2.0 * center_pad;
        if center_w < 260.0 {
            center_w = 260.0;
            center_x = rect.left() + (w - center_w) / 2.0;
        }
        if center_w > 760.0 {
            center_w = 760.0;
            center_x = rect.left() + (w - center_w) / 2.0;
        }

        let btn_size = 30.0_f32;
        let play_size = 36.0_f32;
        let gap = 20.0_f32;
        let total_btns = btn_size * 4.0 + play_size + gap * 4.0;
        let mut bx = center_x + (center_w - total_btns) / 2.0;
        let total_h = play_size + 8.0 + 22.0;
        let start_y = rect.top() + (h - total_h) / 2.0;
        let by = start_y + (play_size - btn_size) / 2.0;
        let hover_bg = Some(theme::hover_alpha(&theme, 0x12));

        let shuffle_tint = if app.shuffle { theme.accent } else { theme.text_dim };
        let shuffle_rect = Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn_size));
        let r = icon_button_custom(
            ui,
            &mut app.images,
            shuffle_rect,
            "shuffle",
            18.0,
            shuffle_tint,
            hover_bg,
            8.0,
        );
        if r.clicked() {
            app.toggle_shuffle();
        }
        bx += btn_size + gap;

        let prev_rect = Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn_size));
        let r = icon_button_custom(
            ui,
            &mut app.images,
            prev_rect,
            "prev",
            18.0,
            theme.text_dim,
            hover_bg,
            8.0,
        );
        if r.clicked() {
            app.prev_track();
        }
        bx += btn_size + gap;

        // Play / pause circle.
        let play_rect = Rect::from_min_size(Pos2::new(bx, start_y), Vec2::splat(play_size));
        let play_disabled = app.current_song.is_none() && app.queue.is_empty();
        let playing = app.playing;
        let play_icon = if playing { "pause" } else { "play" };
        let play_resp = ui
            .allocate_rect(play_rect, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let mut play_bg = theme.text;
        let mut play_fg = theme.base;
        let play_ht = if play_disabled { 0.0 } else { theme::animate_hover(ui.ctx(), play_resp.id, play_resp.hovered()) };
        if play_disabled {
            play_bg = theme::with_alpha(play_bg, 0x66);
            play_fg = theme::with_alpha(play_fg, 0x80);
        } else {
            if play_ht > 0.001 {
                play_bg = theme::lerp_color(play_bg, theme.text, 0.08 * play_ht);
            }
            if play_resp.is_pointer_button_down_on() {
                play_bg = theme::lerp_color(play_bg, theme.base, 0.10);
            }
        }
        theme::fill_rrect(ui.painter(), play_rect, play_size / 2.0, play_bg);
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            play_rect,
            play_icon,
            18.0,
            IconColor::Custom(play_fg),
        );
        if play_resp.clicked() && !play_disabled {
            app.toggle_play();
        }
        bx += play_size + gap;

        let next_rect = Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn_size));
        let r = icon_button_custom(
            ui,
            &mut app.images,
            next_rect,
            "next",
            18.0,
            theme.text_dim,
            hover_bg,
            8.0,
        );
        if r.clicked() {
            app.next_track();
        }
        bx += btn_size + gap;

        let repeat_one = app.repeat == "one";
        let repeat_on = app.repeat != "off";
        let repeat_icon = if repeat_one { "repeat-one" } else { "repeat" };
        let repeat_tint = if repeat_on { theme.accent } else { theme.text_dim };
        let repeat_rect = Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn_size));
        let r = icon_button_custom(
            ui,
            &mut app.images,
            repeat_rect,
            repeat_icon,
            18.0,
            repeat_tint,
            hover_bg,
            8.0,
        );
        if r.clicked() {
            app.cycle_repeat();
        }

        // Scrubber: elapsed left, slider, remaining right.
        let scrub_y = start_y + play_size + 8.0;
        let scrub_h = 22.0_f32;
        let time_w = 44.0_f32;
        let pos_ms = app.audio_position_ms().max(0);
        let dur_ms = if app.duration_ms > 0 {
            app.duration_ms
        } else {
            app.current_song
                .as_ref()
                .map(|s| s.duration as i64 * 1000)
                .unwrap_or(0)
        };
        let drag_preview = app.ui.drag_seek;
        let shown_pos = if let Some(f) = drag_preview {
            (f.clamp(0.0, 1.0) as f64 * dur_ms as f64) as i64
        } else { pos_ms };
        let remaining = (dur_ms - shown_pos).max(0);
        paint_text_row(
            ui,
            Rect::from_min_size(
                Pos2::new(center_x, scrub_y),
                Vec2::new(time_w, scrub_h),
            ),
            &format_millis(shown_pos),
            widgets::font(12.0),
            12.0,
            theme.text_dim,
            Align::Max,
            0.0,
        );
        let slider_x = center_x + time_w + 10.0;
        let slider_w = center_w - 2.0 * time_w - 20.0;
        if slider_w > 10.0 {
            let slider_rect = Rect::from_min_size(
                Pos2::new(slider_x, scrub_y),
                Vec2::new(slider_w, scrub_h),
            );
            let frac = drag_preview.unwrap_or_else(|| app.fraction());
            let enabled = app.current_song.is_some();
            let was_dragging = drag_preview.is_some();
            let ev = widgets::draw_slider_events(ui, slider_rect, frac, &theme, enabled);
            if let Some(f) = ev.value {
                app.ui.drag_seek = Some(f);
            }
            if let Some(f) = ev.released {
                app.ui.drag_seek = None;
                app.seek_fraction(f);
            } else if was_dragging && !ev.dragging && !ui.input(|i| i.pointer.primary_down()) {
                if let Some(f) = app.ui.drag_seek.take() {
                    app.seek_fraction(f);
                }
            }
        }
        paint_text_row(
            ui,
            Rect::from_min_size(
                Pos2::new(center_x + center_w - time_w, scrub_y),
                Vec2::new(time_w, scrub_h),
            ),
            &format!("-{}", format_millis(remaining)),
            widgets::font(12.0),
            12.0,
            theme.text_dim,
            Align::Min,
            0.0,
        );

        // --- Right: lyrics, tuner, queue, fullscreen, volume ---
        // Match the compact fullscreen controls: same 18 px glyphs / 30 px hit
        // targets, vertically aligned with the transport row.
        let controls_row_cy = start_y + play_size / 2.0;
        let right_x = rect.left() + w - pad - right_w;
        let volume_shown = show_volume;
        let icons: [(&str, &str, bool); 4] = [
            (
                "lyrics",
                "lyrics",
                app.ui.lyrics_open || app.ui.now_playing_open,
            ),
            ("tuner", "tuner", app.ui.tuner_open || app.pitch_semitones != 0),
            ("queue", "queue", app.ui.queue_open),
            ("fullscreen", "fullscreen", app.ui.now_playing_open),
        ];
        let mut group_w = 0.0_f32;
        if show_right_icons {
            group_w += icons.len() as f32 * right_btn
                + (icons.len() as f32 - 1.0) * right_gap;
        }
        if volume_shown {
            if show_right_icons {
                group_w += 12.0;
            }
            group_w += volume_w;
        }
        let mut gx = right_x + right_w - group_w;
        let gy = controls_row_cy - right_btn / 2.0;
        if show_right_icons {
            for (i, (name, icon, active)) in icons.iter().enumerate() {
                let tint = if *active { theme.accent } else { theme.text_dim };
                let btn_rect = Rect::from_min_size(Pos2::new(gx, gy), Vec2::splat(right_btn));
                let r = icon_button_custom(
                    ui,
                    &mut app.images,
                    btn_rect,
                    icon,
                    18.0,
                    tint,
                    hover_bg,
                    8.0,
                );
                if r.clicked() {
                    match *name {
                        "lyrics" => app.toggle_lyrics(),
                        "tuner" => {
                            if app.current_song.is_some() {
                                app.toggle_tuner();
                            }
                        }
                        "queue" => app.toggle_queue(),
                        "fullscreen" => {
                            if app.ui.now_playing_open || app.current_song.is_some() {
                                app.toggle_now_playing();
                            }
                        }
                        _ => {}
                    }
                }
                gx += right_btn;
                if i != icons.len() - 1 {
                    gx += right_gap;
                }
            }
        }
        if volume_shown {
            if show_right_icons {
                gx += 12.0;
            }
            let vol_rect = Rect::from_min_size(
                Pos2::new(gx, controls_row_cy - 14.0),
                Vec2::new(volume_w, 28.0),
            );
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                Rect::from_min_size(
                    Pos2::new(vol_rect.left(), vol_rect.center().y - 7.5),
                    Vec2::splat(15.0),
                ),
                "volume",
                15.0,
                IconColor::Custom(theme.text_dim),
            );
            let sx = vol_rect.left() + 15.0 + 7.0;
            let sw = (volume_w - 22.0).max(20.0);
            let slider_h = 26.0_f32;
            let vol_slider_rect = Rect::from_min_size(
                Pos2::new(sx, vol_rect.center().y - slider_h / 2.0),
                Vec2::new(sw, slider_h),
            );
            // Go stores volume as linear gain and displays the perceptual
            // (cubic-root) percentage on the slider.
            let mut val = (app.cfg.volume as f32).clamp(0.0, 1.0).cbrt();
            if ui.rect_contains_pointer(vol_slider_rect) {
                let steps = wheel_steps(ui);
                if steps.abs() > 0.001 {
                    let old_val = val;
                    val = (val + steps * 0.05).clamp(0.0, 1.0);
                    if (val - old_val).abs() > 0.0001 {
                        app.set_volume(val * val * val);
                    }
                    // Keep the wheel from scrolling anything behind the bar.
                    ui.ctx().input_mut(|i| {
                        i.raw_scroll_delta = Vec2::ZERO;
                        i.smooth_scroll_delta = Vec2::ZERO;
                    });
                }
            }
            if let Some(v) = widgets::draw_slider(ui, vol_slider_rect, val, &theme, true) {
                app.set_volume(v * v * v);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Right pane: Up Next (queue) / Lyrics
// ---------------------------------------------------------------------------

pub fn draw_right_pane(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let theme = app.theme();
    let w = rect.width();
    let h = rect.height();
    if w <= 1.0 || h <= 1.0 {
        return;
    }

    // While the lyrics sheet is visible, make sure a fetch has been kicked off.
    if app.ui.lyrics_open
        && app.lyrics.doc.lines.is_empty()
        && !app.lyrics.loading
        && app.lyrics.track_key.is_empty()
        && app.current_song.is_some()
    {
        app.ensure_lyrics();
    }

    stable_scope(ui, rect, "aura_right_pane", |ui| {
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(0x38));
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(rect.left(), rect.top()),
                Pos2::new(rect.left() + 1.0, rect.bottom()),
            ),
            0.0,
            theme::surface_alpha(&theme, 0x12),
        );

        let top_pad = 58.0_f32;
        let title = if app.ui.lyrics_open {
            i18n::t("Lyrics")
        } else {
            i18n::t("Up Next")
        };
        paint_text(
            ui,
            Rect::from_min_size(
                Pos2::new(rect.left() + 20.0, rect.top() + top_pad - 3.0),
                Vec2::new((w - 100.0).max(40.0), 58.0),
            ),
            title,
            widgets::heading_font(46.0),
            theme.text,
            Align2::LEFT_TOP,
            true,
        );

        // Circular close button, top-right.
        let close_size = 30.0_f32;
        let close_rect = Rect::from_min_size(
            Pos2::new(
                rect.right() - 18.0 - close_size,
                rect.top() + top_pad + 4.0,
            ),
            Vec2::splat(close_size),
        );
        let close_resp = ui
            .allocate_rect(close_rect, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let close_t = theme::animate_hover(ui.ctx(), close_resp.id, close_resp.hovered() || close_resp.is_pointer_button_down_on());
        let close_a = (0x14 as f32 + (0x24 - 0x14) as f32 * close_t).round() as u8;
        let close_bg = theme::surface_alpha(&theme, close_a);
        theme::fill_rrect(ui.painter(), close_rect, close_size / 2.0, close_bg);
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            close_rect,
            "close",
            13.0,
            IconColor::Custom(theme.text_dim),
        );
        if close_resp.clicked() {
            if app.ui.lyrics_open {
                app.toggle_lyrics();
            } else {
                app.toggle_queue();
            }
        }

        let header_h;
        if app.ui.queue_open {
            // Quiet shuffle / repeat controls, right aligned under the title.
            let ctrl = 26.0_f32;
            let mut cx = rect.right() - 16.0 - ctrl;
            let cy = rect.top() + top_pad + 44.0;
            let hover = Some(theme::hover_alpha(&theme, 0x12));

            let repeat_on = app.repeat != "off";
            let repeat_icon = if app.repeat == "one" {
                "repeat-one"
            } else {
                "repeat"
            };
            let repeat_tint = if repeat_on { theme.accent } else { theme.text_dim };
            let rr = Rect::from_min_size(Pos2::new(cx, cy), Vec2::splat(ctrl));
            let resp = icon_button_custom(
                ui,
                &mut app.images,
                rr,
                repeat_icon,
                15.0,
                repeat_tint,
                hover,
                8.0,
            );
            if resp.clicked() {
                app.cycle_repeat();
            }
            cx -= ctrl + 2.0;

            let shuf_tint = if app.shuffle { theme.accent } else { theme.text_dim };
            let sr = Rect::from_min_size(Pos2::new(cx, cy), Vec2::splat(ctrl));
            let resp = icon_button_custom(
                ui,
                &mut app.images,
                sr,
                "shuffle",
                15.0,
                shuf_tint,
                hover,
                8.0,
            );
            if resp.clicked() {
                app.toggle_shuffle();
            }
            header_h = (cy - rect.top()) + ctrl + 8.0;
        } else {
            header_h = top_pad + 54.0;
        }

        let content_rect = Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + header_h),
            rect.max,
        );
        if content_rect.height() <= 0.0 {
            return;
        }
        if app.ui.lyrics_open {
            draw_lyrics_view(app, ui, content_rect, "pane:lyrics");
        } else {
            draw_queue_view(app, ui, content_rect);
        }
    });
}

// ---------------------------------------------------------------------------
// Queue view
// ---------------------------------------------------------------------------

pub fn draw_queue_view(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let theme = app.theme();
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    stable_scope(ui, rect, "aura_queue_view", |ui| {
        let n = app.queue.len();
        // Go's scroll areas reserve 14dp on the right for the scrollbar gutter
        // (8dp bar + 6dp gap); the queue pane hides it for lyrics only.
        let gutter = if rect.width() - 14.0 >= 40.0 { 14.0_f32 } else { 0.0 };
        let left_pad = 10.0_f32;
        let right_pad = 10.0_f32 + gutter;
        let inner_w_ref = (rect.width() - left_pad - right_pad).max(1.0);
        if n == 0 {
            let msg_rect = Rect::from_min_max(
                Pos2::new(rect.left() + left_pad, rect.top() + 2.0),
                Pos2::new(
                    rect.left() + left_pad + inner_w_ref,
                    (rect.bottom() - 14.0).max(rect.top() + 2.0),
                ),
            );
            paint_text_centered_wrapped(
                ui,
                msg_rect,
                i18n::t("The queue is empty. Play an album or a song to fill it."),
                widgets::font(15.0),
                theme.text_dim,
            );
            return;
        }

        let row_h = 64.0_f32;
        let top_pad = 2.0_f32;
        let bottom_pad = 14.0_f32;
        let buffer = 4.0_f32;
        let total_h = top_pad + n as f32 * row_h + bottom_pad;
        let pos = {
            let p = app.queue_pos;
            if p < 0 || p as usize >= n { 0 } else { p as usize }
        };
        let current_pos = app.queue_pos;

        let mut clicked_idx: Option<i32> = None;
        let mut right_menu: Option<(Song, Pos2)> = None;
        let queue_scroll_id = Id::new("aura_queue_scroll_offset");
        let queue_scroll_off = ui
            .data(|d| d.get_temp::<f32>(queue_scroll_id))
            .unwrap_or(0.0);

        // Move the queue out while drawing so rows can borrow songs directly
        // instead of cloning every visible entry each frame. Restore it before
        // handling any click actions below.
        let queue = std::mem::take(&mut app.queue);
        let queue_out = ScrollArea::vertical()
            .id_salt("aura_queue_scroll")
            .auto_shrink([false, false])
            .vertical_scroll_offset(queue_scroll_off)
            .show_viewport(ui, |ui, viewport| {
                let origin = ui.max_rect().min;
                ui.set_height(total_h);

                let inner_w = inner_w_ref;
                let inner_x = rect.left() + left_pad;
                let first = (((viewport.min.y - top_pad) / row_h).floor() as i64 - buffer as i64)
                    .max(0) as usize;
                let last_excl =
                    ((((viewport.max.y - top_pad) / row_h).ceil() as i64) + buffer as i64 + 1)
                        .max(0) as usize;
                let end = last_excl.min(n);
                if first >= end {
                    return;
                }

                for row in first..end {
                    let orig = (pos + row) % n;
                    let song = &queue[orig];
                    let row_idx = first + row;
                    let y = origin.y + top_pad + row_idx as f32 * row_h;
                    let row_rect = Rect::from_min_size(
                        Pos2::new(inner_x, y),
                        Vec2::new(inner_w, row_h),
                    );
                    let resp = ui
                        .allocate_rect(row_rect, Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
                    if ht > 0.001 {
                        theme::fill_rrect(
                            ui.painter(),
                            row_rect,
                            8.0,
                            theme::hover_alpha(&theme, (0x12 as f32 * ht).round() as u8),
                        );
                    }

                    // Cover thumbnail.
                    let thumb = 46.0_f32;
                    let cover_rect = Rect::from_min_size(
                        Pos2::new(row_rect.left() + 4.0, row_rect.center().y - thumb / 2.0),
                        Vec2::splat(thumb),
                    );
                    let title: &str = if song.title.is_empty() {
                        i18n::t("Unknown title")
                    } else {
                        song.title.as_str()
                    };
                    let cover_id: &str = if !song.cover_art.is_empty() {
                        song.cover_art.as_str()
                    } else if !song.album_id.is_empty() {
                        song.album_id.as_str()
                    } else {
                        song.id.as_str()
                    };
                    widgets::paint_cover(
                        ui,
                        &mut app.images,
                        cover_rect,
                        title,
                        &song.id,
                        cover_id,
                        6.0,
                        if resp.hovered() { 1.0 } else { 0.0 },
                    );

                    let tx = row_rect.left() + 4.0 + thumb + 11.0;
                    let dur_w = 44.0_f32;
                    let text_right = row_rect.right() - dur_w - 6.0;
                    let title_color = if orig as i32 == current_pos {
                        theme.accent
                    } else {
                        theme.text
                    };
                    paint_text_row(
                        ui,
                        Rect::from_min_max(
                            Pos2::new(tx, row_rect.center().y - 19.0),
                            Pos2::new(text_right, row_rect.center().y - 1.0),
                        ),
                        title,
                        widgets::font(15.0),
                        15.0,
                        title_color,
                        Align::Min,
                        0.0,
                    );
                    let refs = app.song_artist_refs(song);
                    let artist_rect = Rect::from_min_max(
                        Pos2::new(tx, row_rect.center().y + 1.0),
                        Pos2::new(text_right, row_rect.center().y + 19.0),
                    );
                    let artist_clicked = artist_line(
                        app,
                        ui,
                        artist_rect,
                        &refs,
                        13.0,
                        theme.text_dim,
                        theme.accent,
                    );
                    paint_text_row(
                        ui,
                        Rect::from_min_max(
                            Pos2::new(row_rect.right() - dur_w, row_rect.top()),
                            Pos2::new(row_rect.right() - 4.0, row_rect.bottom()),
                        ),
                        &format_duration(song.duration as i64),
                        widgets::font(13.0),
                        13.0,
                        theme.text_dim,
                        Align::Max,
                        0.0,
                    );

                    if resp.secondary_clicked() {
                        right_menu = Some((song.clone(), pointer_pos_or(ui, row_rect.center())));
                    } else if resp.clicked() && !artist_clicked {
                        clicked_idx = Some(orig as i32);
                    }
                }
            });
        app.queue = queue;
        ui.data_mut(|d| d.insert_temp(queue_scroll_id, queue_out.state.offset.y));

        if let Some(idx) = clicked_idx {
            app.queue_play_at(idx);
        }
        if let Some((song, pos)) = right_menu {
            open_track_menu(app, song, pos);
        }
    });
}

// ---------------------------------------------------------------------------
// Lyrics view
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct LyricsScrollState {
    last_active: Option<usize>,
    prev_active: Option<usize>,
    anim_start: f64,
    browsing_until: f64,
    pending: Option<f32>,
    was_browsing: bool,
    offset: f32,
    scroll_target: f32,
    scroll_from: f32,
    scroll_start: f64,
    translation_seen: usize,
}

fn lyric_opacity_at(target: usize, idx: usize) -> f32 {
    let d = target.abs_diff(idx);
    match d {
        0 => 1.0,
        1 => 0.28,
        2 => 0.16,
        _ => 0.0,
    }
}

fn lyric_scale_at(target: usize, idx: usize) -> f32 {
    if target == idx { 1.0 } else { 0.66 }
}

/// Extract the visual rows of an already-wrapped galley as strings + row
/// heights. Keeping these breaks fixed while a lyric line animates its scale
/// prevents words from jumping between lines mid-animation.
fn lyric_row_groups(galley: &egui::Galley, text: &str) -> Vec<(String, f32)> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(galley.rows.len().max(1));
    for row in &galley.rows {
        let n_ex = row.char_count_excluding_newline();
        let end = (pos + n_ex).min(chars.len());
        let s: String = chars[pos..end].iter().collect();
        out.push((s, row.size.y));
        pos = (pos + row.char_count_including_newline()).min(chars.len());
    }
    if out.is_empty() {
        out.push((text.to_string(), galley.size().y.max(1.0)));
    }
    out
}

fn sig_mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x1000_0000_01b3);
}

fn sig_str(h: &mut u64, s: &str) {
    sig_mix(h, s.len() as u64);
    for &b in s.as_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x1000_0000_01b3);
    }
}

fn sig_translations(h: &mut u64, map: &std::collections::HashMap<String, String>) {
    let mut xor = 0u64;
    let mut sum = 0u64;
    for (k, v) in map {
        let mut e = 0xcbf2_9ce4_8422_2325u64;
        sig_str(&mut e, k);
        sig_str(&mut e, v);
        xor ^= e;
        sum = sum.wrapping_add(e);
    }
    sig_mix(h, map.len() as u64);
    sig_mix(h, xor);
    sig_mix(h, sum);
}

struct LyricGroupCache {
    text: String,
    height: f32,
    galley: Arc<egui::Galley>,
}

struct LyricTranslationCache {
    galley: Arc<egui::Galley>,
}

struct LyricsLayoutCache {
    sig: u64,
    rows: Vec<crate::lyrics::DisplayRow>,
    heights: Vec<f32>,
    row_heights: Vec<f32>,
    offsets: Vec<f32>,
    row_groups: Vec<Vec<LyricGroupCache>>,
    base_galleys: Vec<Option<Arc<egui::Galley>>>,
    translations: Vec<Option<LyricTranslationCache>>,
    visible_translation_count: usize,
}

fn lyrics_view_layout(
    ui: &egui::Ui,
    app: &App,
    key: &str,
    inner_w: f32,
    active_size: f32,
    spacing: f32,
    show_translations: bool,
) -> Arc<LyricsLayoutCache> {
    let doc = &app.lyrics.doc;
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    sig_mix(&mut sig, 1);
    sig_str(&mut sig, key);
    sig_str(&mut sig, &app.lyrics.track_key);
    sig_str(&mut sig, &doc.title);
    sig_str(&mut sig, &doc.artist);
    sig_str(&mut sig, i18n::lang());
    sig_mix(&mut sig, doc.lines.len() as u64);
    sig_mix(&mut sig, doc.timed as u64);
    sig_mix(&mut sig, doc.instrumental as u64);
    for line in &doc.lines {
        sig_mix(&mut sig, line.time.to_bits());
        sig_str(&mut sig, &line.text);
    }
    sig_mix(&mut sig, inner_w.to_bits() as u64);
    sig_mix(&mut sig, active_size.to_bits() as u64);
    sig_mix(&mut sig, spacing.to_bits() as u64);
    sig_mix(&mut sig, show_translations as u64);
    sig_mix(&mut sig, ui.ctx().pixels_per_point().to_bits() as u64);
    sig_mix(&mut sig, crate::theme::font_cache_key(ui.ctx()));
    if show_translations {
        sig_translations(&mut sig, &app.lyrics.translation);
    }
    let cache_id = Id::new("aura_lyrics_view_layout_cache");
    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<Arc<LyricsLayoutCache>>(cache_id)) {
        if cached.sig == sig {
            return cached;
        }
    }
    let rows = crate::lyrics::display_rows(doc);
    let n = rows.len();
    let base_font = widgets::bold_font(active_size);
    let trans_size = (active_size * 0.62).clamp(12.0, 17.0);
    let trans_font = widgets::font(trans_size);
    let trans_gap = 4.0_f32;
    let mut heights: Vec<f32> = Vec::with_capacity(n);
    let mut row_heights: Vec<f32> = Vec::with_capacity(n);
    let mut row_groups: Vec<Vec<LyricGroupCache>> = Vec::with_capacity(n);
    let mut base_galleys: Vec<Option<Arc<egui::Galley>>> = Vec::with_capacity(n);
    let mut translations: Vec<Option<LyricTranslationCache>> = Vec::with_capacity(n);
    let mut offsets: Vec<f32> = Vec::with_capacity(n + 1);
    offsets.push(0.0);
    let mut running = 0.0_f32;
    let mut visible_translation_count = 0usize;
    for row in &rows {
        let txt = &row.text;
        if txt.trim().is_empty() {
            heights.push(active_size);
            row_groups.push(Vec::new());
            base_galleys.push(None);
        } else {
            let galley = ui.fonts(|f| {
                f.layout(txt.clone(), base_font.clone(), Color32::PLACEHOLDER, inner_w)
            });
            heights.push(galley.size().y.max(active_size));
            let groups = lyric_row_groups(&galley, txt)
                .into_iter()
                .map(|(text, height)| {
                    let g = ui.fonts(|f| {
                        f.layout_no_wrap(text.clone(), base_font.clone(), Color32::PLACEHOLDER)
                    });
                    LyricGroupCache { text, height, galley: g }
                })
                .collect();
            row_groups.push(groups);
            base_galleys.push(Some(galley));
        }
        let trans = if show_translations {
            app.lyrics
                .translation
                .get(txt)
                .filter(|v| !v.is_empty())
                .map(|tr| {
                    let g = ui.fonts(|f| {
                        f.layout(tr.clone(), trans_font.clone(), Color32::PLACEHOLDER, inner_w)
                    });
                    LyricTranslationCache { galley: g }
                })
        } else {
            None
        };
        let trans_h = trans
            .as_ref()
            .map(|t| t.galley.size().y + trans_gap)
            .unwrap_or(0.0);
        if trans.is_some() {
            visible_translation_count += 1;
        }
        translations.push(trans);
        let row_h = heights[heights.len() - 1] + trans_h;
        row_heights.push(row_h);
        running += row_h + spacing;
        offsets.push(running);
    }
    let layout = Arc::new(LyricsLayoutCache {
        sig,
        rows,
        heights,
        row_heights,
        offsets,
        row_groups,
        base_galleys,
        translations,
        visible_translation_count,
    });
    ui.ctx().data_mut(|d| d.insert_temp(cache_id, layout.clone()));
    layout
}

pub fn draw_lyrics_view(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect, key: &str) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let theme = app.theme();
    let karaoke = app.cfg.beta_karaoke_lyrics;
    let lyrics_sec = app.lyrics_time_sec();
    let playing = app.playing;

    if app.lyrics.doc.lines.is_empty()
        && !app.lyrics.loading
        && app.lyrics.track_key.is_empty()
        && app.current_song.is_some()
    {
        app.ensure_lyrics();
    }
    if !app.lyrics.doc.lines.is_empty() && app.lyrics.doc.timed {
        app.update_lyrics_active();
    }

    stable_scope(ui, rect, "aura_lyrics_view", |ui| {
        let loading = app.lyrics.loading;
        let translation_loading = app.lyrics.translation_loading;
        let has_translation = app
            .lyrics
            .translation
            .values()
            .any(|v| !v.is_empty());
        let translation_active = app.cfg.translate_lyrics
            && (has_translation || translation_loading);

        if app.lyrics.doc.lines.is_empty() {
            // Go's lyricsView shows snapshot Lyrics.Message (the controller
            // sets "Loading lyrics..." while fetching, or the error/empty
            // message) centred in a 4-line block, with no retry button here.
            let message: std::borrow::Cow<'_, str> = if loading {
                if app.lyrics.message.trim().is_empty() {
                    std::borrow::Cow::Borrowed(i18n::t("Loading lyrics..."))
                } else {
                    std::borrow::Cow::Borrowed(i18n::t(&app.lyrics.message))
                }
            } else if app.lyrics.message.trim().is_empty() {
                std::borrow::Cow::Borrowed(i18n::t("Play a track to load lyrics."))
            } else {
                std::borrow::Cow::Borrowed(i18n::t(&app.lyrics.message))
            };
            let msg_h = (15.0_f32 * 4.0).min((rect.height() - 8.0).max(20.0));
            let y = ((rect.height() - msg_h) / 2.0).max(0.0);
            let msg_rect = Rect::from_min_size(
                Pos2::new(rect.left(), rect.top() + y),
                Vec2::new(rect.width(), msg_h),
            );
            paint_text_centered_wrapped(
                ui,
                msg_rect,
                &message,
                widgets::font(15.0),
                theme::with_alpha(theme.text, 0x8C),
            );
            return;
        }

        let w = rect.width();
        let h = rect.height();
        // Compact right-pane lyrics: 26px active lines (22 below 420px high),
        // 24dp side padding and 18dp spacing (14dp below 420px), matching Go.
        let pad_x = 24.0_f32;
        let mut active_size = 26.0_f32;
        let mut spacing = 18.0_f32;
        if h < 420.0 {
            active_size = 22.0_f32;
            spacing = 14.0_f32;
        }
        let inner_w = (w - 2.0 * pad_x).max(60.0);
        let top_spacer = h * 0.30;
        let bottom_spacer = h * 0.35;
        let show_translations = app.cfg.translate_lyrics;
        let timed = app.lyrics.doc.timed;
        let instrumental = app.lyrics.doc.instrumental;
        let layout = lyrics_view_layout(
            ui,
            app,
            key,
            inner_w,
            active_size,
            spacing,
            show_translations,
        );
        let trans_gap = 4.0_f32;
        let n = layout.rows.len();
        let heights = &layout.heights;
        let row_heights = &layout.row_heights;
        let offsets = &layout.offsets;

        let active: Option<usize> = if timed {
            Some(crate::lyrics::active_row_index(&layout.rows, lyrics_sec).min(n.saturating_sub(1)))
        } else {
            None
        };
        let content_h = top_spacer + offsets[n] + bottom_spacer;
        let base_font = widgets::bold_font(active_size);

        let sid = Id::new((
            "aura_lyrics_scroll_state",
            key,
            app.lyrics.doc.title.as_str(),
            app.lyrics.doc.artist.as_str(),
            n,
            app.lyrics.track_key.as_str(),
        ));
        let mut st = ui
            .data(|d| d.get_temp::<LyricsScrollState>(sid))
            .unwrap_or_default();
        let visible_translation_count = layout.visible_translation_count;
        if st.translation_seen != visible_translation_count {
            st.translation_seen = visible_translation_count;
            if let Some(a) = active {
                if st.browsing_until <= ui.input(|i| i.time) {
                    let center = top_spacer + offsets[a] + row_heights[a] / 2.0;
                    st.pending = Some((center - h / 2.0).max(0.0));
                }
            }
        }
        let now = ui.input(|i| i.time);
        let pointer_pos = ui.input(|i| i.pointer.hover_pos());
        let over = pointer_pos.map(|p| rect.contains(p)).unwrap_or(false);
        let scrolling = over
            && ui.input(|i| {
                i.smooth_scroll_delta.y.abs() > 0.5
                    || i.raw_scroll_delta.y.abs() > 0.5
                    || i.pointer.is_decidedly_dragging()
            });
        if scrolling {
            st.browsing_until = now + 2.0;
        }
        // Untimed (plain) lyrics have no active line to follow, so they are
        // always in manual-browsing mode and keep the user's scroll offset.
        let browsing = !timed || now < st.browsing_until;
        if browsing {
            if timed {
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            st.pending = None;
        }
        let prev_browsing = st.was_browsing;
        if timed {
            if let Some(a) = active {
                if st.last_active != Some(a) {
                    st.prev_active = st.last_active;
                    st.anim_start = now;
                    st.last_active = Some(a);
                    if !browsing {
                        let center = top_spacer + offsets[a] + row_heights[a] / 2.0;
                        st.pending = Some((center - h / 2.0).max(0.0));
                    }
                } else if prev_browsing && !browsing {
                    let center = top_spacer + offsets[a] + heights[a] / 2.0;
                    st.pending = Some((center - h / 2.0).max(0.0));
                }
            }
        } else {
            st.last_active = None;
            st.prev_active = None;
        }
        if browsing {
            st.pending = None;
            st.scroll_target = st.offset;
        } else {
            if let Some(off) = st.pending.take() {
                st.scroll_from = st.offset;
                st.scroll_target = off;
                st.scroll_start = now;
            }
            let dur = crate::lyrics::SCROLL_ANIM_SECS;
            let elapsed = (now - st.scroll_start).max(0.0) as f32;
            if elapsed < dur && (st.scroll_target - st.scroll_from).abs() > 0.5 {
                let t = (elapsed / dur).clamp(0.0, 1.0);
                let e = crate::lyrics::smoothstep01(t);
                st.offset = st.scroll_from + (st.scroll_target - st.scroll_from) * e;
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            } else {
                st.offset = st.scroll_target;
            }
        }
        st.was_browsing = browsing;

        // Ease opacity/scale over the same crisp curve as the fullscreen view.
        let anim_elapsed = (now - st.anim_start).max(0.0);
        let anim_dur = crate::lyrics::LINE_ANIM_SECS as f64;
        if timed && anim_elapsed < anim_dur && st.last_active.is_some() && st.prev_active.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let anim_t = crate::lyrics::smoothstep01((anim_elapsed / anim_dur).clamp(0.0, 1.0) as f32);
        let active_for_anim = active.unwrap_or(0);
        let prev_active = st.prev_active.unwrap_or(active_for_anim).min(n - 1);

        let mut clicked_time: Option<f64> = None;
        let sa = ScrollArea::vertical()
            .id_salt(("aura_lyrics_scroll", key))
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .vertical_scroll_offset(st.offset);
        let doc_lines = &app.lyrics.doc.lines;
        let lyrics_out = sa.show_viewport(ui, |ui, viewport| {
            let origin = ui.max_rect().min;
            ui.set_height(content_h);
            let vp_min = viewport.min.y;
            let vp_max = viewport.max.y;

            let mut first = 0usize;
            while first < n && top_spacer + offsets[first] + row_heights[first] < vp_min {
                first += 1;
            }
            let mut last_excl = first;
            while last_excl < n && top_spacer + offsets[last_excl] < vp_max {
                last_excl += 1;
            }
            let start = first.saturating_sub(4);
            let end = (last_excl + 4).min(n);

            let content_left = rect.left() + pad_x;
            for i in start..end {
                let row = &layout.rows[i];
                let txt = row.text.as_str();
                if txt.trim().is_empty() {
                    continue;
                }
                let lh = heights[i];
                let row_h = row_heights[i];
                let y = origin.y + top_spacer + offsets[i];
                let line_rect = Rect::from_min_size(
                    Pos2::new(content_left, y),
                    Vec2::new(inner_w, row_h),
                );

                let (op, scale) = if timed {
                    let a = active_for_anim;
                    if browsing {
                        (0.80_f32, if Some(i) == active { 1.0_f32 } else { 0.66_f32 })
                    } else {
                        let target_op = lyric_opacity_at(a, i);
                        let prev_op = lyric_opacity_at(prev_active, i);
                        let op = prev_op + (target_op - prev_op) * anim_t;
                        let target_sc = lyric_scale_at(a, i);
                        let prev_sc = lyric_scale_at(prev_active, i);
                        let sc = prev_sc + (target_sc - prev_sc) * anim_t;
                        (op, sc)
                    }
                } else {
                    (0.80_f32, 1.0_f32)
                };
                if op <= 0.01 {
                    continue;
                }

                if timed {
                    let resp = ui
                        .allocate_rect(line_rect, Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if resp.clicked() {
                        clicked_time = Some(match row.kind {
                            crate::lyrics::RowKind::Lyric { time, .. } => time + 0.01,
                            crate::lyrics::RowKind::Gap { end, .. } => end + 0.01,
                        });
                    }
                }

                // Use the real Go Bold face (matching the fullscreen overlay)
                // instead of faux-bolding the regular face by painting twice.
                let ink = if theme.dark {
                    Color32::from_rgb(255, 255, 255)
                } else {
                    theme.text
                };
                let effective_op = if timed {
                    op.clamp(0.0, 1.0)
                } else {
                    0xCC as f32 / 255.0
                };
                // The dark-theme opacity levels (28% / 16% for adjacent lines)
                // are too faint for dark text over a light background; boost
                // the dimmed opacity in light mode while keeping the active
                // line fully opaque.
                let visible_op = if theme.dark {
                    effective_op
                } else {
                    (effective_op * 2.6).clamp(0.0, 1.0)
                };
                let full_col = theme::with_alpha(ink, (visible_op * 255.0).round().clamp(0.0, 255.0) as u8);
                let word_progress = if timed && Some(i) == active && !browsing {
                    match row.kind {
                        crate::lyrics::RowKind::Gap { start, end } => {
                            let p = crate::lyrics::gap_highlights(start, end, lyrics_sec);
                            if crate::lyrics::cascade_in_progress(&p) { Some(p) } else { None }
                        }
                        crate::lyrics::RowKind::Lyric { line_idx, .. }
                            if karaoke && !instrumental =>
                        {
                            let p = crate::lyrics::word_highlights(txt, doc_lines, line_idx, lyrics_sec);
                            if crate::lyrics::cascade_in_progress(&p) { Some(p) } else { None }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let painter = ui.painter().with_clip_rect(rect);
                if let Some(prog) = word_progress.as_ref() {
                    let dim_col = theme::with_alpha(
                        ink,
                        (visible_op * crate::lyrics::UNSUNG_WORD_OPACITY * 255.0)
                            .round()
                            .clamp(0.0, 255.0) as u8,
                    );
                    let visual_rows = &layout.row_groups[i];
                    let total_h: f32 = visual_rows.iter().map(|g| g.height * scale).sum::<f32>().max(active_size * scale);
                    let gy = y + (lh - total_h) * 0.5;
                    let mut ry = gy;
                    let mut cursor = 0usize;
                    for group in visual_rows {
                        if !group.text.is_empty() {
                            let galley = crate::lyrics::layout_colored_row(
                                ui.ctx(),
                                &group.text,
                                &base_font,
                                dim_col,
                                full_col,
                                prog,
                                &mut cursor,
                            );
                            crate::lyrics::paint_scaled_text(
                                &painter,
                                Pos2::new(content_left, ry),
                                galley,
                                full_col,
                                scale,
                            );
                        }
                        ry += group.height * scale;
                    }
                } else if (scale - 1.0).abs() < 0.0005 {
                    if let Some(galley) = layout.base_galleys[i].as_ref() {
                        let gh = galley.size().y;
                        let gy = y + (lh - gh) * 0.5;
                        painter.galley(Pos2::new(content_left, gy), galley.clone(), full_col);
                    }
                } else {
                    let visual_rows = &layout.row_groups[i];
                    let total_h: f32 = visual_rows.iter().map(|g| g.height * scale).sum::<f32>().max(active_size * scale);
                    let gy = y + (lh - total_h) * 0.5;
                    let mut ry = gy;
                    for group in visual_rows {
                        if !group.text.is_empty() {
                            crate::lyrics::paint_scaled_text(
                                &painter,
                                Pos2::new(content_left, ry),
                                group.galley.clone(),
                                full_col,
                                scale,
                            );
                        }
                        ry += group.height * scale;
                    }
                }
                if let Some(tr) = layout.translations[i].as_ref() {
                    let trans_op = (visible_op * 0.66).clamp(0.0, 1.0);
                    let trans_col = theme::with_alpha(
                        ink,
                        (trans_op * 255.0).round().clamp(0.0, 255.0) as u8,
                    );
                    painter.galley(
                        Pos2::new(content_left, y + lh + trans_gap),
                        tr.galley.clone(),
                        trans_col,
                    );
                }
            }
        });
        if browsing {
            st.offset = lyrics_out.state.offset.y;
            st.scroll_target = st.offset;
        }
        if timed && playing {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }

        ui.data_mut(|d| d.insert_temp(sid, st));

        // Small Translate button at the bottom of the lyrics pane.
        let btn_label = if translation_loading && app.cfg.translate_lyrics {
            i18n::t("Translating…")
        } else {
            i18n::t("Translate")
        };
        let btn_font = widgets::font(12.0);
        let label_sz = widgets::text_size(ui, btn_label, btn_font.clone());
        let btn_w = (label_sz.x + 26.0).max(72.0);
        let btn_h = 28.0_f32;
        let btn_rect = Rect::from_min_size(
            Pos2::new(rect.center().x - btn_w / 2.0, rect.bottom() - 12.0 - btn_h),
            Vec2::new(btn_w, btn_h),
        );
        let btn_resp = ui
            .interact(
                btn_rect,
                Id::new(("aura_lyrics_translate", key)),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(if translation_active {
                i18n::t("Hide translation")
            } else {
                i18n::t("Translate lyrics")
            });
        let btn_hover = theme::animate_hover(
            ui.ctx(),
            btn_resp.id,
            btn_resp.hovered() || btn_resp.is_pointer_button_down_on(),
        );
        let (bg_base, bg_hover, border, fg) = if translation_active {
            (
                theme::with_alpha(theme.accent, 0x2E),
                theme::with_alpha(theme.accent, 0x46),
                theme::with_alpha(theme.accent, 0x88),
                theme.accent,
            )
        } else {
            (
                theme::surface_alpha(&theme, 0x16),
                theme::surface_alpha(&theme, 0x26),
                theme::surface_alpha(&theme, 0x20),
                theme.text_dim,
            )
        };
        let bg = theme::lerp_color(bg_base, bg_hover, btn_hover);
        let bp = ui.painter().with_clip_rect(rect);
        theme::fill_rrect(&bp, btn_rect, btn_h / 2.0, bg);
        theme::stroke_rrect(&bp, btn_rect.shrink(0.5), btn_h / 2.0, 1.0, border);
        widgets::paint_text(
            ui,
            btn_rect,
            btn_label,
            btn_font,
            fg,
            egui::Align2::CENTER_CENTER,
            false,
        );
        if btn_resp.clicked() {
            app.toggle_translate_lyrics();
        }

        if let Some(t) = clicked_time {
            app.seek_ms((t * 1000.0).round() as i64);
        }
    });
}
