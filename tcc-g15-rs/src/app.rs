use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, FontFamily, FontId, Layout, RichText, Vec2};
use image::GenericImageView;

use crate::autostart;
use crate::awcc::ThermalMode;
use crate::backend::{self, Command, SystemState};
use crate::battery::{BatterySnapshot, BatteryStatus};
use crate::config::Config;
use crate::gkey::GKeyListener;
use crate::i18n::{I18n, Language};

const BG: Color32 = Color32::from_rgb(22, 24, 28);
const CARD: Color32 = Color32::from_rgb(31, 34, 40);
const CARD_HOVER: Color32 = Color32::from_rgb(37, 41, 48);
const TEXT: Color32 = Color32::from_rgb(226, 228, 232);
const MUTED: Color32 = Color32::from_rgb(145, 151, 162);
const GREEN: Color32 = Color32::from_rgb(52, 168, 83);
const YELLOW: Color32 = Color32::from_rgb(241, 194, 50);
const RED: Color32 = Color32::from_rgb(244, 67, 54);
const BLUE: Color32 = Color32::from_rgb(48, 128, 190);

struct TrayState {
    tray: tray_icon::TrayIcon,
    show_id: tray_icon::menu::MenuId,
    quit_id: tray_icon::menu::MenuId,
}

pub struct App {
    config: Config,
    i18n: I18n,
    state: SystemState,
    command_tx: Sender<Command>,
    state_rx: Receiver<SystemState>,
    backend: Option<std::thread::JoinHandle<()>>,
    mode: ThermalMode,
    fan_cpu: u8,
    fan_gpu: u8,
    fan_send_at: Option<Instant>,
    failsafe_high_since: Option<Instant>,
    failsafe_last_high: Option<Instant>,
    failsafe_prev_mode: Option<ThermalMode>,
    tray: Option<TrayState>,
    last_tray_update: Instant,
    quitting: bool,
    autostart_enabled: bool,
    autostart_error: Option<String>,
    gkey: Option<GKeyListener>,
    gkey_error: Option<String>,
    gkey_prev_mode: Option<ThermalMode>,
    last_window_title: String,
    base_window_width: Option<f32>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, start_minimized: bool) -> Self {
        install_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);

        // Refresh the tray tooltip/icon while the window is hidden in the tray.
        let repaint_ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                repaint_ctx.request_repaint();
            }
        });

        let (command_tx, command_rx) = std::sync::mpsc::channel();
        let (state_tx, state_rx) = std::sync::mpsc::channel();
        let demo = std::env::var_os("TCC_G15_DEMO").is_some();
        let i18n = I18n::new(config.language);
        let mode = config.mode;
        let fan_cpu = config.cpu_speed;
        let fan_gpu = config.gpu_speed;
        let (gkey, gkey_error) = if demo {
            (None, None)
        } else {
            match GKeyListener::start() {
                Ok(listener) => (Some(listener), None),
                Err(err) => (None, Some(err)),
            }
        };

        let mut app = Self {
            config,
            i18n,
            state: SystemState::default(),
            command_tx,
            state_rx,
            backend: if demo {
                None
            } else {
                Some(backend::spawn(command_rx, state_tx))
            },
            mode,
            fan_cpu,
            fan_gpu,
            fan_send_at: None,
            failsafe_high_since: None,
            failsafe_last_high: None,
            failsafe_prev_mode: None,
            tray: None,
            last_tray_update: Instant::now() - Duration::from_secs(10),
            quitting: false,
            autostart_enabled: autostart::is_enabled(),
            autostart_error: None,
            gkey,
            gkey_error,
            gkey_prev_mode: None,
            last_window_title: String::new(),
            base_window_width: None,
        };

        app.tray = create_tray(&app.i18n);
        if start_minimized {
            if app.tray.is_some() {
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        if demo {
            app.state = demo_state();
        } else {
            let _ = app.command_tx.send(Command::SetMode(app.mode));
            if app.mode == ThermalMode::Custom {
                let _ = app.command_tx.send(Command::SetFans {
                    cpu: app.fan_cpu,
                    gpu: app.fan_gpu,
                });
            }
        }
        app
    }

    fn restart_backend(&mut self) {
        let (command_tx, command_rx) = std::sync::mpsc::channel();
        let (state_tx, state_rx) = std::sync::mpsc::channel();
        self.command_tx = command_tx;
        self.state_rx = state_rx;
        self.state = SystemState::default();
        self.backend = Some(backend::spawn(command_rx, state_tx));
        let _ = self.command_tx.send(Command::SetMode(self.mode));
        if self.mode == ThermalMode::Custom {
            let _ = self.command_tx.send(Command::SetFans {
                cpu: self.fan_cpu,
                gpu: self.fan_gpu,
            });
        }
    }

    fn set_mode(&mut self, mode: ThermalMode, persist: bool) {
        if self.mode == mode && !persist {
            return;
        }
        self.mode = mode;
        let _ = self.command_tx.send(Command::SetMode(mode));
        if persist {
            self.config.mode = mode;
            self.config.save();
        }
        self.failsafe_prev_mode = None;
        self.failsafe_high_since = None;
    }

    fn send_fans(&mut self) {
        let _ = self.command_tx.send(Command::SetFans {
            cpu: self.fan_cpu,
            gpu: self.fan_gpu,
        });
        self.config.cpu_speed = self.fan_cpu;
        self.config.gpu_speed = self.fan_gpu;
        self.config.save();
    }

    fn update_zoom(&mut self, ctx: &egui::Context) {
        let inner = ctx.viewport_rect();
        let zoom = ctx.zoom_factor();
        let base_width = inner.width() * zoom;
        let reference = *self.base_window_width.get_or_insert(base_width);
        if reference <= 0.0 {
            return;
        }
        let desired = (base_width / reference).clamp(0.9, 1.6);
        if (desired - zoom).abs() > 0.01 {
            ctx.set_zoom_factor(desired);
        }
    }

    fn process_gkey(&mut self) {
        let mut presses = 0;
        if let Some(listener) = &self.gkey {
            while listener.events.try_recv().is_ok() {
                presses += 1;
            }
        }
        for _ in 0..presses {
            self.toggle_gkey();
        }
    }

    fn toggle_gkey(&mut self) {
        if self.mode == ThermalMode::GMode {
            let previous = self.gkey_prev_mode.take().unwrap_or(ThermalMode::Balanced);
            self.set_mode(previous, true);
        } else {
            self.gkey_prev_mode = Some(self.mode);
            self.set_mode(ThermalMode::GMode, true);
        }
    }

    fn window_title(&self) -> String {
        let base = self
            .i18n
            .tr("Dell G15 Thermal Control", "Dell G15 散热控制");
        let cpu = fmt_optional(self.state.cpu_temp.map(|v| v.to_string()));
        let gpu = fmt_optional(self.state.gpu_temp.map(|v| v.to_string()));
        let mut title = format!("{base}  |  CPU {cpu}°  GPU {gpu}°");
        let battery = &self.state.battery;
        if battery.available {
            if let Some(temp) = battery.temperature_c {
                title.push_str(&format!("  |  {temp:.1}°C"));
            }
            if battery.status == BatteryStatus::Discharging {
                if let Some(power) = battery.discharge_power_w {
                    title.push_str(&format!("  {power:.1}W"));
                }
            }
        }
        title
    }

    fn process_state(&mut self) {
        while let Ok(state) = self.state_rx.try_recv() {
            self.state = state;
        }
        self.process_failsafe();
        if let Some(tray) = &self.tray {
            if self.last_tray_update.elapsed() > Duration::from_secs(1) {
                self.last_tray_update = Instant::now();
                if let Some(icon) = render_tray_icon(&self.state) {
                    let _ = tray.tray.set_icon(Some(icon));
                }
                let _ = tray.tray.set_tooltip(Some(self.tooltip_text()));
            }
        }
    }

    fn process_failsafe(&mut self) {
        if !self.config.failsafe {
            self.failsafe_high_since = None;
            self.failsafe_prev_mode = None;
            return;
        }
        let cpu_high = self
            .state
            .cpu_temp
            .map(|t| t >= self.config.cpu_limit as i32)
            .unwrap_or(false);
        let gpu_high = self
            .state
            .gpu_temp
            .map(|t| t >= self.config.gpu_limit as i32)
            .unwrap_or(false);
        let high = cpu_high || gpu_high;
        let now = Instant::now();
        if high {
            self.failsafe_last_high = Some(now);
        }

        if self.mode != ThermalMode::GMode {
            if high {
                let since = *self.failsafe_high_since.get_or_insert(now);
                if now.duration_since(since) > Duration::from_secs(8) {
                    let previous = self.mode;
                    self.set_mode(ThermalMode::GMode, false);
                    self.failsafe_prev_mode = Some(previous);
                }
            } else {
                self.failsafe_high_since = None;
            }
        } else if let Some(previous) = self.failsafe_prev_mode {
            if self
                .failsafe_last_high
                .map(|ts| ts.elapsed() > Duration::from_secs(60))
                .unwrap_or(true)
            {
                self.failsafe_prev_mode = None;
                self.set_mode(previous, false);
            }
        }
    }

    fn tooltip_text(&self) -> String {
        let battery = &self.state.battery;
        let mut parts = vec![
            format!(
                "CPU {}°C {}RPM",
                fmt_optional(self.state.cpu_temp.map(|v| v.to_string())),
                fmt_optional(self.state.cpu_rpm.map(|v| v.to_string())),
            ),
            format!(
                "GPU {}°C {}RPM",
                fmt_optional(self.state.gpu_temp.map(|v| v.to_string())),
                fmt_optional(self.state.gpu_rpm.map(|v| v.to_string())),
            ),
        ];

        if battery.available {
            let mut values = Vec::new();
            if let Some(percent) = battery.percent {
                values.push(format!("{percent:.0}%"));
            }
            values.push(match battery.temperature_c {
                Some(temp) => format!("{temp:.1}°C"),
                None => "--°C".to_string(),
            });
            if battery.status == BatteryStatus::Discharging {
                if let Some(power) = battery.discharge_power_w {
                    values.push(format!("{power:.1}W {}", self.i18n.tr("discharge", "放电")));
                }
                if let Some(hours) = self.state.runtime_hours {
                    values.push(format_runtime(hours, self.i18n.language));
                }
            } else {
                values.push(self.status_text(battery.status).to_string());
            }
            parts.push(format!(
                "{} {}",
                self.i18n.tr("Battery", "电池"),
                values.join(" ")
            ));
        }

        parts.push(format!(
            "{} {}",
            self.i18n.tr("Mode", "模式"),
            self.mode_text(self.mode)
        ));
        parts.join("  |  ")
    }

    fn status_text(&self, status: BatteryStatus) -> &'static str {
        match status {
            BatteryStatus::Charging => self.i18n.tr("Charging", "充电中"),
            BatteryStatus::Discharging => self.i18n.tr("Discharging", "放电中"),
            BatteryStatus::Full => self.i18n.tr("Full", "已充满"),
            BatteryStatus::AcConnected => self.i18n.tr("AC connected", "已接通电源"),
            BatteryStatus::OnBattery => self.i18n.tr("On battery", "电池供电"),
            BatteryStatus::Unknown => self.i18n.tr("Unknown", "未知"),
        }
    }

    fn mode_text(&self, mode: ThermalMode) -> &'static str {
        match mode {
            ThermalMode::Balanced => self.i18n.tr("Balanced", "均衡"),
            ThermalMode::GMode => self.i18n.tr("G Mode", "G 模式"),
            ThermalMode::Custom => self.i18n.tr("Custom", "自定义"),
        }
    }

    fn draw_fan_card(
        &mut self,
        ui: &mut egui::Ui,
        model: &str,
        temp: Option<i32>,
        rpm: Option<u32>,
        index: usize,
    ) {
        let temp_color = temperature_color(temp.map(|v| v as f32));
        ui.label(
            RichText::new(truncate_chars(model, 44))
                .size(12.0)
                .color(MUTED),
        );
        let bar_width = (ui.available_width() - 58.0).max(70.0);
        ui.horizontal(|ui| {
            let ratio = temp
                .map(|v| (v as f32 / 110.0).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            ui.add_sized(
                [bar_width, 15.0],
                egui::ProgressBar::new(ratio).fill(temp_color).text(""),
            );
            ui.label(
                RichText::new(
                    temp.map(|v| format!("{v} °C"))
                        .unwrap_or_else(|| "--".into()),
                )
                .size(16.0)
                .strong()
                .color(temp_color),
            );
        });
        ui.horizontal(|ui| {
            let ratio = rpm
                .map(|v| (v as f32 / 5500.0).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            ui.add_sized(
                [bar_width, 15.0],
                egui::ProgressBar::new(ratio).fill(BLUE).text(""),
            );
            ui.label(
                RichText::new(
                    rpm.map(|v| format!("{v} RPM"))
                        .unwrap_or_else(|| "--".into()),
                )
                .size(12.5)
                .color(TEXT),
            );
        });
        let enabled = self.mode == ThermalMode::Custom;
        let slider_width = (ui.available_width() - 84.0).max(60.0);
        let mut value = if index == 0 {
            self.fan_cpu
        } else {
            self.fan_gpu
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.i18n.tr("Fan", "风扇"))
                    .size(10.5)
                    .color(MUTED),
            );
            let response = ui
                .add_enabled_ui(enabled, |ui| {
                    ui.add_sized(
                        [slider_width, 16.0],
                        egui::Slider::new(&mut value, 0..=120)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                })
                .inner;
            if response.changed() && enabled {
                if index == 0 {
                    self.fan_cpu = value;
                } else {
                    self.fan_gpu = value;
                }
                self.fan_send_at = Some(Instant::now());
            }
            ui.label(RichText::new(format!("{value}%")).size(10.5).color(MUTED));
        });
    }

    fn draw_mode_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(self.i18n.tr("Mode", "模式"))
                    .size(10.5)
                    .color(MUTED),
            );
            let before = self.mode;
            ui.selectable_value(
                &mut self.mode,
                ThermalMode::Balanced,
                self.i18n.tr("Balanced", "均衡"),
            );
            ui.selectable_value(
                &mut self.mode,
                ThermalMode::GMode,
                self.i18n.tr("G Mode", "G 模式"),
            );
            ui.selectable_value(
                &mut self.mode,
                ThermalMode::Custom,
                self.i18n.tr("Custom", "自定义"),
            );
            if self.mode != before {
                self.set_mode(self.mode, true);
            }
            ui.separator();

            let mut failsafe = self.config.failsafe;
            if ui
                .add(egui::Checkbox::new(
                    &mut failsafe,
                    RichText::new(self.i18n.tr("Fail-safe", "温度保护")).size(10.5),
                ))
                .changed()
            {
                self.config.failsafe = failsafe;
                self.config.save();
            }
            ui.label(RichText::new("CPU").size(10.5).color(MUTED));
            let mut cpu_limit = self.config.cpu_limit as i32;
            if ui
                .add_sized(
                    [46.0, 18.0],
                    egui::DragValue::new(&mut cpu_limit)
                        .range(50..=100)
                        .suffix("°")
                        .speed(1.0),
                )
                .changed()
            {
                self.config.cpu_limit = cpu_limit as u8;
                self.config.save();
            }
            ui.label(RichText::new("GPU").size(10.5).color(MUTED));
            let mut gpu_limit = self.config.gpu_limit as i32;
            if ui
                .add_sized(
                    [46.0, 18.0],
                    egui::DragValue::new(&mut gpu_limit)
                        .range(50..=95)
                        .suffix("°")
                        .speed(1.0),
                )
                .changed()
            {
                self.config.gpu_limit = gpu_limit as u8;
                self.config.save();
            }

            let color = if self.failsafe_prev_mode.is_some() {
                RED
            } else if self.config.failsafe {
                GREEN
            } else {
                MUTED
            };
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, color);
        });
    }

    fn draw_battery(&self, ui: &mut egui::Ui) {
        let battery = &self.state.battery;
        egui::Frame::NONE
            .fill(CARD)
            .corner_radius(6)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.i18n.tr("Battery", "电池"))
                            .size(12.0)
                            .strong()
                            .color(TEXT),
                    );
                    if let Some(model) = &battery.model {
                        ui.label(RichText::new(model).size(10.5).color(MUTED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(
                                battery
                                    .percent
                                    .map(|v| format!("{v:.0}%"))
                                    .unwrap_or_else(|| "--".into()),
                            )
                            .size(18.0)
                            .strong()
                            .color(battery_color(battery)),
                        );
                        let dot = if battery.status == BatteryStatus::Discharging {
                            YELLOW
                        } else {
                            GREEN
                        };
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.5, dot);
                    });
                });
                if !battery.available {
                    ui.label(
                        RichText::new(self.i18n.tr("No battery data", "暂无电池数据"))
                            .size(10.5)
                            .color(MUTED),
                    );
                    return;
                }
                ui.columns(4, |columns| {
                    compact_stat(
                        &mut columns[0],
                        self.i18n.tr("Charge", "充电功率"),
                        battery
                            .charge_power_w
                            .map(|v| format!("{v:.1} W"))
                            .unwrap_or_else(|| "0.0 W".into()),
                        if battery.charge_power_w.is_some() {
                            GREEN
                        } else {
                            MUTED
                        },
                    );
                    compact_stat(
                        &mut columns[1],
                        self.i18n.tr("Discharge", "放电功率"),
                        battery
                            .discharge_power_w
                            .map(|v| format!("{v:.1} W"))
                            .unwrap_or_else(|| "0.0 W".into()),
                        if battery.discharge_power_w.is_some() {
                            YELLOW
                        } else {
                            MUTED
                        },
                    );
                    compact_stat(
                        &mut columns[2],
                        self.i18n.tr("Battery temp", "电池温度"),
                        battery
                            .temperature_c
                            .map(|v| format!("{v:.1} °C"))
                            .unwrap_or_else(|| "-- °C".into()),
                        temperature_color(battery.temperature_c),
                    );
                    compact_stat(
                        &mut columns[3],
                        self.i18n.tr("Health", "健康度"),
                        battery
                            .health_percent
                            .map(|v| format!("{v:.0}%"))
                            .unwrap_or_else(|| "--".into()),
                        health_color(battery.health_percent),
                    );
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let (text, color) = if battery.status == BatteryStatus::Discharging {
                        match self.state.runtime_hours {
                            Some(hours) => (
                                format!(
                                    "{}  {}",
                                    self.i18n.tr("Estimated remaining", "预计剩余续航"),
                                    format_runtime(hours, self.i18n.language)
                                ),
                                GREEN,
                            ),
                            None => (
                                self.i18n
                                    .tr("Calculating remaining time…", "正在计算剩余续航…")
                                    .to_string(),
                                MUTED,
                            ),
                        }
                    } else if battery.ac_online {
                        (
                            self.i18n.tr("AC power connected", "已接通电源").to_string(),
                            MUTED,
                        )
                    } else {
                        (
                            self.i18n
                                .tr("Remaining time unavailable", "暂无法估算续航")
                                .to_string(),
                            MUTED,
                        )
                    };
                    ui.label(RichText::new(text).size(16.0).strong().color(color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(self.status_text(battery.status))
                                .size(10.5)
                                .color(MUTED),
                        );
                    });
                });
                let mut details = Vec::new();
                if let Some(design) = battery.design_wh {
                    details.push(format!("{} {design:.1} Wh", self.i18n.tr("Design", "设计")));
                }
                if let Some(full) = battery.full_wh {
                    details.push(format!("{} {full:.1} Wh", self.i18n.tr("Full", "满电")));
                }
                if let Some(cycles) = battery.cycle_count {
                    details.push(format!("{cycles} {}", self.i18n.tr("cycles", "次循环")));
                }
                if let Some(chemistry) = &battery.chemistry {
                    details.push(chemistry.clone());
                }
                if let Some(date) = &battery.manufacture_date {
                    details.push(format!("{} {date}", self.i18n.tr("Made", "生产")));
                }
                if let Some(voltage) = battery.voltage_v {
                    details.push(format!("{voltage:.2} V"));
                }
                if !details.is_empty() {
                    ui.label(RichText::new(details.join("  ·  ")).size(10.0).color(MUTED));
                }
            });
    }

    fn draw_footer(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let mut autostart_enabled = self.autostart_enabled;
            if ui
                .add(egui::Checkbox::new(
                    &mut autostart_enabled,
                    RichText::new(self.i18n.tr("Start with Windows", "开机自启动")).size(10.5),
                ))
                .changed()
            {
                let result = if autostart_enabled {
                    std::env::current_exe()
                        .map_err(|err| err.to_string())
                        .and_then(|exe| autostart::enable(&exe))
                } else {
                    autostart::disable()
                };
                match result {
                    Ok(()) => {
                        self.autostart_enabled = autostart_enabled;
                        self.autostart_error = None;
                    }
                    Err(err) => self.autostart_error = Some(err),
                }
            }
            let mut minimize = self.config.minimize_to_tray;
            if ui
                .add(egui::Checkbox::new(
                    &mut minimize,
                    RichText::new(
                        self.i18n
                            .tr("Minimize to tray on close", "关闭时最小化到托盘"),
                    )
                    .size(10.5),
                ))
                .changed()
            {
                self.config.minimize_to_tray = minimize;
                self.config.save();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(
                        RichText::new(self.i18n.tr("Quit", "退出")).size(10.5),
                    ))
                    .clicked()
                {
                    self.quitting = true;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui
                    .add(egui::Button::new(
                        RichText::new(self.i18n.tr("Reset", "恢复默认")).size(10.5),
                    ))
                    .clicked()
                {
                    let language = self.config.language;
                    self.config = Config::default();
                    self.config.language = language;
                    self.i18n = I18n::new(language);
                    self.fan_cpu = self.config.cpu_speed;
                    self.fan_gpu = self.config.gpu_speed;
                    self.mode = self.config.mode;
                    self.config.save();
                    let _ = self.command_tx.send(Command::SetMode(self.mode));
                    self.send_fans();
                }
            });
        });
        if let Some(error) = &self.autostart_error {
            ui.label(RichText::new(error).size(10.0).color(RED));
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_zoom(ctx);
        self.process_gkey();
        self.process_state();
        let title = self.window_title();
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
        if self
            .fan_send_at
            .map(|ts| ts.elapsed() > Duration::from_millis(250))
            .unwrap_or(false)
        {
            self.send_fans();
            self.fan_send_at = None;
        }
        process_tray_events(self, ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && self.config.minimize_to_tray
            && self.tray.is_some()
            && !self.quitting
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // eframe gives the root Ui no background; paint the whole viewport so
        // resizing the window never leaves a black strip below the content.
        ui.painter().rect_filled(ui.ctx().viewport_rect(), 0.0, BG);
        egui::Frame::NONE
            .fill(BG)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            self.i18n
                                .tr("F9 / G key toggles G Mode", "F9 / G 键切换 G 模式"),
                        )
                        .size(10.0)
                        .color(MUTED),
                    );
                    if let Some(error) = &self.gkey_error {
                        ui.label(RichText::new(error).size(10.0).color(RED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut language = self.i18n.language;
                        egui::ComboBox::from_id_salt("language")
                            .selected_text(RichText::new(language.label()).size(10.5))
                            .width(80.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut language, Language::Chinese, "简体中文");
                                ui.selectable_value(&mut language, Language::English, "English");
                            });
                        if language != self.i18n.language {
                            self.i18n = I18n::new(language);
                            self.config.language = language;
                            self.config.save();
                            self.tray = create_tray(&self.i18n);
                        }
                        let (color, text) = if self.state.error.is_some() {
                            (RED, self.i18n.tr("Error", "连接失败"))
                        } else if self.state.connected {
                            (GREEN, self.i18n.tr("Connected", "已连接"))
                        } else {
                            (YELLOW, self.i18n.tr("Connecting", "连接中"))
                        };
                        ui.label(RichText::new(format!("● {text}")).size(10.5).color(color));
                    });
                });

                if let Some(error) = self.state.error.clone() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(error).size(10.5).color(RED));
                        if !self.state.connected
                            && ui
                                .add(egui::Button::new(
                                    RichText::new(self.i18n.tr("Retry", "重试")).size(10.5),
                                ))
                                .clicked()
                        {
                            self.restart_backend();
                        }
                    });
                }

                ui.add_space(4.0);
                let cpu_temp = self.state.cpu_temp;
                let gpu_temp = self.state.gpu_temp;
                let cpu_rpm = self.state.cpu_rpm;
                let gpu_rpm = self.state.gpu_rpm;
                let cpu_model = self
                    .state
                    .cpu_model
                    .clone()
                    .unwrap_or_else(|| "CPU".to_string());
                let gpu_model = self
                    .state
                    .gpu_model
                    .clone()
                    .unwrap_or_else(|| "GPU".to_string());
                ui.columns(2, |columns| {
                    self.draw_fan_card(&mut columns[0], &gpu_model, gpu_temp, gpu_rpm, 1);
                    self.draw_fan_card(&mut columns[1], &cpu_model, cpu_temp, cpu_rpm, 0);
                });

                ui.add_space(4.0);
                self.draw_mode_row(ui);
                ui.add_space(4.0);
                self.draw_battery(ui);
                ui.add_space(4.0);
                self.draw_footer(ui);
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.config.save();
    }
}

fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        "C:\\Windows\\Fonts\\Deng.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
    ];
    let mut fonts = egui::FontDefinitions::default();
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let data = egui::FontData::from_owned(bytes);
            fonts
                .font_data
                .insert("cjk".to_owned(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("cjk".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("cjk".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn setup_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = BG;
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_fill = CARD;
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(45, 49, 57);
    visuals.widgets.hovered.bg_fill = CARD_HOVER;
    visuals.widgets.active.bg_fill = Color32::from_rgb(55, 60, 70);
    visuals.selection.bg_fill = BLUE.gamma_multiply(0.55);
    ctx.set_visuals(visuals);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(5.0, 4.0);
        style.spacing.button_padding = Vec2::new(6.0, 3.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(11.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(9.0));
    });
}

fn compact_stat(ui: &mut egui::Ui, caption: &str, value: String, color: Color32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(caption).size(10.0).color(MUTED));
        ui.label(RichText::new(value).size(16.0).strong().color(color));
    });
}

fn truncate_chars(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

fn battery_color(battery: &BatterySnapshot) -> Color32 {
    match battery.percent {
        Some(percent) if percent <= 15.0 => RED,
        Some(_) => TEXT,
        None => MUTED,
    }
}

fn temperature_color(temp: Option<f32>) -> Color32 {
    match temp {
        Some(value) if value >= 85.0 => RED,
        Some(value) if value >= 72.0 => YELLOW,
        Some(_) => GREEN,
        None => MUTED,
    }
}

fn health_color(health: Option<f32>) -> Color32 {
    match health {
        Some(value) if value < 70.0 => RED,
        Some(value) if value < 90.0 => YELLOW,
        Some(_) => GREEN,
        None => MUTED,
    }
}

fn fmt_optional(value: Option<String>) -> String {
    value.unwrap_or_else(|| "--".to_string())
}

fn format_runtime(hours: f64, language: Language) -> String {
    let total_minutes = (hours * 60.0).round().max(0.0) as u32;
    let hh = total_minutes / 60;
    let mm = total_minutes % 60;
    match language {
        Language::Chinese => {
            if hh > 0 {
                format!("{hh} 小时 {mm:02} 分")
            } else {
                format!("{mm} 分钟")
            }
        }
        Language::English => {
            if hh > 0 {
                format!("{hh} h {mm:02} min")
            } else {
                format!("{mm} min")
            }
        }
    }
}

fn render_tray_icon(state: &SystemState) -> Option<tray_icon::Icon> {
    const SIZE: usize = 48;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.copy_from_slice(&[20, 22, 26, 255]);
    }
    for x in 0..SIZE {
        set_pixel(&mut pixels, x, 0, [70, 74, 84, 255]);
        set_pixel(&mut pixels, x, SIZE - 1, [70, 74, 84, 255]);
    }
    for y in 0..SIZE {
        set_pixel(&mut pixels, 0, y, [70, 74, 84, 255]);
        set_pixel(&mut pixels, SIZE - 1, y, [70, 74, 84, 255]);
    }
    for x in 1..SIZE - 1 {
        set_pixel(&mut pixels, x, 23, [55, 59, 68, 255]);
    }

    draw_temp_row(&mut pixels, state.cpu_temp, 3, temp_color(state.cpu_temp));
    draw_temp_row(&mut pixels, state.gpu_temp, 26, temp_color(state.gpu_temp));

    tray_icon::Icon::from_rgba(pixels, SIZE as u32, SIZE as u32).ok()
}

fn draw_temp_row(pixels: &mut [u8], temp: Option<i32>, y: usize, color: [u8; 4]) {
    const SIZE: usize = 48;
    let text = temp
        .map(|value| value.clamp(-99, 999).to_string())
        .unwrap_or_else(|| "--".to_string());
    let scale = 4usize;
    let glyph_width = 3 * scale;
    let gap = 2usize;
    let total = text.len() * glyph_width + text.len().saturating_sub(1) * gap;
    let mut x = (SIZE.saturating_sub(total)) / 2;
    for ch in text.chars() {
        draw_glyph(pixels, ch, x, y, scale, color);
        x += glyph_width + gap;
    }
}

fn draw_glyph(pixels: &mut [u8], ch: char, x: usize, y: usize, scale: usize, color: [u8; 4]) {
    let pattern = match ch {
        '0' => ["111", "101", "101", "101", "111"],
        '1' => ["010", "110", "010", "010", "111"],
        '2' => ["111", "001", "111", "100", "111"],
        '3' => ["111", "001", "111", "001", "111"],
        '4' => ["101", "101", "111", "001", "001"],
        '5' => ["111", "100", "111", "001", "111"],
        '6' => ["111", "100", "111", "101", "111"],
        '7' => ["111", "001", "010", "010", "010"],
        '8' => ["111", "101", "111", "101", "111"],
        '9' => ["111", "101", "111", "001", "111"],
        '-' => ["000", "000", "111", "000", "000"],
        _ => ["000", "000", "000", "000", "000"],
    };
    for (row, bits) in pattern.iter().enumerate() {
        for (column, bit) in bits.chars().enumerate() {
            if bit == '1' {
                for dy in 0..scale {
                    for dx in 0..scale {
                        set_pixel(pixels, x + column * scale + dx, y + row * scale + dy, color);
                    }
                }
            }
        }
    }
}

fn set_pixel(pixels: &mut [u8], x: usize, y: usize, color: [u8; 4]) {
    const SIZE: usize = 48;
    if x >= SIZE || y >= SIZE {
        return;
    }
    let offset = (y * SIZE + x) * 4;
    pixels[offset..offset + 4].copy_from_slice(&color);
}

fn temp_color(temp: Option<i32>) -> [u8; 4] {
    match temp {
        Some(value) if value >= 85 => [244, 67, 54, 255],
        Some(value) if value >= 72 => [241, 194, 50, 255],
        _ => [52, 168, 83, 255],
    }
}

fn create_tray(i18n: &I18n) -> Option<TrayState> {
    let image = image::load_from_memory(include_bytes!("../icons/gaugeIcon.png")).ok()?;
    let (width, height) = image.dimensions();
    let icon = tray_icon::Icon::from_rgba(image.to_rgba8().into_raw(), width, height).ok()?;
    let show_item = tray_icon::menu::MenuItem::new(i18n.tr("Show", "显示主界面"), true, None);
    let quit_item = tray_icon::menu::MenuItem::new(i18n.tr("Quit", "退出"), true, None);
    let separator = tray_icon::menu::PredefinedMenuItem::separator();
    let menu = tray_icon::menu::Menu::new();
    let _ = menu.append_items(&[&show_item, &separator, &quit_item]);
    let tray = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Dell G15 Thermal Control")
        .with_icon(icon)
        .build()
        .ok()?;
    Some(TrayState {
        tray,
        show_id: show_item.id().clone(),
        quit_id: quit_item.id().clone(),
    })
}

fn process_tray_events(app: &mut App, ctx: &egui::Context) {
    while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
        let Some(tray) = &app.tray else {
            continue;
        };
        if event.id == tray.show_id {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else if event.id == tray.quit_id {
            app.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn demo_state() -> SystemState {
    SystemState {
        connected: true,
        cpu_temp: Some(63),
        gpu_temp: Some(45),
        cpu_rpm: Some(2151),
        gpu_rpm: Some(2340),
        battery: BatterySnapshot {
            available: true,
            source: "Dell DDV + Windows WMI".to_string(),
            status: BatteryStatus::Discharging,
            percent: Some(42.0),
            charge_power_w: None,
            discharge_power_w: Some(18.6),
            temperature_c: Some(33.4),
            voltage_v: Some(12.104),
            current_a: Some(-1.536),
            design_wh: Some(89.5),
            full_wh: Some(89.5),
            remaining_wh: Some(37.6),
            health_percent: Some(100.0),
            cycle_count: Some(0),
            chemistry: Some("Li-Po".to_string()),
            manufacture_date: Some("2026-10-22".to_string()),
            model: Some("DELL 70N2F95".to_string()),
            ac_online: false,
            error: None,
        },
        runtime_hours: Some(2.02),
        mode: Some(ThermalMode::Balanced),
        fan_count: 2,
        cpu_model: Some("12th Gen Intel(R) Core(TM) i5-12500H".to_string()),
        gpu_model: Some("NVIDIA GeForce RTX 3050 Laptop GPU".to_string()),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::format_runtime;
    use crate::i18n::Language;

    #[test]
    fn formats_chinese_runtime() {
        assert_eq!(format_runtime(2.5, Language::Chinese), "2 小时 30 分");
    }

    #[test]
    fn formats_english_runtime() {
        assert_eq!(format_runtime(0.5, Language::English), "30 min");
    }
}
