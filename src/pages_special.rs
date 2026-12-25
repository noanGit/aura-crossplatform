use std::collections::HashMap;

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use crate::i18n;
use crate::images::{IconColor, ImageCache};
use crate::model::*;
use crate::state::{App, BackendMsg, DownloadJob, NoteLevel, NoteScope};
use crate::theme::{self, Theme};
use crate::widgets;

const OK_COLOR: Color32 = Color32::from_rgb(0x35, 0xD7, 0x7A);
const ERR_COLOR: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x9A);

const SETTINGS_PANES: &[(&str, &str, &str)] = &[
    ("servers", "Servers", "server"),
    ("playback", "Playback", "play"),
    ("lyrics", "Lyrics", "lyrics"),
    ("library", "Library", "grid"),
    ("home", "Home", "home"),
    ("downloads", "Downloads", "download"),
    ("made", "Made For You", "sparkle"),
    ("lastfm", "Last.fm", "heart"),
    ("radar", "Release Radar", "radar"),
    ("appearance", "Appearance", "gear"),
    ("translation", "Lyrics Translation", "search"),
    ("developer", "Developer", "menu"),
    ("about", "About", "disc"),
];

const ACCENT_PRESETS: &[(&str, &str)] = &[
    ("Pink", "#FF2E54"),
    ("Red", "#FF453A"),
    ("Orange", "#FF8A3D"),
    ("Yellow", "#FFC84A"),
    ("Green", "#35C77A"),
    ("Teal", "#2FD6C3"),
    ("Blue", "#2FB8FF"),
    ("Indigo", "#8B6CFF"),
    ("Purple", "#E85DD8"),
];

const EQ_PRESET_NAMES: &[&str] = &[
    "Flat",
    "Bass Boost",
    "Treble Boost",
    "Vocal",
    "Rock",
    "Pop",
    "Jazz",
    "Electronic",
    "Classical",
    "Hip-Hop",
    "R&B",
    "Acoustic",
    "Late Night",
    "Loudness",
    "Small Speakers",
    "Custom",
];

fn destruct_bg() -> Color32 {
    Color32::from_rgba_unmultiplied(0x8E, 0x25, 0x30, 0xF2)
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub fn draw_special_page(app: &mut App, ui: &mut egui::Ui, rect: egui::Rect) -> bool {
    if app.route == Route::Settings {
        draw_settings(app, ui, rect);
        true
    } else if app.route == Route::Downloads {
        draw_downloads(app, ui, rect);
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------------------
// Shared painting / layout helpers
// ---------------------------------------------------------------------------

/// Inner page inset matching the Go `pageInset` (top 92, sides 34, bottom 40).
fn page_inset_rect(rect: Rect) -> Rect {
    // Go: pageInsetTop -> Top 92*uiScale, Left/Right 34, Bottom 40.
    let scale = (rect.height() / 792.0).clamp(0.66, 1.0);
    let top = 92.0 * scale;
    let bottom = 40.0;
    let side = 34.0;
    Rect::from_min_max(
        Pos2::new(rect.left() + side, rect.top() + top),
        Pos2::new(rect.right() - side, rect.bottom() - bottom),
    )
}

/// Child UI placed at `rect`, with its clip rect intersected with the parent's
/// clip rect (so scroll areas never leak outside their viewport).
fn in_clip<R>(ui: &mut egui::Ui, rect: Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let clip = rect.expand(2.0).intersect(ui.clip_rect());
    // Use new_child directly: ui.scope_builder advances the parent's layout
    // cursor after the child's min_rect, which double-advances flow layouts
    // (e.g. text fields / toggle rows allocate their own space first).
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(clip);
    add(&mut child)
}

fn in_clip_bleed<R>(ui: &mut egui::Ui, rect: Rect, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let clip = rect.expand2(Vec2::new(14.0, 2.0)).intersect(ui.clip_rect());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.set_clip_rect(clip);
    add(&mut child)
}

fn panel_slot(ui: &egui::Ui) -> (egui::Painter, egui::layers::ShapeIdx) {
    let p = ui.painter().with_clip_rect(ui.clip_rect().expand2(Vec2::new(14.0, 10.0)));
    let idx = p.add(egui::Shape::Noop);
    (p, idx)
}

fn vspace(ui: &mut egui::Ui, h: f32) {
    let w = ui.available_width().max(0.0);
    ui.allocate_space(Vec2::new(w, h.max(0.0)));
}

fn temp_string(ui: &egui::Ui, key: &str) -> String {
    ui.data_mut(|d| {
        d.get_temp_mut_or_default::<String>(egui::Id::new(("aura_tmp", key)))
            .clone()
    })
}

fn set_temp_string(ui: &egui::Ui, key: &str, val: String) {
    ui.data_mut(|d| {
        *d.get_temp_mut_or_default::<String>(egui::Id::new(("aura_tmp", key))) = val;
    });
}

fn prefill_temp(app: &mut App, ui: &egui::Ui, init_key: &str, temp_key: &str, value: &str) {
    if app.ui.settings_init.get(init_key).copied().unwrap_or(false) {
        return;
    }
    app.ui.settings_init.insert(init_key.to_string(), true);
    set_temp_string(ui, temp_key, value.to_string());
}

fn fill_shape(r: Rect, radius: f32, color: Color32) -> egui::Shape {
    egui::Shape::rect_filled(
        r,
        CornerRadius::same(radius.clamp(0.0, 255.0).round() as u8),
        color,
    )
}

fn stroke_shape(r: Rect, radius: f32, width: f32, color: Color32) -> egui::Shape {
    egui::Shape::rect_stroke(
        r,
        CornerRadius::same(radius.clamp(0.0, 255.0).round() as u8),
        Stroke::new(width, color),
        egui::StrokeKind::Inside,
    )
}

/// Replace a reserved placeholder shape with the glass-panel shapes, so the
/// background is painted *behind* already-drawn content at the placeholder's
/// z-order position.
fn set_panel(
    painter: &egui::Painter,
    slot: egui::layers::ShapeIdx,
    r: Rect,
    radius: f32,
    theme: &Theme,
) {
    painter.set(slot, egui::Shape::Vec(theme::glass_panel_shapes(r, radius, theme)));
}

/// A glass card with 16px inner padding and optional title, laid out with
/// regular egui flow so heights auto-size. Returns the closure result.
/// `title` is static UI copy and is translated; dynamic data must not be
/// passed here.
fn card<R>(
    ui: &mut egui::Ui,
    theme: &Theme,
    title: Option<&str>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let (slot_painter, slot) = panel_slot(ui);
    let resp = egui::Frame::new()
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 10.0);
            let full_w = ui.available_width().max(80.0);
            ui.set_min_width(full_w);
            if let Some(t) = title {
                if !t.is_empty() {
                    let t = i18n::t(t);
                    let font = widgets::font(16.0);
                    let galley = ui.painter().layout(t.to_string(), font, theme.text, full_w);
                    let title_h = galley.size().y + 2.0;
                    let (_, tr) = ui.allocate_space(Vec2::new(full_w, title_h));
                    ui.painter()
                        .with_clip_rect(tr)
                        .galley(tr.left_top(), galley, theme.text);
                }
            }
            add(ui)
        });
    let rect = resp.response.rect;
    set_panel(&slot_painter, slot, rect, 16.0, theme);
    resp.inner
}

/// Static empty-state card; `title`/`desc` are UI copy and are translated.
fn empty_state_card(ui: &mut egui::Ui, theme: &Theme, title: &str, desc: &str) {
    let title = i18n::t(title);
    let desc = i18n::t(desc);
    let w = ui.available_width().max(160.0);
    let (slot_painter, slot) = panel_slot(ui);
    let (_, rect) = ui.allocate_space(Vec2::new(w, 138.0));
    set_panel(&slot_painter, slot, rect, 16.0, theme);
    let pad = 24.0;
    widgets::paint_text(
        ui,
        Rect::from_min_size(
            Pos2::new(rect.left() + pad, rect.top() + 26.0),
            Vec2::new((w - pad * 2.0).max(40.0), 26.0),
        ),
        title,
        widgets::font(20.0),
        theme.text,
        Align2::LEFT_CENTER,
        true,
    );
    let desc_rect = Rect::from_min_size(
        Pos2::new(rect.left() + pad, rect.top() + 58.0),
        Vec2::new((w - pad * 2.0).max(40.0), 60.0),
    );
    widgets::paint_text_wrapped(
        ui,
        desc_rect,
        desc,
        widgets::font(14.0),
        theme.text_dim,
        Align2::LEFT_TOP,
    );
}

/// Static UI note copy translated through the dictionary.
fn note_block(ui: &mut egui::Ui, text: &str, color: Color32, size: f32) {
    note_block_raw(ui, i18n::t(text), color, size);
}

/// Note block for already-localized or dynamic backend text; it is rendered
/// verbatim so names and server errors can never be dictionary-translated.
fn note_block_raw(ui: &mut egui::Ui, text: &str, color: Color32, size: f32) {
    if text.trim().is_empty() {
        return;
    }
    let w = ui.available_width().max(20.0);
    let font = widgets::font(size);
    let (h, galley) = {
        let g = ui.painter().layout(text.to_string(), font, color, w);
        (g.size().y.max(14.0), g)
    };
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    let p = ui.painter().with_clip_rect(r);
    p.galley(r.left_top(), galley, color);
}

fn sub_label(ui: &mut egui::Ui, text: &str, theme: &Theme) {
    let text = i18n::t(text);
    let w = ui.available_width().max(60.0);
    let (_, r) = ui.allocate_space(Vec2::new(w, 20.0));
    widgets::paint_text(
        ui,
        r,
        text,
        widgets::font(13.0),
        theme.text_dim,
        Align2::LEFT_CENTER,
        true,
    );
}

/// Translates `label` as static UI copy; `value` is always rendered verbatim
/// so dynamic values (server names, counts, paths) are never translated.
fn value_row(ui: &mut egui::Ui, label: &str, value: &str, theme: &Theme) {
    let label = i18n::t(label);
    let w = ui.available_width().max(80.0);
    let (_, r) = ui.allocate_space(Vec2::new(w, 34.0));
    let left_w = w * 0.58;
    widgets::paint_text(
        ui,
        Rect::from_min_size(r.min, Vec2::new(left_w, 34.0)),
        label,
        widgets::font(14.0),
        theme.text,
        Align2::LEFT_CENTER,
        true,
    );
    widgets::paint_text(
        ui,
        Rect::from_min_size(
            Pos2::new(r.left() + left_w, r.top()),
            Vec2::new((w - left_w).max(10.0), 34.0),
        ),
        value,
        widgets::font(14.0),
        theme.text_dim,
        Align2::RIGHT_CENTER,
        true,
    );
}

/// Renders `title` verbatim (it may be a server folder name) and translates
/// `detail` as static UI copy.
fn text_only_row(ui: &mut egui::Ui, title: &str, detail: &str, theme: &Theme) {
    let detail = i18n::t(detail);
    let w = ui.available_width().max(80.0);
    let h = if detail.is_empty() { 40.0 } else { 56.0 };
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    if detail.is_empty() {
        widgets::paint_text(
            ui,
            r,
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
    } else {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top() + 6.0),
                Pos2::new(r.right(), r.top() + 28.0),
            ),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.bottom() - 24.0),
                Pos2::new(r.right(), r.bottom() - 6.0),
            ),
            detail,
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
    }
}

fn bullet(ui: &mut egui::Ui, text: &str, theme: &Theme) {
    let text = i18n::t(text);
    let w = ui.available_width().max(80.0);
    let font = widgets::font(13.0);
    let tw = (w - 14.0).max(40.0);
    let (h, galley) = {
        let g = ui
            .painter()
            .layout(text.to_string(), font, theme.text_dim, tw);
        (g.size().y.max(16.0), g)
    };
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    let p = ui.painter().with_clip_rect(r);
    p.circle_filled(Pos2::new(r.left() + 4.0, r.top() + 9.0), 2.0, theme.muted);
    p.galley(Pos2::new(r.left() + 14.0, r.top()), galley, theme.text_dim);
}

fn draw_check(ui: &egui::Ui, r: Rect, color: Color32) {
    let p = ui.painter();
    let x0 = r.left() + r.width() * 0.20;
    let x1 = r.left() + r.width() * 0.42;
    let x2 = r.left() + r.width() * 0.82;
    let y0 = r.top() + r.height() * 0.24;
    let y1 = r.top() + r.height() * 0.52;
    let y2 = r.top() + r.height() * 0.78;
    let w = (r.width() / 8.0).max(2.0);
    p.line_segment(
        [Pos2::new(x0, y1), Pos2::new(x1, y2)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [Pos2::new(x1, y2), Pos2::new(x2, y0)],
        Stroke::new(w, color),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Accent,
    Secondary,
    Flat,
    Destructive,
}

#[allow(clippy::too_many_arguments)]
fn button_at(
    ui: &mut egui::Ui,
    rect: Rect,
    key: &str,
    label: &str,
    icon: Option<&str>,
    kind: BtnKind,
    enabled: bool,
    images: &mut ImageCache,
    theme: &Theme,
) -> bool {
    button_at_size(
        ui, rect, key, label, icon, kind, enabled, images, theme, 13.0,
    )
}

#[allow(clippy::too_many_arguments)]
fn button_at_size(
    ui: &mut egui::Ui,
    rect: Rect,
    key: &str,
    label: &str,
    icon: Option<&str>,
    kind: BtnKind,
    enabled: bool,
    images: &mut ImageCache,
    theme: &Theme,
    text_size: f32,
) -> bool {
    let label = i18n::t(label);
    let id = ui.make_persistent_id(("btn", key));
    let resp = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    let hover_t = if enabled { theme::animate_hover(ui.ctx(), id, hovered) } else { 0.0 };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let radius = 8.0_f32;
    let p = ui.painter().clone();
    match kind {
        BtnKind::Accent => {
            let mut bg = theme::lerp_color(theme.accent, theme.text, 0.10 * hover_t);
            if pressed {
                bg = theme::lerp_color(bg, theme.base, 0.12);
            }
            if !enabled {
                bg = theme::with_alpha(theme.accent, 0x66);
            }
            theme::fill_rrect(&p, rect, radius, bg);
        }
        BtnKind::Secondary => {
            let a = if !enabled {
                0x0E
            } else {
                let v = 0x1B as f32 + (0x26 - 0x1B) as f32 * hover_t + if pressed { 0.08 } else { 0.0 };
                v.round().clamp(0.0, 255.0) as u8
            };
            theme::fill_rrect(&p, rect, radius, theme::surface_alpha(theme, a));
            theme::stroke_rrect(
                &p,
                rect.shrink(0.5),
                radius,
                1.0,
                theme::surface_alpha(theme, 0x0C),
            );
        }
        BtnKind::Flat => {
            let a = if !enabled {
                0
            } else {
                let v = 0x14 as f32 * hover_t + if pressed { 0.12 } else { 0.0 };
                v.round().clamp(0.0, 255.0) as u8
            };
            if a > 0 {
                theme::fill_rrect(&p, rect, radius, theme::surface_alpha(theme, a));
            }
        }
        BtnKind::Destructive => {
            let mut bg = destruct_bg();
            bg = theme::lerp_color(bg, theme.text, 0.08 * hover_t);
            if pressed {
                bg = theme::lerp_color(bg, theme.base, 0.10);
            }
            if !enabled {
                bg = theme::with_alpha(bg, 0x70);
            }
            theme::fill_rrect(&p, rect, radius, bg);
        }
    }
    let fg = match kind {
        BtnKind::Accent => {
            if enabled {
                theme.accent_fg
            } else {
                theme::with_alpha(theme.accent_fg, 0x8C)
            }
        }
        BtnKind::Destructive => {
            if enabled {
                Color32::from_rgb(0xF2, 0xF2, 0xF4)
            } else {
                theme::with_alpha(theme.text, 0x80)
            }
        }
        BtnKind::Flat => {
            if enabled {
                theme.text_dim
            } else {
                theme.faint
            }
        }
        BtnKind::Secondary => {
            if enabled {
                theme.text
            } else {
                theme.faint
            }
        }
    };
    let f = widgets::font(text_size);
    if let Some(ic) = icon {
        let isz = 14.0;
        let tw = widgets::text_size(ui, label, f.clone()).x;
        let total = (isz + 7.0 + tw).min((rect.width() - 8.0).max(20.0));
        let x0 = rect.center().x - total / 2.0;
        let ir =
            Rect::from_center_size(Pos2::new(x0 + isz / 2.0, rect.center().y), Vec2::splat(isz));
        widgets::paint_icon_centered(ui, images, ir, ic, isz, IconColor::Custom(fg));
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(x0 + isz + 7.0, rect.top()),
                Pos2::new(rect.right() - 4.0, rect.bottom()),
            ),
            label,
            f,
            fg,
            Align2::LEFT_CENTER,
            true,
        );
    } else {
        widgets::paint_text(
            ui,
            rect.shrink2(Vec2::new(4.0, 0.0)),
            label,
            f,
            fg,
            Align2::CENTER_CENTER,
            true,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn icon_btn_at(
    ui: &mut egui::Ui,
    rect: Rect,
    key: &str,
    icon: &str,
    icon_size: f32,
    enabled: bool,
    images: &mut ImageCache,
    theme: &Theme,
) -> bool {
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("iconbtn", key)),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let p = ui.painter().clone();
    let ht = if enabled { theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on()) } else { 0.0 };
    if ht > 0.001 {
        theme::fill_rrect(
            &p,
            rect,
            rect.height() * 0.28,
            theme::hover_alpha(theme, (0x16 as f32 * ht).round() as u8),
        );
    }
    let col = if enabled { theme.text_dim } else { theme.faint };
    widgets::paint_icon_centered(ui, images, rect, icon, icon_size, IconColor::Custom(col));
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

fn chip_at(
    ui: &mut egui::Ui,
    rect: Rect,
    key: &str,
    label: &str,
    active: bool,
    theme: &Theme,
) -> bool {
    let label = i18n::t(label);
    let resp = ui.interact(rect, ui.make_persistent_id(("chip", key)), Sense::click());
    let p = ui.painter().clone();
    let radius = 8.0_f32;
    if active {
        theme::fill_rrect(&p, rect, radius, theme::with_alpha(theme.accent, 0x28));
    } else {
        let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
        let a = 0x1B as f32 + (0x26 - 0x1B) as f32 * ht;
        theme::fill_rrect(&p, rect, radius, theme::surface_alpha(theme, a.round().clamp(0.0, 255.0) as u8));
        theme::stroke_rrect(
            &p,
            rect.shrink(0.5),
            radius,
            1.0,
            theme::surface_alpha(theme, 0x0C),
        );
    }
    widgets::paint_text(
        ui,
        rect,
        label,
        widgets::font(13.0),
        theme.text,
        Align2::CENTER_CENTER,
        true,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn chips(
    ui: &mut egui::Ui,
    key_prefix: &str,
    options: &[(&str, &str)],
    selected: &str,
    theme: &Theme,
) -> Option<String> {
    let w = ui.available_width().max(80.0);
    let f = widgets::font(13.0);
    let h = 32.0_f32;
    let gap = 8.0_f32;
    let row_gap = 6.0_f32;
    let mut xs: Vec<(f32, f32, f32)> = Vec::with_capacity(options.len());
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let _ = &f;
    for (_, label) in options {
        let label = i18n::t(label);
        let cw = (label.chars().count() as f32 * 7.0 + 26.0).max(50.0).min(w);
        if x > 0.0 && x + cw > w {
            x = 0.0;
            y += h + row_gap;
        }
        xs.push((x, y, cw));
        x += cw + gap;
    }
    let total_h = if options.is_empty() { 0.0 } else { y + h };
    let (_, area) = ui.allocate_space(Vec2::new(w, total_h));
    let mut picked: Option<String> = None;
    for (i, (val, label)) in options.iter().enumerate() {
        let (px, py, cw) = xs[i];
        let r = Rect::from_min_size(
            Pos2::new(area.left() + px, area.top() + py),
            Vec2::new(cw, h),
        );
        let key = format!("{}:{}", key_prefix, i);
        if chip_at(ui, r, &key, label, *val == selected, theme) {
            picked = Some((*val).to_string());
        }
    }
    picked
}

/// `title`, `detail` and option labels are static UI copy and are translated.
#[allow(clippy::too_many_arguments)]
fn choice_row(
    ui: &mut egui::Ui,
    key_prefix: &str,
    title: &str,
    detail: &str,
    options: &[(&str, &str)],
    selected: &str,
    theme: &Theme,
) -> Option<String> {
    let prev = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 6.0;
    if !title.is_empty() {
        note_block(ui, title, theme.text, 12.0);
    }
    if !detail.is_empty() {
        note_block(ui, detail, theme.muted, 12.0);
    }
    let picked = chips(ui, key_prefix, options, selected, theme);
    ui.spacing_mut().item_spacing.y = prev;
    picked
}

fn segmented(
    ui: &mut egui::Ui,
    key_prefix: &str,
    options: &[(&str, &str)],
    selected: &str,
    theme: &Theme,
) -> Option<String> {
    let w = ui.available_width().max(120.0);
    let h = 36.0_f32;
    let (_, area) = ui.allocate_space(Vec2::new(w, h));
    let p = ui.painter().clone();
    theme::fill_rrect(&p, area, 9.0, theme::surface_alpha(theme, 0x12));
    theme::stroke_rrect(
        &p,
        area.shrink(0.5),
        9.0,
        1.0,
        theme::surface_alpha(theme, 0x0C),
    );
    let n = options.len().max(1) as f32;
    let seg_w = (area.width() - 8.0) / n;
    let mut out: Option<String> = None;
    for (i, (val, label)) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            Pos2::new(area.left() + 4.0 + i as f32 * seg_w, area.top() + 4.0),
            Vec2::new((seg_w - 2.0).max(10.0), h - 8.0),
        );
        let active = val.eq_ignore_ascii_case(selected);
        let resp = ui.interact(
            seg,
            ui.make_persistent_id(("seg", key_prefix, i)),
            Sense::click(),
        );
        let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
        if active {
            theme::fill_rrect(&p, seg, 7.0, theme::with_alpha(theme.accent, 0x38));
            theme::stroke_rrect(
                &p,
                seg.shrink(0.5),
                7.0,
                1.0,
                theme::with_alpha(theme.accent, 0x55),
            );
        } else if ht > 0.001 {
            theme::fill_rrect(&p, seg, 7.0, theme::hover_alpha(theme, (0x12 as f32 * ht).round() as u8));
        }
        let col = if active { theme.text } else { theme::lerp_color(theme.text_dim, theme.text, ht) };
        widgets::paint_text(
            ui,
            seg,
            i18n::t(label),
            widgets::font(13.5),
            col,
            Align2::CENTER_CENTER,
            true,
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            out = Some((*val).to_string());
        }
    }
    out
}

/// Rounded toggle row translating `title` and `detail` as static UI copy;
/// returns true when the switch was clicked.
fn toggle_row(ui: &mut egui::Ui, title: &str, detail: &str, on: bool, theme: &Theme) -> bool {
    let title = i18n::t(title);
    let detail = i18n::t(detail);
    toggle_row_raw(ui, title, detail, on, theme)
}

/// Non-translating toggle row for dynamic text such as server folder names.
fn toggle_row_raw(ui: &mut egui::Ui, title: &str, detail: &str, on: bool, theme: &Theme) -> bool {
    let w = ui.available_width().max(60.0);
    let h = if detail.is_empty() { 46.0 } else { 58.0 };
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    let text_right = (r.right() - 52.0).max(r.left() + 40.0);
    if detail.is_empty() {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top()),
                Pos2::new(text_right, r.bottom()),
            ),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
    } else {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top() + 6.0),
                Pos2::new(text_right, r.bottom() - 18.0),
            ),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.bottom() - 23.0),
                Pos2::new(text_right, r.bottom() - 3.0),
            ),
            detail,
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
    }
    let sw = Rect::from_min_size(
        Pos2::new(r.right() - 52.0, r.center().y - 12.0),
        Vec2::new(42.0, 24.0),
    );
    let resp = in_clip(ui, sw, |ui| widgets::draw_toggle_switch(ui, sw, on, theme));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// `title` and `detail` are static UI copy and are translated.
fn select_row(ui: &mut egui::Ui, title: &str, detail: &str, selected: bool, theme: &Theme) -> bool {
    let title = i18n::t(title);
    let detail = i18n::t(detail);
    let w = ui.available_width().max(80.0);
    let h = if detail.is_empty() { 42.0 } else { 52.0 };
    let (id, r) = ui.allocate_space(Vec2::new(w, h));
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter().clone();
    if selected {
        theme::fill_rrect(&p, r, 10.0, theme::with_alpha(theme.accent, 0x26));
        theme::stroke_rrect(
            &p,
            r.shrink(0.5),
            10.0,
            1.0,
            theme::with_alpha(theme.accent, 0x4A),
        );
    } else {
        let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
        if ht > 0.001 {
            theme::fill_rrect(&p, r, 10.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
        }
    }
    let tx = r.left() + 12.0;
    let tr = (r.right() - 40.0).max(tx + 20.0);
    if detail.is_empty() {
        widgets::paint_text(
            ui,
            Rect::from_min_max(Pos2::new(tx, r.top()), Pos2::new(tr, r.bottom())),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
    } else {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(tx, r.top() + 4.0),
                Pos2::new(tr, r.bottom() - 18.0),
            ),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(tx, r.bottom() - 22.0),
                Pos2::new(tr, r.bottom() - 3.0),
            ),
            detail,
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
    }
    if selected {
        let cs = 16.0;
        let cr = Rect::from_center_size(
            Pos2::new(r.right() - 14.0 - cs / 2.0, r.center().y),
            Vec2::splat(cs),
        );
        draw_check(ui, cr, theme.accent);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Check row translating `title` and `detail` as static UI copy.
fn check_row(ui: &mut egui::Ui, title: &str, detail: &str, checked: bool, theme: &Theme) -> bool {
    let title = i18n::t(title);
    let detail = i18n::t(detail);
    check_row_raw(ui, title, detail, checked, theme)
}

/// Non-translating check row for dynamic text such as genre names and
/// already-localized detail strings.
fn check_row_raw(ui: &mut egui::Ui, title: &str, detail: &str, checked: bool, theme: &Theme) -> bool {
    let w = ui.available_width().max(80.0);
    let h = if detail.is_empty() { 42.0 } else { 52.0 };
    let (id, r) = ui.allocate_space(Vec2::new(w, h));
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter().clone();
    let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
    if ht > 0.001 {
        theme::fill_rrect(&p, r, 10.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
    }
    let box_r = Rect::from_center_size(
        Pos2::new(r.left() + 12.0 + 9.0, r.center().y),
        Vec2::splat(18.0),
    );
    if checked {
        theme::fill_rrect(&p, box_r, 5.0, theme.accent);
        draw_check(ui, box_r, theme.accent_fg);
    } else {
        theme::fill_rrect(
            &p,
            box_r,
            5.0,
            Color32::from_rgba_unmultiplied(0x1B, 0x1A, 0x20, 0xE0),
        );
        theme::stroke_rrect(
            &p,
            box_r.shrink(0.5),
            5.0,
            1.0,
            Color32::from_white_alpha(0x3A),
        );
    }
    let tx = r.left() + 12.0 + 18.0 + 10.0;
    let tr = (r.right() - 10.0).max(tx + 20.0);
    if detail.is_empty() {
        widgets::paint_text(
            ui,
            Rect::from_min_max(Pos2::new(tx, r.top()), Pos2::new(tr, r.bottom())),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
    } else {
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(tx, r.top() + 4.0),
                Pos2::new(tr, r.bottom() - 18.0),
            ),
            title,
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(tx, r.bottom() - 22.0),
                Pos2::new(tr, r.bottom() - 3.0),
            ),
            detail,
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// Custom rounded dark text field matching Go's `drawEditorContent`.
fn text_field(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    password: bool,
    theme: &Theme,
) -> egui::Response {
    let hint = i18n::t(hint);
    let focused = ui.memory(|m| m.has_focus(id));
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
    let fg = if theme.dark {
        theme.text
    } else {
        Color32::from_rgb(0xF2, 0xF2, 0xF4)
    };
    let hint_col = if theme.dark {
        theme.faint
    } else {
        Color32::from_rgb(0x7C, 0x7C, 0x84)
    };
    let font = widgets::font(14.0);
    let row_h = ui.fonts(|f| f.row_height(&font)).max(16.0);
    let inner = Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.center().y - row_h / 2.0),
        Vec2::new((rect.width() - 20.0).max(8.0), row_h),
    );
    in_clip(ui, inner, move |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .id(id)
                .frame(false)
                .password(password)
                .hint_text(egui::RichText::new(hint).color(hint_col))
                .hint_text_font(font.clone())
                .font(font)
                .text_color(fg)
                .margin(egui::Margin::ZERO)
                .desired_width(f32::INFINITY)
                .vertical_align(egui::Align::Center),
        )
    })
}

/// `label` and `hint` are static UI copy and are translated.
#[allow(clippy::too_many_arguments)]
fn field_row(
    ui: &mut egui::Ui,
    key: &str,
    label: &str,
    value: &mut String,
    hint: &str,
    password: bool,
    theme: &Theme,
) -> egui::Response {
    let label = i18n::t(label);
    let w = ui.available_width().max(80.0);
    let h = if label.is_empty() { 40.0 } else { 58.0 };
    let (_, block) = ui.allocate_space(Vec2::new(w, h));
    if !label.is_empty() {
        widgets::paint_text(
            ui,
            Rect::from_min_size(block.min, Vec2::new(w, 18.0)),
            label,
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
    }
    let field_rect = Rect::from_min_size(
        Pos2::new(block.left(), block.top() + (h - 40.0)),
        Vec2::new(w, 40.0),
    );
    let id = ui.make_persistent_id(("field", key));
    text_field(ui, field_rect, id, value, hint, password, theme)
}

#[allow(clippy::too_many_arguments)]
fn spin_row(
    ui: &mut egui::Ui,
    key: &str,
    title: &str,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    theme: &Theme,
    images: &mut ImageCache,
) -> Option<i32> {
    let title = i18n::t(title);
    let w = ui.available_width().max(120.0);
    let h = 46.0_f32;
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    let ctrl_w = 168.0_f32.min(w * 0.6).max(110.0);
    let text_right = (r.right() - ctrl_w - 10.0).max(r.left() + 60.0);
    widgets::paint_text(
        ui,
        Rect::from_min_max(
            Pos2::new(r.left(), r.top()),
            Pos2::new(text_right, r.bottom()),
        ),
        title,
        widgets::font(14.0),
        theme.text,
        Align2::LEFT_CENTER,
        true,
    );
    let ctrl = Rect::from_min_size(
        Pos2::new(r.right() - ctrl_w, r.center().y - 17.0),
        Vec2::new(ctrl_w, 34.0),
    );
    let btn_w = 34.0_f32;
    let left_r = Rect::from_min_size(ctrl.min, Vec2::new(btn_w, 34.0));
    let right_r = Rect::from_min_size(
        Pos2::new(ctrl.right() - btn_w, ctrl.top()),
        Vec2::new(btn_w, 34.0),
    );
    let mut out: Option<i32> = None;
    let k_minus = format!("{}:minus", key);
    let k_plus = format!("{}:plus", key);
    if icon_btn_at(
        ui,
        left_r,
        &k_minus,
        "chevron-left",
        14.0,
        value > min,
        images,
        theme,
    ) {
        out = Some((value - step).max(min));
    }
    if icon_btn_at(
        ui,
        right_r,
        &k_plus,
        "chevron-right",
        14.0,
        value < max,
        images,
        theme,
    ) {
        out = Some((value + step).min(max));
    }
    let box_r = Rect::from_min_max(
        Pos2::new(ctrl.left() + btn_w + 3.0, ctrl.top() + 2.0),
        Pos2::new(ctrl.right() - btn_w - 3.0, ctrl.bottom() - 2.0),
    );
    let p = ui.painter().clone();
    theme::fill_rrect(
        &p,
        box_r,
        8.0,
        Color32::from_rgba_unmultiplied(0x1B, 0x1A, 0x20, 0xF0),
    );
    theme::stroke_rrect(&p, box_r.shrink(0.5), 8.0, 1.0, theme.glass_edge);
    widgets::paint_text(
        ui,
        box_r,
        &format!("{}", value),
        widgets::font(15.0),
        theme.text,
        Align2::CENTER_CENTER,
        false,
    );
    out
}

fn step_header(ui: &mut egui::Ui, num: &str, text: &str, theme: &Theme) {
    let text = i18n::t(text);
    let w = ui.available_width().max(80.0);
    let (_, r) = ui.allocate_space(Vec2::new(w, 22.0));
    widgets::paint_text(
        ui,
        Rect::from_min_size(r.min, Vec2::new(20.0, 22.0)),
        num,
        widgets::font(13.0),
        theme.accent,
        Align2::LEFT_CENTER,
        false,
    );
    widgets::paint_text(
        ui,
        Rect::from_min_size(
            Pos2::new(r.left() + 20.0, r.top()),
            Vec2::new((w - 20.0).max(20.0), 22.0),
        ),
        text,
        widgets::font(14.0),
        theme.text,
        Align2::LEFT_CENTER,
        true,
    );
}

/// `label` is static UI copy and is translated; `url` is used verbatim.
fn link_row(
    ui: &mut egui::Ui,
    key: &str,
    label: &str,
    url: &str,
    images: &mut ImageCache,
    theme: &Theme,
) {
    let label = i18n::t(label);
    let w = ui.available_width().max(80.0);
    let (id, r) = ui.allocate_space(Vec2::new(w, 42.0));
    let _ = key;
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter().clone();
    let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
    if ht > 0.001 {
        theme::fill_rrect(&p, r, 9.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
    }
    let col = theme::lerp_color(theme.text, theme::lerp_color(theme.text, theme.accent, 0.7), ht);
    widgets::paint_text(
        ui,
        Rect::from_min_max(
            Pos2::new(r.left() + 8.0, r.top()),
            Pos2::new(r.right() - 36.0, r.bottom()),
        ),
        label,
        widgets::font(14.0),
        col,
        Align2::LEFT_CENTER,
        true,
    );
    widgets::paint_icon_centered(
        ui,
        images,
        Rect::from_center_size(Pos2::new(r.right() - 20.0, r.center().y), Vec2::splat(14.0)),
        "chevron-right",
        14.0,
        IconColor::Custom(theme.muted),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

fn pane_heading(ui: &mut egui::Ui, title: &str, theme: &Theme) {
    let title = i18n::t(title);
    // Go settingsPaneHeading: drawTextFlow(size 34, heading) + 4dp.
    let w = ui.available_width().max(60.0);
    let font = widgets::heading_font(34.0);
    let galley = ui.painter().layout(title.to_string(), font, theme.text, w);
    let h = galley.size().y + 4.0;
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    ui.painter()
        .with_clip_rect(r.expand2(Vec2::new(0.0, 6.0)))
        .galley(r.left_top(), galley, theme.text);
}

fn section_heading_flow(ui: &mut egui::Ui, title: &str, theme: &Theme) -> Rect {
    let title = i18n::t(title);
    // Go sectionTitle: drawText(size 52, heading) in flow.
    let w = ui.available_width().max(60.0);
    let font = widgets::heading_font(52.0);
    let galley = ui.painter().layout(title.to_string(), font, theme.text, w);
    let h = galley.size().y;
    let (_, r) = ui.allocate_space(Vec2::new(w, h));
    ui.painter()
        .with_clip_rect(r.expand2(Vec2::new(0.0, 8.0)))
        .galley(r.left_top(), galley, theme.text);
    r
}

fn auto_button_w(label: &str, icon: bool) -> f32 {
    let label = i18n::t(label);
    let mut base = label.chars().count() as f32 * 8.0 + 28.0;
    if icon {
        base += 22.0;
    }
    base.max(56.0)
}

/// Shows the current status note inside a scoped settings card. Scope and
/// severity come from the typed note metadata, never from its localized text.
fn show_filtered_note(app: &App, ui: &mut egui::Ui, scope: NoteScope, fallback_color: Color32) {
    let n = app.note.trim();
    if n.is_empty() || app.note_scope != scope {
        return;
    }
    let color = match app.note_level {
        NoteLevel::Error => ERR_COLOR,
        NoteLevel::Success => OK_COLOR,
        NoteLevel::Info => fallback_color,
    };
    note_block_raw(ui, n, color, 12.0);
}

// ---------------------------------------------------------------------------
// Settings root
// ---------------------------------------------------------------------------

fn draw_settings(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    let theme = app.theme();
    let body = page_inset_rect(rect);
    if body.width() < 100.0 || body.height() < 70.0 {
        return;
    }

    if app.ui.settings_pane.is_empty()
        || !SETTINGS_PANES
            .iter()
            .any(|p| p.0 == app.ui.settings_pane.as_str())
    {
        app.ui.settings_pane = "servers".to_string();
    }

    let mut nav_w = if body.width() < 620.0 { 76.0 } else { 230.0 };
    if nav_w > body.width() / 2.0 {
        nav_w = body.width() / 2.0;
    }
    let compact = nav_w < 120.0;
    let nav_rect = Rect::from_min_size(body.min, Vec2::new(nav_w, body.height()));

    // Sidebar background + separator
    {
        let p = ui.painter().clone();
        theme::fill_rect(&p, nav_rect, theme::surface_alpha(&theme, 0x08));
        theme::fill_rect(
            &p,
            Rect::from_min_max(
                Pos2::new(nav_rect.right(), nav_rect.top()),
                Pos2::new(nav_rect.right() + 1.0, nav_rect.bottom()),
            ),
            theme::surface_alpha(&theme, 0x16),
        );
    }

    // Sidebar title
    if compact {
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            Rect::from_min_size(
                Pos2::new(nav_rect.left(), nav_rect.top() + 10.0),
                Vec2::new(nav_w, 42.0),
            ),
            "gear",
            18.0,
            IconColor::Custom(theme.text),
        );
    } else {
        widgets::paint_text(
            ui,
            Rect::from_min_size(
                Pos2::new(nav_rect.left() + 18.0, nav_rect.top() + 8.0),
                Vec2::new((nav_w - 30.0).max(40.0), 56.0),
            ),
            i18n::t("Settings"),
            widgets::heading_font(38.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
    }
    let title_h = if compact { 56.0 } else { 70.0 };
    let nav_top = nav_rect.top() + title_h;
    let nav_h = (nav_rect.bottom() - nav_top - 6.0).max(40.0);
    let nav_list_rect =
        Rect::from_min_size(Pos2::new(nav_rect.left(), nav_top), Vec2::new(nav_w, nav_h));

    in_clip_bleed(ui, nav_list_rect, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("settings:nav:scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // Go scrollArea reserves an 8px bar + 6px gutter on the right.
                ui.set_max_width((ui.available_width() - 24.0).max(40.0));
                let cw = ui.available_width().max(40.0);
                let row_h = 34.0_f32;
                let gap = 2.0_f32;
                let pad_x = if compact { 6.0_f32 } else { 10.0_f32 };
                ui.allocate_space(Vec2::new(cw, 4.0));
                for (idx, (id, label, icon)) in SETTINGS_PANES.iter().enumerate() {
                    let (_, slot) = ui.allocate_space(Vec2::new(cw, row_h));
                    let r = Rect::from_min_max(
                        Pos2::new(slot.left() + pad_x, slot.top()),
                        Pos2::new(slot.right() - pad_x, slot.bottom()),
                    );
                    let active = app.ui.settings_pane.as_str() == *id;
                    let resp = ui.interact(
                        r,
                        ui.make_persistent_id(("settings_nav", *id)),
                        Sense::click(),
                    );
                    let p = ui.painter().clone();
                    if active {
                        theme::fill_rrect(&p, r, 9.0, theme.accent);
                    } else {
                        let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
                        if ht > 0.001 {
                            theme::fill_rrect(&p, r, 9.0, theme::hover_alpha(&theme, (0x14 as f32 * ht).round() as u8));
                        }
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if compact {
                        let tint = if active {
                            IconColor::Custom(theme.accent_fg)
                        } else {
                            IconColor::Custom(theme.accent)
                        };
                        widgets::paint_icon_centered(ui, &mut app.images, r, *icon, 16.0, tint);
                    } else {
                        let ir = Rect::from_center_size(
                            Pos2::new(r.left() + 20.0, r.center().y),
                            Vec2::splat(16.0),
                        );
                        let tint = if active {
                            IconColor::Custom(theme.accent_fg)
                        } else {
                            IconColor::Custom(theme.accent)
                        };
                        widgets::paint_icon_centered(ui, &mut app.images, ir, *icon, 16.0, tint);
                        let tcol = if active { theme.accent_fg } else { theme.text };
                        widgets::paint_text(
                            ui,
                            Rect::from_min_max(
                                Pos2::new(r.left() + 38.0, r.top()),
                                Pos2::new(r.right() - 8.0, r.bottom()),
                            ),
                            i18n::t(label),
                            widgets::font(14.0),
                            tcol,
                            Align2::LEFT_CENTER,
                            true,
                        );
                    }
                    if resp.clicked() && !active {
                        app.ui.settings_pane = (*id).to_string();
                        app.ui.settings_delete_downloads_confirm = false;
                        app.ui.settings_clear_cache_confirm = false;
                        app.ui.settings_cache_cleared = false;
                        app.ui.settings_logout_confirm = false;
                        app.ui.settings_genre_picker_open = false;
                        app.ui.settings_copied = false;
                        app.ui.settings_lastfm_editing = false;
                    }
                    let spacer = if idx + 1 < SETTINGS_PANES.len() {
                        gap
                    } else {
                        4.0
                    };
                    ui.allocate_space(Vec2::new(cw, spacer));
                }
            });
    });

    // Pane content
    let content_rect =
        Rect::from_min_max(Pos2::new(body.left() + nav_w + 1.0, body.top()), body.max);
    let pane_rect = Rect::from_min_max(
        Pos2::new(content_rect.left() + 22.0, content_rect.top() + 6.0),
        Pos2::new(content_rect.right() - 24.0, content_rect.bottom() - 28.0),
    );
    if pane_rect.width() < 80.0 || pane_rect.height() < 40.0 {
        return;
    }
    let pane = app.ui.settings_pane.clone();
    // Keep the pane content width unchanged but extend the ScrollArea's outer
    // rect to the page/viewport right edge so its floating scrollbar sits
    // flush against the window edge like the library pages.
    let pane_scroll_rect = Rect::from_min_max(
        pane_rect.min,
        Pos2::new(rect.right().max(pane_rect.left()), pane_rect.max.y),
    );
    let pane_content_w = (pane_rect.width() - 24.0).max(60.0);
    let changed = in_clip_bleed(ui, pane_scroll_rect, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(format!("settings:pane:{}", pane))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // Go scrollArea reserves an 8px bar + 6px gutter on the right.
                ui.set_max_width(pane_content_w);
                match pane.as_str() {
                    "playback" => pane_playback(app, ui, &theme),
                    "lyrics" => pane_lyrics(app, ui, &theme),
                    "library" => pane_library(app, ui, &theme),
                    "home" => pane_home(app, ui, &theme),
                    "downloads" => pane_settings_downloads(app, ui, &theme),
                    "made" => pane_made(app, ui, &theme),
                    "lastfm" => pane_lastfm(app, ui, &theme),
                    "radar" => pane_radar(app, ui, &theme),
                    "appearance" => pane_appearance(app, ui, &theme),
                    "translation" => pane_translation(app, ui, &theme),
                    "developer" => pane_developer(app, ui, &theme),
                    "about" => pane_about(app, ui, &theme),
                    _ => pane_servers(app, ui, &theme),
                }
            })
            .inner
    });
    if changed {
        app.persist_config();
    }
}

// ---------------------------------------------------------------------------
// 1. Servers
// ---------------------------------------------------------------------------

fn pane_servers(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    pane_heading(ui, "Servers", theme);
    vspace(ui, 14.0);

    let mut edit_id = temp_string(ui, "settings.server.edit_id");
    let connecting_label = i18n::t("Connecting to server...");
    let mut note = temp_string(ui, "settings.server.note");
    let note_at_save = temp_string(ui, "settings.server.note_at_save");
    // Only hand off the local "Connecting..." form state once the async
    // connection produces a new status; all other app notes belong to their
    // own pane and must not leak into this form.
    if note == connecting_label && app.note != note_at_save && !app.connecting {
        note = app.note.clone();
        set_temp_string(ui, "settings.server.note", note.clone());
    }

    let servers = app.cfg.servers.clone();
    let current = app.cfg.current_server.clone();
    let mut use_request: Option<String> = None;
    let mut edit_request: Option<String> = None;
    card(ui, theme, Some("Saved Servers"), |ui| {
        if servers.is_empty() {
            note_block(ui, "No servers configured yet.", theme.text_dim, 12.0);
            return;
        }
        let w = ui.available_width().max(180.0);
        let row_h = 54.0_f32;
        let (_, list_rect) = ui.allocate_space(Vec2::new(w, servers.len() as f32 * row_h));
        for (i, s) in servers.iter().enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(list_rect.left(), list_rect.top() + i as f32 * row_h),
                Vec2::new(w, row_h),
            );
            let mut text_right = w - 156.0;
            if text_right < 100.0 {
                text_right = w;
            }
            let name = s.display_name();
            let sub = format!("{}  /  {}", s.url, s.username);
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(row.left() + 6.0, row.top() + 6.0),
                    Pos2::new(row.left() + text_right, row.top() + 28.0),
                ),
                &name,
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(row.left() + 6.0, row.top() + 26.0),
                    Pos2::new(row.left() + text_right, row.top() + 46.0),
                ),
                &sub,
                widgets::font(12.0),
                theme.muted,
                Align2::LEFT_CENTER,
                true,
            );
            let use_r = Rect::from_min_size(
                Pos2::new(row.right() - 150.0, row.center().y - 16.0),
                Vec2::new(68.0, 32.0),
            );
            let edit_r = Rect::from_min_size(
                Pos2::new(row.right() - 76.0, row.center().y - 16.0),
                Vec2::new(72.0, 32.0),
            );
            if s.id == current {
                widgets::paint_text(
                    ui,
                    use_r,
                    i18n::t("Active"),
                    widgets::font(12.0),
                    theme.accent,
                    Align2::CENTER_CENTER,
                    true,
                );
            } else {
                let key = format!("settings:servers:use:{}:{}", i, s.id);
                if button_at_size(
                    ui,
                    use_r,
                    &key,
                    "Use",
                    None,
                    BtnKind::Flat,
                    true,
                    &mut app.images,
                    theme,
                    13.0,
                ) {
                    use_request = Some(s.id.clone());
                }
            }
            let edit_key = format!("settings:servers:edit:{}:{}", i, s.id);
            if button_at_size(
                ui,
                edit_r,
                &edit_key,
                "Edit",
                None,
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
                13.0,
            ) {
                edit_request = Some(s.id.clone());
            }
        }
    });
    if let Some(id) = use_request {
        app.use_server(&id);
    }
    if let Some(id) = edit_request {
        if let Some(srv) = app.cfg.servers.iter().find(|x| x.id == id).cloned() {
            let name = if srv.friendly_name == "Server" {
                String::new()
            } else {
                srv.friendly_name.clone()
            };
            let pass = app
                .secrets
                .get(&id)
                .map(|s| s.password.clone())
                .unwrap_or_default();
            edit_id = id.clone();
            note.clear();
            ui.data_mut(|d| {
                d.insert_temp(egui::Id::new("aura_server_delete_confirm"), false);
            });
            set_temp_string(ui, "settings.server.edit_id", edit_id.clone());
            set_temp_string(ui, "settings.server.note", String::new());
            set_temp_string(ui, "settings.server.note_at_save", String::new());
            set_temp_string(ui, "settings.server.name", name);
            set_temp_string(ui, "settings.server.url", srv.url);
            set_temp_string(ui, "settings.server.user", srv.username);
            set_temp_string(ui, "settings.server.pass", pass);
        }
    }
    vspace(ui, 14.0);

    let form_title = if edit_id.is_empty() {
        "Add server"
    } else {
        "Edit server"
    };
    let form_note = temp_string(ui, "settings.server.note");
    let form_note_color = if !form_note.is_empty() && form_note == app.note.trim() {
        match app.note_level {
            NoteLevel::Error => ERR_COLOR,
            NoteLevel::Success => OK_COLOR,
            NoteLevel::Info => theme.muted,
        }
    } else {
        theme.muted
    };
    let delete_confirm_id = egui::Id::new("aura_server_delete_confirm");
    let mut delete_confirm = ui
        .data(|d| d.get_temp::<bool>(delete_confirm_id))
        .unwrap_or(false);
    if edit_id.is_empty() {
        delete_confirm = false;
    }
    let mut do_save = false;
    let mut do_cancel = false;
    let mut do_ping = false;
    let mut do_delete = false;
    card(ui, theme, Some(form_title), |ui| {
        let mut name = temp_string(ui, "settings.server.name");
        let mut url = temp_string(ui, "settings.server.url");
        let mut user = temp_string(ui, "settings.server.user");
        let mut pass = temp_string(ui, "settings.server.pass");
        let r = field_row(
            ui,
            "settings.server.name",
            "Server name",
            &mut name,
            "Friendly name",
            false,
            theme,
        );
        if r.changed() {
            set_temp_string(ui, "settings.server.name", name.clone());
        }
        let r = field_row(
            ui,
            "settings.server.url",
            "Server URL",
            &mut url,
            "https://music.example.com",
            false,
            theme,
        );
        if r.changed() {
            set_temp_string(ui, "settings.server.url", url.clone());
        }
        let r = field_row(
            ui,
            "settings.server.user",
            "Username",
            &mut user,
            "Username",
            false,
            theme,
        );
        if r.changed() {
            set_temp_string(ui, "settings.server.user", user.clone());
        }
        let r = field_row(
            ui,
            "settings.server.pass",
            "Password",
            &mut pass,
            "Password",
            true,
            theme,
        );
        if r.changed() {
            set_temp_string(ui, "settings.server.pass", pass.clone());
        }
        let w = ui.available_width().max(140.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let save_w = auto_button_w("Save server", false);
        let save_r = Rect::from_min_size(ar.min, Vec2::new(save_w, 36.0));
        if button_at_size(
            ui,
            save_r,
            "settings:servers:save",
            "Save server",
            None,
            BtnKind::Accent,
            true,
            &mut app.images,
            theme,
            13.0,
        ) {
            do_save = true;
        }
        if !edit_id.is_empty() {
            let cancel_w = auto_button_w("Cancel", false);
            let cancel_r = Rect::from_min_size(
                Pos2::new(save_r.right() + 10.0, ar.top()),
                Vec2::new(cancel_w, 36.0),
            );
            if button_at_size(
                ui,
                cancel_r,
                "settings:servers:cancel",
                "Cancel",
                None,
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
                13.0,
            ) {
                do_cancel = true;
            }
            let ping_w = auto_button_w("Ping", false);
            let ping_r = Rect::from_min_size(
                Pos2::new(cancel_r.right() + 10.0, ar.top()),
                Vec2::new(ping_w, 36.0),
            );
            if button_at_size(
                ui,
                ping_r,
                "settings:servers:ping",
                "Ping",
                None,
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
                13.0,
            ) {
                do_ping = true;
            }
            let del_label = if delete_confirm { "Confirm?" } else { "Delete" };
            let del_r = Rect::from_min_size(
                Pos2::new(ping_r.right() + 10.0, ar.top()),
                Vec2::new(auto_button_w(del_label, false), 36.0),
            );
            if button_at_size(
                ui,
                del_r,
                "settings:servers:delete",
                del_label,
                None,
                BtnKind::Destructive,
                true,
                &mut app.images,
                theme,
                13.0,
            ) {
                if delete_confirm {
                    do_delete = true;
                } else {
                    ui.data_mut(|d| d.insert_temp(delete_confirm_id, true));
                }
            }
        }
        if !form_note.is_empty() {
            note_block_raw(ui, &form_note, form_note_color, 12.0);
        }
    });
    if do_save {
        let name = temp_string(ui, "settings.server.name");
        let raw_url = temp_string(ui, "settings.server.url");
        let user = temp_string(ui, "settings.server.user");
        let pass = temp_string(ui, "settings.server.pass");
        let cur_edit = temp_string(ui, "settings.server.edit_id");
        let url_trim = raw_url.trim().to_string();
        let user_trim = user.trim().to_string();
        if url_trim.is_empty() || user_trim.is_empty() {
            let msg = i18n::t("Server URL and username are required.").to_string();
            app.set_note_error(msg.clone());
            set_temp_string(ui, "settings.server.note", msg);
            set_temp_string(ui, "settings.server.note_at_save", app.note.clone());
        } else if cur_edit.is_empty() {
            app.save_new_server(url_trim, user_trim, pass, name.trim());
            let after = app.note.clone();
            set_temp_string(ui, "settings.server.note_at_save", after.clone());
            if app.connecting {
                set_temp_string(ui, "settings.server.note", connecting_label.to_string());
            } else {
                set_temp_string(ui, "settings.server.note", after);
            }
            set_temp_string(ui, "settings.server.name", String::new());
            set_temp_string(ui, "settings.server.url", String::new());
            set_temp_string(ui, "settings.server.user", String::new());
            set_temp_string(ui, "settings.server.pass", String::new());
        } else {
            let url = if url_trim.starts_with("http://") || url_trim.starts_with("https://") {
                url_trim
            } else {
                format!("http://{}", url_trim)
            };
            if let Some(srv) = app.cfg.servers.iter_mut().find(|x| x.id == cur_edit) {
                srv.url = url;
                srv.friendly_name = name.trim().to_string();
                srv.username = user_trim;
            }
            app.secrets.entry(cur_edit.clone()).or_default().password = pass;
            app.persist_config();
            let active = app.cfg.current_server == cur_edit;
            set_temp_string(ui, "settings.server.edit_id", String::new());
            set_temp_string(ui, "settings.server.name", String::new());
            set_temp_string(ui, "settings.server.url", String::new());
            set_temp_string(ui, "settings.server.user", String::new());
            set_temp_string(ui, "settings.server.pass", String::new());
            if active {
                app.refresh_server();
                set_temp_string(ui, "settings.server.note", connecting_label.to_string());
                set_temp_string(ui, "settings.server.note_at_save", app.note.clone());
            } else {
                set_temp_string(ui, "settings.server.note", String::new());
                set_temp_string(ui, "settings.server.note_at_save", app.note.clone());
            }
        }
    }
    if do_ping {
        let id = edit_id.clone();
        if !id.is_empty() {
            app.ping_server(&id);
        }
    }
    if do_delete {
        let del_id = edit_id.clone();
        let was_current = app.cfg.current_server == del_id;
        app.cfg.servers.retain(|x| x.id != del_id);
        if was_current {
            app.cfg.current_server = app
                .cfg
                .servers
                .first()
                .map(|x| x.id.clone())
                .unwrap_or_default();
        }
        app.secrets.remove(&del_id);
        app.persist_config();
        ui.data_mut(|d| d.insert_temp(delete_confirm_id, false));
        set_temp_string(ui, "settings.server.edit_id", String::new());
        set_temp_string(ui, "settings.server.note", String::new());
        set_temp_string(ui, "settings.server.note_at_save", String::new());
        set_temp_string(ui, "settings.server.name", String::new());
        set_temp_string(ui, "settings.server.url", String::new());
        set_temp_string(ui, "settings.server.user", String::new());
        set_temp_string(ui, "settings.server.pass", String::new());
        if was_current && !app.cfg.current_server.is_empty() {
            app.refresh_server();
        }
    }
    if do_cancel {
        ui.data_mut(|d| d.insert_temp(delete_confirm_id, false));
        set_temp_string(ui, "settings.server.edit_id", String::new());
        set_temp_string(ui, "settings.server.note", String::new());
        set_temp_string(ui, "settings.server.note_at_save", String::new());
        set_temp_string(ui, "settings.server.name", String::new());
        set_temp_string(ui, "settings.server.url", String::new());
        set_temp_string(ui, "settings.server.user", String::new());
        set_temp_string(ui, "settings.server.pass", String::new());
    }
    vspace(ui, 14.0);
    // A later frame may pick up the "Connecting..." note that was just set.
    let _ = note;
    false
}

// ---------------------------------------------------------------------------
// 2. Playback
// ---------------------------------------------------------------------------

fn nearest_crossfade(sec: i32) -> i32 {
    [3, 6, 9, 12]
        .iter()
        .copied()
        .min_by_key(|o| (sec - *o).abs())
        .unwrap_or(3)
}

fn nearest_threshold_percent(v: f64) -> &'static str {
    let mut best = "50";
    let mut best_diff = f64::MAX;
    for (label, val) in [("50", 0.5_f64), ("75", 0.75), ("90", 0.9)] {
        let d = (v - val).abs();
        if d < best_diff {
            best_diff = d;
            best = label;
        }
    }
    best
}

fn eq_preset_bands(preset: &str) -> [f64; 5] {
    match preset.trim().to_ascii_lowercase().as_str() {
        "bass boost" => [10.0, 7.0, 0.0, -1.0, -2.0],
        "treble boost" => [-2.0, -1.0, 0.0, 7.0, 10.0],
        "vocal" => [-4.0, 0.0, 8.0, 6.0, 2.0],
        "rock" => [8.0, 4.0, -2.0, 6.0, 8.0],
        "pop" => [-2.0, 4.0, 8.0, 4.0, -2.0],
        "jazz" => [6.0, 2.0, -2.0, 2.0, 6.0],
        "electronic" => [10.0, 6.0, 0.0, 4.0, 8.0],
        "classical" => [6.0, 2.0, 0.0, 2.0, 6.0],
        "hip-hop" => [10.0, 8.0, 2.0, 0.0, 4.0],
        "r&b" => [6.0, 10.0, 4.0, -2.0, 2.0],
        "acoustic" => [4.0, 2.0, 0.0, 4.0, 4.0],
        "late night" => [6.0, 4.0, 2.0, 0.0, -2.0],
        "loudness" => [8.0, 4.0, -4.0, 4.0, 2.0],
        "small speakers" => [10.0, 8.0, 4.0, 2.0, 4.0],
        _ => [0.0; 5],
    }
}

fn eq_effective_bands(preset: &str, custom: &[f64]) -> [f64; 5] {
    if preset.trim().eq_ignore_ascii_case("custom") {
        let mut out = [0.0; 5];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = custom.get(i).copied().unwrap_or(0.0).clamp(-12.0, 12.0);
        }
        out
    } else {
        eq_preset_bands(preset)
    }
}

fn eq_preset_grid(
    ui: &mut egui::Ui,
    key_prefix: &str,
    selected: &str,
    theme: &Theme,
) -> Option<String> {
    let w = ui.available_width().max(120.0);
    let cols: usize = if w < 420.0 {
        2
    } else if w < 620.0 {
        3
    } else {
        4
    };
    let gap = 8.0_f32;
    let row_h = 34.0_f32;
    let col_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
    let rows = (EQ_PRESET_NAMES.len() + cols - 1) / cols;
    let total_h = rows as f32 * row_h + (rows.saturating_sub(1)) as f32 * gap;
    let (_, area) = ui.allocate_space(Vec2::new(w, total_h));
    let mut picked: Option<String> = None;
    for (i, name) in EQ_PRESET_NAMES.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let r = Rect::from_min_size(
            Pos2::new(
                area.left() + col as f32 * (col_w + gap),
                area.top() + row as f32 * (row_h + gap),
            ),
            Vec2::new(col_w, row_h),
        );
        let active = name.eq_ignore_ascii_case(selected);
        let key = format!("{}:{}", key_prefix, i);
        if chip_at(ui, r, &key, name, active, theme) {
            picked = Some((*name).to_string());
        }
    }
    picked
}

fn format_db(g: f64) -> String {
    if g.abs() < 1e-9 {
        return i18n::t("0 dB").to_string();
    }
    let sign = if g < 0.0 { "−" } else { "+" };
    let a = g.abs();
    let whole = a.floor() as i32;
    let frac = ((a - whole as f64) * 10.0).round() as i32;
    if frac == 0 {
        i18n::tf("{} dB", &[&format!("{}{}", sign, whole)])
    } else {
        i18n::tf("{} dB", &[&format!("{}{}.{}", sign, whole, frac)])
    }
}

/// Five vertical EQ faders. Returns `(new_gains, drag_finished)` when the user
/// interacts with a band.
fn eq_faders_ui(
    ui: &mut egui::Ui,
    key_prefix: &str,
    gains: [f64; 5],
    theme: &Theme,
) -> Option<([f64; 5], bool)> {
    let w = ui.available_width().max(140.0);
    let value_h = 18.0_f32;
    let gap = 6.0_f32;
    let fader_h = 150.0_f32;
    let label_gap = 4.0_f32;
    let label_h = 16.0_f32;
    let total_h = value_h + gap + fader_h + label_gap + label_h;
    let (_, area) = ui.allocate_space(Vec2::new(w, total_h));
    let col_w = w / 5.0;
    let fader_top = area.top() + value_h + gap;
    let p = ui.painter().clone();
    let zero_all_y = fader_top + fader_h / 2.0;
    p.line_segment(
        [
            Pos2::new(area.left(), zero_all_y),
            Pos2::new(area.right(), zero_all_y),
        ],
        Stroke::new(1.0, theme::surface_alpha(theme, 0x18)),
    );
    let labels = ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"];
    let mut out = gains;
    let mut any_changed = false;
    let mut finished = false;
    let pad = 10.0_f32;
    for i in 0..5 {
        let col = Rect::from_min_size(
            Pos2::new(area.left() + col_w * i as f32, area.top()),
            Vec2::new(col_w, total_h),
        );
        let fader_rect =
            Rect::from_min_size(Pos2::new(col.left(), fader_top), Vec2::new(col_w, fader_h));
        let val = out[i];
        let vcol = if val != 0.0 { theme.text } else { theme.muted };
        widgets::paint_text(
            ui,
            Rect::from_min_size(col.min, Vec2::new(col_w, value_h)),
            &format_db(val),
            widgets::font(11.0),
            vcol,
            Align2::CENTER_CENTER,
            false,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_size(
                Pos2::new(col.left(), col.bottom() - label_h),
                Vec2::new(col_w, label_h),
            ),
            labels[i],
            widgets::font(11.0),
            theme.muted,
            Align2::CENTER_CENTER,
            false,
        );
        let resp = ui.interact(
            fader_rect,
            ui.make_persistent_id(("eqfader", key_prefix, i)),
            Sense::click_and_drag(),
        );
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut gain = val;
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
                let frac = 1.0
                    - ((pos.y - (fader_rect.top() + pad)) / (fader_rect.height() - 2.0 * pad))
                        .clamp(0.0, 1.0);
                let raw = (-12.0 + frac * 24.0) as f64;
                gain = (raw * 2.0).round() / 2.0;
                if (gain - val).abs() > 1e-6 {
                    out[i] = gain;
                    any_changed = true;
                }
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            finished = true;
        }
        let cx = fader_rect.center().x;
        let track_w = 4.0_f32;
        let track = Rect::from_min_max(
            Pos2::new(cx - track_w / 2.0, fader_rect.top() + pad),
            Pos2::new(cx + track_w / 2.0, fader_rect.bottom() - pad),
        );
        theme::fill_rrect(&p, track, 2.0, theme.track_bg);
        let usable = fader_rect.height() - 2.0 * pad;
        let y_for = |g: f64| -> f32 {
            let frac = ((g + 12.0) / 24.0).clamp(0.0, 1.0) as f32;
            fader_rect.top() + pad + (1.0 - frac) * usable
        };
        let zero_y = fader_rect.top() + pad + 0.5 * usable;
        let knob_y = y_for(gain);
        if gain.abs() > 1e-6 {
            let (top, bot) = if zero_y < knob_y {
                (zero_y, knob_y)
            } else {
                (knob_y, zero_y)
            };
            theme::fill_rrect(
                &p,
                Rect::from_min_max(
                    Pos2::new(cx - track_w / 2.0, top),
                    Pos2::new(cx + track_w / 2.0, bot),
                ),
                2.0,
                theme::with_alpha(theme.accent, 0xF0),
            );
        }
        let knob_r = 7.0_f32;
        p.circle_filled(
            Pos2::new(cx, knob_y + 1.0),
            knob_r + 2.0,
            Color32::from_black_alpha(0x40),
        );
        p.circle_filled(
            Pos2::new(cx, knob_y),
            knob_r,
            Color32::from_rgb(0xF7, 0xF7, 0xFA),
        );
        p.circle_stroke(
            Pos2::new(cx, knob_y),
            knob_r,
            Stroke::new(1.5, theme.accent),
        );
    }
    if any_changed || finished {
        Some((out, finished))
    } else {
        None
    }
}

fn pane_playback(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Playback", theme);
    vspace(ui, 14.0);

    card(ui, theme, Some("Streaming Quality"), |ui| {
        let opts = [
            ("low", "Low", "128 kbps"),
            ("medium", "Medium", "192 kbps"),
            ("high", "High", "320 kbps"),
            ("lossless", "Lossless", "Original"),
        ];
        for (val, title, detail) in opts {
            let selected = app.cfg.stream_quality.eq_ignore_ascii_case(val);
            if select_row(ui, title, detail, selected, theme) && !selected {
                let (q, br) = normalize_stream_quality(val);
                app.cfg.stream_quality = q.to_string();
                app.cfg.max_bitrate = br;
                dirty = true;
            }
        }
        note_block(ui, "Higher quality uses more bandwidth.", theme.muted, 12.0);
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Sound"), |ui| {
        if toggle_row(
            ui,
            "ReplayGain",
            "Every song at the same loudness",
            app.cfg.replay_gain,
            theme,
        ) {
            app.cfg.replay_gain = !app.cfg.replay_gain;
            dirty = true;
        }
        let cross_sec = if app.cfg.crossfade {
            nearest_crossfade(app.cfg.crossfade_sec)
        } else {
            0
        };
        let sel = cross_sec.to_string();
        let cross_opts = [
            ("0", "Off"),
            ("3", "3 s"),
            ("6", "6 s"),
            ("9", "9 s"),
            ("12", "12 s"),
        ];
        if let Some(v) = choice_row(
            ui,
            "pb:crossfade",
            "Crossfade",
            "Smoothly blend one song into the next.",
            &cross_opts,
            &sel,
            theme,
        ) {
            let sec: i32 = v.parse().unwrap_or(0);
            if sec <= 0 {
                app.cfg.crossfade = false;
            } else {
                app.cfg.crossfade = true;
                app.cfg.crossfade_sec = sec;
            }
            dirty = true;
        }
        let fade = app.cfg.fade_ms;
        if let Some(v) = spin_row(
            ui,
            "pb:fade",
            "Play/pause fade (ms)",
            fade,
            0,
            1000,
            10,
            theme,
            &mut app.images,
        ) {
            app.cfg.fade_ms = v;
            dirty = true;
        }
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Equalizer"), |ui| {
        note_block(
            ui,
            "Five bands from 60 Hz to 14 kHz. Changes apply instantly.",
            theme.muted,
            12.0,
        );
        let cur_preset = app.cfg.eq_preset.clone();
        if let Some(preset) = eq_preset_grid(ui, "pb:eq", &cur_preset, theme) {
            app.cfg.eq_preset = preset.clone();
            app.ui.eq_preset = preset.clone();
            let bands = eq_preset_bands(&preset);
            app.ui.eq_faders =
                std::array::from_fn(|i| ((bands[i] + 12.0) / 24.0).clamp(0.0, 1.0) as f32);
            dirty = true;
        }
        let gains = eq_effective_bands(&app.cfg.eq_preset, &app.cfg.eq_custom_bands);
        if let Some((new_gains, finished)) = eq_faders_ui(ui, "pb:eq", gains, theme) {
            app.cfg.eq_custom_bands = new_gains.to_vec();
            app.cfg.eq_preset = "Custom".to_string();
            app.ui.eq_preset = "Custom".to_string();
            app.ui.eq_faders =
                std::array::from_fn(|i| ((new_gains[i] + 12.0) / 24.0).clamp(0.0, 1.0) as f32);
            dirty |= finished;
        }
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Scrobble"), |ui| {
        if toggle_row(
            ui,
            "Scrobble Plays",
            "Send the songs you listen to back to your server",
            app.cfg.scrobble_enabled,
            theme,
        ) {
            app.cfg.scrobble_enabled = !app.cfg.scrobble_enabled;
            dirty = true;
        }
        if app.cfg.scrobble_enabled {
            let sel = nearest_threshold_percent(app.cfg.scrobble_threshold).to_string();
            let opts = [("50", "50%"), ("75", "75%"), ("90", "90%")];
            if let Some(v) = choice_row(
                ui,
                "pb:scrobble",
                "Scrobble After",
                "How much of a song must play before it scrobbles.",
                &opts,
                &sel,
                theme,
            ) {
                if let Ok(n) = v.parse::<f64>() {
                    app.cfg.scrobble_threshold = n / 100.0;
                    dirty = true;
                }
            }
        }
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 3. Lyrics
// ---------------------------------------------------------------------------

fn pane_lyrics(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Lyrics", theme);
    vspace(ui, 14.0);

    card(ui, theme, Some("Lyrics"), |ui| {
        if toggle_row(
            ui,
            "Word-by-Word Lyrics",
            "Highlight each word as it is sung",
            app.cfg.beta_karaoke_lyrics,
            theme,
        ) {
            app.cfg.beta_karaoke_lyrics = !app.cfg.beta_karaoke_lyrics;
            dirty = true;
        }
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Lyrics Timing"), |ui| {
        let w = ui.available_width().max(160.0);
        let (_, row) = ui.allocate_space(Vec2::new(w, 56.0));
        let ctrl_w = 190.0_f32;
        let text_right = (row.right() - ctrl_w - 10.0).max(row.left() + 80.0);
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(row.left(), row.top() + 4.0),
                Pos2::new(text_right, row.bottom() - 18.0),
            ),
            i18n::t("Sync Offset"),
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(row.left(), row.bottom() - 22.0),
                Pos2::new(text_right, row.bottom() - 3.0),
            ),
            i18n::t("Shift lyrics earlier or later by 0.1 s."),
            widgets::font(12.0),
            theme.muted,
            Align2::LEFT_CENTER,
            true,
        );
        let ctrl = Rect::from_min_size(
            Pos2::new(row.right() - ctrl_w, row.center().y - 21.0),
            Vec2::new(ctrl_w, 42.0),
        );
        let btn_w = 34.0_f32;
        let btn_h = 30.0_f32;
        let minus_r = Rect::from_min_size(
            Pos2::new(ctrl.left(), ctrl.center().y - btn_h / 2.0),
            Vec2::new(btn_w, btn_h),
        );
        let plus_r = Rect::from_min_size(
            Pos2::new(ctrl.right() - btn_w, ctrl.center().y - btn_h / 2.0),
            Vec2::new(btn_w, btn_h),
        );
        let mut tenths = (app.cfg.lyrics_offset.clamp(-2.0, 2.0) * 10.0).round() as i32;
        let start_tenths = tenths;
        if button_at(
            ui,
            minus_r,
            "lyrics:off:minus",
            "−",
            None,
            BtnKind::Secondary,
            tenths > -20,
            &mut app.images,
            theme,
        ) {
            tenths = (tenths - 1).max(-20);
        }
        if button_at(
            ui,
            plus_r,
            "lyrics:off:plus",
            "+",
            None,
            BtnKind::Secondary,
            tenths < 20,
            &mut app.images,
            theme,
        ) {
            tenths = (tenths + 1).min(20);
        }
        let off_text = if tenths == 0 {
            i18n::t("In sync").to_string()
        } else {
            let val = format!("{:+.1}", tenths as f64 / 10.0).replace('-', "−");
            i18n::tf("{} s", &[&val])
        };
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(ctrl.left() + btn_w + 6.0, ctrl.top()),
                Pos2::new(ctrl.right() - btn_w - 6.0, ctrl.bottom()),
            ),
            &off_text,
            widgets::font(14.0),
            theme.text,
            Align2::CENTER_CENTER,
            true,
        );

        // Slider for the full -2..+2 s range.
        let (_, srow) = ui.allocate_space(Vec2::new(w, 34.0));
        let label_w = 110.0_f32;
        let srect = Rect::from_min_max(
            Pos2::new(srow.left() + label_w, srow.center().y - 12.0),
            Pos2::new(srow.right(), srow.center().y + 12.0),
        );
        widgets::paint_text(
            ui,
            Rect::from_min_size(srow.min, Vec2::new(label_w, 34.0)),
            i18n::t("Offset"),
            widgets::font(14.0),
            theme.text_dim,
            Align2::LEFT_CENTER,
            true,
        );
        let frac = ((tenths as f32 / 10.0) + 2.0) / 4.0;
        let srect_for_slider = srect.shrink2(Vec2::new(8.0, 0.0));
        if let Some(nf) = in_clip(ui, srect_for_slider, |ui| {
            widgets::draw_slider(ui, srect_for_slider, frac, theme, true)
        }) {
            tenths = (((nf as f64) * 4.0 - 2.0) * 10.0)
                .round()
                .clamp(-20.0, 20.0) as i32;
        }
        if tenths != start_tenths {
            app.cfg.lyrics_offset = tenths as f64 / 10.0;
            dirty = true;
        }
        note_block(
            ui,
            "Use − and + to align lyrics with the music.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Save Synced Lyrics to the Server"), |ui| {
        if toggle_row(
            ui,
            "Save to the Server",
            "Store synced lyrics in your File Browser server.",
            app.cfg.lyrics_server_enabled,
            theme,
        ) {
            app.cfg.lyrics_server_enabled = !app.cfg.lyrics_server_enabled;
            dirty = true;
        }
        if app.cfg.lyrics_server_enabled {
            let r = field_row(
                ui,
                "lyrics.addr",
                "File Browser",
                &mut app.cfg.lyrics_server_address,
                "https://music.example.com",
                false,
                theme,
            );
            if r.changed() {
                dirty = true;
            }
            let r = field_row(
                ui,
                "lyrics.user",
                "Username",
                &mut app.cfg.lyrics_server_user,
                "Username",
                false,
                theme,
            );
            if r.changed() {
                dirty = true;
            }
            let mut pass = app
                .secrets
                .entry("_app".to_string())
                .or_default()
                .lyrics_server_password
                .clone();
            let r = field_row(
                ui,
                "lyrics.pass",
                "Password",
                &mut pass,
                "Password",
                true,
                theme,
            );
            if r.changed() {
                app.secrets
                    .entry("_app".to_string())
                    .or_default()
                    .lyrics_server_password = pass.clone();
                dirty = true;
            }
            let w = ui.available_width().max(140.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let save_w = auto_button_w("Save", false);
            let save_r = Rect::from_min_size(ar.min, Vec2::new(save_w, 36.0));
            if button_at(
                ui,
                save_r,
                "lyrics:server:save",
                "Save",
                None,
                BtnKind::Accent,
                true,
                &mut app.images,
                theme,
            ) {
                dirty = true;
            }
            let test_label = if app.lyrics_server_testing { "Checking..." } else { "Test Sign-In" };
            let test_w = auto_button_w(test_label, false);
            let test_r = Rect::from_min_size(Pos2::new(save_r.right() + 8.0, ar.min.y), Vec2::new(test_w, 36.0));
            if button_at(
                ui,
                test_r,
                "lyrics:server:test",
                test_label,
                None,
                BtnKind::Secondary,
                !app.lyrics_server_testing,
                &mut app.images,
                theme,
            ) {
                dirty = true;
                app.persist_config();
                app.test_lyrics_server_signin();
            }
            if app.lyrics_server_testing {
                note_block(ui, "Checking...", theme.text_dim, 12.0);
            } else if app.lyrics_server_check_ok {
                let ok_col = Color32::from_rgb(0x32, 0xD7, 0x4B);
                note_block(ui, "File Browser accepted the sign-in.", ok_col, 12.0);
            } else if !app.lyrics_server_check_error.is_empty() {
                note_block_raw(ui, &app.lyrics_server_check_error, ERR_COLOR, 12.0);
            }
        }
        note_block(
            ui,
            "Synced lyrics are saved to your File Browser (Navidrome) server, so they are available on all your devices.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 4. Library
// ---------------------------------------------------------------------------

fn pane_library(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Library", theme);
    vspace(ui, 14.0);

    let folders = app.ui.music_folders.clone();
    let all_ids: Vec<i32> = folders.iter().map(|f| f.id).collect();
    let selected_ids = app.cfg.selected_music_folder_ids.clone();
    card(ui, theme, Some("Music Folders"), |ui| {
        if folders.len() > 1 {
            for f in folders.iter() {
                let selected = selected_ids.is_empty() || selected_ids.contains(&f.id);
                let title = if f.name.trim().is_empty() {
                    i18n::tf("Folder {}", &[&f.id.to_string()])
                } else {
                    f.name.clone()
                };
                if toggle_row_raw(ui, &title, "", selected, theme) {
                    let mut ids = selected_ids.clone();
                    if ids.is_empty() {
                        ids = all_ids.clone();
                    }
                    if selected {
                        ids.retain(|x| *x != f.id);
                    } else if !ids.contains(&f.id) {
                        ids.push(f.id);
                    }
                    if !ids.is_empty() {
                        if ids.len() == all_ids.len() {
                            ids.clear();
                        }
                        app.cfg.selected_music_folder_ids = ids;
                        dirty = true;
                    }
                }
            }
            note_block(
                ui,
                "Choose which music folders from your server Aurora should use.",
                theme.muted,
                12.0,
            );
        } else if folders.is_empty() {
            note_block(
                ui,
                "Music folders will appear here once your server library is loaded.",
                theme.text_dim,
                12.0,
            );
            if !selected_ids.is_empty() {
                let list = selected_ids
                    .iter()
                    .map(|i| i.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                note_block(
                    ui,
                    &i18n::tf("Saved folder filter: {}", &[&list]),
                    theme.muted,
                    12.0,
                );
                let w = ui.available_width().max(140.0);
                let (_, ar) = ui.allocate_space(Vec2::new(w, 34.0));
                let btn_r = Rect::from_min_size(ar.min, Vec2::new(150.0, 34.0));
                if button_at(
                    ui,
                    btn_r,
                    "library:folders:all",
                    "Use All Folders",
                    None,
                    BtnKind::Flat,
                    true,
                    &mut app.images,
                    theme,
                ) {
                    app.cfg.selected_music_folder_ids.clear();
                    dirty = true;
                }
            }
        } else {
            let name = if folders[0].name.trim().is_empty() {
                i18n::tf("Folder {}", &[&folders[0].id.to_string()])
            } else {
                folders[0].name.clone()
            };
            text_only_row(ui, &name, "Only music folder on this server", theme);
            note_block(
                ui,
                "Choose which music folders from your server Aurora should use.",
                theme.muted,
                12.0,
            );
        }
    });
    vspace(ui, 14.0);

    let lastfm_configured = !app.cfg.lastfm_username.trim().is_empty()
        && app
            .secrets
            .get("_app")
            .map(|s| !s.lastfm_api_key.trim().is_empty())
            .unwrap_or(false);
    card(ui, theme, Some("Wrapped"), |ui| {
        if toggle_row(
            ui,
            "Show on Home",
            "Show your year and month in music on the Home screen",
            app.cfg.wrapped_show_on_home,
            theme,
        ) {
            app.cfg.wrapped_show_on_home = !app.cfg.wrapped_show_on_home;
            dirty = true;
        }
        let note = if lastfm_configured {
            "Your year & month in music, including your Last.fm scrobbles. When shown on Home, it appears around the end of each period."
        } else {
            "Your year & month in music. Connect Last.fm above for full history, or it uses this device's play log. When shown on Home, it appears around the end of each period."
        };
        note_block(ui, note, theme.muted, 12.0);
    });
    vspace(ui, 14.0);

    card(ui, theme, None, |ui| {
        let w = ui.available_width().max(120.0);
        let (_, r) = ui.allocate_space(Vec2::new(w, 46.0));
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top()),
                Pos2::new(r.right(), r.top() + 26.0),
            ),
            i18n::t("Library Scan"),
            widgets::font(15.5),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top() + 22.0),
                Pos2::new(r.right(), r.top() + 46.0),
            ),
            i18n::t("Scan your server for new and changed music."),
            widgets::font(12.0),
            theme.text_dim,
            Align2::LEFT_CENTER,
            true,
        );
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let b1 = Rect::from_min_size(ar.min, Vec2::new(150.0, 36.0));
        let b2 = Rect::from_min_size(
            Pos2::new(ar.left() + 160.0, ar.top()),
            Vec2::new(150.0, 36.0),
        );
        if button_at(
            ui,
            b1,
            "library:refresh",
            "Refresh Server",
            None,
            BtnKind::Secondary,
            true,
            &mut app.images,
            theme,
        ) {
            app.refresh_server();
        }
        if button_at(
            ui,
            b2,
            "library:reload",
            "Reload Library",
            None,
            BtnKind::Accent,
            true,
            &mut app.images,
            theme,
        ) {
            app.reload_library();
        }
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 5. Home
// ---------------------------------------------------------------------------

fn default_home_sections() -> Vec<String> {
    [
        "favoriteArtists",
        "favoriteSongs",
        "recentlyAdded",
        "recentlyPlayed",
        "frequentlyPlayed",
        "randomAlbums",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

fn home_section_label(id: &str) -> &str {
    match id {
        "recentlyPlayed" => "Recently Played",
        "recentlyAdded" => "Recently Added",
        "frequentlyPlayed" => "Frequently Played",
        "randomAlbums" => "Random Albums",
        "favoriteSongs" => "Favorite Songs",
        "favoriteArtists" => "Favorite Artists",
        _ => id,
    }
}

fn pane_home(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Home", theme);
    vspace(ui, 14.0);

    card(ui, theme, Some("Home Screen"), |ui| {
        let style = {
            let s = app.cfg.home_title_style.trim().to_ascii_lowercase();
            if s.is_empty() {
                "server".to_string()
            } else {
                s
            }
        };
        let opts = [
            ("server", "Server"),
            ("home", "Home"),
            ("custom", "Custom"),
            ("none", "None"),
        ];
        if let Some(v) = choice_row(
            ui,
            "home:title",
            "Title",
            "What appears at the top of your Home screen.",
            &opts,
            &style,
            theme,
        ) {
            if !style.eq_ignore_ascii_case(&v) {
                app.cfg.home_title_style = v;
                dirty = true;
            }
        }
        if style == "custom" {
            let r = field_row(
                ui,
                "home.custom",
                "Your title",
                &mut app.cfg.home_custom_title,
                "Your title",
                false,
                theme,
            );
            if r.changed() {
                dirty = true;
            }
        }
        if toggle_row(
            ui,
            "Library Stats",
            "Show song, album and artist counts under the Home title",
            app.cfg.show_stats_on_home,
            theme,
        ) {
            app.cfg.show_stats_on_home = !app.cfg.show_stats_on_home;
            dirty = true;
        }
    });
    vspace(ui, 14.0);

    let order = if app.cfg.home_section_order.is_empty() {
        default_home_sections()
    } else {
        app.cfg.home_section_order.clone()
    };
    card(ui, theme, Some("Section Order"), |ui| {
        let w = ui.available_width().max(160.0);
        let (_, list_block) = ui.allocate_space(Vec2::new(w, order.len() as f32 * 40.0));
        for (idx, id) in order.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(list_block.left(), list_block.top() + idx as f32 * 40.0),
                Vec2::new(w, 40.0),
            );
            let btn_w = 54.0_f32;
            let btn_h = 30.0_f32;
            let down_r = Rect::from_min_size(
                Pos2::new(r.right() - btn_w, r.center().y - btn_h / 2.0),
                Vec2::new(btn_w, btn_h),
            );
            let up_r = Rect::from_min_size(
                Pos2::new(r.right() - btn_w * 2.0 - 8.0, r.center().y - btn_h / 2.0),
                Vec2::new(btn_w, btn_h),
            );
            let label_w = (up_r.left() - 8.0 - (r.left() + 4.0)).max(40.0);
            widgets::paint_text(
                ui,
                Rect::from_min_size(Pos2::new(r.left() + 4.0, r.top()), Vec2::new(label_w, 40.0)),
                i18n::t(home_section_label(id)),
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            let up_key = format!("home:up:{}", id);
            if button_at_size(
                ui,
                up_r,
                &up_key,
                "Up",
                None,
                BtnKind::Flat,
                idx > 0,
                &mut app.images,
                theme,
                12.0,
            ) {
                if app.cfg.home_section_order.is_empty() {
                    app.cfg.home_section_order = order.clone();
                }
                if idx > 0 && idx < app.cfg.home_section_order.len() {
                    app.cfg.home_section_order.swap(idx, idx - 1);
                    dirty = true;
                }
            }
            let down_key = format!("home:down:{}", id);
            if button_at_size(
                ui,
                down_r,
                &down_key,
                "Down",
                None,
                BtnKind::Flat,
                idx + 1 < order.len(),
                &mut app.images,
                theme,
                12.0,
            ) {
                if app.cfg.home_section_order.is_empty() {
                    app.cfg.home_section_order = order.clone();
                }
                if idx + 1 < app.cfg.home_section_order.len() {
                    app.cfg.home_section_order.swap(idx, idx + 1);
                    dirty = true;
                }
            }
        }
        let w = ui.available_width().max(140.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let reset_r = Rect::from_min_size(
            ar.min,
            Vec2::new(auto_button_w("Reset to Default", false), 36.0),
        );
        if button_at(
            ui,
            reset_r,
            "home:reset",
            "Reset to Default",
            None,
            BtnKind::Flat,
            true,
            &mut app.images,
            theme,
        ) {
            app.cfg.home_section_order = default_home_sections();
            dirty = true;
        }
        note_block(ui, "Move sections to reorder", theme.muted, 12.0);
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 6. Downloads (settings pane)
// ---------------------------------------------------------------------------

fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for ent in rd.flatten() {
            let p = ent.path();
            if let Ok(md) = ent.metadata() {
                if md.is_dir() {
                    total = total.saturating_add(dir_size(&p));
                } else {
                    total = total.saturating_add(md.len());
                }
            }
        }
    }
    total
}

fn downloads_dir_bytes(ui: &egui::Ui, dir: &std::path::Path) -> i64 {
    let now = ui.input(|i| i.time);
    let id = egui::Id::new("aura_cached_downloads_dir_bytes");
    if let Some((t, v)) = ui.data_mut(|d| d.get_temp::<(f64, i64)>(id)) {
        if now >= t && now - t < 2.0 {
            return v;
        }
    }
    let v = dir_size(dir).min(i64::MAX as u64) as i64;
    ui.data_mut(|d| d.insert_temp(id, (now, v)));
    v
}

fn cache_size_bytes_cached(ui: &egui::Ui, app: &App) -> i64 {
    let now = ui.input(|i| i.time);
    let id = egui::Id::new("aura_cached_cache_size_bytes");
    if let Some((t, v)) = ui.data(|d| d.get_temp::<(f64, i64)>(id)) {
        if now >= t && now - t < 60.0 {
            return v;
        }
    }
    let v = app.cache_size_bytes();
    ui.data_mut(|d| d.insert_temp(id, (now, v)));
    v
}

fn pane_settings_downloads(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Downloads", theme);
    vspace(ui, 14.0);

    let metas = load_downloads_meta(ui, &app.paths.downloads_dir);
    let mut meta_by_id: HashMap<String, DlMeta> = HashMap::new();
    for m in &metas {
        if !m.id.is_empty() {
            meta_by_id.insert(m.id.clone(), m.clone());
        }
        if !m.song_id.is_empty() {
            meta_by_id
                .entry(m.song_id.clone())
                .or_insert_with(|| m.clone());
        }
    }
    let suppress_fallback = ui
        .data(|d| d.get_temp::<bool>(egui::Id::new("aura_downloads_suppress_fallback")))
        .unwrap_or(false);
    let mut completed = 0usize;
    let mut storage: i64 = 0;
    let total = if suppress_fallback && app.downloads.is_empty() {
        0
    } else {
        app.downloads.len().max(metas.len())
    };
    if app.downloads.is_empty() && !metas.is_empty() && !suppress_fallback {
        for m in &metas {
            if m.status.eq_ignore_ascii_case("completed") {
                completed += 1;
                storage += if m.done_bytes > 0 {
                    m.done_bytes
                } else {
                    m.total_bytes
                };
            }
        }
    } else {
        for j in &app.downloads {
            if j.status.eq_ignore_ascii_case("completed") {
                completed += 1;
                if let Some(m) = dl_meta_for(&meta_by_id, &j.id, &j.song_id) {
                    storage += if m.done_bytes > 0 {
                        m.done_bytes
                    } else {
                        m.total_bytes
                    };
                }
            }
        }
    }
    if storage == 0 && completed > 0 {
        storage = downloads_dir_bytes(ui, &app.paths.downloads_dir);
    }
    card(ui, theme, Some("Download Settings"), |ui| {
        sub_label(ui, "Download Quality", theme);
        let opts = [
            ("low", "Low", "128 kbps"),
            ("medium", "Medium", "256 kbps"),
            ("high", "High", "320 kbps"),
            ("lossless", "Lossless", "Original"),
        ];
        for (val, title, detail) in opts {
            let selected = app.cfg.download_quality.eq_ignore_ascii_case(val);
            if select_row(ui, title, detail, selected, theme) && !selected {
                app.cfg.download_quality = normalize_download_quality(val).to_string();
                dirty = true;
            }
        }
        if toggle_row(
            ui,
            "Offline Mode",
            "Only play downloaded songs",
            app.cfg.offline_mode,
            theme,
        ) {
            app.cfg.offline_mode = !app.cfg.offline_mode;
            dirty = true;
        }
        value_row(ui, "Downloaded Songs", &format!("{}", completed), theme);
        value_row(ui, "Storage Used", &format_bytes(storage), theme);
        if total > 0 {
            let w = ui.available_width().max(140.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let confirming = app.ui.settings_delete_downloads_confirm;
            let label = if confirming { "Confirm?" } else { "Delete All" };
            let del_r = Rect::from_min_size(ar.min, Vec2::new(auto_button_w(label, false), 36.0));
            if button_at_size(
                ui,
                del_r,
                "settings:dl:delete-all",
                label,
                None,
                BtnKind::Destructive,
                true,
                &mut app.images,
                theme,
                13.0,
            ) {
                if confirming {
                    app.ui.settings_delete_downloads_confirm = false;
                    ui.data_mut(|d| {
                        d.insert_temp(egui::Id::new("aura_downloads_suppress_fallback"), true);
                    });
                    app.download_delete_all();
                } else {
                    app.ui.settings_delete_downloads_confirm = true;
                }
            }
        }
    });
    vspace(ui, 14.0);

    let cache_enabled = app.cfg.cache_enabled;
    let cache_bytes = if cache_enabled {
        cache_size_bytes_cached(ui, app)
    } else {
        0
    };
    card(ui, theme, Some("Storage & Cache"), |ui| {
        if toggle_row(
            ui,
            "Cache Enabled",
            "Keep covers and audio you have played for faster loading",
            app.cfg.cache_enabled,
            theme,
        ) {
            app.cfg.cache_enabled = !app.cfg.cache_enabled;
            dirty = true;
        }
        if cache_enabled {
            let max_mb = app.cfg.cache_max_size_mb;
            let w = ui.available_width().max(160.0);
            let (_, r) = ui.allocate_space(Vec2::new(w, 46.0));
            let plus_r = Rect::from_min_size(
                Pos2::new(r.right() - 36.0, r.center().y - 15.0),
                Vec2::new(36.0, 30.0),
            );
            let minus_r = Rect::from_min_size(
                Pos2::new(plus_r.left() - 8.0 - 36.0, r.center().y - 15.0),
                Vec2::new(36.0, 30.0),
            );
            let text_right = (minus_r.left() - 10.0).max(r.left() + 80.0);
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(r.left(), r.top()),
                    Pos2::new(text_right, r.bottom()),
                ),
                &i18n::tf("Max Cache: {} GB", &[&format!("{:.1}", max_mb as f64 / 1024.0)]),
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            if button_at(
                ui,
                minus_r,
                "settings:dl:cache-minus",
                "−",
                None,
                BtnKind::Secondary,
                max_mb > 512,
                &mut app.images,
                theme,
            ) {
                app.cfg.cache_max_size_mb = (max_mb - 512).max(512);
                dirty = true;
            }
            if button_at(
                ui,
                plus_r,
                "settings:dl:cache-plus",
                "+",
                None,
                BtnKind::Secondary,
                max_mb < 8192,
                &mut app.images,
                theme,
            ) {
                app.cfg.cache_max_size_mb = (max_mb + 512).min(8192);
                dirty = true;
            }
            value_row(ui, "Audio Cache", &format_bytes(cache_bytes), theme);

            let w = ui.available_width().max(160.0);
            let (_, r) = ui.allocate_space(Vec2::new(w, 46.0));
            widgets::paint_text(
                ui,
                Rect::from_min_max(
                    Pos2::new(r.left(), r.top()),
                    Pos2::new((r.right() - 108.0).max(r.left() + 40.0), r.bottom()),
                ),
                i18n::t("Clear Cache"),
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            let clr_r = Rect::from_min_size(
                Pos2::new(r.right() - 92.0, r.center().y - 15.0),
                Vec2::new(92.0, 30.0),
            );
            let confirming = app.ui.settings_clear_cache_confirm;
            let label = if confirming { "Confirm?" } else { "Clear" };
            if button_at(
                ui,
                clr_r,
                "settings:dl:clear-cache",
                label,
                None,
                if confirming {
                    BtnKind::Accent
                } else {
                    BtnKind::Flat
                },
                true,
                &mut app.images,
                theme,
            ) {
                if confirming {
                    app.ui.settings_clear_cache_confirm = false;
                    app.clear_cache();
                    ui.data_mut(|d| {
                        d.insert_temp(egui::Id::new("aura_cached_cache_size_bytes"), (0.0_f64, 0_i64));
                    });
                    app.ui.settings_cache_cleared = true;
                } else {
                    app.ui.settings_clear_cache_confirm = true;
                }
            }
            if app.ui.settings_cache_cleared {
                note_block(ui, "Cache cleared.", OK_COLOR, 12.0);
            }
        }
        note_block(
            ui,
            "Your downloads are not touched when you clear the cache.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 7. Made For You
// ---------------------------------------------------------------------------

fn library_genre_counts(app: &App) -> Vec<(String, i32)> {
    let mut counts: std::collections::BTreeMap<String, (String, i32)> =
        std::collections::BTreeMap::new();
    for g in &app.ui.available_genres {
        let v = g.value.trim();
        if v.is_empty() {
            continue;
        }
        let entry = counts
            .entry(v.to_lowercase())
            .or_insert_with(|| (v.to_string(), 0));
        entry.1 = entry.1.max(g.song_count);
    }
    if counts.is_empty() {
        for s in &app.library_songs {
            let v = s.genre.trim();
            if v.is_empty() {
                continue;
            }
            let entry = counts
                .entry(v.to_lowercase())
                .or_insert_with(|| (v.to_string(), 0));
            entry.1 += 1;
        }
    }
    let mut out: Vec<(String, i32)> = counts.into_values().collect();
    out.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    out
}

fn pane_made(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Made For You", theme);
    vspace(ui, 14.0);

    card(ui, theme, Some("Mixes"), |ui| {
        if toggle_row(
            ui,
            "Time of Day Mix",
            "",
            app.cfg.mix_preferences.time_of_day,
            theme,
        ) {
            app.cfg.mix_preferences.time_of_day = !app.cfg.mix_preferences.time_of_day;
            dirty = true;
        }
        if toggle_row(
            ui,
            "Chill Mix",
            "",
            app.cfg.mix_preferences.mood_chill,
            theme,
        ) {
            app.cfg.mix_preferences.mood_chill = !app.cfg.mix_preferences.mood_chill;
            dirty = true;
        }
        if toggle_row(
            ui,
            "Focus Mix",
            "",
            app.cfg.mix_preferences.mood_focus,
            theme,
        ) {
            app.cfg.mix_preferences.mood_focus = !app.cfg.mix_preferences.mood_focus;
            dirty = true;
        }
        if toggle_row(
            ui,
            "Feel Good Mix",
            "",
            app.cfg.mix_preferences.mood_feel_good,
            theme,
        ) {
            app.cfg.mix_preferences.mood_feel_good = !app.cfg.mix_preferences.mood_feel_good;
            dirty = true;
        }
        if toggle_row(
            ui,
            "Energy Mix",
            "",
            app.cfg.mix_preferences.mood_energy,
            theme,
        ) {
            app.cfg.mix_preferences.mood_energy = !app.cfg.mix_preferences.mood_energy;
            dirty = true;
        }
        if toggle_row(
            ui,
            "Genre Mixes",
            "",
            app.cfg.mix_preferences.genre_mixes,
            theme,
        ) {
            app.cfg.mix_preferences.genre_mixes = !app.cfg.mix_preferences.genre_mixes;
            dirty = true;
        }
        if toggle_row(
            ui,
            "New Discoveries",
            "",
            app.cfg.mix_preferences.discover,
            theme,
        ) {
            app.cfg.mix_preferences.discover = !app.cfg.mix_preferences.discover;
            dirty = true;
        }
        note_block(
            ui,
            "The time of day mix follows the hour: morning, afternoon, evening or late night.",
            theme.muted,
            12.0,
        );
    });

    let genre_mixes = app.cfg.mix_preferences.genre_mixes;
    let all_genres = library_genre_counts(app);
    let genres: Vec<(String, i32)> = all_genres.iter().filter(|g| g.1 >= 8).cloned().collect();

    if genre_mixes {
        vspace(ui, 14.0);
        card(ui, theme, Some("Genres"), |ui| {
            let automatic = app.cfg.mix_preferences.genres.is_empty();
            if check_row(
                ui,
                "Automatic",
                "Use the four genres you play and like most",
                automatic,
                theme,
            ) && !automatic
            {
                app.cfg.mix_preferences.genres.clear();
                dirty = true;
            }
            if genres.is_empty() {
                note_block(ui, "No genres with enough songs yet.", theme.text_dim, 12.0);
            } else {
                for (value, count) in genres.iter() {
                    let checked = app.cfg.mix_preferences.genres.iter().any(|g| g == value);
                    let detail = i18n::nsongs((*count).max(0) as usize);
                    if check_row_raw(ui, value, &detail, checked, theme) {
                        let list = &mut app.cfg.mix_preferences.genres;
                        if checked {
                            list.retain(|g| g != value);
                        } else if !list.iter().any(|g| g == value) {
                            list.push(value.clone());
                        }
                        dirty = true;
                    }
                }
            }
            note_block(
                ui,
                "Automatic makes a mix for each of the four genres you play and like most. Tick genres to choose them yourself.",
                theme.muted,
                12.0,
            );
        });
    }

    vspace(ui, 14.0);
    let excluded = app.cfg.mix_preferences.excluded_genres.clone();
    card(ui, theme, Some("Left Out of Mixes"), |ui| {
        if excluded.is_empty() {
            note_block(ui, "No genres are left out.", theme.text_dim, 12.0);
        }
        for (i, g) in excluded.iter().enumerate() {
            let w = ui.available_width().max(160.0);
            let (_, r) = ui.allocate_space(Vec2::new(w, 46.0));
            let rm_r = Rect::from_min_size(
                Pos2::new(r.right() - 84.0, r.center().y - 15.0),
                Vec2::new(84.0, 30.0),
            );
            let label_w = (rm_r.left() - 10.0 - r.left()).max(40.0);
            widgets::paint_text(
                ui,
                Rect::from_min_size(Pos2::new(r.left(), r.top()), Vec2::new(label_w, 46.0)),
                g,
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            let rm_key = format!("made:excl:rm:{}:{}", i, g);
            if button_at_size(
                ui,
                rm_r,
                &rm_key,
                "Remove",
                None,
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
                12.0,
            ) {
                app.cfg.mix_preferences.excluded_genres.retain(|x| x != g);
                dirty = true;
            }
        }
        let w = ui.available_width().max(160.0);
        let (_, r) = ui.allocate_space(Vec2::new(w, 46.0));
        let add_r = Rect::from_min_size(
            Pos2::new(r.right() - 34.0, r.center().y - 15.0),
            Vec2::new(34.0, 30.0),
        );
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(r.left(), r.top()),
                Pos2::new(add_r.left() - 10.0, r.bottom()),
            ),
            i18n::t("Leave Out a Genre"),
            widgets::font(14.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        if button_at_size(
            ui,
            add_r,
            "made:excl:add",
            "+",
            None,
            BtnKind::Secondary,
            true,
            &mut app.images,
            theme,
            16.0,
        ) {
            app.ui.settings_genre_picker_open = !app.ui.settings_genre_picker_open;
        }

        if app.ui.settings_genre_picker_open {
            let mut available: Vec<String> = all_genres
                .iter()
                .map(|(v, _)| v.clone())
                .filter(|v| {
                    !app.cfg
                        .mix_preferences
                        .excluded_genres
                        .iter()
                        .any(|e| e == v)
                })
                .collect();
            available.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
            available.dedup();
            let w2 = ui.available_width().max(160.0);
            let rows_n = available.len().min(8) as f32;
            let list_h = (rows_n * 36.0 + 48.0).max(80.0);
            let (_, panel) = ui.allocate_space(Vec2::new(w2, list_h));
            let p = ui.painter().clone();
            theme::fill_rrect(
                &p,
                panel,
                10.0,
                Color32::from_rgba_unmultiplied(0x14, 0x13, 0x18, 0xF2),
            );
            theme::stroke_rrect(&p, panel.shrink(0.5), 10.0, 1.0, theme.glass_edge);
            widgets::paint_text(
                ui,
                Rect::from_min_size(
                    Pos2::new(panel.left() + 12.0, panel.top() + 4.0),
                    Vec2::new((panel.width() - 86.0).max(40.0), 30.0),
                ),
                i18n::t("Choose a Genre"),
                widgets::font(14.0),
                theme.text,
                Align2::LEFT_CENTER,
                true,
            );
            let close_r = Rect::from_min_size(
                Pos2::new(panel.right() - 64.0, panel.top() + 4.0),
                Vec2::new(52.0, 26.0),
            );
            if button_at(
                ui,
                close_r,
                "made:picker:close",
                "Close",
                None,
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
            ) {
                app.ui.settings_genre_picker_open = false;
            }
            let list_rect = Rect::from_min_max(
                Pos2::new(panel.left() + 6.0, panel.top() + 36.0),
                Pos2::new(panel.right() - 6.0, panel.bottom() - 6.0),
            );
            let mut chosen: Option<String> = None;
            in_clip_bleed(ui, list_rect, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("settings:made:genre-list")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        ui.set_max_width((ui.available_width() - 20.0).max(40.0));
                        let cw = ui.available_width().max(40.0);
                        if available.is_empty() {
                            let (_, r) = ui.allocate_space(Vec2::new(cw, 30.0));
                            widgets::paint_text(
                                ui,
                                r,
                                i18n::t("No genres available to leave out."),
                                widgets::font(13.0),
                                theme.text_dim,
                                Align2::LEFT_CENTER,
                                true,
                            );
                        }
                        for (i, v) in available.iter().enumerate() {
                            let (_, r) = ui.allocate_space(Vec2::new(cw, 36.0));
                            let resp = ui.interact(
                                r,
                                ui.make_persistent_id(("made_pick", i)),
                                Sense::click(),
                            );
                            let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if ht > 0.001 {
                                let p2 = ui.painter().clone();
                                theme::fill_rrect(&p2, r, 8.0, theme::hover_alpha(theme, (0x0C as f32 * ht).round() as u8));
                            }
                            widgets::paint_text(
                                ui,
                                Rect::from_min_max(
                                    Pos2::new(r.left() + 10.0, r.top()),
                                    Pos2::new(r.right() - 10.0, r.bottom()),
                                ),
                                v,
                                widgets::font(14.0),
                                theme.text,
                                Align2::LEFT_CENTER,
                                true,
                            );
                            if resp.clicked() {
                                chosen = Some(v.clone());
                            }
                        }
                    });
            });
            if let Some(v) = chosen {
                app.cfg.mix_preferences.excluded_genres.push(v);
                app.ui.settings_genre_picker_open = false;
                dirty = true;
            }
        }
        note_block(
            ui,
            "Songs in these genres never play in a mix.",
            theme.muted,
            12.0,
        );
    });

    vspace(ui, 14.0);
    card(ui, theme, Some("Make New Mixes"), |ui| {
        let len = app.cfg.mix_preferences.length;
        let sel = if [25, 50, 100].contains(&len) {
            len.to_string()
        } else {
            [25, 50, 100]
                .iter()
                .copied()
                .min_by_key(|c| (len - *c).abs())
                .unwrap_or(50)
                .to_string()
        };
        let opts = [("25", "25"), ("50", "50"), ("100", "100")];
        if let Some(v) = choice_row(ui, "made:length", "Songs per Mix", "", &opts, &sel, theme) {
            if let Ok(n) = v.parse::<i32>() {
                app.cfg.mix_preferences.length = n;
                dirty = true;
            }
        }
        let w = ui.available_width().max(160.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let regen_label = "Make New Mixes Now";
        let regen_r =
            Rect::from_min_size(ar.min, Vec2::new(auto_button_w(regen_label, true), 36.0));
        if button_at_size(
            ui,
            regen_r,
            "settings:made:regenerate",
            regen_label,
            Some("repeat"),
            BtnKind::Accent,
            true,
            &mut app.images,
            theme,
            13.0,
        ) {
            app.regenerate_mixes();
        }
        note_block(
            ui,
            "Mixes are made again every eight hours, and when the time of day changes.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 8. Last.fm
// ---------------------------------------------------------------------------

fn pane_lastfm(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Last.fm", theme);
    vspace(ui, 14.0);

    card(ui, theme, Some("Last.fm"), |ui| {
        let r = field_row(
            ui,
            "lastfm.user",
            "Username",
            &mut app.cfg.lastfm_username,
            "Username",
            false,
            theme,
        );
        if r.changed() {
            dirty = true;
        }
        let mut key = app
            .secrets
            .entry("_app".to_string())
            .or_default()
            .lastfm_api_key
            .clone();
        let r = field_row(
            ui,
            "lastfm.key",
            "API Key",
            &mut key,
            "API Key",
            true,
            theme,
        );
        if r.changed() {
            app.secrets
                .entry("_app".to_string())
                .or_default()
                .lastfm_api_key = key.clone();
            dirty = true;
        }
        let configured = !key.trim().is_empty() && !app.cfg.lastfm_username.trim().is_empty();
        if configured {
            note_block(ui, "Connected — powers your Wrapped.", OK_COLOR, 12.0);
        }
        let w = ui.available_width().max(160.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let connect_r = Rect::from_min_size(ar.min, Vec2::new(118.0, 36.0));
        let disc_r = Rect::from_min_size(
            Pos2::new(ar.left() + 128.0, ar.top()),
            Vec2::new(118.0, 36.0),
        );
        if button_at(
            ui,
            connect_r,
            "lastfm:connect",
            "Connect",
            None,
            BtnKind::Accent,
            configured,
            &mut app.images,
            theme,
        ) {
            app.ping_lastfm();
        }
        if button_at(
            ui,
            disc_r,
            "lastfm:disconnect",
            "Disconnect",
            None,
            BtnKind::Secondary,
            true,
            &mut app.images,
            theme,
        ) {
            app.secrets
                .entry("_app".to_string())
                .or_default()
                .lastfm_api_key
                .clear();
            app.cfg.lastfm_username.clear();
            dirty = true;
        }
        show_filtered_note(app, ui, NoteScope::LastFm, theme.text_dim);
        note_block(
            ui,
            "Both fields are required: the API key identifies the app, the username says whose scrobbles to read. Create a free API key at last.fm/api/account/create.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 9. Release Radar
// ---------------------------------------------------------------------------

fn pane_radar(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Release Radar", theme);
    vspace(ui, 14.0);
    card(ui, theme, Some("Release Radar"), |ui| {
        if toggle_row(ui, "Enable Radar", "", app.cfg.radar_enabled, theme) {
            app.cfg.radar_enabled = !app.cfg.radar_enabled;
            dirty = true;
        }
        note_block(
            ui,
            "New releases from the artists you play most, found in Deezer's public catalogue. Only artist names are sent.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 10. Appearance
// ---------------------------------------------------------------------------

fn accent_swatches(
    ui: &mut egui::Ui,
    key_prefix: &str,
    selected_hex: &str,
    theme: &Theme,
) -> Option<String> {
    let w = ui.available_width().max(60.0);
    let sz = 38.0_f32;
    let gap = 10.0_f32;
    let per_row = (((w + gap) / (sz + gap)).floor() as usize).max(1);
    let rows = (ACCENT_PRESETS.len() + per_row - 1) / per_row;
    let total_h = rows as f32 * sz + (rows.saturating_sub(1)) as f32 * gap;
    let (_, area) = ui.allocate_space(Vec2::new(w, total_h));
    let mut out: Option<String> = None;
    for (i, (_name, hex)) in ACCENT_PRESETS.iter().enumerate() {
        let col = i % per_row;
        let row = i / per_row;
        let slot = Rect::from_min_size(
            Pos2::new(
                area.left() + col as f32 * (sz + gap),
                area.top() + row as f32 * (sz + gap),
            ),
            Vec2::splat(sz),
        );
        let key = format!("{}:{}", key_prefix, i);
        let resp = ui.interact(
            slot,
            ui.make_persistent_id(("accent", &key)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let (ar, ag, ab) = theme::parse_accent(*hex);
        let swatch = Color32::from_rgb(
            (ar * 255.0).round() as u8,
            (ag * 255.0).round() as u8,
            (ab * 255.0).round() as u8,
        );
        let p = ui.painter().clone();
        let inner = slot.shrink(4.0);
        p.circle_filled(inner.center(), inner.width() / 2.0, swatch);
        if selected_hex.eq_ignore_ascii_case(*hex) {
            p.circle_stroke(slot.center(), sz / 2.0 - 1.0, Stroke::new(2.0, theme.text));
        } else {
            let ht = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
            if ht > 0.001 {
                p.circle_stroke(
                    slot.center(),
                    sz / 2.0 - 2.5,
                    Stroke::new(1.5, theme::surface_alpha(theme, (0x66 as f32 * ht).round() as u8)),
                );
            }
        }
        p.circle_stroke(
            inner.center(),
            (inner.width() / 2.0 - 1.0).max(1.0),
            Stroke::new(1.0, Color32::from_white_alpha(0x24)),
        );
        if resp.clicked() {
            out = Some((*hex).to_string());
        }
    }
    out
}

fn pane_appearance(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Appearance", theme);
    vspace(ui, 14.0);

    let cur_accent = app.cfg.accent.clone();
    card(ui, theme, Some("Accent"), |ui| {
        if let Some(hex) = accent_swatches(ui, "appearance", &cur_accent, theme) {
            if !cur_accent.eq_ignore_ascii_case(&hex) {
                app.cfg.accent = hex;
                dirty = true;
            }
        }
        note_block(
            ui,
            "Choose an accent colour for buttons, highlights and the background glow.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Appearance"), |ui| {
        let cur_lang = match app.cfg.language.trim().to_ascii_lowercase().as_str() {
            "ru" => "ru",
            "en" => "en",
            _ => "system",
        };
        let lang_opts = [
            ("system", i18n::t("System default")),
            ("en", i18n::t("English")),
            ("ru", "Русский"),
        ];
        if let Some(v) = choice_row(
            ui,
            "appearance:language",
            "Language",
            "",
            &lang_opts,
            cur_lang,
            theme,
        ) {
            if cur_lang != v {
                app.cfg.language = if v == "system" { "system".into() } else { v };
                i18n::init(&app.cfg.language);
                app.on_language_changed();
                dirty = true;
            }
        }
        let cur_theme = app.cfg.appearance.trim().to_ascii_lowercase();
        let theme_opts = [("system", "System"), ("light", "Light"), ("dark", "Dark")];
        if let Some(v) = choice_row(
            ui,
            "appearance:theme",
            "Theme",
            "",
            &theme_opts,
            &cur_theme,
            theme,
        ) {
            if cur_theme != v {
                app.cfg.appearance = v;
                dirty = true;
            }
        }
        let cur_cover = app.cfg.cover_size.trim().to_ascii_lowercase();
        let cover_opts = [("small", "Small"), ("medium", "Medium"), ("large", "Large")];
        if let Some(v) = choice_row(
            ui,
            "appearance:cover",
            "Cover Size",
            "",
            &cover_opts,
            &cur_cover,
            theme,
        ) {
            if cur_cover != v {
                app.cfg.cover_size = v;
                dirty = true;
            }
        }
        #[cfg(target_os = "linux")]
        if toggle_row(
            ui,
            "macOS-Style Title Bar",
            "Use a custom MacOS stylized window bar on Linux",
            app.cfg.mac_titlebar,
            theme,
        ) {
            app.cfg.mac_titlebar = !app.cfg.mac_titlebar;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Decorations(!app.cfg.mac_titlebar));
            dirty = true;
        }
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 11. Lyrics Translation
// ---------------------------------------------------------------------------

fn pane_translation(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Every Line, Understood", theme);
    vspace(ui, 14.0);
    note_block(
        ui,
        "Aurora can translate any song into your language with Google Gemini, line by line, right beside the lyrics.",
        theme.text_dim,
        12.0,
    );
    vspace(ui, 14.0);

    let configured = app
        .secrets
        .get("_app")
        .map(|s| !s.gemini_api_key.trim().is_empty())
        .unwrap_or(false);
    if !configured {
        card(ui, theme, Some("Connect Gemini"), |ui| {
            step_header(ui, "1", "Get a free API key", theme);
            let w = ui.available_width().max(160.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let open_r = Rect::from_min_size(
                ar.min,
                Vec2::new(auto_button_w("Open Google AI Studio", true), 36.0),
            );
            if button_at(
                ui,
                open_r,
                "translation:open-ai",
                "Open Google AI Studio",
                Some("chevron-right"),
                BtnKind::Flat,
                true,
                &mut app.images,
                theme,
            ) {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab("https://aistudio.google.com/apikey"));
            }
            step_header(ui, "2", "Copy the key", theme);
            note_block(
                ui,
                "Sign in, click Create API key, then copy it.",
                theme.text_dim,
                12.0,
            );
            step_header(ui, "3", "Paste the key", theme);
            let mut key = temp_string(ui, "settings.gemini.key");
            let r = field_row(
                ui,
                "gemini.key",
                "Paste the key",
                &mut key,
                "Paste the key",
                true,
                theme,
            );
            if r.changed() {
                set_temp_string(ui, "settings.gemini.key", key.clone());
            }
            let w = ui.available_width().max(160.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let save_r = Rect::from_min_size(
                ar.min,
                Vec2::new(auto_button_w("Save the Key", false), 36.0),
            );
            let can_save = !key.trim().is_empty();
            if button_at(
                ui,
                save_r,
                "translation:save-key",
                "Save the Key",
                None,
                BtnKind::Accent,
                can_save,
                &mut app.images,
                theme,
            ) {
                let k = key.trim().to_string();
                if !k.is_empty() {
                    app.secrets
                        .entry("_app".to_string())
                        .or_default()
                        .gemini_api_key = k;
                    set_temp_string(ui, "settings.gemini.key", String::new());
                    dirty = true;
                    app.ping_gemini();
                }
            }
            show_filtered_note(app, ui, NoteScope::Gemini, theme.text_dim);
            note_block(
                ui,
                "All you need is a Google account. The key is kept in your system's secure storage.",
                theme.muted,
                12.0,
            );
        });
    } else {
        card(ui, theme, Some("Gemini"), |ui| {
            note_block(ui, "Key saved", theme.text_dim, 12.0);
            show_filtered_note(app, ui, NoteScope::Gemini, OK_COLOR);
            let w = ui.available_width().max(160.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let check_w = auto_button_w("Check the Key", false);
            let check_r = Rect::from_min_size(ar.min, Vec2::new(check_w, 36.0));
            let rm_r = Rect::from_min_size(
                Pos2::new(ar.left() + check_w + 10.0, ar.top()),
                Vec2::new(auto_button_w("Remove the Key", false), 36.0),
            );
            if button_at(
                ui,
                check_r,
                "translation:check-key",
                "Check the Key",
                None,
                BtnKind::Secondary,
                true,
                &mut app.images,
                theme,
            ) {
                app.ping_gemini();
            }
            if button_at(
                ui,
                rm_r,
                "translation:remove-key",
                "Remove the Key",
                None,
                BtnKind::Secondary,
                true,
                &mut app.images,
                theme,
            ) {
                if let Some(s) = app.secrets.get_mut("_app") {
                    s.gemini_api_key.clear();
                }
                dirty = true;
            }
            note_block(
                ui,
                "Press the translate button beside the lyrics to translate a song.",
                theme.muted,
                12.0,
            );
        });
    }
    vspace(ui, 14.0);
    card(ui, theme, Some("Translated Into"), |ui| {
        let language_label = crate::translation::target_language_label();
        value_row(ui, "Language", &language_label, theme);
        note_block(
            ui,
            "Songs already in it aren't translated.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    card(ui, theme, Some("Privacy"), |ui| {
        bullet(
            ui,
            "Only lyrics you translate go to Google, with the song title and artist.",
            theme,
        );
        bullet(
            ui,
            "A song translated once is kept and comes back offline.",
            theme,
        );
        bullet(
            ui,
            "The key stays in your system keychain or secrets store.",
            theme,
        );
        note_block(
            ui,
            "Gemini's free tier is enough for personal listening.",
            theme.muted,
            12.0,
        );
    });
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 12. Developer
// ---------------------------------------------------------------------------

fn pane_developer(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    let mut dirty = false;
    pane_heading(ui, "Developer", theme);
    vspace(ui, 14.0);

    card(ui, theme, None, |ui| {
        if toggle_row(
            ui,
            "Developer Options",
            "Show logs and additional developer tools",
            app.cfg.beta_features_enabled,
            theme,
        ) {
            app.cfg.beta_features_enabled = !app.cfg.beta_features_enabled;
            dirty = true;
        }
    });
    vspace(ui, 14.0);

    let port_default = if app.cfg.external_service_port > 0 {
        app.cfg.external_service_port
    } else {
        5030
    };
    card(ui, theme, Some("slskd Connection"), |ui| {
        let r = field_row(
            ui,
            "slskd.host",
            "Host",
            &mut app.cfg.external_service_url,
            "127.0.0.1",
            false,
            theme,
        );
        if r.changed() {
            dirty = true;
        }
        prefill_temp(
            app,
            ui,
            "slskd_port",
            "settings.slskd.port",
            &port_default.to_string(),
        );
        let mut port_s = temp_string(ui, "settings.slskd.port");
        let r = field_row(ui, "slskd.port", "Port", &mut port_s, "5030", false, theme);
        if r.changed() {
            set_temp_string(ui, "settings.slskd.port", port_s.clone());
            if let Ok(p) = port_s.trim().parse::<i32>() {
                if p > 0 && p <= 65535 {
                    app.cfg.external_service_port = p;
                    dirty = true;
                }
            }
        }
        let r = field_row(
            ui,
            "slskd.user",
            "Username",
            &mut app.cfg.slskd_username,
            "slskd",
            false,
            theme,
        );
        if r.changed() {
            dirty = true;
        }
        let mut pass = app
            .secrets
            .entry("_app".to_string())
            .or_default()
            .slskd_password
            .clone();
        let r = field_row(
            ui,
            "slskd.pass",
            "Password",
            &mut pass,
            "Password",
            true,
            theme,
        );
        if r.changed() {
            app.secrets
                .entry("_app".to_string())
                .or_default()
                .slskd_password = pass.clone();
            dirty = true;
        }
        let w = ui.available_width().max(140.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let save_r = Rect::from_min_size(ar.min, Vec2::new(auto_button_w("Save", false), 36.0));
        if button_at(
            ui,
            save_r,
            "dev:slskd:save",
            "Save",
            None,
            BtnKind::Accent,
            true,
            &mut app.images,
            theme,
        ) {
            if app.cfg.external_service_url.trim().is_empty() {
                app.cfg.external_service_url = "127.0.0.1".to_string();
            }
            if app.cfg.slskd_username.trim().is_empty() {
                app.cfg.slskd_username = "slskd".to_string();
            }
            if let Ok(p) = port_s.trim().parse::<i32>() {
                if p > 0 && p <= 65535 {
                    app.cfg.external_service_port = p;
                }
            }
            dirty = true;
        }
        note_block(
            ui,
            "slskd's own web sign-in, not your Soulseek account.",
            theme.muted,
            12.0,
        );
    });

    if app.cfg.beta_features_enabled {
        vspace(ui, 14.0);
        let log_lines: Vec<String> = app
            .logs
            .iter()
            .map(|entry| format!("{} {}", entry.time, entry.message))
            .collect();
        card(ui, theme, Some("View Logs"), |ui| {
            if log_lines.is_empty() {
                note_block(ui, "No logs yet", theme.text_dim, 12.0);
            } else {
                let w = ui.available_width().max(160.0);
                let visible_h = ((log_lines.len().min(12) as f32) * 18.0 + 16.0).min(240.0);
                let (_, box_r) = ui.allocate_space(Vec2::new(w, visible_h));
                let p = ui.painter().clone();
                theme::fill_rrect(
                    &p,
                    box_r,
                    9.0,
                    Color32::from_rgba_unmultiplied(0x10, 0x0F, 0x14, 0xE8),
                );
                theme::stroke_rrect(&p, box_r.shrink(0.5), 9.0, 1.0, theme.glass_edge);
                let inner = box_r.shrink2(Vec2::new(10.0, 8.0));
                in_clip(ui, inner, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("settings:dev:logs")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            ui.set_max_width((ui.available_width() - 20.0).max(40.0));
                            let cw = ui.available_width().max(40.0);
                            for line in log_lines.iter().rev() {
                                let (_, r) = ui.allocate_space(Vec2::new(cw, 18.0));
                                widgets::paint_text(
                                    ui,
                                    r,
                                    line,
                                    FontId::monospace(11.0),
                                    theme.text_dim,
                                    Align2::LEFT_CENTER,
                                    true,
                                );
                            }
                        });
                });
            }
            let w = ui.available_width().max(160.0);
            let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
            let copy_r = Rect::from_min_size(ar.min, Vec2::new(112.0, 36.0));
            let clear_r = Rect::from_min_size(
                Pos2::new(ar.left() + 122.0, ar.top()),
                Vec2::new(116.0, 36.0),
            );
            let has_logs = !log_lines.is_empty();
            if button_at(
                ui,
                copy_r,
                "dev:logs:copy",
                "Copy All",
                None,
                BtnKind::Secondary,
                has_logs,
                &mut app.images,
                theme,
            ) {
                let joined = log_lines
                    .iter()
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.ctx().copy_text(joined);
                app.ui.settings_copied = true;
            }
            if button_at(
                ui,
                clear_r,
                "dev:logs:clear",
                "Clear Logs",
                None,
                BtnKind::Flat,
                has_logs,
                &mut app.images,
                theme,
            ) {
                app.logs.clear();
                app.set_note(String::new());
                app.ui.settings_copied = false;
            }
            if app.ui.settings_copied {
                note_block(ui, "Logs copied", OK_COLOR, 12.0);
            }
        });
    }
    vspace(ui, 14.0);
    dirty
}

// ---------------------------------------------------------------------------
// 13. About
// ---------------------------------------------------------------------------

fn pane_about(app: &mut App, ui: &mut egui::Ui, theme: &Theme) -> bool {
    pane_heading(ui, "About", theme);
    vspace(ui, 14.0);

    card(ui, theme, None, |ui| {
        let w = ui.available_width().max(160.0);
        let (_, r) = ui.allocate_space(Vec2::new(w, 44.0));
        widgets::paint_text(
            ui,
            r,
            i18n::t("Your music. Your server."),
            widgets::heading_font(32.0),
            theme.text,
            Align2::LEFT_CENTER,
            true,
        );
        note_block(
            ui,
            &i18n::tf("Version {}", &[APP_VERSION]),
            theme.text_dim,
            12.0,
        );
        note_block(ui, "Aurora. Based on Aura.", theme.text_dim, 12.0);
        note_block(
            ui,
            "Unofficial cross-platform Rust port of Aura by adrbn.",
            theme.muted,
            12.0,
        );
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let checking = app.ui.about_update_checking;
        let check_label = "Check for updates";
        let check_r = Rect::from_min_size(
            ar.min,
            Vec2::new(auto_button_w(check_label, false), 36.0),
        );
        if button_at(
            ui,
            check_r,
            "about:check-updates",
            check_label,
            None,
            BtnKind::Flat,
            !checking && !app.update_downloading,
            &mut app.images,
            theme,
        ) {
            app.ui.about_update_checking = true;
            app.ui.about_update_status.clear();
            app.ui.about_update_status_error = false;
            let tx = app.tx.clone();
            std::thread::spawn(move || {
                let result = crate::updater::check_latest(env!("CARGO_PKG_VERSION"));
                let _ = tx.send(BackendMsg::UpdateCheckDone { result });
            });
        }
        if checking {
            note_block(ui, "Checking for updates...", theme.text_dim, 12.0);
        } else if !app.ui.about_update_status.is_empty() {
            note_block_raw(
                ui,
                &app.ui.about_update_status,
                if app.ui.about_update_status_error {
                    ERR_COLOR
                } else {
                    OK_COLOR
                },
                12.0,
            );
        }
    });
    vspace(ui, 14.0);

    let songs = app.library_songs.len();
    let albums = app.library_albums.len();
    let artists = app.library_artists.len();
    let playlists = app.playlists.len();
    let server_name = app.server_display_name();
    card(ui, theme, Some("Server Statistics"), |ui| {
        value_row(ui, "Songs", &songs.to_string(), theme);
        value_row(ui, "Albums", &albums.to_string(), theme);
        value_row(ui, "Artists", &artists.to_string(), theme);
        value_row(ui, "Playlists", &playlists.to_string(), theme);
        if !server_name.is_empty() {
            value_row(ui, "Server", &server_name, theme);
        }
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Links"), |ui| {
        link_row(
            ui,
            "about:source",
            "Source & updates",
            "https://github.com/noanGit/aurora-rs",
            &mut app.images,
            theme,
        );
        link_row(
            ui,
            "about:privacy",
            "Privacy Policy",
            "https://github.com/noanGit/aurora-rs/blob/aurora/PRIVACY.md",
            &mut app.images,
            theme,
        );
        link_row(
            ui,
            "about:official",
            "Official Aura app",
            "https://github.com/adrbn/aura",
            &mut app.images,
            theme,
        );
    });
    vspace(ui, 14.0);

    card(ui, theme, Some("Log Out"), |ui| {
        note_block(ui, "Sign out of this server.", theme.text_dim, 13.0);
        let w = ui.available_width().max(160.0);
        let (_, ar) = ui.allocate_space(Vec2::new(w, 36.0));
        let confirming = app.ui.settings_logout_confirm;
        let label = if confirming {
            "Confirm Log Out?"
        } else {
            "Log Out"
        };
        let lo_r = Rect::from_min_size(ar.min, Vec2::new(auto_button_w(label, false), 36.0));
        if button_at(
            ui,
            lo_r,
            "about:logout",
            label,
            None,
            BtnKind::Destructive,
            true,
            &mut app.images,
            theme,
        ) {
            if confirming {
                app.ui.settings_logout_confirm = false;
                app.logout();
            } else {
                app.ui.settings_logout_confirm = true;
            }
        }
    });
    vspace(ui, 14.0);
    false
}

// ---------------------------------------------------------------------------
// Downloads page
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct DlMeta {
    id: String,
    song_id: String,
    title: String,
    artist: String,
    album: String,
    cover_art: String,
    suffix: String,
    duration: i32,
    status: String,
    progress: f64,
    done_bytes: i64,
    total_bytes: i64,
    error: String,
}

/// Read-only view of Go's downloads.json (cached briefly) to recover byte
/// totals and durations that Rust's DownloadJob does not carry.
fn load_downloads_meta(ui: &egui::Ui, dir: &std::path::Path) -> Vec<DlMeta> {
    let now = ui.input(|i| i.time);
    let id = egui::Id::new("aura_downloads_json_meta");
    let cached = ui
        .data(|d| d.get_temp::<(f64, String)>(id))
        .filter(|(t, _)| now >= *t && now - *t < 1.0)
        .map(|(_, raw)| raw);
    let raw = cached.unwrap_or_else(|| {
        let text = std::fs::read_to_string(dir.join("downloads.json")).unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(id, (now, text.clone())));
        text
    });
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return out;
    };
    let Some(jobs) = v.get("jobs").and_then(|j| j.as_array()) else {
        return out;
    };
    for j in jobs {
        let s = |k: &str| j.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        out.push(DlMeta {
            id: s("id"),
            song_id: s("song_id"),
            title: s("title"),
            artist: s("artist"),
            album: s("album"),
            cover_art: s("cover_art"),
            suffix: s("suffix"),
            duration: j.get("duration").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
            status: s("status"),
            progress: j.get("progress").and_then(|x| x.as_f64()).unwrap_or(0.0),
            done_bytes: j.get("done_bytes").and_then(|x| x.as_i64()).unwrap_or(0),
            total_bytes: j.get("total_bytes").and_then(|x| x.as_i64()).unwrap_or(0),
            error: s("error"),
        });
    }
    out
}

fn status_title(s: &str) -> String {
    match s.to_ascii_lowercase().as_str() {
        "completed" => i18n::t("Completed").to_string(),
        "downloading" => i18n::t("Downloading").to_string(),
        "waiting" => i18n::t("Waiting").to_string(),
        "paused" => i18n::t("Paused").to_string(),
        "failed" => i18n::t("Failed").to_string(),
        "cancelled" => i18n::t("Cancelled").to_string(),
        other => other.to_string(),
    }
}

fn dl_meta_for<'a>(
    meta_by_id: &'a HashMap<String, DlMeta>,
    job_id: &str,
    song_id: &str,
) -> Option<&'a DlMeta> {
    meta_by_id.get(job_id).or_else(|| {
        if !song_id.is_empty() {
            meta_by_id.get(song_id)
        } else {
            None
        }
    })
}

fn dl_song_for_job(app: &App, job: &DownloadJob, meta_by_id: &HashMap<String, DlMeta>) -> Song {
    let sid = if job.song_id.is_empty() {
        job.id.as_str()
    } else {
        job.song_id.as_str()
    };
    if !sid.is_empty() {
        if let Some(s) = app.library_songs.iter().find(|s| s.id == sid) {
            return s.clone();
        }
    }
    let meta = dl_meta_for(meta_by_id, &job.id, &job.song_id);
    Song {
        id: sid.to_string(),
        title: job.title.clone(),
        artist: job.artist.clone(),
        album: job.album.clone(),
        cover_art: job.cover_art.clone(),
        duration: meta.map(|m| m.duration).unwrap_or(0),
        suffix: meta.map(|m| m.suffix.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

/// Returns (albumX, artistX, ratingX, timeX) for the downloads table.
fn dl_track_columns(w: f32) -> (f32, f32, f32, f32) {
    crate::pages_library::track_columns_trailing(w, 0.0)
}

fn draw_star(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    if radius <= 0.0 {
        return;
    }
    let inner = radius * 0.42;
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let r = if i % 2 == 0 { radius } else { inner };
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
    }
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn clear_download_delete_confirm(ui: &egui::Ui, app: &mut App) {
    app.ui.settings_delete_downloads_confirm = false;
    ui.data_mut(|d| {
        d.insert_temp(egui::Id::new("aura_downloads_confirm_all"), false);
        d.insert_temp(egui::Id::new("aura_downloads_delete_deadline"), 0.0_f64);
    });
}

fn draw_downloaded_table(app: &mut App, ui: &mut egui::Ui, theme: &Theme, songs: &[Song]) {
    // Sort the downloaded songs with the same cycling column headers as the
    // library track tables.
    let mut sorted_storage: Vec<Song>;
    let songs: &[Song] = if let Some(sort) = app.ui.song_sort.get("downloads").copied() {
        sorted_storage = songs.to_vec();
        crate::pages_library::sort_songs(&mut sorted_storage, sort, &app.ratings);
        &sorted_storage
    } else {
        songs
    };
    let w = ui.available_width().max(160.0);
    let (album_x, artist_x, rating_x, time_x) = dl_track_columns(w);

    // Allocate the 38px header row in the flow; when it scrolls above the
    // viewport top it is repainted pinned at the viewport top after the rows.
    let (_, head) = ui.allocate_space(Vec2::new(w, 38.0));
    let viewport_top = ui.clip_rect().top() + ui.visuals().clip_rect_margin;
    let table_bottom = head.bottom() + songs.len() as f32 * 40.0;
    let sticky_header = head.top() < viewport_top - 0.5
        && table_bottom > viewport_top + 38.0;
    let original_clip = ui.clip_rect();
    if sticky_header {
        let rows_top = viewport_top + 38.0;
        let clipped = Rect::from_min_max(
            Pos2::new(original_clip.left(), original_clip.top().max(rows_top)),
            original_clip.max,
        );
        ui.set_clip_rect(clipped);
    } else {
        crate::pages_library::draw_track_head_at(
            app,
            ui,
            theme,
            head.min,
            w,
            false,
            0.0,
            "downloads",
        );
    }

    let mut play_idx: Option<usize> = None;
    let mut fav_song: Option<Song> = None;
    let mut rate_change: Option<(Song, i32)> = None;
    let mut menu_song: Option<(Song, Pos2)> = None;
    let mut album_open: Option<Song> = None;

    for (idx, song) in songs.iter().enumerate() {
        let (_, row) = ui.allocate_space(Vec2::new(w, 40.0));
        let rid = ui.make_persistent_id(("downloads:songs", idx, song.id.clone()));
        let resp = ui.interact(row, rid, Sense::click());
        let hovered = resp.hovered();
        let row_ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
        let starred = app.is_song_starred(song);
        let rating = app
            .ratings
            .get(&song.id)
            .copied()
            .unwrap_or(song.user_rating);
        let current = app
            .current_song
            .as_ref()
            .map(|c| !song.id.is_empty() && c.id == song.id)
            .unwrap_or(false);
        let pointer = ui.ctx().pointer_hover_pos();
        let heart_box = Rect::from_min_size(
            Pos2::new(row.left(), row.center().y - 10.0),
            Vec2::splat(20.0),
        );
        let heart_hover = pointer.map(|p| heart_box.contains(p)).unwrap_or(false);

        let painter = ui.painter().clone();
        if row_ht > 0.001 {
            theme::fill_rrect(&painter, row, 6.0, theme::hover_alpha(theme, (0x0C as f32 * row_ht).round() as u8));
        }
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(row.left(), row.bottom() - 1.0),
                row.right_bottom(),
            ),
            0.0,
            theme::surface_alpha(theme, 0x08),
        );

        // Favourite heart (20px box, 14px icon)
        let heart_ht = theme::animate_hover(ui.ctx(), egui::Id::new(("dl_heart_hover", idx, &song.id)), heart_hover);
        if heart_ht > 0.001 {
            painter.circle_filled(heart_box.center(), 10.0, theme::hover_alpha(theme, (0x14 as f32 * heart_ht).round() as u8));
        }
        let heart_color = if starred {
            theme.accent
        } else {
            theme.text_dim
        };
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            heart_box,
            "heart",
            14.0,
            IconColor::Custom(heart_color),
        );

        // Cover (27px) or now-playing volume glyph
        let cover_size = 27.0_f32;
        let cover_rect = Rect::from_min_size(
            Pos2::new(row.left() + 24.0, row.center().y - cover_size / 2.0),
            Vec2::splat(cover_size),
        );
        if current {
            let slot = Rect::from_min_size(
                Pos2::new(row.left() + 24.0, row.top()),
                Vec2::new(cover_size, row.height()),
            );
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                slot,
                "volume",
                13.0,
                IconColor::Custom(theme.accent),
            );
        } else {
            let title_for_cover = if song.title.is_empty() {
                i18n::t("Unknown title")
            } else {
                song.title.as_str()
            };
            let cover_key = if !song.album_id.is_empty() {
                song.album_id.as_str()
            } else {
                song.id.as_str()
            };
            let cover_id = song.cover_id();
            widgets::paint_cover(
                ui,
                &mut app.images,
                cover_rect,
                title_for_cover,
                cover_key,
                &cover_id,
                3.0,
                row_ht,
            );
        }

        // Title
        let title_text = if song.title.is_empty() {
            i18n::t("Unknown title")
        } else {
            song.title.as_str()
        };
        let title_col = if current { theme.accent } else { theme.text };
        let title_x = 60.0_f32;
        let title_right = (album_x - 12.0).max(title_x + 40.0);
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(row.left() + title_x, row.top()),
                Pos2::new(row.left() + title_right, row.bottom()),
            ),
            title_text,
            widgets::font(15.0),
            title_col,
            Align2::LEFT_CENTER,
            true,
        );

        // Album link
        let album_clicked = if !song.album.trim().is_empty() {
            let album_right = (artist_x - 8.0).max(album_x + 20.0);
            let album_rect = Rect::from_min_max(
                Pos2::new(row.left() + album_x, row.top()),
                Pos2::new(row.left() + album_right, row.bottom()),
            );
            crate::pages_library::draw_album_link(ui, theme, album_rect, &song.album)
        } else {
            false
        };

        // Artist
        let artist_text = if !song.artist.trim().is_empty() {
            song.artist.clone()
        } else {
            song.artists_refs()
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let artist_rect = Rect::from_min_max(
            Pos2::new(row.left() + artist_x, row.top()),
            Pos2::new(
                row.left() + (rating_x - 8.0).max(artist_x + 40.0),
                row.bottom(),
            ),
        );
        if artist_rect.width() > 10.0 && !artist_text.trim().is_empty() {
            widgets::paint_text(
                ui,
                artist_rect,
                &artist_text,
                widgets::font(14.0),
                theme.text_dim,
                Align2::LEFT_CENTER,
                true,
            );
        }

        // Rating stars (5 stars, step 16px, accent filled)
        let rating_left = row.left() + rating_x;
        if rating > 0 || row_ht > 0.001 {
            for s in 1..=5 {
                let center = Pos2::new(rating_left + 16.0 * (s - 1) as f32 + 8.0, row.center().y);
                if s <= rating {
                    draw_star(&painter, center, 5.0, theme.accent);
                } else if row_ht > 0.001 {
                    let faint = theme::fade_color(theme::surface_alpha(theme, 0x55), 0.8 * row_ht);
                    draw_star(&painter, center, 5.0, faint);
                }
            }
        }

        // Downloaded marker at the start of the duration column
        let badge = Rect::from_min_size(
            Pos2::new(row.left() + time_x, row.top()),
            Vec2::new(16.0, row.height()),
        );
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            badge,
            "download",
            13.0,
            IconColor::Custom(theme.accent),
        );

        // Duration
        widgets::paint_text(
            ui,
            Rect::from_min_max(
                Pos2::new(row.left() + time_x, row.top()),
                row.right_bottom(),
            ),
            &format_duration(song.duration as i64),
            widgets::font(13.0),
            theme.text_dim,
            Align2::RIGHT_CENTER,
            true,
        );

        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let click_pos = resp.interact_pointer_pos();
        if album_clicked {
            album_open = Some(song.clone());
        } else if resp.clicked() {
            if let Some(pos) = click_pos {
                if heart_box.contains(pos) {
                    fav_song = Some(song.clone());
                } else if pos.x >= rating_left && pos.x <= rating_left + 84.0 {
                    let rel = (pos.x - rating_left).max(0.0);
                    let idx_star = ((rel / 16.0).floor() as i32 + 1).clamp(1, 5);
                    let new_rating = if idx_star == rating { 0 } else { idx_star };
                    rate_change = Some((song.clone(), new_rating));
                } else {
                    play_idx = Some(idx);
                }
            }
        }
        if resp.secondary_clicked() {
            let pos = click_pos
                .or_else(|| ui.ctx().pointer_interact_pos())
                .unwrap_or(row.center());
            menu_song = Some((song.clone(), pos));
        }
    }

    if let Some(song) = album_open {
        app.open_album_for_song(&song);
    }
    if let Some(idx) = play_idx {
        app.play_list(songs, idx, false);
    }
    if let Some((song, pos)) = menu_song {
        app.open_track_menu(&song, pos);
    }
    if let Some(song) = fav_song {
        app.toggle_favorite(&song);
    }
    if let Some((song, r)) = rate_change {
        app.set_rating(&song, r);
    }
    if sticky_header {
        ui.set_clip_rect(original_clip);
        crate::pages_library::draw_track_head_at(
            app,
            ui,
            theme,
            Pos2::new(head.left(), viewport_top),
            w,
            false,
            0.0,
            "downloads",
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobAct {
    Pause,
    Resume,
    Cancel,
    Retry,
    Remove,
}

fn draw_job_card(app: &mut App, ui: &mut egui::Ui, theme: &Theme, job: &DownloadJob, index: usize) {
    let w = ui.available_width().max(200.0);
    let wide = w >= 720.0;
    let status = job.status.to_ascii_lowercase();
    let failed_with_error = status == "failed" && !job.error.trim().is_empty();
    let card_h = if wide {
        if failed_with_error {
            116.0_f32
        } else {
            100.0_f32
        }
    } else if failed_with_error {
        164.0_f32
    } else {
        146.0_f32
    };

    let (slot_painter, slot) = panel_slot(ui);
    let (_, rect) = ui.allocate_space(Vec2::new(w, card_h));
    set_panel(&slot_painter, slot, rect, 16.0, theme);

    let pad = 16.0_f32;
    let cover_size = 60.0_f32;
    let cover_y = if wide {
        rect.top() + (card_h - cover_size) / 2.0
    } else {
        rect.top() + pad
    };
    let cover_rect = Rect::from_min_size(
        Pos2::new(rect.left() + pad, cover_y),
        Vec2::splat(cover_size),
    );
    let title = if job.title.trim().is_empty() {
        i18n::t("Unknown title").to_string()
    } else {
        job.title.clone()
    };
    let cover_key = if !job.song_id.is_empty() {
        job.song_id.clone()
    } else if !job.id.is_empty() {
        job.id.clone()
    } else {
        title.clone()
    };
    let cover_id = if !job.cover_art.is_empty() {
        job.cover_art.clone()
    } else {
        cover_key.clone()
    };
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        &title,
        &cover_key,
        &cover_id,
        9.0,
        0.0,
    );

    // Go downloadJobActions (completed jobs are rendered in the song table).
    let mut acts: Vec<(JobAct, &'static str, Option<&'static str>, BtnKind, f32)> = Vec::new();
    match status.as_str() {
        "downloading" | "waiting" => {
            acts.push((
                JobAct::Pause,
                "Pause",
                Some("pause"),
                BtnKind::Secondary,
                90.0,
            ));
            acts.push((JobAct::Cancel, "Cancel", None, BtnKind::Flat, 86.0));
        }
        "paused" => {
            acts.push((
                JobAct::Resume,
                "Resume",
                Some("play"),
                BtnKind::Secondary,
                98.0,
            ));
            acts.push((JobAct::Cancel, "Cancel", None, BtnKind::Flat, 86.0));
        }
        "failed" | "cancelled" => {
            acts.push((
                JobAct::Retry,
                "Retry",
                Some("repeat"),
                BtnKind::Secondary,
                94.0,
            ));
            acts.push((JobAct::Remove, "Remove", None, BtnKind::Flat, 92.0));
        }
        _ => {
            acts.push((JobAct::Remove, "Remove", None, BtnKind::Flat, 92.0));
        }
    }
    let gap = 8.0_f32;
    let actions_w: f32 =
        acts.iter().map(|a| a.4).sum::<f32>() + gap * (acts.len().saturating_sub(1) as f32);

    let text_x = rect.left() + pad + cover_size + 14.0;
    let text_right = if wide {
        let tr = rect.right() - pad - actions_w - 14.0;
        if tr > text_x + 140.0 {
            tr
        } else {
            rect.right() - pad
        }
    } else {
        rect.right() - pad
    };

    let title_y = rect.top() + if wide { pad + 2.0 } else { pad };
    let text_w = (text_right - text_x).max(20.0);
    widgets::paint_text(
        ui,
        Rect::from_min_size(Pos2::new(text_x, title_y), Vec2::new(text_w, 22.0)),
        &title,
        widgets::font(15.0),
        theme.text,
        Align2::LEFT_CENTER,
        true,
    );
    let mut meta_parts: Vec<&str> = Vec::new();
    if !job.artist.trim().is_empty() {
        meta_parts.push(job.artist.trim());
    }
    if !job.album.trim().is_empty() {
        meta_parts.push(job.album.trim());
    }
    let meta = if meta_parts.is_empty() {
        i18n::t("Unknown artist").to_string()
    } else {
        meta_parts.join(" · ")
    };
    widgets::paint_text(
        ui,
        Rect::from_min_size(Pos2::new(text_x, title_y + 21.0), Vec2::new(text_w, 17.0)),
        &meta,
        widgets::font(13.0),
        theme.text_dim,
        Align2::LEFT_CENTER,
        true,
    );

    let prog = job.progress.clamp(0.0, 1.0);
    let pct = ((prog * 100.0) + 0.5).floor() as i32;
    let pct_s = pct.to_string();
    let (status_text, status_col) = match status.as_str() {
        "waiting" => (
            if pct > 0 {
                i18n::tf("Waiting · {}%", &[&pct_s])
            } else {
                i18n::t("Waiting").to_string()
            },
            theme.text_dim,
        ),
        "downloading" => (i18n::tf("Downloading · {}%", &[&pct_s]), theme.text_dim),
        "paused" => (
            if pct > 0 {
                i18n::tf("Paused · {}%", &[&pct_s])
            } else {
                i18n::t("Paused").to_string()
            },
            theme.text_dim,
        ),
        "completed" => (i18n::t("Completed").to_string(), theme.accent),
        "failed" => (i18n::t("Failed").to_string(), ERR_COLOR),
        "cancelled" => (i18n::t("Cancelled").to_string(), theme.text_dim),
        other => (
            if other.is_empty() {
                String::new()
            } else {
                other.to_string()
            },
            theme.text_dim,
        ),
    };
    let status_y = title_y + 40.0;
    if !status_text.is_empty() {
        widgets::paint_text(
            ui,
            Rect::from_min_size(Pos2::new(text_x, status_y), Vec2::new(text_w, 18.0)),
            &status_text,
            widgets::font(12.0),
            status_col,
            Align2::LEFT_CENTER,
            true,
        );
    }
    if failed_with_error {
        let err_text = i18n::tf("Download failed: {}", &[job.error.trim()]);
        widgets::paint_text(
            ui,
            Rect::from_min_size(Pos2::new(text_x, status_y + 17.0), Vec2::new(text_w, 19.0)),
            &err_text,
            widgets::font(12.0),
            ERR_COLOR,
            Align2::LEFT_CENTER,
            true,
        );
    }
    let show_progress = status == "downloading"
        || (status == "paused" && prog > 0.0)
        || (status == "waiting" && prog > 0.0);
    if show_progress && text_right > text_x + 20.0 {
        let bar_h = 6.0_f32;
        let bar_y = status_y + 22.0;
        let p = ui.painter().clone();
        let bar = Rect::from_min_size(Pos2::new(text_x, bar_y), Vec2::new(text_w, bar_h));
        theme::fill_rrect(&p, bar, bar_h / 2.0, Color32::from_white_alpha(0x22));
        let fill_w = (prog as f32 * text_w).floor();
        if fill_w > 0.5 {
            let fill = Rect::from_min_size(bar.min, Vec2::new(fill_w, bar_h));
            theme::fill_rrect(&p, fill, bar_h / 2.0, theme.accent);
        }
    }

    let actions_x = if wide {
        rect.right() - pad - actions_w
    } else {
        rect.left() + pad
    };
    let actions_y = if wide {
        rect.top() + (card_h - 32.0) / 2.0
    } else {
        rect.bottom() - pad - 32.0
    };
    let base_key = if job.id.is_empty() {
        format!("idx{}", index)
    } else {
        format!("{}-{}", job.id, index)
    };
    let mut chosen: Option<JobAct> = None;
    let mut ax = actions_x;
    for (ai, (act, label, icon, kind, aw)) in acts.iter().enumerate() {
        let br = Rect::from_min_size(Pos2::new(ax, actions_y), Vec2::new(*aw, 32.0));
        let key = format!("dljob:{}:{}", base_key, ai);
        if button_at_size(
            ui,
            br,
            &key,
            *label,
            *icon,
            *kind,
            true,
            &mut app.images,
            theme,
            13.0,
        ) {
            chosen = Some(*act);
        }
        ax += *aw + gap;
    }
    if let Some(act) = chosen {
        clear_download_delete_confirm(ui, app);
        match act {
            JobAct::Pause => app.download_pause(&job.id),
            JobAct::Resume => app.download_resume(&job.id),
            JobAct::Cancel => app.download_cancel(&job.id),
            JobAct::Retry => app.download_retry(&job.id),
            JobAct::Remove => app.download_remove(&job.id, false),
        }
    }
}

fn draw_downloads(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    let theme = app.theme();
    let body = page_inset_rect(rect);
    if body.width() < 80.0 || body.height() < 50.0 {
        return;
    }
    let deadline_id = egui::Id::new("aura_downloads_delete_deadline");
    let confirm_id = egui::Id::new("aura_downloads_confirm_all");
    let now = ui.input(|i| i.time);
    let mut dl_confirm = ui.data(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false);
    if dl_confirm {
        let deadline = ui.data(|d| d.get_temp::<f64>(deadline_id)).unwrap_or(0.0);
        if deadline > 0.0 && now >= deadline {
            dl_confirm = false;
            app.ui.settings_delete_downloads_confirm = false;
            ui.data_mut(|d| {
                d.insert_temp(confirm_id, false);
                d.insert_temp(deadline_id, 0.0_f64);
            });
        }
    }

    // Extend the scroll viewport to the page/viewport right edge so the
    // floating scrollbar is flush right; the content keeps its original
    // inset and width.
    let downloads_scroll_rect = Rect::from_min_max(
        body.min,
        Pos2::new(rect.right().max(body.left()), body.max.y),
    );
    let downloads_content_w = (body.width() - 24.0).max(160.0);
    in_clip_bleed(ui, downloads_scroll_rect, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("page:downloads")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // Go scrollArea reserves an 8px bar + 6px gutter on the right.
                ui.set_max_width(downloads_content_w);
                let w = downloads_content_w;

                // Data: app.downloads is authoritative; fall back to Go's
                // downloads.json when the app has not loaded it yet.
                let metas = load_downloads_meta(ui, &app.paths.downloads_dir);
                let mut meta_by_id: HashMap<String, DlMeta> = HashMap::new();
                for m in &metas {
                    if !m.id.is_empty() {
                        meta_by_id.insert(m.id.clone(), m.clone());
                    }
                    if !m.song_id.is_empty() {
                        meta_by_id
                            .entry(m.song_id.clone())
                            .or_insert_with(|| m.clone());
                    }
                }
                let suppress_id = egui::Id::new("aura_downloads_suppress_fallback");
                let suppress_fallback = ui
                    .data(|d| d.get_temp::<bool>(suppress_id))
                    .unwrap_or(false);
                let mut jobs: Vec<DownloadJob> = app.downloads.clone();
                if !app.downloads.is_empty() {
                    ui.data_mut(|d| d.insert_temp(suppress_id, false));
                }
                if jobs.is_empty() && !metas.is_empty() && !suppress_fallback {
                    jobs = metas
                        .iter()
                        .map(|m| DownloadJob {
                            id: m.id.clone(),
                            song_id: m.song_id.clone(),
                            title: m.title.clone(),
                            artist: m.artist.clone(),
                            album: m.album.clone(),
                            cover_art: m.cover_art.clone(),
                            status: status_title(&m.status),
                            progress: m.progress,
                            error: m.error.clone(),
                        })
                        .collect();
                }
                let completed_n = jobs
                    .iter()
                    .filter(|j| j.status.eq_ignore_ascii_case("completed"))
                    .count();
                let active_n = jobs
                    .iter()
                    .filter(|j| j.status.eq_ignore_ascii_case("downloading"))
                    .count();
                let failed_n = jobs
                    .iter()
                    .filter(|j| j.status.eq_ignore_ascii_case("failed"))
                    .count();
                let total_n = jobs.len();
                let mut done_bytes: i64 = 0;
                let mut total_bytes: i64 = 0;
                for j in &jobs {
                    if let Some(m) = dl_meta_for(&meta_by_id, &j.id, &j.song_id) {
                        done_bytes += m.done_bytes.max(0);
                        total_bytes += m.total_bytes.max(0);
                    }
                }
                if done_bytes == 0 && total_bytes == 0 && completed_n > 0 {
                    let dirb = downloads_dir_bytes(ui, &app.paths.downloads_dir);
                    done_bytes = dirb;
                    total_bytes = dirb;
                }
                let mut downloaded_songs: Vec<Song> = Vec::new();
                let mut active_jobs: Vec<DownloadJob> = Vec::new();
                for job in &jobs {
                    if job.status.eq_ignore_ascii_case("completed") {
                        downloaded_songs.push(dl_song_for_job(app, job, &meta_by_id));
                    } else {
                        active_jobs.push(job.clone());
                    }
                }

                // Header: title (Vavin 80) + 6px subtitle spacer + Delete all action.
                let title_font = widgets::heading_font(80.0);
                let title_h = {
                    let g = ui.painter().layout(
                        i18n::t("Downloads").to_string(),
                        title_font.clone(),
                        theme.text,
                        w,
                    );
                    g.size().y.max(56.0)
                };
                let actions_w = 180.0_f32.min(w);
                let actions_h = 38.0_f32;
                let inline_actions = w >= actions_w + 300.0;
                let page_header_h = title_h + 6.0;
                let actions_top = if inline_actions {
                    22.0
                } else {
                    page_header_h + 8.0
                };
                let header_h = page_header_h.max(actions_top + actions_h);
                let (_, hdr) = ui.allocate_space(Vec2::new(w, header_h));
                widgets::paint_text(
                    ui,
                    Rect::from_min_size(hdr.min, Vec2::new(w, title_h)),
                    i18n::t("Downloads"),
                    title_font,
                    theme.text,
                    Align2::LEFT_CENTER,
                    true,
                );
                let del_rect = if inline_actions {
                    Rect::from_min_size(
                        Pos2::new(hdr.right() - actions_w, hdr.top() + 22.0),
                        Vec2::new(actions_w, actions_h),
                    )
                } else {
                    Rect::from_min_size(
                        Pos2::new(hdr.left(), hdr.top() + page_header_h + 8.0),
                        Vec2::new(actions_w, actions_h),
                    )
                };
                let confirming = dl_confirm;
                let del_label = if confirming { "Confirm?" } else { "Delete all" };
                if button_at_size(
                    ui,
                    del_rect,
                    "downloads:delete-all",
                    del_label,
                    None,
                    if confirming {
                        BtnKind::Accent
                    } else {
                        BtnKind::Flat
                    },
                    total_n > 0,
                    &mut app.images,
                    &theme,
                    14.0,
                ) {
                    if confirming {
                        clear_download_delete_confirm(ui, app);
                        ui.data_mut(|d| {
                            d.insert_temp(egui::Id::new("aura_downloads_suppress_fallback"), true);
                        });
                        app.download_delete_all();
                    } else {
                        app.ui.settings_delete_downloads_confirm = true;
                        ui.data_mut(|d| {
                            d.insert_temp(confirm_id, true);
                            d.insert_temp(deadline_id, now + 3.0_f64);
                        });
                    }
                }

                if total_n == 0 || (active_jobs.is_empty() && downloaded_songs.is_empty()) {
                    vspace(ui, 14.0);
                    empty_state_card(
                        ui,
                        &theme,
                        "No downloads yet",
                        "Download songs, albums, or playlists to listen offline.",
                    );
                    vspace(ui, 24.0);
                    return;
                }

                // Summary glass card (Go downloadsSummaryWidget): 16px pad, 4 columns.
                vspace(ui, 14.0);
                let pad = 16.0_f32;
                let cols = if w < 640.0 { 2usize } else { 4usize };
                let rows = (4 + cols - 1) / cols;
                let cell_h = 50.0_f32;
                let sum_h = pad * 2.0 + rows as f32 * cell_h;
                let (slot_painter, slot) = panel_slot(ui);
                let (_, sum_rect) = ui.allocate_space(Vec2::new(w, sum_h));
                set_panel(&slot_painter, slot, sum_rect, 16.0, &theme);
                let cell_w = (w - 2.0 * pad) / cols as f32;
                let bytes_value = if total_bytes > 0 {
                    format!(
                        "{} / {}",
                        format_bytes(done_bytes),
                        format_bytes(total_bytes)
                    )
                } else {
                    format_bytes(done_bytes)
                };
                let items: [(&str, String); 4] = [
                    (i18n::t("Completed"), format!("{} / {}", completed_n, total_n)),
                    (i18n::t("Active downloads"), format!("{}", active_n)),
                    (i18n::t("Failed"), format!("{}", failed_n)),
                    (i18n::t("Downloaded"), bytes_value),
                ];
                for (i, (label, value)) in items.iter().enumerate() {
                    let col = i % cols;
                    let row = i / cols;
                    let x = sum_rect.left() + pad + col as f32 * cell_w;
                    let y = sum_rect.top() + pad + row as f32 * cell_h;
                    let cell_w_inner = (cell_w - 8.0).max(20.0);
                    widgets::paint_text(
                        ui,
                        Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell_w_inner, 18.0)),
                        label,
                        widgets::font(11.0),
                        theme.muted,
                        Align2::LEFT_CENTER,
                        true,
                    );
                    let vsize = if value.chars().count() > 14 {
                        15.0
                    } else {
                        22.0
                    };
                    widgets::paint_text(
                        ui,
                        Rect::from_min_size(
                            Pos2::new(x, y + 17.0),
                            Vec2::new(cell_w_inner, cell_h - 17.0),
                        ),
                        value,
                        widgets::font(vsize),
                        theme.text,
                        Align2::LEFT_CENTER,
                        true,
                    );
                }

                // Go vstack: summary -> 14 -> 2px spacer -> 14 -> next section.
                vspace(ui, 14.0);
                vspace(ui, 2.0);
                vspace(ui, 14.0);

                if !active_jobs.is_empty() {
                    for (i, job) in active_jobs.iter().enumerate() {
                        if i > 0 {
                            vspace(ui, 12.0);
                        }
                        draw_job_card(app, ui, &theme, job, i);
                    }
                    if !downloaded_songs.is_empty() {
                        vspace(ui, 14.0);
                    }
                }

                if !downloaded_songs.is_empty() {
                    section_heading_flow(ui, "Downloaded Songs", &theme);
                    vspace(ui, 14.0);
                    draw_downloaded_table(app, ui, &theme, &downloaded_songs);
                }
                vspace(ui, 24.0);
            });
    });
}
