#![windows_subsystem = "windows"]

mod app;
mod icons;
mod model;
mod scanner;
mod snapshot;
mod treemap;

use app::{Page, StoriumApp};
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let initial_path = args
        .windows(2)
        .find(|w| w[0] == "--scan")
        .map(|w| PathBuf::from(&w[1]));
    let initial_page = args
        .windows(2)
        .find(|w| w[0] == "--page")
        .and_then(|w| match w[1].as_str() {
            "log" => Some(Page::Log),
            "overview" => Some(Page::Overview),
            _ => None,
        });
    let initial_modal = args
        .windows(2)
        .find(|w| w[0] == "--modal")
        .map(|w| w[1].clone());
    let force_dark = args.iter().any(|a| a == "--dark");
    let screenshot_out = args
        .windows(2)
        .find(|w| w[0] == "--screenshot")
        .map(|w| PathBuf::from(&w[1]));
    let auto_save_snapshot = args.iter().any(|a| a == "--save-snapshot");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Storium")
            .with_decorations(false)
            .with_transparent(true)
            .with_inner_size([1264.0, 804.0])
            .with_min_inner_size([980.0, 660.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Storium",
        options,
        Box::new(move |cc| {
            Ok(Box::new(StoriumApp::with_options(
                initial_path,
                initial_page,
                initial_modal,
                force_dark,
                screenshot_out,
                auto_save_snapshot,
                &cc.egui_ctx,
            )))
        }),
    )
}
