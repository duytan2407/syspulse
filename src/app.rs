use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};

use crate::charts::{draw_bar, draw_kpi_tile, draw_time_chart, power_color, temp_color, usage_color, ChartConfig, Palette};
use crate::collector::CollectorHandle;
use crate::config::AppConfig;
use crate::metrics::{CollectorConfig, HistoryData, MetricsSnapshot};
use crate::overlay::{
    list_monitors, MonitorDesc, OsdConfig, OsdHandle, OsdLayout, OsdPosition,
};
use crate::shared_osd::SharedOsdBridge;
use crate::tray::{TrayAction, TrayHandle};

pub struct HwMonitorApp {
    collector: CollectorHandle,
    osd: Arc<OsdHandle>,
    tray: TrayHandle,
    shared_osd: Arc<Mutex<SharedOsdBridge>>,
    osd_config: OsdConfig,
    monitors: Vec<MonitorDesc>,
    minimize_to_tray: bool,
    was_minimized: bool,
    show_osd_settings: bool,
    snapshot: MetricsSnapshot,
    history: HistoryData,
    interval_ms: u64,
    window_secs: f64,
    paused: bool,
    selected_gpu: usize,
    show_sensor_help: bool,
}

impl HwMonitorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_theme(&cc.egui_ctx);

        let saved = AppConfig::load();
        let initial_config = CollectorConfig {
            interval: Duration::from_millis(saved.interval_ms),
            paused: false,
        };
        let osd_config = saved.osd;
        let osd = Arc::new(OsdHandle::start(cc.egui_ctx.clone(), osd_config.clone()));
        let tray = TrayHandle::start(cc.egui_ctx.clone());
        let shared_osd = Arc::new(Mutex::new(SharedOsdBridge::new()));
        let collector = CollectorHandle::start(
            cc.egui_ctx.clone(),
            initial_config,
            Arc::clone(&osd),
            Arc::clone(&shared_osd),
        );
        let monitors = list_monitors();

        Self {
            collector,
            osd,
            tray,
            shared_osd,
            osd_config,
            monitors,
            minimize_to_tray: saved.minimize_to_tray,
            was_minimized: false,
            show_osd_settings: true,
            snapshot: MetricsSnapshot::default(),
            history: HistoryData::new(saved.window_secs),
            interval_ms: saved.interval_ms,
            window_secs: saved.window_secs,
            paused: false,
            selected_gpu: saved.selected_gpu,
            show_sensor_help: false,
        }
    }

    fn save_config(&self) {
        AppConfig {
            interval_ms: self.interval_ms,
            window_secs: self.window_secs,
            selected_gpu: self.selected_gpu,
            minimize_to_tray: self.minimize_to_tray,
            osd: self.osd_config.clone(),
        }
        .save();
    }

    fn publish_shared_osd(&self) {
        if self.osd_config.fullscreen_hook {
            let graphs = self.osd.graph_series(&self.osd_config);
            if let Ok(mut bridge) = self.shared_osd.lock() {
                bridge.publish_snapshot(&self.osd_config, &self.snapshot, self.selected_gpu, &graphs);
            }
        }
    }

    fn drain_snapshots(&mut self) {
        let mut received = false;
        while let Ok(snap) = self.collector.receiver.try_recv() {
            if self.selected_gpu >= snap.gpus.len() {
                self.selected_gpu = 0;
            }
            self.history.record(&snap, self.selected_gpu);
            self.snapshot = snap;
            received = true;
        }

        if received {
            let now = self.history.now_secs();
            self.history.cpu_usage.prune(now);
            self.history.cpu_temp.prune(now);
            self.history.cpu_power.prune(now);
            self.history.gpu_usage.prune(now);
            self.history.gpu_temp.prune(now);
            self.history.gpu_power.prune(now);
            self.history.fps.prune(now);
        }
    }
}

impl eframe::App for HwMonitorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Khi bấm thu nhỏ (Minimize), nếu bật chạy ẩn thì ẩn cửa sổ xuống khay hệ thống.
        // Nút X (close_requested) luôn thoát hẳn ứng dụng.
        let is_minimized = ctx.input(|i| i.viewport().minimized) == Some(true);
        if is_minimized && !self.was_minimized && self.minimize_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.was_minimized = is_minimized;

        while let Some(act) = self.tray.poll_action() {
            match act {
                TrayAction::ShowWindow => {
                    self.was_minimized = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::ToggleOsd => {
                    self.osd_config.enabled = !self.osd_config.enabled;
                    self.osd.update_config(&self.osd_config);
                    self.publish_shared_osd();
                    self.save_config();
                }
                TrayAction::Exit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        if let Some(enabled) = self.osd.take_hotkey_toggle() {
            self.osd_config.enabled = enabled;
            self.publish_shared_osd();
            self.save_config();
        }
        self.drain_snapshots();

        // Thanh tiêu đề và điều khiển.
        egui::TopBottomPanel::top("header_panel")
            .frame(
                egui::Frame::NONE
                    .fill(Palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                self.render_header(ui);
            });

        // Thanh trạng thái dưới cùng.
        egui::TopBottomPanel::bottom("footer_panel")
            .frame(
                egui::Frame::NONE
                    .fill(Palette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, Palette::BORDER))
                    .inner_margin(Margin::symmetric(16, 7)),
            )
            .show(ctx, |ui| {
                self.render_footer(ui);
            });

        // Nội dung chính: 2 cột CPU | GPU.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(Palette::BG_WINDOW)
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.show_osd_settings {
                        self.render_osd_settings_panel(ui);
                        ui.add_space(10.0);
                    }

                    if self.show_sensor_help {
                        self.render_sensor_help_banner(ui);
                        ui.add_space(10.0);
                    }

                    let use_two_columns = ui.available_width() >= 760.0;
                    if use_two_columns {
                        ui.columns(2, |cols| {
                            self.render_cpu_card(&mut cols[0]);
                            self.render_gpu_card(&mut cols[1]);
                        });
                    } else {
                        self.render_cpu_card(ui);
                        ui.add_space(12.0);
                        self.render_gpu_card(ui);
                    }
                });
            });

        // Dự phòng repaint nhẹ khi cửa sổ mở.
        ctx.request_repaint_after(Duration::from_millis(self.interval_ms.max(500)));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config();
        self.collector.stop();
        self.tray.stop();
        self.osd.stop();
    }
}

impl HwMonitorApp {
    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("SysPulse")
                    .size(18.0)
                    .strong()
                    .color(Palette::ACCENT_BLUE),
            );
            ui.label(
                RichText::new("Giám sát CPU & GPU")
                    .size(13.5)
                    .color(Palette::TEXT_SECONDARY),
            );

            ui.add_space(10.0);
            let status_color = if self.paused {
                Palette::ACCENT_AMBER
            } else {
                Palette::ACCENT_GREEN
            };
            let status_text = if self.paused {
                "● Tạm dừng"
            } else {
                "● Đang đo"
            };
            draw_badge(ui, status_text, status_color);

            if let Some(fps) = self.snapshot.fps {
                let fps_color = if fps >= 60.0 {
                    Palette::ACCENT_GREEN
                } else if fps >= 30.0 {
                    Palette::ACCENT_AMBER
                } else {
                    Palette::ACCENT_ROSE
                };
                let fps_label = match (self.snapshot.fps_1pct_low, self.snapshot.frametime_ms) {
                    (Some(low), Some(ms)) => format!("FPS: {fps:.0} · 1% {low:.0} ({ms:.1} ms)"),
                    (None, Some(ms)) => format!("FPS: {fps:.0} ({ms:.1} ms)"),
                    _ => format!("FPS: {fps:.0}"),
                };
                draw_badge(ui, &fps_label, fps_color);
            } else {
                draw_badge(ui, "FPS: --", Palette::TEXT_MUTED);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Xóa biểu đồ").clicked() {
                    self.history.clear();
                }

                let toggle_label = if self.paused { "Tiếp tục" } else { "Tạm dừng" };
                if ui.button(toggle_label).clicked() {
                    self.paused = !self.paused;
                    self.collector
                        .update_config(Duration::from_millis(self.interval_ms), self.paused);
                }

                let osd_gear_text = if self.show_osd_settings {
                    "Ẩn OSD ▾"
                } else {
                    "Cài đặt OSD"
                };
                if ui.button(osd_gear_text).clicked() {
                    self.show_osd_settings = !self.show_osd_settings;
                }

                let osd_btn_color = if self.osd_config.enabled {
                    Palette::ACCENT_GREEN
                } else {
                    Palette::TEXT_SECONDARY
                };
                let osd_btn_text = if self.osd_config.enabled {
                    "OSD: Bật"
                } else {
                    "OSD: Tắt"
                };
                let osd_btn = egui::Button::new(RichText::new(osd_btn_text).color(osd_btn_color));
                if ui
                    .add(osd_btn)
                    .on_hover_text("Bật/tắt lớp hiển thị ngoài game (Ctrl+Shift+O)")
                    .clicked()
                {
                    self.osd_config.enabled = !self.osd_config.enabled;
                    self.osd.update_config(&self.osd_config);
                    self.publish_shared_osd();
                    self.save_config();
                }

                // Chọn cửa sổ thời gian.
                let mut changed_window = false;
                egui::ComboBox::from_id_salt("window_secs")
                    .width(72.0)
                    .selected_text(format!("{:.0} giây", self.window_secs))
                    .show_ui(ui, |ui| {
                        changed_window |= ui
                            .selectable_value(&mut self.window_secs, 30.0, "30 giây")
                            .changed();
                        changed_window |= ui
                            .selectable_value(&mut self.window_secs, 60.0, "60 giây")
                            .changed();
                        changed_window |= ui
                            .selectable_value(&mut self.window_secs, 120.0, "120 giây")
                            .changed();
                        changed_window |= ui
                            .selectable_value(&mut self.window_secs, 300.0, "300 giây")
                            .changed();
                    });
                if changed_window {
                    self.history.set_window_secs(self.window_secs);
                    self.save_config();
                }

                ui.label(
                    RichText::new("Khung:")
                        .size(12.0)
                        .color(Palette::TEXT_SECONDARY),
                );

                // Chọn chu kỳ lấy mẫu.
                let mut changed_interval = false;
                egui::ComboBox::from_id_salt("interval_ms")
                    .width(66.0)
                    .selected_text(format!("{:.1}s", self.interval_ms as f32 / 1000.0))
                    .show_ui(ui, |ui| {
                        changed_interval |= ui
                            .selectable_value(&mut self.interval_ms, 500, "0.5s")
                            .changed();
                        changed_interval |= ui
                            .selectable_value(&mut self.interval_ms, 1000, "1.0s")
                            .changed();
                        changed_interval |= ui
                            .selectable_value(&mut self.interval_ms, 2000, "2.0s")
                            .changed();
                    });
                if changed_interval {
                    self.collector
                        .update_config(Duration::from_millis(self.interval_ms), self.paused);
                    self.save_config();
                }

                ui.label(
                    RichText::new("Chu kỳ:")
                        .size(12.0)
                        .color(Palette::TEXT_SECONDARY),
                );
            });
        });
    }

    fn render_footer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let cpu_temp_src = self.snapshot.cpu.temperature_source.unwrap_or("Không có");
            let cpu_pwr_src = self.snapshot.cpu.power_source.unwrap_or("Không có");
            let gpu_src = self
                .snapshot
                .gpus
                .get(self.selected_gpu)
                .map(|g| g.backend)
                .unwrap_or("Không có");

            draw_badge(ui, "CPU Usage: sysinfo", Palette::ACCENT_BLUE);
            draw_badge(
                ui,
                &format!("CPU Temp: {cpu_temp_src}"),
                if self.snapshot.cpu.temperature_c.is_some() {
                    Palette::ACCENT_GREEN
                } else {
                    Palette::TEXT_MUTED
                },
            );
            draw_badge(
                ui,
                &format!("CPU Power: {cpu_pwr_src}"),
                if self.snapshot.cpu.power_w.is_some() {
                    Palette::ACCENT_VIOLET
                } else {
                    Palette::TEXT_MUTED
                },
            );
            draw_badge(
                ui,
                &format!("GPU: {gpu_src}"),
                if self.snapshot.gpus.is_empty() {
                    Palette::TEXT_MUTED
                } else {
                    Palette::ACCENT_GREEN
                },
            );
            draw_badge(
                ui,
                if self.osd_config.enabled {
                    "OSD: Bật (Ctrl+Shift+O)"
                } else {
                    "OSD: Tắt (Ctrl+Shift+O)"
                },
                if self.osd_config.enabled {
                    Palette::ACCENT_GREEN
                } else {
                    Palette::TEXT_MUTED
                },
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let help_label = if self.show_sensor_help {
                    "Ẩn trạng thái cảm biến CPU"
                } else {
                    "Thông tin cảm biến CPU"
                };
                if ui.small_button(help_label).clicked() {
                    self.show_sensor_help = !self.show_sensor_help;
                }
            });
        });
    }

    fn render_osd_settings_panel(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;

        egui::Frame::NONE
            .fill(Palette::BG_CARD)
            .stroke(Stroke::new(1.0_f32, Palette::ACCENT_BLUE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Hiển thị OSD ngoài game (kiểu RivaTuner)")
                            .size(13.0)
                            .strong()
                            .color(Palette::ACCENT_BLUE),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Xuyên chuột · Luôn nổi trên cùng · Phím tắt Ctrl+Shift+O · Không inject DLL")
                            .size(11.0)
                            .color(Palette::TEXT_MUTED),
                    );
                });

                ui.add_space(8.0);

                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(&mut self.osd_config.enabled, "Hiện OSD")
                        .changed();

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Kiểu:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    for layout in [
                        OsdLayout::Vertical,
                        OsdLayout::Horizontal,
                        OsdLayout::Graph,
                    ] {
                        let active = self.osd_config.layout == layout;
                        if ui.selectable_label(active, layout.label()).clicked() && !active {
                            self.osd_config.layout = layout;
                            changed = true;
                        }
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Cỡ chữ:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    changed |= ui
                        .add(egui::Slider::new(&mut self.osd_config.font_size, 11..=32).suffix("px"))
                        .changed();

                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Độ mờ nền:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.osd_config.opacity_pct, 35..=100)
                                .suffix("%"),
                        )
                        .changed();
                });

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Vị trí hiển thị:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    let pos_grid: [[Option<(OsdPosition, &str)>; 3]; 3] = [
                        [
                            Some((OsdPosition::TopLeft, "Trên trái")),
                            Some((OsdPosition::TopCenter, "Trên giữa")),
                            Some((OsdPosition::TopRight, "Trên phải")),
                        ],
                        [
                            Some((OsdPosition::MiddleLeft, "Giữa trái")),
                            None,
                            Some((OsdPosition::MiddleRight, "Giữa phải")),
                        ],
                        [
                            Some((OsdPosition::BottomLeft, "Dưới trái")),
                            Some((OsdPosition::BottomCenter, "Dưới giữa")),
                            Some((OsdPosition::BottomRight, "Dưới phải")),
                        ],
                    ];
                    egui::Grid::new("osd_pos_grid")
                        .spacing([4.0, 4.0])
                        .show(ui, |ui| {
                            for row in &pos_grid {
                                for cell in row {
                                    if let Some((pos, label)) = *cell {
                                        let active = self.osd_config.position == pos;
                                        let btn = egui::Button::new(
                                            RichText::new(label).size(11.0).color(if active {
                                                Palette::BG_WINDOW
                                            } else {
                                                Palette::TEXT_PRIMARY
                                            }),
                                        )
                                        .fill(if active {
                                            Palette::ACCENT_BLUE
                                        } else {
                                            Palette::BG_PILL
                                        })
                                        .min_size(egui::vec2(76.0, 22.0));
                                        if ui.add(btn).clicked() && !active {
                                            self.osd_config.position = pos;
                                            changed = true;
                                        }
                                    } else {
                                        ui.add_sized(
                                            egui::vec2(76.0, 22.0),
                                            egui::Label::new(
                                                RichText::new("·")
                                                    .size(12.0)
                                                    .color(Palette::TEXT_MUTED),
                                            ),
                                        );
                                    }
                                }
                                ui.end_row();
                            }
                        });

                    if self.monitors.len() > 1 {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Màn hình:")
                                .size(11.5)
                                .color(Palette::TEXT_SECONDARY),
                        );
                        let cur_label = self
                            .monitors
                            .get(self.osd_config.monitor_index)
                            .map(|m| m.label.as_str())
                            .unwrap_or("Màn 1");
                        egui::ComboBox::from_id_salt("osd_monitor")
                            .width(150.0)
                            .selected_text(cur_label)
                            .show_ui(ui, |ui| {
                                for m in &self.monitors {
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.osd_config.monitor_index,
                                            m.index,
                                            &m.label,
                                        )
                                        .changed();
                                }
                            });
                    }
                });

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Thông số:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    changed |= ui.checkbox(&mut self.osd_config.show_fps, "FPS").changed();
                    changed |= ui.checkbox(&mut self.osd_config.show_cpu, "CPU").changed();
                    changed |= ui.checkbox(&mut self.osd_config.show_gpu, "GPU").changed();
                    changed |= ui.checkbox(&mut self.osd_config.show_ram, "RAM").changed();
                    changed |= ui.checkbox(&mut self.osd_config.show_vram, "VRAM").changed();
                    changed |= ui
                        .checkbox(&mut self.osd_config.show_clocks, "Xung nhịp & Quạt")
                        .changed();

                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("Lề X:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.osd_config.offset_x)
                                .range(0..=400)
                                .suffix(" px"),
                        )
                        .changed();

                    ui.label(
                        RichText::new("Lề Y:")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.osd_config.offset_y)
                                .range(0..=400)
                                .suffix(" px"),
                        )
                        .changed();
                });

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    changed |= ui
                        .checkbox(
                            &mut self.osd_config.fullscreen_hook,
                            "Hook Exclusive Fullscreen (DX11/DX12)",
                        )
                        .changed();
                    if ui
                        .checkbox(&mut self.minimize_to_tray, "Chạy ẩn xuống Tray khi thu nhỏ")
                        .changed()
                    {
                        self.save_config();
                    }
                    ui.label(
                        RichText::new("⚠ Tắt Hook nếu chơi game online có Anti-Cheat")
                            .size(11.0)
                            .color(Palette::ACCENT_AMBER),
                    );
                    let status_note = self
                        .shared_osd
                        .lock()
                        .ok()
                        .and_then(|b| b.status_note.clone());
                    if let Some(note) = status_note {
                        ui.label(
                            RichText::new(note)
                                .size(11.0)
                                .color(Palette::ACCENT_GREEN),
                        );
                    }
                });
            });

        if changed {
            self.osd.update_config(&self.osd_config);
            self.publish_shared_osd();
            self.save_config();
        }
    }

    fn render_sensor_help_banner(&mut self, ui: &mut egui::Ui) {
        let border_color = if self.snapshot.pawnio_active || self.snapshot.lhm_connected {
            Palette::ACCENT_GREEN
        } else {
            Palette::ACCENT_AMBER
        };

        egui::Frame::NONE
            .fill(Palette::BG_CARD)
            .stroke(Stroke::new(1.0_f32, border_color))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Trạng thái đọc trực tiếp Nhiệt độ & Công suất CPU")
                        .size(13.0)
                        .strong()
                        .color(border_color),
                );
                ui.add_space(4.0);
                if self.snapshot.pawnio_active {
                    ui.label(
                        RichText::new(
                            "✓ SysPulse đang đọc trực tiếp thanh ghi MSR/RAPL của CPU Intel qua driver PawnIO (không cần mở LibreHardwareMonitor).",
                        )
                        .size(11.5)
                        .color(Palette::ACCENT_GREEN),
                    );
                } else {
                    if let Some(note) = &self.snapshot.cpu_sensor_note {
                        ui.label(
                            RichText::new(format!("Trạng thái PawnIO: {note}"))
                                .size(11.5)
                                .color(Palette::TEXT_PRIMARY),
                        );
                        ui.add_space(3.0);
                    }
                    ui.label(
                        RichText::new(
                            "• SysPulse tích hợp sẵn module IntelMSR.bin và tự yêu cầu quyền Administrator (UAC) khi mở.\n\
• Với CPU AMD hoặc máy chưa cài PawnIO, SysPulse tự động fallback sang LibreHardwareMonitor (cổng 8085) nếu có.",
                        )
                        .size(11.5)
                        .color(Palette::TEXT_SECONDARY),
                    );
                }
                if self.snapshot.lhm_connected {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("✓ Đã kết nối thêm nguồn dự phòng LibreHardwareMonitor (cổng 8085).")
                            .size(11.5)
                            .color(Palette::ACCENT_GREEN),
                    );
                }
            });
    }

    fn render_cpu_card(&mut self, ui: &mut egui::Ui) {
        let cpu = &self.snapshot.cpu;
        let now_secs = self.history.now_secs();

        egui::Frame::NONE
            .fill(Palette::BG_CARD)
            .stroke(Stroke::new(1.0_f32, Palette::BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                // Tiêu đề thẻ CPU.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("CPU")
                            .size(15.0)
                            .strong()
                            .color(Palette::ACCENT_BLUE),
                    );
                    ui.label(
                        RichText::new(&cpu.name)
                            .size(13.0)
                            .color(Palette::TEXT_PRIMARY),
                    );
                });

                let core_desc = match cpu.physical_cores {
                    Some(p) => format!("{p} nhân · {} luồng · {} MHz", cpu.logical_cores, cpu.frequency_mhz),
                    None => format!("{} luồng · {} MHz", cpu.logical_cores, cpu.frequency_mhz),
                };
                ui.label(
                    RichText::new(core_desc)
                        .size(11.5)
                        .color(Palette::TEXT_SECONDARY),
                );

                ui.add_space(10.0);

                // 3 ô KPI: Usage / Temp / Power.
                ui.columns(3, |cols| {
                    draw_kpi_tile(
                        &mut cols[0],
                        "Mức dùng",
                        &format!("{:.1}%", cpu.usage_pct),
                        &format!("{} MHz", cpu.frequency_mhz),
                        usage_color(Some(cpu.usage_pct)),
                    );

                    let temp_val = cpu
                        .temperature_c
                        .map(|t| format!("{t:.1}°C"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let temp_sub = cpu
                        .temperature_source
                        .unwrap_or("Chưa có cảm biến");
                    draw_kpi_tile(
                        &mut cols[1],
                        "Nhiệt độ",
                        &temp_val,
                        temp_sub,
                        temp_color(cpu.temperature_c),
                    );

                    let pwr_val = cpu
                        .power_w
                        .map(|w| format!("{w:.1} W"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let pwr_sub = cpu.power_source.unwrap_or("Chưa có cảm biến");
                    draw_kpi_tile(
                        &mut cols[2],
                        "Công suất",
                        &pwr_val,
                        pwr_sub,
                        power_color(cpu.power_w, None),
                    );
                });

                ui.add_space(12.0);

                // Biểu đồ CPU Usage.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "CPU Usage (%)",
                        unit: "%",
                        series: &self.history.cpu_usage,
                        now_secs,
                        window_secs: self.window_secs,
                        color: Palette::ACCENT_BLUE,
                        fixed_min: 0.0,
                        fixed_max: Some(100.0),
                        decimals: 1,
                        height: 108.0,
                        empty_message: "Đang chờ dữ liệu CPU...",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ CPU Temp.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "CPU Temperature (°C)",
                        unit: "°C",
                        series: &self.history.cpu_temp,
                        now_secs,
                        window_secs: self.window_secs,
                        color: temp_color(cpu.temperature_c),
                        fixed_min: 0.0,
                        fixed_max: Some(100.0),
                        decimals: 1,
                        height: 108.0,
                        empty_message: "Đang chờ cảm biến nhiệt độ CPU (PawnIO)...",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ CPU Power.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "CPU Power (W)",
                        unit: " W",
                        series: &self.history.cpu_power,
                        now_secs,
                        window_secs: self.window_secs,
                        color: Palette::ACCENT_VIOLET,
                        fixed_min: 0.0,
                        fixed_max: None,
                        decimals: 1,
                        height: 108.0,
                        empty_message: "Đang chờ cảm biến công suất CPU (PawnIO)...",
                    },
                );

                ui.add_space(12.0);

                // Thanh RAM.
                let ram_total_gb = cpu.ram_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let ram_used_gb = cpu.ram_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                let ram_frac = if cpu.ram_total_bytes > 0 {
                    (cpu.ram_used_bytes as f64 / cpu.ram_total_bytes as f64) as f32
                } else {
                    0.0
                };
                draw_bar(
                    ui,
                    "Bộ nhớ RAM",
                    &format!("{ram_used_gb:.1} / {ram_total_gb:.1} GB ({:.0}%)", ram_frac * 100.0),
                    ram_frac,
                    Palette::ACCENT_GREEN,
                    8.0,
                );

                if !cpu.cores.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Mức sử dụng từng luồng (Logical Cores)")
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                    ui.add_space(4.0);

                    let col_count = if cpu.cores.len() >= 12 { 4 } else { 2 };
                    let rows = (cpu.cores.len() + col_count - 1) / col_count;

                    egui::Grid::new("cpu_cores_grid")
                        .num_columns(col_count)
                        .spacing([12.0, 5.0])
                        .show(ui, |ui| {
                            let cell_w = ((ui.available_width() - 12.0 * (col_count as f32 - 1.0))
                                / col_count as f32)
                                .max(90.0);
                            for r in 0..rows {
                                for c in 0..col_count {
                                    let idx = r * col_count + c;
                                    if let Some(core) = cpu.cores.get(idx) {
                                        let resp = ui.allocate_ui(egui::vec2(cell_w, 28.0), |ui| {
                                            draw_bar(
                                                ui,
                                                &format!("C{}", core.index),
                                                &format!("{:.0}%", core.usage_pct),
                                                core.usage_pct / 100.0,
                                                usage_color(Some(core.usage_pct)),
                                                5.0,
                                            );
                                        });
                                        resp.response.on_hover_text(format!(
                                            "Luồng {}: {:.1}% · {} MHz",
                                            core.index, core.usage_pct, core.frequency_mhz
                                        ));
                                    }
                                }
                                ui.end_row();
                            }
                        });
                }
            });
    }

    fn render_gpu_card(&mut self, ui: &mut egui::Ui) {
        let now_secs = self.history.now_secs();
        let gpu_opt = self.snapshot.gpus.get(self.selected_gpu).cloned();

        egui::Frame::NONE
            .fill(Palette::BG_CARD)
            .stroke(Stroke::new(1.0_f32, Palette::BORDER))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                // Tiêu đề thẻ GPU + dropdown nếu có nhiều GPU.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("GPU")
                            .size(15.0)
                            .strong()
                            .color(Palette::ACCENT_GREEN),
                    );
                    if self.snapshot.gpus.len() > 1 {
                        let current_name = gpu_opt
                            .as_ref()
                            .map(|g| g.name.as_str())
                            .unwrap_or("Chọn GPU");
                        let mut changed = false;
                        egui::ComboBox::from_id_salt("gpu_selector")
                            .selected_text(current_name)
                            .show_ui(ui, |ui| {
                                for (i, g) in self.snapshot.gpus.iter().enumerate() {
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.selected_gpu,
                                            i,
                                            format!("#{} {}", g.index, g.name),
                                        )
                                        .changed();
                                }
                            });
                        if changed {
                            self.history.clear_gpu();
                            self.osd.set_selected_gpu(self.selected_gpu);
                            self.publish_shared_osd();
                        }
                    } else if let Some(gpu) = &gpu_opt {
                        ui.label(
                            RichText::new(&gpu.name)
                                .size(13.0)
                                .color(Palette::TEXT_PRIMARY),
                        );
                    } else {
                        ui.label(
                            RichText::new("Không tìm thấy GPU hỗ trợ")
                                .size(13.0)
                                .color(Palette::TEXT_MUTED),
                        );
                    }
                });

                if let Some(gpu) = &gpu_opt {
                    let clk = gpu
                        .clock_mhz
                        .map(|c| format!("{c} MHz"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let fan = gpu
                        .fan_pct
                        .map(|f| format!("Quạt {f}%"))
                        .unwrap_or_else(|| "Quạt N/A".to_owned());
                    ui.label(
                        RichText::new(format!("Nguồn: {} · Xung nhịp {clk} · {fan}", gpu.backend))
                            .size(11.5)
                            .color(Palette::TEXT_SECONDARY),
                    );
                } else {
                    let note = self
                        .snapshot
                        .gpu_note
                        .as_deref()
                        .unwrap_or("Đang chờ nhận diện GPU...");
                    ui.label(
                        RichText::new(note)
                            .size(11.5)
                            .color(Palette::TEXT_MUTED),
                    );
                }

                ui.add_space(10.0);

                // 3 ô KPI: Usage / Temp / Power.
                let usage = gpu_opt.as_ref().and_then(|g| g.usage_pct);
                let temp = gpu_opt.as_ref().and_then(|g| g.temperature_c);
                let hotspot = gpu_opt.as_ref().and_then(|g| g.hotspot_c);
                let power = gpu_opt.as_ref().and_then(|g| g.power_w);
                let power_limit = gpu_opt.as_ref().and_then(|g| g.power_limit_w);

                ui.columns(3, |cols| {
                    let usage_val = usage
                        .map(|u| format!("{u:.0}%"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let usage_sub = gpu_opt
                        .as_ref()
                        .and_then(|g| g.clock_mhz)
                        .map(|c| format!("{c} MHz"))
                        .unwrap_or_else(|| "—".to_owned());
                    draw_kpi_tile(
                        &mut cols[0],
                        "Mức dùng",
                        &usage_val,
                        &usage_sub,
                        usage_color(usage),
                    );

                    let temp_val = temp
                        .map(|t| format!("{t:.0}°C"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let fan_opt = gpu_opt.as_ref().and_then(|g| g.fan_pct);
                    let temp_sub = match (hotspot, fan_opt) {
                        (Some(hs), Some(f)) => format!("Hotspot {hs:.0}°C · Quạt {f}%"),
                        (Some(hs), None) => format!("Hotspot {hs:.0}°C"),
                        (None, Some(f)) => format!("Quạt {f}%"),
                        (None, None) => "—".to_owned(),
                    };
                    draw_kpi_tile(
                        &mut cols[1],
                        "Nhiệt độ",
                        &temp_val,
                        &temp_sub,
                        temp_color(temp),
                    );

                    let pwr_val = power
                        .map(|w| format!("{w:.1} W"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    let pwr_sub = power_limit
                        .map(|l| format!("Giới hạn {l:.0} W"))
                        .unwrap_or_else(|| "—".to_owned());
                    draw_kpi_tile(
                        &mut cols[2],
                        "Công suất",
                        &pwr_val,
                        &pwr_sub,
                        power_color(power, power_limit),
                    );
                });

                ui.add_space(12.0);

                // Biểu đồ GPU Usage.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "GPU Usage (%)",
                        unit: "%",
                        series: &self.history.gpu_usage,
                        now_secs,
                        window_secs: self.window_secs,
                        color: Palette::ACCENT_GREEN,
                        fixed_min: 0.0,
                        fixed_max: Some(100.0),
                        decimals: 0,
                        height: 108.0,
                        empty_message: "Chưa có dữ liệu GPU Usage",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ GPU Temp.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "GPU Temperature (°C)",
                        unit: "°C",
                        series: &self.history.gpu_temp,
                        now_secs,
                        window_secs: self.window_secs,
                        color: temp_color(temp),
                        fixed_min: 0.0,
                        fixed_max: Some(100.0),
                        decimals: 0,
                        height: 108.0,
                        empty_message: "Chưa có dữ liệu nhiệt độ GPU",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ GPU Hotspot.
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "GPU Hotspot (°C)",
                        unit: "°C",
                        series: &self.history.gpu_hotspot,
                        now_secs,
                        window_secs: self.window_secs,
                        color: temp_color(hotspot),
                        fixed_min: 0.0,
                        fixed_max: Some(110.0),
                        decimals: 0,
                        height: 108.0,
                        empty_message: "Chưa có dữ liệu GPU Hotspot",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ GPU Power.
                let power_max = power_limit.map(|l| (l * 1.1).max(20.0));
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "GPU Power (W)",
                        unit: " W",
                        series: &self.history.gpu_power,
                        now_secs,
                        window_secs: self.window_secs,
                        color: Palette::ACCENT_VIOLET,
                        fixed_min: 0.0,
                        fixed_max: power_max,
                        decimals: 1,
                        height: 108.0,
                        empty_message: "Chưa có dữ liệu công suất GPU",
                    },
                );

                ui.add_space(10.0);

                // Biểu đồ FPS (ETW).
                draw_time_chart(
                    ui,
                    ChartConfig {
                        title: "FPS (Foreground Game / DXGI)",
                        unit: " FPS",
                        series: &self.history.fps,
                        now_secs,
                        window_secs: self.window_secs,
                        color: Palette::ACCENT_GREEN,
                        fixed_min: 0.0,
                        fixed_max: None,
                        decimals: 0,
                        height: 102.0,
                        empty_message: "Đang chờ khung hình DXGI từ game...",
                    },
                );

                ui.add_space(12.0);

                // Thanh VRAM.
                if let Some(gpu) = &gpu_opt {
                    let (used_bytes, total_bytes) = (
                        gpu.vram_used_bytes.unwrap_or(0),
                        gpu.vram_total_bytes.unwrap_or(0),
                    );
                    let used_mib = used_bytes as f64 / (1024.0 * 1024.0);
                    let total_mib = total_bytes as f64 / (1024.0 * 1024.0);
                    let vram_frac = if total_bytes > 0 {
                        (used_bytes as f64 / total_bytes as f64) as f32
                    } else {
                        0.0
                    };
                    draw_bar(
                        ui,
                        "Bộ nhớ VRAM",
                        &format!("{used_mib:.0} / {total_mib:.0} MiB ({:.0}%)", vram_frac * 100.0),
                        vram_frac,
                        Palette::ACCENT_BLUE,
                        8.0,
                    );

                    ui.add_space(10.0);

                    let pwr_frac = match (gpu.power_w, gpu.power_limit_w) {
                        (Some(w), Some(l)) if l > 0.0 => w / l,
                        _ => 0.0,
                    };
                    let pwr_label = match (gpu.power_w, gpu.power_limit_w) {
                        (Some(w), Some(l)) if l > 0.0 => {
                            format!("{w:.1} / {l:.0} W ({:.0}%)", pwr_frac * 100.0)
                        }
                        (Some(w), _) => format!("{w:.1} W"),
                        _ => "N/A".to_owned(),
                    };
                    draw_bar(
                        ui,
                        "Mức tiêu thụ so với TDP",
                        &pwr_label,
                        pwr_frac,
                        power_color(gpu.power_w, gpu.power_limit_w),
                        8.0,
                    );

                    ui.add_space(10.0);

                    let fan_val = gpu.fan_pct.unwrap_or(0) as f32;
                    let fan_label = gpu
                        .fan_pct
                        .map(|f| format!("{f}%"))
                        .unwrap_or_else(|| "N/A".to_owned());
                    draw_bar(
                        ui,
                        "Tốc độ quạt GPU",
                        &fan_label,
                        fan_val / 100.0,
                        Palette::ACCENT_AMBER,
                        8.0,
                    );
                } else {
                    draw_bar(ui, "Bộ nhớ VRAM", "N/A", 0.0, Palette::TEXT_MUTED, 8.0);
                    ui.add_space(10.0);
                    draw_bar(
                        ui,
                        "Mức tiêu thụ so với TDP",
                        "N/A",
                        0.0,
                        Palette::TEXT_MUTED,
                        8.0,
                    );
                }
            });
    }
}

fn draw_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28);
    let border = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90);
    egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).color(color));
        });
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Palette::BG_WINDOW;
    visuals.panel_fill = Palette::BG_WINDOW;
    visuals.extreme_bg_color = Palette::BG_PLOT;
    visuals.widgets.noninteractive.bg_fill = Palette::BG_CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Palette::TEXT_PRIMARY);
    visuals.widgets.inactive.bg_fill = Palette::BG_PILL;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Palette::BORDER);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 49, 66);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Palette::ACCENT_BLUE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.bg_fill = Color32::from_rgb(46, 60, 80);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(56, 189, 248, 70);
    visuals.selection.stroke = Stroke::new(1.0_f32, Palette::ACCENT_BLUE);
    ctx.set_visuals(visuals);
}
