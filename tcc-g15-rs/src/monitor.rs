//! Readable horizontal monitor next to the Windows taskbar.
//!
//! Notification-area slots are square. Use a separate tool window instead of
//! squeezing a dashboard into an icon or modifying Explorer's private layout.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsZoomed, WS_CAPTION, WS_THICKFRAME,
};
use windows::core::w;

use crate::backend::SystemState;
use crate::i18n::I18n;
#[cfg(test)]
use crate::i18n::Language;

const WIDTH: f32 = 468.0;
const HEIGHT: f32 = 58.0;
const BG: Color32 = Color32::from_rgb(25, 29, 36);
const MUTED: Color32 = Color32::from_rgb(159, 171, 189);
const TEXT: Color32 = Color32::from_rgb(239, 244, 251);
const BLUE: Color32 = Color32::from_rgb(91, 188, 247);
const GREEN: Color32 = Color32::from_rgb(86, 211, 154);
const AMBER: Color32 = Color32::from_rgb(255, 194, 93);

pub enum Action {
    Open,
    Hide,
    Dock,
}

pub struct Monitor {
    tx: Sender<Action>,
    rx: Receiver<Action>,
    icon: Option<egui::TextureHandle>,
    window_icon: std::sync::Arc<egui::IconData>,
    needs_dock: bool,
    last_scale: f32,
}

impl Default for Monitor {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            icon: None,
            window_icon: std::sync::Arc::new(
                eframe::icon_data::from_png_bytes(include_bytes!("../icons/gaugeIcon.png"))
                    .expect("the embedded monitor icon must be valid"),
            ),
            needs_dock: true,
            last_scale: 0.0,
        }
    }
}

impl Monitor {
    pub fn action(&self) -> Option<Action> {
        self.rx.try_recv().ok()
    }

    pub fn dock(&mut self) {
        self.needs_dock = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, state: &SystemState, i18n: I18n, scale: f32) {
        if self.icon.is_none() {
            if let Ok(image) = image::load_from_memory(include_bytes!("../icons/gaugeIcon.png")) {
                let image = image.to_rgba8();
                self.icon = Some(ctx.load_texture(
                    "monitor-logo",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    ),
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        // The main window also scales when resized. The monitor only follows
        // Windows text scaling, so compensate for the shared egui zoom factor.
        let unit = scale / ctx.zoom_factor();
        let mut builder = egui::ViewportBuilder::default()
            .with_title("TCC G15 Monitor")
            .with_inner_size([WIDTH * unit, HEIGHT * unit])
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            .with_icon(self.window_icon.clone())
            .with_visible(!fullscreen_foreground());
        if self.needs_dock || (scale - self.last_scale).abs() > 0.01 {
            if let Some(position) = dock_position(ctx.zoom_factor(), scale) {
                builder = builder.with_position(position);
                ctx.send_viewport_cmd_to(
                    egui::ViewportId::from_hash_of("tcc-monitor"),
                    egui::ViewportCommand::OuterPosition(position),
                );
            }
            self.needs_dock = false;
            self.last_scale = scale;
        }
        let state = state.clone();
        let tx = self.tx.clone();
        let icon = self.icon.clone();
        ctx.show_viewport_deferred(
            egui::ViewportId::from_hash_of("tcc-monitor"),
            builder,
            move |ui, _| {
                let ctx = ui.ctx().clone();
                let unit = scale / ctx.zoom_factor();
                let rect = ctx.viewport_rect();
                ui.painter().rect_filled(rect, 8.0 * unit, BG);
                ui.painter().rect_stroke(
                    rect.shrink(0.5 * unit),
                    8.0 * unit,
                    egui::Stroke::new(unit, Color32::from_rgb(61, 75, 94)),
                    egui::StrokeKind::Inside,
                );
                if let Some(icon) = &icon {
                    let logo = Rect::from_center_size(
                        Pos2::new(rect.left() + 25.0 * unit, rect.center().y),
                        Vec2::splat(30.0 * unit),
                    );
                    ui.painter().image(
                        icon.id(),
                        logo,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                let metrics = metrics(&state, &i18n);
                let left = rect.left() + 49.0 * unit;
                let cell_width = (rect.width() - 57.0 * unit) / metrics.len() as f32;
                for (index, (caption, value, color)) in metrics.iter().enumerate() {
                    let x = left + cell_width * (index as f32 + 0.5);
                    if index > 0 {
                        let divider = left + cell_width * index as f32;
                        ui.painter().line_segment(
                            [
                                Pos2::new(divider, rect.top() + 14.0 * unit),
                                Pos2::new(divider, rect.bottom() - 14.0 * unit),
                            ],
                            egui::Stroke::new(unit, Color32::from_rgb(49, 60, 76)),
                        );
                    }
                    ui.painter().text(
                        Pos2::new(x, rect.top() + 15.0 * unit),
                        Align2::CENTER_CENTER,
                        caption,
                        FontId::proportional(10.0 * unit),
                        MUTED,
                    );
                    ui.painter().text(
                        Pos2::new(x, rect.top() + 37.0 * unit),
                        Align2::CENTER_CENTER,
                        value,
                        FontId::proportional(17.0 * unit),
                        *color,
                    );
                }
                let response = ui
                    .interact(
                        rect,
                        ui.scope_id().with("monitor-drag"),
                        Sense::click_and_drag(),
                    )
                    .on_hover_text(i18n.tr(
                        "Drag to move · Double-click to open · Right-click for options",
                        "拖动调整位置 · 双击打开主界面 · 右键设置",
                    ));
                if response.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if response.double_clicked() {
                    let _ = tx.send(Action::Open);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                response.context_menu(|ui| {
                    for (label, action) in [
                        (i18n.tr("Open control panel", "打开主界面"), Action::Open),
                        (
                            i18n.tr("Dock above taskbar", "归位到任务栏上方"),
                            Action::Dock,
                        ),
                        (i18n.tr("Hide monitor", "隐藏监控条"), Action::Hide),
                    ] {
                        if ui.button(label).clicked() {
                            let _ = tx.send(action);
                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                            ui.close();
                        }
                    }
                });
                if ctx.input(|i| i.viewport().close_requested()) {
                    let _ = tx.send(Action::Hide);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
                ctx.request_repaint_after(Duration::from_millis(500));
            },
        );
    }
}

fn metrics(state: &SystemState, i18n: &I18n) -> Vec<(String, String, Color32)> {
    let battery = &state.battery;
    let on_battery = battery.available && !battery.ac_online;
    let mut values = vec![
        (
            "CPU".to_owned(),
            temperature(state.cpu_temp.map(|v| v as f32)),
            temp_color(state.cpu_temp.map(|v| v as f32)),
        ),
        (
            "GPU".to_owned(),
            temperature(state.gpu_temp.map(|v| v as f32)),
            temp_color(state.gpu_temp.map(|v| v as f32)),
        ),
        (
            battery
                .percent
                .map(|v| format!("{} {v:.0}%", i18n.tr("BAT", "电池")))
                .unwrap_or_else(|| i18n.tr("BAT", "电池").to_owned()),
            battery
                .temperature_c
                .map(|v| format!("{v:.1}°C"))
                .unwrap_or_else(|| "--°C".into()),
            temp_color(battery.temperature_c),
        ),
    ];
    values.push(if on_battery {
        (
            i18n.tr("DISCHARGE", "放电功率").to_owned(),
            battery
                .discharge_power_w
                .filter(|v| v.is_finite() && *v >= 0.0 && *v < 1000.0)
                .map(|v| format!("{v:.1}W"))
                .unwrap_or_else(|| "--W".into()),
            AMBER,
        )
    } else {
        (
            i18n.tr("POWER", "供电").to_owned(),
            if battery.ac_online { "AC" } else { "--" }.to_owned(),
            BLUE,
        )
    });
    values.push(if on_battery {
        (
            i18n.tr("REMAINING", "剩余续航").to_owned(),
            state
                .runtime_hours
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(short_runtime)
                .unwrap_or_else(|| "--".into()),
            GREEN,
        )
    } else {
        (
            i18n.tr("STATUS", "状态").to_owned(),
            if battery.ac_online {
                i18n.tr("Plugged in", "已接通")
            } else {
                "--"
            }
            .to_owned(),
            TEXT,
        )
    });
    values
}

fn short_runtime(hours: f64) -> String {
    let minutes = (hours * 60.0).round() as u32;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

fn temperature(value: Option<f32>) -> String {
    value
        .map(|v| format!("{v:.0}°C"))
        .unwrap_or_else(|| "--°C".into())
}

fn temp_color(value: Option<f32>) -> Color32 {
    match value {
        Some(t) if t >= 85.0 => Color32::from_rgb(255, 111, 111),
        Some(t) if t >= 72.0 => AMBER,
        Some(_) => GREEN,
        None => MUTED,
    }
}

fn primary_monitor() -> Option<(MONITORINFO, f32)> {
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let monitor = MonitorFromWindow(taskbar, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        Some((info, (GetDpiForWindow(taskbar).max(96) as f32 / 96.0)))
    }
}

fn dock_position(zoom: f32, scale: f32) -> Option<Pos2> {
    let (info, dpi) = primary_monitor()?;
    // Reserve a normal taskbar's height even when it is set to auto-hide.
    let right = info.rcWork.right as f32;
    let bottom = (info.rcWork.bottom as f32).min(info.rcMonitor.bottom as f32 - 48.0 * dpi);
    Some(Pos2::new(
        (right - (WIDTH * scale + 12.0) * dpi) / (dpi * zoom),
        (bottom - (HEIGHT * scale + 8.0) * dpi) / (dpi * zoom),
    ))
}

fn fullscreen_foreground() -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_invalid() || IsZoomed(foreground).as_bool() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let style = GetWindowLongPtrW(foreground, GWL_STYLE) as u32;
        if style & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0 {
            return false;
        }
        let Some((info, _)) = primary_monitor() else {
            return false;
        };
        let mut rect = RECT::default();
        if GetWindowRect(foreground, &mut rect).is_err() {
            return false;
        }
        rect.left <= info.rcMonitor.left
            && rect.top <= info.rcMonitor.top
            && rect.right >= info.rcMonitor.right
            && rect.bottom >= info.rcMonitor.bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battery::BatterySnapshot;

    #[test]
    fn ac_never_displays_discharge_or_runtime_even_when_gauge_reports_battery_assist() {
        let state = SystemState {
            battery: BatterySnapshot {
                available: true,
                ac_online: true,
                discharge_power_w: Some(5.2),
                ..Default::default()
            },
            runtime_hours: Some(13.0),
            ..Default::default()
        };
        let result = metrics(&state, &I18n::new(Language::Chinese));
        assert_eq!(result[3].1, "AC");
        assert_eq!(result[4].1, "已接通");
    }

    #[test]
    fn unplugged_monitor_shows_power_and_dynamic_runtime() {
        let state = SystemState {
            battery: BatterySnapshot {
                available: true,
                ac_online: false,
                discharge_power_w: Some(18.6),
                ..Default::default()
            },
            runtime_hours: Some(2.02),
            ..Default::default()
        };
        let result = metrics(&state, &I18n::new(Language::Chinese));
        assert_eq!(result[3].1, "18.6W");
        assert_eq!(result[4].1, "2:01");
    }
}
