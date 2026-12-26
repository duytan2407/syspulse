#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod charts;
mod collector;
mod config;
mod fps;
mod metrics;
mod overlay;
mod pawnio;
mod shared_osd;
mod tray;

use std::sync::Arc;

use app::HwMonitorApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SysPulse — Giám sát CPU & GPU")
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([720.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "SysPulse",
        options,
        Box::new(|cc| {
            setup_vietnamese_fonts(&cc.egui_ctx);
            Ok(Box::new(HwMonitorApp::new(cc)))
        }),
    )
}

/// Nạp font hệ thống có hỗ trợ đầy đủ dấu tiếng Việt (Segoe UI trên Windows,
/// DejaVu/Noto trên Linux/macOS) để chữ hiển thị sắc nét, không lỗi glyph.
fn setup_vietnamese_fonts(ctx: &egui::Context) {
    let candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\segoeui.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\arial.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\tahoma.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        #[cfg(target_os = "linux")]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "system_vn".to_owned(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );

            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "system_vn".to_owned());

            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("system_vn".to_owned());

            ctx.set_fonts(fonts);
            return;
        }
    }
}
