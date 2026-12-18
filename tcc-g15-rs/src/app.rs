use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, Layout, Margin, RichText, Stroke, Vec2,
};
use image::GenericImageView;

use crate::autostart;
use crate::awcc::ThermalMode;
use crate::backend::{self, Command, SystemState};
use crate::battery::{BatterySnapshot, BatteryStatus};
use crate::config::Config;
use crate::gkey::GKeyListener;
use crate::i18n::{I18n, Language};
use crate::theme::{self, ThemePalette, UiTheme};
use crate::{monitor, system, toast, widgets};

struct TrayState {
    tray: tray_icon::TrayIcon,
    show_id: tray_icon::menu::MenuId,
    mode_balanced: tray_icon::menu::CheckMenuItem,
    mode_gmode: tray_icon::menu::CheckMenuItem,
    mode_custom: tray_icon::menu::CheckMenuItem,
    monitor_item: tray_icon::menu::CheckMenuItem,
    quit_id: tray_icon::menu::MenuId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeChangeReason {
    User,
    GKey,
    FailSafeTrip,
    FailSafeRecover,
    Reset,
}

const HISTORY_CAPACITY: usize = 60;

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
    monitor: monitor::Monitor,
    window_icon: Option<crate::window_icon::WindowIcon>,
    last_tray_update: Option<Instant>,
    quitting: bool,
    autostart_enabled: bool,
    autostart_rx: Option<Receiver<bool>>,
    autostart_error: Option<String>,
    gkey: Option<GKeyListener>,
    gkey_error: Option<String>,
    gkey_prev_mode: Option<ThermalMode>,
    last_window_title: String,
    system_scale: f32,
    last_scale_check: Instant,
    toast_error: Option<String>,
    last_sample_seq: u64,
    cpu_history: VecDeque<f32>,
    gpu_history: VecDeque<f32>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, start_minimized: bool) -> Self {
        let system_scale = system::text_scale();
        let demo = std::env::var_os("TCC_G15_DEMO").is_some();
        cc.egui_ctx.set_zoom_factor(system_scale);
        if !demo {
            toast::init();
        }
        install_fonts(&cc.egui_ctx);
        theme::apply_egui_visuals(&cc.egui_ctx, config.theme);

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

        let autostart_rx = if demo {
            None
        } else {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(autostart::is_enabled());
            });
            Some(rx)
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
            monitor: monitor::Monitor::default(),
            window_icon: crate::window_icon::WindowIcon::new(cc)
                .map_err(|error| eprintln!("{error}"))
                .ok(),
            last_tray_update: None,
            quitting: false,
            autostart_enabled: false,
            autostart_rx,
            autostart_error: None,
            gkey,
            gkey_error,
            gkey_prev_mode: None,
            last_window_title: String::new(),
            system_scale,
            last_scale_check: Instant::now(),
            toast_error: None,
            last_sample_seq: 0,
            cpu_history: VecDeque::with_capacity(HISTORY_CAPACITY),
            gpu_history: VecDeque::with_capacity(HISTORY_CAPACITY),
        };

        app.tray = create_tray(&app.i18n, app.mode, app.config.taskbar_monitor);
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        if start_minimized {
            if app.tray.is_some() {
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Visible(true));
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        if demo {
            app.state = demo_state();
            app.cpu_history = demo_cpu_history();
            app.gpu_history = demo_gpu_history();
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

    fn sync_tray_mode(&self) {
        if let Some(tray) = &self.tray {
            tray.mode_balanced
                .set_checked(self.mode == ThermalMode::Balanced);
            tray.mode_gmode
                .set_checked(self.mode == ThermalMode::GMode);
            tray.mode_custom
                .set_checked(self.mode == ThermalMode::Custom);
        }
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

    fn set_mode(&mut self, mode: ThermalMode, persist: bool, reason: ModeChangeReason) {
        self.mode = mode;
        let _ = self.command_tx.send(Command::SetMode(mode));
        if mode == ThermalMode::Custom {
            let _ = self.command_tx.send(Command::SetFans {
                cpu: self.fan_cpu,
                gpu: self.fan_gpu,
            });
        }
        if persist {
            self.config.mode = mode;
            self.config.save();
        }
        match reason {
            ModeChangeReason::User | ModeChangeReason::Reset => {
                self.failsafe_prev_mode = None;
                self.failsafe_high_since = None;
                self.gkey_prev_mode = None;
            }
            ModeChangeReason::GKey => {
                self.failsafe_prev_mode = None;
                self.failsafe_high_since = None;
            }
            ModeChangeReason::FailSafeTrip | ModeChangeReason::FailSafeRecover => {
                self.failsafe_high_since = None;
            }
        }
        self.sync_tray_mode();

        if reason == ModeChangeReason::Reset {
            return;
        }
        let suffix = match reason {
            ModeChangeReason::FailSafeTrip | ModeChangeReason::FailSafeRecover => {
                self.i18n.tr(" [Fail-safe]", " [温度保护]")
            }
            _ => "",
        };
        let body = format!(
            "{} {}{}",
            self.i18n.tr("Switched to", "已切换到"),
            self.mode_text(mode),
            suffix
        );
        match toast::show("TCC G15", &body) {
            Ok(()) => self.toast_error = None,
            Err(error) => self.toast_error = Some(error),
        }
    }

    fn send_fans(&mut self) {
        if self.mode == ThermalMode::Custom {
            let _ = self.command_tx.send(Command::SetFans {
                cpu: self.fan_cpu,
                gpu: self.fan_gpu,
            });
        }
        self.config.cpu_speed = self.fan_cpu;
        self.config.gpu_speed = self.fan_gpu;
        self.config.save();
    }

    fn update_zoom(&mut self, ctx: &egui::Context) {
        if self.last_scale_check.elapsed() > Duration::from_secs(2) {
            self.last_scale_check = Instant::now();
            let scale = system::text_scale();
            if (scale - self.system_scale).abs() > 0.01 {
                self.system_scale = scale;
                ctx.set_zoom_factor(scale);
            }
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
            let previous = self
                .failsafe_prev_mode
                .take()
                .or_else(|| self.gkey_prev_mode.take())
                .unwrap_or(ThermalMode::Balanced);
            self.set_mode(previous, true, ModeChangeReason::GKey);
        } else {
            self.gkey_prev_mode = Some(self.mode);
            self.set_mode(ThermalMode::GMode, true, ModeChangeReason::GKey);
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
            if !battery.ac_online && battery.status == BatteryStatus::Discharging {
                if let Some(power) = battery.discharge_power_w {
                    title.push_str(&format!("  {power:.1}W"));
                }
            }
        }
        title
    }

    fn process_state(&mut self) {
        if let Some(rx) = &self.autostart_rx {
            if let Ok(enabled) = rx.try_recv() {
                self.autostart_enabled = enabled;
                self.autostart_rx = None;
            }
        }
        while let Ok(state) = self.state_rx.try_recv() {
            if state.sample_seq != self.last_sample_seq && state.sample_seq > 0 {
                self.last_sample_seq = state.sample_seq;
                if let Some(t) = state.cpu_temp {
                    push_history(&mut self.cpu_history, t as f32);
                }
                if let Some(t) = state.gpu_temp {
                    push_history(&mut self.gpu_history, t as f32);
                }
            }
            self.state = state;
        }
        self.process_failsafe();
        if let Some(tray) = &self.tray {
            let due = self
                .last_tray_update
                .map(|ts| ts.elapsed() > Duration::from_secs(1))
                .unwrap_or(true);
            if due {
                self.last_tray_update = Some(Instant::now());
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
                    self.failsafe_prev_mode = Some(previous);
                    self.set_mode(ThermalMode::GMode, false, ModeChangeReason::FailSafeTrip);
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
                self.set_mode(previous, false, ModeChangeReason::FailSafeRecover);
            }
        }
    }

    fn tooltip_text(&self) -> String {
        let battery = &self.state.battery;
        let mut parts = vec![
            self.i18n
                .tr("Dell G15 Thermal Control", "Dell G15 散热控制")
                .to_string(),
            format!(
                "CPU  {}°C  {} RPM",
                fmt_optional(self.state.cpu_temp.map(|v| v.to_string())),
                fmt_optional(self.state.cpu_rpm.map(|v| v.to_string())),
            ),
            format!(
                "GPU  {}°C  {} RPM",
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
            if !battery.ac_online && battery.status == BatteryStatus::Discharging {
                if let Some(power) = battery.discharge_power_w {
                    values.push(format!("{power:.1}W {}", self.i18n.tr("discharge", "放电")));
                }
                parts.push(format!(
                    "{}  {}",
                    self.i18n.tr("Battery", "电池"),
                    values.join("  ")
                ));
                if let Some(hours) = self.state.runtime_hours {
                    parts.push(format!(
                        "{}  {}",
                        self.i18n.tr("Remaining", "续航"),
                        format_runtime(hours, self.i18n.language)
                    ));
                }
            } else {
                values.push(self.status_text(battery.status).to_string());
                parts.push(format!(
                    "{}  {}",
                    self.i18n.tr("Battery", "电池"),
                    values.join("  ")
                ));
            }
        }

        parts.push(format!(
            "{}  {}",
            self.i18n.tr("Mode", "模式"),
            self.mode_text(self.mode)
        ));
        parts.join("\n")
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

    fn mode_description(&self) -> &'static str {
        match self.mode {
            ThermalMode::Balanced => self.i18n.tr(
                "Balances cooling performance and fan acoustics",
                "智能平衡温控性能与风扇噪音",
            ),
            ThermalMode::GMode => self.i18n.tr(
                "Maximum cooling boost active (F9 / G key)",
                "已开启全速狂暴散热（按 F9 / G 键随时切换）",
            ),
            ThermalMode::Custom => self.i18n.tr(
                "Manual dual-fan speed targets enabled",
                "手动设定 CPU 与 GPU 双路风扇目标转速",
            ),
        }
    }

    fn battery_details_text(&self, battery: &BatterySnapshot, include_model: bool) -> String {
        let mut details = Vec::new();
        if include_model {
            if let Some(model) = &battery.model {
                details.push(model.clone());
            }
        }
        if let Some(design) = battery.design_wh {
            details.push(format!("{} {design:.1} Wh", self.i18n.tr("Design", "设计")));
        }
        if let Some(full) = battery.full_wh {
            details.push(format!("{} {full:.1} Wh", self.i18n.tr("Full", "满电")));
        }
        let cycle_text = match battery.cycle_count {
            Some(cycles) => format!("{} {cycles}", self.i18n.tr("Cycles", "循环")),
            None => self.i18n.tr("Cycles: N/A", "循环：未提供").to_owned(),
        };
        details.push(cycle_text);
        if let Some(chemistry) = &battery.chemistry {
            details.push(chemistry.clone());
        }
        if let Some(date) = &battery.manufacture_date {
            details.push(format!("{} {date}", self.i18n.tr("Made", "生产")));
        }
        if let Some(voltage) = battery.voltage_v {
            details.push(format!("{voltage:.2} V"));
        }
        details.join("  ·  ")
    }

    fn battery_hover_text(&self, battery: &BatterySnapshot) -> String {
        let mut lines = vec![
            format!("{} {}", self.i18n.tr("Source:", "数据来源："), battery.source),
            self.i18n
                .tr(
                    "A cycle is accumulated full-capacity discharge, not a plug/unplug event. N/A means the firmware/driver does not expose a trustworthy count.",
                    "循环次数按累计等效满容量放电计算，不按插拔次数计数。“未提供”表示固件或驱动没有提供可信计数。",
                )
                .to_string(),
        ];
        if let Some(current) = battery.current_a {
            let dir = if current >= 0.0 {
                self.i18n.tr("charging", "充电")
            } else {
                self.i18n.tr("discharging", "放电")
            };
            lines.push(format!(
                "{} {:.2} A ({dir})",
                self.i18n.tr("Current:", "实时电流："),
                current.abs()
            ));
        }
        lines.join("\n")
    }

    fn draw_header_bar(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        let theme = self.config.theme;
        ui.horizontal(|ui| {
            match theme {
                UiTheme::Telemetry => {
                    egui::Frame::NONE
                        .fill(p.surface)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("F9 / G")
                                    .size(10.0)
                                    .monospace()
                                    .strong()
                                    .color(p.text_secondary),
                            );
                        });
                    ui.label(
                        RichText::new(self.i18n.tr("Toggle G Mode", "快捷键切换 G 模式"))
                            .size(11.0)
                            .color(p.muted),
                    );
                }
                UiTheme::Fluent => {
                    ui.label(
                        RichText::new(
                            self.i18n
                                .tr("Dell G15 Thermal Control", "Dell G15 散热控制中心"),
                        )
                        .size(13.5)
                        .strong()
                        .color(p.text),
                    );
                }
            }

            if let Some(error) = &self.gkey_error {
                widgets::pill_badge(
                    ui,
                    self.i18n.tr("Hotkey !", "热键异常"),
                    Some(p.danger),
                    p.danger,
                    p.danger_bg,
                    Some(p.danger_border),
                    10.0,
                )
                .on_hover_text(error);
            }
            if let Some(error) = &self.toast_error {
                ui.label(RichText::new("Toast !").size(10.0).color(p.warn))
                    .on_hover_text(error);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Language selector
                let mut language = self.i18n.language;
                egui::ComboBox::from_id_salt("language")
                    .selected_text(RichText::new(language.label()).size(11.0).color(p.text))
                    .width(78.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut language, Language::Chinese, "简体中文");
                        ui.selectable_value(&mut language, Language::English, "English");
                    });
                if language != self.i18n.language {
                    self.i18n = I18n::new(language);
                    self.config.language = language;
                    self.config.save();
                    // Drop the previous tray icon before creating its replacement.
                    drop(self.tray.take());
                    self.tray = create_tray(&self.i18n, self.mode, self.config.taskbar_monitor);
                }

                // One-click theme switcher button
                let next_theme = self.config.theme.toggled();
                let skin_label = format!(
                    "{}: {}",
                    self.i18n.tr("Skin", "皮肤"),
                    self.config.theme.label(self.i18n.language)
                );
                let skin_btn = egui::Button::new(
                    RichText::new(skin_label)
                        .size(11.0)
                        .color(p.text_secondary),
                )
                .fill(p.control_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(p.control_radius));
                if ui
                    .add(skin_btn)
                    .on_hover_text(format!(
                        "{} {}",
                        self.i18n.tr("Click to switch to", "点击切换到"),
                        next_theme.label(self.i18n.language)
                    ))
                    .clicked()
                {
                    self.config.theme = next_theme;
                    self.config.save();
                    theme::apply_egui_visuals(ui.ctx(), next_theme);
                }

                // Connection status pill
                let (dot, fg, bg, border, text) = if self.state.error.is_some() {
                    (
                        p.danger,
                        p.danger,
                        p.danger_bg,
                        p.danger_border,
                        self.i18n.tr("Error", "连接异常"),
                    )
                } else if self.state.connected {
                    (
                        p.ok_soft,
                        p.ok_soft,
                        p.ok_bg,
                        p.ok_border,
                        self.i18n.tr("WMI Connected", "WMI 已连接"),
                    )
                } else {
                    (
                        p.warn,
                        p.warn,
                        p.warn_bg,
                        p.warn_border,
                        self.i18n.tr("Connecting", "连接中"),
                    )
                };
                widgets::pill_badge(ui, text, Some(dot), fg, bg, Some(border), 10.5);
            });
        });
    }

    fn draw_error_banner(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        let Some(error) = self.state.error.clone() else {
            return;
        };
        ui.add_space(4.0);
        egui::Frame::NONE
            .fill(p.danger_bg)
            .stroke(Stroke::new(1.0, p.danger_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(error).size(11.0).color(p.danger));
                    if !self.state.connected {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(self.i18n.tr("Retry", "重试"))
                                            .size(11.0)
                                            .color(p.text),
                                    )
                                    .fill(p.surface)
                                    .stroke(Stroke::new(1.0, p.danger_border)),
                                )
                                .clicked()
                            {
                                self.restart_backend();
                            }
                        });
                    }
                });
            });
    }

    fn draw_failsafe_controls(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        let tripped = self.failsafe_prev_mode.is_some();
        let active_col = if tripped { p.danger } else { p.accent };
        let tooltip = self.i18n.tr(
            "Automatically enables G Mode after 8s above threshold, and restores previous mode after 60s below threshold.",
            "温度超过阈值持续 8 秒后自动切入 G 模式；恢复正常 60 秒后自动切回原模式。",
        );

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut failsafe = self.config.failsafe;
            if widgets::toggle_switch(ui, &mut failsafe, active_col, p)
                .on_hover_text(tooltip)
                .changed()
            {
                self.config.failsafe = failsafe;
                self.config.save();
            }
            let fs_text = if tripped && self.config.failsafe {
                self.i18n.tr("Fail-safe On", "温保已接管")
            } else {
                self.i18n.tr("Fail-safe", "温度保护")
            };
            let fs_color = if tripped && self.config.failsafe {
                p.danger
            } else if self.config.failsafe {
                p.text
            } else {
                p.muted
            };
            ui.label(RichText::new(fs_text).size(11.0).color(fs_color))
                .on_hover_text(tooltip);

            ui.label(RichText::new("CPU").size(10.5).color(p.muted));
            let mut cpu_limit = self.config.cpu_limit as i32;
            if ui
                .add_sized(
                    [44.0, 20.0],
                    egui::DragValue::new(&mut cpu_limit)
                        .range(50..=100)
                        .suffix("°")
                        .speed(0.6),
                )
                .on_hover_text(self.i18n.tr("CPU fail-safe threshold", "CPU 温度保护阈值"))
                .changed()
            {
                self.config.cpu_limit = cpu_limit as u8;
                self.config.save();
            }

            ui.label(RichText::new("GPU").size(10.5).color(p.muted));
            let mut gpu_limit = self.config.gpu_limit as i32;
            if ui
                .add_sized(
                    [44.0, 20.0],
                    egui::DragValue::new(&mut gpu_limit)
                        .range(50..=95)
                        .suffix("°")
                        .speed(0.6),
                )
                .on_hover_text(self.i18n.tr("GPU fail-safe threshold", "GPU 温度保护阈值"))
                .changed()
            {
                self.config.gpu_limit = gpu_limit as u8;
                self.config.save();
            }
        });
    }

    // ==================== SCHEME A: PRECISION TELEMETRY ====================

    fn draw_telemetry_ui(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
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
            self.draw_telemetry_fan_card(
                &mut columns[0],
                p,
                "GPU",
                &gpu_model,
                gpu_temp,
                gpu_rpm,
                1,
                100.0,
                self.config.gpu_limit as f32,
            );
            self.draw_telemetry_fan_card(
                &mut columns[1],
                p,
                "CPU",
                &cpu_model,
                cpu_temp,
                cpu_rpm,
                0,
                110.0,
                self.config.cpu_limit as f32,
            );
        });

        ui.add_space(7.0);

        // Mode + Fail-safe Control Deck
        let mode_border = if self.mode == ThermalMode::GMode {
            p.gmode.gamma_multiply(0.55)
        } else {
            p.border
        };
        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, mode_border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    if let Some(new_mode) =
                        widgets::segmented_mode_bar(ui, self.mode, &self.i18n, UiTheme::Telemetry, p)
                    {
                        self.set_mode(new_mode, true, ModeChangeReason::User);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.draw_failsafe_controls(ui, p);
                    });
                });
            });

        ui.add_space(7.0);
        self.draw_telemetry_battery_card(ui, p);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_telemetry_fan_card(
        &mut self,
        ui: &mut egui::Ui,
        p: &ThemePalette,
        tag: &str,
        model: &str,
        temp: Option<i32>,
        rpm: Option<u32>,
        index: usize,
        max_temp: f32,
        limit_temp: f32,
    ) {
        let is_cpu = index == 0;
        let temp_f = temp.map(|v| v as f32);
        let temp_color = if is_cpu {
            p.cpu_temp_color(temp_f)
        } else {
            p.gpu_temp_color(temp_f)
        };
        let is_gmode = self.mode == ThermalMode::GMode;
        let card_border = if is_gmode {
            p.gmode.gamma_multiply(0.35)
        } else {
            p.border
        };

        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, card_border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::same(11))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Header: tag + model + thermal state badge
                ui.horizontal(|ui| {
                    let (tag_bg, tag_fg) = if is_cpu {
                        (p.cpu_tag_bg, p.cpu_tag_fg)
                    } else {
                        (p.gpu_tag_bg, p.gpu_tag_fg)
                    };
                    egui::Frame::NONE
                        .fill(tag_bg)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 1))
                        .show(ui, |ui| {
                            ui.label(RichText::new(tag).size(9.5).strong().color(tag_fg));
                        });
                    ui.label(
                        RichText::new(truncate_chars(model, 27))
                            .size(11.0)
                            .color(p.text_secondary),
                    )
                    .on_hover_text(model);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (badge_txt, badge_fg, badge_bg) = if is_gmode {
                            ("G-BOOST", p.gmode_soft, p.gmode_bg)
                        } else if temp_f.is_some_and(|v| v >= limit_temp) {
                            (
                                self.i18n.tr("HOT", "高温"),
                                p.danger,
                                p.danger_bg,
                            )
                        } else if temp_f.is_some_and(|v| v >= if is_cpu { 85.0 } else { 72.0 }) {
                            (self.i18n.tr("WARM", "偏热"), p.warn, p.warn_bg)
                        } else {
                            (self.i18n.tr("COOL", "正常"), p.ok_soft, p.ok_bg)
                        };
                        widgets::pill_badge(ui, badge_txt, None, badge_fg, badge_bg, None, 9.5);
                    });
                });

                ui.add_space(4.0);

                // Middle: radial arc gauge on left + sparkline & RPM on right
                ui.horizontal(|ui| {
                    widgets::radial_temp_gauge(ui, temp, max_temp, temp_color, p);

                    ui.vertical(|ui| {
                        let right_w = ui.available_width().max(110.0);
                        egui::Frame::NONE
                            .fill(p.surface_inset)
                            .stroke(Stroke::new(1.0, p.border_subtle))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(7, 5))
                            .show(ui, |ui| {
                                ui.set_min_width((right_w - 14.0).max(96.0));
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.i18n.tr("60s trend", "60s 趋势"))
                                            .size(9.5)
                                            .color(p.muted),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} {:.0}°",
                                                self.i18n.tr("Limit", "阈值"),
                                                limit_temp
                                            ))
                                            .size(9.5)
                                            .color(p.muted),
                                        );
                                    });
                                });
                                let history = if is_cpu {
                                    &self.cpu_history
                                } else {
                                    &self.gpu_history
                                };
                                let chart_w = ui.available_width().max(90.0);
                                widgets::sparkline_chart(
                                    ui,
                                    history,
                                    30.0,
                                    max_temp,
                                    Some(limit_temp),
                                    temp_color,
                                    p,
                                    Vec2::new(chart_w, 30.0),
                                    true,
                                );
                            });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(self.i18n.tr("Fan", "风扇转速"))
                                    .size(10.5)
                                    .color(p.muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(
                                        rpm.map(format_rpm).unwrap_or_else(|| "-- RPM".into()),
                                    )
                                    .size(11.5)
                                    .monospace()
                                    .strong()
                                    .color(p.text),
                                );
                            });
                        });
                        let rpm_ratio = rpm.map(|v| v as f32 / 5600.0).unwrap_or(0.0);
                        widgets::capsule_progress_bar(
                            ui,
                            ui.available_width(),
                            5.5,
                            rpm_ratio,
                            p.rpm_bar,
                            p.surface_inset,
                            Some(p.border_subtle),
                            None,
                        );
                    });
                });

                ui.add_space(4.0);
                ui.separator();

                // Fan control row
                let enabled = self.mode == ThermalMode::Custom;
                let mut value = if is_cpu { self.fan_cpu } else { self.fan_gpu };
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.i18n.tr("Target", "目标"))
                            .size(10.5)
                            .color(p.muted),
                    );
                    let slider_w = (ui.available_width() - 48.0).max(80.0);
                    let response = ui
                        .add_enabled_ui(enabled, |ui| {
                            ui.add_sized(
                                [slider_w, 18.0],
                                egui::Slider::new(&mut value, 0..=120)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                        })
                        .inner;
                    if response.changed() && enabled {
                        if is_cpu {
                            self.fan_cpu = value;
                        } else {
                            self.fan_gpu = value;
                        }
                        self.fan_send_at = Some(Instant::now());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let readout = match self.mode {
                            ThermalMode::GMode => "MAX".to_string(),
                            ThermalMode::Custom => format!("{value}%"),
                            ThermalMode::Balanced => "AUTO".to_string(),
                        };
                        let col = if enabled { p.accent_text } else { p.muted };
                        ui.label(RichText::new(readout).size(11.0).monospace().strong().color(col));
                    });
                });
            });
    }

    fn draw_telemetry_battery_card(&self, ui: &mut egui::Ui, p: &ThemePalette) {
        let battery = &self.state.battery;
        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::same(11))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.i18n.tr("Battery Telemetry", "电池遥测"))
                            .size(12.0)
                            .strong()
                            .color(p.text),
                    );
                    if let Some(model) = &battery.model {
                        ui.label(RichText::new(model).size(10.5).monospace().color(p.muted));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let pct_color = if battery.percent.is_some_and(|v| v <= 15.0) {
                            p.danger
                        } else {
                            p.text
                        };
                        ui.label(
                            RichText::new(
                                battery
                                    .percent
                                    .map(|v| format!("{v:.0}%"))
                                    .unwrap_or_else(|| "--".into()),
                            )
                            .size(16.0)
                            .monospace()
                            .strong()
                            .color(pct_color),
                        );
                        if battery.available {
                            let bar_col = p.battery_level_color(battery.percent, battery.ac_online);
                            widgets::capsule_progress_bar(
                                ui,
                                92.0,
                                8.0,
                                battery.percent.unwrap_or(0.0) / 100.0,
                                bar_col,
                                p.surface_inset,
                                Some(p.border),
                                None,
                            );
                        }
                    });
                });

                if !battery.available {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(self.i18n.tr("No battery data", "暂无电池数据"))
                            .size(11.0)
                            .color(p.muted),
                    );
                    return;
                }

                ui.add_space(6.0);
                ui.columns(4, |cols| {
                    telemetry_stat_well(
                        &mut cols[0],
                        p,
                        self.i18n.tr("Charge", "充电功率"),
                        battery
                            .charge_power_w
                            .map(|v| format!("{v:.1} W"))
                            .unwrap_or_else(|| "0.0 W".into()),
                        if battery.charge_power_w.is_some() {
                            p.ok
                        } else {
                            p.muted
                        },
                    );
                    telemetry_stat_well(
                        &mut cols[1],
                        p,
                        self.i18n.tr("Discharge", "放电功率"),
                        battery
                            .discharge_power_w
                            .map(|v| format!("{v:.1} W"))
                            .unwrap_or_else(|| "0.0 W".into()),
                        if battery.discharge_power_w.is_some() {
                            p.warn
                        } else {
                            p.muted
                        },
                    );
                    telemetry_stat_well(
                        &mut cols[2],
                        p,
                        self.i18n.tr("Battery Temp", "电池温度"),
                        battery
                            .temperature_c
                            .map(|v| format!("{v:.1} °C"))
                            .unwrap_or_else(|| "-- °C".into()),
                        p.battery_temp_color(battery.temperature_c),
                    );
                    telemetry_stat_well(
                        &mut cols[3],
                        p,
                        self.i18n.tr("Health", "健康度"),
                        battery
                            .health_percent
                            .map(|v| format!("{v:.0}%"))
                            .unwrap_or_else(|| "--".into()),
                        p.health_color(battery.health_percent),
                    );
                });

                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    let (runtime_text, dot, fg, bg, border) =
                        if !battery.ac_online && battery.status == BatteryStatus::Discharging {
                            match self.state.runtime_hours {
                                Some(hours) => (
                                    format!(
                                        "{}  {}",
                                        self.i18n.tr("Estimated remaining", "预计剩余续航"),
                                        format_runtime(hours, self.i18n.language)
                                    ),
                                    p.ok_soft,
                                    p.ok_soft,
                                    p.ok_bg,
                                    p.ok_border,
                                ),
                                None => (
                                    self.i18n
                                        .tr("Calculating remaining time…", "正在估算剩余续航…")
                                        .to_string(),
                                    p.warn,
                                    p.muted,
                                    p.surface_inset,
                                    p.border_subtle,
                                ),
                            }
                        } else if battery.ac_online {
                            (
                                format!(
                                    "{} · {}",
                                    self.i18n.tr("AC power connected", "已接通电源"),
                                    self.status_text(battery.status)
                                ),
                                p.accent,
                                p.text_secondary,
                                p.surface_inset,
                                p.border_subtle,
                            )
                        } else {
                            (
                                self.status_text(battery.status).to_string(),
                                p.muted,
                                p.muted,
                                p.surface_inset,
                                p.border_subtle,
                            )
                        };
                    widgets::pill_badge(ui, &runtime_text, Some(dot), fg, bg, Some(border), 11.0);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let meta = self.battery_details_text(battery, false);
                        if !meta.is_empty() {
                            ui.label(RichText::new(meta).size(10.0).monospace().color(p.muted))
                                .on_hover_text(self.battery_hover_text(battery));
                        }
                    });
                });
            });
    }

    // ==================== SCHEME B: WINDOWS 11 FLUENT NATIVE ====================

    fn draw_fluent_ui(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        // Hero Command Card: Mode + Fail-safe
        let hero_border = if self.mode == ThermalMode::GMode {
            p.gmode.gamma_multiply(0.6)
        } else {
            p.border
        };
        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, hero_border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.i18n.tr("Thermal Mode", "散热模式"))
                            .size(12.5)
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        RichText::new(self.mode_description())
                            .size(11.0)
                            .color(p.muted),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if let Some(new_mode) =
                        widgets::segmented_mode_bar(ui, self.mode, &self.i18n, UiTheme::Fluent, p)
                    {
                        self.set_mode(new_mode, true, ModeChangeReason::User);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.draw_failsafe_controls(ui, p);
                    });
                });
            });

        ui.add_space(7.0);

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
            self.draw_fluent_fan_card(
                &mut columns[0],
                p,
                "GPU",
                &gpu_model,
                gpu_temp,
                gpu_rpm,
                1,
                100.0,
                self.config.gpu_limit as f32,
            );
            self.draw_fluent_fan_card(
                &mut columns[1],
                p,
                "CPU",
                &cpu_model,
                cpu_temp,
                cpu_rpm,
                0,
                110.0,
                self.config.cpu_limit as f32,
            );
        });

        ui.add_space(7.0);
        self.draw_fluent_battery_card(ui, p);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_fluent_fan_card(
        &mut self,
        ui: &mut egui::Ui,
        p: &ThemePalette,
        tag: &str,
        model: &str,
        temp: Option<i32>,
        rpm: Option<u32>,
        index: usize,
        max_temp: f32,
        limit_temp: f32,
    ) {
        let is_cpu = index == 0;
        let temp_f = temp.map(|v| v as f32);
        let temp_color = if is_cpu {
            p.cpu_temp_color(temp_f)
        } else {
            p.gpu_temp_color(temp_f)
        };

        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Top: Component label + full model on left, big crisp temperature on right
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tag).size(10.5).color(p.muted));
                        ui.label(
                            RichText::new(truncate_chars(model, 28))
                                .size(11.5)
                                .strong()
                                .color(p.text),
                        )
                        .on_hover_text(model);
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(
                                temp.map(|v| format!("{v}°C"))
                                    .unwrap_or_else(|| "--°C".into()),
                            )
                            .size(23.0)
                            .strong()
                            .color(temp_color),
                        );
                    });
                });

                ui.add_space(6.0);

                // Capsule temperature bar with threshold marker
                let ratio = temp_f.map(|v| v / max_temp).unwrap_or(0.0);
                widgets::capsule_progress_bar(
                    ui,
                    ui.available_width(),
                    7.5,
                    ratio,
                    temp_color,
                    p.track_bg,
                    None,
                    Some(limit_temp / max_temp),
                );

                ui.add_space(5.0);

                // Minimal inline sparkline + RPM
                ui.horizontal(|ui| {
                    let history = if is_cpu {
                        &self.cpu_history
                    } else {
                        &self.gpu_history
                    };
                    widgets::sparkline_chart(
                        ui,
                        history,
                        30.0,
                        max_temp,
                        None,
                        temp_color,
                        p,
                        Vec2::new(112.0, 18.0),
                        false,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(rpm.map(format_rpm).unwrap_or_else(|| "-- RPM".into()))
                                .size(11.5)
                                .color(p.text_secondary),
                        );
                    });
                });

                ui.add_space(5.0);
                ui.separator();

                let enabled = self.mode == ThermalMode::Custom;
                let mut value = if is_cpu { self.fan_cpu } else { self.fan_gpu };
                ui.horizontal(|ui| {
                    let caption = match self.mode {
                        ThermalMode::Custom => self.i18n.tr("Custom fan speed", "自定义风扇"),
                        ThermalMode::GMode => self.i18n.tr("Fan (Max Boost)", "风扇（全速）"),
                        ThermalMode::Balanced => self.i18n.tr("Fan (Auto)", "风扇（自动）"),
                    };
                    ui.label(RichText::new(caption).size(10.5).color(p.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let readout = match self.mode {
                            ThermalMode::GMode => "MAX".to_string(),
                            ThermalMode::Custom => format!("{value}%"),
                            ThermalMode::Balanced => self.i18n.tr("Auto", "自动").to_string(),
                        };
                        ui.label(
                            RichText::new(readout)
                                .size(11.0)
                                .strong()
                                .color(if enabled { p.text } else { p.muted }),
                        );
                    });
                });

                let slider_w = ui.available_width();
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        ui.add_sized(
                            [slider_w, 18.0],
                            egui::Slider::new(&mut value, 0..=120)
                                .show_value(false)
                                .trailing_fill(true),
                        )
                    })
                    .inner;
                if response.changed() && enabled {
                    if is_cpu {
                        self.fan_cpu = value;
                    } else {
                        self.fan_gpu = value;
                    }
                    self.fan_send_at = Some(Instant::now());
                }
            });
    }

    fn draw_fluent_battery_card(&self, ui: &mut egui::Ui, p: &ThemePalette) {
        let battery = &self.state.battery;
        egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(p.card_radius))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());

                // Top tier: Battery glyph + percentage + status pill | Right: primary runtime
                ui.horizontal(|ui| {
                    let glyph_col = p.battery_level_color(battery.percent, battery.ac_online);
                    widgets::battery_glyph(ui, battery.percent, glyph_col, p.muted);
                    ui.label(
                        RichText::new(
                            battery
                                .percent
                                .map(|v| format!("{v:.0}%"))
                                .unwrap_or_else(|| "--".into()),
                        )
                        .size(17.5)
                        .strong()
                        .color(p.text),
                    );
                    let (tag_fg, tag_bg, tag_border) = if battery.ac_online {
                        (p.ok, p.ok_bg, p.ok_border)
                    } else if battery.status == BatteryStatus::Discharging {
                        (p.warn, p.warn_bg, p.warn_border)
                    } else {
                        (p.muted, p.surface_inset, p.border_subtle)
                    };
                    widgets::pill_badge(
                        ui,
                        self.status_text(battery.status),
                        None,
                        tag_fg,
                        tag_bg,
                        Some(tag_border),
                        10.0,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (rt_text, rt_col) = if !battery.ac_online
                            && battery.status == BatteryStatus::Discharging
                        {
                            match self.state.runtime_hours {
                                Some(hours) => (
                                    format!(
                                        "{} {}",
                                        self.i18n.tr("Est. remaining", "预计剩余"),
                                        format_runtime(hours, self.i18n.language)
                                    ),
                                    p.ok,
                                ),
                                None => (
                                    self.i18n
                                        .tr("Calculating remaining time…", "正在估算续航…")
                                        .to_string(),
                                    p.muted,
                                ),
                            }
                        } else if battery.ac_online {
                            (
                                self.i18n.tr("AC power connected", "已接通电源").to_string(),
                                p.text_secondary,
                            )
                        } else {
                            (
                                self.i18n
                                    .tr("Remaining time unavailable", "暂无法估算续航")
                                    .to_string(),
                                p.muted,
                            )
                        };
                        ui.label(RichText::new(rt_text).size(13.5).strong().color(rt_col));
                    });
                });

                if !battery.available {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(self.i18n.tr("No battery data", "暂无电池数据"))
                            .size(11.0)
                            .color(p.muted),
                    );
                    return;
                }

                ui.add_space(7.0);
                // Recessed 4-column Fluent metric strip
                egui::Frame::NONE
                    .fill(p.surface_inset)
                    .stroke(Stroke::new(1.0, p.border_subtle))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.columns(4, |cols| {
                            fluent_metric_cell(
                                &mut cols[0],
                                p,
                                self.i18n.tr("Charge", "充电功率"),
                                battery
                                    .charge_power_w
                                    .map(|v| format!("{v:.1} W"))
                                    .unwrap_or_else(|| "0.0 W".into()),
                                if battery.charge_power_w.is_some() {
                                    p.ok
                                } else {
                                    p.muted
                                },
                            );
                            fluent_metric_cell(
                                &mut cols[1],
                                p,
                                self.i18n.tr("Discharge", "放电功率"),
                                battery
                                    .discharge_power_w
                                    .map(|v| format!("{v:.1} W"))
                                    .unwrap_or_else(|| "0.0 W".into()),
                                if battery.discharge_power_w.is_some() {
                                    p.warn
                                } else {
                                    p.muted
                                },
                            );
                            fluent_metric_cell(
                                &mut cols[2],
                                p,
                                self.i18n.tr("Battery Temp", "电池温度"),
                                battery
                                    .temperature_c
                                    .map(|v| format!("{v:.1} °C"))
                                    .unwrap_or_else(|| "-- °C".into()),
                                p.battery_temp_color(battery.temperature_c),
                            );
                            fluent_metric_cell(
                                &mut cols[3],
                                p,
                                self.i18n.tr("Health", "电池健康"),
                                battery
                                    .health_percent
                                    .map(|v| format!("{v:.0}%"))
                                    .unwrap_or_else(|| "--".into()),
                                p.health_color(battery.health_percent),
                            );
                        });
                    });

                let meta = self.battery_details_text(battery, true);
                if !meta.is_empty() {
                    ui.add_space(5.0);
                    ui.label(RichText::new(meta).size(10.5).color(p.muted))
                        .on_hover_text(self.battery_hover_text(battery));
                }
            });
    }

    fn draw_footer(&mut self, ui: &mut egui::Ui, p: &ThemePalette) {
        ui.horizontal(|ui| {
            let mut autostart_enabled = self.autostart_enabled;
            if ui
                .add(egui::Checkbox::new(
                    &mut autostart_enabled,
                    RichText::new(self.i18n.tr("Start with Windows", "开机自启动"))
                        .size(11.0)
                        .color(p.text_secondary),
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
                    RichText::new(self.i18n.tr("Minimize on close", "关闭时最小化"))
                        .size(11.0)
                        .color(p.text_secondary),
                ))
                .changed()
            {
                self.config.minimize_to_tray = minimize;
                self.config.save();
            }

            let mut monitor_enabled = self.config.taskbar_monitor;
            if ui
                .add(egui::Checkbox::new(
                    &mut monitor_enabled,
                    RichText::new(self.i18n.tr("Taskbar monitor", "悬浮监控条"))
                        .size(11.0)
                        .color(p.text_secondary),
                ))
                .changed()
            {
                self.config.taskbar_monitor = monitor_enabled;
                self.config.save();
                self.monitor.dock();
                if let Some(tray) = &self.tray {
                    tray.monitor_item.set_checked(monitor_enabled);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let quit_btn = egui::Button::new(
                    RichText::new(self.i18n.tr("Quit", "退出"))
                        .size(11.0)
                        .color(if self.config.theme == UiTheme::Telemetry {
                            Color32::from_rgb(235, 162, 170)
                        } else {
                            p.text
                        }),
                )
                .fill(p.control_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(p.control_radius));
                if ui.add(quit_btn).clicked() {
                    self.quitting = true;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }

                let reset_btn = egui::Button::new(
                    RichText::new(self.i18n.tr("Reset", "恢复默认"))
                        .size(11.0)
                        .color(p.text_secondary),
                )
                .fill(p.control_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(p.control_radius));
                if ui.add(reset_btn).clicked() {
                    let language = self.config.language;
                    let saved_theme = self.config.theme;
                    self.config = Config::default();
                    self.config.language = language;
                    self.config.theme = saved_theme;
                    self.i18n = I18n::new(language);
                    self.fan_cpu = self.config.cpu_speed;
                    self.fan_gpu = self.config.gpu_speed;
                    self.fan_send_at = None;
                    self.failsafe_last_high = None;
                    self.monitor.dock();
                    if let Some(tray) = &self.tray {
                        tray.monitor_item.set_checked(self.config.taskbar_monitor);
                    }
                    self.set_mode(self.config.mode, true, ModeChangeReason::Reset);
                }
            });
        });

        if let Some(error) = &self.autostart_error {
            ui.add_space(2.0);
            ui.label(RichText::new(error).size(10.5).color(p.danger));
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(icon) = &mut self.window_icon {
            let _ = icon.ensure_applied();
        }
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
        while let Some(action) = self.monitor.action() {
            match action {
                monitor::Action::Open => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                monitor::Action::Hide => {
                    self.config.taskbar_monitor = false;
                    self.config.save();
                    if let Some(tray) = &self.tray {
                        tray.monitor_item.set_checked(false);
                    }
                }
                monitor::Action::Dock => self.monitor.dock(),
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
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
        if self.config.taskbar_monitor {
            self.monitor.show(
                ui.ctx(),
                &self.state,
                self.mode,
                I18n::new(self.i18n.language),
                self.system_scale,
                self.config.theme,
            );
        }

        let p = self.config.theme.palette();
        let viewport_rect = ui.ctx().viewport_rect();
        ui.painter().rect_filled(viewport_rect, 0.0, p.bg);
        if self.mode == ThermalMode::GMode {
            widgets::draw_power_accent_strip(ui, viewport_rect, p.gmode);
        }

        egui::Frame::NONE
            .fill(p.bg)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.draw_header_bar(ui, &p);
                        self.draw_error_banner(ui, &p);
                        ui.add_space(7.0);

                        match self.config.theme {
                            UiTheme::Telemetry => self.draw_telemetry_ui(ui, &p),
                            UiTheme::Fluent => self.draw_fluent_ui(ui, &p),
                        }

                        ui.add_space(8.0);
                        self.draw_footer(ui, &p);
                    });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.fan_send_at.take().is_some() {
            self.config.cpu_speed = self.fan_cpu;
            self.config.gpu_speed = self.fan_gpu;
        }
        self.config.save();
    }
}

fn telemetry_stat_well(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    caption: &str,
    value: String,
    color: Color32,
) {
    egui::Frame::NONE
        .fill(p.surface_inset)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.label(RichText::new(caption).size(9.5).color(p.muted));
                ui.label(RichText::new(value).size(14.5).monospace().strong().color(color));
            });
        });
}

fn fluent_metric_cell(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    caption: &str,
    value: String,
    color: Color32,
) {
    ui.vertical(|ui| {
        ui.label(RichText::new(caption).size(10.0).color(p.muted));
        ui.label(RichText::new(value).size(14.5).strong().color(color));
    });
}

fn format_rpm(rpm: u32) -> String {
    if rpm >= 1000 {
        format!("{},{:03} RPM", rpm / 1000, rpm % 1000)
    } else {
        format!("{rpm} RPM")
    }
}

fn push_history(history: &mut VecDeque<f32>, value: f32) {
    if history.len() >= HISTORY_CAPACITY {
        history.pop_front();
    }
    history.push_back(value);
}

fn install_fonts(ctx: &egui::Context) {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let fonts_dir = windir.join("Fonts");
    let cjk_candidates = ["msyh.ttc", "msyhl.ttc", "Deng.ttf", "simhei.ttf"];
    let latin_candidates = ["segoeui.ttf", "arial.ttf"];
    let mut fonts = egui::FontDefinitions::default();

    for file in latin_candidates {
        if let Ok(bytes) = std::fs::read(fonts_dir.join(file)) {
            fonts.font_data.insert(
                "latin_ui".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "latin_ui".to_owned());
            break;
        }
    }

    for file in cjk_candidates {
        if let Ok(bytes) = std::fs::read(fonts_dir.join(file)) {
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

fn truncate_chars(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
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

fn create_tray(
    i18n: &I18n,
    current_mode: ThermalMode,
    monitor_enabled: bool,
) -> Option<TrayState> {
    let image = image::load_from_memory(include_bytes!("../icons/gaugeIcon.png")).ok()?;
    let image = image.resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
    let (width, height) = image.dimensions();
    let icon = tray_icon::Icon::from_rgba(image.to_rgba8().into_raw(), width, height).ok()?;
    let show_item = tray_icon::menu::MenuItem::new(i18n.tr("Show", "显示主界面"), true, None);
    let mode_balanced = tray_icon::menu::CheckMenuItem::new(
        i18n.tr("Balanced", "均衡模式"),
        true,
        current_mode == ThermalMode::Balanced,
        None,
    );
    let mode_gmode = tray_icon::menu::CheckMenuItem::new(
        i18n.tr("G Mode", "G 模式"),
        true,
        current_mode == ThermalMode::GMode,
        None,
    );
    let mode_custom = tray_icon::menu::CheckMenuItem::new(
        i18n.tr("Custom", "自定义模式"),
        true,
        current_mode == ThermalMode::Custom,
        None,
    );
    let monitor_item = tray_icon::menu::CheckMenuItem::new(
        i18n.tr("Horizontal monitor", "横向监控条"),
        true,
        monitor_enabled,
        None,
    );
    let quit_item = tray_icon::menu::MenuItem::new(i18n.tr("Quit", "退出"), true, None);
    let sep1 = tray_icon::menu::PredefinedMenuItem::separator();
    let sep2 = tray_icon::menu::PredefinedMenuItem::separator();
    let menu = tray_icon::menu::Menu::new();
    let _ = menu.append_items(&[
        &show_item,
        &sep1,
        &mode_balanced,
        &mode_gmode,
        &mode_custom,
        &sep2,
        &monitor_item,
        &quit_item,
    ]);
    let tray = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Dell G15 Thermal Control")
        .with_icon(icon)
        .build()
        .ok()?;
    Some(TrayState {
        tray,
        show_id: show_item.id().clone(),
        mode_balanced,
        mode_gmode,
        mode_custom,
        monitor_item,
        quit_id: quit_item.id().clone(),
    })
}

fn process_tray_events(app: &mut App, ctx: &egui::Context) {
    while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
        enum TrayAction {
            Show,
            SetMode(ThermalMode),
            ToggleMonitor(bool),
            Quit,
        }
        let action = app.tray.as_ref().and_then(|tray| {
            if event.id == tray.show_id {
                Some(TrayAction::Show)
            } else if event.id == *tray.mode_balanced.id() {
                Some(TrayAction::SetMode(ThermalMode::Balanced))
            } else if event.id == *tray.mode_gmode.id() {
                Some(TrayAction::SetMode(ThermalMode::GMode))
            } else if event.id == *tray.mode_custom.id() {
                Some(TrayAction::SetMode(ThermalMode::Custom))
            } else if event.id == *tray.monitor_item.id() {
                Some(TrayAction::ToggleMonitor(tray.monitor_item.is_checked()))
            } else if event.id == tray.quit_id {
                Some(TrayAction::Quit)
            } else {
                None
            }
        });
        match action {
            Some(TrayAction::Show) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Some(TrayAction::SetMode(mode)) => {
                if mode != app.mode {
                    app.set_mode(mode, true, ModeChangeReason::User);
                } else {
                    app.sync_tray_mode();
                }
            }
            Some(TrayAction::ToggleMonitor(enabled)) => {
                app.config.taskbar_monitor = enabled;
                app.config.save();
                app.monitor.dock();
            }
            Some(TrayAction::Quit) => {
                app.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    while let Ok(event) = tray_icon::TrayIconEvent::receiver().try_recv() {
        if let tray_icon::TrayIconEvent::Click {
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = event
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
}

fn demo_cpu_history() -> VecDeque<f32> {
    [
        54.0, 56.0, 58.0, 57.0, 60.0, 62.0, 65.0, 64.0, 61.0, 59.0, 61.0, 63.0, 66.0, 68.0, 67.0,
        65.0, 64.0, 62.0, 60.0, 61.0, 63.0, 64.0, 62.0, 63.0,
    ]
    .into_iter()
    .collect()
}

fn demo_gpu_history() -> VecDeque<f32> {
    [
        41.0, 42.0, 42.0, 43.0, 44.0, 45.0, 47.0, 46.0, 45.0, 44.0, 44.0, 45.0, 46.0, 48.0, 47.0,
        46.0, 45.0, 45.0, 44.0, 44.0, 45.0, 46.0, 45.0, 45.0,
    ]
    .into_iter()
    .collect()
}

fn demo_state() -> SystemState {
    let ac = std::env::var_os("TCC_G15_DEMO_AC").is_some();
    SystemState {
        connected: true,
        sample_seq: 24,
        cpu_temp: Some(63),
        gpu_temp: Some(45),
        cpu_rpm: Some(2151),
        gpu_rpm: Some(2340),
        battery: BatterySnapshot {
            available: true,
            source: "Dell DDV + Windows WMI".to_string(),
            status: if ac {
                BatteryStatus::Full
            } else {
                BatteryStatus::Discharging
            },
            percent: Some(42.0),
            charge_power_w: None,
            discharge_power_w: (!ac).then_some(18.6),
            temperature_c: Some(33.4),
            voltage_v: Some(12.104),
            current_a: (!ac).then_some(-1.536),
            design_wh: Some(89.5),
            full_wh: Some(89.5),
            remaining_wh: Some(37.6),
            health_percent: Some(100.0),
            cycle_count: None,
            chemistry: Some("Li-Po".to_string()),
            manufacture_date: Some("2026-10-22".to_string()),
            model: Some("DELL 70N2F95".to_string()),
            ac_online: ac,
            error: None,
        },
        runtime_hours: (!ac).then_some(2.02),
        mode: Some(ThermalMode::Balanced),
        fan_count: 2,
        cpu_model: Some("12th Gen Intel(R) Core(TM) i5-12500H".to_string()),
        gpu_model: Some("NVIDIA GeForce RTX 3050 Laptop GPU".to_string()),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{format_rpm, format_runtime};
    use crate::i18n::Language;

    #[test]
    fn formats_chinese_runtime() {
        assert_eq!(format_runtime(2.5, Language::Chinese), "2 小时 30 分");
    }

    #[test]
    fn formats_english_runtime() {
        assert_eq!(format_runtime(0.5, Language::English), "30 min");
    }

    #[test]
    fn formats_fan_rpm_with_thousands_separator() {
        assert_eq!(format_rpm(0), "0 RPM");
        assert_eq!(format_rpm(950), "950 RPM");
        assert_eq!(format_rpm(2340), "2,340 RPM");
    }
}
