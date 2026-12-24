//! macOS-style custom title bar for the Linux build.
//!
//! On Linux the native window decorations are disabled and this bar provides
//! draggable window chrome plus close / minimize / maximize traffic lights and
//! invisible resize edges. Other platforms keep their native title bars.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use crate::state::App;
use crate::theme::{self, Theme};
use crate::widgets;

const LINUX_BAR_H: f32 = 38.0;

pub fn height(ctx: &egui::Context, enabled: bool) -> f32 {
    #[cfg(target_os = "linux")]
    {
        if !enabled {
            return 0.0;
        }
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if fullscreen { 0.0 } else { LINUX_BAR_H }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (ctx, enabled);
        0.0
    }
}

#[cfg(target_os = "linux")]
pub fn draw(app: &mut App, ui: &mut egui::Ui, full: Rect) {
    if !app.cfg.mac_titlebar {
        return;
    }
    let bar_h = height(ui.ctx(), true);
    if bar_h <= 0.0 || full.width() <= 1.0 || full.height() < bar_h {
        return;
    }
    let theme = app.theme();
    let bar = Rect::from_min_size(full.min, vec2(full.width(), bar_h));
    let painter = ui.painter().with_clip_rect(full);

    // Translucent bar tinted from the active palette so light mode stays light.
    let alpha = if theme.dark { 0xD8 } else { 0xEE };
    let bg = Color32::from_rgba_unmultiplied(theme.base.r(), theme.base.g(), theme.base.b(), alpha);
    painter.rect_filled(bar, 0.0, bg);
    painter.rect_filled(
        Rect::from_min_max(
            pos2(bar.left(), bar.bottom() - 1.0),
            pos2(bar.right(), bar.bottom()),
        ),
        0.0,
        theme::surface_alpha(&theme, if theme.dark { 0x20 } else { 0x18 }),
    );

    // Centered window title.
    let title_rect = Rect::from_min_max(
        pos2(bar.left() + 92.0, bar.top()),
        pos2((bar.right() - 92.0).max(bar.left() + 100.0), bar.bottom()),
    );
    widgets::paint_text(
        ui,
        title_rect,
        "Aurora",
        widgets::bold_font(13.5),
        if theme.dark { theme.text_dim } else { theme.text_dim },
        Align2::CENTER_CENTER,
        true,
    );

    // Drag region (between the traffic lights and the right edge).
    let drag_rect = Rect::from_min_max(
        pos2(bar.left() + 84.0, bar.top()),
        pos2(bar.right() - 10.0, bar.bottom()),
    );
    let drag_resp = ui.interact(
        drag_rect,
        egui::Id::new("aurora_macos_titlebar_drag"),
        Sense::click_and_drag(),
    );
    if drag_resp.dragged() || drag_resp.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }

    let colors = [
        Color32::from_rgb(0xFF, 0x5F, 0x57), // close
        Color32::from_rgb(0xFE, 0xBC, 0x2E), // minimize
        Color32::from_rgb(0x28, 0xC8, 0x40), // maximize
    ];
    let mut close_clicked = false;
    let mut minimize_clicked = false;
    let mut maximize_clicked = false;
    for (i, color) in colors.iter().enumerate() {
        let center = pos2(bar.left() + 18.0 + i as f32 * 20.0, bar.center().y);
        let hit = Rect::from_center_size(center, Vec2::splat(20.0));
        let resp = ui
            .interact(hit, egui::Id::new(("aurora_traffic_light", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover_t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered() || resp.is_pointer_button_down_on());
        let pressed = resp.is_pointer_button_down_on();
        let mut fill = *color;
        if hover_t > 0.001 {
            fill = theme::lerp_color(fill, Color32::WHITE, 0.14 * hover_t);
        }
        if pressed {
            fill = theme::lerp_color(fill, Color32::BLACK, 0.16);
        }
        let radius = 6.0_f32 + 0.25 * hover_t;
        painter.circle_filled(center, radius, fill);
        painter.circle_stroke(
            center,
            radius,
            Stroke::new(1.0, Color32::from_black_alpha(0x38)),
        );
        let symbol_a = (hover_t * 210.0).round().clamp(0.0, 255.0) as u8;
        if symbol_a > 0 {
            let ink = Color32::from_rgba_unmultiplied(0x2A, 0x18, 0x10, symbol_a);
            let stroke = Stroke::new(1.35, ink);
            match i {
                0 => {
                    painter.line_segment([center + vec2(-2.6, -2.6), center + vec2(2.6, 2.6)], stroke);
                    painter.line_segment([center + vec2(-2.6, 2.6), center + vec2(2.6, -2.6)], stroke);
                }
                1 => {
                    painter.line_segment([center + vec2(-3.2, 0.0), center + vec2(3.2, 0.0)], stroke);
                }
                _ => {
                    // Small diagonal expand arrows.
                    painter.line_segment([center + vec2(-3.0, -3.0), center + vec2(2.2, -3.0)], stroke);
                    painter.line_segment([center + vec2(-3.0, -3.0), center + vec2(-3.0, 2.2)], stroke);
                    painter.line_segment([center + vec2(3.0, 3.0), center + vec2(-2.2, 3.0)], stroke);
                    painter.line_segment([center + vec2(3.0, 3.0), center + vec2(3.0, -2.2)], stroke);
                }
            }
        }
        if resp.clicked() {
            match i {
                0 => close_clicked = true,
                1 => minimize_clicked = true,
                _ => maximize_clicked = true,
            }
        }
    }
    if close_clicked {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    } else if minimize_clicked {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    } else if maximize_clicked {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }

    draw_resize_handles(ui, full);
}

#[cfg(not(target_os = "linux"))]
pub fn draw(_app: &mut App, _ui: &mut egui::Ui, _full: Rect) {}

#[cfg(target_os = "linux")]
fn draw_resize_handles(ui: &mut egui::Ui, rect: Rect) {
    use egui::ResizeDirection;
    const T: f32 = 5.0;
    let handles: [(Rect, ResizeDirection, egui::CursorIcon); 8] = [
        (Rect::from_min_size(rect.left_top(), vec2(T, T)), ResizeDirection::NorthWest, egui::CursorIcon::ResizeNwSe),
        (Rect::from_min_size(pos2(rect.center().x - 18.0, rect.top()), vec2(36.0, T)), ResizeDirection::North, egui::CursorIcon::ResizeVertical),
        (Rect::from_min_size(pos2(rect.right() - T, rect.top()), vec2(T, T)), ResizeDirection::NorthEast, egui::CursorIcon::ResizeNeSw),
        (Rect::from_min_size(pos2(rect.left(), rect.center().y - 18.0), vec2(T, 36.0)), ResizeDirection::West, egui::CursorIcon::ResizeHorizontal),
        (Rect::from_min_size(pos2(rect.right() - T, rect.center().y - 18.0), vec2(T, 36.0)), ResizeDirection::East, egui::CursorIcon::ResizeHorizontal),
        (Rect::from_min_size(rect.left_bottom() - vec2(0.0, T), vec2(T, T)), ResizeDirection::SouthWest, egui::CursorIcon::ResizeNeSw),
        (Rect::from_min_size(pos2(rect.center().x - 18.0, rect.bottom() - T), vec2(36.0, T)), ResizeDirection::South, egui::CursorIcon::ResizeVertical),
        (Rect::from_min_size(rect.right_bottom() - vec2(T, T), vec2(T, T)), ResizeDirection::SouthEast, egui::CursorIcon::ResizeNwSe),
    ];
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    for (i, (hit, dir, cursor)) in handles.iter().enumerate() {
        let resp = ui.interact(*hit, egui::Id::new(("aurora_resize_edge", i)), Sense::hover());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(*cursor);
            if pressed {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(*dir));
            }
        }
    }
}
