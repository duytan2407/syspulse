//! Lưu và nạp cấu hình người dùng tại `%APPDATA%\SysPulse\config.json`
//! (dùng `serde_json::Value` trực tiếp, không cần thêm crate `serde` derive).

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::overlay::{OsdConfig, OsdLayout, OsdPosition};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub interval_ms: u64,
    pub window_secs: f64,
    pub selected_gpu: usize,
    pub minimize_to_tray: bool,
    pub osd: OsdConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            window_secs: 60.0,
            selected_gpu: 0,
            minimize_to_tray: true,
            osd: OsdConfig::default(),
        }
    }
}

fn config_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("SysPulse").join("config.json");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("syspulse_config.json");
        }
    }
    PathBuf::from("syspulse_config.json")
}

fn pos_to_str(pos: OsdPosition) -> &'static str {
    match pos {
        OsdPosition::TopLeft => "top_left",
        OsdPosition::TopCenter => "top_center",
        OsdPosition::TopRight => "top_right",
        OsdPosition::MiddleLeft => "middle_left",
        OsdPosition::MiddleRight => "middle_right",
        OsdPosition::BottomLeft => "bottom_left",
        OsdPosition::BottomCenter => "bottom_center",
        OsdPosition::BottomRight => "bottom_right",
    }
}

fn str_to_pos(s: &str) -> OsdPosition {
    match s {
        "top_center" => OsdPosition::TopCenter,
        "top_right" => OsdPosition::TopRight,
        "middle_left" => OsdPosition::MiddleLeft,
        "middle_right" => OsdPosition::MiddleRight,
        "bottom_left" => OsdPosition::BottomLeft,
        "bottom_center" => OsdPosition::BottomCenter,
        "bottom_right" => OsdPosition::BottomRight,
        _ => OsdPosition::TopLeft,
    }
}

fn layout_to_str(l: OsdLayout) -> &'static str {
    match l {
        OsdLayout::Vertical => "vertical",
        OsdLayout::Horizontal => "horizontal",
        OsdLayout::Graph => "graph",
    }
}

fn str_to_layout(s: &str) -> OsdLayout {
    match s {
        "horizontal" => OsdLayout::Horizontal,
        "graph" => OsdLayout::Graph,
        _ => OsdLayout::Vertical,
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            return Self::default();
        };

        let mut cfg = Self::default();
        if let Some(ms) = v.get("interval_ms").and_then(Value::as_u64) {
            if matches!(ms, 500 | 1000 | 2000) {
                cfg.interval_ms = ms;
            }
        }
        if let Some(w) = v.get("window_secs").and_then(Value::as_f64) {
            if [30.0, 60.0, 120.0, 300.0].contains(&w) {
                cfg.window_secs = w;
            }
        }
        if let Some(g) = v.get("selected_gpu").and_then(Value::as_u64) {
            cfg.selected_gpu = g as usize;
        }
        if let Some(b) = v.get("minimize_to_tray").and_then(Value::as_bool) {
            cfg.minimize_to_tray = b;
        }

        if let Some(osd) = v.get("osd") {
            if let Some(b) = osd.get("enabled").and_then(Value::as_bool) {
                cfg.osd.enabled = b;
            }
            if let Some(s) = osd.get("position").and_then(Value::as_str) {
                cfg.osd.position = str_to_pos(s);
            }
            if let Some(s) = osd.get("layout").and_then(Value::as_str) {
                cfg.osd.layout = str_to_layout(s);
            }
            if let Some(n) = osd.get("font_size").and_then(Value::as_i64) {
                cfg.osd.font_size = (n as i32).clamp(11, 32);
            }
            if let Some(n) = osd.get("opacity_pct").and_then(Value::as_u64) {
                cfg.osd.opacity_pct = (n as u8).clamp(35, 100);
            }
            if let Some(n) = osd.get("offset_x").and_then(Value::as_i64) {
                cfg.osd.offset_x = (n as i32).clamp(0, 400);
            }
            if let Some(n) = osd.get("offset_y").and_then(Value::as_i64) {
                cfg.osd.offset_y = (n as i32).clamp(0, 400);
            }
            if let Some(n) = osd.get("monitor_index").and_then(Value::as_u64) {
                cfg.osd.monitor_index = n as usize;
            }
            if let Some(b) = osd.get("show_fps").and_then(Value::as_bool) {
                cfg.osd.show_fps = b;
            }
            if let Some(b) = osd.get("show_cpu").and_then(Value::as_bool) {
                cfg.osd.show_cpu = b;
            }
            if let Some(b) = osd.get("show_gpu").and_then(Value::as_bool) {
                cfg.osd.show_gpu = b;
            }
            if let Some(b) = osd.get("show_ram").and_then(Value::as_bool) {
                cfg.osd.show_ram = b;
            }
            if let Some(b) = osd.get("show_vram").and_then(Value::as_bool) {
                cfg.osd.show_vram = b;
            }
            if let Some(b) = osd.get("show_clocks").and_then(Value::as_bool) {
                cfg.osd.show_clocks = b;
            }
            if let Some(b) = osd.get("fullscreen_hook").and_then(Value::as_bool) {
                cfg.osd.fullscreen_hook = b;
            }
        }

        cfg
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let val = json!({
            "interval_ms": self.interval_ms,
            "window_secs": self.window_secs,
            "selected_gpu": self.selected_gpu,
            "minimize_to_tray": self.minimize_to_tray,
            "osd": {
                "enabled": self.osd.enabled,
                "position": pos_to_str(self.osd.position),
                "layout": layout_to_str(self.osd.layout),
                "font_size": self.osd.font_size,
                "opacity_pct": self.osd.opacity_pct,
                "offset_x": self.osd.offset_x,
                "offset_y": self.osd.offset_y,
                "monitor_index": self.osd.monitor_index,
                "show_fps": self.osd.show_fps,
                "show_cpu": self.osd.show_cpu,
                "show_gpu": self.osd.show_gpu,
                "show_ram": self.osd.show_ram,
                "show_vram": self.osd.show_vram,
                "show_clocks": self.osd.show_clocks,
                "fullscreen_hook": self.osd.fullscreen_hook,
            }
        });
        if let Ok(pretty) = serde_json::to_string_pretty(&val) {
            let _ = std::fs::write(&path, pretty);
        }
    }
}
