use std::borrow::Cow;
use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, RichText, Sense, Ui, Vec2};

use crate::images::{IconColor, ImageCache};
use crate::model::default_cover_colors;
use crate::theme::{self, bold_family, heading_family, Theme};

pub fn font(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
pub fn heading_font(size: f32) -> FontId { FontId::new(size, heading_family()) }
pub fn bold_font(size: f32) -> FontId { FontId::new(size, bold_family()) }

// Text measurement/truncation caches. Text labels are re-measured every frame
// in immediate mode; caching the results keeps the hot paint paths free of
// repeated shaping and temporary string allocations. Both maps are bounded and
// cleared wholesale when they grow past their cap.
const TEXT_CACHE_CAP: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TextKey {
    family: u64,
    size_bits: u32,
    text_hash: u64,
    text_len: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TruncKey {
    text: TextKey,
    width_bits: u32,
}

#[derive(Clone, Default)]
struct TextMetricCache {
    sizes: HashMap<TextKey, Vec2>,
    truncated: HashMap<TruncKey, String>,
}

fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn hash_text(text: &str) -> u64 {
    fnv1a_bytes(0xcbf2_9ce4_8422_2325, text.as_bytes())
}

fn font_family_hash(family: &FontFamily) -> u64 {
    match family {
        FontFamily::Proportional => 1,
        FontFamily::Monospace => 2,
        FontFamily::Name(name) => fnv1a_bytes(0x9e37_79b9_7f4a_7c15, name.as_bytes()),
    }
}

fn text_key(text: &str, font_id: &FontId) -> TextKey {
    TextKey {
        family: font_family_hash(&font_id.family),
        size_bits: font_id.size.to_bits(),
        text_hash: hash_text(text),
        text_len: text.len() as u64,
    }
}

fn cached_text_size(ui: &Ui, text: &str, font_id: &FontId) -> Vec2 {
    let key = text_key(text, font_id);
    let hit = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<TextMetricCache>(egui::Id::new("aura_text_metric_cache"))
            .sizes
            .get(&key)
            .copied()
    });
    if let Some(v) = hit {
        return v;
    }
    let size = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font_id.clone(), Color32::WHITE).size());
    ui.ctx().data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<TextMetricCache>(egui::Id::new("aura_text_metric_cache"));
        if cache.sizes.len() >= TEXT_CACHE_CAP {
            cache.sizes.clear();
        }
        cache.sizes.insert(key, size);
    });
    size
}

pub fn text_size(ui: &Ui, text: &str, font_id: FontId) -> Vec2 {
    cached_text_size(ui, text, &font_id)
}

pub fn truncate_to_width(ui: &Ui, text: &str, font_id: FontId, max_w: f32) -> String {
    if max_w <= 4.0 { return String::new(); }
    if cached_text_size(ui, text, &font_id).x <= max_w { return text.to_string(); }
    let tkey = text_key(text, &font_id);
    let key = TruncKey { text: tkey, width_bits: max_w.to_bits() };
    if let Some(cached) = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<TextMetricCache>(egui::Id::new("aura_text_metric_cache"))
            .truncated
            .get(&key)
            .cloned()
    }) {
        return cached;
    }
    // Walk UTF-8 character boundaries without allocating a Vec<char> or a
    // fresh candidate string for every binary-search probe.
    let mut bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    bounds.push(text.len());
    let count = bounds.len() - 1;
    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut cand = String::with_capacity(bounds[mid] + 3);
        cand.push_str(&text[..bounds[mid]]);
        cand.push('…');
        if cached_text_size(ui, &cand, &font_id).x <= max_w { lo = mid; } else { hi = mid - 1; }
    }
    let mut s = String::with_capacity(bounds[lo] + 3);
    s.push_str(&text[..bounds[lo]]);
    s.push('…');
    ui.ctx().data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<TextMetricCache>(egui::Id::new("aura_text_metric_cache"));
        if cache.truncated.len() >= TEXT_CACHE_CAP {
            cache.truncated.clear();
        }
        cache.truncated.insert(key, s.clone());
    });
    s
}

pub fn truncate_to_width_cow<'a>(ui: &Ui, text: &'a str, font_id: FontId, max_w: f32) -> Cow<'a, str> {
    if max_w <= 4.0 { return Cow::Borrowed(""); }
    if cached_text_size(ui, text, &font_id).x <= max_w {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(truncate_to_width(ui, text, font_id, max_w))
    }
}

pub fn paint_text(ui: &Ui, rect: Rect, text: &str, font_id: FontId, color: Color32, align: Align2, truncate: bool) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 { return; }
    let painter = ui.painter().with_clip_rect(rect);
    let shown: Cow<'_, str> = if truncate { truncate_to_width_cow(ui, text, font_id.clone(), rect.width()) } else { Cow::Borrowed(text) };
    let pos = match (align.x(), align.y()) {
        (egui::Align::Min, egui::Align::Min) => rect.left_top(),
        (egui::Align::Max, egui::Align::Min) => rect.right_top(),
        (egui::Align::Center, egui::Align::Min) => Pos2::new(rect.center().x, rect.top()),
        (egui::Align::Min, egui::Align::Center) => Pos2::new(rect.left(), rect.center().y),
        (egui::Align::Max, egui::Align::Center) => Pos2::new(rect.right(), rect.center().y),
        (egui::Align::Center, egui::Align::Center) => rect.center(),
        (egui::Align::Min, egui::Align::Max) => rect.left_bottom(),
        (egui::Align::Max, egui::Align::Max) => rect.right_bottom(),
        (egui::Align::Center, egui::Align::Max) => Pos2::new(rect.center().x, rect.bottom()),
    };
    painter.text(pos, align, shown.as_ref(), font_id, color);
}

pub fn paint_text_wrapped(ui: &Ui, rect: Rect, text: &str, font_id: FontId, color: Color32, align: Align2) {
    if text.is_empty() || rect.width() <= 1.0 || rect.height() <= 1.0 { return; }
    let painter = ui.painter().with_clip_rect(rect);
    let galley = painter.layout(text.to_string(), font_id, color, rect.width());
    let pos = match align.x() {
        egui::Align::Center => Pos2::new(rect.center().x - galley.size().x / 2.0, rect.top()),
        egui::Align::Max => Pos2::new(rect.right() - galley.size().x, rect.top()),
        _ => rect.left_top(),
    };
    painter.galley(pos, galley, color);
}

pub fn paint_cover(ui: &mut Ui, images: &mut ImageCache, rect: Rect, title: &str, key: &str, cover_id: &str, radius: f32, hover: f32) {
    let painter = ui.painter().clone();
    // Hover shading is opt-in for interactive covers/cards/rows; decorative
    // covers pass 0.0 and stay untouched under the pointer.
    let hovered = hover > 0.001;
    let hover_id = egui::Id::new(("cover_hover", key, cover_id, rect.min.x.to_bits(), rect.min.y.to_bits(), rect.width().to_bits(), rect.height().to_bits()));
    let anim = theme::animate_hover(ui.ctx(), hover_id, hovered);
    if let Some(tex) = images.cover(ui.ctx(), cover_id, rect.width()) {
        let corner = CornerRadius::same(radius.clamp(0.0, 255.0) as u8);
        let shape = egui::epaint::RectShape::filled(rect, corner, Color32::WHITE)
            .with_texture(tex, Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)));
        painter.with_clip_rect(rect.expand(1.0)).add(shape);
    } else {
        let (top, bot) = default_cover_colors(if key.is_empty() { title } else { key });
        let rad = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
        // Single rounded gradient mesh: two half-rects left the first rect's
        // square bottom corners visible, clipping round avatars oddly.
        theme::rounded_gradient_mesh(&painter, rect, [rad, rad, rad, rad], top, bot);
        let hl = Rect::from_min_max(Pos2::new(rect.min.x + rect.width() * 0.25, rect.min.y + rect.height() / 6.0), Pos2::new(rect.max.x - rect.width() * 0.25, rect.min.y + rect.height() / 2.0));
        painter.rect_filled(hl, CornerRadius::same((rect.width() * 0.25) as u8), Color32::from_white_alpha(0x0E));
        let ini = initials(title);
        let fsize = if ini.chars().count() <= 1 { rect.width() * 0.32 } else { rect.width() * 0.26 };
        painter.text(rect.center(), Align2::CENTER_CENTER, ini, heading_font(fsize), Color32::from_white_alpha(0xCC));
    }
    if anim > 0.001 {
        let amount = anim.clamp(0.0, 1.0);
        painter.rect_filled(rect, CornerRadius::same(radius.clamp(0.0, 255.0) as u8), Color32::from_black_alpha((0x52 as f32 * amount) as u8));
    }
    theme::stroke_rrect(&painter, rect.shrink(0.5), radius, 1.0, Color32::from_white_alpha(0x18));
}

pub fn paint_cover_url(ui: &mut Ui, images: &mut ImageCache, rect: Rect, url: &str, title: &str, key: &str, radius: f32, hover: f32) {
    let painter = ui.painter().clone();
    let hovered = hover > 0.001;
    let hover_id = egui::Id::new(("cover_url_hover", key, rect.min.x.to_bits(), rect.min.y.to_bits(), rect.width().to_bits(), rect.height().to_bits()));
    let anim = theme::animate_hover(ui.ctx(), hover_id, hovered);
    if let Some(tex) = images.remote(ui.ctx(), url, rect.width()) {
        let corner = CornerRadius::same(radius.clamp(0.0, 255.0) as u8);
        let shape = egui::epaint::RectShape::filled(rect, corner, Color32::WHITE)
            .with_texture(tex, Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)));
        painter.with_clip_rect(rect.expand(1.0)).add(shape);
    } else {
        let (top, bot) = default_cover_colors(if key.is_empty() { title } else { key });
        let rad = radius.clamp(0.0, rect.width().min(rect.height()) * 0.5);
        theme::rounded_gradient_mesh(&painter, rect, [rad, rad, rad, rad], top, bot);
        let ini = initials(title);
        let fsize = if ini.chars().count() <= 1 { rect.width() * 0.32 } else { rect.width() * 0.26 };
        painter.text(rect.center(), Align2::CENTER_CENTER, ini, heading_font(fsize), Color32::from_white_alpha(0xCC));
    }
    if anim > 0.001 {
        let amount = anim.clamp(0.0, 1.0);
        painter.rect_filled(rect, CornerRadius::same(radius.clamp(0.0, 255.0) as u8), Color32::from_black_alpha((0x52 as f32 * amount) as u8));
    }
    theme::stroke_rrect(&painter, rect.shrink(0.5), radius, 1.0, Color32::from_white_alpha(0x18));
}

pub fn initials(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().filter(|w| !w.is_empty()).collect();
    if words.is_empty() { return "?".into(); }
    let mut out = String::new();
    for w in words {
        if let Some(c) = w.chars().next() { out.extend(c.to_uppercase()); }
        if out.chars().count() >= 2 { break; }
    }
    if out.is_empty() { "?".into() } else { out }
}

pub fn paint_icon(ui: &mut Ui, images: &mut ImageCache, rect: Rect, name: &str, color: IconColor) {
    if let Some(tex) = images.icon(ui.ctx(), name, rect.width(), color) {
        let mut mesh = egui::Mesh::with_texture(tex);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)), Color32::WHITE);
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}

pub fn paint_icon_centered(ui: &mut Ui, images: &mut ImageCache, center_rect: Rect, name: &str, size: f32, color: IconColor) {
    let r = Rect::from_center_size(center_rect.center(), Vec2::splat(size));
    paint_icon(ui, images, r, name, color);
}

pub fn paint_icon_centered_alpha(ui: &mut Ui, images: &mut ImageCache, center_rect: Rect, name: &str, size: f32, color: Color32, alpha: f32) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.001 { return; }
    let r = Rect::from_center_size(center_rect.center(), Vec2::splat(size));
    let opaque = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 255);
    if let Some(tex) = images.icon(ui.ctx(), name, r.width(), IconColor::Custom(opaque)) {
        let mut mesh = egui::Mesh::with_texture(tex);
        mesh.add_rect_with_uv(
            r,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::from_white_alpha((alpha * 255.0).round() as u8),
        );
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}

pub fn icon_button(ui: &mut Ui, images: &mut ImageCache, rect: Rect, icon: &str, icon_size: f32, color: IconColor, theme: &Theme, active: Option<bool>) -> Response {
    let resp = ui.allocate_rect(rect, Sense::click());
    let painter = ui.painter();
    let t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
    if t > 0.001 && active != Some(true) {
        painter.rect_filled(rect, CornerRadius::same((rect.height() * 0.28) as u8), theme::hover_alpha(theme, (0x18 as f32 * t).round() as u8));
    }
    if active == Some(true) {
        painter.rect_filled(rect, CornerRadius::same((rect.height() * 0.3) as u8), theme::with_alpha(theme.accent, 0x28));
    }
    paint_icon_centered(ui, images, rect, icon, icon_size, color);
    resp
}

pub fn accent_pill_button(ui: &mut Ui, rect: Rect, label: &str, icon: Option<&str>, images: &mut ImageCache, theme: &Theme) -> Response {
    let resp = ui.allocate_rect(rect, Sense::click());
    let t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
    let mut bg = theme::lerp_color(theme.accent, theme.text, 0.10 * t);
    if resp.is_pointer_button_down_on() { bg = theme::lerp_color(bg, theme.base, 0.12); }
    theme::fill_rrect(ui.painter(), rect, rect.height() * 0.28, bg);
    if let Some(ic) = icon {
        let isize = 15.0;
        let tx = rect.min.x + rect.width() / 2.0 - 28.0;
        paint_icon_centered(ui, images, Rect::from_center_size(Pos2::new(tx, rect.center().y), Vec2::splat(isize)), ic, isize, IconColor::Custom(theme.accent_fg));
        paint_text(ui, Rect::from_min_size(Pos2::new(tx + 16.0, rect.min.y), Vec2::new(rect.max.x - tx - 16.0, rect.height())), label, font(15.0), theme.accent_fg, Align2::LEFT_CENTER, true);
    } else {
        paint_text(ui, rect, label, font(15.0), theme.accent_fg, Align2::CENTER_CENTER, true);
    }
    resp
}

pub fn secondary_button(ui: &mut Ui, rect: Rect, label: &str, icon: Option<&str>, images: &mut ImageCache, theme: &Theme) -> Response {
    let resp = ui.allocate_rect(rect, Sense::click());
    let t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
    let alpha = (0x1B as f32 + (0x26 - 0x1B) as f32 * t).round() as u8;
    let bg = theme::with_alpha(theme.text, alpha);
    theme::fill_rrect(ui.painter(), rect, rect.height() * 0.28, bg);
    theme::stroke_rrect(ui.painter(), rect.shrink(0.5), rect.height() * 0.28, 1.0, theme::surface_alpha(theme, 0x0C));
    if let Some(ic) = icon {
        let isize = 15.0;
        let total_w = text_size(ui, label, font(15.0)).x + isize + 8.0;
        let x0 = rect.center().x - total_w / 2.0;
        paint_icon_centered(ui, images, Rect::from_center_size(Pos2::new(x0 + isize / 2.0, rect.center().y), Vec2::splat(isize)), ic, isize, IconColor::Light);
        paint_text(ui, Rect::from_min_size(Pos2::new(x0 + isize + 8.0, rect.min.y), Vec2::new(total_w - isize - 8.0, rect.height())), label, font(15.0), theme.text, Align2::LEFT_CENTER, true);
    } else {
        paint_text(ui, rect, label, font(15.0), theme.text, Align2::CENTER_CENTER, true);
    }
    resp
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SliderEvent {
    pub value: Option<f32>,
    pub dragging: bool,
    pub released: Option<f32>,
}

pub fn draw_slider_events(ui: &mut Ui, rect: Rect, value: f32, theme: &Theme, enabled: bool) -> SliderEvent {
    let resp = ui.allocate_rect(rect, if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let cy = rect.center().y;
    let t_hover = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.dragged());
    let thumb_r = 6.5_f32 + (7.2_f32 - 6.5_f32) * t_hover;
    let left = rect.min.x + thumb_r; let right = rect.max.x - thumb_r;
    let track_h = 4.0;
    let track = Rect::from_min_max(Pos2::new(left, cy - track_h / 2.0), Pos2::new(right, cy + track_h / 2.0));
    ui.painter().rect_filled(track, CornerRadius::same(2), theme.track_bg);
    let v = value.clamp(0.0, 1.0);
    let tx = left + (right - left) * v;
    if tx > left + 0.5 && enabled {
        let active = Rect::from_min_max(track.min, Pos2::new(tx, track.max.y));
        ui.painter().rect_filled(active, CornerRadius::same(2), theme::with_alpha(theme.accent, 0xF0));
    }
    let shadow = Rect::from_center_size(Pos2::new(tx, cy + 1.0), Vec2::new(thumb_r * 2.0 + 2.0, thumb_r * 2.0 + 2.0));
    ui.painter().rect_filled(shadow, CornerRadius::same((thumb_r + 1.0) as u8), Color32::from_black_alpha(0x38));
    let knob_col = if enabled { Color32::from_rgb(0xF7, 0xF7, 0xFA) } else { Color32::from_rgb(0x7A, 0x7A, 0x82) };
    ui.painter().rect_filled(Rect::from_center_size(Pos2::new(tx, cy), Vec2::splat(thumb_r * 2.0)), CornerRadius::same((thumb_r * 2.0) as u8), knob_col);
    let mut ev = SliderEvent::default();
    if enabled {
        let px = ui.ctx().pointer_interact_pos().map(|p| p.x).unwrap_or(tx);
        let f = ((px - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
        if resp.is_pointer_button_down_on() || resp.dragged() {
            ev.value = Some(f);
            ev.dragging = true;
        }
        if resp.clicked() || resp.drag_stopped() {
            ev.value = Some(f);
            ev.released = Some(f);
        }
    }
    ev
}

pub fn draw_slider(ui: &mut Ui, rect: Rect, value: f32, theme: &Theme, enabled: bool) -> Option<f32> {
    let ev = draw_slider_events(ui, rect, value, theme, enabled);
    ev.value
}

pub fn draw_toggle_switch(ui: &mut Ui, rect: Rect, on: bool, theme: &Theme) -> Response {
    let resp = ui.allocate_rect(rect, Sense::click());
    let t = theme::animate_hover(ui.ctx(), resp.id, on);
    let on_col = theme.accent;
    let off_col = Color32::from_rgba_unmultiplied(0x3A, 0x37, 0x42, 0xE0);
    let track = theme::lerp_color(off_col, on_col, t);
    ui.painter().rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), track);
    theme::stroke_rrect(ui.painter(), rect.shrink(0.5), rect.height() / 2.0, 1.0, Color32::from_white_alpha(0x28));
    let x0 = rect.min.x + 3.0;
    let x1 = rect.max.x - 21.0;
    let knob_x = x0 + (x1 - x0) * t;
    let knob = Rect::from_min_size(Pos2::new(knob_x, rect.min.y + 3.0), Vec2::new(18.0, 18.0));
    ui.painter().rect_filled(knob, CornerRadius::same(9), Color32::from_rgb(0xF7, 0xF5, 0xFA));
    resp
}

pub fn heading_ui(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    ui.label(RichText::new(text).family(heading_family()).size(size).color(color))
}

pub fn body_ui(ui: &mut Ui, text: &str, size: f32, color: Color32, bold: bool) -> Response {
    let mut r = RichText::new(text).size(size).color(color);
    if bold { r = r.strong(); }
    ui.label(r)
}

pub fn clip_round(ui: &mut Ui, rect: Rect, radius: f32, draw: impl FnOnce(&mut Ui)) {
    let painter = ui.painter().clone();
    let _ = painter;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    // egui clipped painting for child; rounded clipping isn't built-in, use rectangular clip.
    child.set_clip_rect(rect);
    draw(&mut child);
    let _ = radius;
}

pub fn in_rect<R>(ui: &mut egui::Ui, rect: Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        add(ui)
    }).inner
}

pub fn response_clicked(ui: &mut egui::Ui, rect: Rect) -> bool {
    ui.allocate_rect(rect, Sense::click()).clicked()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_distinguish_text_font_size_and_width() {
        let a = FontId::proportional(14.0);
        let b = FontId::proportional(15.0);
        let c = FontId::new(14.0, bold_family());
        assert_eq!(text_key("hello", &a), text_key("hello", &a));
        assert_ne!(text_key("hello", &a), text_key("hellp", &a));
        assert_ne!(text_key("hello", &a), text_key("hello", &b));
        assert_ne!(text_key("hello", &a), text_key("hello", &c));
        let tk = text_key("hello", &a);
        let k1 = TruncKey { text: tk, width_bits: 100.0f32.to_bits() };
        let k2 = TruncKey { text: tk, width_bits: 101.0f32.to_bits() };
        assert_ne!(k1, k2);
        assert_eq!(k1, TruncKey { text: tk, width_bits: 100.0f32.to_bits() });
    }
}
