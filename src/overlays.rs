//! Fullscreen Now Playing overlay, context menus, modals and the tuner popover.
//!
//! The Go reference lives in `linux/ui/gioapp/{nowplaying,menus,playlist_modals,
//! share_modal,track_info_modal,tuner}.go`. Everything here is painted directly
//! with `egui::Painter` in absolute screen coordinates so the layout matches the
//! Gio version's dp measurements.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontFamily, FontId, Id, Painter, Pos2,
    Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
};

use crate::i18n;
use crate::images::{IconColor, ImageCache};
use crate::model::{
    Album, Artist, PitchAlgorithm, Song, default_cover_colors, format_bytes, format_duration,
    format_millis, normalize_stream_quality,
};
use crate::state::{App, MenuTarget};
use crate::theme::{self, PLAYER_H, Theme};
use crate::widgets;

// ===========================================================================
// Fonts
// ===========================================================================

const BOLD_FAMILY_NAME: &str = "aura_overlay_bold";

fn overlay_bold_family() -> FontFamily {
    FontFamily::Name(Arc::from(BOLD_FAMILY_NAME))
}

/// Registers a real bold proportional family (`Go-Bold`) with egui via
/// `add_font`, leaving all of the app's existing font definitions untouched.
/// New fonts become active at the start of the next pass; until then callers
/// fall back to the regular proportional face.
fn ensure_overlay_fonts(ctx: &egui::Context) -> bool {
    let active_id = Id::new("aura_overlay_fonts_active_v1");
    if ctx.data(|d| d.get_temp::<bool>(active_id).unwrap_or(false)) {
        return true;
    }
    let requested_id = Id::new("aura_overlay_fonts_pass_v1");
    let pass = ctx.cumulative_pass_nr();
    match ctx.data(|d| d.get_temp::<u64>(requested_id)) {
        Some(p) if p == u64::MAX => false,
        Some(p) if p < pass => {
            ctx.data_mut(|d| d.insert_temp(active_id, true));
            true
        }
        Some(_) => false,
        None => {
            let mut added = false;
            if let Some(bytes) = crate::assets::asset_bytes("fonts/Go-Bold.ttf") {
                ctx.add_font(egui::epaint::text::FontInsert::new(
                    "ov_go_bold",
                    FontData::from_static(bytes),
                    vec![egui::epaint::text::InsertFontFamily {
                        family: overlay_bold_family(),
                        priority: egui::epaint::text::FontPriority::Highest,
                    }],
                ));
                added = true;
            }
            if let Some(bytes) = crate::assets::asset_bytes("fonts/SourceHanSansJP-Bold.otf") {
                ctx.add_font(egui::epaint::text::FontInsert::new(
                    "ov_cjk_bold",
                    FontData::from_static(bytes),
                    vec![egui::epaint::text::InsertFontFamily {
                        family: overlay_bold_family(),
                        priority: egui::epaint::text::FontPriority::Lowest,
                    }],
                ));
            }
            ctx.data_mut(|d| {
                d.insert_temp(requested_id, if added { pass } else { u64::MAX });
            });
            if added {
                ctx.request_repaint();
            }
            false
        }
    }
}

fn overlay_fonts_ready(ctx: &egui::Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(Id::new("aura_overlay_fonts_active_v1"))
            .unwrap_or(false)
    })
}

fn overlay_bold(ctx: &egui::Context, size: f32) -> FontId {
    if overlay_fonts_ready(ctx) {
        FontId::new(size, overlay_bold_family())
    } else {
        widgets::font(size)
    }
}

// ===========================================================================
// Small shared painting helpers
// ===========================================================================

fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint_texture_rounded(
    painter: &Painter,
    tex: egui::TextureId,
    rect: Rect,
    tint: Color32,
    radius: f32,
) {
    let shape = egui::epaint::RectShape::filled(
        rect,
        CornerRadius::same(radius.clamp(0.0, 255.0) as u8),
        tint,
    )
    .with_texture(
        tex,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
    );
    painter.add(shape);
}

fn paint_texture_rect(painter: &Painter, tex: egui::TextureId, rect: Rect, tint: Color32) {
    paint_texture_rounded(painter, tex, rect, tint, 0.0);
}

fn paint_vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(Pos2::new(rect.min.x, rect.min.y), top);
    mesh.colored_vertex(Pos2::new(rect.max.x, rect.min.y), top);
    mesh.colored_vertex(Pos2::new(rect.min.x, rect.max.y), bottom);
    mesh.colored_vertex(Pos2::new(rect.max.x, rect.max.y), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

/// Draws wrapped, row-limited text inside `rect`. `align` controls horizontal
/// alignment inside `rect`. Returns the galley size.
fn paint_layout_text(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font_id: FontId,
    color: Color32,
    align: Align,
    max_rows: usize,
    break_anywhere: bool,
) -> Vec2 {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return Vec2::ZERO;
    }
    let mut job =
        egui::text::LayoutJob::simple(text.to_string(), font_id, color, rect.width().max(1.0));
    job.halign = align;
    job.wrap.max_rows = max_rows.max(1);
    job.wrap.break_anywhere = break_anywhere;
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    let pos = match align {
        Align::Center => Pos2::new(rect.center().x, rect.min.y),
        Align::Max => Pos2::new(rect.max.x, rect.min.y),
        _ => rect.min,
    };
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    painter.galley(pos, galley, color);
    size
}

/// Paints unwrapped text with its top-left corner at `pos` (like Go's
/// `drawTextFlow` at a fixed origin). Returns the galley size.
fn paint_top_text(ui: &Ui, pos: Pos2, text: &str, font_id: FontId, color: Color32) -> Vec2 {
    let text = i18n::t(text);
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let galley = painter.layout_no_wrap(text.to_string(), font_id, color);
    let size = galley.size();
    painter.galley(pos, galley, color);
    size
}

fn clamp_xy(x: f32, y: f32, w: f32, h: f32, screen: Rect) -> Pos2 {
    let lo_x = screen.min.x + 8.0;
    let hi_x = (screen.max.x - 8.0 - w).max(lo_x);
    let lo_y = screen.min.y + 8.0;
    let hi_y = (screen.max.y - 8.0 - h).max(lo_y);
    Pos2::new(x.clamp(lo_x, hi_x), y.clamp(lo_y, hi_y))
}

fn paint_cover_alpha(
    app: &mut App,
    painter: &Painter,
    ctx: &egui::Context,
    rect: Rect,
    title: &str,
    key: &str,
    cover_id: &str,
    radius: f32,
    opacity: f32,
) {
    let op = opacity.clamp(0.0, 1.0);
    let mut drew = false;
    if !cover_id.is_empty() {
        if let Some(tex) = app.images.cover(ctx, cover_id, rect.width().max(48.0)) {
            paint_texture_rounded(
                painter,
                tex,
                rect,
                Color32::from_white_alpha((op * 255.0).round() as u8),
                radius,
            );
            drew = true;
        }
    }
    if !drew {
        let (top, bot) = default_cover_colors(if key.is_empty() { title } else { key });
        let top = theme::fade_color(top, op);
        let bot = theme::fade_color(bot, op);
        let rad = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
        theme::rounded_gradient_mesh(painter, rect, [rad, rad, rad, rad], top, bot);
        let hl = Rect::from_min_max(
            Pos2::new(
                rect.min.x + rect.width() * 0.25,
                rect.min.y + rect.height() / 6.0,
            ),
            Pos2::new(
                rect.max.x - rect.width() * 0.25,
                rect.min.y + rect.height() / 2.0,
            ),
        );
        painter.rect_filled(
            hl,
            CornerRadius::same((rect.width() * 0.25).clamp(0.0, 255.0) as u8),
            Color32::from_white_alpha((0x0E as f32 * op).round() as u8),
        );
        let ini = widgets::initials(if title.is_empty() { "?" } else { title });
        let fsize = if ini.chars().count() <= 1 {
            rect.width() * 0.32
        } else {
            rect.width() * 0.26
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            ini,
            widgets::heading_font(fsize),
            Color32::from_white_alpha((0xCC as f32 * op).round() as u8),
        );
    }
    theme::stroke_rrect(
        painter,
        rect.shrink(0.5),
        radius,
        1.0,
        Color32::from_white_alpha(if drew { 0x18 } else { 0x20 }),
    );
}

fn draw_star(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    if radius <= 0.0 {
        return;
    }
    let inner = radius * 0.42;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..10 {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { radius } else { inner };
        mesh.colored_vertex(
            Pos2::new(center.x + r * ang.cos(), center.y + r * ang.sin()),
            color,
        );
    }
    for i in 0..10_u32 {
        let a = 1 + i;
        let b = 1 + ((i + 1) % 10);
        mesh.add_triangle(0, a, b);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_heart_filled(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let c = rect.center();
    let r = w * 0.27;
    painter.circle_filled(Pos2::new(c.x - w * 0.23, c.y - h * 0.12), r, color);
    painter.circle_filled(Pos2::new(c.x + w * 0.23, c.y - h * 0.12), r, color);
    let pts = vec![
        Pos2::new(c.x - w * 0.47, c.y - h * 0.04),
        Pos2::new(c.x + w * 0.47, c.y - h * 0.04),
        Pos2::new(c.x, c.y + h * 0.45),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn draw_quote_bubble(painter: &Painter, r: Rect, color: Color32) {
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let br = Rect::from_min_max(
        Pos2::new(r.min.x + w * 0.06, r.min.y + h * 0.10),
        Pos2::new(r.min.x + w * 0.94, r.min.y + h * 0.72),
    );
    let stroke_w = (w / 13.0).max(1.0);
    let rad = (w / 10.0).max(2.0);
    theme::stroke_rrect(painter, br, rad, stroke_w, color);
    let tail = vec![
        Pos2::new(r.min.x + w * 0.22, br.max.y),
        Pos2::new(r.min.x + w * 0.18, r.min.y + h * 0.94),
        Pos2::new(r.min.x + w * 0.40, br.max.y),
    ];
    painter.add(egui::Shape::line(tail, Stroke::new(stroke_w, color)));
    let bar1 = Rect::from_min_max(
        Pos2::new(r.min.x + w * 0.32, r.min.y + h * 0.30),
        Pos2::new(r.min.x + w * 0.40, r.min.y + h * 0.50),
    );
    let bar2 = Rect::from_min_max(
        Pos2::new(r.min.x + w * 0.53, r.min.y + h * 0.30),
        Pos2::new(r.min.x + w * 0.61, r.min.y + h * 0.50),
    );
    let brad = CornerRadius::same((w / 14.0).max(1.0) as u8);
    painter.rect_filled(bar1, brad, color);
    painter.rect_filled(bar2, brad, color);
}

fn draw_refresh_icon(painter: &Painter, r: Rect, color: Color32) {
    let cx = r.center().x;
    let cy = r.center().y;
    let rad = r.width().min(r.height()) * 0.36;
    let stroke = (r.width() / 8.0).max(1.0);
    let start = -std::f32::consts::PI * 0.35;
    let end = start + std::f32::consts::PI * 1.55;
    let mut pts = Vec::with_capacity(19);
    for i in 0..=18 {
        let a = start + (end - start) * i as f32 / 18.0;
        pts.push(Pos2::new(cx + rad * a.cos(), cy + rad * a.sin()));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(stroke, color)));
    let ex = cx + rad * end.cos();
    let ey = cy + rad * end.sin();
    let head = (r.width() / 4.0).max(2.0);
    let base_ang = end.cos().atan2(-end.sin());
    for sign in [-1.0_f32, 1.0_f32] {
        let ang = base_ang + sign * 0.65;
        let hx = ex - head * ang.cos();
        let hy = ey - head * ang.sin();
        painter.line_segment(
            [Pos2::new(ex, ey), Pos2::new(hx, hy)],
            Stroke::new(stroke, color),
        );
    }
}

/// Mask that softly fades lyric lines as they approach the top/bottom edges.
fn edge_fade_mask(y: f32, height: f32, fade_h: f32) -> f32 {
    if fade_h <= 0.0 {
        return 1.0;
    }
    let t = if y < fade_h {
        y / fade_h
    } else if y > height - fade_h {
        (height - y) / fade_h
    } else {
        return 1.0;
    };
    let t = t.clamp(0.0, 1.0);
    const STOPS: [(f32, f32); 5] = [
        (0.00, 0.00),
        (0.25, 0.06),
        (0.50, 0.22),
        (0.75, 0.55),
        (1.00, 1.00),
    ];
    for i in 1..STOPS.len() {
        if t <= STOPS[i].0 {
            let span = STOPS[i].0 - STOPS[i - 1].0;
            let f = if span <= 0.0 {
                1.0
            } else {
                (t - STOPS[i - 1].0) / span
            };
            return STOPS[i - 1].1 + (STOPS[i].1 - STOPS[i - 1].1) * f;
        }
    }
    1.0
}

fn lyric_opacity_at(active: usize, idx: usize) -> f32 {
    match active.abs_diff(idx) {
        0 => 1.0,
        1 => 0.28,
        2 => 0.16,
        _ => 0.0,
    }
}

// ===========================================================================
// Fullscreen Now Playing overlay
// ===========================================================================

/// Returns a heavily blurred 384x384 texture of the cover (the Go
/// `downsampleBlur(384, 20, 3)` backdrop). The texture is cached in egui temp
/// memory and rebuilt when the cover changes.
fn blurred_backdrop_texture(
    app: &mut App,
    ctx: &egui::Context,
    cover_id: &str,
) -> Option<egui::TextureId> {
    if cover_id.is_empty() {
        return None;
    }
    let key = Id::new(("aura_np_blur_tex", cover_id));
    if let Some((cached_id, handle)) =
        ctx.data(|d| d.get_temp::<(String, egui::TextureHandle)>(key))
    {
        if cached_id == cover_id {
            return Some(handle.id());
        }
    }
    let mut source = None;
    for size in [72, 340, 640] {
        let path = app.images.cover_path(cover_id, size);
        if std::fs::metadata(&path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
        {
            source = Some(path);
            break;
        }
    }
    let path = match source {
        Some(p) => p,
        None => {
            // Kick off the existing cover fetch; the next frame will pick it up.
            let _ = app.images.cover(ctx, cover_id, 72.0);
            ctx.request_repaint_after(Duration::from_millis(120));
            return None;
        }
    };
    let img = std::fs::read(&path).ok().and_then(|b| image::load_from_memory(&b).ok())?;
    let small = img
        .resize_exact(384, 384, image::imageops::FilterType::Triangle)
        .to_rgba8();
    // Three box-blur passes, matching Go's `downsampleBlur(384, 20, 3)`.
    let blurred = image::imageops::fast_blur(&small, 20.0);
    let (w, h) = blurred.dimensions();
    let color =
        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], blurred.as_raw());
    let raw_pixels: Arc<Vec<Color32>> = Arc::new(color.pixels.clone());
    let handle = ctx.load_texture(
        format!("aura_np_blur_{}", cover_id),
        color,
        egui::TextureOptions::LINEAR,
    );
    let tex = handle.id();
    ctx.data_mut(|d| {
        d.insert_temp(key, (cover_id.to_string(), handle));
        d.insert_temp(Id::new(("aura_np_blur_raw", cover_id)), raw_pixels);
    });
    ctx.request_repaint();
    Some(tex)
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0 { 0.0 } else if v >= 1.0 { 1.0 } else if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Bakes the blurred cover over black with Go's 0.55 opacity and the
/// black 0x59..0xBF gradient, converted with Gio-style linear-light blending.
fn baked_backdrop_texture(
    app: &mut App,
    ctx: &egui::Context,
    cover_id: &str,
    w: f32,
    h: f32,
) -> Option<egui::TextureId> {
    if cover_id.is_empty() || w <= 1.0 || h <= 1.0 { return None; }
    let raw_key = Id::new(("aura_np_blur_raw", cover_id));
    let mut raw = ctx.data(|d| d.get_temp::<Arc<Vec<Color32>>>(raw_key));
    if raw.is_none() {
        let _ = blurred_backdrop_texture(app, ctx, cover_id);
        raw = ctx.data(|d| d.get_temp::<Arc<Vec<Color32>>>(raw_key));
    }
    let raw = raw?;
    if raw.len() < 384 * 384 { return None; }
    // Bake at full opacity; the fade alpha is applied when the texture is
    // drawn so fade steps never re-bake or reallocate the backdrop texture.
    let sig = format!("{}|{}|{}", cover_id, w.round() as i32, h.round() as i32);
    let state_key = Id::new("aura_np_backdrop_baked");
    if let Some((cached_sig, handle)) = ctx.data(|d| d.get_temp::<(String, egui::TextureHandle)>(state_key)) {
        if cached_sig == sig { return Some(handle.id()); }
    }
    const OUT_W: usize = 192;
    const OUT_H: usize = 96;
    let src = 384.0_f32;
    let scale = (w / src).max(h / src);
    let dw = src * scale;
    let dh = src * scale;
    let off_x = (w - dw) / 2.0;
    let off_y = (h - dh) / 2.0;
    let mut pixels: Vec<Color32> = Vec::with_capacity(OUT_W * OUT_H);
    for oy in 0..OUT_H {
        let y_screen = (oy as f32 + 0.5) / OUT_H as f32 * h;
        let sy = (((y_screen - off_y) / scale).floor() as i32).clamp(0, 383) as usize;
        let rel_y = (y_screen / h).clamp(0.0, 1.0);
        let grad_a = 0x59 as f32 / 255.0 + (0xBF - 0x59) as f32 / 255.0 * rel_y;
        let factor = 0.55 * (1.0 - grad_a);
        for ox in 0..OUT_W {
            let x_screen = (ox as f32 + 0.5) / OUT_W as f32 * w;
            let sx = (((x_screen - off_x) / scale).floor() as i32).clamp(0, 383) as usize;
            let c = raw[sy * 384 + sx];
            let lin_r = srgb_to_linear(c.r() as f32 / 255.0) * factor;
            let lin_g = srgb_to_linear(c.g() as f32 / 255.0) * factor;
            let lin_b = srgb_to_linear(c.b() as f32 / 255.0) * factor;
            pixels.push(Color32::from_rgb(
                (linear_to_srgb(lin_r) * 255.0).round().clamp(0.0, 255.0) as u8,
                (linear_to_srgb(lin_g) * 255.0).round().clamp(0.0, 255.0) as u8,
                (linear_to_srgb(lin_b) * 255.0).round().clamp(0.0, 255.0) as u8,
            ));
        }
    }
    let image = egui::ColorImage { size: [OUT_W, OUT_H], pixels, source_size: egui::vec2(OUT_W as f32, OUT_H as f32) };
    let existing = ctx.data(|d| d.get_temp::<(String, egui::TextureHandle)>(state_key));
    let handle = if let Some((_, mut h_tex)) = existing {
        h_tex.set(image, egui::TextureOptions::LINEAR);
        h_tex
    } else {
        ctx.load_texture("aura_np_backdrop_baked", image, egui::TextureOptions::LINEAR)
    };
    let id = handle.id();
    ctx.data_mut(|d| { d.insert_temp(state_key, (sig, handle)); });
    Some(id)
}

struct NpSongView {
    title: String,
    artist: String,
    cover_title: String,
    cover_key: String,
    cover_id: String,
}

fn np_song_view(ctx: &egui::Context, app: &App) -> Option<Arc<NpSongView>> {
    let s = app.current_song.as_ref()?;
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    np_sig_str(&mut sig, &s.id);
    np_sig_str(&mut sig, &s.title);
    np_sig_str(&mut sig, &s.artist);
    np_sig_str(&mut sig, &s.album);
    np_sig_str(&mut sig, &s.album_id);
    np_sig_str(&mut sig, &s.cover_art);
    np_sig_str(&mut sig, i18n::lang());
    let cache_id = Id::new("aura_np_song_view_cache");
    if let Some((cached_sig, view)) = ctx.data(|d| d.get_temp::<(u64, Arc<NpSongView>)>(cache_id)) {
        if cached_sig == sig {
            return Some(view);
        }
    }
    let title = if s.title.trim().is_empty() {
        i18n::t("Unknown title").to_string()
    } else {
        s.title.clone()
    };
    let artist = s.artist.clone();
    let key = if !s.album_id.is_empty() {
        s.album_id.clone()
    } else {
        s.id.clone()
    };
    let ctitle = if s.album.trim().is_empty() {
        title.clone()
    } else {
        s.album.clone()
    };
    let view = Arc::new(NpSongView {
        title,
        artist,
        cover_title: ctitle,
        cover_key: key,
        cover_id: s.cover_id(),
    });
    ctx.data_mut(|d| d.insert_temp(cache_id, (sig, view.clone())));
    Some(view)
}

const NP_LYRICS_SHEET_MAX_W: f32 = 860.0;
const NP_LYRICS_PAD_X: f32 = 52.0;

/// Draws the fullscreen Now Playing view inside `rect` (the area above the
/// persistent player bar). The caller animates `app.ui.np_alpha` toward 1 while
/// `now_playing_open` and toward 0 otherwise.
pub fn draw_now_playing(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let alpha = app.ui.np_alpha.clamp(0.0, 1.0);
    if alpha <= 0.001 || rect.width() < 4.0 || rect.height() < 4.0 {
        return;
    }
    let progress = smoothstep01(alpha);
    let offset = (1.0 - progress) * rect.height();
    let opacity = progress;

    let ctx = ui.ctx().clone();
    ensure_overlay_fonts(&ctx);
    // Now Playing is always rendered with the dark palette (like the Go overlay).
    let theme = app.theme().dark_theme();
    let song = np_song_view(&ctx, app);

    let mut close_clicked = false;

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        // Swallow clicks so nothing underneath the overlay reacts.
        let _blocker = ui.allocate_rect(rect, Sense::click());

        let w = rect.width();
        let h = rect.height();
        let area = Rect::from_min_size(Pos2::new(rect.min.x, rect.min.y + offset), rect.size());
        let painter = ui.painter().with_clip_rect(rect);

        // --- Backdrop: blurred cover at 55% over black plus 0x59..0xBF gradient
        painter.rect_filled(area, 0.0, Color32::BLACK);
        if let Some(s) = song.as_deref() {
            if let Some(tex) = baked_backdrop_texture(app, &ctx, &s.cover_id, w, h) {
                let clipped = painter.with_clip_rect(area);
                let tint = Color32::from_white_alpha((opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
                paint_texture_rect(&clipped, tex, area, tint);
            }
        }

        // --- Column geometry ---------------------------------------------
        // Reserve the bottom strip for Now Playing's own transport controls.
        let controls_h = if h < 520.0 { 112.0_f32 } else { 124.0_f32 };
        let body_h = (h - controls_h).max(80.0);
        let body_clip = Rect::from_min_size(
            Pos2::new(rect.min.x, area.min.y),
            Vec2::new(w, body_h),
        );
        let cover = (w * 0.36).min(body_h * 0.52).max(1.0);
        let left_w = (cover + 120.0).min(w);
        let right_w = (w - left_w).max(0.0);

        // Centre the cover between the left edge of the overlay and the left
        // edge of the lyric text column (the lyrics sheet is centred in its
        // own right-hand region).
        let art_w = if right_w > 0.0 {
            let sheet_w = right_w.min(NP_LYRICS_SHEET_MAX_W);
            let sheet_rel_x = left_w + (right_w - sheet_w) * 0.5;
            (sheet_rel_x + NP_LYRICS_PAD_X).clamp(cover, w)
        } else {
            w
        };
        let art_clip = Rect::from_min_size(
            Pos2::new(rect.min.x, area.min.y),
            Vec2::new(art_w, body_h),
        );

        // --- Left column: artwork + title/artist --------------------------
        np_artwork(
            app,
            ui,
            &painter,
            &ctx,
            &theme,
            art_clip,
            art_w,
            area.min.y,
            cover,
            opacity,
            song.as_deref(),
        );

        // --- Right column: lyrics pane ------------------------------------
        if right_w > 0.0 {
            let right = Rect::from_min_size(
                Pos2::new(rect.min.x + left_w, area.min.y),
                Vec2::new(right_w, body_h),
            );
            np_lyrics(app, ui, &ctx, &theme, right, body_clip, opacity);
        }

        // --- Bottom: fullscreen Now Playing's own controls ----------------
        let controls_rect = Rect::from_min_size(
            Pos2::new(rect.min.x, area.min.y + body_h),
            Vec2::new(w, controls_h),
        );
        np_controls(app, ui, &ctx, &theme, controls_rect, opacity, song.as_deref());

        // --- Close button (top-trailing, 30x30, inset 22) -----------------
        let csize = 30.0_f32;
        let inset = 22.0_f32;
        let local_x = (w - inset - csize).max(8.0);
        let local_y = inset.min((h - 8.0 - csize).max(8.0)).max(8.0);
        let cx = rect.min.x + local_x;
        let cy = area.min.y + local_y;
        let close_rect = Rect::from_min_size(Pos2::new(cx, cy), Vec2::splat(csize));
        let close_resp = ui.interact(close_rect, Id::new("aura_np_close"), Sense::click());
        if close_resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let hovered = close_resp.hovered() || close_resp.is_pointer_button_down_on();
        let close_t = theme::animate_hover(&ctx, close_resp.id, hovered);
        let bg_a = (0x14 as f32 + (0x24 - 0x14) as f32 * close_t).round() as u8;
        painter.rect_filled(
            close_rect,
            CornerRadius::same((csize / 2.0) as u8),
            Color32::from_rgba_unmultiplied(255, 255, 255, (bg_a as f32 * opacity).round() as u8),
        );
        let icon_col = theme::fade_color(theme.text_dim, opacity);
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            close_rect,
            "close",
            13.0,
            IconColor::Custom(icon_col),
        );
        if close_resp.clicked() {
            close_clicked = true;
        }
    });

    if close_clicked {
        app.close_now_playing();
    }
}

fn np_icon_button(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    icon: &str,
    icon_size: f32,
    tint: Color32,
    hover_bg: Option<Color32>,
    radius: f32,
) -> bool {
    let resp = ui
        .allocate_rect(rect, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(bg) = hover_bg {
        let t = theme::animate_hover(
            ui.ctx(),
            resp.id,
            resp.hovered() || resp.is_pointer_button_down_on(),
        );
        if t > 0.001 {
            theme::fill_rrect(
                ui.painter(),
                rect,
                radius,
                theme::with_alpha(bg, (bg.a() as f32 * t).round() as u8),
            );
        }
    }
    widgets::paint_icon_centered(
        ui,
        &mut app.images,
        rect,
        icon,
        icon_size,
        IconColor::Custom(tint),
    );
    resp.clicked()
}

/// Fullscreen Now Playing transport: its own scrubber and playback controls,
/// shown instead of the normal window player bar.
fn np_controls(
    app: &mut App,
    ui: &mut Ui,
    _ctx: &egui::Context,
    theme: &Theme,
    rect: Rect,
    opacity: f32,
    _song: Option<&NpSongView>,
) {
    if rect.width() <= 4.0 || rect.height() <= 4.0 {
        return;
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        if opacity < 0.999 {
            ui.set_opacity(opacity);
        }
        let painter = ui.painter().with_clip_rect(rect);
        paint_vertical_gradient(
            &painter,
            Rect::from_min_max(
                Pos2::new(rect.left(), (rect.top() - 28.0).max(rect.top())),
                rect.max,
            ),
            Color32::from_black_alpha(0),
            Color32::from_black_alpha(0xB8),
        );

        let w = rect.width();
        let pad = 22.0_f32;
        let center_w = (w - 2.0 * pad).min(820.0).max(180.0);
        let center_x = rect.center().x - center_w / 2.0;

        // Scrubber row: elapsed time, slider, remaining time.
        let scrub_y = rect.top() + 14.0;
        let scrub_h = 22.0_f32;
        let time_w = 46.0_f32;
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
        } else {
            pos_ms
        };
        let remaining = (dur_ms - shown_pos).max(0);
        let time_col = theme.text_dim;
        let time_font = widgets::font(12.0);
        widgets::paint_text(
            ui,
            Rect::from_min_size(Pos2::new(center_x, scrub_y), Vec2::new(time_w, scrub_h)),
            &format_millis(shown_pos),
            time_font.clone(),
            time_col,
            Align2::RIGHT_CENTER,
            false,
        );
        let slider_x = center_x + time_w + 10.0;
        let slider_w = center_w - 2.0 * time_w - 20.0;
        if slider_w > 10.0 {
            let slider_rect = Rect::from_min_size(
                Pos2::new(slider_x, scrub_y),
                Vec2::new(slider_w, scrub_h),
            );
            let frac = drag_preview.unwrap_or_else(|| app.fraction());
            let enabled = app.current_song.is_some() && dur_ms > 0;
            let was_dragging = drag_preview.is_some();
            let ev = widgets::draw_slider_events(ui, slider_rect, frac, theme, enabled);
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
        widgets::paint_text(
            ui,
            Rect::from_min_size(
                Pos2::new(center_x + center_w - time_w, scrub_y),
                Vec2::new(time_w, scrub_h),
            ),
            &format!("-{}", format_millis(remaining)),
            time_font,
            time_col,
            Align2::LEFT_CENTER,
            false,
        );

        // Transport row, centred like the reference fullscreen player.
        let row_cy = rect.top() + 68.0;
        let btn = 32.0_f32;
        let play_size = 44.0_f32;
        let gap = 18.0_f32;
        let total_w = btn * 4.0 + play_size + gap * 4.0;
        let mut bx = rect.center().x - total_w / 2.0;
        let by = row_cy - btn / 2.0;
        let hover_bg = Some(Color32::from_rgba_unmultiplied(255, 255, 255, 0x18));

        let shuffle_tint = if app.shuffle { theme.accent } else { theme.text_dim };
        if np_icon_button(
            app,
            ui,
            Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn)),
            "shuffle",
            18.0,
            shuffle_tint,
            hover_bg,
            8.0,
        ) {
            app.toggle_shuffle();
        }
        bx += btn + gap;

        if np_icon_button(
            app,
            ui,
            Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn)),
            "prev",
            18.0,
            theme.text,
            hover_bg,
            8.0,
        ) {
            app.prev_track();
        }
        bx += btn + gap;

        // Play / pause circle.
        let play_rect = Rect::from_min_size(Pos2::new(bx, row_cy - play_size / 2.0), Vec2::splat(play_size));
        let play_disabled = app.current_song.is_none() && app.queue.is_empty();
        let play_resp = ui
            .allocate_rect(
                play_rect,
                if play_disabled { Sense::hover() } else { Sense::click() },
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let play_ht = if play_disabled {
            0.0
        } else {
            theme::animate_hover(ui.ctx(), play_resp.id, play_resp.hovered() || play_resp.is_pointer_button_down_on())
        };
        let play_bg = if play_disabled {
            theme::with_alpha(theme.text, 0x55)
        } else if play_resp.is_pointer_button_down_on() {
            theme::lerp_color(theme.text, theme.base, 0.12)
        } else {
            theme::lerp_color(theme.text, theme.base, 0.04 * play_ht)
        };
        let play_fg = if play_disabled { theme::with_alpha(theme.base, 0x80) } else { theme.base };
        theme::fill_rrect(ui.painter(), play_rect, play_size / 2.0, play_bg);
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            play_rect,
            if app.playing { "pause" } else { "play" },
            20.0,
            IconColor::Custom(play_fg),
        );
        if play_resp.clicked() && !play_disabled {
            app.toggle_play();
        }
        bx += play_size + gap;

        if np_icon_button(
            app,
            ui,
            Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn)),
            "next",
            18.0,
            theme.text,
            hover_bg,
            8.0,
        ) {
            app.next_track();
        }
        bx += btn + gap;

        let repeat_on = app.repeat != "off";
        let repeat_icon = if app.repeat == "one" { "repeat-one" } else { "repeat" };
        let repeat_tint = if repeat_on { theme.accent } else { theme.text_dim };
        if np_icon_button(
            app,
            ui,
            Rect::from_min_size(Pos2::new(bx, by), Vec2::splat(btn)),
            repeat_icon,
            18.0,
            repeat_tint,
            hover_bg,
            8.0,
        ) {
            app.cycle_repeat();
        }

        // Favourite heart on the left.
        if let Some(song) = app.current_song.clone() {
            let starred = app.is_song_starred(&song);
            let heart_rect = Rect::from_center_size(Pos2::new(rect.left() + 38.0, row_cy), Vec2::splat(32.0));
            let hresp = ui
                .allocate_rect(heart_rect, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let ht = theme::animate_hover(
                ui.ctx(),
                hresp.id,
                hresp.hovered() || hresp.is_pointer_button_down_on(),
            );
            if ht > 0.001 {
                theme::fill_rrect(
                    ui.painter(),
                    heart_rect,
                    8.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, (0x18 as f32 * ht).round() as u8),
                );
            }
            let tint = if starred { theme.accent } else { theme.text_dim };
            if starred {
                paint_heart_filled(
                    ui.painter(),
                    Rect::from_center_size(heart_rect.center(), Vec2::splat(16.0)),
                    tint,
                );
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
            if hresp.clicked() && !song.id.is_empty() {
                app.toggle_favorite(&song);
            }
        }

        // Right utilities: queue, tuner, exit fullscreen and volume.
        let show_icons = w >= 760.0;
        let show_volume = w >= 1080.0;
        let icon_btn = 30.0_f32;
        let icon_gap = 6.0_f32;
        // Keep the fullscreen button and volume slider on exactly the same
        // horizontal grid as the normal bottom bar.
        let volume_w = 122.0_f32;
        let mut right_w = 0.0;
        if show_icons {
            right_w += icon_btn * 2.0 + icon_gap;
        }
        if show_volume {
            if show_icons {
                right_w += 12.0;
            }
            right_w += volume_w;
        }
        let mut gx = rect.right() - pad - right_w;
        if show_icons {
            let icons: [(&str, &str, bool); 2] = [
                ("tuner", "tuner", app.ui.tuner_open || app.pitch_semitones != 0),
                ("fullscreen", "fullscreen", true),
            ];
            for (name, icon, active) in icons {
                let tint = if active { theme.accent } else { theme.text_dim };
                let brect = Rect::from_min_size(Pos2::new(gx, row_cy - icon_btn / 2.0), Vec2::splat(icon_btn));
                if np_icon_button(app, ui, brect, icon, 18.0, tint, hover_bg, 8.0) {
                    match name {
                        "tuner" => app.toggle_tuner(),
                        "fullscreen" => app.close_now_playing(),
                        _ => {}
                    }
                }
                gx += icon_btn + icon_gap;
            }
        }
        if show_volume {
            if show_icons {
                // The loop added one gap after the last icon; compensate so the
                // separator is the same 12 px used by the bottom player bar.
                gx += 12.0 - icon_gap;
            }
            let vol_rect = Rect::from_min_size(
                Pos2::new(gx, row_cy - 14.0),
                Vec2::new(volume_w, 28.0),
            );
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                Rect::from_min_size(Pos2::new(vol_rect.left(), row_cy - 7.5), Vec2::splat(15.0)),
                "volume",
                15.0,
                IconColor::Custom(theme.text_dim),
            );
            let sx = vol_rect.left() + 15.0 + 7.0;
            let sw = (volume_w - 22.0).max(20.0);
            let slider_rect = Rect::from_min_size(
                Pos2::new(sx, row_cy - 13.0),
                Vec2::new(sw, 26.0),
            );
            let mut val = (app.cfg.volume as f32).clamp(0.0, 1.0).cbrt();
            if let Some(v) = widgets::draw_slider(ui, slider_rect, val, theme, true) {
                val = v;
                app.set_volume(val * val * val);
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn np_artwork(
    app: &mut App,
    ui: &mut Ui,
    painter: &Painter,
    ctx: &egui::Context,
    theme: &Theme,
    clip: Rect,
    left_w: f32,
    area_top: f32,
    cover: f32,
    opacity: f32,
    song: Option<&NpSongView>,
) {
    let h = clip.height();
    let (title, artist, cover_title, cover_key, cover_id): (&str, &str, &str, &str, &str) = match song {
        Some(s) => (&s.title, &s.artist, &s.cover_title, &s.cover_key, &s.cover_id),
        None => (i18n::t("Nothing playing"), "", "Aurora", "Aurora", ""),
    };

    let large = cover > 460.0;
    let title_size = if large { 49.0 } else { 39.0 };
    let artist_size = if large { 17.0 } else { 14.0 };
    let title_color = theme::fade_color(theme.text, opacity);
    let artist_color =
        Color32::from_rgba_unmultiplied(255, 255, 255, (0xB3 as f32 * opacity).round() as u8);
    let measure = painter.with_clip_rect(clip);

    // Title: Vavin, centred, wrap words, max 2 lines with ellipsis.
    let mut title_job = egui::text::LayoutJob::simple(
        title.to_string(),
        widgets::heading_font(title_size),
        title_color,
        cover.max(1.0),
    );
    title_job.halign = Align::Center;
    title_job.wrap.max_rows = 2;
    title_job.wrap.break_anywhere = false;
    title_job.wrap.overflow_character = Some('…');
    let title_galley = measure.layout_job(title_job);
    let title_h = title_galley.size().y.max(title_size);

    // Artist: proportional, centred, wraps within the cover width.
    let artist_galley = if artist.trim().is_empty() {
        None
    } else {
        let mut job = egui::text::LayoutJob::simple(
            artist.to_string(),
            widgets::font(artist_size),
            artist_color,
            cover.max(1.0),
        );
        job.halign = Align::Center;
        Some(measure.layout_job(job))
    };
    let artist_h = artist_galley
        .as_ref()
        .map(|g| g.size().y.max(artist_size))
        .unwrap_or(0.0);
    let artist_gap = 6.0_f32;
    let text_block_h = title_h
        + if artist_galley.is_some() {
            artist_gap + artist_h
        } else {
            0.0
        };
    let gap_cover_text = 26.0_f32;
    let total_h = cover + gap_cover_text + text_block_h;
    let start_y = area_top + ((h - total_h) / 2.0).max(0.0);
    let cx = clip.min.x + ((left_w - cover) / 2.0).max(0.0);
    let cover_rect = Rect::from_min_size(Pos2::new(cx, start_y), Vec2::splat(cover));

    // Five-layer soft shadow (radius 16, blur 30, dy 14, opacity 0.5).
    for i in (1..=5).rev() {
        let off = 30.0 * i as f32 / 5.0;
        let rr = Rect::from_min_max(
            Pos2::new(cover_rect.min.x - off, cover_rect.min.y - off + 14.0),
            Pos2::new(cover_rect.max.x + off, cover_rect.max.y + off + 14.0),
        );
        let alpha = (opacity.clamp(0.0, 1.0) * 120.0 / i as f32).round() as u8;
        if alpha == 0 {
            continue;
        }
        painter.rect_filled(
            rr,
            CornerRadius::same(((16.0 + off) as u8).max(1)),
            Color32::from_black_alpha(alpha),
        );
    }
    paint_cover_alpha(
        app,
        &measure,
        ctx,
        cover_rect,
        cover_title,
        cover_key,
        cover_id,
        16.0,
        opacity,
    );

    // Title + artist.
    let mut y = start_y + cover + gap_cover_text;
    measure.galley(Pos2::new(cx + cover / 2.0, y), title_galley, title_color);
    y += title_h;
    let mut text_bottom = y;
    if let Some(g) = artist_galley {
        y += artist_gap;
        let gh = g.size().y.max(artist_size);
        measure.galley(Pos2::new(cx + cover / 2.0, y), g, artist_color);
        text_bottom = y + gh;
    }
    let text_top = start_y + cover + gap_cover_text;

    // Context menu on right-click over the artwork or the track text.
    if song.is_some() {
        let cover_resp = ui.interact(cover_rect, Id::new("aura_np_cover"), Sense::click());
        let text_rect = Rect::from_min_max(
            Pos2::new(cx, text_top),
            Pos2::new(cx + cover, text_bottom.max(text_top + 1.0)),
        );
        let text_resp = ui.interact(text_rect, Id::new("aura_np_text"), Sense::click());
        if cover_resp.secondary_clicked() || text_resp.secondary_clicked() {
            if let Some(song) = app.current_song.clone() {
                let pos = ctx
                    .pointer_interact_pos()
                    .unwrap_or_else(|| cover_rect.center());
                app.ui.menu_pos = pos;
                app.ui.menu = Some(MenuTarget::Track(song));
            }
        }
    }
}

#[derive(Clone)]
struct NpLyricState {
    sig: u64,
    initialized: bool,
    prev_active: usize,
    active: usize,
    anim_start: f64,
    browsing_until: f64,
    prev_browsing: bool,
    offset: f32,
    scroll_target: f32,
    scroll_from: f32,
    scroll_start: f64,
}

fn np_lyric_rows(galley: &egui::Galley, text: &str) -> Vec<(String, f32)> {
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

fn np_sig_mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x1000_0000_01b3);
}

fn np_sig_str(h: &mut u64, s: &str) {
    np_sig_mix(h, s.len() as u64);
    for &b in s.as_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x1000_0000_01b3);
    }
}

fn np_sig_translations(h: &mut u64, map: &std::collections::HashMap<String, String>) {
    let mut xor = 0u64;
    let mut sum = 0u64;
    for (k, v) in map {
        let mut e = 0xcbf2_9ce4_8422_2325u64;
        np_sig_str(&mut e, k);
        np_sig_str(&mut e, v);
        xor ^= e;
        sum = sum.wrapping_add(e);
    }
    np_sig_mix(h, map.len() as u64);
    np_sig_mix(h, xor);
    np_sig_mix(h, sum);
}

struct NpLyricGroupCache {
    text: String,
    height: f32,
    galley: Arc<egui::Galley>,
}

struct NpLyricTranslationCache {
    galley: Arc<egui::Galley>,
}

struct NpLyricsLayout {
    sig: u64,
    rows: Vec<crate::lyrics::DisplayRow>,
    heights: Vec<f32>,
    row_heights: Vec<f32>,
    offsets: Vec<f32>,
    row_groups: Vec<Vec<NpLyricGroupCache>>,
    base_galleys: Vec<Option<Arc<egui::Galley>>>,
    translations: Vec<Option<NpLyricTranslationCache>>,
}

#[allow(clippy::too_many_arguments)]
fn np_lyrics_layout(
    ctx: &egui::Context,
    app: &App,
    inner_w: f32,
    line_size: f32,
    spacing: f32,
    show_translations: bool,
) -> Arc<NpLyricsLayout> {
    let doc = &app.lyrics.doc;
    let fonts_ready = overlay_fonts_ready(ctx);
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    np_sig_mix(&mut sig, 2);
    np_sig_str(&mut sig, &app.lyrics.track_key);
    np_sig_str(&mut sig, &doc.title);
    np_sig_str(&mut sig, &doc.artist);
    np_sig_str(&mut sig, i18n::lang());
    np_sig_mix(&mut sig, doc.lines.len() as u64);
    np_sig_mix(&mut sig, doc.timed as u64);
    np_sig_mix(&mut sig, doc.instrumental as u64);
    for line in &doc.lines {
        np_sig_mix(&mut sig, line.time.to_bits());
        np_sig_str(&mut sig, &line.text);
    }
    np_sig_mix(&mut sig, inner_w.to_bits() as u64);
    np_sig_mix(&mut sig, line_size.to_bits() as u64);
    np_sig_mix(&mut sig, spacing.to_bits() as u64);
    np_sig_mix(&mut sig, show_translations as u64);
    np_sig_mix(&mut sig, fonts_ready as u64);
    np_sig_mix(&mut sig, ctx.pixels_per_point().to_bits() as u64);
    np_sig_mix(&mut sig, crate::theme::font_cache_key(ctx));
    if show_translations {
        np_sig_translations(&mut sig, &app.lyrics.translation);
    }
    let cache_id = Id::new("aura_np_lyrics_layout_cache");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Arc<NpLyricsLayout>>(cache_id)) {
        if cached.sig == sig {
            return cached;
        }
    }
    let rows = crate::lyrics::display_rows(doc);
    let n = rows.len();
    let body_font = overlay_bold(ctx, line_size);
    let trans_size = (line_size * 0.42).clamp(16.0, 28.0);
    let trans_font = widgets::font(trans_size);
    let trans_gap = 10.0_f32;
    let mut heights = Vec::with_capacity(n);
    let mut row_heights = Vec::with_capacity(n);
    let mut row_groups = Vec::with_capacity(n);
    let mut base_galleys = Vec::with_capacity(n);
    let mut translations = Vec::with_capacity(n);
    for row in &rows {
        let txt = &row.text;
        let g = ctx.fonts(|f| f.layout(txt.clone(), body_font.clone(), Color32::PLACEHOLDER, inner_w));
        heights.push(g.size().y.max(line_size));
        let groups = np_lyric_rows(&g, txt)
            .into_iter()
            .map(|(text, height)| {
                let galley = ctx.fonts(|f| {
                    f.layout_no_wrap(text.clone(), body_font.clone(), Color32::PLACEHOLDER)
                });
                NpLyricGroupCache { text, height, galley }
            })
            .collect();
        row_groups.push(groups);
        base_galleys.push(Some(g));
        let trans = if show_translations {
            app.lyrics
                .translation
                .get(txt)
                .filter(|v| !v.is_empty())
                .map(|tr| {
                    let galley = ctx.fonts(|f| {
                        f.layout(tr.clone(), trans_font.clone(), Color32::PLACEHOLDER, inner_w)
                    });
                    NpLyricTranslationCache { galley }
                })
        } else {
            None
        };
        let trans_h = trans
            .as_ref()
            .map(|t| t.galley.size().y + trans_gap)
            .unwrap_or(0.0);
        translations.push(trans);
        let i = heights.len() - 1;
        row_heights.push(heights[i] + trans_h);
    }
    let mut offsets = Vec::with_capacity(n + 1);
    offsets.push(0.0_f32);
    for i in 0..n {
        offsets.push(offsets[i] + row_heights[i] + spacing);
    }
    let layout = Arc::new(NpLyricsLayout {
        sig,
        rows,
        heights,
        row_heights,
        offsets,
        row_groups,
        base_galleys,
        translations,
    });
    ctx.data_mut(|d| d.insert_temp(cache_id, layout.clone()));
    layout
}

fn np_lyrics(
    app: &mut App,
    ui: &mut Ui,
    ctx: &egui::Context,
    theme: &Theme,
    right: Rect,
    clip: Rect,
    opacity: f32,
) {
    let painter = ui.painter().with_clip_rect(clip);

    // Loading: three bouncing dots.
    if app.lyrics.loading {
        let dot = 11.0_f32;
        let spacing = 9.0_f32;
        let rise = 13.0_f32;
        let block_w = dot * 3.0 + spacing * 2.0;
        let block_h = dot + rise;
        let x0 = right.center().x - block_w / 2.0;
        let base_top = right.center().y - block_h / 2.0 + rise / 2.0;
        let t = ctx.input(|i| i.time) as f32 / 0.9;
        let col =
            Color32::from_rgba_unmultiplied(255, 255, 255, (0x99 as f32 * opacity).round() as u8);
        for i in 0..3 {
            let phase = t - i as f32 / 3.0;
            let lift = (phase * std::f32::consts::TAU).sin().max(0.0);
            let y = base_top - lift * rise;
            let x = x0 + i as f32 * (dot + spacing);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, y), Vec2::splat(dot)),
                CornerRadius::same((dot / 2.0) as u8),
                col,
            );
        }
        ctx.request_repaint_after(Duration::from_millis(33));
        return;
    }

    let line_count = app.lyrics.doc.lines.len();
    if line_count == 0 {
        // Empty state: quote bubble + message + Try again.
        let mut status = i18n::t(app.lyrics.message.trim()).to_string();
        if status.is_empty() {
            status = i18n::t("No lyrics for this song").to_string();
        }
        let icon_size = 26.0_f32;
        let max_text_w = (right.width() - 80.0).max(120.0);
        let status_color =
            Color32::from_rgba_unmultiplied(255, 255, 255, (0x8C as f32 * opacity).round() as u8);
        let status_font = widgets::font(13.0);
        let mut mjob = egui::text::LayoutJob::simple(
            status.clone(),
            status_font.clone(),
            status_color,
            max_text_w,
        );
        mjob.halign = Align::Center;
        mjob.wrap.max_rows = 4;
        let status_sz = painter.layout_job(mjob).size();
        let retry_label = i18n::t("Try again");
        let retry_sz = widgets::text_size(ui, retry_label, widgets::font(12.0));
        let gap = 8.0_f32;
        let btn_h = retry_sz.y + 8.0;
        let total = icon_size + gap + status_sz.y + gap + 4.0 + btn_h;
        let mut y = right.min.y + ((right.height() - total) / 2.0).max(0.0);
        let bubble_rect = Rect::from_center_size(
            Pos2::new(right.center().x, y + icon_size / 2.0),
            Vec2::splat(icon_size),
        );
        draw_quote_bubble(
            &painter,
            bubble_rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, (0x59 as f32 * opacity).round() as u8),
        );
        y += icon_size + gap;
        let tx = right.center().x - max_text_w / 2.0;
        let status_rect = Rect::from_min_size(
            Pos2::new(tx, y),
            Vec2::new(max_text_w, status_sz.y.max(16.0)),
        );
        let _ = paint_layout_text(
            ui,
            status_rect,
            &status,
            status_font,
            status_color,
            Align::Center,
            4,
            false,
        );
        y += status_sz.y + gap + 4.0;
        let btn_w = retry_sz.x + 16.0;
        let btn_rect = Rect::from_min_size(
            Pos2::new(right.center().x - btn_w / 2.0, y),
            Vec2::new(btn_w, btn_h),
        );
        let retry_resp = ui.interact(btn_rect, Id::new("aura_np_retry"), Sense::click());
        if retry_resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        widgets::paint_text(
            ui,
            btn_rect,
            retry_label,
            widgets::font(12.0),
            theme::fade_color(theme.accent, opacity),
            Align2::CENTER_CENTER,
            true,
        );
        if retry_resp.clicked() {
            app.refetch_lyrics();
        }
        return;
    }

    // Synced / plain lyrics sheet.
    app.update_lyrics_active();
    let timed = app.lyrics.doc.timed;
    let instrumental = app.lyrics.doc.instrumental;
    let lyrics_sec = app.lyrics_time_sec();

    let h = right.height();
    let line_size = (h * 0.085).clamp(48.0, 80.0).round();
    let spacing = 30.0_f32;
    let pad_x = NP_LYRICS_PAD_X;
    let sheet_w = right.width().min(NP_LYRICS_SHEET_MAX_W);
    let sheet_x = right.min.x + (right.width() - sheet_w) / 2.0;
    let sheet_rect = Rect::from_min_size(Pos2::new(sheet_x, right.min.y), Vec2::new(sheet_w, h));
    let inner_w = (sheet_w - 2.0 * pad_x).max(60.0);
    let show_translations = app.cfg.translate_lyrics;
    let layout = np_lyrics_layout(ctx, app, inner_w, line_size, spacing, show_translations);
    let rows = &layout.rows;
    let n = rows.len();
    let active = if timed {
        crate::lyrics::active_row_index(rows, lyrics_sec).min(n.saturating_sub(1))
    } else {
        0
    };
    let focus = if timed { active.min(n.saturating_sub(1)) } else { 0 };
    let heights = &layout.heights;
    let row_heights = &layout.row_heights;
    let offsets = &layout.offsets;
    let trans_gap = 10.0_f32;

    let top_spacer = h * 0.42;
    let bottom_spacer = h * 0.55;
    let content_h = top_spacer + offsets[n] + bottom_spacer;
    let max_off = (content_h - h).max(0.0);
    let target_off = if timed {
        (top_spacer + offsets[focus] + row_heights[focus] / 2.0 - h / 2.0).clamp(0.0, max_off)
    } else {
        0.0
    };

    let sig = layout.sig;
    let time = ctx.input(|i| i.time);
    let state_id = Id::new("aura_np_lyric_state");
    let mut st = ui
        .data(|d| d.get_temp::<NpLyricState>(state_id))
        .unwrap_or_else(|| NpLyricState {
            sig: 0,
            initialized: false,
            prev_active: 0,
            active: 0,
            anim_start: 0.0,
            browsing_until: 0.0,
            prev_browsing: false,
            offset: 0.0,
            scroll_target: 0.0,
            scroll_from: 0.0,
            scroll_start: 0.0,
        });

    let pointer_in_sheet = ctx.input(|i| {
        i.pointer
            .hover_pos()
            .map(|p| sheet_rect.contains(p))
            .unwrap_or(false)
    });
    let wheel = ctx.input(|i| {
        if pointer_in_sheet {
            i.raw_scroll_delta.y
        } else {
            0.0
        }
    });

    let mut prev_browsing = false;
    if !st.initialized || st.sig != sig {
        let first = !st.initialized;
        st.initialized = true;
        st.sig = sig;
        st.prev_active = active;
        st.active = active;
        st.anim_start = if first { 0.0 } else { time };
        st.browsing_until = 0.0;
        st.prev_browsing = false;
        st.offset = target_off;
        st.scroll_target = target_off;
        st.scroll_from = target_off;
        st.scroll_start = 0.0;
    } else {
        prev_browsing = st.prev_browsing;
        let mut force_center = false;
        if st.active != active {
            st.prev_active = st.active;
            st.active = active;
            st.anim_start = time;
            force_center = true;
        }
        if wheel.abs() > 0.0 && max_off > 0.0 {
            st.offset = (st.offset - wheel).clamp(0.0, max_off);
            st.scroll_target = st.offset;
            if timed {
                st.browsing_until = time + 2.0;
            }
            ctx.request_repaint();
        }
        // Only timed lyrics auto-follow the active line; plain lyrics stay at
        // the user's manually scrolled position.
        let browsing_now = timed && time < st.browsing_until;
        if !browsing_now && prev_browsing && timed {
            force_center = true;
        }
        st.prev_browsing = browsing_now;
        if force_center && !browsing_now && timed {
            st.scroll_from = st.offset;
            st.scroll_target = target_off;
            st.scroll_start = time;
        }
        if browsing_now {
            st.scroll_target = st.offset;
        }
        st.offset = st.offset.clamp(0.0, max_off);
    }
    let browsing = timed && time < st.browsing_until;
    if browsing {
        let remain = ((st.browsing_until - time) * 1000.0).clamp(10.0, 200.0) as u64;
        ctx.request_repaint_after(Duration::from_millis(remain));
    } else {
        let dur = crate::lyrics::SCROLL_ANIM_SECS;
        let elapsed = (time - st.scroll_start).max(0.0) as f32;
        if elapsed < dur && (st.scroll_target - st.scroll_from).abs() > 0.5 {
            let t = (elapsed / dur).clamp(0.0, 1.0);
            let e = smoothstep01(t);
            st.offset = (st.scroll_from + (st.scroll_target - st.scroll_from) * e).clamp(0.0, max_off);
            ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            st.offset = st.scroll_target.clamp(0.0, max_off);
        }
    }

    let anim_dur = crate::lyrics::LINE_ANIM_SECS;
    let anim_t = if st.anim_start > 0.0 && time >= st.anim_start {
        let elapsed = (time - st.anim_start) as f32;
        if elapsed < anim_dur {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        smoothstep01(elapsed / anim_dur)
    } else {
        1.0
    };
    let prev_focus = if st.prev_active < n {
        if timed { st.prev_active } else { focus }
    } else {
        focus
    };
    let offset_used = st.offset;
    ui.data_mut(|d| d.insert_temp(state_id, st));

    let fade_h = 110.0_f32;
    let sheet_painter = ui.painter().with_clip_rect(sheet_rect);
    let karaoke = app.cfg.beta_karaoke_lyrics;
    let playing = app.playing;
    let body_font = overlay_bold(ctx, line_size);
    let doc_lines = &app.lyrics.doc.lines;
    let track_key = app.lyrics.track_key.as_str();
    let mut cascade_repaint = false;
    let mut pending_seek: Option<i64> = None;

    for i in 0..n {
        let line_top = top_spacer + offsets[i] - offset_used;
        let lh = heights[i];
        let row_h = row_heights[i];
        if line_top + row_h < -spacing * 2.0 || line_top > h + spacing * 2.0 {
            continue;
        }
        let row = &rows[i];
        let text = row.text.as_str();
        let trans_txt = layout.translations[i].as_ref();
        let cy = line_top + lh / 2.0;
        let edge = edge_fade_mask(cy, h, fade_h);

        if timed {
            let target_op = if browsing {
                0.8
            } else {
                lyric_opacity_at(focus, i)
            };
            let prev_op = if !browsing && prev_browsing {
                0.8
            } else if browsing && !prev_browsing {
                lyric_opacity_at(prev_focus, i)
            } else if !browsing {
                lyric_opacity_at(prev_focus, i)
            } else {
                0.8
            };
            let op = (prev_op + (target_op - prev_op) * anim_t) * edge * opacity;
            let target_scale = if i == focus { 1.0 } else { 0.66 };
            let prev_scale = if i == prev_focus { 1.0 } else { 0.66 };
            let scale = (prev_scale + (target_scale - prev_scale) * anim_t).clamp(0.01, 1.0);
            let screen_top = sheet_rect.min.y + line_top;
            let drawable = op > 0.01 && !text.trim().is_empty();
            if drawable {
                let alpha = (op.clamp(0.0, 1.0) * 255.0).round() as u8;
                let col = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
                let gx = sheet_rect.min.x + pad_x;
                let gy = screen_top + lh * (1.0 - scale) / 2.0;
                let word_progress = if i == focus && !browsing {
                    match row.kind {
                        crate::lyrics::RowKind::Gap { start, end } => {
                            let p = crate::lyrics::gap_highlights(start, end, lyrics_sec);
                            if crate::lyrics::cascade_in_progress(&p) { Some(p) } else { None }
                        }
                        crate::lyrics::RowKind::Lyric { line_idx, .. }
                            if karaoke && !instrumental =>
                        {
                            let p = crate::lyrics::word_highlights(text, doc_lines, line_idx, lyrics_sec);
                            if crate::lyrics::cascade_in_progress(&p) { Some(p) } else { None }
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(prog) = word_progress.as_ref() {
                    let dim_col = Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (op.clamp(0.0, 1.0) * crate::lyrics::UNSUNG_WORD_OPACITY * 255.0)
                            .round()
                            .clamp(0.0, 255.0) as u8,
                    );
                    let groups = &layout.row_groups[i];
                    let mut ry = gy;
                    let mut cursor = 0usize;
                    for group in groups {
                        if !group.text.is_empty() {
                            let galley = crate::lyrics::layout_colored_row(
                                ctx,
                                &group.text,
                                &body_font,
                                dim_col,
                                col,
                                prog,
                                &mut cursor,
                            );
                            crate::lyrics::paint_scaled_text(
                                &sheet_painter,
                                Pos2::new(gx, ry),
                                galley,
                                col,
                                scale,
                            );
                        }
                        ry += group.height * scale;
                    }
                    if playing {
                        cascade_repaint = true;
                    }
                } else if (scale - 1.0).abs() < 0.0005 {
                    if let Some(galley) = layout.base_galleys[i].as_ref() {
                        sheet_painter.galley(Pos2::new(gx, gy), galley.clone(), col);
                    }
                } else {
                    let groups = &layout.row_groups[i];
                    let mut ry = gy;
                    for group in groups {
                        if !group.text.is_empty() {
                            crate::lyrics::paint_scaled_text(
                                &sheet_painter,
                                Pos2::new(gx, ry),
                                group.galley.clone(),
                                col,
                                scale,
                            );
                        }
                        ry += group.height * scale;
                    }
                }
                if let Some(tr) = trans_txt {
                    let trans_op = (op * 0.62).clamp(0.0, 1.0);
                    let tcol = Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (trans_op * 255.0).round().clamp(0.0, 255.0) as u8,
                    );
                    sheet_painter.galley(
                        Pos2::new(gx, screen_top + lh + trans_gap),
                        tr.galley.clone(),
                        tcol,
                    );
                }
            }
            // Click-to-seek on the line box (a pause marker seeks to the next line).
            let seek_time = match row.kind {
                crate::lyrics::RowKind::Lyric { time, .. } => time + 0.01,
                crate::lyrics::RowKind::Gap { end, .. } => end + 0.01,
            };
            let row_rect = Rect::from_min_size(
                Pos2::new(sheet_rect.min.x + pad_x, screen_top),
                Vec2::new(inner_w, row_h),
            );
            if drawable && row_rect.max.y > sheet_rect.min.y && row_rect.min.y < sheet_rect.max.y {
                let resp = ui.interact(
                    row_rect,
                    Id::new(("aura_np_lyric_click", track_key, i)),
                    Sense::click(),
                );
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    pending_seek = Some((seek_time * 1000.0).round() as i64);
                }
            }
        } else {
            let op = 0.8 * edge * opacity;
            if op > 0.01 && !text.trim().is_empty() {
                let alpha = (op.clamp(0.0, 1.0) * 255.0).round() as u8;
                let col = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
                let pos = Pos2::new(sheet_rect.min.x + pad_x, sheet_rect.min.y + line_top);
                if let Some(galley) = layout.base_galleys[i].as_ref() {
                    sheet_painter.galley(pos, galley.clone(), col);
                }
                if let Some(tr) = trans_txt {
                    let trans_op = (op * 0.62).clamp(0.0, 1.0);
                    let tcol = Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        (trans_op * 255.0).round().clamp(0.0, 255.0) as u8,
                    );
                    sheet_painter.galley(
                        Pos2::new(sheet_rect.min.x + pad_x, sheet_rect.min.y + line_top + lh + trans_gap),
                        tr.galley.clone(),
                        tcol,
                    );
                }
            }
        }
    }
    if cascade_repaint {
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    if let Some(ms) = pending_seek {
        app.seek_ms(ms);
    }

    // Reload pill at the bottom-right of the lyrics column.
    let label = i18n::t("Reload");
    let label_font = widgets::font(11.0);
    let sz = widgets::text_size(ui, label, label_font.clone());
    let icon_size = 11.0_f32;
    let pad_h = 10.0_f32;
    let pad_v = 6.0_f32;
    let gap = 5.0_f32;
    let pill_w = pad_h * 2.0 + icon_size + gap + sz.x;
    let pill_h = sz.y + pad_v * 2.0;
    let pad = 24.0_f32;
    let px = (right.max.x - pad - pill_w).max(right.min.x + 4.0);
    let py = (right.max.y - pad - pill_h).max(right.min.y + 4.0);
    let pill = Rect::from_min_size(Pos2::new(px, py), Vec2::new(pill_w, pill_h));
    let resp = ui.interact(pill, Id::new("aura_np_reload"), Sense::click());
    if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let t = theme::animate_hover(&ctx, resp.id, resp.hovered() || resp.is_pointer_button_down_on());
    let bg_a = (0x1A as f32 + (0x2C - 0x1A) as f32 * t) * opacity;
    let fg_a = (0x99 as f32 + (0xCC - 0x99) as f32 * t) * opacity;
    let fg = Color32::from_rgba_unmultiplied(255, 255, 255, fg_a.round().clamp(0.0, 255.0) as u8);
    painter.rect_filled(
        pill,
        CornerRadius::same((pill_h / 2.0) as u8),
        Color32::from_rgba_unmultiplied(255, 255, 255, bg_a.round().clamp(0.0, 255.0) as u8),
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(pill.min.x + pad_h + icon_size / 2.0, pill.center().y),
        Vec2::splat(icon_size),
    );
    draw_refresh_icon(&painter, icon_rect, fg);
    let text_rect = Rect::from_min_max(
        Pos2::new(pill.min.x + pad_h + icon_size + gap, pill.min.y),
        Pos2::new(pill.max.x - pad_h, pill.max.y),
    );
    widgets::paint_text(
        ui,
        text_rect,
        label,
        label_font,
        fg,
        Align2::LEFT_CENTER,
        false,
    );
    if resp.clicked() {
        app.refetch_lyrics();
    }
}

// ===========================================================================
// Menus
// ===========================================================================

type MenuAct = Box<dyn FnMut(&mut App)>;

enum MenuRow {
    Item {
        icon: Option<&'static str>,
        label: String,
        accent: bool,
        status: bool,
        act: Option<MenuAct>,
    },
    Divider,
    Rating {
        value: i32,
        act: Box<dyn FnMut(&mut App, i32)>,
    },
}

fn menu_item(
    icon: &'static str,
    label: impl Into<String>,
    act: impl FnMut(&mut App) + 'static,
) -> MenuRow {
    let label: String = label.into();
    MenuRow::Item {
        icon: if icon.is_empty() { None } else { Some(icon) },
        label: i18n::t(&label).to_string(),
        accent: false,
        status: false,
        act: Some(Box::new(act)),
    }
}

fn menu_status(icon: &'static str, label: impl Into<String>) -> MenuRow {
    let label: String = label.into();
    MenuRow::Item {
        icon: if icon.is_empty() { None } else { Some(icon) },
        label: i18n::t(&label).to_string(),
        accent: false,
        status: true,
        act: None,
    }
}

fn with_accent(mut row: MenuRow, accent: bool) -> MenuRow {
    if let MenuRow::Item { accent: a, .. } = &mut row {
        *a = accent;
    }
    row
}

fn menu_rating(value: i32, act: impl FnMut(&mut App, i32) + 'static) -> MenuRow {
    MenuRow::Rating {
        value,
        act: Box::new(act),
    }
}

fn draw_menu_icon(
    ui: &mut Ui,
    images: &mut ImageCache,
    rect: Rect,
    name: &str,
    color: Color32,
    theme: &Theme,
) {
    let p = ui.painter().with_clip_rect(rect.expand(1.0));
    let w = rect.width();
    let h = rect.height();
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let stroke = Stroke::new(1.5_f32, color);
    let x = rect.min.x;
    let y = rect.min.y;
    let pt = |nx: f32, ny: f32| Pos2::new(x + nx * w, y + ny * h);
    match name {
        "favorite" => {
            widgets::paint_icon_centered(ui, images, rect, "heart", 16.0, IconColor::Custom(color));
        }
        "favorite-filled" => {
            paint_heart_filled(&p, rect, color);
        }
        "info" => {
            p.circle_stroke(rect.center(), w * 0.40, stroke);
            p.rect_filled(
                Rect::from_min_max(pt(0.46, 0.42), pt(0.54, 0.72)),
                CornerRadius::same(1),
                color,
            );
            p.circle_filled(pt(0.50, 0.29), w * 0.07, color);
        }
        "share" => {
            p.add(egui::Shape::line(
                vec![
                    pt(0.28, 0.58),
                    pt(0.28, 0.86),
                    pt(0.72, 0.86),
                    pt(0.72, 0.58),
                ],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![pt(0.50, 0.68), pt(0.50, 0.14)],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![pt(0.28, 0.32), pt(0.50, 0.12), pt(0.72, 0.32)],
                stroke,
            ));
        }
        "folder" => {
            p.add(egui::Shape::closed_line(
                vec![
                    pt(0.12, 0.80),
                    pt(0.12, 0.22),
                    pt(0.38, 0.22),
                    pt(0.48, 0.36),
                    pt(0.88, 0.36),
                    pt(0.88, 0.80),
                ],
                stroke,
            ));
        }
        "trash" => {
            p.add(egui::Shape::line(
                vec![pt(0.16, 0.28), pt(0.84, 0.28)],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![
                    pt(0.38, 0.28),
                    pt(0.42, 0.14),
                    pt(0.58, 0.14),
                    pt(0.62, 0.28),
                ],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![
                    pt(0.26, 0.28),
                    pt(0.32, 0.86),
                    pt(0.68, 0.86),
                    pt(0.74, 0.28),
                ],
                stroke,
            ));
            p.line_segment([pt(0.43, 0.43), pt(0.43, 0.72)], stroke);
            p.line_segment([pt(0.57, 0.43), pt(0.57, 0.72)], stroke);
        }
        "link" => {
            let lr = (h * 0.18).max(2.0);
            theme::stroke_rrect(
                &p,
                Rect::from_min_max(pt(0.08, 0.32), pt(0.58, 0.68)),
                lr,
                stroke.width,
                color,
            );
            theme::stroke_rrect(
                &p,
                Rect::from_min_max(pt(0.42, 0.32), pt(0.92, 0.68)),
                lr,
                stroke.width,
                color,
            );
        }
        "check-circle" => {
            p.circle_filled(rect.center(), w * 0.5, color);
            p.add(egui::Shape::line(
                vec![pt(0.30, 0.52), pt(0.44, 0.66), pt(0.72, 0.36)],
                Stroke::new(1.8_f32, theme.accent_fg),
            ));
        }
        _ => {
            widgets::paint_icon_centered(ui, images, rect, name, 16.0, IconColor::Custom(color));
        }
    }
}

enum PopupHit {
    Row(usize),
    Rate(usize, i32),
}

fn row_height(row: &MenuRow) -> f32 {
    match row {
        MenuRow::Divider => 9.0,
        MenuRow::Item { .. } | MenuRow::Rating { .. } => 34.0,
    }
}

fn popup_menu(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    area_id: &str,
    pos: Pos2,
    width: f32,
    mut rows: Vec<MenuRow>,
) {
    while matches!(rows.last(), Some(MenuRow::Divider)) {
        rows.pop();
    }
    if rows.is_empty() {
        return;
    }
    let pad = 6.0_f32;
    let mut pw = width.min((screen.width() - 16.0).max(0.0));
    if pw < 180.0 {
        pw = 180.0;
    }
    let content_h = pad * 2.0 + rows.iter().map(row_height).sum::<f32>();
    let max_h = (screen.height() - 24.0).min(620.0).max(80.0);
    let ph = content_h.min(max_h);
    let xy = clamp_xy(pos.x, pos.y, pw, ph, screen);
    let panel_rect = Rect::from_min_size(xy, Vec2::new(pw, ph));
    let inner_rect = panel_rect.shrink(pad);
    let scrollable = content_h > ph + 0.5;

    let mut hit: Option<PopupHit> = None;
    let mut backdrop_clicked = false;

    egui::Area::new(Id::new(area_id))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .movable(false)
        .show(ctx, |ui| {
            let pointer_in_panel = ctx
                .pointer_interact_pos()
                .map(|p| panel_rect.contains(p))
                .unwrap_or(false);
            let bd = ui.allocate_rect(screen, Sense::click());
            if (bd.clicked() || bd.secondary_clicked()) && !pointer_in_panel {
                backdrop_clicked = true;
            }
            let _panel_resp = ui.allocate_rect(panel_rect, Sense::click());
            theme::dialog_panel(ui.painter(), panel_rect, 14.0, theme);

            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect));
            child.set_clip_rect(inner_rect);
            let ui = &mut child;
            {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let vis = if scrollable {
                    egui::scroll_area::ScrollBarVisibility::AlwaysVisible
                } else {
                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                };
                egui::ScrollArea::vertical()
                    .id_salt((area_id, "scroll"))
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(vis)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let gutter = if scrollable { 20.0 } else { 0.0 };
                        let row_w = (inner_rect.width() - gutter).max(80.0);
                        for (idx, row) in rows.iter_mut().enumerate() {
                            match row {
                                MenuRow::Divider => {
                                    let (r, _) = ui
                                        .allocate_exact_size(Vec2::new(row_w, 9.0), Sense::hover());
                                    let cy = r.center().y;
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            Pos2::new(r.min.x + 8.0, cy - 0.5),
                                            Pos2::new(r.max.x - 8.0, cy + 0.5),
                                        ),
                                        0.0,
                                        theme::surface_alpha(theme, 0x18),
                                    );
                                }
                                MenuRow::Item {
                                    icon,
                                    label,
                                    accent,
                                    status,
                                    act,
                                } => {
                                    let enabled = act.is_some();
                                    let sense = if enabled {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    };
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::new(row_w, 34.0), sense);
                                    let hovered = resp.hovered() && enabled && !*status;
                                    let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
                                    if hovered {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if hover_t > 0.001 {
                                        ui.painter().rect_filled(
                                            r,
                                            CornerRadius::same(8),
                                            Color32::from_rgba_unmultiplied(theme.accent.r(), theme.accent.g(), theme.accent.b(), (255.0 * hover_t).round() as u8),
                                        );
                                    }
                                    let normal_icon = if *accent { theme.accent } else { theme.text_dim };
                                    let icon_col = if *status {
                                        theme.accent
                                    } else if !enabled {
                                        theme.muted
                                    } else {
                                        theme::lerp_color(normal_icon, theme.accent_fg, hover_t)
                                    };
                                    if let Some(ic) = icon {
                                        let icon_rect = Rect::from_center_size(
                                            Pos2::new(r.min.x + 20.0, r.center().y),
                                            Vec2::splat(16.0),
                                        );
                                        draw_menu_icon(
                                            ui,
                                            &mut app.images,
                                            icon_rect,
                                            ic,
                                            icon_col,
                                            theme,
                                        );
                                    }
                                    let label_rect = Rect::from_min_max(
                                        Pos2::new(r.min.x + 38.0, r.min.y),
                                        Pos2::new(r.max.x - 10.0, r.max.y),
                                    );
                                    let label_col = if *status {
                                        theme.text_dim
                                    } else if !enabled {
                                        theme.muted
                                    } else {
                                        theme::lerp_color(theme.text, theme.accent_fg, hover_t)
                                    };
                                    widgets::paint_text(
                                        ui,
                                        label_rect,
                                        label,
                                        widgets::font(13.0),
                                        label_col,
                                        Align2::LEFT_CENTER,
                                        true,
                                    );
                                    if enabled && resp.clicked() {
                                        hit = Some(PopupHit::Row(idx));
                                    }
                                }
                                MenuRow::Rating { value, .. } => {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::new(row_w, 34.0),
                                        Sense::hover(),
                                    );
                                    let label_rect = Rect::from_min_max(
                                        Pos2::new(r.min.x + 38.0, r.min.y),
                                        Pos2::new(r.min.x + 38.0 + 56.0, r.max.y),
                                    );
                                    widgets::paint_text(
                                        ui,
                                        label_rect,
                                        i18n::t("Rating"),
                                        widgets::font(13.0),
                                        theme.text,
                                        Align2::LEFT_CENTER,
                                        true,
                                    );
                                    let star_box = 22.0_f32;
                                    let start =
                                        (r.max.x - 8.0 - star_box * 5.0).max(r.min.x + 38.0 + 48.0);
                                    let stars = *value;
                                    for s in 1..=5_i32 {
                                        let sr = Rect::from_min_size(
                                            Pos2::new(
                                                start + (s - 1) as f32 * star_box,
                                                r.min.y,
                                            ),
                                            Vec2::new(star_box, r.max.y - r.min.y),
                                        );
                                        let sresp = ui.interact(
                                            sr,
                                            ui.id().with(("aura_menu_rate", idx, s)),
                                            Sense::click(),
                                        );
                                        let shover = sresp.hovered();
                                        let sht = theme::animate_hover(ui.ctx(), sresp.id, shover);
                                        if shover {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if sht > 0.001 {
                                            let d = (sr.height() - 6.0).max(8.0);
                                            let hover_rect =
                                                Rect::from_center_size(sr.center(), Vec2::splat(d));
                                            ui.painter().rect_filled(
                                                hover_rect,
                                                CornerRadius::same((d / 2.0) as u8),
                                                theme::surface_alpha(theme, (0x18 as f32 * sht).round() as u8),
                                            );
                                        }
                                        let col = if s <= stars {
                                            theme.accent
                                        } else {
                                            theme::lerp_color(
                                                theme::surface_alpha(theme, 0x55),
                                                theme::surface_alpha(theme, 0x88),
                                                sht,
                                            )
                                        };
                                        draw_star(ui.painter(), sr.center(), 7.0, col);
                                        if sresp.clicked() {
                                            hit = Some(PopupHit::Rate(idx, s));
                                        }
                                    }
                                }
                            }
                        }
                    });
            }
        });

    if backdrop_clicked {
        app.ui.menu = None;
        return;
    }
    match hit {
        Some(PopupHit::Row(i)) => {
            if let Some(MenuRow::Item { act: Some(act), .. }) = rows.get_mut(i) {
                act(app);
            }
        }
        Some(PopupHit::Rate(i, star)) => {
            if let Some(MenuRow::Rating { value, act }) = rows.get_mut(i) {
                let next = if star == *value { 0 } else { star };
                act(app, next);
            }
        }
        None => {}
    }
}

// ----- Menu builders / action helpers --------------------------------------

fn fav_song(app: &mut App, song: &Song) {
    app.toggle_favorite(song);
}

fn fav_album(app: &mut App, album: &Album) {
    app.toggle_album_favorite(album);
}

fn fav_artist(app: &mut App, artist: &Artist) {
    app.toggle_artist_favorite(artist);
}

fn add_song_to_playlist(app: &mut App, playlist_id: &str, song_id: &str) {
    app.add_to_playlist(playlist_id, song_id);
}

fn create_playlist_call(
    app: &mut App,
    name: &str,
    comment: &str,
    public: bool,
    song_id: Option<String>,
) {
    app.create_playlist(name.to_string(), comment.to_string(), public, song_id);
}

fn rename_playlist_call(app: &mut App, id: &str, name: &str, comment: &str, public: bool) {
    app.rename_playlist(id, name.to_string(), comment.to_string(), public);
}

fn start_radio(app: &mut App, song: &Song) {
    let mut picks: Vec<Song> = Vec::new();
    for s in &app.library_songs {
        if s.id == song.id || s.id.is_empty() {
            continue;
        }
        let same_artist = !song.artist_id.is_empty() && s.artist_id == song.artist_id;
        let same_name = !song.artist.is_empty() && s.artist.eq_ignore_ascii_case(&song.artist);
        let same_genre = !song.genre.is_empty() && s.genre.eq_ignore_ascii_case(&song.genre);
        if same_artist || same_name || same_genre {
            picks.push(s.clone());
        }
        if picks.len() >= 24 {
            break;
        }
    }
    app.play_song_now(song);
    for s in picks {
        app.add_to_queue(&s);
    }
}

fn album_songs(app: &App, album: &Album) -> Vec<Song> {
    if let Some(d) = &app.detail.album {
        if d.album.id == album.id && !d.songs.is_empty() {
            return d.songs.clone();
        }
    }
    app.library_songs
        .iter()
        .filter(|s| !album.id.is_empty() && s.album_id == album.id)
        .cloned()
        .collect()
}

fn artist_songs(app: &App, artist: &Artist) -> Vec<Song> {
    let mut out = Vec::new();
    for s in &app.library_songs {
        let by_id = !artist.id.is_empty() && s.artist_id == artist.id;
        let by_name = !artist.name.is_empty() && s.artist.eq_ignore_ascii_case(&artist.name);
        let by_refs = s.artists.iter().any(|a| {
            (!artist.id.is_empty() && a.id == artist.id)
                || (!artist.name.is_empty() && a.name.eq_ignore_ascii_case(&artist.name))
        });
        if by_id || by_name || by_refs {
            out.push(s.clone());
        }
    }
    out
}

fn shuffle_album(app: &mut App, album: &Album) {
    app.play_album_shuffle(&album.id);
}

fn shuffle_artist(app: &mut App, artist: &Artist) {
    let songs = artist_songs(app, artist);
    if songs.is_empty() {
        app.play_artist(artist);
    } else {
        app.play_list(&songs, 0, true);
    }
}

fn queue_songs(app: &mut App, songs: &[Song], next: bool) {
    if songs.is_empty() {
        return;
    }
    if next {
        if app.current_song.is_none() {
            app.play_list(songs, 0, false);
            return;
        }
        for s in songs.iter().rev() {
            app.play_next_song(s);
        }
    } else {
        if app.current_song.is_none() && app.queue.is_empty() {
            app.play_list(songs, 0, false);
            return;
        }
        for s in songs {
            app.add_to_queue(s);
        }
    }
}

fn queue_album(app: &mut App, album: &Album, next: bool) {
    let songs = album_songs(app, album);
    if songs.is_empty() {
        if next && app.current_song.is_none() {
            app.play_album(album);
        } else if !next && app.current_song.is_none() && app.queue.is_empty() {
            app.play_album(album);
        }
        return;
    }
    queue_songs(app, &songs, next);
}

fn start_album_radio(app: &mut App, album: &Album) {
    let songs = album_songs(app, album);
    if let Some(seed) = songs.first() {
        start_radio(app, seed);
    } else if let Some(seed) = app
        .library_songs
        .iter()
        .find(|s| s.album_id == album.id || (!album.name.is_empty() && s.album == album.name))
        .cloned()
    {
        start_radio(app, &seed);
    }
}

fn album_downloads_complete(app: &App, album: &Album) -> bool {
    if album.id.is_empty() || album.song_count <= 0 {
        return false;
    }
    let songs = album_songs(app, album);
    if songs.is_empty() {
        return false;
    }
    songs.iter().all(|s| {
        app.downloads.iter().any(|j| {
            (j.song_id == s.id || j.id == s.id) && j.status.eq_ignore_ascii_case("completed")
        })
    })
}

fn remove_album_downloads(app: &mut App, album: &Album) {
    let songs = album_songs(app, album);
    let ids: Vec<String> = app
        .downloads
        .iter()
        .filter(|j| {
            j.status.eq_ignore_ascii_case("completed")
                && (songs.iter().any(|s| s.id == j.song_id || s.id == j.id)
                    || (!album.name.is_empty() && j.album == album.name))
        })
        .map(|j| j.id.clone())
        .collect();
    for id in ids {
        app.download_remove(&id, true);
    }
}

fn queue_artist(app: &mut App, artist: &Artist, next: bool) {
    let songs = artist_songs(app, artist);
    if songs.is_empty() {
        if next && app.current_song.is_none() {
            app.play_artist(artist);
        }
        return;
    }
    queue_songs(app, &songs, next);
}

fn instant_mix_artist(app: &mut App, artist: &Artist) {
    let songs = artist_songs(app, artist);
    if songs.is_empty() {
        app.play_artist(artist);
    } else {
        app.play_list(&songs, 0, true);
    }
}

fn song_share_query(song: &Song) -> String {
    let title = song.title.trim();
    let artist = song.artist.trim();
    format!("{} {}", title, artist).trim().to_string()
}

fn universal_share_url(query: &str) -> String {
    build_share_platforms(query)
        .last()
        .map(|p| p.url.clone())
        .unwrap_or_default()
}

fn copy_song_link(app: &mut App, song: &Song, ctx: &egui::Context) {
    let query = song_share_query(song);
    if query.is_empty() {
        app.set_note_error(i18n::t("No link found for this song"));
        return;
    }
    let url = universal_share_url(&query);
    if url.is_empty() {
        app.set_note_error(i18n::t("No link found for this song"));
    } else {
        ctx.copy_text(url);
        app.set_note_success(i18n::t("Link copied"));
    }
}

fn show_in_folder(app: &mut App, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        app.set_note_error(i18n::t("File path is unavailable."));
        return;
    }
    app.set_note_info(path.to_string());
    let p = std::path::Path::new(path);
    if p.exists() {
        if let Some(parent) = p.parent() {
            if let Some(parent) = parent.to_str() {
                crate::platform::open_external(parent);
            }
        }
    }
}

fn track_menu_rows(app: &App, song: &Song, ctx: &egui::Context) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = Vec::new();
    let s = song.clone();

    let s1 = s.clone();
    rows.push(menu_item("play", "Play", move |app| {
        app.play_song_now(&s1);
        app.ui.menu = None;
    }));
    let s2 = s.clone();
    rows.push(menu_item("next", "Play Next", move |app| {
        app.play_next_song(&s2);
        app.ui.menu = None;
    }));
    let s3 = s.clone();
    rows.push(menu_item("queue", "Add to Queue", move |app| {
        app.add_to_queue(&s3);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);

    let starred = app.is_song_starred(song);
    let s4 = s.clone();
    let fav_row = menu_item(
        if starred {
            "favorite-filled"
        } else {
            "favorite"
        },
        if starred { "Unfavorite" } else { "Favorite" },
        move |app| {
            fav_song(app, &s4);
            app.ui.menu = None;
        },
    );
    rows.push(with_accent(fav_row, starred));

    let rating = app
        .ratings
        .get(&song.id)
        .copied()
        .unwrap_or(song.user_rating)
        .clamp(0, 5);
    let s5 = s.clone();
    rows.push(menu_rating(rating, move |app, next| {
        app.set_rating(&s5, next);
        app.ui.menu = None;
    }));

    let s6 = s.clone();
    rows.push(menu_item("playlist", "Add to Playlist", move |app| {
        app.ui.menu = Some(MenuTarget::AddToPlaylist(s6.clone()));
    }));
    rows.push(MenuRow::Divider);

    let s7 = s.clone();
    rows.push(menu_item("radar", "Start Radio", move |app| {
        start_radio(app, &s7);
        app.ui.menu = None;
    }));

    if !song.album_id.is_empty() {
        let s8 = s.clone();
        rows.push(menu_item("disc", "Go to Album", move |app| {
            app.open_song_album(&s8);
            app.ui.menu = None;
        }));
    }

    let mut artist_id = song.artist_id.clone();
    if artist_id.is_empty() {
        for r in app.song_artist_refs(song) {
            let id = if !r.id.is_empty() {
                r.id
            } else {
                app.find_artist_id(&r.name)
            };
            if !id.is_empty() {
                artist_id = id;
                break;
            }
        }
    }
    if !artist_id.is_empty() {
        let aid = artist_id.clone();
        rows.push(menu_item("person", "Go to Artist", move |app| {
            app.open_artist_by_id(&aid);
            app.ui.menu = None;
        }));
    }

    if !song.path.trim().is_empty() {
        let p = song.path.clone();
        rows.push(menu_item("folder", "Show in Folder", move |app| {
            show_in_folder(app, &p);
            app.ui.menu = None;
        }));
    }
    rows.push(MenuRow::Divider);

    let s9 = s.clone();
    let ctx_copy = ctx.clone();
    rows.push(menu_item("link", "Copy Song Link", move |app| {
        copy_song_link(app, &s9, &ctx_copy);
        app.ui.menu = None;
    }));
    let s10 = s.clone();
    rows.push(menu_item("share", "Share", move |app| {
        app.ui.menu = Some(MenuTarget::ShareTrack(s10.clone()));
    }));
    let s11 = s.clone();
    rows.push(menu_item("info", "Song Info…", move |app| {
        app.ui.menu = Some(MenuTarget::TrackInfo(s11.clone()));
    }));
    rows.push(MenuRow::Divider);

    let completed_job = if song.id.is_empty() {
        None
    } else {
        app.downloads
            .iter()
            .find(|j| {
                (j.song_id == song.id || j.id == song.id)
                    && j.status.eq_ignore_ascii_case("completed")
            })
            .map(|j| j.id.clone())
    };
    if let Some(job_id) = completed_job {
        rows.push(menu_status("check-circle", "Downloaded"));
        rows.push(menu_item("trash", "Remove Download", move |app| {
            app.download_remove(&job_id, true);
            app.ui.menu = None;
        }));
    } else {
        let s12 = s.clone();
        rows.push(menu_item("download", "Download", move |app| {
            app.download_song(&s12);
            app.ui.menu = None;
        }));
    }

    rows
}

fn album_menu_rows(app: &App, album: &Album) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = Vec::new();
    let album_id = album.id.clone();
    rows.push(menu_item("play", "Play", move |app| {
        app.play_album_id(&album_id);
        app.ui.menu = None;
    }));
    let a_shuffle = album.clone();
    rows.push(menu_item("shuffle", "Shuffle", move |app| {
        shuffle_album(app, &a_shuffle);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);
    let a_next = album.clone();
    rows.push(menu_item("next", "Play Next", move |app| {
        queue_album(app, &a_next, true);
        app.ui.menu = None;
    }));
    let a_queue = album.clone();
    rows.push(menu_item("queue", "Add to Queue", move |app| {
        queue_album(app, &a_queue, false);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);
    let a_radio = album.clone();
    rows.push(menu_item("radar", "Start Radio", move |app| {
        start_album_radio(app, &a_radio);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);

    let starred = app.is_album_starred(album);
    let a_fav = album.clone();
    let fav_row = menu_item(
        if starred {
            "favorite-filled"
        } else {
            "favorite"
        },
        if starred { "Unfavorite" } else { "Favorite" },
        move |app| {
            fav_album(app, &a_fav);
            app.ui.menu = None;
        },
    );
    rows.push(with_accent(fav_row, starred));

    if album_downloads_complete(app, album) {
        let a_rm = album.clone();
        rows.push(menu_item("trash", "Remove Download", move |app| {
            remove_album_downloads(app, &a_rm);
            app.ui.menu = None;
        }));
    } else {
        let a_dl = album.clone();
        rows.push(menu_item("download", "Download Album", move |app| {
            app.download_album(&a_dl);
            app.ui.menu = None;
        }));
    }
    rows.push(MenuRow::Divider);

    let a_share = album.clone();
    rows.push(menu_item("share", "Share", move |app| {
        app.ui.menu = Some(MenuTarget::ShareAlbum(a_share.clone()));
    }));

    let artist_id = if !album.artist_id.is_empty() {
        album.artist_id.clone()
    } else {
        album
            .artists
            .iter()
            .find(|a| !a.id.is_empty())
            .map(|a| a.id.clone())
            .unwrap_or_default()
    };
    if !artist_id.is_empty() {
        let aid = artist_id.clone();
        rows.push(menu_item("person", "Go to Artist", move |app| {
            app.open_artist_by_id(&aid);
            app.ui.menu = None;
        }));
    }

    rows
}

fn artist_menu_rows(app: &App, artist: &Artist) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = Vec::new();
    let a_play = artist.clone();
    rows.push(menu_item("play", "Play", move |app| {
        app.play_artist(&a_play);
        app.ui.menu = None;
    }));
    let a_shuffle = artist.clone();
    rows.push(menu_item("shuffle", "Shuffle", move |app| {
        shuffle_artist(app, &a_shuffle);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);
    let a_next = artist.clone();
    rows.push(menu_item("next", "Play Next", move |app| {
        queue_artist(app, &a_next, true);
        app.ui.menu = None;
    }));
    let a_queue = artist.clone();
    rows.push(menu_item("queue", "Add to Queue", move |app| {
        queue_artist(app, &a_queue, false);
        app.ui.menu = None;
    }));
    let a_mix = artist.clone();
    rows.push(menu_item("sparkle", "Instant Mix", move |app| {
        instant_mix_artist(app, &a_mix);
        app.ui.menu = None;
    }));
    rows.push(MenuRow::Divider);

    let starred = app.is_artist_starred(artist);
    let a_fav = artist.clone();
    let fav_row = menu_item(
        if starred {
            "favorite-filled"
        } else {
            "favorite"
        },
        if starred { "Unfavorite" } else { "Favorite" },
        move |app| {
            fav_artist(app, &a_fav);
            app.ui.menu = None;
        },
    );
    rows.push(with_accent(fav_row, starred));
    rows.push(MenuRow::Divider);

    let a_share = artist.clone();
    rows.push(menu_item("share", "Share", move |app| {
        app.ui.menu = Some(MenuTarget::ShareArtist(a_share.clone()));
    }));
    rows
}

/// Custom server picker from Go's `drawServerMenuOverlay`.
fn server_menu_overlay(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    accent: Color32,
) {
    let servers = app.cfg.servers.clone();
    let current = app.cfg.current_server.clone();
    let n = servers.len() as f32;
    let row_h = 40.0_f32;
    let sep = 9.0_f32;
    let mut ph = 12.0 + n * row_h + 80.0 + sep + 40.0;
    if !servers.is_empty() {
        ph += sep;
    }
    let pw = 264.0_f32.min((screen.width() - 16.0).max(180.0));
    let max_h = (screen.height() - 16.0).max(60.0);
    let ph = ph.min(max_h);

    // Anchor above the sidebar server pill.
    let bar_h = if screen.height() < 620.0 {
        94.0_f32
    } else {
        PLAYER_H
    }
    .min(screen.height() * 0.25);
    let content_h = screen.height() - bar_h;
    let narrow = screen.width() < 1000.0;
    let sb_w = if narrow {
        theme::SIDEBAR_W.min(screen.width() * 0.75)
    } else {
        theme::SIDEBAR_W
    };
    let pill_min = Pos2::new(screen.min.x + 8.0, screen.min.y + content_h - 46.0 + 2.0);
    let pill_max = Pos2::new(
        screen.min.x + sb_w - 12.0 - 26.0 - 4.0,
        screen.min.y + content_h - 2.0,
    );
    let mut x = pill_min.x;
    if x + pw > screen.max.x - 8.0 {
        x = screen.max.x - pw - 8.0;
    }
    if x < screen.min.x + 8.0 {
        x = screen.min.x + 8.0;
    }
    let mut y = pill_min.y - ph - 8.0;
    if y < screen.min.y + 8.0 {
        y = pill_max.y + 8.0;
    }
    if y + ph > screen.max.y - 8.0 {
        y = screen.max.y - ph - 8.0;
    }
    if y < screen.min.y + 8.0 {
        y = screen.min.y + 8.0;
    }
    let panel = Rect::from_min_size(Pos2::new(x, y), Vec2::new(pw, ph));

    let mut dismiss = false;
    let mut select_server: Option<String> = None;
    let mut do_refresh = false;
    let mut do_manage = false;
    let mut toggle_discord = false;

    egui::Area::new(Id::new("aura_server_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .movable(false)
        .show(ctx, |ui| {
            let pointer_in_panel = ctx
                .pointer_interact_pos()
                .map(|p| panel.contains(p))
                .unwrap_or(false);
            let bd = ui.allocate_rect(screen, Sense::click());
            if (bd.clicked() || bd.secondary_clicked()) && !pointer_in_panel {
                dismiss = true;
            }
            let _panel_resp = ui.allocate_rect(panel, Sense::click());
            theme::dialog_panel(ui.painter(), panel, 14.0, theme);
            let row_w = pw - 12.0;
            let px = panel.min.x + 6.0;

            let mut ry = panel.min.y + 6.0;
            for (i, srv) in servers.iter().enumerate() {
                if ry + row_h > panel.max.y {
                    break;
                }
                let row = Rect::from_min_size(Pos2::new(px, ry), Vec2::new(row_w, row_h));
                let hovered = ui.rect_contains_pointer(row);
                let resp = ui.interact(
                    row,
                    Id::new(("aura_server_row", i, srv.id.clone())),
                    Sense::click(),
                );
                let ht = theme::animate_hover(ctx, resp.id, hovered || resp.hovered());
                if hovered {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if ht > 0.001 {
                    theme::fill_rrect(ui.painter(), row, 8.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
                }
                widgets::paint_text(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(row.min.x + 10.0, row.min.y),
                        Pos2::new(row.min.x + pw - 110.0, row.max.y),
                    ),
                    &srv.display_name(),
                    widgets::font(13.0),
                    theme.text,
                    Align2::LEFT_CENTER,
                    true,
                );
                if srv.id == current {
                    widgets::paint_text(
                        ui,
                        Rect::from_min_max(
                            Pos2::new(row.min.x + pw - 104.0, row.min.y),
                            Pos2::new(row.min.x + pw - 20.0, row.max.y),
                        ),
                        i18n::t("Active"),
                        overlay_bold(ctx, 11.0),
                        accent,
                        Align2::RIGHT_CENTER,
                        true,
                    );
                } else {
                    widgets::paint_text(
                        ui,
                        Rect::from_min_max(
                            Pos2::new(row.min.x + pw - 150.0, row.min.y),
                            Pos2::new(row.min.x + pw - 16.0, row.max.y),
                        ),
                        &srv.url,
                        widgets::font(11.0),
                        theme.muted,
                        Align2::RIGHT_CENTER,
                        true,
                    );
                }
                if resp.clicked() {
                    select_server = Some(srv.id.clone());
                }
                ry += row_h;
            }

            if !servers.is_empty() {
                let cy = ry + sep / 2.0;
                theme::fill_rrect(
                    ui.painter(),
                    Rect::from_min_max(
                        Pos2::new(px + 8.0, cy - 1.0),
                        Pos2::new(px + row_w - 8.0, cy + 1.0),
                    ),
                    0.0,
                    theme::surface_alpha(theme, 0x18),
                );
                ry += sep;
            }

            // Refresh Server
            if ry + row_h <= panel.max.y + 0.5 {
                let row = Rect::from_min_size(Pos2::new(px, ry), Vec2::new(row_w, row_h));
                let hovered = ui.rect_contains_pointer(row);
                let resp = ui.interact(row, Id::new("aura_server_refresh"), Sense::click());
                let ht = theme::animate_hover(ctx, resp.id, hovered || resp.hovered());
                if hovered {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if ht > 0.001 {
                    theme::fill_rrect(ui.painter(), row, 8.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
                }
                let ir = Rect::from_min_size(
                    Pos2::new(row.min.x + 10.0, row.min.y + (row_h - 15.0) / 2.0),
                    Vec2::splat(15.0),
                );
                widgets::paint_icon_centered(
                    ui,
                    &mut app.images,
                    ir,
                    "repeat",
                    15.0,
                    IconColor::Custom(theme.text_dim),
                );
                widgets::paint_text(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(row.min.x + 34.0, row.min.y),
                        Pos2::new(row.max.x - 16.0, row.max.y),
                    ),
                    i18n::t("Refresh Server"),
                    widgets::font(13.0),
                    theme.text,
                    Align2::LEFT_CENTER,
                    true,
                );
                if resp.clicked() {
                    do_refresh = true;
                }
                ry += row_h;
            }

            // Manage servers...
            if ry + row_h <= panel.max.y + 0.5 {
                let row = Rect::from_min_size(Pos2::new(px, ry), Vec2::new(row_w, row_h));
                let hovered = ui.rect_contains_pointer(row);
                let resp = ui.interact(row, Id::new("aura_server_manage"), Sense::click());
                let ht = theme::animate_hover(ctx, resp.id, hovered || resp.hovered());
                if hovered {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if ht > 0.001 {
                    theme::fill_rrect(ui.painter(), row, 8.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
                }
                widgets::paint_text(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(row.min.x + 10.0, row.min.y),
                        Pos2::new(row.max.x - 16.0, row.max.y),
                    ),
                    i18n::t("Manage servers..."),
                    widgets::font(13.0),
                    theme.text,
                    Align2::LEFT_CENTER,
                    true,
                );
                if resp.clicked() {
                    do_manage = true;
                }
                ry += row_h;
            }

            let cy = ry + sep / 2.0;
            if ry + sep + row_h <= panel.max.y + 0.5 {
                theme::fill_rrect(
                    ui.painter(),
                    Rect::from_min_max(
                        Pos2::new(px + 8.0, cy - 1.0),
                        Pos2::new(px + row_w - 8.0, cy + 1.0),
                    ),
                    0.0,
                    theme::surface_alpha(theme, 0x18),
                );
                ry += sep;

                let row = Rect::from_min_size(Pos2::new(px, ry), Vec2::new(row_w, row_h));
                let hovered = ui.rect_contains_pointer(row);
                let resp = ui.interact(row, Id::new("aura_server_incognito"), Sense::click());
                let ht = theme::animate_hover(ctx, resp.id, hovered || resp.hovered());
                if hovered {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if ht > 0.001 {
                    theme::fill_rrect(ui.painter(), row, 8.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
                }
                let incognito = !app.cfg.discord_enabled;
                widgets::paint_text(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(row.min.x + 10.0, row.min.y),
                        Pos2::new(row.min.x + row_w - 62.0, row.max.y),
                    ),
                    i18n::t("Incognito Mode"),
                    widgets::font(13.0),
                    if incognito { accent } else { theme.text },
                    Align2::LEFT_CENTER,
                    true,
                );
                let sw_rect = Rect::from_min_size(
                    Pos2::new(row.min.x + row_w - 54.0, row.min.y + 8.0),
                    Vec2::new(42.0, 24.0),
                );
                let sw_resp = widgets::draw_toggle_switch(ui, sw_rect, incognito, theme);
                if resp.clicked() || sw_resp.clicked() {
                    toggle_discord = true;
                }
            }
        });

    if dismiss {
        app.ui.menu = None;
        return;
    }
    if let Some(id) = select_server {
        app.ui.menu = None;
        app.use_server(&id);
    } else if do_refresh {
        app.ui.menu = None;
        app.refresh_server();
    } else if do_manage {
        app.ui.menu = None;
        app.ui.settings_pane = "servers".to_string();
        app.open_settings();
    } else if toggle_discord {
        app.cfg.discord_enabled = !app.cfg.discord_enabled;
        app.persist_config();
    }
}

// ===========================================================================
// Modal helpers
// ===========================================================================

fn centered_rect(screen: Rect, pw: f32, ph: f32) -> Rect {
    let max_w = (screen.width() - 32.0).max(160.0).min(screen.width());
    let max_h = (screen.height() - 32.0).max(120.0).min(screen.height());
    let w = pw.min(max_w).max(1.0);
    let h = ph.min(max_h).max(1.0);
    Rect::from_min_size(
        Pos2::new(screen.center().x - w / 2.0, screen.center().y - h / 2.0),
        Vec2::new(w, h),
    )
}

fn modal_shell(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    area_id: &str,
    pw: f32,
    ph: f32,
    body: impl FnOnce(&mut App, &mut Ui, Rect, &Theme) -> bool,
) {
    let panel = centered_rect(screen, pw, ph);
    let mut dismiss = false;
    egui::Area::new(Id::new(area_id))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .movable(false)
        .show(ctx, |ui| {
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(140));
            let pointer_in_panel = ctx
                .pointer_interact_pos()
                .map(|p| panel.contains(p))
                .unwrap_or(false);
            let bd = ui.allocate_rect(screen, Sense::click());
            if (bd.clicked() || bd.secondary_clicked()) && !pointer_in_panel {
                dismiss = true;
            }
            let _panel_resp = ui.allocate_rect(panel, Sense::click());
            theme::dialog_panel(ui.painter(), panel, 16.0, theme);
            if body(app, ui, panel, theme) {
                dismiss = true;
            }
        });
    if dismiss {
        app.ui.menu = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnStyle {
    Accent,
    Flat,
    Secondary,
    Active,
}

/// Mirrors the Go `button` widget: 8px radius, 10% accent hover mix for
/// accent buttons, surface washes for flat/secondary buttons.
#[allow(clippy::too_many_arguments)]
fn modal_button(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    label: &str,
    style: BtnStyle,
    enabled: bool,
    font_size: f32,
    theme: &Theme,
) -> bool {
    let label = i18n::t(label);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(rect, id, sense);
    let hovered = resp.hovered() || resp.is_pointer_button_down_on();
    let hover_t = if enabled { theme::animate_hover(ui.ctx(), id, hovered) } else { 0.0 };
    let pressed = resp.is_pointer_button_down_on();
    if hovered && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let radius = 8.0_f32;
    let (bg, fg, border) = match style {
        BtnStyle::Accent => {
            let bg = if !enabled {
                theme::with_alpha(theme.accent, 0x66)
            } else {
                theme::lerp_color(theme.accent, theme.text, 0.10 * hover_t)
            };
            let bg = if enabled && pressed {
                theme::lerp_color(bg, theme.base, 0.12)
            } else {
                bg
            };
            (bg, theme.accent_fg, None)
        }
        BtnStyle::Active => {
            if !enabled {
                (
                    theme::surface_alpha(theme, 0x0E),
                    theme.faint,
                    Some(theme::surface_alpha(theme, 0x0C)),
                )
            } else {
                (theme::with_alpha(theme.accent, 0x28), theme.text, None)
            }
        }
        BtnStyle::Flat => {
            let a = if !enabled { 0.0 } else { 0x12 as f32 * hover_t + if pressed { 0.06 } else { 0.0 } };
            let bg = if a > 0.5 { theme::surface_alpha(theme, a.round().clamp(0.0, 255.0) as u8) } else { Color32::TRANSPARENT };
            (bg, if enabled { theme.text_dim } else { theme.faint }, None)
        }
        BtnStyle::Secondary => {
            let a = if !enabled {
                0x0E
            } else {
                let v = 0x1B as f32 + (0x26 - 0x1B) as f32 * hover_t + if pressed { 0.08 } else { 0.0 };
                v.round().clamp(0.0, 255.0) as u8
            };
            (
                theme::surface_alpha(theme, a),
                if enabled { theme.text } else { theme.faint },
                Some(theme::surface_alpha(theme, 0x0C)),
            )
        }
    };
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        theme::fill_rrect(painter, rect, radius, bg);
    }
    if let Some(b) = border {
        theme::stroke_rrect(painter, rect.shrink(0.5), radius, 1.0, b);
    }
    widgets::paint_text(
        ui,
        rect,
        label,
        widgets::font(font_size),
        fg,
        Align2::CENTER_CENTER,
        true,
    );
    enabled && resp.clicked()
}

fn text_input(
    ui: &mut Ui,
    rect: Rect,
    widget_id: Id,
    value: &mut String,
    hint: &str,
    theme: &Theme,
) -> Response {
    let hint = i18n::t(hint);
    let focused = ui.ctx().memory(|m| m.has_focus(widget_id));
    let p = ui.painter().clone();
    theme::gradient_rrect(
        &p,
        rect,
        9.0,
        Color32::from_rgba_unmultiplied(0x18, 0x17, 0x1D, 0xE0),
        Color32::from_rgba_unmultiplied(0x10, 0x0F, 0x14, 0xE8),
    );
    if focused {
        theme::stroke_rrect(
            &p,
            rect.shrink(0.75),
            9.0,
            1.5,
            theme::with_alpha(theme.accent, 0xB0),
        );
    } else {
        theme::stroke_rrect(&p, rect.shrink(0.5), 9.0, 1.0, theme.glass_edge);
        theme::stroke_rrect(&p, rect.shrink(0.5), 9.0, 1.0, theme.glass_hi);
    }
    let pad_x = 10.0_f32;
    let inner = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_x, rect.min.y),
        Pos2::new(rect.max.x - pad_x, rect.max.y),
    );
    widgets::in_rect(ui, inner, |ui| {
        let te = egui::TextEdit::singleline(value)
            .id(widget_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .vertical_align(Align::Center)
            .hint_text(RichText::new(hint).color(theme.faint))
            .font(widgets::font(15.0))
            .text_color(theme.text);
        ui.add_sized(
            Vec2::new(inner.width().max(8.0), inner.height().max(8.0)),
            te,
        )
    })
}

fn temp_get<T: Clone + Send + Sync + 'static>(ui: &Ui, id: Id) -> Option<T> {
    ui.data(|d| d.get_temp::<T>(id))
}

fn temp_set<T: Clone + Send + Sync + 'static>(ui: &Ui, id: Id, value: T) {
    ui.data_mut(|d| d.insert_temp(id, value));
}

// ===========================================================================
// Modals
// ===========================================================================

fn paragraph_max(
    ui: &Ui,
    rect: Rect,
    text: &str,
    font_id: FontId,
    color: Color32,
    align: Align,
    max_rows: usize,
) {
    let _ = paint_layout_text(ui, rect, i18n::t(text), font_id, color, align, max_rows, false);
}

// ----- Track Info modal -----------------------------------------------------

struct TrackInfoRow {
    label: &'static str,
    value: String,
    wrap: bool,
}

struct TrackInfoGroup {
    title: &'static str,
    rows: Vec<TrackInfoRow>,
    rating: bool,
    rating_value: i32,
}

fn track_info_artist(song: &Song) -> String {
    let names: Vec<String> = song
        .artists
        .iter()
        .map(|a| a.name.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    if !names.is_empty() {
        names.join("; ")
    } else {
        song.artist.trim().to_string()
    }
}

fn track_info_playback_format(app: &App, song: &Song) -> String {
    let suffix = song.suffix.trim().to_lowercase();
    if suffix.is_empty() {
        return String::new();
    }
    let upper = suffix.to_uppercase();
    match suffix.as_str() {
        "ogg" | "opus" | "wma" => i18n::tf("MP3 (Auto-transcoded from {})", &[&upper]),
        "flac" | "alac" => {
            let (_, bitrate) = normalize_stream_quality(&app.cfg.stream_quality);
            if bitrate > 0 {
                i18n::tf(
                    "MP3 {} kbps (Transcoded from {})",
                    &[&bitrate.to_string(), &upper],
                )
            } else {
                i18n::tf("{} (Original)", &[&upper])
            }
        }
        _ => i18n::tf("{} (Original)", &[&upper]),
    }
}

fn build_track_info_groups(app: &App, song: &Song) -> Vec<TrackInfoGroup> {
    let mut title = song.title.trim().to_string();
    if title.is_empty() {
        title = i18n::t("Unknown title").to_string();
    }
    let mut artist = track_info_artist(song);
    if artist.is_empty() {
        artist = i18n::t("Unknown artist").to_string();
    }
    let mut album = song.album.trim().to_string();
    if album.is_empty() {
        album = i18n::t("Unknown album").to_string();
    }
    let duration = if song.duration > 0 {
        format_duration(song.duration as i64)
    } else {
        "—".to_string()
    };
    let mut track_rows = vec![
        TrackInfoRow {
            label: "Title",
            value: title.clone(),
            wrap: false,
        },
        TrackInfoRow {
            label: "Artist",
            value: artist.clone(),
            wrap: false,
        },
        TrackInfoRow {
            label: "Album",
            value: album,
            wrap: false,
        },
    ];
    if song.track > 0 {
        track_rows.push(TrackInfoRow {
            label: "Track #",
            value: song.track.to_string(),
            wrap: false,
        });
    }
    if song.disc_number > 0 {
        track_rows.push(TrackInfoRow {
            label: "Disc #",
            value: song.disc_number.to_string(),
            wrap: false,
        });
    }
    if song.year > 0 {
        track_rows.push(TrackInfoRow {
            label: "Year",
            value: song.year.to_string(),
            wrap: false,
        });
    }
    let genre = song.genre.trim();
    if !genre.is_empty() {
        track_rows.push(TrackInfoRow {
            label: "Genre",
            value: genre.to_string(),
            wrap: false,
        });
    }
    track_rows.push(TrackInfoRow {
        label: "Duration",
        value: duration,
        wrap: false,
    });
    if song.play_count > 0 {
        track_rows.push(TrackInfoRow {
            label: "Play Count",
            value: song.play_count.to_string(),
            wrap: false,
        });
    }

    let rating = app
        .ratings
        .get(&song.id)
        .copied()
        .unwrap_or(song.user_rating)
        .clamp(0, 5);

    let mut groups = vec![
        TrackInfoGroup {
            title: "Track Info",
            rows: track_rows,
            rating: false,
            rating_value: rating,
        },
        TrackInfoGroup {
            title: "Rating",
            rows: Vec::new(),
            rating: true,
            rating_value: rating,
        },
    ];

    let format = track_info_playback_format(app, song);
    if !format.is_empty() {
        groups.push(TrackInfoGroup {
            title: "Currently Playing As",
            rows: vec![TrackInfoRow {
                label: "Format",
                value: format,
                wrap: false,
            }],
            rating: false,
            rating_value: 0,
        });
    }

    let suffix = song.suffix.trim().to_uppercase();
    let mut file_rows: Vec<TrackInfoRow> = Vec::new();
    if song.bit_rate > 0 {
        file_rows.push(TrackInfoRow {
            label: "Bitrate",
            value: i18n::tf("{} kbps", &[&song.bit_rate.to_string()]),
            wrap: false,
        });
    }
    if !suffix.is_empty() {
        file_rows.push(TrackInfoRow {
            label: "Format",
            value: suffix,
            wrap: false,
        });
    }
    let content_type = song.content_type.trim();
    if !content_type.is_empty() {
        file_rows.push(TrackInfoRow {
            label: "Content Type",
            value: content_type.to_string(),
            wrap: false,
        });
    }
    if song.size > 0 {
        file_rows.push(TrackInfoRow {
            label: "File Size",
            value: format_bytes(song.size),
            wrap: false,
        });
    }
    let path = song.path.trim();
    if !path.is_empty() {
        file_rows.push(TrackInfoRow {
            label: "Path",
            value: path.to_string(),
            wrap: true,
        });
    }
    if !file_rows.is_empty() {
        groups.push(TrackInfoGroup {
            title: "Original File",
            rows: file_rows,
            rating: false,
            rating_value: 0,
        });
    }

    let mut id_rows: Vec<TrackInfoRow> = Vec::new();
    if !song.id.is_empty() {
        id_rows.push(TrackInfoRow {
            label: "Song ID",
            value: song.id.clone(),
            wrap: false,
        });
    }
    if !song.album_id.is_empty() {
        id_rows.push(TrackInfoRow {
            label: "Album ID",
            value: song.album_id.clone(),
            wrap: false,
        });
    }
    if !song.artist_id.is_empty() {
        id_rows.push(TrackInfoRow {
            label: "Artist ID",
            value: song.artist_id.clone(),
            wrap: false,
        });
    }
    if !id_rows.is_empty() {
        groups.push(TrackInfoGroup {
            title: "IDs",
            rows: id_rows,
            rating: false,
            rating_value: 0,
        });
    }
    groups
}

fn track_info_modal(app: &mut App, ctx: &egui::Context, theme: &Theme, screen: Rect, song: &Song) {
    let song = song.clone();
    modal_shell(
        app,
        ctx,
        theme,
        screen,
        "aura_modal_trackinfo",
        500.0,
        620.0,
        move |app, ui, panel, theme| {
            let pad = 22.0_f32;
            let bottom_pad = 16.0_f32;
            let mut dismiss = false;

            paint_top_text(
                ui,
                Pos2::new(panel.min.x + pad, panel.min.y + pad),
                "Track Info",
                widgets::heading_font(26.0),
                theme.text,
            );

            let title = if song.title.trim().is_empty() {
                i18n::t("Unknown title").to_string()
            } else {
                song.title.clone()
            };
            let mut artist = track_info_artist(&song);
            if artist.is_empty() {
                artist = i18n::t("Unknown artist").to_string();
            }

            let header_y = panel.min.y + pad + 40.0;
            let cover_size = if panel.width() < 360.0 { 48.0 } else { 64.0 };
            let cover_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, header_y),
                Vec2::splat(cover_size),
            );
            let cover_id = song.cover_id();
            let p = ui.painter().clone();
            paint_cover_alpha(
                app, &p, ctx, cover_rect, &title, &song.id, &cover_id, 8.0, 1.0,
            );
            let text_x = panel.min.x + pad + cover_size + 14.0;
            let text_right = (panel.max.x - pad).max(text_x + 40.0);
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(text_x, header_y + 4.0),
                    Pos2::new(text_right, header_y + 28.0),
                ),
                &title,
                overlay_bold(ctx, 17.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(text_x, header_y + 29.0),
                    Pos2::new(text_right, header_y + 50.0),
                ),
                &artist,
                widgets::font(13.0),
                theme.text_dim,
                Align2::LEFT_CENTER,
                true,
            );

            let divider_y = header_y + cover_size + 14.0;
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(panel.min.x + pad, divider_y),
                    Pos2::new(panel.max.x - pad, divider_y + 1.0),
                ),
                0.0,
                theme::surface_alpha(theme, 0x14),
            );
            let body_top = divider_y + 10.0;
            let btn_h = 36.0_f32;
            let footer_y = panel.max.y - bottom_pad - btn_h;
            let body_bottom = footer_y - 10.0;

            let groups = build_track_info_groups(app, &song);
            if body_bottom > body_top {
                let body_rect = Rect::from_min_max(
                    Pos2::new(panel.min.x + pad, body_top),
                    Pos2::new(panel.max.x - pad, body_bottom),
                );
                widgets::in_rect(ui, body_rect, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("aura_trackinfo_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width((ui.available_width() - 20.0).max(120.0));
                            let cw = ui.available_width().max(120.0);
                            let group_gap = 12.0_f32;
                            let row_h = 30.0_f32;
                            let wrap_row_h = 46.0_f32;
                            let rating_row_h = 34.0_f32;
                            let gap = 12.0_f32;
                            let mut label_w = cw * 0.38;
                            if label_w > 150.0 {
                                label_w = 150.0;
                            }
                            if label_w < 72.0 {
                                label_w = 72.0;
                            }
                            if label_w > cw - 64.0 {
                                label_w = (cw - 64.0).max(0.0);
                            }
                            let value_x = (label_w + gap).min(cw);

                            for (gi, group) in groups.iter().enumerate() {
                                if gi > 0 {
                                    ui.add_space(group_gap);
                                }
                                let (sec_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(cw, 24.0), Sense::hover());
                                widgets::paint_text(
                                    ui,
                                    sec_rect,
                                    &i18n::t(group.title).to_uppercase(),
                                    overlay_bold(ctx, 10.0),
                                    theme.faint,
                                    Align2::LEFT_CENTER,
                                    true,
                                );
                                if group.rating {
                                    let (rr, _) = ui.allocate_exact_size(
                                        Vec2::new(cw, rating_row_h),
                                        Sense::hover(),
                                    );
                                    let mut box_size = 30.0_f32;
                                    if box_size * 5.0 > cw * 0.8 {
                                        box_size = cw * 0.8 / 5.0;
                                    }
                                    if box_size < 16.0 {
                                        box_size = 16.0;
                                    }
                                    let start_x = rr.min.x + ((cw - box_size * 5.0) / 2.0).max(0.0);
                                    let rating_y = rr.min.y + (rating_row_h - box_size) / 2.0;
                                    let star_r = (box_size / 2.0 - 3.0).max(3.0);
                                    let rating_val = group.rating_value;
                                    let mut clicked_rating: Option<i32> = None;
                                    for star in 1..=5_i32 {
                                        let sr = Rect::from_min_size(
                                            Pos2::new(
                                                start_x + (star - 1) as f32 * box_size,
                                                rating_y,
                                            ),
                                            Vec2::splat(box_size),
                                        );
                                        let resp = ui.interact(
                                            sr,
                                            ui.id().with(("aura_ti_rate", star)),
                                            Sense::click(),
                                        );
                                        let hovered = resp.hovered();
                                        if hovered {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
                                        if ht > 0.001 {
                                            theme::fill_rrect(
                                                ui.painter(),
                                                sr,
                                                sr.height() / 2.0,
                                                theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8),
                                            );
                                        }
                                        let col = if star <= rating_val {
                                            theme.accent
                                        } else {
                                            theme::surface_alpha(theme, 0x55)
                                        };
                                        draw_star(ui.painter(), sr.center(), star_r, col);
                                        if resp.clicked() {
                                            clicked_rating =
                                                Some(if star == rating_val { 0 } else { star });
                                        }
                                    }
                                    if let Some(next) = clicked_rating {
                                        app.set_rating(&song, next);
                                    }
                                } else {
                                    for row in &group.rows {
                                        let rh = if row.wrap { wrap_row_h } else { row_h };
                                        let (r, _) = ui
                                            .allocate_exact_size(Vec2::new(cw, rh), Sense::hover());
                                        widgets::paint_text(
                                            ui,
                                            Rect::from_min_max(
                                                r.min,
                                                Pos2::new(r.min.x + label_w, r.max.y),
                                            ),
                                            i18n::t(row.label),
                                            widgets::font(12.0),
                                            theme.text_dim,
                                            Align2::LEFT_CENTER,
                                            true,
                                        );
                                        if row.wrap {
                                            if value_x < cw {
                                                let val_rect = Rect::from_min_max(
                                                    Pos2::new(r.min.x + value_x, r.min.y + 3.0),
                                                    Pos2::new(r.max.x, r.max.y - 1.0),
                                                );
                                                let _ = paint_layout_text(
                                                    ui,
                                                    val_rect,
                                                    &row.value,
                                                    widgets::font(13.0),
                                                    theme.text,
                                                    Align::LEFT,
                                                    2,
                                                    false,
                                                );
                                            }
                                        } else if value_x < cw {
                                            widgets::paint_text(
                                                ui,
                                                Rect::from_min_max(
                                                    Pos2::new(r.min.x + value_x, r.min.y),
                                                    r.max,
                                                ),
                                                &row.value,
                                                widgets::font(13.0),
                                                theme.text,
                                                Align2::RIGHT_CENTER,
                                                true,
                                            );
                                        }
                                    }
                                }
                            }
                            ui.add_space(4.0);
                        });
                });
            }

            let close_w = 96.0_f32.min((panel.width() - 2.0 * pad).max(40.0));
            let close_rect = Rect::from_min_size(
                Pos2::new(panel.max.x - pad - close_w, footer_y),
                Vec2::new(close_w, btn_h),
            );
            if modal_button(
                ui,
                Id::new("aura_ti_close"),
                close_rect,
                "Close",
                BtnStyle::Accent,
                true,
                15.0,
                theme,
            ) {
                dismiss = true;
            }
            dismiss
        },
    );
}

// ----- Share modal ----------------------------------------------------------

struct SharePlatform {
    key: &'static str,
    name: &'static str,
    asset: &'static str,
    url: String,
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

fn build_share_platforms(query: &str) -> Vec<SharePlatform> {
    let q = percent_encode(query.trim());
    vec![
        SharePlatform {
            key: "spotify",
            name: "Spotify",
            asset: "share/spotify.png",
            url: format!("https://open.spotify.com/search/{}", q),
        },
        SharePlatform {
            key: "apple",
            name: "Apple Music",
            asset: "share/applemusic.png",
            url: format!("https://music.apple.com/search?term={}", q),
        },
        SharePlatform {
            key: "youtube",
            name: "YouTube Music",
            asset: "share/youtubemusic.png",
            url: format!("https://music.youtube.com/search?q={}", q),
        },
        SharePlatform {
            key: "deezer",
            name: "Deezer",
            asset: "share/deezer.png",
            url: format!("https://www.deezer.com/search/{}", q),
        },
        SharePlatform {
            key: "yandex",
            name: "Yandex Music",
            asset: "share/yandexmusic.png",
            url: format!("https://music.yandex.ru/search?text={}", q),
        },
        SharePlatform {
            key: "universal",
            name: "Universal Link",
            asset: "share/universal.png",
            url: format!("https://song.link/search?q={}", q),
        },
    ]
}

fn draw_copy_icon(painter: &Painter, rect: Rect, copied: bool, tint: Color32, theme: &Theme) {
    let x = rect.min.x;
    let y = rect.min.y;
    let w = rect.width();
    let h = rect.height();
    if copied {
        painter.circle_filled(
            rect.center(),
            w.min(h) / 2.0,
            Color32::from_rgb(0x2F, 0xC8, 0x5B),
        );
        let c1 = Pos2::new(x + w * 0.26, y + h * 0.52);
        let c2 = Pos2::new(x + w * 0.42, y + h * 0.68);
        let c3 = Pos2::new(x + w * 0.76, y + h * 0.34);
        painter.add(egui::Shape::line(
            vec![c1, c2, c3],
            Stroke::new((w / 10.0).max(1.5), Color32::WHITE),
        ));
        return;
    }
    let _ = theme;
    let sw = 1.5_f32;
    let lr = 2.0_f32;
    // Front sheet.
    theme::stroke_rrect(
        painter,
        Rect::from_min_max(
            Pos2::new(x + w * 0.30, y + h * 0.30),
            Pos2::new(x + w * 0.90, y + h * 0.90),
        ),
        lr,
        sw,
        tint,
    );
    // Back sheet: rounded top-left corner.
    let mut pts = Vec::new();
    pts.push(Pos2::new(x + w * 0.10, y + h * 0.60));
    pts.push(Pos2::new(x + w * 0.10, y + h * 0.22));
    for i in 0..=4 {
        let a = std::f32::consts::PI + i as f32 * (std::f32::consts::FRAC_PI_2 / 4.0);
        pts.push(Pos2::new(
            x + w * 0.22 + w * 0.12 * a.cos() * -1.0,
            y + h * 0.22 + h * 0.12 * a.sin() * -1.0,
        ));
    }
    pts.push(Pos2::new(x + w * 0.58, y + h * 0.10));
    for i in 0..=4 {
        let a = 1.5 * std::f32::consts::PI + i as f32 * (std::f32::consts::FRAC_PI_2 / 4.0);
        pts.push(Pos2::new(
            x + w * 0.58 + w * 0.12 * a.cos(),
            y + h * 0.22 + h * 0.12 * a.sin(),
        ));
    }
    pts.push(Pos2::new(x + w * 0.70, y + h * 0.40));
    painter.add(egui::Shape::line(pts, Stroke::new(sw, tint)));
}

#[allow(clippy::too_many_arguments)]
fn draw_share_row(
    ui: &mut Ui,
    app: &mut App,
    theme: &Theme,
    row_rect: Rect,
    plat: &SharePlatform,
    copied_now: &mut String,
    copied_id: Id,
) {
    let disabled = plat.url.trim().is_empty();
    let copy_size = 32.0_f32;
    let copy_rect = Rect::from_min_size(
        Pos2::new(
            row_rect.max.x - 12.0 - copy_size,
            row_rect.center().y - copy_size / 2.0,
        ),
        Vec2::splat(copy_size),
    );
    let row_resp = ui.interact(
        row_rect,
        ui.id().with(("aura_share_open", plat.key)),
        if disabled {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let copy_resp = if disabled {
        ui.interact(
            copy_rect,
            ui.id().with(("aura_share_copy", plat.key)),
            Sense::hover(),
        )
    } else {
        ui.interact(
            copy_rect,
            ui.id().with(("aura_share_copy", plat.key)),
            Sense::click(),
        )
    };
    let hovered = (row_resp.hovered() || copy_resp.hovered()) && !disabled;
    let hover_t = theme::animate_hover(ui.ctx(), copy_resp.id, hovered);
    let p = ui.painter().clone();
    theme::fill_rrect(&p, row_rect, 12.0, theme::surface_alpha(theme, 0x0E));
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if hover_t > 0.001 {
        theme::fill_rrect(&p, row_rect, 12.0, theme::surface_alpha(theme, (0x0C as f32 * hover_t).round() as u8));
    }
    let icon_alpha = if disabled { 0x61 } else { 0xFF };
    let name_col = if disabled {
        theme::with_alpha(theme.text, 0x66)
    } else {
        theme.text
    };
    let sub_col = if disabled {
        theme::with_alpha(theme.muted, 0x88)
    } else {
        theme.muted
    };
    let icon_size = 28.0_f32;
    let icon_rect = Rect::from_min_size(
        Pos2::new(row_rect.min.x + 16.0, row_rect.center().y - icon_size / 2.0),
        Vec2::splat(icon_size),
    );
    let mut drew = false;
    if let Some(tex) = app.images.embedded(ui.ctx(), plat.asset) {
        paint_texture_rect(&p, tex, icon_rect, Color32::from_white_alpha(icon_alpha));
        drew = true;
    }
    if !drew {
        let (c0, _) = default_cover_colors(plat.key);
        p.circle_filled(
            icon_rect.center(),
            icon_size / 2.0,
            theme::fade_color(c0, icon_alpha as f32 / 255.0),
        );
    }
    let text_left = row_rect.min.x + 16.0 + icon_size + 14.0;
    let right_reserve = if disabled { 112.0 } else { 48.0 };
    let text_right = (row_rect.max.x - 12.0 - right_reserve).max(text_left + 24.0);
    if disabled {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(text_left, row_rect.min.y),
                Pos2::new(text_right, row_rect.max.y),
            ),
            plat.name,
            widgets::font(14.0),
            name_col,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(row_rect.max.x - 108.0, row_rect.min.y),
                Pos2::new(row_rect.max.x - 16.0, row_rect.max.y),
            ),
            i18n::t("Not available"),
            widgets::font(12.0),
            sub_col,
            Align2::RIGHT_CENTER,
            true,
        );
        return;
    }
    widgets::paint_text(
        ui,
        Rect::from_min_max(
            Pos2::new(text_left, row_rect.min.y + 8.0),
            Pos2::new(text_right, row_rect.min.y + 31.0),
        ),
        i18n::t(plat.name),
        widgets::font(14.0),
        name_col,
        Align2::LEFT_CENTER,
        true,
    );
    widgets::paint_text(
        ui,
        Rect::from_min_max(
            Pos2::new(text_left, row_rect.min.y + 29.0),
            Pos2::new(text_right, row_rect.min.y + 49.0),
        ),
        i18n::t("Opens a search"),
        widgets::font(11.0),
        sub_col,
        Align2::LEFT_CENTER,
        true,
    );
    let copy_ht = theme::animate_hover(ui.ctx(), copy_resp.id, copy_resp.hovered());
    if copy_ht > 0.001 {
        theme::fill_rrect(
            &p,
            copy_rect,
            copy_size / 2.0,
            theme::hover_alpha(theme, (0x14 as f32 * copy_ht).round() as u8),
        );
    }
    let is_copied = copied_now.as_str() == plat.key;
    let ci_icon = Rect::from_center_size(copy_rect.center(), Vec2::splat(19.0));
    draw_copy_icon(&p, ci_icon, is_copied, theme.accent, theme);
    if copy_resp.clicked() {
        ui.ctx().copy_text(plat.url.clone());
        app.set_note_success(i18n::t("Link copied"));
        *copied_now = plat.key.to_string();
        ui.data_mut(|d| d.insert_temp(copied_id, (*copied_now).clone()));
    } else if row_resp.clicked() && !disabled {
        ui.ctx().open_url(egui::OpenUrl::new_tab(plat.url.clone()));
    }
}

fn share_modal(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    target: &MenuTarget,
) {
    let (title, subtitle, query, include_universal, target_key) = match target {
        MenuTarget::ShareTrack(song) => {
            let t = if song.title.trim().is_empty() {
                i18n::t("Unknown title").to_string()
            } else {
                song.title.clone()
            };
            let a = song.artist.clone();
            let q = format!("{} {}", t, a).trim().to_string();
            (t, a, q, true, format!("song:{}", song.id))
        }
        MenuTarget::ShareAlbum(album) => {
            let t = if album.name.trim().is_empty() {
                i18n::t("Unknown album").to_string()
            } else {
                album.name.clone()
            };
            let a = album.artist.clone();
            let q = format!("{} {}", t, a).trim().to_string();
            (t, a, q, false, format!("album:{}", album.id))
        }
        MenuTarget::ShareArtist(artist) => {
            let t = if artist.name.trim().is_empty() {
                i18n::t("Unknown artist").to_string()
            } else {
                artist.name.clone()
            };
            let q = t.clone();
            (t, String::new(), q, false, format!("artist:{}", artist.id))
        }
        _ => (
            i18n::t("Unknown").to_string(),
            String::new(),
            String::new(),
            false,
            "unknown".to_string(),
        ),
    };
    let _ = (title, subtitle);
    let platforms = build_share_platforms(&query);
    let ph = if include_universal { 540.0 } else { 450.0 };

    modal_shell(
        app,
        ctx,
        theme,
        screen,
        "aura_modal_share",
        460.0,
        ph,
        move |app, ui, panel, theme| {
            let pad = 18.0_f32;
            let mut dismiss = false;
            // Reset the copied-platform indicator when the share target changes.
            let key_id = Id::new("aura_share_target_key");
            let prev_key = temp_get::<String>(ui, key_id).unwrap_or_default();
            if prev_key != target_key {
                temp_set(ui, key_id, target_key.clone());
                temp_set(ui, Id::new("aura_share_copied"), String::new());
            }
            let copied_id = Id::new("aura_share_copied");
            let mut copied_now = temp_get::<String>(ui, copied_id).unwrap_or_default();

            // Centered title (Go drawTextRow with align Middle).
            widgets::paint_text(
                ui,
                Rect::from_min_size(
                    Pos2::new(panel.min.x + pad, panel.min.y),
                    Vec2::new(panel.width() - 2.0 * pad, 40.0),
                ),
                i18n::t("Share"),
                overlay_bold(ctx, 18.0),
                theme.text,
                Align2::CENTER_CENTER,
                true,
            );

            let btn_h = 36.0_f32;
            let footer_y = panel.max.y - pad - btn_h;
            let body_top = panel.min.y + 40.0;
            let body_bottom = footer_y - 8.0;

            if body_bottom > body_top + 20.0 {
                let body_rect = Rect::from_min_max(
                    Pos2::new(panel.min.x, body_top),
                    Pos2::new(panel.max.x, body_bottom),
                );
                let scroll_id = match target_key.split(':').next().unwrap_or("x") {
                    "song" => "aura_share_scroll_track",
                    "album" => "aura_share_scroll_album",
                    _ => "aura_share_scroll_artist",
                };
                widgets::in_rect(ui, body_rect, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(scroll_id)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width((ui.available_width() - 20.0).max(160.0));
                            let cw = ui.available_width().max(160.0);
                            let mut pad_x = 16.0_f32;
                            let mut row_w = cw - 2.0 * pad_x;
                            if row_w < 120.0 {
                                row_w = cw;
                                pad_x = 0.0;
                            }
                            let row_h = 56.0_f32;
                            let gap = 8.0_f32;
                            let divider_h = 17.0_f32;
                            ui.add_space(4.0);
                            let total = if include_universal { 6 } else { 5 };
                            for (pi, plat) in platforms.iter().take(total).enumerate() {
                                if pi == 5 && include_universal {
                                    ui.add_space(gap);
                                    let (slot, _) = ui.allocate_exact_size(
                                        Vec2::new(cw, divider_h),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        Rect::from_min_max(
                                            Pos2::new(slot.min.x + pad_x + 4.0, slot.min.y),
                                            Pos2::new(
                                                slot.min.x + cw - pad_x - 4.0,
                                                slot.min.y + 1.0,
                                            ),
                                        ),
                                        0.0,
                                        theme::surface_alpha(theme, 0x18),
                                    );
                                } else if pi > 0 {
                                    ui.add_space(gap);
                                }
                                let (slot, _) =
                                    ui.allocate_exact_size(Vec2::new(cw, row_h), Sense::hover());
                                let row_rect = Rect::from_min_size(
                                    Pos2::new(slot.min.x + pad_x, slot.min.y),
                                    Vec2::new(row_w, row_h),
                                );
                                draw_share_row(
                                    ui,
                                    app,
                                    theme,
                                    row_rect,
                                    plat,
                                    &mut copied_now,
                                    copied_id,
                                );
                            }
                            ui.add_space(if include_universal { 6.0 } else { gap + 6.0 });
                        });
                });
            }

            let done_w = 88.0_f32.min((panel.width() - 2.0 * pad).max(40.0));
            let done_rect = Rect::from_min_size(
                Pos2::new(panel.max.x - pad - done_w, footer_y),
                Vec2::new(done_w, btn_h),
            );
            if modal_button(
                ui,
                Id::new("aura_share_done"),
                done_rect,
                "Done",
                BtnStyle::Accent,
                true,
                15.0,
                theme,
            ) {
                dismiss = true;
            }
            dismiss
        },
    );
}

// ----- Add to Playlist modal ------------------------------------------------

fn add_to_playlist_modal(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    song: &Song,
) {
    let song = song.clone();
    let max_list_h = (screen.height() - 230.0).max(90.0);
    let row_h = 44.0_f32;
    let list_h = (app.playlists.len() as f32 * row_h)
        .max(56.0)
        .min(max_list_h);
    let ph = 96.0 + list_h + 74.0;
    modal_shell(
        app,
        ctx,
        theme,
        screen,
        "aura_modal_add_playlist",
        460.0,
        ph,
        move |app, ui, panel, theme| {
            let pad = 24.0_f32;
            let mut dismiss = false;
            paint_top_text(
                ui,
                Pos2::new(panel.min.x + pad, panel.min.y + pad),
                "Add to Playlist",
                widgets::heading_font(34.0),
                theme.text,
            );
            let song_title = if song.title.trim().is_empty() {
                i18n::t("Unknown title").to_string()
            } else {
                song.title.clone()
            };
            let song_artist = if song.artist.trim().is_empty() {
                i18n::t("Unknown artist").to_string()
            } else {
                song.artist.clone()
            };
            widgets::paint_text(
                ui,
                Rect::from_min_size(
                    Pos2::new(panel.min.x + pad, panel.min.y + pad + 46.0),
                    Vec2::new((panel.width() - 2.0 * pad).max(40.0), 22.0),
                ),
                &format!("{} · {}", song_title, song_artist),
                widgets::font(13.0),
                theme.text_dim,
                Align2::LEFT_CENTER,
                true,
            );

            let playlists = app.playlists.clone();
            let list_y = panel.min.y + 96.0;
            let list_bottom = (list_y + list_h).min(panel.max.y - 8.0);
            let list_rect = Rect::from_min_max(
                Pos2::new(panel.min.x + pad, list_y),
                Pos2::new(panel.max.x - pad, list_bottom),
            );
            let mut clicked: Option<String> = None;

            widgets::in_rect(ui, list_rect, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("aura_add_playlist_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width((ui.available_width() - 20.0).max(120.0));
                        let cw = ui.available_width().max(120.0);
                        if playlists.is_empty() {
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(cw, 56.0), Sense::hover());
                            widgets::paint_text(
                                ui,
                                Rect::from_min_size(
                                    Pos2::new(r.min.x + 8.0, r.min.y + 10.0),
                                    Vec2::new((cw - 16.0).max(20.0), 42.0),
                                ),
                                i18n::t("No playlists found."),
                                widgets::font(13.0),
                                theme.text_dim,
                                Align2::LEFT_TOP,
                                true,
                            );
                            return;
                        }
                        for pl in &playlists {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(cw, 44.0), Sense::click());
                            let hovered = resp.hovered();
                            let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
                            if hovered {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if ht > 0.001 {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(8),
                                    theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8),
                                );
                            }
                            let pl_name = if pl.name.trim().is_empty() {
                                i18n::t("Playlist").to_string()
                            } else {
                                pl.name.clone()
                            };
                            widgets::paint_text(
                                ui,
                                Rect::from_min_max(
                                    Pos2::new(r.min.x + 10.0, r.min.y),
                                    Pos2::new((r.max.x - 96.0).max(r.min.x + 30.0), r.max.y),
                                ),
                                &pl_name,
                                widgets::font(14.0),
                                theme.text,
                                Align2::LEFT_CENTER,
                                true,
                            );
                            let count = pl.song_count;
                            let count_label = i18n::nsongs(count.max(0) as usize);
                            widgets::paint_text(
                                ui,
                                Rect::from_min_max(
                                    Pos2::new((r.max.x - 90.0).max(r.min.x + 10.0), r.min.y),
                                    Pos2::new(r.max.x - 10.0, r.max.y),
                                ),
                                &count_label,
                                widgets::font(12.0),
                                theme.muted,
                                Align2::RIGHT_CENTER,
                                true,
                            );
                            if resp.clicked() {
                                clicked = Some(pl.id.clone());
                            }
                        }
                    });
            });

            if let Some(pl_id) = clicked {
                if !song.id.is_empty() {
                    add_song_to_playlist(app, &pl_id, &song.id);
                }
                app.ui.menu = None;
            }

            let btn_h = 38.0_f32;
            let nw = 184.0_f32.min((panel.width() - 2.0 * pad).max(40.0));
            let mut by = panel.max.y - 20.0 - btn_h;
            if by < list_y + list_h + 8.0 {
                by = list_y + list_h + 8.0;
            }
            let new_rect =
                Rect::from_min_size(Pos2::new(panel.min.x + pad, by), Vec2::new(nw, btn_h));
            if modal_button(
                ui,
                Id::new("aura_atp_new"),
                new_rect,
                "New Playlist...",
                BtnStyle::Secondary,
                true,
                14.0,
                theme,
            ) {
                app.ui.menu = Some(MenuTarget::CreatePlaylist(Some(song.id.clone())));
            }
            dismiss
        },
    );
}

// ----- Create / Rename playlist modals --------------------------------------

#[allow(clippy::too_many_arguments)]
fn playlist_name_modal(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    rename: Option<(String, String)>,
    create_song_id: Option<String>,
) {
    let is_rename = rename.is_some();
    let create_sig = format!("create:{:?}", create_song_id);
    let (
        sig,
        init_name,
        init_comment,
        init_public,
        title,
        confirm_label,
        modal_id,
        name_temp_id,
        sig_id,
        input_id,
    ) = if let Some((id, current)) = rename.clone() {
        let (comment, public) = app
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map(|p| (p.comment.clone(), p.public))
            .unwrap_or((String::new(), false));
        (
            format!("rename:{}:{}", id, current),
            current,
            comment,
            public,
            "Rename Playlist",
            "Save",
            "aura_modal_rename_playlist",
            Id::new("aura_plrename_name"),
            Id::new("aura_plrename_sig"),
            Id::new("aura_plrename_name_input"),
        )
    } else {
        (
            create_sig,
            String::new(),
            String::new(),
            false,
            "New Playlist",
            "Create",
            "aura_modal_create_playlist",
            Id::new("aura_plcreate_name"),
            Id::new("aura_plcreate_sig"),
            Id::new("aura_plcreate_name_input"),
        )
    };
    let rename_id = rename.as_ref().map(|(id, _)| id.clone());
    let create_song_id_for_action = if is_rename { None } else { create_song_id };
    let comment_for_action = init_comment.clone();
    let public_for_action = init_public;

    modal_shell(
        app,
        ctx,
        theme,
        screen,
        modal_id,
        460.0,
        218.0,
        move |app, ui, panel, theme| {
            let pad = 24.0_f32;
            let prev_sig = temp_get::<String>(ui, sig_id).unwrap_or_default();
            if prev_sig != sig {
                temp_set(ui, name_temp_id, init_name.clone());
                temp_set(ui, sig_id, sig.clone());
                ui.memory_mut(|m| m.request_focus(input_id));
            }
            let mut name: String = temp_get::<String>(ui, name_temp_id).unwrap_or_default();
            let mut dismiss = false;

            paint_top_text(
                ui,
                Pos2::new(panel.min.x + pad, panel.min.y + pad),
                title,
                widgets::heading_font(34.0),
                theme.text,
            );

            let field_h = 44.0_f32;
            let field_y = panel.min.y + pad + 62.0;
            let field_w = (panel.width() - 2.0 * pad).max(80.0);
            let name_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, field_y),
                Vec2::new(field_w, field_h),
            );
            let name_resp = text_input(ui, name_rect, input_id, &mut name, "Playlist name", theme);
            temp_set(ui, name_temp_id, name.clone());

            let btn_h = 36.0_f32;
            let by = panel.max.y - pad - btn_h;
            let confirm_w = 116.0_f32;
            let cancel_w = 98.0_f32;
            let gap = 10.0_f32;
            let confirm_x = panel.max.x - pad - confirm_w;
            let cancel_x = confirm_x - gap - cancel_w;
            let cancel_rect =
                Rect::from_min_size(Pos2::new(cancel_x, by), Vec2::new(cancel_w, btn_h));
            let confirm_rect =
                Rect::from_min_size(Pos2::new(confirm_x, by), Vec2::new(confirm_w, btn_h));

            if modal_button(
                ui,
                ui.id().with("aura_pl_cancel"),
                cancel_rect,
                "Cancel",
                BtnStyle::Flat,
                true,
                15.0,
                theme,
            ) {
                dismiss = true;
            }
            let trimmed = name.trim().to_string();
            let enabled = !trimmed.is_empty();
            let enter =
                name_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && enabled;
            let clicked = modal_button(
                ui,
                ui.id().with("aura_pl_confirm"),
                confirm_rect,
                confirm_label,
                BtnStyle::Accent,
                enabled,
                15.0,
                theme,
            );
            if (clicked || enter) && enabled {
                if let Some(id) = rename_id.as_ref() {
                    rename_playlist_call(app, id, &trimmed, &comment_for_action, public_for_action);
                } else {
                    create_playlist_call(
                        app,
                        &trimmed,
                        &comment_for_action,
                        public_for_action,
                        create_song_id_for_action.clone(),
                    );
                }
                app.ui.menu = None;
            }
            dismiss
        },
    );
}

fn delete_playlist_modal(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    id: &str,
    name: &str,
) {
    let id = id.to_string();
    let name = if name.trim().is_empty() {
        i18n::t("Playlist").to_string()
    } else {
        name.to_string()
    };
    modal_shell(
        app,
        ctx,
        theme,
        screen,
        "aura_modal_delete_playlist",
        440.0,
        216.0,
        move |app, ui, panel, theme| {
            let pad = 24.0_f32;
            let mut dismiss = false;
            paint_top_text(
                ui,
                Pos2::new(panel.min.x + pad, panel.min.y + pad),
                "Delete Playlist?",
                widgets::heading_font(32.0),
                theme.text,
            );
            let body = i18n::tf(
                "Are you sure you want to delete \"{}\"? This cannot be undone.",
                &[&name],
            );
            let body_rect = Rect::from_min_max(
                Pos2::new(panel.min.x + pad, panel.min.y + pad + 52.0),
                Pos2::new(panel.max.x - pad, panel.max.y - 68.0),
            );
            paragraph_max(
                ui,
                body_rect,
                &body,
                widgets::font(14.0),
                theme.text_dim,
                Align::LEFT,
                3,
            );

            let btn_h = 36.0_f32;
            let by = panel.max.y - pad - btn_h;
            let delete_w = 116.0_f32;
            let cancel_w = 98.0_f32;
            let gap = 10.0_f32;
            let delete_x = panel.max.x - pad - delete_w;
            let cancel_x = delete_x - gap - cancel_w;
            let cancel_rect =
                Rect::from_min_size(Pos2::new(cancel_x, by), Vec2::new(cancel_w, btn_h));
            let delete_rect =
                Rect::from_min_size(Pos2::new(delete_x, by), Vec2::new(delete_w, btn_h));
            if modal_button(
                ui,
                Id::new("aura_del_cancel"),
                cancel_rect,
                "Cancel",
                BtnStyle::Flat,
                true,
                15.0,
                theme,
            ) {
                dismiss = true;
            }
            if modal_button(
                ui,
                Id::new("aura_del_confirm"),
                delete_rect,
                "Delete",
                BtnStyle::Accent,
                true,
                15.0,
                theme,
            ) {
                app.delete_playlist(&id);
                app.ui.menu = None;
            }
            dismiss
        },
    );
}

// ===========================================================================
// Tuner popover
// ===========================================================================

fn pitch_semitone_label(semitones: i32) -> String {
    if semitones == 0 {
        i18n::t("Pitch").to_string()
    } else {
        format!("{:+}", semitones)
    }
}

fn player_bar_tuner_button(screen: Rect) -> Rect {
    let w = screen.width();
    let bar_h = if screen.height() < 620.0 {
        94.0_f32
    } else {
        PLAYER_H
    }
    .min(screen.height() * 0.25);
    let bar_top = screen.max.y - bar_h;
    let pad = 22.0_f32;
    let volume_w = 122.0_f32;
    let right_btn = 30.0_f32;
    let right_gap = 6.0_f32;
    let right_icons_w = 4.0 * right_btn + 3.0 * right_gap;
    let right_with_volume_w = right_icons_w + 12.0 + volume_w;
    let compact = w < 940.0;
    let (right_w, show_icons) = if compact {
        (volume_w, false)
    } else {
        let flank = if w >= 1180.0 { 336.0_f32 } else { 220.0_f32 };
        (flank.max(right_with_volume_w), true)
    };
    let right_x = screen.min.x + w - pad - right_w;
    let gy = bar_top + (bar_h - right_btn) / 2.0;
    if show_icons {
        let group_w = right_icons_w + 12.0 + volume_w;
        let gx = right_x + right_w - group_w;
        // Icons are ordered: lyrics, queue, tuner, fullscreen.
        let tuner_x = gx + 2.0 * (right_btn + right_gap);
        Rect::from_min_size(Pos2::new(tuner_x, gy), Vec2::splat(right_btn))
    } else {
        // Compact layout hides the utility icons; keep a sensible fallback
        // anchor at the right edge if the popover was already open.
        let x = (right_x - right_btn).max(screen.min.x + pad);
        Rect::from_min_size(Pos2::new(x, gy), Vec2::splat(right_btn))
    }
}

fn np_tuner_button(screen: Rect) -> Rect {
    let h = screen.height();
    let controls_h = if h < 520.0 { 112.0_f32 } else { 124.0_f32 };
    let body_h = (h - controls_h).max(80.0);
    let controls = Rect::from_min_size(
        Pos2::new(screen.min.x, screen.min.y + body_h),
        Vec2::new(screen.width(), controls_h),
    );
    let w = controls.width();
    let pad = 22.0_f32;
    let icon_btn = 30.0_f32;
    let icon_gap = 6.0_f32;
    let volume_w = 122.0_f32;
    let show_icons = w >= 760.0;
    let show_volume = w >= 1080.0;
    let mut right_w = 0.0_f32;
    if show_icons {
        right_w += icon_btn * 2.0 + icon_gap;
    }
    if show_volume {
        if show_icons {
            right_w += 12.0;
        }
        right_w += volume_w;
    }
    let gx = controls.right() - pad - right_w;
    let row_cy = controls.top() + 68.0;
    let x = if show_icons {
        gx
    } else {
        (controls.right() - pad - icon_btn).max(controls.left() + pad)
    };
    Rect::from_min_size(
        Pos2::new(x, row_cy - icon_btn / 2.0),
        Vec2::splat(icon_btn),
    )
}

fn tuner_button_rect(app: &App, screen: Rect) -> Rect {
    if app.ui.np_alpha > 0.001 {
        np_tuner_button(screen)
    } else {
        player_bar_tuner_button(screen)
    }
}

fn tuner_panel_rect(screen: Rect, btn: Rect) -> Rect {
    let mut pw = (screen.width() - 16.0).min(300.0);
    if pw < 230.0 {
        pw = (screen.width() - 16.0).max(1.0);
    }
    let ph = 206.0_f32.min((screen.height() - 16.0).max(40.0));
    let mut x = btn.center().x - pw / 2.0;
    let mut y = btn.min.y - ph - 10.0;
    if y < screen.min.y + 8.0 {
        y = btn.max.y + 10.0;
    }
    if x + pw > screen.max.x - 8.0 {
        x = screen.max.x - pw - 8.0;
    }
    if x < screen.min.x + 8.0 {
        x = screen.min.x + 8.0;
    }
    if y + ph > screen.max.y - 8.0 {
        y = screen.max.y - ph - 8.0;
    }
    if y < screen.min.y + 8.0 {
        y = screen.min.y + 8.0;
    }
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(pw, ph))
}

fn pitch_algorithm_toggle(
    ui: &mut Ui,
    rect: Rect,
    selected: PitchAlgorithm,
    theme: &Theme,
) -> Option<PitchAlgorithm> {
    let mut picked = None;
    let painter = ui.painter();
    theme::fill_rrect(painter, rect, 10.0, theme::surface_alpha(theme, 0x1B));
    theme::stroke_rrect(
        painter,
        rect.shrink(0.5),
        10.0,
        1.0,
        theme::surface_alpha(theme, 0x12),
    );
    let inset = 3.0_f32;
    let seg_w = ((rect.width() - 2.0 * inset) / 2.0).max(1.0);
    let seg_h = (rect.height() - 2.0 * inset).max(1.0);
    let y = rect.min.y + inset;
    let options = [
        (
            PitchAlgorithm::Repitch,
            "Repitch",
            Rect::from_min_size(Pos2::new(rect.min.x + inset, y), Vec2::new(seg_w, seg_h)),
        ),
        (
            PitchAlgorithm::Complex,
            "Complex",
            Rect::from_min_size(Pos2::new(rect.min.x + rect.width() - inset - seg_w, y), Vec2::new(seg_w, seg_h)),
        ),
    ];
    for (algorithm, label, seg) in options {
        let id = ui.id().with(("aura_pitch_algorithm", algorithm.as_setting()));
        let resp = ui.interact(seg, id, Sense::click());
        let hovered = resp.hovered() || resp.is_pointer_button_down_on();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let hover_t = if selected == algorithm {
            0.0
        } else {
            theme::animate_hover(ui.ctx(), id, hovered)
        };
        let painter = ui.painter();
        if selected == algorithm {
            // The selected side always uses the accent colour, whichever side it is.
            theme::fill_rrect(painter, seg, 7.5, theme.accent);
        } else if hover_t > 0.01 {
            theme::fill_rrect(
                painter,
                seg,
                7.5,
                theme::surface_alpha(theme, (0x16 as f32 * hover_t).round() as u8),
            );
        }
        widgets::paint_text(
            ui,
            seg,
            i18n::t(label),
            widgets::font(13.0),
            if selected == algorithm { theme.accent_fg } else { theme.text_dim },
            Align2::CENTER_CENTER,
            true,
        );
        if resp.clicked() && selected != algorithm {
            picked = Some(algorithm);
        }
    }
    picked
}

fn tuner_popup(
    app: &mut App,
    ctx: &egui::Context,
    theme: &Theme,
    screen: Rect,
    panel: Rect,
    area_id: &str,
) -> bool {
    let mut closed = false;
    let mut pending_pitch: Option<i32> = None;
    let mut pending_algorithm: Option<PitchAlgorithm> = None;

    egui::Area::new(Id::new(area_id))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .movable(false)
        .show(ctx, |ui| {
            let pointer_in_panel = ctx
                .pointer_interact_pos()
                .map(|p| panel.contains(p))
                .unwrap_or(false);
            let bd = ui.allocate_rect(screen, Sense::click());
            if (bd.clicked() || bd.secondary_clicked()) && !pointer_in_panel {
                closed = true;
            }
            let _panel_resp = ui.allocate_rect(panel, Sense::click());
            theme::dialog_panel(ui.painter(), panel, 14.0, theme);

            let pad = 16.0_f32;
            let pw = panel.width();
            let pitch = app.pitch_semitones.clamp(-6, 6);
            let has_song = app.current_song.is_some();

            let title_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, panel.min.y + 14.0),
                Vec2::new((pw - 2.0 * pad).max(20.0), 22.0),
            );
            widgets::paint_text(
                ui,
                title_rect,
                i18n::t("Pitch"),
                overlay_bold(ctx, 16.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            widgets::paint_text(
                ui,
                Rect::from_min_size(
                    Pos2::new(panel.max.x - pad - 80.0, panel.min.y + 14.0),
                    Vec2::new(80.0, 22.0),
                ),
                "\u{2212}6…+6",
                widgets::font(11.0),
                theme.muted,
                Align2::RIGHT_CENTER,
                true,
            );
            let desc_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, panel.min.y + 40.0),
                Vec2::new((pw - 2.0 * pad).max(20.0), 40.0),
            );
            let desc_key = if app.pitch_algorithm == PitchAlgorithm::Complex {
                "Pitch changes without affecting speed. Resets on the next track."
            } else {
                "Speed and pitch change together. Resets on the next track."
            };
            let _ = paint_layout_text(
                ui,
                desc_rect,
                i18n::t(desc_key),
                widgets::font(12.0),
                theme.text_dim,
                Align::LEFT,
                2,
                false,
            );

            let ctrl_y = panel.min.y + 88.0;
            let ctrl_h = 40.0_f32;
            let btn_w = 46.0_f32;
            let gap = 8.0_f32;
            let value_w = (pw - 2.0 * pad - 2.0 * btn_w - 2.0 * gap).max(60.0);
            let down_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, ctrl_y),
                Vec2::new(btn_w, ctrl_h),
            );
            let value_x = panel.min.x + pad + btn_w + gap;
            let value_rect =
                Rect::from_min_size(Pos2::new(value_x, ctrl_y), Vec2::new(value_w, ctrl_h));
            let plus_x = value_x + value_w + gap;
            let plus_rect =
                Rect::from_min_size(Pos2::new(plus_x, ctrl_y), Vec2::new(btn_w, ctrl_h));

            if modal_button(
                ui,
                ui.id().with("aura_tuner_down"),
                down_rect,
                "\u{2212}",
                BtnStyle::Secondary,
                has_song && pitch > -6,
                20.0,
                theme,
            ) {
                pending_pitch = Some(pitch - 1);
            }
            let value_style = if has_song && pitch != 0 {
                BtnStyle::Active
            } else {
                BtnStyle::Secondary
            };
            if modal_button(
                ui,
                ui.id().with("aura_tuner_reset"),
                value_rect,
                &pitch_semitone_label(pitch),
                value_style,
                has_song,
                16.0,
                theme,
            ) {
                pending_pitch = Some(0);
            }
            if modal_button(
                ui,
                ui.id().with("aura_tuner_up"),
                plus_rect,
                "+",
                BtnStyle::Secondary,
                has_song && pitch < 6,
                20.0,
                theme,
            ) {
                pending_pitch = Some(pitch + 1);
            }

            let label_rect = Rect::from_min_size(
                Pos2::new(panel.min.x + pad, panel.min.y + 137.0),
                Vec2::new((pw - 2.0 * pad).max(20.0), 18.0),
            );
            widgets::paint_text(
                ui,
                label_rect,
                i18n::t("Pitching Algorithm"),
                widgets::font(12.0),
                theme.muted,
                Align2::CENTER_CENTER,
                true,
            );
            let toggle_w = (pw - 2.0 * pad).min(220.0).max(1.0);
            let toggle_rect = Rect::from_min_size(
                Pos2::new(panel.center().x - toggle_w / 2.0, panel.min.y + 158.0),
                Vec2::new(toggle_w, 34.0),
            );
            if let Some(algorithm) =
                pitch_algorithm_toggle(ui, toggle_rect, app.pitch_algorithm, theme)
            {
                pending_algorithm = Some(algorithm);
            }
        });

    if let Some(algorithm) = pending_algorithm {
        app.set_pitch_algorithm(algorithm);
    }
    if let Some(p) = pending_pitch {
        app.set_pitch(p);
    }
    closed
}

/// Draws the pitch tuner popover above the player bar while `app.ui.tuner_open`
/// is true. Clicking outside or pressing Escape closes it.
pub fn draw_tuner_overlay(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    if !app.ui.tuner_open {
        return;
    }
    let ctx = ui.ctx().clone();
    ensure_overlay_fonts(&ctx);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.ui.tuner_open = false;
        if matches!(app.ui.menu, Some(MenuTarget::Tuner)) {
            app.ui.menu = None;
        }
        return;
    }
    let theme = app.theme();
    let screen = rect;
    let btn = tuner_button_rect(app, screen);
    let panel = tuner_panel_rect(screen, btn);
    if tuner_popup(app, &ctx, &theme, screen, panel, "aura_tuner_overlay") {
        app.ui.tuner_open = false;
        if matches!(app.ui.menu, Some(MenuTarget::Tuner)) {
            app.ui.menu = None;
        }
    }
}

// ===========================================================================
// Self-updater modal
// ===========================================================================

pub fn draw_update_modal(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    if !app.ui.update_modal_open {
        return;
    }
    let Some(rel) = app.update_release.clone() else {
        app.ui.update_modal_open = false;
        return;
    };
    let ctx = ui.ctx().clone();
    ensure_overlay_fonts(&ctx);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !app.update_downloading {
        app.close_update_modal();
        return;
    }
    let theme = app.theme();
    let screen = rect;
    let panel = centered_rect(screen, 500.0, 278.0);
    let mut outside_clicked = false;
    egui::Area::new(Id::new("aura_update_modal"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .movable(false)
        .show(&ctx, |ui| {
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_black_alpha(140));
            let pointer_in_panel = ctx
                .pointer_interact_pos()
                .map(|p| panel.contains(p))
                .unwrap_or(false);
            let bd = ui.allocate_rect(screen, Sense::click());
            if (bd.clicked() || bd.secondary_clicked()) && !pointer_in_panel {
                outside_clicked = true;
            }
            let _panel_resp = ui.allocate_rect(panel, Sense::click());
            theme::dialog_panel(ui.painter(), panel, 16.0, &theme);

            let pad = 24.0_f32;
            let btn_h = 36.0_f32;
            let by = panel.max.y - pad - btn_h;
            let downloading = app.update_downloading;
            let err = app.update_error.clone();
            let progress = app.update_progress.clamp(0, 100);

            widgets::paint_text(
                ui,
                Rect::from_min_size(
                    Pos2::new(panel.min.x + pad, panel.min.y + pad),
                    Vec2::new((panel.width() - 2.0 * pad).max(40.0), 42.0),
                ),
                i18n::t("Update Available"),
                widgets::heading_font(34.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );

            let body_top = panel.min.y + pad + 52.0;
            let body_bottom = if downloading {
                by - 34.0
            } else {
                by - 18.0
            };
            let (body, body_col) = if !err.is_empty() {
                (i18n::tf("Update failed: {}", &[&err]), theme.text)
            } else if downloading {
                (
                    i18n::tf("Downloading update... {}%", &[&progress.to_string()]),
                    theme.text_dim,
                )
            } else {
                (
                    i18n::tf(
                        "A new version of Aurora is available: v{} (current: v{}). Download it now? Aurora will restart after installing.",
                        &[&rel.version, crate::model::APP_VERSION],
                    ),
                    theme.text_dim,
                )
            };
            if body_bottom > body_top {
                widgets::paint_text_wrapped(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(panel.min.x + pad, body_top),
                        Pos2::new(panel.max.x - pad, body_bottom),
                    ),
                    &body,
                    widgets::font(14.0),
                    body_col,
                    Align2::LEFT_TOP,
                );
            }

            if downloading {
                let bar = Rect::from_min_max(
                    Pos2::new(panel.min.x + pad, by - 18.0),
                    Pos2::new(panel.max.x - pad, by - 10.0),
                );
                theme::fill_rrect(
                    ui.painter(),
                    bar,
                    bar.height() / 2.0,
                    theme::surface_alpha(&theme, 0x1E),
                );
                let fill_w = bar.width() * (progress as f32 / 100.0).clamp(0.0, 1.0);
                if fill_w > 0.5 {
                    let fill = Rect::from_min_size(bar.min, Vec2::new(fill_w, bar.height()));
                    theme::fill_rrect(ui.painter(), fill, bar.height() / 2.0, theme.accent);
                }
                let bw = 190.0_f32.min((panel.width() - 2.0 * pad).max(40.0));
                let r = Rect::from_min_size(
                    Pos2::new(panel.max.x - pad - bw, by),
                    Vec2::new(bw, btn_h),
                );
                let label = i18n::tf("Downloading... {}%", &[&progress.to_string()]);
                let _ = modal_button(
                    ui,
                    Id::new("aura_update_downloading"),
                    r,
                    &label,
                    BtnStyle::Accent,
                    false,
                    13.0,
                    &theme,
                );
                return;
            }

            let mut action_label = "Download";
            let mut action_key = "aura_update_download";
            let mut action_w = 120.0_f32;
            let mut open_release = false;
            if !err.is_empty() {
                action_label = "Retry";
                action_key = "aura_update_retry";
            } else if rel.asset.is_none() {
                action_label = "Open Release Page";
                action_key = "aura_update_open";
                action_w = 170.0_f32;
                open_release = true;
            }
            let later_w = 92.0_f32;
            let gap = 10.0_f32;
            let action_x = panel.max.x - pad - action_w;
            let later_x = action_x - gap - later_w;
            if modal_button(
                ui,
                Id::new("aura_update_later"),
                Rect::from_min_size(Pos2::new(later_x, by), Vec2::new(later_w, btn_h)),
                "Later",
                BtnStyle::Flat,
                true,
                13.0,
                &theme,
            ) {
                app.close_update_modal();
            }
            let action_rect = Rect::from_min_size(
                Pos2::new(action_x, by),
                Vec2::new(action_w, btn_h),
            );
            if modal_button(
                ui,
                Id::new(action_key),
                action_rect,
                action_label,
                BtnStyle::Accent,
                true,
                13.0,
                &theme,
            ) {
                if open_release {
                    if !rel.page_url.trim().is_empty() {
                        crate::platform::open_external(&rel.page_url);
                    }
                    app.close_update_modal();
                } else {
                    app.start_update_download();
                }
            }
        });
    if outside_clicked && !app.update_downloading {
        app.close_update_modal();
    }
}

// ===========================================================================
// Public entry point: menus and modals
// ===========================================================================

/// Draws whichever context menu / modal is currently active in `app.ui.menu`.
/// Clicking outside or pressing Escape closes it.
pub fn draw_menus_and_modals(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) {
    let ctx = ui.ctx().clone();
    ensure_overlay_fonts(&ctx);
    let screen = rect;

    let Some(target) = app.ui.menu.clone() else {
        // Reset transient modal state once the menu is closed.
        temp_set(ui, Id::new("aura_plcreate_sig"), String::new());
        temp_set(ui, Id::new("aura_plrename_sig"), String::new());
        temp_set(ui, Id::new("aura_share_copied"), String::new());
        temp_set(ui, Id::new("aura_share_target_key"), String::new());
        return;
    };

    if !matches!(target, MenuTarget::CreatePlaylist(_)) {
        temp_set(ui, Id::new("aura_plcreate_sig"), String::new());
    }
    if !matches!(target, MenuTarget::RenamePlaylist(_, _)) {
        temp_set(ui, Id::new("aura_plrename_sig"), String::new());
    }
    if !matches!(
        target,
        MenuTarget::ShareTrack(_) | MenuTarget::ShareAlbum(_) | MenuTarget::ShareArtist(_)
    ) {
        temp_set(ui, Id::new("aura_share_copied"), String::new());
        temp_set(ui, Id::new("aura_share_target_key"), String::new());
    }

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.ui.menu = None;
        return;
    }

    if app.ui.tuner_open && !matches!(target, MenuTarget::Tuner) {
        // Opening any other menu dismisses the tuner popover, as in the Go app.
        app.ui.tuner_open = false;
    }

    let theme = app.theme();
    let pos = app.ui.menu_pos;

    match target {
        MenuTarget::Track(song) => {
            let rows = track_menu_rows(app, &song, &ctx);
            popup_menu(
                app,
                &ctx,
                &theme,
                screen,
                "aura_menu_track",
                pos,
                276.0,
                rows,
            );
        }
        MenuTarget::Album(album) => {
            let rows = album_menu_rows(app, &album);
            popup_menu(
                app,
                &ctx,
                &theme,
                screen,
                "aura_menu_album",
                pos,
                276.0,
                rows,
            );
        }
        MenuTarget::Artist(artist) => {
            let rows = artist_menu_rows(app, &artist);
            popup_menu(
                app,
                &ctx,
                &theme,
                screen,
                "aura_menu_artist",
                pos,
                276.0,
                rows,
            );
        }
        MenuTarget::ServerList => {
            server_menu_overlay(app, &ctx, &theme, screen, theme.accent);
        }
        MenuTarget::TrackInfo(song) => {
            track_info_modal(app, &ctx, &theme, screen, &song);
        }
        MenuTarget::ShareTrack(_) | MenuTarget::ShareAlbum(_) | MenuTarget::ShareArtist(_) => {
            share_modal(app, &ctx, &theme, screen, &target);
        }
        MenuTarget::AddToPlaylist(song) => {
            add_to_playlist_modal(app, &ctx, &theme, screen, &song);
        }
        MenuTarget::CreatePlaylist(song_id_opt) => {
            playlist_name_modal(app, &ctx, &theme, screen, None, song_id_opt);
        }
        MenuTarget::RenamePlaylist(id, current_name) => {
            playlist_name_modal(app, &ctx, &theme, screen, Some((id, current_name)), None);
        }
        MenuTarget::DeletePlaylist(id, name) => {
            delete_playlist_modal(app, &ctx, &theme, screen, &id, &name);
        }
        MenuTarget::Tuner => {
            // When the main app opens the tuner it sets both `tuner_open` and
            // `menu = Some(Tuner)`; `draw_tuner_overlay` owns the popup then,
            // so don't paint a second copy here.
            if app.ui.tuner_open {
                return;
            }
            let btn = tuner_button_rect(app, screen);
            let panel = tuner_panel_rect(screen, btn);
            let _ = pos;
            if tuner_popup(app, &ctx, &theme, screen, panel, "aura_menu_tuner") {
                app.ui.menu = None;
            }
        }
    }
}
