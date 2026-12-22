#![windows_subsystem = "windows"]

mod app;
mod icons;
mod model;
mod safety;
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

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Storium")
        .with_decorations(false)
        .with_inner_size([1160.0, 690.0])
        .with_min_inner_size([900.0, 540.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/storium.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Storium",
        options,
        Box::new(move |cc| {
            apply_dwm_shadow(cc);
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

#[cfg(windows)]
fn apply_dwm_shadow(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    struct Margins {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const Margins) -> i32;
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const u32,
            cb_attribute: u32,
        ) -> i32;
    }

    if let Ok(handle) = cc.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get() as isize;
            // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2
            let corner_pref: u32 = 2;
            // DWMWA_NCRENDERING_POLICY = 2, DWMNCRP_ENABLED = 2
            let ncrp: u32 = 2;
            let margins = Margins {
                cx_left_width: 1,
                cx_right_width: 1,
                cy_top_height: 1,
                cy_bottom_height: 1,
            };
            unsafe {
                DwmSetWindowAttribute(hwnd, 2, &ncrp, std::mem::size_of::<u32>() as u32);
                DwmSetWindowAttribute(hwnd, 33, &corner_pref, std::mem::size_of::<u32>() as u32);
                DwmExtendFrameIntoClientArea(hwnd, &margins);
            }
        }
    }
}

#[cfg(not(windows))]
fn apply_dwm_shadow(_cc: &eframe::CreationContext<'_>) {}
