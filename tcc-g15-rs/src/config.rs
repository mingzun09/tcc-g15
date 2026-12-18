use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::awcc::ThermalMode;
use crate::i18n::Language;
use crate::theme::UiTheme;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub theme: UiTheme,
    pub mode: ThermalMode,
    pub cpu_speed: u8,
    pub gpu_speed: u8,
    pub failsafe: bool,
    pub cpu_limit: u8,
    pub gpu_limit: u8,
    pub minimize_to_tray: bool,
    pub taskbar_monitor: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::detect(),
            theme: UiTheme::Telemetry,
            mode: ThermalMode::Balanced,
            cpu_speed: 60,
            gpu_speed: 60,
            failsafe: true,
            cpu_limit: 95,
            gpu_limit: 85,
            minimize_to_tray: true,
            taskbar_monitor: true,
        }
    }
}

impl Config {
    pub fn dir() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("tcc-g15-rs"))
    }

    pub fn path() -> Option<PathBuf> {
        Some(Self::dir()?.join("config.json"))
    }

    pub fn sanitized(mut self) -> Self {
        self.cpu_speed = self.cpu_speed.min(120);
        self.gpu_speed = self.gpu_speed.min(120);
        self.cpu_limit = self.cpu_limit.clamp(50, 100);
        self.gpu_limit = self.gpu_limit.clamp(50, 95);
        self
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&text)
            .unwrap_or_default()
            .sanitized()
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let Ok(text) = serde_json::to_string_pretty(&self.clone().sanitized()) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, &text).is_ok() {
            if fs::rename(&tmp, &path).is_err() {
                let _ = fs::write(&path, &text);
                let _ = fs::remove_file(&tmp);
            }
        } else {
            let _ = fs::write(&path, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_previous_config_without_resetting_user_preferences() {
        let config: Config = serde_json::from_str(
            r#"{
            "language":"Chinese", "mode":"Custom", "cpu_speed":77,
            "gpu_speed":66, "failsafe":false, "cpu_limit":92,
            "gpu_limit":83, "minimize_to_tray":false
        }"#,
        )
        .unwrap();
        assert_eq!(config.cpu_speed, 77);
        assert_eq!(config.mode, ThermalMode::Custom);
        assert!(!config.minimize_to_tray);
        assert!(config.taskbar_monitor);
        assert_eq!(config.theme, UiTheme::Telemetry);
    }
}
