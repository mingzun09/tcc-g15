//! Readable horizontal monitor next to the Windows taskbar.
//!
//! Supports both the Precision Telemetry capsule style and the Windows 11
//! Fluent flyout style with transparent rounded corners.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, WS_CAPTION, WS_THICKFRAME,
};
use windows::core::w;

use crate::awcc::ThermalMode;
use crate::backend::SystemState;
use crate::battery::BatteryStatus;
use crate::i18n::I18n;
#[cfg(test)]
use crate::i18n::Language;
use crate::theme::{ThemePalette, UiTheme};

const WIDTH: f32 = 486.0;
const HEIGHT: f32 = 56.0;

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
    last_zoom: f32,
    last_visible: Option<bool>,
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
            last_zoom: 0.0,
            last_visible: None,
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

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        state: &SystemState,
        mode: ThermalMode,
        i18n: I18n,
        scale: f32,
        theme: UiTheme,
    ) {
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
        let monitor_id = egui::ViewportId::from_hash_of("tcc-monitor");
        let zoom = ctx.zoom_factor();
        let unit = scale / zoom;
        let visible = !fullscreen_foreground();
        let mut builder = egui::ViewportBuilder::default()
            .with_title("TCC G15 Monitor")
            .with_inner_size([WIDTH * unit, HEIGHT * unit])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            .with_icon(self.window_icon.clone())
            .with_visible(visible);
        if self.last_visible != Some(visible) {
            self.last_visible = Some(visible);
            ctx.send_viewport_cmd_to(monitor_id, egui::ViewportCommand::Visible(visible));
        }
        if self.needs_dock
            || (scale - self.last_scale).abs() > 0.01
            || (zoom - self.last_zoom).abs() > 0.01
        {
            if let Some(position) = dock_position(zoom, scale) {
                builder = builder.with_position(position);
                ctx.send_viewport_cmd_to(
                    monitor_id,
                    egui::ViewportCommand::OuterPosition(position),
                );
            }
            self.needs_dock = false;
            self.last_scale = scale;
            self.last_zoom = zoom;
        }
        let state = state.clone();
        let tx = self.tx.clone();
        let icon = self.icon.clone();
        ctx.show_viewport_deferred(monitor_id, builder, move |ui, _| {
            let ctx = ui.ctx().clone();
            let unit = scale / ctx.zoom_factor();
            let rect = ctx.viewport_rect();
            let p = theme.palette();
            let is_gmode = mode == ThermalMode::GMode;
            let corner_radius = match theme {
                UiTheme::Telemetry => (rect.height() * 0.5).min(28.0 * unit),
                UiTheme::Fluent => 11.0 * unit,
            };
            let border_color = if is_gmode {
                p.gmode.gamma_multiply(0.85)
            } else {
                p.monitor_border
            };

            let bg_rect = rect.shrink(0.5 * unit);
            ui.painter()
                .rect_filled(bg_rect, corner_radius, p.monitor_bg);
            ui.painter().rect_stroke(
                bg_rect,
                corner_radius,
                egui::Stroke::new(1.0 * unit, border_color),
                egui::StrokeKind::Inside,
            );

            if let Some(icon) = &icon {
                let logo_x = match theme {
                    UiTheme::Telemetry => rect.left() + 26.0 * unit,
                    UiTheme::Fluent => rect.left() + 24.0 * unit,
                };
                let logo = Rect::from_center_size(
                    Pos2::new(logo_x, rect.center().y),
                    Vec2::splat(26.0 * unit),
                );
                ui.painter().image(
                    icon.id(),
                    logo,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }

            let left = match theme {
                UiTheme::Telemetry => {
                    let dot_color = if is_gmode { p.gmode } else { p.accent };
                    ui.painter().circle_filled(
                        Pos2::new(rect.left() + 47.0 * unit, rect.center().y),
                        3.5 * unit,
                        dot_color,
                    );
                    rect.left() + 58.0 * unit
                }
                UiTheme::Fluent => rect.left() + 46.0 * unit,
            };

            // Leading divider separating the logo badge from the metrics strip.
            ui.painter().line_segment(
                [
                    Pos2::new(left, rect.top() + 13.0 * unit),
                    Pos2::new(left, rect.bottom() - 13.0 * unit),
                ],
                egui::Stroke::new(1.0 * unit, p.monitor_divider),
            );

            let right_pad = match theme {
                UiTheme::Telemetry => 14.0 * unit,
                UiTheme::Fluent => 8.0 * unit,
            };
            let metrics = metrics(&state, &i18n, &p);
            let cell_width = (rect.right() - right_pad - left) / metrics.len() as f32;
            for (index, (caption, value, color)) in metrics.iter().enumerate() {
                let x = left + cell_width * (index as f32 + 0.5);
                if index > 0 {
                    let divider = left + cell_width * index as f32;
                    ui.painter().line_segment(
                        [
                            Pos2::new(divider, rect.top() + 15.0 * unit),
                            Pos2::new(divider, rect.bottom() - 15.0 * unit),
                        ],
                        egui::Stroke::new(1.0 * unit, p.monitor_divider),
                    );
                }
                ui.painter().text(
                    Pos2::new(x, rect.top() + 16.0 * unit),
                    Align2::CENTER_CENTER,
                    caption,
                    FontId::proportional(9.5 * unit),
                    p.muted,
                );
                ui.painter().text(
                    Pos2::new(x, rect.top() + 36.5 * unit),
                    Align2::CENTER_CENTER,
                    value,
                    FontId::proportional(15.5 * unit),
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
        });
    }
}

fn metrics(state: &SystemState, i18n: &I18n, p: &ThemePalette) -> Vec<(String, String, Color32)> {
    let battery = &state.battery;
    let on_battery = battery.available && !battery.ac_online;
    let mut values = vec![
        (
            "CPU".to_owned(),
            temperature(state.cpu_temp.map(|v| v as f32)),
            p.cpu_temp_color(state.cpu_temp.map(|v| v as f32)),
        ),
        (
            "GPU".to_owned(),
            temperature(state.gpu_temp.map(|v| v as f32)),
            p.gpu_temp_color(state.gpu_temp.map(|v| v as f32)),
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
            p.battery_temp_color(battery.temperature_c),
        ),
    ];
    values.push(if on_battery {
        (
            i18n.tr("DISCHARGE", "放电").to_owned(),
            battery
                .discharge_power_w
                .filter(|v| v.is_finite() && *v >= 0.0 && *v < 1000.0)
                .map(|v| format!("{v:.1}W"))
                .unwrap_or_else(|| "--W".into()),
            p.warn,
        )
    } else if battery.ac_online {
        if let Some(chg) = battery
            .charge_power_w
            .filter(|v| v.is_finite() && *v > 0.1 && *v < 1000.0)
        {
            (
                i18n.tr("CHARGE", "充电").to_owned(),
                format!("+{chg:.1}W"),
                p.ok,
            )
        } else {
            (i18n.tr("POWER", "供电").to_owned(), "AC".to_owned(), p.accent)
        }
    } else {
        (
            i18n.tr("POWER", "供电").to_owned(),
            "--".to_owned(),
            p.muted,
        )
    });
    values.push(if on_battery {
        (
            i18n.tr("REMAIN", "续航").to_owned(),
            state
                .runtime_hours
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(short_runtime)
                .unwrap_or_else(|| "--".into()),
            p.ok_soft,
        )
    } else {
        let status_label = if battery.ac_online {
            match battery.status {
                BatteryStatus::Charging => i18n.tr("Charging", "充电中"),
                BatteryStatus::Full => i18n.tr("Full", "已充满"),
                _ => i18n.tr("Plugged in", "已接通"),
            }
        } else {
            "--"
        };
        (
            i18n.tr("STATUS", "状态").to_owned(),
            status_label.to_owned(),
            p.text,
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
        if foreground.is_invalid() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(foreground, &mut class_buf);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if matches!(
                class_name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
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
        let p = UiTheme::Telemetry.palette();
        let result = metrics(&state, &I18n::new(Language::Chinese), &p);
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
        let p = UiTheme::Fluent.palette();
        let result = metrics(&state, &I18n::new(Language::Chinese), &p);
        assert_eq!(result[3].1, "18.6W");
        assert_eq!(result[4].1, "2:01");
    }

    #[test]
    fn battery_temperature_uses_battery_safe_thresholds() {
        let p = UiTheme::Telemetry.palette();
        assert_eq!(p.battery_temp_color(Some(35.0)), p.ok);
        assert_eq!(p.battery_temp_color(Some(41.0)), p.warn);
        assert_eq!(p.battery_temp_color(Some(46.0)), p.danger);
    }
}
