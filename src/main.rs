// Hide the console window on Windows.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod app;
#[cfg(test)]
mod demo;
mod platform;
mod posters;
mod settings;
mod settings_view;
mod theme;
mod update;
mod widgets;

use eframe::egui;

fn main() {
    let settings = settings::Settings::load();
    fmm_core::log::set(settings.logs);
    fmm_core::log::write(&format!("Flash Media Manager {} started", update::current()));
    std::panic::set_hook(Box::new(|i| fmm_core::log::write(&format!("Crash: {i}"))));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Flash Media Manager")
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/icon_128.rgba").to_vec(), width: 128, height: 128 })
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([860.0, 560.0])
            .with_decorations(false),
        centered: true,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("Flash Media Manager", options, Box::new(|cc| Ok(Box::new(app::App::new(cc.egui_ctx.clone(), settings))))) {
        fmm_core::log::write(&format!("The window couldn't open: {e}"));
    }
}
