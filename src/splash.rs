//! Launch splash screen: a black canvas with a soft rose aurora glow, film
//! grain, the Aurora app icon and animated "Aurora / Based on Aura" wordmark.
//! The animation timing and flow follow the Aura splash design.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::model::APP_BRAND;
use crate::widgets;

const BLOB_COLORS: [(u8, u8, u8); 4] = [
    (0xFF, 0x57, 0x72),
    (0xFF, 0x3C, 0x61),
    (0xFF, 0x74, 0x87),
    (0xFF, 0xC4, 0xCF),
];

#[derive(Clone, Copy)]
struct SplashTiming {
    logo_delay: f32,
    logo_dur: f32,
    glow_delay: f32,
    glow_dur: f32,
    name_delay: f32,
    name_dur: f32,
    sub_delay: f32,
    sub_dur: f32,
    min_dur: f32,
    fade_dur: f32,
    reduced: bool,
}

pub fn motion_reduced(motion: &str) -> bool {
    matches!(
        motion.trim().to_ascii_lowercase().as_str(),
        "reduced" | "reduce" | "minimal" | "low" | "off" | "none" | "calm"
    )
}

fn timing_for(reduced: bool) -> SplashTiming {
    if reduced {
        SplashTiming {
            logo_delay: 0.0,
            logo_dur: 0.18,
            glow_delay: 0.0,
            glow_dur: 0.32,
            name_delay: 0.06,
            name_dur: 0.22,
            sub_delay: 0.10,
            sub_dur: 0.18,
            min_dur: 0.75,
            fade_dur: 0.30,
            reduced: true,
        }
    } else {
        SplashTiming {
            logo_delay: 0.12,
            logo_dur: 0.62,
            glow_delay: 0.22,
            glow_dur: 1.10,
            name_delay: 0.60,
            name_dur: 0.85,
            sub_delay: 0.80,
            sub_dur: 0.70,
            min_dur: 2.30,
            fade_dur: 0.70,
            reduced: false,
        }
    }
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn smooth_motion01(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}

fn ease_out_cubic01(t: f32) -> f32 {
    let t = clamp01(t);
    let u = 1.0 - t;
    1.0 - u * u * u
}

fn splash_progress(elapsed: f32, delay: f32, dur: f32) -> f32 {
    if dur <= 0.0 {
        return 1.0;
    }
    clamp01((elapsed - delay) / dur)
}

struct SplashAssets {
    blobs: Vec<ColorImage>,
    icon: Option<ColorImage>,
}

struct GrainFrames {
    w: usize,
    h: usize,
    frames: Vec<ColorImage>,
}

pub struct SplashState {
    started: bool,
    start: Instant,
    done: bool,
    fading: bool,
    fade_start: Instant,
    fade_dur: f32,
    waiting_for_server: bool,
    saw_connecting: bool,
    blobs: Vec<TextureHandle>,
    icon: Option<TextureHandle>,
    asset_rx: Option<Receiver<SplashAssets>>,
    grain: Vec<TextureHandle>,
    grain_w: usize,
    grain_h: usize,
    grain_rx: Option<Receiver<GrainFrames>>,
    grain_failed: bool,
}

impl Default for SplashState {
    fn default() -> Self {
        let now = Instant::now();
        // Splash textures (procedural blobs + embedded icon decode) are built
        // on a worker so the first animated frames never hitch on the UI thread.
        let (asset_tx, asset_rx) = mpsc::channel::<SplashAssets>();
        let _ = std::thread::Builder::new()
            .name("aurora-splash-assets".into())
            .spawn(move || {
                let blobs = BLOB_COLORS
                    .iter()
                    .map(|&(r, g, b)| make_blob_image(r, g, b))
                    .collect();
                let icon = crate::assets::asset_bytes("appicon/aurora_256.png")
                    .and_then(|bytes| image::load_from_memory(bytes).ok())
                    .map(|img| {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw())
                    });
                let _ = asset_tx.send(SplashAssets { blobs, icon });
            });
        Self {
            started: false,
            start: now,
            done: false,
            fading: false,
            fade_start: now,
            fade_dur: 0.0,
            waiting_for_server: false,
            saw_connecting: false,
            blobs: Vec::new(),
            icon: None,
            asset_rx: Some(asset_rx),
            grain: Vec::new(),
            grain_w: 0,
            grain_h: 0,
            grain_rx: None,
            grain_failed: false,
        }
    }
}

impl SplashState {
    pub fn update(
        &mut self,
        now: Instant,
        connecting: bool,
        connected: bool,
        has_server: bool,
        reduced: bool,
    ) {
        if !self.started {
            self.started = true;
            self.start = now;
            if connecting {
                self.waiting_for_server = true;
                self.saw_connecting = true;
            } else if has_server && !connected {
                self.waiting_for_server = true;
                self.saw_connecting = false;
            }
        }
        if self.done {
            return;
        }
        if self.waiting_for_server {
            if connecting {
                self.saw_connecting = true;
            }
            let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
            if connected {
                self.waiting_for_server = false;
            } else if self.saw_connecting && !connecting {
                self.waiting_for_server = false;
            } else if !self.saw_connecting && !connecting && elapsed > 1.2 {
                self.waiting_for_server = false;
            }
        }
        let tim = timing_for(reduced);
        if !self.fading {
            let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
            if elapsed >= tim.min_dur && !self.waiting_for_server && !connecting {
                self.fading = true;
                self.fade_start = now;
                self.fade_dur = tim.fade_dur;
            }
            return;
        }
        if self.fade_dur <= 0.0 {
            self.fade_dur = tim.fade_dur;
        }
        if now.saturating_duration_since(self.fade_start).as_secs_f32() >= self.fade_dur {
            self.done = true;
        }
    }

    pub fn opaque(&self) -> bool {
        self.started && !self.done && !self.fading
    }

    pub fn is_done(&self) -> bool {
        self.done
    }

    pub fn opacity(&self, now: Instant, reduced: bool) -> f32 {
        if !self.started || self.done {
            return 0.0;
        }
        if !self.fading {
            return 1.0;
        }
        let dur = if self.fade_dur > 0.0 {
            self.fade_dur
        } else {
            timing_for(reduced).fade_dur
        };
        let p = clamp01(now.saturating_duration_since(self.fade_start).as_secs_f32() / dur.max(0.001));
        1.0 - smooth_motion01(p)
    }

    fn ensure_assets(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.asset_rx.as_ref() else { return; };
        match rx.try_recv() {
            Ok(assets) => {
                for (i, image) in assets.blobs.into_iter().enumerate() {
                    let handle = ctx.load_texture(
                        format!("aura_splash_blob_{i}"),
                        image,
                        TextureOptions::LINEAR,
                    );
                    self.blobs.push(handle);
                }
                if let Some(image) = assets.icon {
                    self.icon = Some(ctx.load_texture(
                        "aura_splash_icon",
                        image,
                        TextureOptions::LINEAR,
                    ));
                }
                self.asset_rx = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => { self.asset_rx = None; }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, now: Instant, reduced: bool, alpha: f32) {
        if !self.started || self.done || alpha <= 0.001 {
            return;
        }
        let ctx = ui.ctx().clone();
        self.ensure_assets(&ctx);
        let screen = ui.max_rect();
        let w = screen.width();
        let h = screen.height();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let painter = ui.painter().with_clip_rect(screen);
        let alpha = clamp01(alpha);
        let bg_a = (alpha * 255.0).round() as u8;
        if bg_a > 0 {
            painter.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, bg_a));
        }

        let elapsed = now.saturating_duration_since(self.start).as_secs_f32().max(0.0);
        let tim = timing_for(reduced);
        let glow_p = smooth_motion01(splash_progress(elapsed, tim.glow_delay, tim.glow_dur));
        let logo_p = ease_out_cubic01(splash_progress(elapsed, tim.logo_delay, tim.logo_dur));
        let logo_alpha = smooth_motion01(clamp01(splash_progress(
            elapsed,
            tim.logo_delay,
            tim.logo_dur * 1.15,
        )));
        let name_p = splash_progress(elapsed, tim.name_delay, tim.name_dur);
        let sub_p = splash_progress(elapsed, tim.sub_delay, tim.sub_dur);
        let shift_p = if reduced { 1.0 } else { ease_out_cubic01(name_p) };

        if glow_p > 0.001 && self.blobs.len() >= 4 {
            let boxes = blob_boxes(w, h, elapsed, glow_p);
            for i in 0..4 {
                let b = &boxes[i];
                let op = b.opacity * alpha;
                if op <= 0.001 || b.w <= 0.0 || b.h <= 0.0 {
                    continue;
                }
                let rect = Rect::from_center_size(Pos2::new(b.cx, b.cy), Vec2::new(b.w, b.h));
                painter.image(
                    self.blobs[i].id(),
                    rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    Color32::from_white_alpha((clamp01(op) * 255.0).round() as u8),
                );
            }
            self.draw_grain(&ctx, &painter, screen, elapsed, tim, &boxes, alpha);
        }

        // ---- wordmark layout: icon on the left, Aurora / Based on Aura on the right ----
        let min_dim = w.min(h);
        let aura_px = (min_dim * 0.115).clamp(44.0, 96.0);
        let sub_px = (aura_px * 0.255).clamp(12.0, 24.0);
        let aura_galley = ui.fonts(|f| {
            f.layout_no_wrap(
                APP_BRAND.to_string(),
                widgets::heading_font(aura_px),
                Color32::WHITE,
            )
        });
        let sub = widgets::layout_brand_subline(
            ui,
            sub_px,
            (sub_px * 1.16).min(28.0),
            Color32::WHITE,
        );
        let aura_dims = aura_galley.size();
        let sub_dims = sub.size;

        let logo_h = aura_dims.y * 0.72;
        let logo_w = logo_h; // square app icon tile
        let gap = logo_h * 0.26;
        let text_w = aura_dims.x.max(sub_dims.x);
        let total_w = logo_w + gap + text_w;
        let final_logo_x = w * 0.5 - total_w * 0.5;
        let final_text_x = final_logo_x + logo_w + gap;
        let sub_overlap = aura_px * 0.22;
        let block_h = aura_dims.y + sub_dims.y - sub_overlap;
        let center_y = h * 0.46;
        let aura_y = center_y - block_h * 0.5;
        let sub_y = aura_y + aura_dims.y - sub_overlap;

        let mut logo_x = final_logo_x;
        if !reduced {
            let centered_x = w * 0.5 - logo_w * 0.5;
            logo_x = centered_x + (final_logo_x - centered_x) * shift_p;
        }
        let logo_y = aura_y + aura_dims.y * 0.5 - logo_h * 0.5;

        let name_ease = if reduced { 1.0 } else { ease_out_cubic01(name_p) };
        let aura_x = if reduced {
            final_text_x
        } else {
            final_text_x + (1.0 - name_ease) * (-text_w - logo_w * 0.45)
        };
        let clip_left = (logo_x + logo_w * 0.72).max(0.0);
        let clip_rect = Rect::from_min_max(Pos2::new(clip_left, 0.0), Pos2::new(w, h));
        let clip_painter = painter.with_clip_rect(clip_rect);

        let name_alpha = smooth_motion01(clamp01(name_p * 1.35)) * alpha;
        if name_p > 0.0 && name_alpha > 0.001 {
            let shape = egui::epaint::TextShape::new(
                Pos2::new(aura_x, aura_y),
                aura_galley.clone(),
                Color32::WHITE,
            )
            .with_override_text_color(Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (name_alpha * 255.0).round() as u8,
            ));
            clip_painter.add(shape);
        }

        let sub_alpha = smooth_motion01(clamp01(sub_p)) * alpha;
        if sub_p > 0.0 && sub_alpha > 0.001 {
            let sub_ease = if reduced { 1.0 } else { ease_out_cubic01(sub_p) };
            let sub_x = if reduced {
                final_text_x
            } else {
                final_text_x + (1.0 - sub_ease) * (-sub_dims.x - gap * 1.5)
            };
            let sub_color = Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (0xE0 as f32 / 255.0 * sub_alpha * 255.0).round() as u8,
            );
            let prefix_shape = egui::epaint::TextShape::new(
                Pos2::new(sub_x, sub_y) + sub.prefix_offset,
                sub.prefix.clone(),
                Color32::WHITE,
            )
            .with_override_text_color(sub_color);
            let accent_shape = egui::epaint::TextShape::new(
                Pos2::new(sub_x, sub_y) + sub.accent_offset,
                sub.accent.clone(),
                Color32::WHITE,
            )
            .with_override_text_color(sub_color);
            clip_painter.add(prefix_shape);
            clip_painter.add(accent_shape);
        }

        if logo_alpha > 0.001 {
            let logo_scale = if reduced {
                1.0
            } else {
                0.72 + 0.28 * logo_p
            };
            let rect = Rect::from_center_size(
                Pos2::new(logo_x + logo_w * 0.5, logo_y + logo_h * 0.5),
                Vec2::new(logo_w * logo_scale, logo_h * logo_scale),
            );
            if let Some(icon) = &self.icon {
                painter.image(
                    icon.id(),
                    rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    Color32::from_white_alpha((clamp01(logo_alpha * alpha) * 255.0).round() as u8),
                );
            }
        }
    }

    fn draw_grain(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        screen: Rect,
        elapsed: f32,
        tim: SplashTiming,
        boxes: &[BlobBox; 4],
        alpha: f32,
    ) {
        let w = screen.width();
        let h = screen.height();
        if w <= 0.0 || h <= 0.0 || !tim.reduced && alpha <= 0.001 {
            return;
        }
        let max_dim = w.max(h);
        let nw = ((400.0 * w / max_dim).floor() as isize).max(1) as usize;
        let nh = ((400.0 * h / max_dim).floor() as isize).max(1) as usize;

        if let Some(rx) = self.grain_rx.as_ref() {
            match rx.try_recv() {
                Ok(grain) => {
                    self.grain = grain
                        .frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, image)| {
                            ctx.load_texture(
                                format!("aura_splash_grain_{i}"),
                                image,
                                TextureOptions::LINEAR,
                            )
                        })
                        .collect();
                    self.grain_w = grain.w;
                    self.grain_h = grain.h;
                    self.grain_rx = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.grain_rx = None;
                    self.grain_failed = true;
                }
            }
        }

        // The per-pixel grain is baked once on a worker thread for a small set
        // of frames and then cycled. Regenerating a 400px noise mask every
        // update stalled the splash animation on the UI thread.
        if (self.grain.is_empty() || self.grain_w != nw || self.grain_h != nh)
            && self.grain_rx.is_none()
            && !self.grain_failed
        {
            if !self.grain.is_empty() {
                self.grain.clear();
            }
            let (tx, rx) = mpsc::channel::<GrainFrames>();
            let boxes_copy = *boxes;
            let spawned = std::thread::Builder::new()
                .name("aurora-splash-grain".into())
                .spawn(move || {
                    let frames = make_grain_frames(w, h, nw, nh, boxes_copy, 4);
                    let _ = tx.send(GrainFrames { w: nw, h: nh, frames });
                });
            if spawned.is_ok() {
                self.grain_rx = Some(rx);
            } else {
                self.grain_failed = true;
            }
        }

        if !self.grain.is_empty() && self.grain_w == nw && self.grain_h == nh {
            let frame: u64 = if tim.reduced {
                0
            } else {
                (elapsed / (1.0 / 8.0)).max(0.0) as u64
            };
            let handle = &self.grain[(frame as usize) % self.grain.len()];
            painter.image(
                handle.id(),
                screen,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::from_white_alpha((clamp01(alpha) * 255.0).round() as u8),
            );
        }
    }
}

fn make_grain_frames(
    w: f32,
    h: f32,
    nw: usize,
    nh: usize,
    boxes: [BlobBox; 4],
    frame_count: usize,
) -> Vec<ColorImage> {
    const STRENGTH: f32 = 0.09;
    let sx = w / nw as f32;
    let sy = h / nh as f32;
    let mut frames = Vec::with_capacity(frame_count);
    for frame in 0..frame_count {
        let mut pixels = vec![Color32::TRANSPARENT; nw * nh];
        let mut seed: u64 = 0xA0FA2026C0FFEE11u64
            ^ ((frame as u64).wrapping_add(1)).wrapping_mul(0x9E3779B97F4A7C15u64);
        for y in 0..nh {
            let py = (y as f32 + 0.5) * sy;
            for x in 0..nw {
                let px = (x as f32 + 0.5) * sx;
                let mut mask = 0.0f32;
                for b in &boxes {
                    if b.opacity <= 0.001 || b.w <= 0.0 || b.h <= 0.0 {
                        continue;
                    }
                    let dx = (px - b.cx) / (b.w * 0.5);
                    let dy = (py - b.cy) / (b.h * 0.5);
                    let d2 = dx * dx + dy * dy;
                    if d2 >= 1.0 {
                        continue;
                    }
                    let f = 1.0 - d2.sqrt();
                    mask += f * f * (3.0 - 2.0 * f) * b.opacity;
                }
                if mask <= 0.001 {
                    continue;
                }
                let v = split_mix64(&mut seed);
                let n = ((((v >> 40) & 0xFFFF) as f32 / 65535.0) * 2.0) - 1.0;
                let av = ((mask * STRENGTH * n.abs()).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                if av == 0 {
                    continue;
                }
                pixels[y * nw + x] = if n >= 0.0 {
                    Color32::from_rgba_premultiplied(av, av, av, av)
                } else {
                    Color32::from_rgba_premultiplied(0, 0, 0, av)
                };
            }
        }
        frames.push(ColorImage {
            size: [nw, nh],
            pixels,
            source_size: Vec2::new(nw as f32, nh as f32),
        });
    }
    frames
}

fn make_blob_image(r: u8, g: u8, b: u8) -> ColorImage {
    const N: usize = 128;
    let mut data = Vec::with_capacity(N * N * 4);
    for y in 0..N {
        let dy = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
        for x in 0..N {
            let dx = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let d = (dx * dx + dy * dy).sqrt();
            let a = if d >= 1.0 {
                0.0
            } else {
                let f = 1.0 - d;
                smooth_motion01(f)
            };
            data.extend_from_slice(&[
                r,
                g,
                b,
                (clamp01(a) * 255.0).round() as u8,
            ]);
        }
    }
    ColorImage::from_rgba_unmultiplied([N, N], &data)
}

#[derive(Clone, Copy)]
struct BlobBox {
    cx: f32,
    cy: f32,
    w: f32,
    h: f32,
    opacity: f32,
}

fn blob_boxes(w: f32, h: f32, elapsed: f32, glow_p: f32) -> [BlobBox; 4] {
    let scale_base = w.min(h);
    let aspect = w / h.max(1.0);
    let wide = (1.0 + (aspect - 1.0) * 0.65).clamp(1.0, 2.8);
    let breath = 0.62 + 0.38 * glow_p;
    let pulse = 1.0 + 0.04 * glow_p * (elapsed * 0.5).sin();
    [
        BlobBox {
            cx: w * 0.42 + (elapsed * 0.4).sin() * scale_base * 0.075,
            cy: h * 0.44 + (elapsed * 0.3).cos() * scale_base * 0.06,
            w: scale_base * 1.12 * breath * pulse * wide,
            h: scale_base * 1.12 * breath * pulse,
            opacity: glow_p * 0.20,
        },
        BlobBox {
            cx: w * 0.58 + (elapsed * 0.35).cos() * scale_base * 0.06,
            cy: h * 0.51 + (elapsed * 0.45).sin() * scale_base * 0.07,
            w: scale_base * 0.97 * breath * pulse * wide,
            h: scale_base * 0.97 * breath * pulse,
            opacity: glow_p * 0.16,
        },
        BlobBox {
            cx: w * 0.50 + (elapsed * 0.5).sin() * scale_base * 0.05,
            cy: h * 0.63 + (elapsed * 0.35).cos() * scale_base * 0.05,
            w: scale_base * 0.92 * (0.66 + 0.34 * glow_p) * pulse * wide,
            h: scale_base * 0.92 * (0.66 + 0.34 * glow_p) * pulse,
            opacity: glow_p * 0.12,
        },
        BlobBox {
            cx: w * 0.52 + (elapsed * 0.6).cos() * scale_base * 0.14,
            cy: h * 0.43 + (elapsed * 0.4).sin() * scale_base * 0.12,
            w: scale_base * 0.76 * (0.55 + 0.45 * glow_p) * wide,
            h: scale_base * 0.76 * (0.55 + 0.45 * glow_p),
            opacity: glow_p * 0.08,
        },
    ]
}

fn split_mix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
