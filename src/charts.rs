use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind};

use crate::metrics::MetricSeries;

pub struct Palette;

impl Palette {
    pub const BG_WINDOW: Color32 = Color32::from_rgb(13, 17, 23);
    pub const BG_CARD: Color32 = Color32::from_rgb(20, 26, 35);
    pub const BG_PLOT: Color32 = Color32::from_rgb(14, 19, 26);
    pub const BG_PILL: Color32 = Color32::from_rgb(28, 36, 48);
    pub const BORDER: Color32 = Color32::from_rgb(42, 52, 68);
    pub const GRID: Color32 = Color32::from_rgb(33, 42, 56);
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(232, 238, 246);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 156, 178);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(98, 112, 134);

    pub const ACCENT_BLUE: Color32 = Color32::from_rgb(56, 189, 248);
    pub const ACCENT_GREEN: Color32 = Color32::from_rgb(52, 211, 153);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    pub const ACCENT_ROSE: Color32 = Color32::from_rgb(248, 113, 113);
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
}

pub fn temp_color(temp_c: Option<f32>) -> Color32 {
    match temp_c {
        Some(t) if t >= 82.0 => Palette::ACCENT_ROSE,
        Some(t) if t >= 68.0 => Palette::ACCENT_AMBER,
        Some(_) => Palette::ACCENT_GREEN,
        None => Palette::TEXT_MUTED,
    }
}

pub fn usage_color(pct: Option<f32>) -> Color32 {
    match pct {
        Some(p) if p >= 90.0 => Palette::ACCENT_ROSE,
        Some(p) if p >= 70.0 => Palette::ACCENT_AMBER,
        Some(_) => Palette::ACCENT_BLUE,
        None => Palette::TEXT_MUTED,
    }
}

pub fn power_color(watts: Option<f32>, limit: Option<f32>) -> Color32 {
    match (watts, limit) {
        (Some(w), Some(l)) if l > 0.0 && w / l >= 0.9 => Palette::ACCENT_ROSE,
        (Some(w), Some(l)) if l > 0.0 && w / l >= 0.7 => Palette::ACCENT_AMBER,
        (Some(_), _) => Palette::ACCENT_VIOLET,
        (None, _) => Palette::TEXT_MUTED,
    }
}

/// Thẻ tóm tắt một chỉ số chính (Usage / Temp / Power).
pub fn draw_kpi_tile(
    ui: &mut egui::Ui,
    title: &str,
    value_text: &str,
    sub_text: &str,
    accent: Color32,
) {
    let frame = egui::Frame::NONE
        .fill(Palette::BG_PLOT)
        .stroke(Stroke::new(1.0_f32, Palette::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 9));

    frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), Sense::hover());
            ui.painter()
                .circle_filled(dot_rect.center(), 3.5, accent);
            ui.label(
                egui::RichText::new(title)
                    .size(12.0)
                    .color(Palette::TEXT_SECONDARY),
            );
        });
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(value_text)
                .size(22.0)
                .strong()
                .color(Palette::TEXT_PRIMARY),
        );
        ui.label(
            egui::RichText::new(sub_text)
                .size(11.0)
                .color(Palette::TEXT_MUTED),
        );
    });
}

/// Thanh tiến trình gọn gàng với nhãn trái/phải.
pub fn draw_bar(
    ui: &mut egui::Ui,
    left_label: &str,
    right_label: &str,
    fraction: f32,
    fill_color: Color32,
    height: f32,
) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(left_label)
                .size(11.5)
                .color(Palette::TEXT_SECONDARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(right_label)
                    .size(11.5)
                    .color(Palette::TEXT_PRIMARY),
            );
        });
    });

    let desired = egui::vec2(ui.available_width().max(20.0), height);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    let radius = CornerRadius::same((height * 0.5).clamp(2.0, 6.0) as u8);
    painter.rect_filled(rect, radius, Palette::BG_PILL);

    let frac = fraction.clamp(0.0, 1.0);
    if frac > 0.001 {
        let fill_rect = Rect::from_min_max(
            rect.min,
            Pos2::new(rect.left() + rect.width() * frac, rect.bottom()),
        );
        painter.rect_filled(fill_rect, radius, fill_color);
    }
}

/// Cấu hình cho một biểu đồ đường theo thời gian.
pub struct ChartConfig<'a> {
    pub title: &'a str,
    pub unit: &'a str,
    pub series: &'a MetricSeries,
    pub now_secs: f64,
    pub window_secs: f64,
    pub color: Color32,
    pub fixed_min: f32,
    pub fixed_max: Option<f32>,
    pub decimals: usize,
    pub height: f32,
    pub empty_message: &'a str,
}

/// Vẽ biểu đồ đường mượt có nền chuyển sắc, lưới ngang, min/avg/max và tooltip khi rê chuột.
pub fn draw_time_chart(ui: &mut egui::Ui, cfg: ChartConfig<'_>) {
    let stats = cfg.series.stats();

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(cfg.title)
                .size(12.5)
                .strong()
                .color(Palette::TEXT_PRIMARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((min, avg, max)) = stats {
                let text = format!(
                    "Min {:.d$}  ·  TB {:.d$}  ·  Max {:.d$}{}",
                    min,
                    avg,
                    max,
                    cfg.unit,
                    d = cfg.decimals
                );
                ui.label(
                    egui::RichText::new(text)
                        .size(11.0)
                        .color(Palette::TEXT_MUTED),
                );
            } else {
                ui.label(
                    egui::RichText::new("Chưa có dữ liệu")
                        .size(11.0)
                        .color(Palette::TEXT_MUTED),
                );
            }
        });
    });

    ui.add_space(3.0);

    let desired_size = egui::vec2(ui.available_width().max(80.0), cfg.height);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::hover());
    let painter = ui.painter_at(rect);

    // Khung nền biểu đồ.
    painter.rect(
        rect,
        CornerRadius::same(7),
        Palette::BG_PLOT,
        Stroke::new(1.0_f32, Palette::BORDER),
        StrokeKind::Inside,
    );

    let pad_left = 44.0;
    let pad_right = 10.0;
    let pad_top = 10.0;
    let pad_bottom = 18.0;

    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.left() + pad_left, rect.top() + pad_top),
        Pos2::new(rect.right() - pad_right, rect.bottom() - pad_bottom),
    );

    if plot_rect.width() <= 10.0 || plot_rect.height() <= 10.0 {
        return;
    }

    // Xác định thang trục Y.
    let y_min = cfg.fixed_min;
    let y_max = if let Some(max) = cfg.fixed_max {
        max.max(y_min + 1.0)
    } else if let Some((_, _, data_max)) = stats {
        nice_upper_bound((data_max * 1.2).max(10.0))
    } else {
        100.0
    };
    let y_span = (y_max - y_min).max(0.001);

    // Vẽ đường lưới ngang và nhãn trục Y.
    let grid_steps = 4;
    for i in 0..=grid_steps {
        let frac = i as f32 / grid_steps as f32;
        let y = plot_rect.bottom() - frac * plot_rect.height();
        let val = y_min + frac * y_span;

        let line_stroke = if i == 0 {
            Stroke::new(1.0_f32, Palette::BORDER)
        } else {
            Stroke::new(0.8_f32, Palette::GRID)
        };
        if i == 0 || i == grid_steps {
            painter.line_segment(
                [Pos2::new(plot_rect.left(), y), Pos2::new(plot_rect.right(), y)],
                line_stroke,
            );
        } else {
            painter.extend(Shape::dashed_line(
                &[Pos2::new(plot_rect.left(), y), Pos2::new(plot_rect.right(), y)],
                line_stroke,
                4.0,
                4.0,
            ));
        }

        let label = format!("{:.0}{}", val, cfg.unit);
        painter.text(
            Pos2::new(plot_rect.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(10.0),
            Palette::TEXT_MUTED,
        );
    }

    // Nhãn trục thời gian (X).
    let x_labels = [
        (0.0f32, format!("-{:.0}s", cfg.window_secs)),
        (0.5f32, format!("-{:.0}s", cfg.window_secs * 0.5)),
        (1.0f32, "0s".to_owned()),
    ];
    for (frac, text) in x_labels {
        let x = plot_rect.left() + frac * plot_rect.width();
        let align = if frac == 0.0 {
            Align2::LEFT_BOTTOM
        } else if frac == 1.0 {
            Align2::RIGHT_BOTTOM
        } else {
            Align2::CENTER_BOTTOM
        };
        painter.text(
            Pos2::new(x, rect.bottom() - 3.0),
            align,
            text,
            FontId::proportional(9.5),
            Palette::TEXT_MUTED,
        );
    }

    // Thu thập các đoạn điểm liên tục (bỏ qua None để không nối giả qua vùng mất dữ liệu).
    let t_start = cfg.now_secs - cfg.window_secs;
    let map_point = |t: f64, v: f32| -> Pos2 {
        let tx = ((t - t_start) / cfg.window_secs).clamp(0.0, 1.0) as f32;
        let ty = ((v - y_min) / y_span).clamp(0.0, 1.0);
        Pos2::new(
            plot_rect.left() + tx * plot_rect.width(),
            plot_rect.bottom() - ty * plot_rect.height(),
        )
    };

    let mut segments: Vec<Vec<(f64, f32, Pos2)>> = Vec::new();
    let mut current: Vec<(f64, f32, Pos2)> = Vec::new();
    let mut has_any_valid = false;

    for (t, v_opt) in cfg.series.iter() {
        if *t < t_start - 2.0 {
            continue;
        }
        match v_opt {
            Some(v) if v.is_finite() => {
                has_any_valid = true;
                current.push((*t, *v, map_point(*t, *v)));
            }
            _ => {
                if !current.is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            }
        }
    }
    if !current.is_empty() {
        segments.push(current);
    }

    if !has_any_valid || cfg.series.is_empty() {
        painter.text(
            plot_rect.center(),
            Align2::CENTER_CENTER,
            cfg.empty_message,
            FontId::proportional(11.5),
            Palette::TEXT_MUTED,
        );
        return;
    }

    let top_fill = Color32::from_rgba_unmultiplied(cfg.color.r(), cfg.color.g(), cfg.color.b(), 68);
    let bottom_fill = Color32::from_rgba_unmultiplied(cfg.color.r(), cfg.color.g(), cfg.color.b(), 4);
    let line_stroke = Stroke::new(1.8_f32, cfg.color);

    for seg in &segments {
        if seg.len() >= 2 {
            // Vẽ vùng fill gradient dưới đường bằng Mesh.
            let mut mesh = Mesh::default();
            for i in 0..(seg.len() - 1) {
                let p0 = seg[i].2;
                let p1 = seg[i + 1].2;
                let b0 = Pos2::new(p0.x, plot_rect.bottom());
                let b1 = Pos2::new(p1.x, plot_rect.bottom());

                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(p0, top_fill);
                mesh.colored_vertex(p1, top_fill);
                mesh.colored_vertex(b0, bottom_fill);
                mesh.colored_vertex(b1, bottom_fill);
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base + 1, base + 3, base + 2);
            }
            painter.add(Shape::mesh(mesh));

            let pts: Vec<Pos2> = seg.iter().map(|(_, _, p)| *p).collect();
            painter.add(Shape::line(pts, line_stroke));
        } else if let Some((_, _, p)) = seg.first() {
            painter.circle_filled(*p, 2.8, cfg.color);
        }
    }

    // Điểm nhấn ở mẫu mới nhất.
    if let Some(last_seg) = segments.last() {
        if let Some((_, _, last_pos)) = last_seg.last() {
            painter.circle_filled(*last_pos, 3.2, cfg.color);
            painter.circle_stroke(*last_pos, 4.5, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(cfg.color.r(), cfg.color.g(), cfg.color.b(), 120)));
        }
    }

    // Crosshair + tooltip khi rê chuột lên biểu đồ.
    if response.hovered() {
        if let Some(hover_pos) = response.hover_pos() {
            if plot_rect.contains(hover_pos) {
                let mut closest: Option<(f64, f32, Pos2, f32)> = None;
                for seg in &segments {
                    for (t, v, p) in seg {
                        let dx = (p.x - hover_pos.x).abs();
                        if closest.map_or(true, |(_, _, _, best_dx)| dx < best_dx) {
                            closest = Some((*t, *v, *p, dx));
                        }
                    }
                }

                if let Some((t, v, p, _)) = closest {
                    painter.line_segment(
                        [Pos2::new(p.x, plot_rect.top()), Pos2::new(p.x, plot_rect.bottom())],
                        Stroke::new(1.0_f32, Palette::TEXT_MUTED),
                    );
                    painter.circle_filled(p, 4.0, cfg.color);
                    painter.circle_stroke(p, 4.0, Stroke::new(1.5_f32, Palette::BG_CARD));

                    let age = (cfg.now_secs - t).max(0.0);
                    let tooltip_text = format!("{:.d$}{}  (-{:.1}s)", v, cfg.unit, age, d = cfg.decimals);
                    let galley = painter.layout_no_wrap(
                        tooltip_text,
                        FontId::proportional(11.0),
                        Palette::TEXT_PRIMARY,
                    );
                    let tw = galley.size().x + 12.0;
                    let th = galley.size().y + 6.0;
                    let mut tx = p.x + 8.0;
                    if tx + tw > plot_rect.right() {
                        tx = p.x - tw - 8.0;
                    }
                    let ty = (p.y - th * 0.5).clamp(plot_rect.top(), plot_rect.bottom() - th);
                    let tip_rect = Rect::from_min_size(Pos2::new(tx, ty), egui::vec2(tw, th));

                    painter.rect(
                        tip_rect,
                        CornerRadius::same(5),
                        Color32::from_rgba_unmultiplied(15, 20, 28, 240),
                        Stroke::new(1.0_f32, cfg.color),
                        StrokeKind::Inside,
                    );
                    painter.galley(
                        Pos2::new(tip_rect.left() + 6.0, tip_rect.top() + 3.0),
                        galley,
                        Palette::TEXT_PRIMARY,
                    );
                }
            }
        }
    }
}

/// Làm tròn giới hạn trên trục Y cho dễ đọc (ví dụ: 12, 20, 30, 50, 100, 150, 200...).
fn nice_upper_bound(val: f32) -> f32 {
    let steps = [
        10.0, 15.0, 20.0, 25.0, 30.0, 40.0, 50.0, 60.0, 75.0, 100.0, 120.0, 150.0, 175.0, 200.0,
        250.0, 300.0, 350.0, 400.0, 500.0, 600.0, 800.0, 1000.0,
    ];
    for step in steps {
        if val <= step {
            return step;
        }
    }
    (val / 100.0).ceil() * 100.0
}
