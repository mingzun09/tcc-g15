//! Custom vector widgets rendered directly via `egui::Painter` for both themes.

use std::collections::VecDeque;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Vec2, epaint::{Mesh, Vertex},
};

use crate::awcc::ThermalMode;
use crate::i18n::I18n;
use crate::theme::{ThemePalette, UiTheme};

/// 240-degree precision radial temperature gauge (Telemetry theme).
pub fn radial_temp_gauge(
    ui: &mut egui::Ui,
    temp: Option<i32>,
    max_temp: f32,
    color: Color32,
    palette: &ThemePalette,
) {
    let size = Vec2::new(86.0, 80.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();

    let center = Pos2::new(rect.center().x, rect.top() + 44.0);
    let radius = 34.0;
    let thickness = 6.8;
    // Sweep 240° clockwise from 150° (bottom-left) through top (270°) to 390° (bottom-right).
    let start_angle = 150.0_f32.to_radians();
    let total_sweep = 240.0_f32.to_radians();

    draw_arc(
        painter,
        center,
        radius,
        start_angle,
        start_angle + total_sweep,
        Stroke::new(thickness, palette.track_bg),
        44,
    );

    if let Some(t) = temp {
        let ratio = (t as f32 / max_temp).clamp(0.02, 1.0);
        let end_angle = start_angle + total_sweep * ratio;
        // Subtle glow under active arc.
        draw_arc(
            painter,
            center,
            radius,
            start_angle,
            end_angle,
            Stroke::new(thickness + 3.0, color.gamma_multiply(0.18)),
            44,
        );
        draw_arc(
            painter,
            center,
            radius,
            start_angle,
            end_angle,
            Stroke::new(thickness, color),
            44,
        );
        // Rounded arc endpoints.
        for angle in [start_angle, end_angle] {
            let cap = Pos2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            );
            painter.circle_filled(cap, thickness * 0.5, color);
        }
    }

    let text = temp
        .map(|v| format!("{v}°"))
        .unwrap_or_else(|| "--".to_string());
    painter.text(
        Pos2::new(center.x, center.y - 2.0),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(20.0),
        color,
    );
    painter.text(
        Pos2::new(center.x, center.y + 15.0),
        Align2::CENTER_CENTER,
        "CELSIUS",
        FontId::proportional(8.0),
        palette.muted,
    );
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start: f32,
    end: f32,
    stroke: Stroke,
    segments: usize,
) {
    let steps = segments.max(4);
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let angle = start + (end - start) * t;
            Pos2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(points, stroke));
}

/// Real-time temperature history sparkline with optional shaded area & dashed limit reference.
pub fn sparkline_chart(
    ui: &mut egui::Ui,
    history: &VecDeque<f32>,
    min_temp: f32,
    max_temp: f32,
    limit_temp: Option<f32>,
    color: Color32,
    palette: &ThemePalette,
    size: Vec2,
    filled: bool,
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();

    let span = (max_temp - min_temp).max(1.0);
    let y_for = |val: f32| {
        let ratio = ((val - min_temp) / span).clamp(0.0, 1.0);
        rect.bottom() - 2.0 - ratio * (rect.height() - 4.0)
    };

    if filled {
        if let Some(limit) = limit_temp {
            let y = y_for(limit);
            let dash_color = palette.danger.gamma_multiply(0.45);
            let mut x = rect.left();
            while x < rect.right() {
                let x2 = (x + 4.0).min(rect.right());
                painter.line_segment([Pos2::new(x, y), Pos2::new(x2, y)], Stroke::new(1.0, dash_color));
                x += 8.0;
            }
        }
    }

    if history.is_empty() {
        let mid_y = rect.center().y;
        painter.line_segment(
            [Pos2::new(rect.left(), mid_y), Pos2::new(rect.right(), mid_y)],
            Stroke::new(1.0, palette.border_subtle),
        );
        return;
    }

    let count = history.len();
    let points: Vec<Pos2> = if count == 1 {
        let y = y_for(history[0]);
        vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)]
    } else {
        history
            .iter()
            .enumerate()
            .map(|(i, &val)| {
                let x = rect.left() + (i as f32 / (count - 1) as f32) * rect.width();
                Pos2::new(x, y_for(val))
            })
            .collect()
    };

    if filled && points.len() >= 2 {
        let top_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 44);
        let bot_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 4);
        let mut mesh = Mesh::default();
        for (i, pt) in points.iter().enumerate() {
            let base = (i * 2) as u32;
            mesh.vertices.push(Vertex {
                pos: *pt,
                uv: Pos2::ZERO,
                color: top_col,
            });
            mesh.vertices.push(Vertex {
                pos: Pos2::new(pt.x, rect.bottom()),
                uv: Pos2::ZERO,
                color: bot_col,
            });
            if i + 1 < points.len() {
                mesh.indices.extend_from_slice(&[
                    base,
                    base + 1,
                    base + 2,
                    base + 1,
                    base + 3,
                    base + 2,
                ]);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }

    let stroke_width = if filled { 1.8 } else { 1.5 };
    painter.add(egui::Shape::line(points.clone(), Stroke::new(stroke_width, color)));

    if let Some(&last) = points.last() {
        painter.circle_filled(last, if filled { 2.6 } else { 2.0 }, color);
    }
}

/// Smooth capsule progress bar with optional fail-safe threshold tick mark.
pub fn capsule_progress_bar(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    ratio: f32,
    fill: Color32,
    track: Color32,
    border: Option<Color32>,
    threshold_ratio: Option<f32>,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(24.0), height), Sense::hover());
    let painter = ui.painter();
    let radius = height * 0.5;
    painter.rect_filled(rect, radius, track);
    if let Some(stroke_col) = border {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, stroke_col),
            StrokeKind::Inside,
        );
    }
    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (rect.width() * clamped).max(height.min(rect.width()));
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        painter.rect_filled(fill_rect, radius, fill);
    }
    if let Some(mark) = threshold_ratio {
        let x = rect.left() + rect.width() * mark.clamp(0.0, 1.0);
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.6, Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
        );
    }
}

/// Crisp vector battery glyph (Fluent theme).
pub fn battery_glyph(ui: &mut egui::Ui, percent: Option<f32>, fill: Color32, border: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 17.0), Sense::hover());
    let painter = ui.painter();
    let body = Rect::from_min_size(rect.min, Vec2::new(30.0, 17.0));
    painter.rect_stroke(body, 3.5, Stroke::new(1.3, border), StrokeKind::Inside);

    let nub = Rect::from_min_size(
        Pos2::new(body.right() + 1.0, body.center().y - 3.5),
        Vec2::new(3.0, 7.0),
    );
    painter.rect_filled(nub, 1.2, border);

    let ratio = percent.map(|p| (p / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
    if ratio > 0.01 {
        let inner = body.shrink(2.8);
        let fill_rect = Rect::from_min_size(
            inner.min,
            Vec2::new((inner.width() * ratio).max(2.0), inner.height()),
        );
        painter.rect_filled(fill_rect, 1.5, fill);
    }
}

/// Pill-shaped modern toggle switch.
pub fn toggle_switch(
    ui: &mut egui::Ui,
    checked: &mut bool,
    active_color: Color32,
    palette: &ThemePalette,
) -> Response {
    let size = Vec2::new(32.0, 17.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    let painter = ui.painter();
    let radius = size.y * 0.5;
    let track_fill = if *checked {
        active_color
    } else if response.hovered() {
        palette.surface_hover
    } else {
        palette.track_bg
    };
    painter.rect_filled(rect, radius, track_fill);
    if !*checked {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, palette.border),
            StrokeKind::Inside,
        );
    }
    let knob_x = if *checked {
        rect.right() - radius
    } else {
        rect.left() + radius
    };
    let knob_color = if *checked {
        Color32::from_rgb(18, 20, 24)
    } else {
        palette.text_secondary
    };
    painter.circle_filled(Pos2::new(knob_x, rect.center().y), radius - 3.0, knob_color);
    response
}

/// Small pill badge with optional leading status dot.
pub fn pill_badge(
    ui: &mut egui::Ui,
    text: &str,
    dot: Option<Color32>,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
    font_size: f32,
) -> Response {
    let mut frame = egui::Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(7, 2));
    if let Some(stroke_col) = border {
        frame = frame.stroke(Stroke::new(1.0, stroke_col));
    }
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if let Some(dot_col) = dot {
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 3.0, dot_col);
                }
                ui.label(egui::RichText::new(text).size(font_size).strong().color(fg));
            });
        })
        .response
}

/// Segmented mode selector for Balanced / G Mode / Custom.
pub fn segmented_mode_bar(
    ui: &mut egui::Ui,
    current: ThermalMode,
    i18n: &I18n,
    theme: UiTheme,
    palette: &ThemePalette,
) -> Option<ThermalMode> {
    let mut clicked = None;
    let modes = [
        (ThermalMode::Balanced, i18n.tr("Balanced", "均衡")),
        (
            ThermalMode::GMode,
            match theme {
                UiTheme::Telemetry => i18n.tr("G Mode", "G 模式"),
                UiTheme::Fluent => i18n.tr("G Mode (F9)", "G 模式 (F9)"),
            },
        ),
        (ThermalMode::Custom, i18n.tr("Custom", "自定义")),
    ];

    egui::Frame::NONE
        .fill(palette.surface_inset)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (mode, label) in modes {
                    let selected = current == mode;
                    let (fill, text_col, stroke) = if selected && mode == ThermalMode::GMode {
                        (palette.gmode, Color32::WHITE, Stroke::NONE)
                    } else if selected {
                        match theme {
                            UiTheme::Telemetry => (
                                palette.accent_bg,
                                palette.accent_text,
                                Stroke::new(1.0, palette.accent.gamma_multiply(0.5)),
                            ),
                            UiTheme::Fluent => (palette.accent_bg, palette.accent_text, Stroke::NONE),
                        }
                    } else {
                        (Color32::TRANSPARENT, palette.muted, Stroke::NONE)
                    };

                    let button = egui::Button::new(
                        egui::RichText::new(label)
                            .size(11.5)
                            .strong()
                            .color(text_col),
                    )
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(6))
                    .min_size(Vec2::new(66.0, 24.0));
                    if ui.add(button).clicked() && !selected {
                        clicked = Some(mode);
                    }
                }
            });
        });

    clicked
}

/// Top accent energy bar painted when G-Mode is active.
pub fn draw_power_accent_strip(ui: &egui::Ui, rect: Rect, color: Color32) {
    let strip = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.5));
    ui.painter().rect_filled(strip, 0.0, color);
}
