use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Painter, Pos2, Rect, Stroke, Vec2, Mesh};
use std::sync::Arc;

use crate::model::Config;

pub const SIDEBAR_W: f32 = 258.0;
pub const PLAYER_H: f32 = 108.0;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub accent_r: f32,
    pub accent_g: f32,
    pub accent_b: f32,
    pub base: Color32,
    pub base_deep: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub glass_top: Color32,
    pub glass_bot: Color32,
    pub glass_hi: Color32,
    pub glass_edge: Color32,
    pub glass_base: Color32,
    pub track_bg: Color32,
}

/// Display/heading family. English uses Vavin; Russian localization uses
/// EB Garamond, which has proper Cyrillic glyphs, everywhere Vavin is used.
pub fn heading_family() -> FontFamily {
    if crate::i18n::lang() == "ru" {
        FontFamily::Name(Arc::from("heading_ru"))
    } else {
        FontFamily::Name(Arc::from("heading"))
    }
}
pub fn bold_family() -> FontFamily { FontFamily::Name(Arc::from("bold")) }


/// Identity key for the current egui font atlas. Cached galleys embed glyph
/// UVs from the atlas, so they must be rebuilt whenever egui recreates fonts
/// (theme/coverage change, added font, DPI change, atlas growth/full reset).
/// We hold a clone of the atlas Arc in context data so a newly allocated atlas
/// can never reuse the same address and be mistaken for the old one.
pub fn font_cache_key(ctx: &egui::Context) -> u64 {
    use std::any::Any;
    use std::sync::Arc;
    let atlas = ctx.fonts(|f| f.texture_atlas());
    let ptr = Arc::as_ptr(&atlas) as usize;
    let retained: Arc<dyn Any + Send + Sync> = atlas;
    let id = egui::Id::new("aura_font_atlas_epoch");
    ctx.data_mut(|d| {
        if let Some((old_ptr, epoch, keep)) =
            d.get_temp::<(usize, u64, Arc<dyn Any + Send + Sync>)>(id)
        {
            if old_ptr == ptr {
                return epoch;
            }
            let next = epoch.wrapping_add(1);
            d.insert_temp(id, (ptr, next, retained));
            next
        } else {
            d.insert_temp(id, (ptr, 1u64, retained));
            1
        }
    })
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(vavin_reg) = crate::assets::asset_bytes("fonts/VavinCondensed-Regular-Latin.ttf") {
        fonts.font_data.insert("vavin_reg".into(), Arc::new(FontData::from_static(vavin_reg)));
    }
    if let Some(go_reg) = crate::assets::asset_bytes("fonts/Go-Regular.ttf") {
        fonts.font_data.insert("go_reg".into(), Arc::new(FontData::from_static(go_reg)));
    }
    if let Some(go_bold) = crate::assets::asset_bytes("fonts/Go-Bold.ttf") {
        fonts.font_data.insert("go_bold".into(), Arc::new(FontData::from_static(go_bold)));
    }
    let heading_en = FontFamily::Name(Arc::from("heading"));
    let heading_ru = FontFamily::Name(Arc::from("heading_ru"));
    let eb_garamond = if let Some(bytes) = crate::assets::asset_bytes("fonts/EBGaramond.ttf") {
        fonts
            .font_data
            .insert("eb_garamond".into(), Arc::new(FontData::from_static(bytes)));
        true
    } else {
        false
    };
    fonts.families.insert(heading_en.clone(), vec!["vavin_reg".into(), "go_reg".into()]);
    let mut ru_chain = Vec::new();
    if eb_garamond {
        ru_chain.push("eb_garamond".into());
    }
    ru_chain.extend(["vavin_reg".into(), "go_reg".into()]);
    fonts.families.insert(heading_ru.clone(), ru_chain);
    fonts.families.insert(bold_family(), vec!["go_bold".into(), "go_reg".into()]);
    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        list.clear();
        list.push("go_reg".into());
        list.push("go_bold".into());
    }
    if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
        list.push("go_reg".into());
    }
    if let Some(cjk) = crate::assets::asset_bytes("fonts/SourceHanSansJP-Regular.otf") {
        fonts.font_data.insert("cjk".into(), Arc::new(FontData::from_static(cjk)));
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) { list.push("cjk".into()); }
        if let Some(list) = fonts.families.get_mut(&heading_en) { list.push("cjk".into()); }
        if let Some(list) = fonts.families.get_mut(&heading_ru) { list.push("cjk".into()); }
    }
    if let Some(cjk_bold) = crate::assets::asset_bytes("fonts/SourceHanSansJP-Bold.otf") {
        fonts.font_data.insert("cjk_bold".into(), Arc::new(FontData::from_static(cjk_bold)));
        if let Some(list) = fonts.families.get_mut(&bold_family()) { list.push("cjk_bold".into()); }
    } else if let Some(list) = fonts.families.get_mut(&bold_family()) {
        list.push("cjk".into());
    }
    ctx.set_fonts(fonts);
}

pub fn heading(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text).family(heading_family()).size(size).color(color)
}

pub fn resolve_light(mode: &str) -> bool {
    match mode.to_lowercase().trim() {
        "light" => true,
        "dark" => false,
        "system" => {
            let v = std::env::var("AURA_LIGHT").unwrap_or_default().to_lowercase();
            if v == "1" || v == "true" || v == "yes" { true } else {
                let gtk = std::env::var("GTK_THEME").unwrap_or_default().to_lowercase();
                gtk.contains("light") || gtk.contains("adwaita")
            }
        }
        _ => false,
    }
}

pub fn parse_accent(hex: &str) -> (f32, f32, f32) {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 { return (1.0, 0.18, 0.33); }
    let p = |i: usize| u8::from_str_radix(&s[i..i+2], 16).unwrap_or(128) as f32 / 255.0;
    (p(0), p(2), p(4))
}

fn white_alpha(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
}

pub fn surface_alpha(t: &Theme, alpha: u8) -> Color32 {
    if t.dark { white_alpha(alpha) } else { Color32::from_rgba_unmultiplied(0,0,0,alpha) }
}

pub fn hover_alpha(t: &Theme, alpha: u8) -> Color32 {
    if t.dark { white_alpha(alpha) } else { Color32::from_rgba_unmultiplied(0,0,0, alpha.saturating_mul(2).saturating_add(8)) }
}

pub fn accent_alpha(theme: &Theme, alpha: u8) -> Color32 { with_alpha(theme.accent, alpha) }

/// Smooth hover progress (0..1) with Go's 0.18s cubic-out feel.
pub fn animate_hover(ctx: &egui::Context, id: egui::Id, hovered: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, hovered, 0.18, egui::emath::easing::cubic_out)
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

pub fn fade_color(c: Color32, t: f32) -> Color32 {
    let a = (c.a() as f32 * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(),b.r()), l(a.g(),b.g()), l(a.b(),b.b()), l(a.a(),b.a()))
}

impl Theme {
    pub fn from_config(cfg: &Config) -> Self {
        let dark = !resolve_light(&cfg.appearance);
        let (ar, ag, ab) = parse_accent(if cfg.accent.is_empty() { "#FF2E54" } else { &cfg.accent });
        let accent = Color32::from_rgb((ar*255.0).clamp(0.0,255.0) as u8, (ag*255.0).clamp(0.0,255.0) as u8, (ab*255.0).clamp(0.0,255.0) as u8);
        let lum = 0.2126*ar + 0.7152*ag + 0.0722*ab;
        let accent_fg = if lum > 0.58 { Color32::from_rgb(0x1A,0x15,0x18) } else { Color32::from_rgb(0xF2,0xF2,0xF4) };
        if dark {
            Self { dark, accent, accent_fg, accent_r: ar, accent_g: ag, accent_b: ab,
                base: Color32::from_rgb(0x12,0x12,0x12), base_deep: Color32::BLACK,
                text: Color32::from_rgb(0xF2,0xF2,0xF4), text_dim: Color32::from_rgb(0xA9,0xA9,0xB2),
                muted: Color32::from_rgb(0x7C,0x7C,0x84), faint: Color32::from_rgb(0x56,0x56,0x5D),
                glass_top: Color32::from_rgba_unmultiplied(0x2B,0x2B,0x2E,0xF2), glass_bot: Color32::from_rgba_unmultiplied(0x1F,0x1F,0x22,0xF6),
                glass_hi: white_alpha(0x22), glass_edge: white_alpha(0x14),
                glass_base: Color32::from_rgba_unmultiplied(0x15,0x14,0x1A,0xEE), track_bg: white_alpha(0x30) }
        } else {
            Self { dark, accent, accent_fg, accent_r: ar, accent_g: ag, accent_b: ab,
                base: Color32::from_rgb(0xF5,0xF5,0xF7), base_deep: Color32::from_rgb(0xE5,0xE5,0xEA),
                text: Color32::from_rgb(0x1C,0x1C,0x1E), text_dim: Color32::from_rgb(0x3A,0x3A,0x3C),
                muted: Color32::from_rgb(0x63,0x63,0x66), faint: Color32::from_rgb(0x8E,0x8E,0x93),
                glass_top: Color32::from_rgba_unmultiplied(0xFF,0xFF,0xFF,0xF5), glass_bot: Color32::from_rgba_unmultiplied(0xEC,0xEC,0xF0,0xF8),
                glass_hi: Color32::from_rgba_unmultiplied(0,0,0,0x1C), glass_edge: Color32::from_rgba_unmultiplied(0,0,0,0x10),
                glass_base: Color32::from_rgba_unmultiplied(0xFF,0xFF,0xFF,0xEE), track_bg: Color32::from_rgba_unmultiplied(0,0,0,0x22) }
        }
    }
    pub fn accent_alpha(&self, a: u8) -> Color32 { with_alpha(self.accent, a) }
    pub fn accent_alpha_theme(&self, a: u8) -> Color32 { with_alpha(self.accent, a) }
    pub fn dark_theme(&self) -> Theme {
        let accent = self.accent;
        let accent_r = accent.r() as f32 / 255.0;
        let accent_g = accent.g() as f32 / 255.0;
        let accent_b = accent.b() as f32 / 255.0;
        let lum = 0.2126 * accent_r + 0.7152 * accent_g + 0.0722 * accent_b;
        let accent_fg = if lum > 0.58 {
            Color32::from_rgb(0x1A, 0x15, 0x18)
        } else {
            Color32::from_rgb(0xF2, 0xF2, 0xF4)
        };
        Theme {
            dark: true,
            accent,
            accent_fg,
            accent_r,
            accent_g,
            accent_b,
            base: Color32::from_rgb(0x12, 0x12, 0x12),
            base_deep: Color32::BLACK,
            text: Color32::from_rgb(0xF2, 0xF2, 0xF4),
            text_dim: Color32::from_rgb(0xA9, 0xA9, 0xB2),
            muted: Color32::from_rgb(0x7C, 0x7C, 0x84),
            faint: Color32::from_rgb(0x56, 0x56, 0x5D),
            glass_top: Color32::from_rgba_unmultiplied(0x2B, 0x2B, 0x2E, 0xF2),
            glass_bot: Color32::from_rgba_unmultiplied(0x1F, 0x1F, 0x22, 0xF6),
            glass_hi: white_alpha(0x22),
            glass_edge: white_alpha(0x14),
            glass_base: Color32::from_rgba_unmultiplied(0x15, 0x14, 0x1A, 0xEE),
            track_bg: white_alpha(0x30),
        }
    }
}

pub fn apply_style(ctx: &egui::Context, theme: &Theme) {
    let mut visuals = if theme.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.panel_fill = theme.base;
    visuals.window_fill = theme.base;
    visuals.faint_bg_color = if theme.dark { Color32::from_rgb(0x1A,0x1A,0x1D) } else { Color32::from_rgb(0xEC,0xEC,0xF0) };
    visuals.extreme_bg_color = if theme.dark { Color32::from_rgb(0x10,0x0F,0x14) } else { Color32::WHITE };
    visuals.override_text_color = Some(theme.text);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme.glass_edge);
    visuals.widgets.inactive.bg_fill = with_alpha(theme.text, 0x12);
    visuals.widgets.hovered.bg_fill = with_alpha(theme.text, 0x1E);
    visuals.widgets.active.bg_fill = with_alpha(theme.text, 0x28);
    visuals.selection.bg_fill = with_alpha(theme.accent, 0x66);
    visuals.selection.stroke = Stroke::new(1.0, theme.accent);
    // Match egui's mode-specific coverage curves: dark mode uses the sharper
    // 2c-c^2 curve so white-on-dark glyph edges do not look mushy.
    visuals.text_alpha_from_coverage = if theme.dark {
        egui::epaint::AlphaFromCoverage::TwoCoverageMinusCoverageSq
    } else {
        egui::epaint::AlphaFromCoverage::Linear
    };
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, theme.glass_edge);
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(8.0, 5.0);
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    style.animation_time = 0.18;
    ctx.set_style(style);
    // Double the default mouse-wheel scroll step (egui default is 40 px/line).
    ctx.options_mut(|o| o.input_options.line_scroll_speed = 80.0);
    // Snap text origins to physical pixels; unsnapped fractional origins are
    // resampled by the font atlas and make small glyphs look blurry.
    ctx.tessellation_options_mut(|o| o.round_text_to_pixels = true);
}

pub fn fill_rect(painter: &Painter, r: Rect, color: Color32) {
    painter.rect_filled(r, 0.0, color);
}

pub fn fill_rrect(painter: &Painter, r: Rect, radius: f32, color: Color32) {
    painter.rect_filled(r, CornerRadius::same(radius.clamp(0.0, 255.0) as u8), color);
}

pub fn stroke_rrect(painter: &Painter, r: Rect, radius: f32, width: f32, color: Color32) {
    painter.rect_stroke(r, CornerRadius::same(radius.clamp(0.0, 255.0) as u8), Stroke::new(width, color), egui::StrokeKind::Inside);
}

fn arc_points(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, segs: usize) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let a = a0 + (a1 - a0) * t;
        pts.push(Pos2::new(cx + r * a.cos(), cy + r * a.sin()));
    }
    pts
}

/// Build a smooth rounded rectangle filled with a vertical color gradient
/// using a vertex-colored triangle fan (no banding or stepped corners).
fn rounded_perimeter(r: Rect, radii: [f32; 4], segs: usize) -> Vec<Pos2> {
    let max_r = r.width().min(r.height()) * 0.5;
    let tl = radii[0].clamp(0.0, max_r);
    let tr = radii[1].clamp(0.0, max_r);
    let br = radii[2].clamp(0.0, max_r);
    let bl = radii[3].clamp(0.0, max_r);
    let pi = std::f32::consts::PI;
    let arc = |cx: f32, cy: f32, rad: f32, a0: f32, a1: f32| -> Vec<Pos2> {
        (0..=segs).map(|i| {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            Pos2::new(cx + rad * a.cos(), cy + rad * a.sin())
        }).collect()
    };
    let mut out = Vec::with_capacity(4 * (segs + 1));
    out.extend(arc(r.min.x + tl, r.min.y + tl, tl, pi, 1.5 * pi)); // TL
    out.extend(arc(r.max.x - tr, r.min.y + tr, tr, 1.5 * pi, 2.0 * pi)); // TR
    out.extend(arc(r.max.x - br, r.max.y - br, br, 0.0, 0.5 * pi)); // BR
    out.extend(arc(r.min.x + bl, r.max.y - bl, bl, 0.5 * pi, pi)); // BL
    out
}

/// Build a smooth, anti-aliased rounded rectangle filled with a vertical
/// color gradient using vertex-colored triangle fans.
pub fn rounded_gradient_shape(
    r: Rect,
    radii: [f32; 4],
    top: Color32,
    bottom: Color32,
) -> Option<egui::Shape> {
    if r.width() <= 0.0 || r.height() <= 0.0 { return None; }
    let color_at = |y: f32, alpha_mul: f32| -> Color32 {
        let t = ((y - r.min.y) / r.height()).clamp(0.0, 1.0);
        let c = lerp_color(top, bottom, t);
        let a = (c.a() as f32 * alpha_mul).round() as u8;
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    };
    let segs = 10usize;
    // Inner (opaque) rounded rect inset by half a pixel, plus an outer
    // transparent ring to the exact target outline for smooth AA edges.
    let inner_r = r.shrink(0.5);
    if inner_r.width() <= 0.0 || inner_r.height() <= 0.0 { return None; }
    let inner_radii = [
        (radii[0] - 0.5).max(0.0),
        (radii[1] - 0.5).max(0.0),
        (radii[2] - 0.5).max(0.0),
        (radii[3] - 0.5).max(0.0),
    ];
    let inner_pts = rounded_perimeter(inner_r, inner_radii, segs);
    let outer_pts = rounded_perimeter(r, radii, segs);
    if inner_pts.len() != outer_pts.len() { return None; }
    let mut mesh = Mesh::default();
    let mid = r.center();
    // 0: center
    mesh.vertices.push(egui::epaint::Vertex { pos: mid, uv: egui::epaint::WHITE_UV, color: color_at(mid.y, 1.0) });
    // 1..=n: inner perimeter
    for p in &inner_pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: egui::epaint::WHITE_UV, color: color_at(p.y, 1.0) });
    }
    // n+1..: outer perimeter (transparent)
    let base_outer = 1 + inner_pts.len() as u32;
    for p in &outer_pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: egui::epaint::WHITE_UV, color: color_at(p.y, 0.0) });
    }
    let n = inner_pts.len() as u32;
    for i in 0..n {
        let a = 1 + i;
        let b = 1 + ((i + 1) % n);
        // Core fan triangle.
        mesh.indices.push(0); mesh.indices.push(a); mesh.indices.push(b);
        // Feather ring quad.
        let oa = base_outer + i;
        let ob = base_outer + ((i + 1) % n);
        mesh.indices.push(a); mesh.indices.push(oa); mesh.indices.push(ob);
        mesh.indices.push(a); mesh.indices.push(ob); mesh.indices.push(b);
    }
    Some(egui::Shape::mesh(mesh))
}

pub fn rounded_gradient_mesh(
    painter: &Painter,
    r: Rect,
    radii: [f32; 4],
    top: Color32,
    bottom: Color32,
) {
    if let Some(shape) = rounded_gradient_shape(r, radii, top, bottom) {
        painter.add(shape);
    }
}

pub fn gradient_rrect(painter: &Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let rad = radius.max(0.0);
    rounded_gradient_mesh(painter, r, [rad, rad, rad, rad], top, bottom);
}

pub fn shadow_rrect(painter: &Painter, r: Rect, radius: f32, spread: f32, alpha: u8) {
    if spread <= 0.0 || alpha == 0 { return; }
    // Match Go's three-pass soft shadow.
    for i in (1..=3).rev() {
        let off = spread * i as f32 / 3.0;
        let rr = Rect::from_min_max(
            Pos2::new(r.min.x - off, r.min.y - off + 2.0),
            Pos2::new(r.max.x + off, r.max.y + off + 2.0),
        );
        let a = ((alpha as u16) / ((i * 2) as u16)) as u8;
        painter.rect_filled(rr, CornerRadius::same((radius + off).clamp(0.0, 255.0) as u8), Color32::from_black_alpha(a));
    }
}

/// Subtle neutral translucent card surface matching the quick-pick cards.
/// No colour tint and no extra gradient: the Aurora background shows through.
pub fn card_fill(theme: &Theme, hover: f32) -> Color32 {
    let alpha = (0x12 as f32 + (0x1E - 0x12) as f32 * hover.clamp(0.0, 1.0)).round() as u8;
    hover_alpha(theme, alpha)
}

/// Content-card glass panel (soft translucent surface). Dialogs and popup
/// menus use `dialog_panel_shapes` instead so their text stays readable over
/// arbitrary content underneath.
pub fn glass_panel_shapes(r: Rect, radius: f32, theme: &Theme) -> Vec<egui::Shape> {
    if r.width() <= 0.0 || r.height() <= 0.0 { return Vec::new(); }
    vec![egui::Shape::rect_filled(
        r,
        CornerRadius::same(radius.clamp(0.0, 255.0) as u8),
        card_fill(theme, 0.0),
    )]
}

/// Build all shapes for a Go-style liquid glass dialog/popup panel (shadow,
/// base, smooth gradient, rounded top sheen and inner/outer strokes).
pub fn dialog_panel_shapes(r: Rect, radius: f32, theme: &Theme) -> Vec<egui::Shape> {
    if r.width() <= 0.0 || r.height() <= 0.0 { return Vec::new(); }
    let mut shapes: Vec<egui::Shape> = Vec::new();
    // 3-pass soft shadow.
    let spread = 7.0_f32;
    for i in (1..=3).rev() {
        let off = spread * i as f32 / 3.0;
        let rr = Rect::from_min_max(
            Pos2::new(r.min.x - off, r.min.y - off + 2.0),
            Pos2::new(r.max.x + off, r.max.y + off + 2.0),
        );
        let a = (110u16 / (i * 2) as u16) as u8;
        shapes.push(egui::Shape::rect_filled(rr, CornerRadius::same((radius + off).clamp(0.0, 255.0) as u8), Color32::from_black_alpha(a)));
    }
    shapes.push(egui::Shape::rect_filled(r, CornerRadius::same(radius.clamp(0.0, 255.0) as u8), theme.glass_base));
    if let Some(shape) = rounded_gradient_shape(r, [radius, radius, radius, radius], theme.glass_top, theme.glass_bot) {
        shapes.push(shape);
    }
    let sheen_h = (r.height() / 3.0).max(2.0).min(r.height());
    let sheen = Rect::from_min_max(
        Pos2::new(r.min.x + 1.0, r.min.y + 1.0),
        Pos2::new(r.max.x - 1.0, r.min.y + sheen_h),
    );
    let rad = (radius - 1.0).max(0.0);
    if let Some(shape) = rounded_gradient_shape(sheen, [rad, rad, 0.0, 0.0], Color32::from_white_alpha(0x14), Color32::from_white_alpha(0)) {
        shapes.push(shape);
    }
    let cr_outer = CornerRadius::same((radius - 0.5).clamp(0.0, 255.0) as u8);
    let cr_inner = CornerRadius::same((radius - 1.5).max(0.0).clamp(0.0, 255.0) as u8);
    shapes.push(egui::Shape::rect_stroke(r.shrink(0.5), cr_outer, Stroke::new(1.0, theme.glass_hi), egui::StrokeKind::Inside));
    shapes.push(egui::Shape::rect_stroke(r.shrink(1.5), cr_inner, Stroke::new(1.0, theme.glass_edge), egui::StrokeKind::Inside));
    shapes
}

pub fn glass_panel(painter: &Painter, r: Rect, radius: f32, theme: &Theme) {
    for shape in glass_panel_shapes(r, radius, theme) {
        painter.add(shape);
    }
}

pub fn dialog_panel(painter: &Painter, r: Rect, radius: f32, theme: &Theme) {
    for shape in dialog_panel_shapes(r, radius, theme) {
        painter.add(shape);
    }
}

fn srgb_to_linear(v: f64) -> f64 { if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }
fn linear_to_srgb(v: f64) -> f64 { if v <= 0.0 { 0.0 } else if v >= 1.0 { 1.0 } else if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0/2.4) - 0.055 } }
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [f64; 3] {
    let h = (h.rem_euclid(1.0)) * 360.0;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 { (c, x, 0.0) } else if h < 120.0 { (x, c, 0.0) } else if h < 180.0 { (0.0, c, x) } else if h < 240.0 { (0.0, x, c) } else if h < 300.0 { (x, 0.0, c) } else { (c, 0.0, x) };
    [r + m, g + m, b + m]
}
fn day_hue() -> f64 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    let hours = now.hour() as f64 + now.minute() as f64 / 60.0 + now.second() as f64 / 3600.0;
    let anchors: [(f64,f64); 9] = [(0.0,0.74),(5.0,0.80),(7.0,0.96),(10.0,1.06),(14.0,1.04),(18.0,1.01),(20.5,0.93),(23.0,0.78),(24.0,0.74)];
    for i in 1..anchors.len() {
        if hours < anchors[i].0 {
            let (a, b) = (anchors[i-1], anchors[i]);
            let x = (hours - a.0) / (b.0 - a.0);
            let e = x*x*(3.0-2.0*x);
            return (a.1 + (b.1-a.1)*e).rem_euclid(1.0);
        }
    }
    0.74
}

fn glow_tone(slot: f64, strength: f64, phase: f64, hue: f64) -> [f64; 4] {
    let spread = 0.11;
    let mut turned = hue + spread * (phase + slot * std::f64::consts::TAU / 3.0).sin();
    turned -= turned.floor();
    let k = slot as i32;
    let breath = 0.045 * (((k % 3 + 1) as f64) * phase + slot * 2.1).sin();
    let rgb = hsv_to_rgb(turned, 0.60, 0.42 + breath);
    [rgb[0], rgb[1], rgb[2], strength * 0.95]
}

fn mix4(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn mix_row(a: [f64; 4], b: [f64; 4], c: [f64; 4], x: f64) -> [f64; 4] {
    if x < 0.5 { mix4(a, b, x * 2.0) } else { mix4(b, c, (x - 0.5) * 2.0) }
}

/// Port of Go's `glowFrame`: a 64x32 baked aurora mesh over the #121212 canvas.
fn glow_frame_image(phase: f64, hue: f64) -> egui::ColorImage {
    const W: usize = 64;
    const H: usize = 32;
    let top = [
        glow_tone(0.0, 1.0, phase, hue),
        glow_tone(1.0, 1.0, phase, hue),
        glow_tone(2.0, 1.0, phase, hue),
    ];
    let mid = [
        glow_tone(1.5, 0.5, phase, hue),
        glow_tone(2.5, 0.5, phase, hue),
        glow_tone(3.5, 0.5, phase, hue),
    ];
    let zero = [0.0f64; 4];
    let dst_lin = srgb_to_linear(0x12 as f64 / 255.0);
    let mut pixels = Vec::with_capacity(W * H);
    for y in 0..H {
        let ny = y as f64 / (H - 1) as f64;
        let shift = 0.06 * (phase + ny * 3.0).sin();
        for x in 0..W {
            let nx = x as f64 / (W - 1) as f64;
            let sx = (nx + shift).clamp(0.0, 1.0);
            let t_row = mix_row(top[0], top[1], top[2], sx);
            let m_row = mix_row(mid[0], mid[1], mid[2], sx);
            let c = if ny < 0.5 {
                mix4(t_row, m_row, ny * 2.0)
            } else {
                mix4(m_row, zero, (ny - 0.5) * 2.0)
            };
            let a = c[3].clamp(0.0, 1.0);
            let conv = |v: f64| -> u8 {
                let lin = srgb_to_linear(v.clamp(0.0, 1.0)) * a + dst_lin * (1.0 - a);
                (linear_to_srgb(lin).clamp(0.0, 1.0) * 255.0).round() as u8
            };
            pixels.push(Color32::from_rgb(conv(c[0]), conv(c[1]), conv(c[2])));
        }
    }
    egui::ColorImage { size: [W, H], pixels, source_size: egui::vec2(W as f32, H as f32) }
}

/// Seconds between baked aurora frames: 30 fps when motion is enabled.
const GLOW_STEP_SECS: f64 = 1.0 / 30.0;

fn draw_glow(ui: &mut egui::Ui, rect: Rect, cfg: &Config) {
    let glow_h = 420.0_f32.min(rect.height());
    if glow_h <= 0.0 { return; }
    let t = ui.input(|i| i.time) as f64;
    let motion = cfg.motion.trim().to_ascii_lowercase();
    let reduced = motion == "reduced" || motion == "off";
    let animate = !reduced;
    let target_step = if reduced {
        0
    } else {
        (t / GLOW_STEP_SECS).floor() as i64
    };
    let id = egui::Id::new("aura_glow_texture");
    let cached = ui.ctx().data(|d| d.get_temp::<(i64, egui::TextureHandle)>(id));
    // While paused, keep showing the last baked frame without regenerating.
    let step = match (&cached, animate) {
        (Some((cached_step, _)), false) => *cached_step,
        _ => target_step,
    };
    let tex = match cached {
        Some((cached_step, handle)) if cached_step == step => handle,
        other => {
            let phase = ((step as f64 * GLOW_STEP_SECS) / 18.0) * std::f64::consts::TAU;
            let hue = day_hue();
            let image = glow_frame_image(phase, hue);
            let handle = if let Some((_, mut h)) = other {
                h.set(image, egui::TextureOptions::LINEAR);
                h
            } else {
                ui.ctx().load_texture("aura_glow_texture", image, egui::TextureOptions::LINEAR)
            };
            ui.ctx().data_mut(|d| d.insert_temp(id, (step, handle.clone())));
            handle
        }
    };
    let clip = Rect::from_min_size(rect.min, Vec2::new(rect.width(), glow_h));
    let painter = ui.painter().with_clip_rect(clip);
    painter.image(
        tex.id(),
        clip,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    if animate {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(GLOW_STEP_SECS));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct GridMeshKey {
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    dark: bool,
}

fn push_quad(mesh: &mut Mesh, r: Rect, color: Color32) {
    let base = mesh.vertices.len() as u32;
    let uv = egui::epaint::WHITE_UV;
    mesh.vertices.push(egui::epaint::Vertex { pos: r.min, uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(r.max.x, r.min.y), uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: r.max, uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(r.min.x, r.max.y), uv, color });
    mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn grid_mesh(rect: Rect, dark: bool) -> Mesh {
    const CELL: f32 = 16.0;
    let (fine, firm) = if dark {
        (Color32::from_rgba_unmultiplied(255, 255, 255, 1), Color32::from_rgba_unmultiplied(255, 255, 255, 2))
    } else {
        (Color32::from_rgba_unmultiplied(0, 0, 0, 8), Color32::from_rgba_unmultiplied(0, 0, 0, 18))
    };
    let nx = ((rect.max.x - rect.min.x) / CELL).floor() as usize + 1;
    let ny = ((rect.max.y - rect.min.y) / CELL).floor() as usize + 1;
    let mut mesh = Mesh::default();
    mesh.vertices.reserve((nx + ny) * 4);
    mesh.indices.reserve((nx + ny) * 6);
    let mut n = 0usize;
    let mut x = rect.min.x;
    while x <= rect.max.x {
        let col = if n % 5 == 0 { firm } else { fine };
        push_quad(&mut mesh, Rect::from_min_max(Pos2::new(x, rect.min.y), Pos2::new(x + 1.0, rect.max.y)), col);
        x += CELL;
        n += 1;
    }
    let mut n = 0usize;
    let mut y = rect.min.y;
    while y <= rect.max.y {
        let col = if n % 5 == 0 { firm } else { fine };
        push_quad(&mut mesh, Rect::from_min_max(Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y + 1.0)), col);
        y += CELL;
        n += 1;
    }
    mesh
}

fn draw_grid(ui: &egui::Ui, rect: Rect) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 { return; }
    let dark = ui.ctx().style().visuals.dark_mode;
    let key = GridMeshKey {
        min_x: rect.min.x.to_bits(),
        min_y: rect.min.y.to_bits(),
        max_x: rect.max.x.to_bits(),
        max_y: rect.max.y.to_bits(),
        dark,
    };
    let cache_id = egui::Id::new("aura_bg_grid_mesh");
    let cached = ui.ctx().data(|d| d.get_temp::<(GridMeshKey, Arc<Mesh>)>(cache_id));
    let mesh = match cached {
        Some((k, mesh)) if k == key => mesh,
        _ => {
            let mesh = Arc::new(grid_mesh(rect, dark));
            ui.ctx().data_mut(|d| d.insert_temp(cache_id, (key, mesh.clone())));
            mesh
        }
    };
    let painter = ui.painter().with_clip_rect(rect);
    painter.add(egui::Shape::Mesh(mesh));
}

fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max_v = r.max(g).max(b);
    let min_v = r.min(g).min(b);
    let delta = max_v - min_v;
    let v = max_v;
    let s = if max_v > 0.0 { delta / max_v } else { 0.0 };
    let mut h = 0.0;
    if delta > 0.0 {
        if max_v == r { h = 60.0 * ((g - b) / delta).rem_euclid(6.0); }
        else if max_v == g { h = 60.0 * ((b - r) / delta + 2.0); }
        else { h = 60.0 * ((r - g) / delta + 4.0); }
    }
    if h < 0.0 { h += 360.0; }
    (h / 360.0, s, v)
}

/// Port of Go's dominantTone: sample a cover into a 24x24 grid and pick a
/// muted 38%-value tint for the detail-page canvas wash.
pub fn dominant_tint_rgba(data: &[u8], w: usize, h: usize) -> Option<[u8; 3]> {
    if w == 0 || h == 0 || data.len() < w * h * 4 { return None; }
    const N: usize = 24;
    let mut weights = [0.0f64; 12];
    let mut sums = [[0.0f64; 3]; 12];
    let mut total = [0.0f64; 3];
    let mut count = 0usize;
    for sy in 0..N {
        let y = sy * h / N;
        for sx in 0..N {
            let x = sx * w / N;
            let off = (y * w + x) * 4;
            let r = data[off] as f64 / 255.0;
            let g = data[off + 1] as f64 / 255.0;
            let b = data[off + 2] as f64 / 255.0;
            total[0] += r; total[1] += g; total[2] += b;
            count += 1;
            let (hue, s, v) = rgb_to_hsv(r, g, b);
            if s <= 0.2 || v <= 0.15 { continue; }
            let bin = ((hue * 12.0) as i32).clamp(0, 11) as usize;
            let wt = s * v;
            weights[bin] += wt;
            sums[bin][0] += r * wt; sums[bin][1] += g * wt; sums[bin][2] += b * wt;
        }
    }
    if count == 0 { return None; }
    let mut best = 0usize;
    for i in 1..12 { if weights[i] > weights[best] { best = i; } }
    let (r, g, b) = if weights[best] <= count as f64 * 0.03 {
        (total[0] / count as f64, total[1] / count as f64, total[2] / count as f64)
    } else {
        (sums[best][0] / weights[best], sums[best][1] / weights[best], sums[best][2] / weights[best])
    };
    let (hue, s, _) = rgb_to_hsv(r, g, b);
    let (hh, ss) = if s < 0.12 { (0.0, s) } else { (hue, s.max(0.4).min(0.75)) };
    let rgb = hsv_to_rgb(hh, ss, 0.38);
    Some([(rgb[0] * 255.0).round().clamp(0.0, 255.0) as u8, (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u8, (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u8])
}

fn draw_tint_canvas(ui: &egui::Ui, rect: Rect, tint: Color32) {
    let tint_h = 640.0_f32.min(rect.height());
    if tint_h <= 0.0 { return; }
    let mid = tint_h * 0.45;
    let painter = ui.painter().with_clip_rect(rect);
    let bands = 32usize;
    let c = (tint.r(), tint.g(), tint.b());
    for i in 0..bands {
        let t0 = i as f32 / bands as f32;
        let t1 = (i + 1) as f32 / bands as f32;
        let y0 = rect.min.y + tint_h * t0;
        let y1 = rect.min.y + tint_h * t1;
        let tmid = (t0 + t1) * 0.5;
        let s = tmid * (tint_h / mid);
        let col = if s <= 1.0 {
            let a = 1.0 - 0.45 * s;
            Color32::from_rgba_unmultiplied(c.0, c.1, c.2, (a * 255.0).round() as u8)
        } else {
            let s2 = ((s - 1.0)).clamp(0.0, 1.0);
            let a = 0.55 * (1.0 - s2);
            Color32::from_rgba_unmultiplied(c.0, c.1, c.2, (a * 255.0).round() as u8)
        };
        painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, y0), Pos2::new(rect.max.x, y1 + 0.25)), 0.0, col);
    }
}

pub fn draw_background_with_tint(ui: &mut egui::Ui, theme: &Theme, cfg: &Config, tint: Option<Color32>) {
    let rect = ui.max_rect();
    {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, if theme.dark { Color32::from_rgb(0x12, 0x12, 0x12) } else { theme.base });
    }
    if theme.dark {
        if let Some(t) = tint {
            draw_tint_canvas(ui, rect, t);
        } else {
            draw_glow(ui, rect, cfg);
        }
    }
    draw_grid(ui, rect);
}

pub fn draw_background(ui: &mut egui::Ui, theme: &Theme, cfg: &Config) {
    draw_background_with_tint(ui, theme, cfg, None);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_mesh_batches_lines_into_one_mesh() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(80.0, 48.0));
        let mesh = grid_mesh(rect, true);
        // 6 vertical + 4 horizontal lines, four vertices / six indices each.
        assert_eq!(mesh.vertices.len(), 10 * 4);
        assert_eq!(mesh.indices.len(), 10 * 6);
        assert_eq!(mesh.texture_id, egui::TextureId::default());
    }
}
