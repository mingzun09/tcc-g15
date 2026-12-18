//! Dual visual theme system: Precision Hardware Telemetry & Windows 11 Fluent Native.

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, Vec2};
use serde::{Deserialize, Serialize};

use crate::i18n::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiTheme {
    #[default]
    Telemetry,
    Fluent,
}

impl UiTheme {
    pub fn toggled(self) -> Self {
        match self {
            Self::Telemetry => Self::Fluent,
            Self::Fluent => Self::Telemetry,
        }
    }

    pub fn label(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Telemetry, Language::Chinese) => "精密遥测",
            (Self::Telemetry, Language::English) => "Telemetry",
            (Self::Fluent, Language::Chinese) => "Win11 原生",
            (Self::Fluent, Language::English) => "Win11 Fluent",
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            Self::Telemetry => ThemePalette {
                bg: Color32::from_rgb(14, 17, 22),
                surface: Color32::from_rgb(21, 26, 34),
                surface_inset: Color32::from_rgb(15, 19, 26),
                surface_hover: Color32::from_rgb(30, 37, 48),
                control_bg: Color32::from_rgb(22, 27, 34),
                border: Color32::from_rgb(37, 46, 60),
                border_subtle: Color32::from_rgb(30, 38, 51),
                text: Color32::from_rgb(230, 237, 243),
                text_secondary: Color32::from_rgb(182, 194, 207),
                muted: Color32::from_rgb(122, 135, 152),
                accent: Color32::from_rgb(56, 189, 248),
                accent_bg: Color32::from_rgb(36, 50, 70),
                accent_text: Color32::from_rgb(88, 196, 246),
                gmode: Color32::from_rgb(255, 90, 38),
                gmode_soft: Color32::from_rgb(255, 122, 69),
                gmode_bg: Color32::from_rgba_unmultiplied(255, 90, 38, 42),
                ok: Color32::from_rgb(34, 197, 94),
                ok_soft: Color32::from_rgb(52, 211, 153),
                ok_bg: Color32::from_rgb(17, 36, 27),
                ok_border: Color32::from_rgb(30, 71, 51),
                warn: Color32::from_rgb(245, 158, 11),
                warn_bg: Color32::from_rgb(44, 34, 18),
                warn_border: Color32::from_rgb(86, 64, 26),
                danger: Color32::from_rgb(239, 68, 68),
                danger_bg: Color32::from_rgb(49, 24, 28),
                danger_border: Color32::from_rgb(107, 38, 48),
                gpu_tag_bg: Color32::from_rgb(27, 43, 58),
                gpu_tag_fg: Color32::from_rgb(88, 196, 246),
                cpu_tag_bg: Color32::from_rgb(36, 30, 54),
                cpu_tag_fg: Color32::from_rgb(167, 139, 250),
                rpm_bar: Color32::from_rgb(56, 189, 248),
                track_bg: Color32::from_rgb(34, 43, 56),
                monitor_bg: Color32::from_rgb(16, 20, 27),
                monitor_border: Color32::from_rgb(44, 56, 73),
                monitor_divider: Color32::from_rgb(34, 44, 58),
                card_radius: 10,
                control_radius: 7,
            },
            Self::Fluent => ThemePalette {
                bg: Color32::from_rgb(29, 30, 33),
                surface: Color32::from_rgb(39, 40, 45),
                surface_inset: Color32::from_rgb(32, 33, 38),
                surface_hover: Color32::from_rgb(54, 56, 64),
                control_bg: Color32::from_rgb(46, 48, 54),
                border: Color32::from_rgb(54, 56, 64),
                border_subtle: Color32::from_rgb(50, 52, 60),
                text: Color32::from_rgb(243, 243, 243),
                text_secondary: Color32::from_rgb(209, 213, 219),
                muted: Color32::from_rgb(155, 160, 170),
                accent: Color32::from_rgb(96, 205, 255),
                accent_bg: Color32::from_rgb(96, 205, 255),
                accent_text: Color32::from_rgb(17, 19, 24),
                gmode: Color32::from_rgb(232, 100, 52),
                gmode_soft: Color32::from_rgb(255, 138, 92),
                gmode_bg: Color32::from_rgba_unmultiplied(232, 100, 52, 38),
                ok: Color32::from_rgb(108, 203, 95),
                ok_soft: Color32::from_rgb(108, 203, 95),
                ok_bg: Color32::from_rgb(35, 51, 38),
                ok_border: Color32::from_rgb(51, 79, 56),
                warn: Color32::from_rgb(247, 185, 85),
                warn_bg: Color32::from_rgb(54, 49, 34),
                warn_border: Color32::from_rgb(82, 70, 40),
                danger: Color32::from_rgb(255, 120, 117),
                danger_bg: Color32::from_rgb(58, 34, 36),
                danger_border: Color32::from_rgb(105, 52, 56),
                gpu_tag_bg: Color32::from_rgb(44, 50, 58),
                gpu_tag_fg: Color32::from_rgb(155, 160, 170),
                cpu_tag_bg: Color32::from_rgb(44, 50, 58),
                cpu_tag_fg: Color32::from_rgb(155, 160, 170),
                rpm_bar: Color32::from_rgb(96, 205, 255),
                track_bg: Color32::from_rgb(28, 29, 33),
                monitor_bg: Color32::from_rgb(35, 37, 42),
                monitor_border: Color32::from_rgb(60, 63, 72),
                monitor_divider: Color32::from_rgb(53, 56, 65),
                card_radius: 10,
                control_radius: 6,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub bg: Color32,
    pub surface: Color32,
    pub surface_inset: Color32,
    pub surface_hover: Color32,
    pub control_bg: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_bg: Color32,
    pub accent_text: Color32,
    pub gmode: Color32,
    pub gmode_soft: Color32,
    pub gmode_bg: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub ok_bg: Color32,
    pub ok_border: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub warn_border: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub gpu_tag_bg: Color32,
    pub gpu_tag_fg: Color32,
    pub cpu_tag_bg: Color32,
    pub cpu_tag_fg: Color32,
    pub rpm_bar: Color32,
    pub track_bg: Color32,
    pub monitor_bg: Color32,
    pub monitor_border: Color32,
    pub monitor_divider: Color32,
    pub card_radius: u8,
    pub control_radius: u8,
}

impl ThemePalette {
    pub fn cpu_temp_color(&self, temp: Option<f32>) -> Color32 {
        match temp {
            Some(v) if v >= 95.0 => self.danger,
            Some(v) if v >= 85.0 => self.warn,
            Some(_) => self.ok,
            None => self.muted,
        }
    }

    pub fn gpu_temp_color(&self, temp: Option<f32>) -> Color32 {
        match temp {
            Some(v) if v >= 85.0 => self.danger,
            Some(v) if v >= 72.0 => self.warn,
            Some(_) => self.ok,
            None => self.muted,
        }
    }

    pub fn battery_temp_color(&self, temp: Option<f32>) -> Color32 {
        match temp {
            Some(v) if v >= 45.0 => self.danger,
            Some(v) if v >= 40.0 => self.warn,
            Some(_) => self.ok,
            None => self.muted,
        }
    }

    pub fn health_color(&self, health: Option<f32>) -> Color32 {
        match health {
            Some(v) if v < 70.0 => self.danger,
            Some(v) if v < 90.0 => self.warn,
            Some(_) => self.ok,
            None => self.muted,
        }
    }

    pub fn battery_level_color(&self, percent: Option<f32>, ac_online: bool) -> Color32 {
        match percent {
            Some(v) if v <= 15.0 => self.danger,
            Some(_) if ac_online => self.ok,
            Some(_) => self.warn,
            None => self.muted,
        }
    }
}

pub fn apply_egui_visuals(ctx: &egui::Context, theme: UiTheme) {
    let p = theme.palette();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.surface_inset;
    visuals.override_text_color = Some(p.text);

    let radius = CornerRadius::same(p.control_radius);
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = p.control_bg;
    visuals.widgets.inactive.weak_bg_fill = p.control_bg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.7));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = p.surface_hover;
    visuals.widgets.active.weak_bg_fill = p.surface_hover;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, p.text);
    visuals.widgets.active.corner_radius = radius;

    visuals.widgets.open.bg_fill = p.surface_hover;
    visuals.widgets.open.weak_bg_fill = p.surface_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.open.corner_radius = radius;

    visuals.selection.bg_fill = p.accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    ctx.set_visuals(visuals);

    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = Vec2::new(6.0, 5.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(11.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(11.5));
        style
            .text_styles
            .insert(egui::TextStyle::Small, FontId::proportional(9.5));
    });
}
