// Aplicación de ventana: en Windows no se abre consola (ni en debug ni en release).
#![windows_subsystem = "windows"]

mod attachments;
mod chapters;
mod checks;
mod config;
mod download;
mod formats;
mod i18n;
mod language;
mod media;
mod metadata;
mod mux;
mod player;
mod project;
mod tools;
mod ui;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MuxForge")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([900.0, 500.0])
            .with_drag_and_drop(true)
            // RGBA crudo generado por assets/make_icon.ps1 (así no hace falta decodificar PNG).
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/icon_64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "MuxForge",
        options,
        Box::new(|cc| Ok(Box::new(ui::MuxForgeApp::new(cc)))),
    )
}
