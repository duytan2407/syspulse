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
    let (init_size, init_pos) = compute_initial_window_geometry();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("SysPulse — Giám sát CPU & GPU")
        .with_inner_size(init_size)
        .with_min_inner_size([680.0, 480.0]);

    if let Some(pos) = init_pos {
        viewport = viewport.with_position(pos);
    }

    let options = eframe::NativeOptions {
        viewport,
        persist_window: false,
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

/// Tính kích thước (tỉ lệ ~16:9 cân đối) và vị trí căn giữa theo vùng làm việc của màn hình chính.
fn compute_initial_window_geometry() -> ([f32; 2], Option<[f32; 2]>) {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct Rect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }

        const SPI_GETWORKAREA: u32 = 0x0030;
        extern "system" {
            fn SystemParametersInfoW(
                ui_action: u32,
                ui_param: u32,
                pv_param: *mut Rect,
                f_win_ini: u32,
            ) -> i32;
            fn GetDpiForSystem() -> u32;
        }

        unsafe {
            let mut rc = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rc, 0) != 0 {
                let dpi = GetDpiForSystem();
                let scale = if dpi >= 96 { dpi as f32 / 96.0 } else { 1.0 };
                let work_w = ((rc.right - rc.left) as f32 / scale).max(720.0);
                let work_h = ((rc.bottom - rc.top) as f32 / scale).max(520.0);

                // Giữ tỉ lệ 16:9 gọn gàng (~78% chiều rộng, chừa thoáng cho thanh tiêu đề + Taskbar).
                let max_w = (work_w * 0.78).clamp(840.0, 1360.0).min(work_w - 32.0);
                let max_h = (work_h - 84.0).max(480.0).min(work_h * 0.86);

                let mut w = max_w;
                let mut h = w * 9.0 / 16.0;
                if h > max_h {
                    h = max_h;
                    w = (h * 16.0 / 9.0).min(max_w);
                }

                let origin_x = rc.left as f32 / scale;
                let origin_y = rc.top as f32 / scale;
                let pos_x = origin_x + ((work_w - w) * 0.5).max(0.0);
                let pos_y = origin_y + ((work_h - h - 32.0) * 0.5).max(0.0);

                return ([w.round(), h.round()], Some([pos_x.round(), pos_y.round()]));
            }
        }
    }

    ([1280.0, 720.0], None)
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
