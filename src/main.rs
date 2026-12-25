#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod app;
mod assets {
    include!(concat!(env!("OUT_DIR"), "/assets_gen.rs"));
}
mod audio;
mod chrome;
mod config;
mod discord;
mod discover;
mod i18n;
mod i18n_data;
mod images;
mod lyrics;
mod model;
mod mpris;
mod overlays;
mod pages_library;
mod platform;
mod pages_special;
mod splash;
mod state;
mod theme;
mod titlebar;
mod translation;
mod updater;
mod widgets;

use std::sync::Arc;

use eframe::egui;
use model::Paths;

fn window_icon() -> Option<Arc<egui::IconData>> {
    let bytes = assets::asset_bytes("appicon/aurora_256.png")?;
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(Arc::new(egui::IconData { rgba: img.into_raw(), width: w, height: h }))
}

fn main() -> eframe::Result {
    let paths = Paths::default_paths();
    paths.ensure();
    let cfg = config::load_config(&paths);
    let initial_zoom = cfg.zoom_factor;
    let mode = cfg.window_mode.to_lowercase();
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([cfg.window_width.max(800) as f32, cfg.window_height.max(600) as f32])
        .with_min_inner_size([800.0, 600.0])
        .with_maximized(mode == "maximized")
        .with_fullscreen(mode == "fullscreen")
        .with_app_id(model::APP_ID)
        .with_title(model::APP_NAME);
    #[cfg(target_os = "linux")]
    {
        // Custom macOS-style title bar hides native decorations; disabling it
        // restores the desktop's native window chrome.
        viewport = viewport.with_decorations(!cfg.mac_titlebar);
    }
    if let Some(icon) = window_icon() { viewport = viewport.with_icon(icon); }

    let mut wgpu_cfg = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_cfg.present_mode = eframe::wgpu::PresentMode::AutoVsync;
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_cfg.wgpu_setup {
        #[cfg(target_os = "windows")]
        {
            setup.instance_descriptor.backends =
                eframe::wgpu::Backends::DX12 | eframe::wgpu::Backends::VULKAN;
        }
        #[cfg(not(target_os = "windows"))]
        {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::VULKAN;
        }
        setup.power_preference = eframe::wgpu::PowerPreference::HighPerformance;
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: wgpu_cfg,
        ..Default::default()
    };
    eframe::run_native(
        model::APP_ID,
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            // Restore the user's saved egui zoom factor before the first pass.
            cc.egui_ctx.options_mut(|o| o.zoom_factor = initial_zoom);
            Ok(Box::new(state::App::new(paths, cfg)))
        }),
    )
}
